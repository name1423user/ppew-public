//! 開くパスワード付き PDF（PD-M2-5a、AC-006）。暗号化はテストの中で lopdf で自作する。

use lopdf::encryption::crypt_filters::{Aes128CryptFilter, Aes256CryptFilter, CryptFilter};
use lopdf::{EncryptionState, EncryptionVersion, Permissions, dictionary};
use ppew_pdfcore::load::{
    Limits, PasswordError, open_hayro_with_password, open_lopdf_with_password,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use zeroize::Zeroizing;

#[derive(Clone, Copy)]
enum Method {
    Rc4,
    Aes128,
    Aes256,
}

/// 1ページの PDF を、利用者 "user"・所有者 "owner" で暗号化して返す。
fn encrypted(method: Method) -> Vec<u8> {
    build(method, false)
}

fn encrypted_with_attachment(method: Method) -> Vec<u8> {
    build(method, true)
}

fn build(method: Method, attach: bool) -> Vec<u8> {
    let mut doc = lopdf::Document::with_version("1.7");
    let pages = doc.new_object_id();
    let content = doc.add_object(lopdf::Stream::new(
        dictionary! {},
        b"0 0 10 10 re f".to_vec(),
    ));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages,
        "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
        "Contents" => content,
    });
    doc.objects.insert(
        pages,
        dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into(),
    );
    let mut cat = dictionary! { "Type" => "Catalog", "Pages" => pages };
    if attach {
        let o = doc.add_object(dictionary! {
            "Title" => lopdf::Object::string_literal("Chapter"),
            "Dest" => vec![page.into(), "Fit".into()],
        });
        let outlines = doc.add_object(dictionary! {
            "Type" => "Outlines", "First" => o, "Last" => o, "Count" => 1,
        });
        if let Ok(d) = doc.get_object_mut(o).and_then(lopdf::Object::as_dict_mut) {
            d.set("Parent", outlines);
        }
        cat.set("Outlines", outlines);
        cat.set(
            "OpenAction",
            dictionary! { "S" => "URI", "URI" => lopdf::Object::string_literal("https://example.com/") },
        );
        let body = doc.add_object(lopdf::Stream::new(
            dictionary! { "Type" => "EmbeddedFile" },
            b"top secret body".to_vec(),
        ));
        let fs = doc.add_object(dictionary! {
            "Type" => "Filespec",
            "F" => lopdf::Object::string_literal("secret.txt"),
            "EF" => dictionary! { "F" => body },
        });
        let names = doc.add_object(dictionary! {
            "Names" => vec![lopdf::Object::string_literal("k"), fs.into()],
        });
        cat.set("Names", dictionary! { "EmbeddedFiles" => names });
    }
    let root = doc.add_object(cat);
    doc.trailer.set("Root", root);
    let id = lopdf::Object::string_literal("0123456789abcdef");
    doc.trailer.set("ID", vec![id.clone(), id]);
    let filters = |f: Arc<dyn CryptFilter>| BTreeMap::from([(b"StdCF".to_vec(), f)]);
    let key = [7u8; 32];
    let version = match method {
        Method::Rc4 => EncryptionVersion::V2 {
            document: &doc,
            owner_password: "owner",
            user_password: "user",
            key_length: 128,
            permissions: Permissions::all(),
        },
        Method::Aes128 => EncryptionVersion::V4 {
            document: &doc,
            encrypt_metadata: true,
            crypt_filters: filters(Arc::new(Aes128CryptFilter)),
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: "owner",
            user_password: "user",
            permissions: Permissions::all(),
        },
        Method::Aes256 => EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters: filters(Arc::new(Aes256CryptFilter)),
            file_encryption_key: &key,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: "owner",
            user_password: "user",
            permissions: Permissions::all(),
        },
    };
    let state = EncryptionState::try_from(version).unwrap();
    doc.encrypt(&state).unwrap();
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();
    data
}

