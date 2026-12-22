//! 暗号化した PDF の保存の往復（PD-M5-4e9a、D-136）。暗号化と証明書はテストの中で自作し、コミットしない。
// V1（R2）と R5 は lopdf で非推奨だが、開く側の確認に要る。
#![allow(deprecated)]

use lopdf::encryption::crypt_filters::{Aes128CryptFilter, Aes256CryptFilter, CryptFilter};
use lopdf::{
    Document, EncryptionState, EncryptionVersion, Object, Permissions, Stream, dictionary,
};
use p12_keystore::{
    Certificate, EncryptionAlgorithm, KeyStore, KeyStoreEntry, PrivateKey, PrivateKeyChain,
};
use p256::elliptic_curve::Generate;
use p256::pkcs8::EncodePrivateKey;
use ppew_pdfcore::load::{
    Limits, OpenError, PasswordError, open_for_save_with_password, open_hayro_with_password,
    open_lopdf_with_password,
};
use ppew_pdfcore::model::{Entry, Model};
use ppew_pdfcore::pages::{PageDoc, PageError};
use ppew_pdfcore::save::{
    Annotation, AnnotationKind, SaveError, SaveRequest, append_image_stamp_with_password,
    append_ink_with_password, has_signatures_with_password, load_annotations_with_password,
    save_changes_with_password, save_document_with_password, save_form_values_with_password,
};
use ppew_pdfcore::sign::{
    SignError, SignRequest, SignTime, SignatureStatus, appended_after_signatures_with_password,
    sign_pdf_with_password, verify_signatures_with_password,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use x509_cert::builder::{Builder, CertificateBuilder, profile};
use x509_cert::der::Encode;
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::SubjectPublicKeyInfoOwned;
use x509_cert::time::Validity;
use zeroize::Zeroizing;

static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

#[derive(Clone, Copy, Debug)]
enum Method {
    R2,
    R3,
    R4Aes,
    R4Rc4,
    R6,
    R5,
    R4Identity,
}

const SUPPORTED: [Method; 5] = [
    Method::R2,
    Method::R3,
    Method::R4Aes,
    Method::R4Rc4,
    Method::R6,
];

/// 2ページ・文字欄 `name` 1つ。本文に目印を入れ、利用者 `user`・所有者 "owner" で暗号化する。
fn pdf(method: Method, user: &str, perms: Permissions) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let field = doc.new_object_id();
    let mut kids = Vec::new();
    for n in 0..2 {
        let content = doc.add_object(Stream::new(
            dictionary! {},
            format!("% SECRETBODY{n}\n0 0 10 10 re f").into_bytes(),
        ));
        let mut page = dictionary! {
            "Type" => "Page", "Parent" => pages,
            "MediaBox" => vec![0.into(), 0.into(), 600.into(), 700.into()],
            "Contents" => content,
        };
        if n == 0 {
            page.set("Annots", vec![Object::Reference(field)]);
        }
        kids.push(Object::Reference(doc.add_object(page)));
    }
    doc.objects.insert(
        field,
        dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx",
            "T" => Object::string_literal("name"),
            "Rect" => vec![50.into(), 600.into(), 250.into(), 620.into()],
            "DA" => Object::string_literal("/Helv 10 Tf 0 g"),
        }
        .into(),
    );
    doc.objects.insert(
        pages,
        dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => 2 }.into(),
    );
    let root = doc.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => pages,
        "AcroForm" => dictionary! { "Fields" => vec![Object::Reference(field)] },
    });
    let info = doc.add_object(dictionary! { "Title" => Object::string_literal("SECRETTITLE") });
    doc.trailer.set("Root", root);
    doc.trailer.set("Info", info);
    let id = Object::string_literal("0123456789abcdef");
    doc.trailer.set("ID", vec![id.clone(), id]);

    let filters = |f: Arc<dyn CryptFilter>| BTreeMap::from([(b"StdCF".to_vec(), f)]);
    let key = [7u8; 32];
    let v4 = |f: Arc<dyn CryptFilter>, name: &str| EncryptionVersion::V4 {
        document: &doc,
        encrypt_metadata: true,
        crypt_filters: filters(f),
        stream_filter: name.as_bytes().to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: "owner",
        user_password: user,
        permissions: perms,
    };
    let version = match method {
        Method::R2 => EncryptionVersion::V1 {
            document: &doc,
            owner_password: "owner",
            user_password: user,
            permissions: perms,
        },
        Method::R3 => EncryptionVersion::V2 {
            document: &doc,
            owner_password: "owner",
            user_password: user,
            key_length: 128,
            permissions: perms,
        },
        Method::R4Aes => v4(Arc::new(Aes128CryptFilter), "StdCF"),
        Method::R4Rc4 => v4(
            Arc::new(lopdf::encryption::crypt_filters::Rc4CryptFilter),
            "StdCF",
        ),
        Method::R4Identity => v4(Arc::new(Aes128CryptFilter), "Identity"),
        Method::R5 => EncryptionVersion::R5 {
            encrypt_metadata: true,
            crypt_filters: filters(Arc::new(Aes256CryptFilter)),
            file_encryption_key: &key,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: "owner",
            user_password: user,
            permissions: perms,
        },
        Method::R6 => EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters: filters(Arc::new(Aes256CryptFilter)),
            file_encryption_key: &key,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: "owner",
            user_password: user,
            permissions: perms,
        },
    };
    let state = EncryptionState::try_from(version).unwrap();
    doc.encrypt(&state).unwrap();
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();
    data
}

