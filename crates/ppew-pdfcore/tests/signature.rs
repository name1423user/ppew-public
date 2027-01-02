//! 電子署名の作成（PD-M1-5a、AC-010）。証明書は毎回テストの中で自作し、コミットしない（D-124）。
//! パスワードも毎回乱数で作る。

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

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
    SignError, SignRequest, SignTime, SignatureInfo, SignatureStatus, appended_after_signatures,
    sign_pdf, verify_signatures, verify_signatures_with_roots,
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
        reason: None,
        location: None,
        contact: None,
        appearance_font: None,
        ink: None,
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
        reason: None,
        location: None,
        contact: None,
        appearance_font: None,
        ink: None,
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
        ..Default::default()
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
    // 信頼する根が無ければ、署名は正しいが証明書は信頼されていない。
    let v = verify_signatures(&saved, &Limits::default()).unwrap();
    assert_eq!(statuses(&v), [SignatureStatus::ValidUntrusted]);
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
    let untrusted = |d: &[u8]| statuses(&verify_signatures(d, &Limits::default()).unwrap());
    assert_eq!(untrusted(&changed), [SignatureStatus::Modified]);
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
        ..Default::default()
    };
    let appended = append_annotation(&saved, &note, &Limits::default()).unwrap();
    assert_eq!(untrusted(&appended), [SignatureStatus::Appended]);
    // 署名した範囲が変わっていれば、追記があっても「変更あり」。
    let both = replace(&appended, b"quick", b"quack");
    assert_eq!(untrusted(&both), [SignatureStatus::Modified]);
    let v = verify_trusting(&appended, &made);
    assert_eq!(statuses(&v), [SignatureStatus::Appended]);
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
        [SignatureStatus::ValidUntrusted]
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
        reason: None,
        location: None,
        contact: None,
        appearance_font: None,
        ink: None,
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
    // ちょうどの上限でも検証される（`>` が `>=` になると確認できなくなる）。
    assert_eq!(
        statuses(&verify_signatures_with_roots(&saved, &at, &[&cert_der]).unwrap()),
        [SignatureStatus::Valid]
    );
    let over = Limits {
        max_signatures: 0,
        ..at.clone()
    };
    assert!(matches!(
        verify_signatures(&saved, &over),
        Err(SignError::TooLarge(_))
    ));
    // 署名ごとの上限（/Contents の大きさ・証明書の数）は、その署名だけ確認できないにする。
    for over in [
        Limits {
            max_signature_bytes: contents.len() - 1,
            ..at.clone()
        },
        Limits {
            max_signer_certs: 0,
            ..at.clone()
        },
    ] {
        assert_eq!(
            statuses(&verify_signatures_with_roots(&saved, &over, &[&cert_der]).unwrap()),
            [SignatureStatus::Unverifiable]
        );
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

// ---- mutants の取りこぼしを固定する（PD-M1-5d）----

use lopdf::Dictionary;
use ppew_pdfcore::load::OpenError as OErr;
use x509_cert::builder::profile::BuilderProfile;
use x509_cert::certificate::TbsCertificate;
use x509_cert::ext::Extension;
use x509_cert::spki::SubjectPublicKeyInfoRef;

struct Prof {
    issuer: Name,
    subject: Name,
}

impl BuilderProfile for Prof {
    fn get_issuer(&self, _: &Name) -> Name {
        self.issuer.clone()
    }
    fn get_subject(&self) -> Name {
        self.subject.clone()
    }
    fn build_extensions(
        &self,
        _: SubjectPublicKeyInfoRef<'_>,
        _: SubjectPublicKeyInfoRef<'_>,
        _: &TbsCertificate,
    ) -> x509_cert::builder::Result<Vec<Extension>> {
        Ok(Vec::new())
    }
}

fn name(s: &str) -> Name {
    s.parse().unwrap()
}

fn ec_key() -> p256::ecdsa::SigningKey {
    p256::ecdsa::SigningKey::try_generate_from_rng(&mut SysRng).unwrap()
}

/// P-256 の鍵 `key` の証明書を、`issuer_key`（P-256）で署名して作る。
fn ec_cert(
    subject: &Name,
    issuer: &Name,
    serial: u32,
    key: &p256::ecdsa::SigningKey,
    issuer_key: &p256::ecdsa::SigningKey,
) -> Vec<u8> {
    ec_cert_sn(subject, issuer, SerialNumber::from(serial), key, issuer_key)
}

fn ec_cert_sn(
    subject: &Name,
    issuer: &Name,
    serial: SerialNumber,
    key: &p256::ecdsa::SigningKey,
    issuer_key: &p256::ecdsa::SigningKey,
) -> Vec<u8> {
    CertificateBuilder::new(
        Prof {
            issuer: issuer.clone(),
            subject: subject.clone(),
        },
        serial,
        Validity::from_now(std::time::Duration::from_secs(3600)).unwrap(),
        SubjectPublicKeyInfoOwned::from_key(key.verifying_key()).unwrap(),
    )
    .unwrap()
    .build::<_, p256::ecdsa::DerSignature>(issuer_key)
    .unwrap()
    .to_der()
    .unwrap()
}

/// `key` を鍵、`certs`（先頭が本人）を鎖にした .p12。
fn p12_of(key: &p256::ecdsa::SigningKey, certs: &[Vec<u8>]) -> Made {
    let chain = PrivateKeyChain::new(
        "id",
        PrivateKey::from_der(key.to_pkcs8_der().unwrap().as_bytes()).unwrap(),
        certs.iter().map(|c| P12Cert::from_der(c).unwrap()),
    );
    let mut store = KeyStore::new();
    store.add_entry("signer", KeyStoreEntry::PrivateKeyChain(chain));
    let password = random_password();
    let p12 = store.writer(&password).write().unwrap();
    Made {
        p12,
        password,
        key: key.clone(),
        cert: certs[0].clone(),
    }
}

fn sign_new(made: &Made) -> Vec<u8> {
    sign_pdf(&fx::text_en(), request(made, None), &Limits::default()).unwrap()
}

fn find_object(doc: &Document, pick: impl Fn(&Object) -> bool) -> Option<&Object> {
    doc.objects.values().find(|o| pick(o))
}

fn is_sig_field(o: &Object) -> bool {
    o.as_dict()
        .is_ok_and(|d| d.get(b"FT").and_then(Object::as_name).ok() == Some(b"Sig"))
}

/// 署名の穴や /ByteRange の仮の値と同じ並びが、署名辞書より前の写し（ページ）や署名者名にあっても壊れない。
#[test]
fn signature_placeholders_elsewhere_do_not_confuse_the_patch() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let mut doc = Document::load_mem(&fx::text_en()).unwrap();
    let page = doc.page_iter().next().unwrap();
    let page = doc.get_dictionary_mut(page).unwrap();
    page.set("PPEWNumber", Object::string_literal("9999999999"));
    page.set(
        "PPEWHole",
        Object::String(vec![0; 12 * 1024], lopdf::StringFormat::Hexadecimal),
    );
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();
    let mut req = request(&made, None);
    req.signer_name = "9999999999";
    let signed = sign_pdf(&data, req, &Limits::default()).unwrap();
    assert_eq!(
        statuses(&verify_trusting(&signed, &made)),
        [SignatureStatus::Valid]
    );
}

