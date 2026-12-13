//! 電子署名の作成（PD-M1-5a、AC-010）。証明書は毎回テストの中で自作し、コミットしない（D-124）。
//! パスワードも毎回乱数で作る。

#![allow(dead_code)]

#[path = "fixtures.rs"]
mod fx;

use cms::content_info::ContentInfo;
use cms::signed_data::SignedData;
use lopdf::{Document, Object};
use p12_keystore::rand::TryRng;
use p12_keystore::rand::rngs::SysRng;
use p12_keystore::{
    Certificate as P12Cert, EncryptionAlgorithm, KeyStore, KeyStoreEntry, PrivateKey,
    PrivateKeyChain,
};
use p256::ecdsa::signature::Verifier;
use p256::elliptic_curve::Generate;
use p256::pkcs8::EncodePrivateKey;
use ppew_pdfcore::load::{Limit, Limits, OpenError, open_hayro, open_lopdf};
use ppew_pdfcore::save::{Annotation, AnnotationKind, append_annotation};
use ppew_pdfcore::sign::{
    SignError, SignRequest, SignTime, SignatureInfo, SignatureStatus, sign_pdf, verify_signatures,
    verify_signatures_with_roots,
};
use sha2::{Digest, Sha256};
use x509_cert::Certificate;
use x509_cert::builder::{Builder, CertificateBuilder, profile};
use x509_cert::der::{Decode, Encode, referenced::OwnedToRef};
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::SubjectPublicKeyInfoOwned;
use x509_cert::time::Validity;
use zeroize::Zeroizing;

fn random_password() -> String {
    let mut b = [0u8; 12];
    SysRng.try_fill_bytes(&mut b).unwrap();
    b.iter().map(|x| format!("{x:02x}")).collect()
}

struct Made {
    p12: Vec<u8>,
    password: String,
    key: p256::ecdsa::SigningKey,
    cert: Vec<u8>,
}

fn make_p12(algorithm: EncryptionAlgorithm) -> Made {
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
        [P12Cert::from_der(&cert.to_der().unwrap()).unwrap()],
    );
    let mut store = KeyStore::new();
    store.add_entry("signer", KeyStoreEntry::PrivateKeyChain(chain));
    let password = random_password();
    let p12 = store
        .writer(&password)
        .encryption_algorithm(algorithm)
        .write()
        .unwrap();
    Made {
        p12,
        password,
        key,
        cert: cert.to_der().unwrap(),
    }
}

const TIME: SignTime = SignTime {
    year: 2026,
    month: 12,
    day: 12,
    hour: 9,
    minute: 30,
    second: 5,
};

fn request<'a>(m: &'a Made, field: Option<&'a str>) -> SignRequest<'a> {
    SignRequest {
        p12: &m.p12,
        password: Zeroizing::new(m.password.clone()),
        page: 0,
        rect: [50.0, 500.0, 250.0, 560.0],
        field,
        signer_name: "Test Signer (テスト)",
        time: TIME,
    }
}

/// 署名の辞書（`/V`）を読み、ByteRange・Contents の DER・ByteRange のハッシュを返す。
fn read_signature(saved: &[u8]) -> (Vec<i64>, Vec<u8>, Vec<u8>, Document) {
    let doc = open_lopdf(saved, "", &Limits::default()).unwrap();
    let af = doc
        .get_dictionary(doc.trailer.get(b"Root").unwrap().as_reference().unwrap())
        .unwrap()
        .get(b"AcroForm")
        .unwrap();
    let af = doc.dereference(af).unwrap().1.as_dict().unwrap();
    let mut found = None;
    for f in af.get(b"Fields").unwrap().as_array().unwrap() {
        let f = doc.get_dictionary(f.as_reference().unwrap()).unwrap();
        if let Ok(d) = f.get(b"V").and_then(|v| doc.dereference(v)).map(|(_, o)| o)
            && let Ok(d) = d.as_dict()
        {
            found = Some(d.clone());
        }
    }
    let sig = found.expect("署名つきの欄");
    let range: Vec<i64> = sig
        .get(b"ByteRange")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o.as_i64().unwrap())
        .collect();
    let contents = match sig.get(b"Contents").unwrap() {
        Object::String(s, _) => s.clone(),
        _ => panic!("Contents"),
    };
    let r = |i: usize| usize::try_from(range[i]).unwrap();
    let digest = Sha256::new()
        .chain_update(&saved[r(0)..r(0) + r(1)])
        .chain_update(&saved[r(2)..r(2) + r(3)])
        .finalize()
        .to_vec();
    (range, contents, digest, doc)
}