fn limits() -> Limits {
    Limits::default()
}

/// /Encrypt の辞書の /O /U /P /R と trailer の /ID。
fn crypt_entries(data: &[u8]) -> Vec<String> {
    let doc = Document::load_mem(data).unwrap();
    // 利用者パスワードが空の物は lopdf が復号して辞書を外すので、状態から作り直す。
    let d = match &doc.encryption_state {
        Some(state) => state.encode().unwrap(),
        None => doc.get_encrypted().unwrap().clone(),
    };
    let mut out: Vec<String> = ["O", "U", "P", "R"]
        .iter()
        .map(|k| format!("{:?}", d.get(k.as_bytes()).unwrap()))
        .collect();
    out.push(format!("{:?}", doc.trailer.get(b"ID").unwrap()));
    out
}

/// 暗号が残っていること（どの保存でも同じ）。
fn check_still_encrypted(orig: &[u8], out: &[u8], user: &str) {
    if !user.is_empty() {
        assert_eq!(
            open_lopdf_with_password(out, Zeroizing::new(String::new()), &limits()).map(drop),
            Err(PasswordError::Required)
        );
    }
    for pw in [user, "owner"] {
        let pw = || Zeroizing::new(pw.to_owned());
        let doc = open_lopdf_with_password(out, pw(), &limits()).expect("lopdf");
        assert!(doc.encryption_state.is_some());
        open_hayro_with_password(out.to_vec(), pw(), &limits()).expect("hayro");
    }
    assert_eq!(crypt_entries(orig), crypt_entries(out), "/O /U /P /R /ID");
    for mark in ["SECRET", "Test Signer"] {
        assert!(
            !out.windows(mark.len()).any(|w| w == mark.as_bytes()),
            "平文が出た: {mark}"
        );
    }
}

fn note(text: &str) -> Model {
    let mut m = Model::empty();
    m.annotations.push(Entry::new(Annotation {
        kind: AnnotationKind::Note,
        rect: [10.0, 10.0, 30.0, 30.0],
        contents: text.into(),
        ..Annotation::default()
    }));
    m
}

fn notes(data: &[u8], pw: &str) -> Vec<String> {
    load_annotations_with_password(data, pw, &limits())
        .unwrap()
        .into_iter()
        .map(|e| e.value.contents)
        .collect()
}

