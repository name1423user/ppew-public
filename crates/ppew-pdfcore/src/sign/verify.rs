//! 既存の署名の検証（PD-M1-5b、AC-011）。署名の中身（/ByteRange・/Contents・CMS・証明書）はすべて外部入力として
//! 上限つきで読む。ダイジェストは SHA-256、鍵は RSA（PKCS#1 v1.5）と P-256 だけ。ほかは「確認できない」。
//!
//! 判定の順: 範囲が読めない・形式が対応外 → 確認できない／ダイジェストか署名値が合わない・ByteRange が覆わない末尾がある
//! → 署名後に変更あり（ダイジェストと署名値が合い、追記があるだけなら「追記あり、内容は未判定」）／ここまで通れば、証明書の鎖が渡された信頼する根（`roots`）に届くと有効、届かなければ
//! 有効（証明書は信頼されていない）。ただし後ろに追記があるなら、届かないものは確認できない。
//! shortcut: 証明書の有効期間・失効は見ない、鎖は /Contents 内の証明書と `roots` だけで作る。OS の信頼の一覧を使うときに足す。

use cms::cert::CertificateChoices;
use cms::content_info::ContentInfo;
use cms::signed_data::{SignedData, SignerIdentifier};
use lopdf::{Dictionary, Document, Object};
use p256::pkcs8::DecodePublicKey as _;
use sha2::{Digest, Sha256};
use x509_cert::Certificate;
use x509_cert::der::asn1::OctetString;
use x509_cert::der::{DateTime, Decode, Encode, oid::ObjectIdentifier};
use x509_cert::ext::pkix::name::DirectoryString;
use x509_cert::spki::SubjectPublicKeyInfoOwned;
use x509_cert::time::Time;

use std::time::Duration;

use super::{CertDay, SignError, SignTime};
use crate::load::{Limit, Limits, guard, open_lopdf};

/// 検証する RSA 公開鍵の法の上限（ビット）。巨大な鍵での時間稼ぎを防ぐ。
const MAX_RSA_BITS: usize = 4096;
const ID_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.1");
const ID_MESSAGE_DIGEST: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.4");
const ID_SIGNING_TIME: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.5");
const OID_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const OID_EC: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const OID_SHA256_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.11");
const OID_ECDSA_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.2");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureStatus {
    /// ダイジェストと署名値が合い、末尾の追記もなく、信頼する根まで鎖がつながる。
    Valid,
    /// 署名した範囲のダイジェストか署名値が合わない。
    Modified,
    /// ダイジェストと署名値は合うが、署名の範囲より後ろに追記がある。追記が何を変えたかは見ていないので、
    /// 有効とは言わない（信頼の有無も問わない）。
    Appended,
    /// ダイジェストと署名値が合い、ファイルの末尾まで署名の範囲だが、信頼する根に届かない（自己署名など）。
    ValidUntrusted,
    /// 形式が対応外・読めない。または信頼できる根に届かない署名の後ろに、後の署名などが足されている。
    Unverifiable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureInfo {
    /// 署名欄の名前（/T）。
    pub field: Option<String>,
    pub status: SignatureStatus,
    /// 署名者の証明書の subject（CN。無ければ subject 全体）。
    pub signer: Option<String>,
    /// 署名属性 signingTime、無ければ /M。
    pub time: Option<SignTime>,
    /// 署名辞書の /Reason（署名した範囲の中の値）。
    pub reason: Option<String>,
    /// 署名者の証明書の表示用の中身。
    pub cert: Option<SignerCert>,
}

/// 署名者の証明書の表示用の中身。鍵は持たない。文字は外部入力のまま（画面で整える）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignerCert {
    pub subject: String,
    /// 発行元（CN。無ければ名前全体）。
    pub issuer: String,
    /// 自分で自分に発行している（発行元と主体が同じ）。
    pub self_issued: bool,
    /// 通し番号（16進）。
    pub serial: String,
    pub not_before: CertDay,
    pub not_after: CertDay,
    /// 証明書（DER）の SHA-256（16進、2桁ずつ `:` 区切り）。
    pub fingerprint: String,
}

/// `data` の署名を検証する。信頼する根が無いので、署名が正しくても「有効」にはならない
/// （[`SignatureStatus::ValidUntrusted`]）。根を渡すときは [`verify_signatures_with_roots`]。
pub fn verify_signatures(data: &[u8], limits: &Limits) -> Result<Vec<SignatureInfo>, SignError> {
    verify_signatures_with_roots(data, limits, &[])
}