/// DER の先頭の長さだけ切り出す（後ろは 0 の詰め物）。
fn der_prefix(b: &[u8]) -> &[u8] {
    assert_eq!(b[0], 0x30);
    let n = usize::from(b[1] & 0x7f);
    let len = if b[1] < 0x80 {
        usize::from(b[1])
    } else {
        b[2..2 + n]
            .iter()
            .fold(0, |a, &x| (a << 8) | usize::from(x))
    };
    &b[..2 + if b[1] < 0x80 { 0 } else { n } + len]
}

/// ByteRange の外が1か所（Contents）だけで、その外側が全部あること、CMS が読めてダイジェストが合うこと。
fn check(original: &[u8], saved: &[u8], made: &Made) {
    assert_eq!(&saved[..original.len()], original, "先頭が元と同じ");
    open_hayro(saved.to_vec(), "", &Limits::default()).expect("hayro");
    let (range, contents, digest, _) = read_signature(saved);
    assert_eq!(range[0], 0);
    assert_eq!(range[2] + range[3], saved.len() as i64, "最後まで覆う");
    assert!(range[1] > original.len() as i64);
    // 穴は `<` から `>` まで
    assert_eq!(saved[range[1] as usize], b'<');
    assert_eq!(saved[range[2] as usize - 1], b'>');
    assert_eq!(
        (range[2] - range[1]) as usize,
        contents.len() * 2 + 2,
        "穴の大きさが Contents と同じ"
    );

    let der = der_prefix(&contents);
    let info = ContentInfo::from_der(der).unwrap();
    let signed: SignedData = info.content.decode_as().unwrap();
    assert!(signed.encap_content_info.econtent.is_none(), "detached");
    assert_eq!(signed.certificates.as_ref().unwrap().0.len(), 1);
    let si = signed.signer_infos.0.get(0).unwrap();
    let attrs = si.signed_attrs.as_ref().unwrap();
    let md = attrs
        .iter()
        .find(|a| a.oid.to_string() == "1.2.840.113549.1.9.4")
        .unwrap();
    let md = md
        .values
        .get(0)
        .unwrap()
        .decode_as::<x509_cert::der::asn1::OctetString>()
        .unwrap();
    assert_eq!(
        md.as_bytes(),
        digest.as_slice(),
        "ダイジェストが ByteRange と一致"
    );
    assert!(
        attrs
            .iter()
            .any(|a| a.oid.to_string() == "1.2.840.113549.1.9.5")
    );
    // 署名そのものを証明書の公開鍵で確かめる。
    let sig = p256::ecdsa::DerSignature::try_from(si.signature.as_bytes()).unwrap();
    made.key
        .verifying_key()
        .verify(&attrs.to_der().unwrap(), &sig)
        .expect("署名が正しい");
    let cert: &Certificate = match &signed.certificates.as_ref().unwrap().0.get(0).unwrap() {
        cms::cert::CertificateChoices::Certificate(c) => c,
        _ => panic!(),
    };
    let _ = cert
        .tbs_certificate()
        .subject_public_key_info()
        .owned_to_ref();
}

#[test]
fn signature_into_an_existing_field() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let original = fx::form_with_sig_field();
    let saved = sign_pdf(&original, request(&made, Some("sign")), &Limits::default()).unwrap();
    check(&original, &saved, &made);
    // 外部ツール（pdfsig）で確かめる用。置き場を指定したときだけ書く。
    if let Ok(dir) = std::env::var("PPEW_WRITE_SIGNED_PDF") {
        std::fs::write(
            std::path::Path::new(&dir).join("signed_existing.pdf"),
            &saved,
        )
        .unwrap();
    }
    // 欄は増えず、/V が入り、見た目がある
    let (_, _, _, doc) = read_signature(&saved);
    let page = doc.get_pages()[&1];
    assert_eq!(doc.get_page_annotations(page).unwrap().len(), 3);
    let sigflags = doc
        .get_dictionary(doc.trailer.get(b"Root").unwrap().as_reference().unwrap())
        .unwrap()
        .get(b"AcroForm")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"SigFlags")
        .unwrap()
        .as_i64()
        .unwrap();
    assert_eq!(sigflags, 3);
    // もう署名された欄には署名できない
    assert_eq!(
        sign_pdf(&saved, request(&made, Some("sign")), &Limits::default()),
        Err(SignError::NoField)
    );
}