#[test]
fn signature_refuses_encrypted_documents_even_with_an_empty_user_password() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let mut doc = Document::load_mem(&fx::text_en()).unwrap();
    let id = Object::string_literal("0123456789abcdef");
    doc.trailer.set("ID", vec![id.clone(), id]);
    let state = lopdf::EncryptionState::try_from(lopdf::EncryptionVersion::V2 {
        document: &doc,
        owner_password: "owner",
        user_password: "",
        key_length: 128,
        permissions: lopdf::Permissions::PRINTABLE,
    })
    .unwrap();
    doc.encrypt(&state).unwrap();
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();
    assert_eq!(
        sign_pdf(&data, request(&made, None), &Limits::default()),
        Err(SignError::Open(OpenError::Password))
    );
    // 注釈の追記も同じ。
    let note = Annotation {
        page: 0,
        kind: AnnotationKind::Highlight,
        rect: [1.0, 1.0, 9.0, 9.0],
        ..Default::default()
    };
    assert!(append_annotation(&data, &note, &Limits::default()).is_err());
    assert!(ppew_pdfcore::save::save_form_values(&data, &[], &[], &Limits::default()).is_err());
}

#[test]
fn verify_reports_what_was_appended_after_each_signature() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let l = Limits::default();
    let first = sign_new(&made);
    assert_eq!(appended_after_signatures(&first, &l), Ok(vec![false]));
    let second = sign_pdf(&first, request(&made, None), &l).unwrap();
    assert_eq!(
        appended_after_signatures(&second, &l),
        Ok(vec![true, false])
    );
}

#[test]
fn sign_error_messages_are_fixed() {
    let all = [
        (
            SignError::Certificate,
            "証明書を読めません。パスワードが違う可能性があります",
        ),
        (SignError::UnsupportedKey, "この種類の鍵では署名できません"),
        (SignError::TooLarge(Limit::Input), "証明書が大きすぎます"),
        (SignError::NoPage, "ページがありません"),
        (SignError::NoField, "署名できる署名欄がありません"),
        (SignError::Invalid, "署名の値が正しくありません"),
        (
            SignError::NoGlyph,
            "名前か理由に、同梱のフォントに無い字があります",
        ),
        (SignError::SignatureTooBig, "署名が大きすぎて入りません"),
        (SignError::Unsupported, "このファイルには署名できません"),
    ];
    for (e, s) in all {
        assert_eq!(e.to_string(), s);
    }
    let open = OErr::TooLarge(Limit::Input);
    assert!(!open.to_string().is_empty());
    assert_eq!(SignError::Open(open).to_string(), open.to_string());
}

#[test]
fn sign_rejects_each_invalid_date_field_alone() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let pdf = fx::text_en();
    let l = Limits::default();
    let bad: [fn(&mut SignTime); 11] = [
        |t| t.year = 1949,
        |t| t.year = 2050,
        |t| t.month = 0,
        |t| t.month = 13,
        |t| t.day = 0,
        |t| t.day = 32,
        |t| t.hour = 24,
        |t| t.minute = 60,
        |t| t.second = 60,
        |t| t.year = 0,
        |t| t.hour = 200,
    ];
    for f in bad {
        let mut req = request(&made, None);
        f(&mut req.time);
        assert_eq!(sign_pdf(&pdf, req, &l), Err(SignError::Invalid));
    }
    // 端の値は通る
    let mut req = request(&made, None);
    req.time = SignTime {
        year: 2049,
        month: 12,
        day: 31,
        hour: 23,
        minute: 59,
        second: 59,
    };
    assert!(sign_pdf(&pdf, req, &l).is_ok());
}

#[test]
fn signature_appearance_text_is_fixed() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let mut req = request(&made, None);
    req.rect = [50.0, 500.0, 150.0, 524.0];
    req.signer_name = "A(b)\\c é";
    req.time = SignTime {
        year: 2031,
        month: 7,
        day: 23,
        hour: 14,
        minute: 45,
        second: 58,
    };
    let saved = sign_pdf(&fx::text_en(), req, &Limits::default()).unwrap();
    let doc = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let form = find_object(&doc, |o| {
        matches!(o, Object::Stream(s) if s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Form"))
    })
    .unwrap();
    let Object::Stream(s) = form else { panic!() };
    let content = String::from_utf8(s.decompressed_content().unwrap_or(s.content.clone())).unwrap();
    assert_eq!(
        content,
        r"0.5 w 0.25 0.25 99.5 23.5 re S BT /F1 6 Tf 4 15 Td (Digitally signed by A\(b\)\\c ?) Tj 0 -8 Td (Date: 2031-07-23 23:45:58 JST) Tj ET"
    );
}