/// `roots`（DER の証明書）を信頼する根として検証する。読めない根は無視する。
pub fn verify_signatures_with_roots(
    data: &[u8],
    limits: &Limits,
    roots: &[&[u8]],
) -> Result<Vec<SignatureInfo>, SignError> {
    guard(|| Ok(verify(data, "", limits, roots))).map_err(SignError::from)?
}

/// [`verify_signatures`] の暗号化した PDF 版。読むだけなので権限は問わない。
pub fn verify_signatures_with_password(
    data: &[u8],
    password: &str,
    limits: &Limits,
) -> Result<Vec<SignatureInfo>, SignError> {
    verify_signatures_with_roots_and_password(data, password, limits, &[])
}

/// [`verify_signatures_with_roots`] の暗号化した PDF 版。
pub fn verify_signatures_with_roots_and_password(
    data: &[u8],
    password: &str,
    limits: &Limits,
    roots: &[&[u8]],
) -> Result<Vec<SignatureInfo>, SignError> {
    guard(|| Ok(verify(data, password, limits, roots))).map_err(SignError::from)?
}

/// 署名ごとに「その署名の範囲より後ろに追記があるか」。並びは [`verify_signatures`] と同じ。
/// 後ろの署名が暗号として合っていると、間の改変があっても前の署名は「署名後に変更あり」にならないので、
/// 画面はこれも出す。追記の中身が署名の追加だけかは見ない。範囲が読めない署名は `true`。
pub fn appended_after_signatures(data: &[u8], limits: &Limits) -> Result<Vec<bool>, SignError> {
    appended_after_signatures_with_password(data, "", limits)
}

/// [`appended_after_signatures`] の暗号化した PDF 版。
pub fn appended_after_signatures_with_password(
    data: &[u8],
    password: &str,
    limits: &Limits,
) -> Result<Vec<bool>, SignError> {
    guard(|| {
        Ok((|| {
            let doc = open_lopdf(data, password, limits)?;
            Ok(collect(&doc, limits)?
                .iter()
                .map(|r| {
                    r.range
                        .is_none_or(|a| a[2].saturating_add(a[3]) < data.len())
                })
                .collect())
        })())
    })
    .map_err(SignError::from)?
}

struct Raw {
    field: Option<String>,
    range: Option<[usize; 4]>,
    contents: Vec<u8>,
    /// /Contents が上限（`max_signature_bytes`）を超えた。この署名だけ確認できない。
    oversize: bool,
    m: Option<SignTime>,
    reason: Option<String>,
}

fn verify(
    data: &[u8],
    password: &str,
    limits: &Limits,
    roots: &[&[u8]],
) -> Result<Vec<SignatureInfo>, SignError> {
    let doc = open_lopdf(data, password, limits)?;
    let raws = collect(&doc, limits)?;
    let roots: Vec<Certificate> = roots
        .iter()
        .filter_map(|r| Certificate::from_der(r).ok())
        .collect();
    let end_of = |r: &Raw| r.range.map_or(0, |a| a[2].saturating_add(a[3]));
    // 末尾の追記を打ち消せるのは、暗号として合っている後ろの署名だけなので、末尾が後ろのものから順に調べる。
    let mut order: Vec<usize> = (0..raws.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(end_of(&raws[i])));
    let mut done: Vec<Option<(SignatureInfo, bool)>> = vec![None; raws.len()];
    for &i in &order {
        let raw = &raws[i];
        // 後ろの署名の1区間目（= 穴の手前まで）がこの署名の末尾まで含み、その署名が暗号として合っているなら、
        // 末尾の追記は後の署名のもの。
        let later = raw.range.is_some_and(|a| {
            let end = a[2].saturating_add(a[3]);
            done.iter().zip(&raws).any(|(d, o)| {
                matches!((d, o.range), (Some((_, true)), Some(b))
                    if b[1] >= end && end_of(o) > end)
            })
        });
        let (mut s, ok) = check(data, raw, later, &roots, limits);
        s.cert = leaf_cert(raw).as_ref().map(describe);
        done[i] = Some((s, ok));
    }
    Ok(done.into_iter().flatten().map(|(i, _)| i).collect())
}