#[test]
fn signature_into_a_new_field_in_every_fixture_shape() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    for original in [fx::text_en(), fx::annotations(), fx::form_with_sig_field()] {
        let saved = sign_pdf(&original, request(&made, None), &Limits::default()).unwrap();
        check(&original, &saved, &made);
        let doc = open_lopdf(&saved, "", &Limits::default()).unwrap();
        let before = open_lopdf(&original, "", &Limits::default()).unwrap();
        let n = |d: &Document| {
            d.get_page_annotations(d.get_pages()[&1])
                .map(|a| a.len())
                .unwrap_or(0)
        };
        assert_eq!(n(&doc), n(&before) + 1);
    }
    // 2つ目の署名（別の欄）。1つ目の署名の ByteRange の外は変わらない。
    let first = sign_pdf(&fx::text_en(), request(&made, None), &Limits::default()).unwrap();
    let second = sign_pdf(&first, request(&made, None), &Limits::default()).unwrap();
    assert_eq!(&second[..first.len()], first.as_slice());
    open_hayro(second, "", &Limits::default()).unwrap();
}

#[test]
fn signature_with_the_old_pfx_encryption() {
    let made = make_p12(EncryptionAlgorithm::PbeWithShaAnd3KeyTripleDesCbc);
    let original = fx::text_en();
    let saved = sign_pdf(&original, request(&made, None), &Limits::default()).unwrap();
    check(&original, &saved, &made);
}

#[test]
fn signature_rejects_a_wrong_password_and_bad_inputs() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let l = Limits::default();
    let pdf = fx::form_with_sig_field();
    let mut req = request(&made, None);
    req.password = Zeroizing::new(format!("{}x", made.password));
    assert_eq!(sign_pdf(&pdf, req, &l), Err(SignError::Certificate));
    // p12 でない・空
    let mut req = request(&made, None);
    req.p12 = b"not a p12";
    assert_eq!(sign_pdf(&pdf, req, &l), Err(SignError::Certificate));
    // 欄が無い・Sig でない欄
    assert_eq!(
        sign_pdf(&pdf, request(&made, Some("nothing")), &l),
        Err(SignError::NoField)
    );
    assert_eq!(
        sign_pdf(&pdf, request(&made, Some("name")), &l),
        Err(SignError::NoField)
    );
    // ページが無い
    let mut req = request(&made, None);
    req.page = 1;
    assert_eq!(sign_pdf(&pdf, req, &l), Err(SignError::NoPage));
    // 値が不正
    let mut req = request(&made, None);
    req.rect[0] = f32::NAN;
    assert_eq!(sign_pdf(&pdf, req, &l), Err(SignError::Invalid));
    let mut req = request(&made, None);
    req.time.month = 13;
    assert_eq!(sign_pdf(&pdf, req, &l), Err(SignError::Invalid));
    // PDF が壊れている・PDF でない
    assert!(sign_pdf(b"%PDF-1.7 broken", request(&made, None), &l).is_err());
    assert_eq!(
        sign_pdf(b"hello", request(&made, None), &l),
        Err(SignError::Unsupported)
    );
}