#[test]
fn signature_is_visible_only_with_width_and_height() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let has_ap = |rect: [f32; 4]| {
        let mut req = request(&made, None);
        req.rect = rect;
        let saved = sign_pdf(&fx::text_en(), req, &Limits::default()).unwrap();
        let doc = open_lopdf(&saved, "", &Limits::default()).unwrap();
        let w = find_object(&doc, is_sig_field).unwrap();
        w.as_dict().unwrap().has(b"AP")
    };
    assert!(has_ap([50.0, 500.0, 250.0, 560.0]));
    assert!(has_ap([250.0, 560.0, 50.0, 500.0]), "逆向きの矩形も見える");
    assert!(!has_ap([50.0, 500.0, 50.0, 560.0]), "幅 0");
    assert!(!has_ap([50.0, 500.0, 250.0, 500.0]), "高さ 0");
    assert!(!has_ap([50.0, 500.0, 50.0, 500.0]));
}

/// `doc` を lopdf で書き直した PDF にする（署名の ByteRange は合わなくなるが、署名欄は残る）。
fn resave(doc: &mut Document) -> Vec<u8> {
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn acroform_mut(doc: &mut Document) -> &mut Dictionary {
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    doc.get_dictionary_mut(root)
        .unwrap()
        .get_mut(b"AcroForm")
        .unwrap()
        .as_dict_mut()
        .unwrap()
}

#[test]
fn signing_into_indirect_annots_and_fields_arrays() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let mut doc = open_lopdf(&fx::form_with_sig_field(), "", &Limits::default()).unwrap();
    // ページの /Annots と /AcroForm の /Fields を間接参照の配列にする。
    let page = doc.get_pages()[&1];
    let annots = doc
        .get_dictionary(page)
        .unwrap()
        .get(b"Annots")
        .unwrap()
        .clone();
    let a_id = doc.add_object(annots);
    doc.get_dictionary_mut(page)
        .unwrap()
        .set("Annots", Object::Reference(a_id));
    let fields = acroform_mut(&mut doc).get(b"Fields").unwrap().clone();
    let f_id = doc.add_object(fields);
    acroform_mut(&mut doc).set("Fields", Object::Reference(f_id));
    let pdf = resave(&mut doc);
    let saved = sign_pdf(&pdf, request(&made, None), &Limits::default()).unwrap();
    let v = verify_trusting(&saved, &made);
    assert_eq!(statuses(&v), [SignatureStatus::Valid]);
    assert_eq!(v[0].field.as_deref(), Some("Signature1"));
    let doc = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let n = |id| doc.get_object(id).unwrap().as_array().unwrap().len();
    assert_eq!(n(a_id), 4);
    assert_eq!(n(f_id), 4);
}

#[test]
fn signature_too_big_for_the_container() {
    let key = ec_key();
    let subject = name(&format!("CN={}", "x".repeat(13_000)));
    let cert = ec_cert(&subject, &subject, 1, &key, &key);
    let made = p12_of(&key, &[cert]);
    let l = Limits {
        max_p12_bytes: usize::MAX,
        ..Limits::default()
    };
    assert_eq!(
        sign_pdf(&fx::text_en(), request(&made, None), &l),
        Err(SignError::SignatureTooBig)
    );
}

// ---- 検証 ----

#[test]
fn verify_time_comes_from_the_dictionary_when_the_signature_is_unreadable() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let t = SignTime {
        year: 2031,
        month: 7,
        day: 23,
        hour: 14,
        minute: 45,
        second: 58,
    };
    let mut req = request(&made, None);
    req.time = t;
    let saved = sign_pdf(&fx::text_en(), req, &Limits::default()).unwrap();
    let (range, _, _, _) = read_signature(&saved);
    let start = range[1] as usize + 1;
    let mut broken = saved.clone();
    broken[start..start + 4].copy_from_slice(b"FFFF");
    let v = verify_trusting(&broken, &made);
    assert_eq!(statuses(&v), [SignatureStatus::Unverifiable]);
    assert_eq!(v[0].time, Some(t));
    // 正しい署名は、署名属性の日時を使う（/M が違っていても）。
    let altered = replace(&saved, b"D:20310723144558Z", b"D:20260101010101Z");
    let v = verify_trusting(&altered, &made);
    assert_eq!(v[0].time, Some(t));
    // /M が日付でなければ時刻なし。
    let weird = replace(&saved, b"D:20310723144558Z", b"X:20310723144558Z");
    let (range, ..) = read_signature(&weird);
    let start = range[1] as usize + 1;
    let mut weird = weird;
    weird[start..start + 4].copy_from_slice(b"FFFF");
    assert_eq!(verify_trusting(&weird, &made)[0].time, None);
}

#[test]
fn verify_annotation_after_two_signatures_changes_only_the_last() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let first = sign_new(&made);
    let second = sign_pdf(&first, request(&made, None), &Limits::default()).unwrap();
    let note = Annotation {
        kind: AnnotationKind::Note,
        page: 0,
        rect: [10.0, 10.0, 30.0, 30.0],
        contents: "memo".into(),
        color: [1.0, 1.0, 0.0],
        ..Default::default()
    };
    let appended = append_annotation(&second, &note, &Limits::default()).unwrap();
    let v = verify_trusting(&appended, &made);
    let by = |n: &str| {
        v.iter()
            .find(|i| i.field.as_deref() == Some(n))
            .unwrap()
            .status
    };
    assert_eq!(by("Signature1"), SignatureStatus::Valid);
    assert_eq!(by("Signature2"), SignatureStatus::Appended);
}

#[test]
fn verify_reads_a_printable_string_common_name() {
    let key = ec_key();
    let cn = "PrintSigner";
    let hex: String = cn.bytes().map(|b| format!("{b:02X}")).collect();
    let subject = name(&format!("CN=#13{:02X}{hex},C=JP", cn.len()));
    let cert = ec_cert(&subject, &subject, 5, &key, &key);
    let made = p12_of(&key, std::slice::from_ref(&cert));
    let v = verify_trusting(&sign_new(&made), &made);
    assert_eq!(statuses(&v), [SignatureStatus::Valid]);
    assert_eq!(v[0].signer.as_deref(), Some(cn));
}