fn collect(doc: &Document, limits: &Limits) -> Result<Vec<Raw>, SignError> {
    let Some(af) = doc
        .trailer
        .get(b"Root")
        .ok()
        .and_then(|r| doc.dereference(r).ok())
        .and_then(|(_, o)| o.as_dict().ok())
        .and_then(|c| c.get(b"AcroForm").ok())
        .and_then(|a| doc.dereference(a).ok())
        .and_then(|(_, o)| o.as_dict().ok())
    else {
        return Ok(Vec::new());
    };
    let mut stack: Vec<(&Object, usize)> = match af.get(b"Fields") {
        Ok(f) => vec![(f, 0)],
        Err(_) => return Ok(Vec::new()),
    };
    let mut seen = 0usize;
    let mut out = Vec::new();
    while let Some((o, depth)) = stack.pop() {
        let Ok((_, o)) = doc.dereference(o) else {
            continue;
        };
        if let Ok(a) = o.as_array() {
            if depth < limits.max_nesting_depth {
                stack.extend(a.iter().rev().map(|x| (x, depth + 1)));
            }
            continue;
        }
        let Ok(f) = o.as_dict() else { continue };
        seen += 1;
        if seen > limits.max_objects {
            return Err(SignError::TooLarge(Limit::Objects));
        }
        if let Ok(k) = f.get(b"Kids")
            && depth < limits.max_nesting_depth
        {
            stack.push((k, depth + 1));
        }
        if f.get(b"FT").and_then(Object::as_name).ok() != Some(b"Sig") {
            continue;
        }
        let Some(v) = f
            .get(b"V")
            .ok()
            .and_then(|v| doc.dereference(v).ok())
            .and_then(|(_, o)| o.as_dict().ok())
        else {
            continue; // 未署名の欄
        };
        if out.len() >= limits.max_signatures {
            return Err(SignError::TooLarge(Limit::Objects));
        }
        out.push(raw(doc, f, v, limits)?);
    }
    // 欄は後ろから積んだので、並びは文書の順。
    Ok(out)
}

fn raw(
    doc: &Document,
    field: &Dictionary,
    v: &Dictionary,
    limits: &Limits,
) -> Result<Raw, SignError> {
    let contents = match v.get(b"Contents") {
        Ok(Object::String(s, _)) => s.clone(),
        _ => Vec::new(),
    };
    let oversize = contents.len() > limits.max_signature_bytes;
    let contents = if oversize { Vec::new() } else { contents };
    let range = v
        .get(b"ByteRange")
        .ok()
        .and_then(|r| doc.dereference(r).ok())
        .and_then(|(_, o)| o.as_array().ok())
        .and_then(|a| {
            let n: Vec<usize> = a
                .iter()
                .map(|o| o.as_i64().ok().and_then(|n| usize::try_from(n).ok()))
                .collect::<Option<_>>()?;
            <[usize; 4]>::try_from(n).ok()
        });
    let m = match v.get(b"M") {
        Ok(Object::String(s, _)) => pdf_date(s),
        _ => None,
    };
    let reason = match v.get(b"Reason") {
        Ok(Object::String(s, _)) => super::text_string(s),
        _ => None,
    };
    Ok(Raw {
        reason,
        field: super::field_name(field),
        range,
        contents,
        oversize,
        m,
    })
}

/// `D:YYYYMMDDHHmmSS` に時差（`+09'00'` など）があれば引いて UTC にする。時差が無いか `Z` はそのまま。
fn pdf_date(s: &[u8]) -> Option<SignTime> {
    let s = s.strip_prefix(b"D:")?;
    let n = |a: usize, l: usize| -> Option<u32> {
        let d = s.get(a..a + l)?;
        d.iter()
            .all(u8::is_ascii_digit)
            .then(|| d.iter().fold(0, |x, &c| x * 10 + u32::from(c - b'0')))
    };
    let t = SignTime {
        year: u16::try_from(n(0, 4)?).ok()?,
        month: u8::try_from(n(4, 2)?).ok()?,
        day: u8::try_from(n(6, 2)?).ok()?,
        hour: u8::try_from(n(8, 2)?).ok()?,
        minute: u8::try_from(n(10, 2)?).ok()?,
        second: u8::try_from(n(12, 2)?).ok()?,
    };
    let sign: i64 = match s.get(14) {
        Some(b'+') => 1,
        Some(b'-') => -1,
        _ => return Some(t),
    };
    let offset = i64::from(n(15, 2)?) * 3600 + i64::from(n(18, 2).unwrap_or(0)) * 60;
    let local = DateTime::new(t.year, t.month, t.day, t.hour, t.minute, t.second).ok()?;
    let secs = i64::try_from(local.unix_duration().as_secs()).ok()? - sign * offset;
    let d = DateTime::from_unix_duration(Duration::from_secs(u64::try_from(secs).ok()?)).ok()?;
    Some(SignTime {
        year: d.year(),
        month: d.month(),
        day: d.day(),
        hour: d.hour(),
        minute: d.minutes(),
        second: d.seconds(),
    })
}