fn hayro(data: &[u8], pw: &str) -> Result<usize, PasswordError> {
    open_hayro_with_password(data.to_vec(), Zeroizing::new(pw.into()), &Limits::default())
        .map(|p| p.pages().len())
}

fn lopdf_pages(data: &[u8], pw: &str) -> Result<usize, PasswordError> {
    open_lopdf_with_password(data, Zeroizing::new(pw.into()), &Limits::default())
        .map(|d| d.get_pages().len())
}

#[test]
fn encrypted_user_and_owner_password_open_every_method() {
    for m in [Method::Rc4, Method::Aes128, Method::Aes256] {
        let data = encrypted(m);
        for pw in ["user", "owner"] {
            assert_eq!(hayro(&data, pw), Ok(1), "hayro {pw}");
            assert_eq!(lopdf_pages(&data, pw), Ok(1), "lopdf {pw}");
        }
    }
}

#[test]
fn encrypted_missing_or_empty_password_is_required() {
    for m in [Method::Rc4, Method::Aes128, Method::Aes256] {
        let data = encrypted(m);
        assert_eq!(hayro(&data, ""), Err(PasswordError::Required));
        assert_eq!(lopdf_pages(&data, ""), Err(PasswordError::Required));
    }
}

#[test]
fn encrypted_wrong_password_is_wrong() {
    for m in [Method::Rc4, Method::Aes128, Method::Aes256] {
        let data = encrypted(m);
        for pw in ["nope", "USER", "user "] {
            assert_eq!(hayro(&data, pw), Err(PasswordError::Wrong), "{pw}");
            assert_eq!(lopdf_pages(&data, pw), Err(PasswordError::Wrong), "{pw}");
        }
    }
}

#[test]
fn encrypted_errors_never_show_the_password() {
    let data = encrypted(Method::Rc4);
    let e = hayro(&data, "s3cret-pw").unwrap_err();
    let text = format!("{e} {e:?}");
    assert!(!text.contains("s3cret"));
}

#[test]
fn encrypted_other_failures_stay_distinct() {
    assert_eq!(
        hayro(b"not a pdf", "x"),
        Err(PasswordError::Open(ppew_pdfcore::load::OpenError::Invalid))
    );
}

// ---- PD-M2-5b: 権限 ----

use ppew_pdfcore::load::{Access, OpenError, access, permissions};

/// ページなしの暗号化文書を、権限を指定して作る。
fn with_perms(perms: Permissions, method: Method) -> Vec<u8> {
    with_user("user", perms, method)
}

/// 利用者パスワードを選べる版。
fn with_user(user: &str, perms: Permissions, method: Method) -> Vec<u8> {
    let mut doc = lopdf::Document::with_version("1.7");
    let pages = doc.new_object_id();
    doc.objects.insert(
        pages,
        dictionary! { "Type" => "Pages", "Kids" => Vec::<lopdf::Object>::new(), "Count" => 0 }
            .into(),
    );
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", root);
    let id = lopdf::Object::string_literal("0123456789abcdef");
    doc.trailer.set("ID", vec![id.clone(), id]);
    let key = [7u8; 32];
    let version = match method {
        Method::Aes256 => EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters: BTreeMap::from([(
                b"StdCF".to_vec(),
                Arc::new(Aes256CryptFilter) as Arc<dyn CryptFilter>,
            )]),
            file_encryption_key: &key,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: "owner",
            user_password: user,
            permissions: perms,
        },
        Method::Aes128 => EncryptionVersion::V4 {
            document: &doc,
            encrypt_metadata: true,
            crypt_filters: BTreeMap::from([(
                b"StdCF".to_vec(),
                Arc::new(Aes128CryptFilter) as Arc<dyn CryptFilter>,
            )]),
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: "owner",
            user_password: user,
            permissions: perms,
        },
        Method::Rc4 => EncryptionVersion::V2 {
            document: &doc,
            owner_password: "owner",
            user_password: user,
            key_length: 128,
            permissions: perms,
        },
    };
    let state = EncryptionState::try_from(version).unwrap();
    doc.encrypt(&state).unwrap();
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();
    data
}