#[test]
fn signature_limits_are_exact() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let pdf = fx::text_en();
    let at = Limits {
        max_p12_bytes: made.p12.len(),
        max_signer_certs: 1,
        ..Limits::default()
    };
    assert!(sign_pdf(&pdf, request(&made, None), &at).is_ok());
    let over = Limits {
        max_p12_bytes: made.p12.len() - 1,
        ..at.clone()
    };
    assert_eq!(
        sign_pdf(&pdf, request(&made, None), &over),
        Err(SignError::TooLarge(Limit::Input))
    );
    let over = Limits {
        max_signer_certs: 0,
        ..at.clone()
    };
    assert_eq!(
        sign_pdf(&pdf, request(&made, None), &over),
        Err(SignError::TooLarge(Limit::Objects))
    );
    let tiny = Limits {
        max_input_bytes: pdf.len() - 1,
        ..at
    };
    assert_eq!(
        sign_pdf(&pdf, request(&made, None), &tiny),
        Err(SignError::Open(OpenError::TooLarge(Limit::Input)))
    );
}

#[test]
fn signature_with_an_rsa_key() {
    use p12_keystore::rand::rngs::SysRng;
    use rsa::pkcs8::EncodePrivateKey;
    let rsa_key = rsa::PrivateKey::new(&mut SysRng, 2048).unwrap();
    let signer = rsa::pkcs1v15::SigningKey::<Sha256>::new(rsa_key.clone());
    let spki = SubjectPublicKeyInfoOwned::from_key(&rsa_key.to_public_key()).unwrap();
    let cert = CertificateBuilder::new(
        profile::cabf::Root::new(false, "CN=Test RSA,O=PPEW Test,C=JP".parse().unwrap()).unwrap(),
        SerialNumber::from(7u32),
        Validity::from_now(std::time::Duration::from_secs(3600)).unwrap(),
        spki,
    )
    .unwrap()
    .build::<_, rsa::pkcs1v15::Signature>(&signer)
    .unwrap();
    let chain = PrivateKeyChain::new(
        "id",
        PrivateKey::from_der(rsa_key.to_pkcs8_der().unwrap().as_bytes()).unwrap(),
        [P12Cert::from_der(&cert.to_der().unwrap()).unwrap()],
    );
    let mut store = KeyStore::new();
    store.add_entry("signer", KeyStoreEntry::PrivateKeyChain(chain));
    let password = random_password();
    let p12 = store.writer(&password).write().unwrap();
    let original = fx::text_en();
    let req = SignRequest {
        p12: &p12,
        password: Zeroizing::new(password),
        page: 0,
        rect: [0.0, 0.0, 0.0, 0.0],
        field: None,
        signer_name: "rsa",
        time: TIME,
    };
    let saved = sign_pdf(&original, req, &Limits::default()).unwrap();
    assert_eq!(&saved[..original.len()], original.as_slice());
    let (_, contents, digest, _) = read_signature(&saved);
    let signed: SignedData = ContentInfo::from_der(der_prefix(&contents))
        .unwrap()
        .content
        .decode_as()
        .unwrap();
    assert_eq!(
        signed
            .signer_infos
            .0
            .get(0)
            .unwrap()
            .signature_algorithm
            .oid
            .to_string(),
        "1.2.840.113549.1.1.11",
        "sha256WithRSAEncryption"
    );
    assert_eq!(digest.len(), 32);
}

/// 署名の後に注釈を追記保存した PDF を書き出す（pdfsig 用、PD-M1-5c）。置き場を指定したときだけ書く。
#[test]
fn write_signed_then_annotated_for_external_tools() {
    use ppew_pdfcore::save::{Annotation, AnnotationKind, append_annotation};
    let Ok(dir) = std::env::var("PPEW_WRITE_SIGNED_PDF") else {
        return;
    };
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let l = Limits::default();
    let signed = sign_pdf(&fx::form_with_sig_field(), request(&made, Some("sign")), &l).unwrap();
    let a = Annotation {
        kind: AnnotationKind::Note,
        page: 0,
        rect: [300.0, 600.0, 320.0, 620.0],
        contents: "note".into(),
        color: [1.0, 1.0, 0.0],
    };
    let out = append_annotation(&signed, &a, &l).unwrap();
    assert!(out.starts_with(&signed));
    let d = std::path::Path::new(&dir);
    std::fs::write(d.join("signed_existing.pdf"), &signed).unwrap();
    std::fs::write(d.join("signed_then_annotated.pdf"), &out).unwrap();
}

// ---- 既存の署名の検証（PD-M1-5b、AC-011）----

fn verify_trusting(saved: &[u8], made: &Made) -> Vec<SignatureInfo> {
    verify_signatures_with_roots(saved, &Limits::default(), &[&made.cert]).unwrap()
}

