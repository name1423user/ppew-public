//! 電子署名の作成（PD-M1-5a、D-124）。追記保存で署名欄（Sig フィールド）に署名を足す。
//! /ByteRange と /Contents（PKCS#7/CMS、`adbe.pkcs7.detached`）を入れ、元のバイト列は変えない。
//!
//! 証明書は .p12 で受け取る。パスワードは `Zeroizing` で受け取り、使い終わったら（この関数を出るときに）消す。
//! 証明書・パスワードはログにも `Debug` にも出さない（`SignRequest` は `Debug` を持たない）。
//! 見た目は名前と日付だけ（画像は後）。文字は Helvetica で出すので、ASCII 以外は `?` にする。

mod cms_sig;
mod verify;

pub use verify::{SignatureInfo, SignatureStatus, verify_signatures, verify_signatures_with_roots};

use lopdf::{Dictionary, IncrementalDocument, Object, Stream, StringFormat, dictionary};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::load::{Limit, Limits, OpenError, guard, open_lopdf};

/// 署名値を入れておく場所（バイト数）。これに収まらない署名は断る。
const CAPACITY: usize = 12 * 1024;
/// /ByteRange に先に入れておく10桁の数。後で同じ桁数の数に置き換える。
const PLACEHOLDER: i64 = 9_999_999_999;

/// 署名の日時（UTC）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// 証明書の有効期間の端の日（UTC）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct CertDay {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

/// 選んだ .p12 の表示用の要約。鍵・パスワードは含めない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertSummary {
    /// 主体の共通名（CN）。無ければ組織名（O）、それも無ければ空。
    pub subject: String,
    pub not_before: CertDay,
    pub not_after: CertDay,
}

/// .p12 の証明書の主体と有効期間を読む。パスワードが違う・壊れている・大きすぎるときは `SignError`。
/// 鍵は読んだ後すぐ消す（返り値に含めない）。
pub fn read_cert_summary(
    p12: &[u8],
    password: &str,
    limits: &Limits,
) -> Result<CertSummary, SignError> {
    cms_sig::Identity::load(p12, password, limits)?.summary()
}

/// 署名の依頼。`Debug` は持たない（パスワードを出さないため）。
pub struct SignRequest<'a> {
    /// .p12 / .pfx の中身。
    pub p12: &'a [u8],
    /// .p12 のパスワード。使い終わったら消える。
    pub password: Zeroizing<String>,
    /// 新しい署名欄を置くページ（0 から）。`field` が `Some` のときは使わない。
    pub page: usize,
    /// 新しい署名欄の `[x1, y1, x2, y2]`（PDF の用紙の座標）。幅か高さが 0 なら見えない署名。
    pub rect: [f32; 4],
    /// 署名する既存の署名欄の名前。`None` なら新しい欄を作る。
    pub field: Option<&'a str>,
    /// 見た目に出す名前。
    pub signer_name: &'a str,
    pub time: SignTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignError {
    /// PDF が読めない・上限を超えた・パスワードが要る。
    Open(OpenError),
    /// 証明書が読めない（パスワードが違う場合を含む）・鍵が無い。
    Certificate,
    /// 対応していない鍵（RSA と P-256 だけ）。
    UnsupportedKey,
    /// .p12 の大きさか証明書の数が上限を超えた。
    TooLarge(Limit),
    /// ページが無い。
    NoPage,
    /// 署名欄が無い・署名済み・使えない形。
    NoField,
    /// 値が不正（日時・座標）。
    Invalid,
    /// 署名が入れ物に収まらない。
    SignatureTooBig,
    /// 追記できない形、または署名の作成に失敗した。
    Unsupported,
}