fn acc(data: &[u8], pw: &str) -> Result<Access, PasswordError> {
    access(data, Zeroizing::new(pw.into()), &Limits::default())
}

#[test]
fn encrypted_permission_bits_are_read_one_by_one() {
    let cases = [
        (Permissions::PRINTABLE, "print"),
        (Permissions::MODIFIABLE, "edit"),
        (Permissions::COPYABLE, "copy"),
        (Permissions::ANNOTABLE, "annotate"),
        (Permissions::FILLABLE, "fill_forms"),
        (Permissions::COPYABLE_FOR_ACCESSIBILITY, "extract"),
        (Permissions::ASSEMBLABLE, "assemble"),
    ];
    for m in [Method::Rc4, Method::Aes256] {
        for (bit, name) in cases {
            // その1つだけ許可
            let p = permissions(&with_perms(bit, m), &Limits::default()).unwrap();
            let on = [
                ("print", p.print),
                ("edit", p.edit),
                ("copy", p.copy),
                ("annotate", p.annotate),
                ("fill_forms", p.fill_forms),
                ("extract", p.extract),
                ("assemble", p.assemble),
            ];
            for (n, v) in on {
                assert_eq!(v, n == name, "{n} when only {name}");
            }
        }
    }
}

#[test]
fn encrypted_unencrypted_pdf_allows_everything() {
    let mut doc = lopdf::Document::with_version("1.7");
    let pages = doc.add_object(
        dictionary! { "Type" => "Pages", "Kids" => Vec::<lopdf::Object>::new(), "Count" => 0 },
    );
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", root);
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();
    let p = permissions(&data, &Limits::default()).unwrap();
    assert!(p.can_edit() && p.print && p.copy && p.extract);
    let a = acc(&data, "").unwrap();
    assert!(a.owner && !a.needs_owner_password);
}

#[test]
fn encrypted_owner_gets_all_user_follows_p() {
    for m in [Method::Rc4, Method::Aes256] {
        let data = with_perms(Permissions::PRINTABLE | Permissions::COPYABLE, m);
        let user = acc(&data, "user").unwrap();
        assert!(!user.owner && user.needs_owner_password);
        assert!(user.permissions.print && user.permissions.copy && !user.permissions.edit);
        let owner = acc(&data, "owner").unwrap();
        assert!(owner.owner && !owner.needs_owner_password && owner.permissions.can_edit());
        assert_eq!(acc(&data, "").unwrap_err(), PasswordError::Required);
        assert_eq!(acc(&data, "x").unwrap_err(), PasswordError::Wrong);
    }
}

#[test]
fn encrypted_user_with_full_edit_rights_needs_no_owner_password() {
    let all = Permissions::MODIFIABLE
        | Permissions::ANNOTABLE
        | Permissions::FILLABLE
        | Permissions::ASSEMBLABLE;
    let data = with_perms(all, Method::Rc4);
    assert!(!acc(&data, "user").unwrap().needs_owner_password);
    let data = with_perms(all - Permissions::ASSEMBLABLE, Method::Rc4);
    assert!(acc(&data, "user").unwrap().needs_owner_password);
}

#[test]
fn encrypted_permissions_reject_garbage() {
    assert_eq!(
        permissions(b"not a pdf", &Limits::default()),
        Err(OpenError::Invalid)
    );
}

// ---- PD-M2-5d: mutants の取りこぼし ----

#[test]
fn encrypted_error_messages_are_fixed_and_hide_the_password() {
    use ppew_pdfcore::load::OpenError;
    assert_eq!(PasswordError::Required.to_string(), "パスワードが必要です");
    assert_eq!(PasswordError::Wrong.to_string(), "パスワードが違います");
    assert_eq!(
        PasswordError::Open(OpenError::Invalid).to_string(),
        "このファイルは開けません"
    );
    let data = encrypted(Method::Rc4);
    let e = hayro(&data, "s3cret-pw").unwrap_err();
    assert_eq!(e.to_string(), "パスワードが違います");
}