/// 保存した結果を、もう一度追記保存できる。
fn edit_again(out: &[u8], pw: &str) {
    let again = save_changes_with_password(out, &note("SECRETAGAIN"), pw, &limits()).unwrap();
    assert!(again.starts_with(out));
    assert!(notes(&again, pw).contains(&"SECRETAGAIN".to_owned()));
}

fn field_value(data: &[u8], pw: &str) -> String {
    let pw = Zeroizing::new(pw.to_owned());
    ppew_pdfcore::form::read_form_with_password(data, pw, &limits())
        .unwrap()
        .fields[0]
        .value
        .clone()
}

fn cert_p12() -> Vec<u8> {
    use p12_keystore::rand::rngs::SysRng;
    let key = p256::ecdsa::SigningKey::try_generate_from_rng(&mut SysRng).unwrap();
    let spki = SubjectPublicKeyInfoOwned::from_key(key.verifying_key()).unwrap();
    let subject: Name = "CN=Test Signer,O=PPEW Test,C=JP".parse().unwrap();
    let cert = CertificateBuilder::new(
        profile::cabf::Root::new(false, subject).unwrap(),
        SerialNumber::from(42u32),
        Validity::from_now(std::time::Duration::from_secs(3600)).unwrap(),
        spki,
    )
    .unwrap()
    .build::<_, p256::ecdsa::DerSignature>(&key)
    .unwrap();
    let chain = PrivateKeyChain::new(
        "id",
        PrivateKey::from_der(key.to_pkcs8_der().unwrap().as_bytes()).unwrap(),
        [Certificate::from_der(&cert.to_der().unwrap()).unwrap()],
    );
    let mut store = KeyStore::new();
    store.add_entry("signer", KeyStoreEntry::PrivateKeyChain(chain));
    store
        .writer("test-only")
        .encryption_algorithm(EncryptionAlgorithm::PbeWithHmacSha256AndAes256)
        .write()
        .unwrap()
}

fn request(p12: &[u8]) -> SignRequest<'_> {
    SignRequest {
        p12,
        password: Zeroizing::new("test-only".into()),
        page: 0,
        rect: [50.0, 500.0, 250.0, 560.0],
        field: None,
        signer_name: "Test Signer",
        time: SignTime {
            year: 2026,
            month: 12,
            day: 20,
            hour: 9,
            minute: 0,
            second: 0,
        },
        reason: Some("SECRETREASON".into()),
        location: None,
        contact: None,
        appearance_font: None,
        ink: None,
    }
}

