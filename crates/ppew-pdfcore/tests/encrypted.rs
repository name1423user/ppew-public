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
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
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