#[test]
fn verify_follows_a_certificate_chain_to_the_root() {
    let (kt, kr, ki, kl) = (ec_key(), ec_key(), ec_key(), ec_key());
    let (nr, ni, nl) = (
        name("CN=Root,O=T"),
        name("CN=Inter,O=T"),
        name("CN=Leaf,O=T"),
    );
    // 信頼する本物の根 `trusted_root`。鎖の中には、同じ名前で鍵の違う偽の根 `fake_root` が入る。
    let trusted_root = ec_cert(&nr, &nr, 1, &kt, &kt);
    let fake_root = ec_cert(&nr, &nr, 9, &kr, &kr);
    let inter = ec_cert_sn(&ni, &nr, SerialNumber::new(&[0x7f; 20]).unwrap(), &ki, &kt);
    let leaf = ec_cert(&nl, &ni, 3, &kl, &ki);
    // CMS の証明書は DER の並びで、短い偽の根が中間より先に来る（p12 は名前でたどれる鎖だけ残す）。
    assert!(fake_root.len() + 15 < inter.len());
    let made = p12_of(&kl, &[leaf, inter.clone(), fake_root.clone()]);
    let saved = sign_new(&made);
    let l = Limits::default();
    let v = verify_signatures_with_roots(&saved, &l, &[&trusted_root]).unwrap();
    assert_eq!(statuses(&v), [SignatureStatus::Valid]);
    assert_eq!(v[0].signer.as_deref(), Some("Leaf"));
    // 名前が同じでも鍵が違う根・根なし・読めない根では信頼されない。
    for roots in [vec![&fake_root[..]], vec![], vec![&b"junk"[..]]] {
        let v = verify_signatures_with_roots(&saved, &l, &roots).unwrap();
        assert_eq!(statuses(&v), [SignatureStatus::ValidUntrusted]);
    }
    // 中間そのものを根にしてもよい。
    let v = verify_signatures_with_roots(&saved, &l, &[&inter]).unwrap();
    assert_eq!(statuses(&v), [SignatureStatus::Valid]);
}

#[test]
fn verify_follows_an_rsa_signed_certificate() {
    let rsa_key = rsa::PrivateKey::new(&mut SysRng, 2048).unwrap();
    let signer = rsa::pkcs1v15::SigningKey::<Sha256>::new(rsa_key.clone());
    let nr = name("CN=RsaRoot,O=T");
    let nl = name("CN=Leaf2,O=T");
    let build = |subject: &Name, spki: SubjectPublicKeyInfoOwned, serial: u32| {
        CertificateBuilder::new(
            Prof {
                issuer: nr.clone(),
                subject: subject.clone(),
            },
            SerialNumber::from(serial),
            Validity::from_now(std::time::Duration::from_secs(3600)).unwrap(),
            spki,
        )
        .unwrap()
        .build::<_, rsa::pkcs1v15::Signature>(&signer)
        .unwrap()
        .to_der()
        .unwrap()
    };
    let root = build(
        &nr,
        SubjectPublicKeyInfoOwned::from_key(&rsa_key.to_public_key()).unwrap(),
        1,
    );
    let kl = ec_key();
    let leaf = build(
        &nl,
        SubjectPublicKeyInfoOwned::from_key(kl.verifying_key()).unwrap(),
        2,
    );
    let made = p12_of(&kl, &[leaf]);
    let v = verify_signatures_with_roots(&sign_new(&made), &Limits::default(), &[&root]).unwrap();
    assert_eq!(statuses(&v), [SignatureStatus::Valid]);
}

// ---- 署名欄をたどる上限（collect）----

fn signed_base() -> (Document, lopdf::ObjectId) {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let doc = open_lopdf(&sign_new(&made), "", &Limits::default()).unwrap();
    let id = *doc
        .objects
        .iter()
        .find(|(_, o)| is_sig_field(o))
        .map(|(id, _)| id)
        .unwrap();
    (doc, id)
}

fn found(pdf: &[u8], depth: usize) -> Option<usize> {
    let l = Limits {
        max_nesting_depth: depth,
        ..Limits::default()
    };
    verify_signatures(pdf, &l).ok().map(|v| v.len())
}

/// `target` を `e` 重の配列で包み、その最も外側を /Fields にする（`target` の深さは `e`）。
fn wrap_fields(doc: &mut Document, target: Object, e: usize) {
    let mut cur = target;
    for _ in 0..e {
        let id = doc.add_object(Object::Array(vec![cur]));
        cur = Object::Reference(id);
    }
    acroform_mut(doc).set("Fields", cur);
}

#[test]
fn verify_signature_fields_are_found_only_within_the_nesting_limit() {
    // 開くだけでも浅すぎる上限は通らないので、十分深く包んで境目を上に寄せる。
    const E: usize = 6;
    // 配列の入れ子: 署名欄は深さ E。
    let (mut doc, w) = signed_base();
    wrap_fields(&mut doc, Object::Reference(w), E);
    let pdf = resave(&mut doc);
    assert_eq!(found(&pdf, E), Some(1));
    assert_eq!(found(&pdf, E - 1), Some(0));
    // 親の /Kids [W]: 親は E、Kids は E+1、W は E+2。
    let (mut doc, w) = signed_base();
    let p = doc.add_object(Object::Dictionary(dictionary_kids(Object::Array(vec![
        Object::Reference(w),
    ]))));
    wrap_fields(&mut doc, Object::Reference(p), E);
    let pdf = resave(&mut doc);
    assert_eq!(found(&pdf, E + 2), Some(1));
    assert_eq!(found(&pdf, E + 1), Some(0));
    // 親の /Kids が W そのもの（辞書）: W は E+1。
    let (mut doc, w) = signed_base();
    let p = doc.add_object(Object::Dictionary(dictionary_kids(Object::Reference(w))));
    wrap_fields(&mut doc, Object::Reference(p), E);
    let pdf = resave(&mut doc);
    assert_eq!(found(&pdf, E + 1), Some(1));
    assert_eq!(found(&pdf, E), Some(0));
}

fn dictionary_kids(kids: Object) -> Dictionary {
    let mut d = Dictionary::new();
    d.set("Kids", kids);
    d
}