/// 注釈・フォーム・署名・ページ回転・ページ削除を、それぞれ保存して開き直す。
fn round_trip(method: Method, user: &str, pw: &str, perms: Permissions) {
    let orig = pdf(method, user, perms);
    let l = limits();

    let doc = open_for_save_with_password(&orig, pw, &l).expect("開く");
    let state = doc.encryption_state.as_ref().expect("暗号の状態");
    assert!(
        state.encrypt_object_id().is_some(),
        "追記で /Encrypt を指せる"
    );

    // 注釈とフォーム（画面の保存の口）。
    let model = note("SECRETNOTE");
    let saved = save_document_with_password(
        SaveRequest::Append {
            data: &orig,
            model: &model,
            values: &[("name", "SECRETVALUE")],
            font: FONT,
        },
        pw,
        &l,
    )
    .expect("追記");
    let out = saved.bytes;
    assert!(!saved.signed);
    assert!(out.starts_with(&orig));
    check_still_encrypted(&orig, &out, user);
    assert_eq!(field_value(&out, pw), "SECRETVALUE");
    assert!(notes(&out, pw).contains(&"SECRETNOTE".to_owned()));
    edit_again(&out, pw);

    // フォームだけ。
    let out = save_form_values_with_password(&orig, &[("name", "SECRETONLY")], FONT, pw, &l)
        .expect("フォーム");
    assert!(out.starts_with(&orig));
    check_still_encrypted(&orig, &out, user);
    assert_eq!(field_value(&out, pw), "SECRETONLY");

    // 署名。
    let p12 = cert_p12();
    let out = sign_pdf_with_password(&orig, request(&p12), pw, &l).expect("署名");
    assert!(out.starts_with(&orig));
    check_still_encrypted(&orig, &out, user);
    let sigs = verify_signatures_with_password(&out, pw, &l).unwrap();
    assert_eq!(sigs.len(), 1);
    assert_eq!(sigs[0].status, SignatureStatus::ValidUntrusted);
    assert_eq!(
        appended_after_signatures_with_password(&out, pw, &l).unwrap(),
        [false]
    );
    assert!(has_signatures_with_password(&out, pw, &l).unwrap());
    edit_again(&out, pw);
    let mut pages = PageDoc::open_with_password(&out, pw, &l).expect("署名つきを開く");
    assert!(pages.invalidates_signatures());
    pages.rotate(&[0], 90).unwrap();

    // ページ回転・削除（書き直し保存）。
    for delete in [false, true] {
        let mut d = PageDoc::open_with_password(&orig, pw, &l).expect("ページ");
        if delete {
            d.delete(&[1]).unwrap();
        } else {
            d.rotate(&[0], 90).unwrap();
        }
        let out = d.into_bytes().expect("書き直し");
        check_still_encrypted(&orig, &out, user);
        let doc = open_lopdf_with_password(&out, Zeroizing::new(pw.into()), &l).unwrap();
        let pages = doc.get_pages();
        assert_eq!(pages.len(), if delete { 1 } else { 2 });
        let first = pages[&1];
        let rotate = doc
            .get_dictionary(first)
            .unwrap()
            .get(b"Rotate")
            .and_then(Object::as_i64)
            .unwrap_or(0);
        assert_eq!(rotate, if delete { 0 } else { 90 });
        let body = doc.get_page_content(first);
        assert!(body.windows(11).any(|w| w == b"SECRETBODY0"));
        edit_again(&out, pw);
    }
}

#[test]
fn encrypted_save_round_trip_with_owner_password() {
    for m in SUPPORTED {
        round_trip(m, "user", "owner", Permissions::PRINTABLE);
    }
}

#[test]
fn encrypted_save_round_trip_with_empty_user_password() {
    for m in SUPPORTED {
        round_trip(m, "", "owner", Permissions::PRINTABLE);
    }
}

#[test]
fn encrypted_save_round_trip_with_permitted_user_password() {
    for m in SUPPORTED {
        round_trip(m, "user", "user", Permissions::all());
    }
}

/// どの保存の口も書かずに断る。
fn assert_refused(data: &[u8], pw: &str, open: OpenError) {
    let l = limits();
    let save = Err(SaveError::Open(open));
    assert_eq!(save_changes_with_password(data, &note("x"), pw, &l), save);
    assert_eq!(
        save_form_values_with_password(data, &[("name", "x")], FONT, pw, &l),
        save
    );
    let p12 = cert_p12();
    assert_eq!(
        sign_pdf_with_password(data, request(&p12), pw, &l),
        Err(SignError::Open(open))
    );
    assert_eq!(
        PageDoc::open_with_password(data, pw, &l).map(drop),
        Err(PageError::Open(open))
    );
}

#[test]
fn encrypted_save_refuses_restricted_or_wrong_password() {
    for m in SUPPORTED {
        let data = pdf(m, "user", Permissions::PRINTABLE);
        for (pw, why) in [
            ("user", PasswordError::Required),
            ("", PasswordError::Required),
            ("bad", PasswordError::Wrong),
        ] {
            let got = open_for_save_with_password(&data, pw, &limits()).map(drop);
            assert_eq!(got, Err(why), "{m:?}");
            assert_refused(&data, pw, OpenError::Password);
        }
        // 利用者パスワードが空でも、制限は素通りできない。
        assert_refused(&pdf(m, "", Permissions::PRINTABLE), "", OpenError::Password);
    }
}

#[test]
fn encrypted_save_refuses_unsupported_methods() {
    for m in [Method::R5, Method::R4Identity] {
        let data = pdf(m, "user", Permissions::all());
        let got = open_for_save_with_password(&data, "owner", &limits()).map(drop);
        assert_eq!(got, Err(PasswordError::Open(OpenError::Invalid)), "{m:?}");
        assert_refused(&data, "owner", OpenError::Invalid);
    }
}