/// DER の先頭の1要素の長さだけ切り出す（/Contents の後ろは 0 の詰め物）。
fn der_prefix(b: &[u8]) -> Option<&[u8]> {
    if *b.first()? != 0x30 {
        return None;
    }
    let l = *b.get(1)?;
    // mutants: equivalent — `<=`・`==` で変わるのは 128 バイト未満の長さ指定だけで、そんなに短い CMS は SignedData になれず、どちらも「確認できない」
    let (head, len) = if l < 0x80 {
        (2, usize::from(l))
    } else {
        let n = usize::from(l & 0x7f);
        // mutants: equivalent — 変異で通る不定長・5バイト以上の長さは、後の DER の読みか長さの検査で必ず落ちて同じ「確認できない」。4バイト長（16 MiB 以上）は上限（max_signature_bytes）より大きく届かない
        if n == 0 || n > 4 {
            return None;
        }
        // mutants: untested — `2 * n` は n = 2（長さが 256〜65535）だけ同じ。1 バイト・3 バイト長の CMS は自作では作れない
        let bytes = b.get(2..2 + n)?;
        (
            // mutants: untested — 上と同じ（n = 2 だけ `2 * n` と同じ）
            2 + n,
            // mutants: equivalent — `a << 8` の下位 8 ビットは 0 で `x` は 8 ビット。`|` と `^` は同じ
            bytes.iter().fold(0, |a, &x| (a << 8) | usize::from(x)),
        )
    };
    b.get(..head.checked_add(len)?)
}

fn info(
    raw: &Raw,
    status: SignatureStatus,
    signer: Option<String>,
    time: Option<SignTime>,
) -> SignatureInfo {
    SignatureInfo {
        field: raw.field.clone(),
        status,
        signer,
        time: time.or(raw.m),
        reason: raw.reason.clone(),
        cert: None,
    }
}

/// 署名者の証明書。`check` と同じ決め方（`leaf_of`）。
fn leaf_cert(raw: &Raw) -> Option<Certificate> {
    let signed = signed_data(&raw.contents)?;
    leaf_of(&signed, &certificates(&signed)).cloned()
}

fn signed_data(contents: &[u8]) -> Option<SignedData> {
    ContentInfo::from_der(der_prefix(contents)?)
        .and_then(|ci| ci.content.decode_as::<SignedData>())
        .ok()
}