#[test]
fn verify_visited_field_count_limit_is_exact() {
    // 同じ欄を何度も並べて、辿った数を object の数より大きくできる。
    let base = fx::form_with_sig_field();
    let build = |k: usize| {
        let mut doc = open_lopdf(&base, "", &Limits::default()).unwrap();
        let first = acroform_mut(&mut doc)
            .get(b"Fields")
            .unwrap()
            .as_array()
            .unwrap()[0]
            .clone();
        acroform_mut(&mut doc).set("Fields", vec![first; k]);
        resave(&mut doc)
    };
    let with = |pdf: &[u8], m: usize| {
        verify_signatures(
            pdf,
            &Limits {
                max_objects: m,
                ..Limits::default()
            },
        )
    };
    // 開ける最小の max_objects（N）を探す。
    let probe = build(1);
    let n = (1..500)
        .find(|&m| !matches!(with(&probe, m), Err(SignError::Open(_))))
        .unwrap();
    assert_eq!(with(&build(n), n), Ok(Vec::new()));
    assert_eq!(
        with(&build(n + 1), n),
        Err(SignError::TooLarge(Limit::Objects))
    );
}

#[test]
fn sign_checks_the_date_before_opening_the_certificate() {
    // 日時の検査は証明書より先。パスワードが違っても、境目の日時は Invalid（上限ちょうどは超えている）。
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let pdf = fx::text_en();
    let l = Limits::default();
    let cases: [fn(&mut SignTime); 3] = [|t| t.hour = 24, |t| t.minute = 60, |t| t.second = 60];
    for f in cases {
        let mut req = request(&made, None);
        req.password = Zeroizing::new(format!("{}x", made.password));
        f(&mut req.time);
        assert_eq!(sign_pdf(&pdf, req, &l), Err(SignError::Invalid));
    }
    // 端（23:59:59）は日時の検査を通り、次の証明書で落ちる。
    let mut req = request(&made, None);
    req.password = Zeroizing::new(format!("{}x", made.password));
    req.time.hour = 23;
    req.time.minute = 59;
    req.time.second = 59;
    assert_eq!(sign_pdf(&pdf, req, &l), Err(SignError::Certificate));
}

// ---- security 監査の指摘（PD-M1-10b）----

#[test]
fn verify_hole_in_lowercase_is_still_valid() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let saved = sign_new(&made);
    let (range, _, _, _) = read_signature(&saved);
    let mut low = saved.clone();
    low[range[1] as usize + 1..range[2] as usize - 1].make_ascii_lowercase();
    assert_eq!(
        statuses(&verify_trusting(&low, &made)),
        [SignatureStatus::Valid]
    );
}

/// 2つ目の署名が偽・読めないなら、1つ目の「署名後に変更あり」は打ち消されない。
#[test]
fn verify_a_fake_later_signature_does_not_hide_an_append() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let first = sign_new(&made);
    let note = Annotation {
        kind: AnnotationKind::Note,
        page: 0,
        rect: [10.0, 10.0, 30.0, 30.0],
        contents: "memo".into(),
        color: [1.0, 1.0, 0.0],
        ..Default::default()
    };
    let appended = append_annotation(&first, &note, &Limits::default()).unwrap();
    let second = sign_pdf(&appended, request(&made, None), &Limits::default()).unwrap();
    let by = |v: &[SignatureInfo], n: &str| {
        v.iter()
            .find(|i| i.field.as_deref() == Some(n))
            .unwrap()
            .status
    };
    let v = verify_trusting(&second, &made);
    assert_eq!(by(&v, "Signature1"), SignatureStatus::Valid, "本物の2つ目");
    assert_eq!(by(&v, "Signature2"), SignatureStatus::Valid);
    let (range, contents, _, _) = read_signature(&second);
    let start = range[1] as usize + 1;
    // 2つ目の /Contents の先頭を壊す（読めない）。
    let mut broken = second.clone();
    broken[start..start + 4].copy_from_slice(b"FFFF");
    let v = verify_trusting(&broken, &made);
    assert_eq!(by(&v, "Signature2"), SignatureStatus::Unverifiable);
    assert_eq!(by(&v, "Signature1"), SignatureStatus::Appended);
    // 2つ目の署名値を偽造する（ダイジェストは合う）。
    let at = start + 2 * (der_prefix(&contents).len() - 8);
    let mut forged = second.clone();
    forged[at] = if forged[at] == b'0' { b'1' } else { b'0' };
    let v = verify_trusting(&forged, &made);
    assert_eq!(by(&v, "Signature2"), SignatureStatus::Modified);
    assert_eq!(by(&v, "Signature1"), SignatureStatus::Appended);
}

/// 署名ごとの上限超えは、その署名だけ確認できない。ほかの署名の結果は返る。
#[test]
fn verify_per_signature_limit_leaves_the_others() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let (key2, root) = (ec_key(), ec_key());
    let (n_root, n_leaf) = (name("CN=Root2"), name("CN=Leaf2"));
    let root_cert = ec_cert(&n_root, &n_root, 1, &root, &root);
    let leaf_cert = ec_cert(&n_leaf, &n_root, 2, &key2, &root);
    let made2 = p12_of(&key2, &[leaf_cert, root_cert.clone()]);
    let first = sign_pdf(&fx::text_en(), request(&made2, None), &Limits::default()).unwrap();
    let second = sign_pdf(&first, request(&made, None), &Limits::default()).unwrap();
    let ok = Limits {
        max_signer_certs: 2,
        ..Limits::default()
    };
    assert_eq!(
        statuses(&verify_signatures_with_roots(&second, &ok, &[&made.cert, &root_cert]).unwrap()),
        [SignatureStatus::Valid, SignatureStatus::Valid]
    );
    let tight = Limits {
        max_signer_certs: 1,
        ..ok
    };
    let v = verify_signatures_with_roots(&second, &tight, &[&made.cert, &root_cert]).unwrap();
    let st: Vec<_> = v
        .iter()
        .map(|i| (i.field.clone().unwrap(), i.status))
        .collect();
    assert_eq!(
        st,
        [
            ("Signature1".to_owned(), SignatureStatus::Unverifiable),
            ("Signature2".to_owned(), SignatureStatus::Valid)
        ]
    );
    assert_eq!(v[0].signer, None);
}