#[test]
fn encrypted_pages_are_not_merged_split_or_copied_out() {
    use ppew_pdfcore::merge_split::{merge, split_every};
    let l = limits();
    let data = pdf(Method::R6, "user", Permissions::all());
    let locked = PageDoc::open_with_password(&data, "owner", &l).unwrap();
    let refused = PageError::Open(OpenError::Password);
    assert_eq!(merge(&[&locked]).map(drop), Err(refused));
    assert_eq!(split_every(&locked, "a", 1).map(drop), Err(refused));
    let mut blank = Document::with_version("1.7");
    let pages = blank.new_object_id();
    let page = blank.add_object(dictionary! { "Type" => "Page", "Parent" => pages });
    blank.objects.insert(
        pages,
        dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into(),
    );
    let root = blank.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    blank.trailer.set("Root", root);
    let mut plain = Vec::new();
    blank.save_to(&mut plain).unwrap();
    let mut plain = PageDoc::open(&plain, &l).unwrap();
    assert_eq!(plain.insert_from(0, &locked, &[0]), Err(refused));
    // 抽出は同じ鍵で暗号化して出る。
    let out = locked.extract(&[0]).unwrap().into_bytes().unwrap();
    check_still_encrypted(&data, &out, "user");
}

/// 黒1画素の RGB の PNG（IHDR・無圧縮の IDAT・IEND。CRC は読む側が見ない）。
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\
\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0\0\0\0\0\
\0\0\0\x0fIDAT\x78\x01\x01\x04\0\xfb\xff\0\0\0\0\0\x04\0\x01\0\0\0\0\
\0\0\0\0IEND\0\0\0\0";

/// 1件ごとに開き直す保存（文字・スタンプ・変更・削除）と、手書き・画像もパスワードを落とさない。
#[test]
fn encrypted_save_every_annotation_path_keeps_the_password() {
    let (l, pw) = (limits(), "owner");
    let orig = pdf(Method::R6, "user", Permissions::PRINTABLE);
    let mut m = note("SECRETNOTE");
    for (kind, contents) in [
        (AnnotationKind::FreeText, "SECRETFREE"),
        (AnnotationKind::Stamp, "Draft"),
    ] {
        m.annotations.push(Entry::new(Annotation {
            kind,
            rect: [10.0, 100.0, 210.0, 130.0],
            contents: contents.into(),
            ..Annotation::default()
        }));
    }
    let out = save_changes_with_password(&orig, &m, pw, &l).expect("追加");
    check_still_encrypted(&orig, &out, "user");
    assert_eq!(notes(&out, pw).len(), 3);

    let mut m = Model::empty();
    m.annotations = load_annotations_with_password(&out, pw, &l).unwrap();
    m.annotations[0].value.contents = "SECRETCHANGED".into();
    m.annotations[0].mark_modified();
    m.annotations[1].mark_deleted();
    let out = save_changes_with_password(&out, &m, pw, &l).expect("変更と削除");
    check_still_encrypted(&orig, &out, "user");
    assert_eq!(notes(&out, pw), ["SECRETCHANGED", "Draft"]);

    let ink = Annotation {
        kind: AnnotationKind::Ink,
        ..Annotation::default()
    };
    let strokes = [vec![[10.0, 10.0], [20.0, 20.0]]];
    let out = append_ink_with_password(&out, &ink, &strokes, 1.0, 1.0, pw, &l).expect("手書き");
    let stamp = Annotation {
        kind: AnnotationKind::Stamp,
        rect: [10.0, 200.0, 60.0, 250.0],
        ..Annotation::default()
    };
    let out =
        append_image_stamp_with_password(&out, &stamp, PNG, false, 0.0, pw, &l).expect("画像");
    check_still_encrypted(&orig, &out, "user");
    assert_eq!(notes(&out, pw).len(), 4);
}