fn certificates(signed: &SignedData) -> Vec<&Certificate> {
    signed
        .certificates
        .as_ref()
        .map(|s| {
            s.0.iter()
                .filter_map(|c| match c {
                    CertificateChoices::Certificate(c) => Some(c),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn leaf_of<'a>(signed: &SignedData, certs: &[&'a Certificate]) -> Option<&'a Certificate> {
    let [si] = signed.signer_infos.0.as_slice() else {
        return None;
    };
    match &si.sid {
        SignerIdentifier::IssuerAndSerialNumber(s) => certs.iter().copied().find(|c| {
            c.tbs_certificate().issuer() == &s.issuer
                // mutants: untested — 署名者の証明書は自作の署名では鎖の先頭で、先頭より前に発行者か番号だけ同じ証明書を置いた署名を作れない
                && c.tbs_certificate().serial_number() == &s.serial_number
        }),
        _ => None,
    }
}

fn describe(c: &Certificate) -> SignerCert {
    let t = c.tbs_certificate();
    let day = |t: Time| {
        let d = t.to_date_time();
        CertDay {
            year: d.year(),
            month: d.month(),
            day: d.day(),
        }
    };
    let hex = |b: &[u8], sep: &str| {
        b.iter()
            .map(|x| format!("{x:02X}"))
            .collect::<Vec<_>>()
            .join(sep)
    };
    SignerCert {
        subject: name_of(t.subject()),
        issuer: name_of(t.issuer()),
        self_issued: t.subject() == t.issuer(),
        serial: hex(t.serial_number().as_bytes(), ""),
        not_before: day(t.validity().not_before),
        not_after: day(t.validity().not_after),
        fingerprint: c
            .to_der()
            .map(|d| hex(&Sha256::digest(d), ":"))
            .unwrap_or_default(),
    }
}

fn check(
    data: &[u8],
    raw: &Raw,
    later_signature: bool,
    roots: &[Certificate],
    limits: &Limits,
) -> (SignatureInfo, bool) {
    use SignatureStatus::{Appended, Modified, Unverifiable, Valid, ValidUntrusted};
    // 2つ目の値は「ダイジェストも署名値も合う」（後ろの署名自体の追記は問わない）（信頼は問わない）。
    let unverifiable = |signer, time| (info(raw, Unverifiable, signer, time), false);
    if raw.oversize {
        return unverifiable(None, None);
    }
    // 範囲: [0, a, b, c]。穴（a..b）が /Contents の `<…>` と同じ大きさ。
    let Some([zero, a, b, c]) = raw.range else {
        return unverifiable(None, None);
    };
    let end = b.checked_add(c);
    let hole_ok = zero == 0
        && a <= b
        && end.is_some_and(|e| e <= data.len())
        && b > a
        && data.get(a) == Some(&b'<')
        && data.get(b - 1) == Some(&b'>')
        && hole_matches(&data[a + 1..b - 1], &raw.contents);
    let (true, Some(end)) = (hole_ok, end) else {
        return unverifiable(None, None);
    };
    let Some(signed) = signed_data(&raw.contents) else {
        return unverifiable(None, None);
    };
    let certs = certificates(&signed);
    if certs.len() > limits.max_signer_certs {
        return unverifiable(None, None);
    }
    let [si] = signed.signer_infos.0.as_slice() else {
        return unverifiable(None, None);
    };
    let leaf = leaf_of(&signed, &certs);
    let signer = leaf.map(|c| name_of(c.tbs_certificate().subject()));
    let time = si
        .signed_attrs
        .as_ref()
        .and_then(|a| a.iter().find(|a| a.oid == ID_SIGNING_TIME))
        .and_then(|a| a.values.get(0))
        .and_then(|v| v.decode_as::<Time>().ok())
        .map(|t| t.to_date_time())
        .map(|d| SignTime {
            year: d.year(),
            month: d.month(),
            day: d.day(),
            hour: d.hour(),
            minute: d.minutes(),
            second: d.seconds(),
        });
    let (Some(leaf), Some(attrs)) = (leaf, si.signed_attrs.as_ref()) else {
        return unverifiable(signer, time);
    };
    let md = attrs
        .iter()
        .find(|a| a.oid == ID_MESSAGE_DIGEST)
        .and_then(|a| a.values.get(0))
        .and_then(|v| v.decode_as::<OctetString>().ok());
    let (Some(md), true) = (md, si.digest_alg.oid == ID_SHA256) else {
        return unverifiable(signer, time);
    };
    let digest = Sha256::new()
        .chain_update(&data[..a])
        .chain_update(&data[b..end])
        .finalize();
    let signed_ok = md.as_bytes() == digest.as_slice();
    // 署名値は属性全体（SET OF として再符号化）に対する署名。
    let sig_ok = attrs.to_der().ok().and_then(|msg| {
        verify_sig(
            leaf.tbs_certificate().subject_public_key_info(),
            &msg,
            si.signature.as_bytes(),
        )
    });
    let Some(sig_ok) = sig_ok else {
        return unverifiable(signer, time);
    };
    let appended = end < data.len() && !later_signature;
    let is_trusted = trusted(leaf, &certs, roots, limits);
    // 後ろの署名が前の追記を打ち消せる条件。根が渡されているときは根まで届くことも要る。
    let cancels = signed_ok && sig_ok && (roots.is_empty() || is_trusted);
    if !signed_ok || !sig_ok {
        return (info(raw, Modified, signer, time), cancels);
    }
    if appended {
        return (info(raw, Appended, signer, time), cancels);
    }
    // 追記が後ろの署名で打ち消されていても、信頼していない署名は「追記なし」のときだけ有効と言う。
    let status = if is_trusted {
        Valid
    } else if end == data.len() {
        ValidUntrusted
    } else {
        Unverifiable
    };
    (info(raw, status, signer, time), cancels)
}

/// 穴の中身（16進、空白は無視、大小は問わない）が lopdf の読んだ /Contents と同じか。
fn hole_matches(hole: &[u8], contents: &[u8]) -> bool {
    let mut digits = hole.iter().filter(|c| !c.is_ascii_whitespace());
    let mut want = contents.iter();
    loop {
        let (hi, lo) = (digits.next(), digits.next());
        let (Some(hi), Some(lo)) = (hi, lo) else {
            return hi.is_none() && want.next().is_none();
        };
        let nib = |c: &u8| char::from(*c).to_digit(16);
        match (nib(hi), nib(lo), want.next()) {
            (Some(h), Some(l), Some(&w)) if h * 16 + l == u32::from(w) => {}
            _ => return false,
        }
    }
}

/// 公開鍵 `spki` で `msg`（SHA-256）の署名 `sig` を確かめる。鍵・形が対応外なら `None`。
fn verify_sig(spki: &SubjectPublicKeyInfoOwned, msg: &[u8], sig: &[u8]) -> Option<bool> {
    let der = spki.to_der().ok()?;
    if spki.algorithm.oid == OID_EC {
        use p256::ecdsa::signature::Verifier;
        let key = p256::ecdsa::VerifyingKey::from_public_key_der(&der).ok()?;
        let sig = p256::ecdsa::DerSignature::try_from(sig).ok()?;
        Some(key.verify(msg, &sig).is_ok())
    } else if spki.algorithm.oid == OID_RSA {
        use rsa::pkcs8::DecodePublicKey;
        use rsa::signature::Verifier;
        use rsa::traits::PublicKeyParts;
        let key = rsa::PublicKey::from_public_key_der(&der).ok()?;
        if key.n().bit_width() as usize > MAX_RSA_BITS {
            return None;
        }
        let key = rsa::pkcs1v15::VerifyingKey::<Sha256>::new(key);
        let Ok(sig) = rsa::pkcs1v15::Signature::try_from(sig) else {
            return Some(false);
        };
        Some(key.verify(msg, &sig).is_ok())
    } else {
        None
    }
}

fn name_of(n: &x509_cert::name::Name) -> String {
    match n.common_name() {
        Ok(Some(DirectoryString::Utf8String(cn))) => cn,
        Ok(Some(DirectoryString::PrintableString(cn))) => cn.as_str().to_owned(),
        _ => n.to_string(),
    }
}

/// `cert` から、証明書 `chain`（/Contents 内）をたどって `roots` のどれかに届くか。
fn trusted(
    leaf: &Certificate,
    chain: &[&Certificate],
    roots: &[Certificate],
    limits: &Limits,
) -> bool {
    let mut cur = leaf;
    for _ in 0..=limits.max_signer_certs {
        if roots.iter().any(|r| r == cur) {
            return true;
        }
        let issuer = cur.tbs_certificate().issuer();
        let (Ok(tbs), alg) = (
            cur.tbs_certificate().to_der(),
            cur.signature_algorithm().oid,
        ) else {
            return false;
        };
        if alg != OID_ECDSA_SHA256 && alg != OID_SHA256_RSA {
            return false;
        }
        let Some(sig) = cur.signature().as_bytes() else {
            return false;
        };
        let signs = |p: &Certificate| {
            p.tbs_certificate().subject() == issuer
                && verify_sig(p.tbs_certificate().subject_public_key_info(), &tbs, sig)
                    == Some(true)
        };
        if roots.iter().any(signs) {
            return true;
        }
        match chain.iter().copied().find(|p| *p != cur && signs(p)) {
            Some(p) => cur = p,
            None => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::hole_matches;

    #[test]
    fn hole_must_equal_contents() {
        let c = [0x30, 0xAB, 0x00];
        assert!(hole_matches(b"30ab00", &c));
        assert!(hole_matches(b"30AB00", &c));
        assert!(hole_matches(b" 30\nAB\r\t00 ", &c), "空白は無視");
        assert!(!hole_matches(b"30ab01", &c));
        assert!(!hole_matches(b"30ab", &c), "短い");
        assert!(!hole_matches(b"30ab0000", &c), "長い");
        assert!(!hole_matches(b"30ab0", &c), "奇数桁");
        assert!(!hole_matches(b"30abzz", &c), "16進でない");
        assert!(hole_matches(b"", &[]));
    }
}

#[cfg(test)]
mod date_tests {
    use super::*;

    #[test]
    fn pdf_date_offset_becomes_utc() {
        let h = |s: &str| pdf_date(s.as_bytes()).map(|t| (t.day, t.hour));
        assert_eq!(h("D:20260102030405+09'00'"), Some((1, 18)));
        assert_eq!(h("D:20260102030405-02'30'"), Some((2, 5)));
        assert_eq!(h("D:20260102030405Z"), Some((2, 3)));
    }
}