/// RSA の法が 8192 ビットまでは検証し、超えたら確認できない。
#[test]
fn verify_rsa_key_size_limit_is_exact() {
    use x509_cert::der::Any;
    use x509_cert::der::asn1::BitString;
    use x509_cert::spki::AlgorithmIdentifierOwned;
    // n = 2^(bits-1) + 1、e = 65537 の RSAPublicKey。
    let spki = |bits: usize| {
        let mut n = vec![0u8; bits / 8 + 1];
        n[0] = 0; // 先頭 0 は符号用
        n[1 + (bits - 1) % 8 / 8] = 1 << ((bits - 1) % 8);
        let last = n.len() - 1;
        n[last] |= 1;
        let int = |v: &[u8]| {
            let mut o = vec![0x02];
            let l = v.len();
            if l < 128 {
                o.push(l as u8);
            } else {
                o.extend([0x82, (l >> 8) as u8, l as u8]);
            }
            o.extend(v);
            o
        };
        let mut body = int(&n);
        body.extend(int(&[1, 0, 1]));
        let mut der = vec![0x30, 0x82, (body.len() >> 8) as u8, body.len() as u8];
        der.extend(body);
        SubjectPublicKeyInfoOwned {
            algorithm: AlgorithmIdentifierOwned {
                oid: "1.2.840.113549.1.1.1".parse().unwrap(),
                parameters: Some(Any::null()),
            },
            subject_public_key: BitString::from_bytes(&der).unwrap(),
        }
    };
    let status = |bits: usize| {
        let key = ec_key();
        let cert = CertificateBuilder::new(
            Prof {
                issuer: name("CN=Big RSA"),
                subject: name("CN=Big RSA"),
            },
            SerialNumber::from(9u32),
            Validity::from_now(std::time::Duration::from_secs(3600)).unwrap(),
            spki(bits),
        )
        .unwrap()
        .build::<_, p256::ecdsa::DerSignature>(&key)
        .unwrap()
        .to_der()
        .unwrap();
        let made = p12_of(&key, &[cert]);
        statuses(&verify_trusting(&sign_new(&made), &made))
    };
    // 鍵が読める大きさでは署名値が合わず「変更あり」。
    assert_eq!(status(2048), [SignatureStatus::Modified]);
    assert_eq!(status(8192), [SignatureStatus::Modified]);
    assert_eq!(status(8193), [SignatureStatus::Unverifiable]);
    assert_eq!(status(16384), [SignatureStatus::Unverifiable]);
}

/// 根が渡されたとき、後ろの署名が根まで届かなければ前の追記は打ち消されない。届けば打ち消す。
#[test]
fn verify_later_signature_must_reach_the_roots_when_given() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let first = sign_new(&made);
    let note = Annotation {
        kind: AnnotationKind::Note,
        page: 0,
        rect: [10.0, 10.0, 30.0, 30.0],
        contents: "memo".into(),
        color: [1.0, 1.0, 0.0],
        ..Default::default()
    };
    let appended = append_annotation(&first, &note, &Limits::default()).unwrap();
    let other = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let by_other = sign_pdf(&appended, request(&other, None), &Limits::default()).unwrap();
    let l = Limits::default();
    // 根は1つ目の署名者だけ: 2つ目は自分の鍵なので、1つ目は Appended のまま。
    let v = verify_signatures_with_roots(&by_other, &l, &[&made.cert]).unwrap();
    assert_eq!(
        statuses(&v),
        [SignatureStatus::Appended, SignatureStatus::ValidUntrusted]
    );
    // 根に2つ目の署名者も入れれば打ち消す。
    let v = verify_signatures_with_roots(&by_other, &l, &[&made.cert, &other.cert]).unwrap();
    assert_eq!(
        statuses(&v),
        [SignatureStatus::Valid, SignatureStatus::Valid]
    );
    // 根が無いときは、ダイジェストと署名値が合えばよい。
    let v = verify_signatures(&by_other, &l).unwrap();
    assert_eq!(
        statuses(&v),
        [SignatureStatus::Appended, SignatureStatus::ValidUntrusted]
    );
}

/// ByteRange の1区間目の長さと2区間目の開始が等しい（穴が空）PDF でも、落ちずに確認できないにする。
#[test]
fn verify_empty_hole_range_is_unverifiable_without_panic() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let saved = sign_pdf(&fx::text_en(), request(&made, None), &Limits::default()).unwrap();
    let (range, _, _, _) = read_signature(&saved);
    // 先頭付近の2バイトを `><` にして、その境目を a = b にする（コメント行の中なので読み込みは変わらない）。
    let p = 12;
    let mut data = saved.clone();
    data[p - 1] = b'>';
    data[p] = b'<';
    let br = data.windows(11).rposition(|w| w == b"/ByteRange[").unwrap();
    let text = format!("[0 {p:010} {p:010} {:010}]", range[3]);
    data[br + 10..br + 10 + text.len()].copy_from_slice(text.as_bytes());
    assert_eq!(
        statuses(&verify_trusting(&data, &made)),
        [SignatureStatus::Unverifiable]
    );
}

fn dict_of(doc: &Document, pick: impl Fn(&Dictionary) -> bool) -> &Dictionary {
    doc.objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .find(|d| pick(d))
        .expect("dictionary")
}