fn statuses(v: &[SignatureInfo]) -> Vec<SignatureStatus> {
    v.iter().map(|i| i.status).collect()
}

fn replace(data: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let i = data.windows(from.len()).position(|w| w == from).unwrap();
    let mut out = data.to_vec();
    out[i..i + to.len()].copy_from_slice(to);
    out
}

#[test]
fn verify_valid_signature_names_the_signer_and_time() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let saved = sign_pdf(&fx::text_en(), request(&made, None), &Limits::default()).unwrap();
    let v = verify_trusting(&saved, &made);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].status, SignatureStatus::Valid);
    assert_eq!(v[0].signer.as_deref(), Some("Test Signer"));
    assert_eq!(v[0].time, Some(TIME));
    assert_eq!(v[0].field.as_deref(), Some("Signature1"));
    // 信頼する根が無ければ、署名は正しくても確認できない。
    let v = verify_signatures(&saved, &Limits::default()).unwrap();
    assert_eq!(statuses(&v), [SignatureStatus::Unverifiable]);
    assert_eq!(v[0].signer.as_deref(), Some("Test Signer"));
    // 署名の無い PDF は空。
    assert!(
        verify_signatures(&fx::text_en(), &Limits::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn verify_detects_a_changed_byte_and_a_later_append() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let saved = sign_pdf(&fx::text_en(), request(&made, None), &Limits::default()).unwrap();
    let changed = replace(&saved, b"quick", b"quack");
    assert_eq!(
        statuses(&verify_trusting(&changed, &made)),
        [SignatureStatus::Modified]
    );
    // 署名の後に注釈を追記保存すると、範囲の外ができる。
    let note = Annotation {
        kind: AnnotationKind::Note,
        page: 0,
        rect: [10.0, 10.0, 30.0, 30.0],
        contents: "memo".into(),
        color: [1.0, 1.0, 0.0],
    };
    let appended = append_annotation(&saved, &note, &Limits::default()).unwrap();
    let v = verify_trusting(&appended, &made);
    assert_eq!(statuses(&v), [SignatureStatus::Modified]);
    assert_eq!(v[0].signer.as_deref(), Some("Test Signer"));
}

#[test]
fn verify_detects_a_forged_signature_value() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let saved = sign_pdf(&fx::text_en(), request(&made, None), &Limits::default()).unwrap();
    let (range, contents, _, _) = read_signature(&saved);
    // 署名値（DER の最後の方）を1か所変える。ダイジェストは合うので、署名値の検証で落ちる。
    let at = range[1] as usize + 1 + 2 * (der_prefix(&contents).len() - 8);
    let mut forged = saved.clone();
    forged[at] = if forged[at] == b'0' { b'1' } else { b'0' };
    assert_eq!(
        statuses(&verify_trusting(&forged, &made)),
        [SignatureStatus::Modified]
    );
}

#[test]
fn verify_unreadable_signatures_are_unverifiable() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let saved = sign_pdf(&fx::text_en(), request(&made, None), &Limits::default()).unwrap();
    let (range, _, _, _) = read_signature(&saved);
    let start = range[1] as usize + 1;
    // Contents の先頭を壊す（DER でなくなる）。
    let mut broken = saved.clone();
    broken[start..start + 4].copy_from_slice(b"FFFF");
    assert_eq!(
        statuses(&verify_trusting(&broken, &made)),
        [SignatureStatus::Unverifiable]
    );
    // Contents が全部 0
    let mut zeros = saved.clone();
    let end = range[2] as usize - 1;
    zeros[start..end].fill(b'0');
    assert_eq!(
        statuses(&verify_trusting(&zeros, &made)),
        [SignatureStatus::Unverifiable]
    );
    // ByteRange が範囲外
    let bad_range = replace(&saved, b"/ByteRange[0 ", b"/ByteRange[1 ");
    assert_eq!(
        statuses(&verify_trusting(&bad_range, &made)),
        [SignatureStatus::Unverifiable]
    );
    // 別の証明書では信頼できない
    let other = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    assert_eq!(
        statuses(&verify_trusting(&saved, &other)),
        [SignatureStatus::Unverifiable]
    );
}