impl std::fmt::Display for SignError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Open(e) => return e.fmt(f),
            Self::Certificate => "証明書を読めません。パスワードが違う可能性があります",
            Self::UnsupportedKey => "この種類の鍵では署名できません",
            Self::TooLarge(_) => "証明書が大きすぎます",
            Self::NoPage => "ページがありません",
            Self::NoField => "署名できる署名欄がありません",
            Self::Invalid => "署名の値が正しくありません",
            Self::SignatureTooBig => "署名が大きすぎて入りません",
            Self::Unsupported => "このファイルには署名できません",
        })
    }
}

impl std::error::Error for SignError {}

impl From<OpenError> for SignError {
    fn from(e: OpenError) -> Self {
        Self::Open(e)
    }
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let tail = hay.get(from..)?;
    tail.windows(needle.len())
        .position(|w| w == needle)
        .map(|i| i + from)
}

/// ASCII だけにして、`( ) \` を逃がす。
fn pdf_ascii(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

fn appearance(rect: [f32; 4], name: &str, t: &SignTime) -> Stream {
    let (w, h) = ((rect[2] - rect[0]).abs(), (rect[3] - rect[1]).abs());
    let size = (h / 4.0).clamp(4.0, 10.0);
    let content = format!(
        "0.5 w 0.25 0.25 {} {} re S BT /F1 {size} Tf 4 {} Td ({}) Tj 0 -{} Td ({}) Tj ET",
        (w - 0.5).max(0.0),
        (h - 0.5).max(0.0),
        h - size - 3.0,
        pdf_ascii(&format!("Digitally signed by {name}")),
        size + 2.0,
        pdf_ascii(&format!(
            "Date: {:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
            t.year, t.month, t.day, t.hour, t.minute, t.second
        )),
    );
    let dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => vec![0.into(), 0.into(), w.into(), h.into()],
        "Resources" => dictionary! {
            "Font" => dictionary! {
                "F1" => dictionary! {
                    "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
                },
            },
        },
    };
    Stream::new(dict, content.into_bytes())
}

/// 欄の名前（PDFDocEncoding の ASCII か UTF-16BE）を文字列にする。
fn field_name(d: &Dictionary) -> Option<String> {
    let s = d.get(b"T").ok()?.as_str().ok()?;
    match s.strip_prefix(&[0xFE, 0xFF]) {
        Some(u) => String::from_utf16(
            &u.as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect::<Vec<_>>(),
        )
        .ok(),
        None => Some(s.iter().map(|&b| char::from(b)).collect()),
    }
}

/// 辞書の `key` の配列（直接でも間接でも）の末尾に `item` を足す。
fn push_ref(
    inc: &mut IncrementalDocument,
    d: &mut Dictionary,
    key: &[u8],
    item: lopdf::ObjectId,
) -> Result<(), SignError> {
    match d.get(key) {
        Err(_) => d.set(key, vec![Object::Reference(item)]),
        Ok(Object::Array(_)) => match d.get_mut(key) {
            Ok(Object::Array(a)) => a.push(item.into()),
            _ => return Err(SignError::Unsupported),
        },
        Ok(Object::Reference(id)) => {
            let id = *id;
            inc.opt_clone_object_to_new_document(id)
                .map_err(|_| SignError::Unsupported)?;
            match inc.new_document.get_object_mut(id) {
                Ok(Object::Array(a)) => a.push(item.into()),
                _ => return Err(SignError::Unsupported),
            }
        }
        Ok(_) => return Err(SignError::Unsupported),
    }
    Ok(())
}

/// `data`（PDF）に署名を足した新しいバイト列を返す。先頭の `data.len()` バイトは `data` と同じ。
pub fn sign_pdf(
    data: &[u8],
    request: SignRequest<'_>,
    limits: &Limits,
) -> Result<Vec<u8>, SignError> {
    // `request` はこの関数を出るときに落ちて、パスワードが消える。
    guard(|| Ok(sign(data, &request, limits))).map_err(SignError::from)?
}