#[test]
fn encrypted_permissions_input_limit_is_exact() {
    let data = encrypted(Method::Rc4);
    let at = Limits {
        max_input_bytes: data.len(),
        ..Limits::default()
    };
    assert!(permissions(&data, &at).is_ok());
    assert!(access(&data, Zeroizing::new("user".into()), &at).is_ok());
    let over = Limits {
        max_input_bytes: data.len() - 1,
        ..Limits::default()
    };
    assert_eq!(
        permissions(&data, &over),
        Err(OpenError::TooLarge(ppew_pdfcore::load::Limit::Input))
    );
}

#[test]
fn encrypted_attachment_extracts_decrypted_bytes() {
    use ppew_pdfcore::attachments::{AttachmentOptions, attachments, extract};
    for m in [Method::Rc4, Method::Aes128, Method::Aes256] {
        let data = encrypted_with_attachment(m);
        let doc =
            open_lopdf_with_password(&data, Zeroizing::new("user".into()), &Limits::default())
                .expect("open");
        let o = AttachmentOptions::default();
        let v = attachments(&doc, &o).expect("list");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "secret.txt");
        assert_eq!(
            extract(&doc, &v[0], &o).expect("extract"),
            b"top secret body"
        );
    }
}

#[test]
fn encrypted_read_helpers_decrypt_outline_actions_attachments() {
    use ppew_pdfcore::actions::ActionOptions;
    use ppew_pdfcore::attachments::AttachmentOptions;
    use ppew_pdfcore::load::{
        extract_attachment_with_password as ext, read_actions_with_password as acts,
        read_attachments_with_password as atts, read_outline_with_password as out,
    };
    use ppew_pdfcore::outline::OutlineOptions;
    let l = Limits::default();
    let pw = |s: &str| Zeroizing::new(s.to_string());
    for m in [Method::Rc4, Method::Aes128, Method::Aes256] {
        let d = encrypted_with_attachment(m);
        let o = out(&d, pw("user"), &l, &OutlineOptions::default()).expect("outline");
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].title, "Chapter");
        assert_eq!(o[0].page, Some(0));
        let a = acts(&d, pw("owner"), &l, &ActionOptions::default()).expect("actions");
        assert!(!a.is_empty());
        let ao = AttachmentOptions::default();
        let v = atts(&d, pw("user"), &l, &ao).expect("atts");
        assert_eq!(v[0].name, "secret.txt");
        assert_eq!(
            ext(&d, pw("user"), &l, &v[0], &ao).expect("x"),
            b"top secret body"
        );
        assert_eq!(
            out(&d, pw(""), &l, &OutlineOptions::default()),
            Err(PasswordError::Required)
        );
        assert_eq!(atts(&d, pw("bad"), &l, &ao), Err(PasswordError::Wrong));
        assert_eq!(
            acts(&d, pw("bad"), &l, &ActionOptions::default()),
            Err(PasswordError::Wrong)
        );
    }
}

/// 利用者パスワードが空だと lopdf が勝手に復号するが、権限は /P のまま（SPEC:148）。
#[test]
fn encrypted_empty_user_password_keeps_the_restrictions() {
    for method in [Method::Rc4, Method::Aes128, Method::Aes256] {
        let data = with_user("", Permissions::PRINTABLE, method);
        let p = permissions(&data, &Limits::default()).unwrap();
        assert!(p.print && !p.edit && !p.annotate && !p.can_edit(), "{p:?}");
        let user = acc(&data, "").unwrap();
        assert!(!user.owner && user.needs_owner_password);
        assert_eq!(user.permissions, p);
        let owner = acc(&data, "owner").unwrap();
        assert!(owner.owner && !owner.needs_owner_password && owner.permissions.can_edit());
        assert_eq!(acc(&data, "x").unwrap_err(), PasswordError::Wrong);
    }
}