#[test]
fn verify_two_signatures_in_order() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let first = sign_pdf(&fx::text_en(), request(&made, None), &Limits::default()).unwrap();
    assert_eq!(
        statuses(&verify_trusting(&first, &made)),
        [SignatureStatus::Valid]
    );
    let second = sign_pdf(&first, request(&made, None), &Limits::default()).unwrap();
    let v = verify_trusting(&second, &made);
    assert_eq!(
        statuses(&v),
        [SignatureStatus::Valid, SignatureStatus::Valid]
    );
    let mut names: Vec<_> = v.iter().map(|i| i.field.clone().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["Signature1", "Signature2"]);
    // 1つ目の署名の範囲を変えると、1つ目だけ変更あり。
    let changed = replace(&second, b"quick", b"quack");
    let v = verify_trusting(&changed, &made);
    let by = |n: &str| {
        v.iter()
            .find(|i| i.field.as_deref() == Some(n))
            .unwrap()
            .status
    };
    assert_eq!(by("Signature1"), SignatureStatus::Modified);
    assert_eq!(
        by("Signature2"),
        SignatureStatus::Modified,
        "2つ目の範囲も1つ目を含む"
    );
}

#[test]
fn verify_rsa_signature_and_limits() {
    use rsa::pkcs8::EncodePrivateKey;
    let rsa_key = rsa::PrivateKey::new(&mut SysRng, 2048).unwrap();
    let signer = rsa::pkcs1v15::SigningKey::<Sha256>::new(rsa_key.clone());
    let spki = SubjectPublicKeyInfoOwned::from_key(&rsa_key.to_public_key()).unwrap();
    let cert = CertificateBuilder::new(
        profile::cabf::Root::new(false, "CN=Test RSA,O=PPEW Test,C=JP".parse().unwrap()).unwrap(),
        SerialNumber::from(7u32),
        Validity::from_now(std::time::Duration::from_secs(3600)).unwrap(),
        spki,
    )
    .unwrap()
    .build::<_, rsa::pkcs1v15::Signature>(&signer)
    .unwrap();
    let cert_der = cert.to_der().unwrap();
    let chain = PrivateKeyChain::new(
        "id",
        PrivateKey::from_der(rsa_key.to_pkcs8_der().unwrap().as_bytes()).unwrap(),
        [P12Cert::from_der(&cert_der).unwrap()],
    );
    let mut store = KeyStore::new();
    store.add_entry("signer", KeyStoreEntry::PrivateKeyChain(chain));
    let password = random_password();
    let p12 = store.writer(&password).write().unwrap();
    let req = SignRequest {
        p12: &p12,
        password: Zeroizing::new(password),
        page: 0,
        rect: [0.0; 4],
        field: None,
        signer_name: "rsa",
        time: TIME,
    };
    let saved = sign_pdf(&fx::text_en(), req, &Limits::default()).unwrap();
    let l = Limits::default();
    let v = verify_signatures_with_roots(&saved, &l, &[&cert_der]).unwrap();
    assert_eq!(statuses(&v), [SignatureStatus::Valid]);
    assert_eq!(v[0].signer.as_deref(), Some("Test RSA"));
    // 上限: ちょうどは通り、1つ超えは断る。
    let (_, contents, _, _) = read_signature(&saved);
    let at = Limits {
        max_signature_bytes: contents.len(),
        max_signatures: 1,
        max_signer_certs: 1,
        ..l.clone()
    };
    assert!(verify_signatures(&saved, &at).is_ok());
    for over in [
        Limits {
            max_signature_bytes: contents.len() - 1,
            ..at.clone()
        },
        Limits {
            max_signatures: 0,
            ..at.clone()
        },
        Limits {
            max_signer_certs: 0,
            ..at.clone()
        },
    ] {
        assert!(matches!(
            verify_signatures(&saved, &over),
            Err(SignError::TooLarge(_))
        ));
    }
    assert_eq!(
        verify_signatures(
            &saved,
            &Limits {
                max_input_bytes: saved.len() - 1,
                ..l
            }
        ),
        Err(SignError::Open(OpenError::TooLarge(Limit::Input)))
    );
}