#[test]
fn signature_reason_location_contact_go_into_the_signature_dictionary() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let original = fx::text_en();
    let mut req = request(&made, None);
    req.reason = Some("承認 (ok)".to_string());
    req.location = Some("Tokyo".to_string());
    req.contact = Some(String::new());
    let saved = sign_pdf(&original, req, &Limits::default()).unwrap();
    check(&original, &saved, &made);
    let doc = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let sig = dict_of(&doc, |d| d.has(b"ByteRange"));
    assert_eq!(
        sig.get(b"Reason").unwrap().as_str().unwrap(),
        [
            &[0xFE, 0xFF][..],
            &[
                0x62, 0x7F, 0x8A, 0x8D, 0x00, 0x20, 0x00, 0x28, 0x00, 0x6F, 0x00, 0x6B, 0x00, 0x29
            ]
        ]
        .concat()
    );
    assert_eq!(sig.get(b"Location").unwrap().as_str().unwrap(), b"Tokyo");
    assert_eq!(sig.get(b"ContactInfo").unwrap().as_str().unwrap(), b"");
    // 検証には影響しない（自己署名なので信頼する根として渡す）。
    assert_eq!(
        statuses(&verify_trusting(&saved, &made)),
        [SignatureStatus::Valid]
    );
    // 未指定なら入らない。
    let plain = sign_pdf(&original, request(&made, None), &Limits::default()).unwrap();
    let doc = open_lopdf(&plain, "", &Limits::default()).unwrap();
    let sig = dict_of(&doc, |d| d.has(b"ByteRange"));
    assert!(!sig.has(b"Reason") && !sig.has(b"Location") && !sig.has(b"ContactInfo"));
}

#[test]
fn signature_info_length_limit_is_exact() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let original = fx::text_en();
    let l = Limits::default();
    for set in [
        (|r: &mut SignRequest, s: String| r.reason = Some(s)) as fn(&mut SignRequest, String),
        |r, s| r.location = Some(s),
        |r, s| r.contact = Some(s),
    ] {
        let mut ok = request(&made, None);
        set(&mut ok, "あ".repeat(256));
        assert!(sign_pdf(&original, ok, &l).is_ok());
        let mut ng = request(&made, None);
        set(&mut ng, "あ".repeat(257));
        assert_eq!(sign_pdf(&original, ng, &l).unwrap_err(), SignError::Invalid);
    }
}

#[test]
fn signature_appearance_font_draws_japanese_and_stays_valid() {
    static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let original = fx::text_en();
    let mut req = request(&made, None);
    req.appearance_font = Some(FONT.to_vec());
    let saved = sign_pdf(&original, req, &Limits::default()).unwrap();
    check(&original, &saved, &made);
    assert_eq!(
        statuses(&verify_trusting(&saved, &made)),
        [SignatureStatus::Valid]
    );
    let doc = open_lopdf(&saved, "", &Limits::default()).unwrap();
    // 外観は Type0 フォント（部分化）を使い、Helvetica ではない。
    let font = dict_of(&doc, |d| {
        d.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Type0")
    });
    assert!(
        font.get(b"BaseFont")
            .unwrap()
            .as_name()
            .unwrap()
            .ends_with(b"+PPEWSign")
    );
    // 日本語を含む名前は ?（フォント無し）にならない。
    let mut with_ja = request(&made, None);
    with_ja.appearance_font = Some(FONT.to_vec());
    with_ja.signer_name = "山田 太郎";
    assert!(sign_pdf(&original, with_ja, &Limits::default()).is_ok());
    // フォントに無い文字・壊れたフォントは断る。見えない署名ではフォントを使わない。
    let mut bad = request(&made, None);
    bad.appearance_font = Some(b"junk".to_vec());
    assert_eq!(
        sign_pdf(&original, bad, &Limits::default()).unwrap_err(),
        SignError::Invalid
    );
    let mut hidden = request(&made, None);
    hidden.rect = [0.0; 4];
    hidden.appearance_font = Some(b"junk".to_vec());
    assert!(sign_pdf(&original, hidden, &Limits::default()).is_ok());
}

#[test]
fn signature_fields_list_matches_the_signed_result() {
    use ppew_pdfcore::sign::list_signature_fields;
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let original = fx::form_with_sig_field();
    let l = Limits::default();
    let before = list_signature_fields(&original, &l).unwrap();
    assert_eq!(before.len(), 1);
    assert!(!before[0].signed && before[0].value_ref.is_none());
    assert_eq!(before[0].name, "sign");
    assert_eq!(before[0].page, 0);
    let saved = sign_pdf(&original, request(&made, Some("sign")), &l).unwrap();
    let after = list_signature_fields(&saved, &l).unwrap();
    assert_eq!(after.len(), 1);
    assert!(after[0].signed);
    let id = after[0].value_ref.unwrap();
    let doc = open_lopdf(&saved, "", &l).unwrap();
    assert!(doc.get_dictionary(id).unwrap().has(b"ByteRange"));
    // 検証の列挙と同じ欄の名前。
    let v = verify_signatures(&saved, &l).unwrap();
    assert_eq!(v[0].field.as_deref(), Some("sign"));
}

#[test]
fn read_cert_summary_gives_subject_and_validity_and_rejects_bad_input() {
    use ppew_pdfcore::sign::read_cert_summary;
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let l = Limits::default();
    let s = read_cert_summary(&made.p12, &made.password, &l).unwrap();
    assert_eq!(s.subject, "Test Signer");
    assert!(s.not_before <= s.not_after);
    assert!(s.not_before.year >= 2026);
    // Debug に鍵もパスワードも出ない
    let dbg = format!("{s:?}");
    assert!(!dbg.contains(&made.password));
    assert_eq!(
        read_cert_summary(&made.p12, "wrong", &l),
        Err(SignError::Certificate)
    );
    assert!(read_cert_summary(b"not a p12", &made.password, &l).is_err());
    assert!(read_cert_summary(b"", &made.password, &l).is_err());
    let small = Limits {
        max_p12_bytes: made.p12.len() - 1,
        ..Limits::default()
    };
    assert!(matches!(
        read_cert_summary(&made.p12, &made.password, &small),
        Err(SignError::TooLarge(_))
    ));
}