fn sign(data: &[u8], req: &SignRequest<'_>, limits: &Limits) -> Result<Vec<u8>, SignError> {
    let t = &req.time;
    let date_ok = (1950..=2049).contains(&t.year)
        && (1..=12).contains(&t.month)
        && (1..=31).contains(&t.day)
        && t.hour < 24
        && t.minute < 60
        && t.second < 60;
    if !date_ok || !req.rect.iter().all(|v| v.is_finite()) {
        return Err(SignError::Invalid);
    }
    let identity = cms_sig::Identity::load(req.p12, &req.password, limits)?;

    if !data.starts_with(b"%PDF-") {
        return Err(SignError::Unsupported);
    }
    let doc = open_lopdf(data, "", limits)?;
    if doc.xref_recovery.is_some() {
        return Err(SignError::Unsupported);
    }
    let root = doc
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .map_err(|_| SignError::Unsupported)?;
    let mut catalog = doc
        .get_dictionary(root)
        .map_err(|_| SignError::Unsupported)?
        .clone();
    let (acro_id, mut acro) = match catalog.get(b"AcroForm") {
        Ok(Object::Reference(r)) => (
            Some(*r),
            doc.get_dictionary(*r)
                .map_err(|_| SignError::Unsupported)?
                .clone(),
        ),
        Ok(Object::Dictionary(d)) => (None, d.clone()),
        Err(_) => (None, Dictionary::new()),
        Ok(_) => return Err(SignError::Unsupported),
    };
    let fields: Vec<(lopdf::ObjectId, Dictionary)> = match acro.get(b"Fields") {
        Ok(f) => doc
            .dereference(f)
            .ok()
            .and_then(|(_, o)| o.as_array().ok())
            .map(|a| {
                a.iter()
                    .filter_map(|o| {
                        let id = o.as_reference().ok()?;
                        Some((id, doc.get_dictionary(id).ok()?.clone()))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    };

    let rect;
    let target = match req.field {
        Some(name) => {
            let (id, f) = fields
                .iter()
                .find(|(_, f)| {
                    field_name(f).as_deref() == Some(name)
                        && f.get(b"FT").and_then(Object::as_name).ok() == Some(b"Sig")
                        && f.get(b"V").is_err()
                        && f.get(b"Kids").is_err()
                })
                .ok_or(SignError::NoField)?;
            let r = f
                .get(b"Rect")
                .and_then(Object::as_array)
                .map_err(|_| SignError::NoField)?;
            let nums: Vec<f32> = r.iter().filter_map(|o| o.as_float().ok()).collect();
            rect = <[f32; 4]>::try_from(nums).map_err(|_| SignError::NoField)?;
            Target::Existing(*id, f.clone())
        }
        None => {
            rect = req.rect;
            if req.page >= limits.max_pages {
                return Err(SignError::NoPage);
            }
            let page_id = doc.page_iter().nth(req.page).ok_or(SignError::NoPage)?;
            let used: Vec<String> = fields.iter().filter_map(|(_, f)| field_name(f)).collect();
            let name = (1..)
                .map(|n| format!("Signature{n}"))
                .find(|n| !used.contains(n))
                .ok_or(SignError::Unsupported)?;
            let page = doc
                .get_dictionary(page_id)
                .map_err(|_| SignError::Unsupported)?
                .clone();
            Target::New(page_id, page, name)
        }
    };
    let mut inc = IncrementalDocument::create_from(data.to_vec(), doc);

    let [x1, y1, x2, y2] = rect;
    let (l, r, b, tp) = (x1.min(x2), x1.max(x2), y1.min(y2), y1.max(y2));
    let rect = [l, b, r, tp];
    let visible = r > l && tp > b;
    let rect_obj = Object::Array(rect.iter().map(|&v| Object::Real(f64::from(v))).collect());
    let ap = visible.then(|| {
        let id = inc
            .new_document
            .add_object(appearance(rect, req.signer_name, t));
        dictionary! { "N" => id }
    });

    let mut sig = dictionary! {
        "Type" => "Sig",
        "Filter" => "Adobe.PPKLite",
        "SubFilter" => "adbe.pkcs7.detached",
        "ByteRange" => vec![
            0.into(), PLACEHOLDER.into(), PLACEHOLDER.into(), PLACEHOLDER.into(),
        ],
        "Contents" => Object::String(vec![0; CAPACITY], StringFormat::Hexadecimal),
        "M" => Object::string_literal(format!(
            "D:{:04}{:02}{:02}{:02}{:02}{:02}Z",
            t.year, t.month, t.day, t.hour, t.minute, t.second
        )),
    };
    if req.signer_name.is_ascii() {
        sig.set("Name", Object::string_literal(req.signer_name));
    }
    let sig_id = inc.new_document.add_object(sig);

    match target {
        Target::Existing(id, mut f) => {
            f.set("V", sig_id);
            if let Some(ap) = ap {
                f.set("AP", ap);
            }
            inc.new_document.set_object(id, f);
        }
        Target::New(page_id, mut page, name) => {
            let mut widget = dictionary! {
                "Type" => "Annot",
                "Subtype" => "Widget",
                "FT" => "Sig",
                "T" => Object::string_literal(name),
                "Rect" => rect_obj,
                "F" => 132, // 印刷する・ロック
                "P" => page_id,
                "V" => sig_id,
            };
            if let Some(ap) = ap {
                widget.set("AP", ap);
            }
            let widget_id = inc.new_document.add_object(widget);
            push_ref(&mut inc, &mut page, b"Annots", widget_id)?;
            inc.new_document.set_object(page_id, page);
            push_ref(&mut inc, &mut acro, b"Fields", widget_id)?;
        }
    }
    acro.set("SigFlags", 3); // 署名あり・追記だけ
    match acro_id {
        Some(id) => inc.new_document.set_object(id, acro),
        None => {
            catalog.set("AcroForm", acro);
            inc.new_document.set_object(root, catalog);
        }
    }

    let mut out = Vec::with_capacity(data.len() + 2 * CAPACITY + 4096);
    inc.save_to(&mut out).map_err(|_| SignError::Unsupported)?;

    // 置いた場所を追記の部分から探して、/ByteRange を本物にする。
    let start = data.len();
    let hole = {
        let mut pat = Vec::with_capacity(2 * CAPACITY + 2);
        pat.push(b'<');
        pat.resize(1 + 2 * CAPACITY, b'0');
        pat.push(b'>');
        let lt = find(&out, &pat, start).ok_or(SignError::Unsupported)?;
        (lt, lt + pat.len())
    };
    let total = out.len();
    let range = [0, hole.0, hole.1, total - hole.1];
    let mut at = start;
    for v in &range[1..] {
        let p = find(&out, b"9999999999", at).ok_or(SignError::Unsupported)?;
        out[p..p + 10].copy_from_slice(format!("{v:010}").as_bytes());
        // mutants: equivalent — `p` の10バイトは直前に本物の値で上書き済みで、`p - 10` から探しても次の 9999999999 は同じ所
        at = p + 10;
    }
    let digest = Sha256::new()
        .chain_update(&out[..hole.0])
        .chain_update(&out[hole.1..])
        .finalize();
    let der = identity.sign(&digest, t)?;
    // mutants: untested — `>=` は署名がちょうど CAPACITY バイトのときだけ違い、その長さの証明書を作れない（`==` は大きすぎる証明書のテストで固定）
    if der.len() > CAPACITY {
        return Err(SignError::SignatureTooBig);
    }
    let hex: String = der.iter().map(|b| format!("{b:02X}")).collect();
    out[hole.0 + 1..hole.0 + 1 + hex.len()].copy_from_slice(hex.as_bytes());
    Ok(out)
}

enum Target {
    Existing(lopdf::ObjectId, Dictionary),
    New(lopdf::ObjectId, Dictionary, String),
}