#[test]
fn signature_reason_ink_and_certificate_are_read_back() {
    static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let strokes = [vec![[0.0, 0.0], [100.0, 40.0]]];
    let mut req = request(&made, None);
    req.reason = Some("申請のため".into());
    req.appearance_font = Some(FONT.to_vec());
    req.ink = Some(&strokes);
    let original = fx::text_en();
    let saved = sign_pdf(&original, req, &Limits::default()).unwrap();
    assert!(saved.starts_with(&original));
    // 線は左 40%（幅200の80pt）の中。上の点が左上、下の点が右下に向かう。
    assert!(
        saved.windows(9).any(|w| w == b"q 1 w 1 J"),
        "手書きの線を描く"
    );
    let v = verify_trusting(&saved, &made);
    assert_eq!(statuses(&v), [SignatureStatus::Valid]);
    assert_eq!(v[0].reason.as_deref(), Some("申請のため"));
    let c = v[0].cert.as_ref().unwrap();
    assert_eq!(c.subject, v[0].signer.clone().unwrap());
    assert!(c.self_issued && c.issuer == c.subject);
    assert_eq!(c.fingerprint.len(), 32 * 3 - 1);
    assert!(!c.serial.is_empty() && c.not_before <= c.not_after);
}

/// pyHanko で作った見本（tests/fixtures/pdf/sig/make.py）。世の中の署名ソフトが使う方式を確かめる。
const OTHERS: [(&str, &[u8], &str); 4] = [
    (
        "sha1",
        include_bytes!("../../../tests/fixtures/pdf/sig/rsa-sha1.pdf"),
        "Test Sha1",
    ),
    (
        "pss-sha512",
        include_bytes!("../../../tests/fixtures/pdf/sig/rsa-pss-sha512.pdf"),
        "Test Pss",
    ),
    (
        "p384",
        include_bytes!("../../../tests/fixtures/pdf/sig/p384-sha384.pdf"),
        "Test P384",
    ),
    (
        "bmp",
        include_bytes!("../../../tests/fixtures/pdf/sig/bmp-name.pdf"),
        "テスト 太郎",
    ),
];

/// 署名した範囲の中の `/MediaBox` の値を書き換える。
fn tamper(pdf: &[u8]) -> Vec<u8> {
    let mut out = pdf.to_vec();
    let at = out.windows(3).position(|w| w == b"200").unwrap();
    out[at + 2] = b'1';
    out
}

#[test]
fn verify_other_software_signatures() {
    for (label, pdf, signer) in OTHERS {
        let v = verify_signatures(pdf, &Limits::default()).unwrap();
        let want = if label == "sha1" {
            SignatureStatus::ValidWeak
        } else {
            SignatureStatus::ValidUntrusted
        };
        assert_eq!(statuses(&v), [want], "{label}");
        assert_eq!(v[0].signer.as_deref(), Some(signer), "{label}");
        let v = verify_signatures(&tamper(pdf), &Limits::default()).unwrap();
        assert_eq!(statuses(&v), [SignatureStatus::Modified], "{label}");
    }
}

/// 長期検証の文書タイムスタンプ（ETSI.RFC3161）は改ざん扱いにしない。改ざんは気づく。
#[test]
fn verify_document_timestamp() {
    let pdf = include_bytes!("../../../tests/fixtures/pdf/sig/doc-timestamp.pdf");
    let v = verify_signatures(pdf, &Limits::default()).unwrap();
    assert_eq!(
        statuses(&v),
        [SignatureStatus::Appended, SignatureStatus::ValidUntrusted]
    );
    let v = verify_signatures(&tamper(pdf), &Limits::default()).unwrap();
    assert_eq!(
        statuses(&v),
        [SignatureStatus::Modified, SignatureStatus::Modified]
    );
}

/// 長さを決めない形（BER）の CMS も読む。/Contents は署名の範囲の外なので、書き換えても合ったまま。
#[test]
fn verify_indefinite_length_cms() {
    let (_, pdf, _) = OTHERS[3];
    let open = pdf.windows(11).position(|w| w == b"/Contents <").unwrap() + 11;
    let close = open + pdf[open..].iter().position(|&c| c == b'>').unwrap();
    let hex = std::str::from_utf8(&pdf[open..close])
        .unwrap()
        .to_ascii_lowercase();
    // `30 82 xx xx` を `30 80 … 00 00` にする（2バイト短い長さ指定と、終わりの 2 バイト）。
    assert!(hex.starts_with("3082"));
    let len = usize::from_str_radix(&hex[4..8], 16).unwrap();
    let mut ber = format!("3080{}0000", &hex[8..8 + len * 2]);
    ber.push_str(&"0".repeat(hex.len() - ber.len()));
    let mut out = pdf.to_vec();
    out[open..close].copy_from_slice(ber.as_bytes());
    let v = verify_signatures(&out, &Limits::default()).unwrap();
    assert_eq!(statuses(&v), [SignatureStatus::ValidUntrusted]);
}

/// 異体字の名前は元の字形で署名でき、絵文字は理由の分かる失敗にする。
#[test]
fn signature_name_with_variation_selector_and_missing_glyph() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let pdf = fx::text_en();
    let sign = |name| {
        let mut req = request(&made, None);
        req.signer_name = name;
        req.appearance_font =
            Some(include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf").to_vec());
        sign_pdf(&pdf, req, &Limits::default())
    };
    assert!(sign("\u{845B}\u{E0100}").is_ok());
    assert_eq!(sign("\u{1F600}").unwrap_err(), SignError::NoGlyph);
}

/// 値の数が多い文書（タグ付きなど）でも、署名の検証と欄の一覧は読める。
#[test]
fn verify_reads_signatures_in_a_document_with_many_values() {
    let made = make_p12(EncryptionAlgorithm::PbeWithHmacSha256AndAes256);
    let mut doc = Document::load_mem(&fx::text_en()).unwrap();
    // 構造の木（読み捨てられる部品）で値の数を増やす。
    for _ in 0..200 {
        doc.add_object(lopdf::dictionary! { "Type" => "StructElem", "S" => "P",
        "K" => (0..50).map(Object::from).collect::<Vec<_>>() });
    }
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();
    let signed = sign_pdf(&data, request(&made, None), &Limits::default()).unwrap();
    let limits = Limits {
        max_values: 5_000,
        ..Limits::default()
    };
    assert!(open_lopdf(&signed, "", &limits).is_err());
    assert_eq!(verify_signatures(&signed, &limits).unwrap().len(), 1);
    assert_eq!(
        ppew_pdfcore::sign::list_signature_fields(&signed, &limits)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(appended_after_signatures(&signed, &limits), Ok(vec![false]));
}
