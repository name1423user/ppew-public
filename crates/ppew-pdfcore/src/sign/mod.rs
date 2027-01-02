//! 電子署名の作成（PD-M1-5a、D-124）。追記保存で署名欄（Sig フィールド）に署名を足す。
//! /ByteRange と /Contents（PKCS#7/CMS、`adbe.pkcs7.detached`）を入れ、元のバイト列は変えない。
//!
//! 証明書は .p12 で受け取る。パスワードは `Zeroizing` で受け取り、使い終わったら（この関数を出るときに）消す。
//! 証明書・パスワードはログにも `Debug` にも出さない（`SignRequest` は `Debug` を持たない）。
//! 見た目は名前・日付・理由の文字と、手書きの線（左側）。文字は既定で Helvetica（ASCII 以外は `?`）。`appearance_font` があればその TTF で描く。

mod cms_sig;
mod verify;

pub use crate::form::SignatureFieldInfo;
pub use verify::{
    SignatureInfo, SignatureStatus, SignerCert, appended_after_signatures,
    appended_after_signatures_with_password, verify_signatures, verify_signatures_with_password,
    verify_signatures_with_roots, verify_signatures_with_roots_and_password,
};

use lopdf::{Dictionary, IncrementalDocument, Object, Stream, StringFormat, dictionary};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::font_embed::{EmbeddedFont, add_objects, embed_subset, is_selector};
use crate::load::{
    Limit, Limits, OpenError, PasswordError, guard, open_fields, open_full, open_lopdf,
};
use crate::save::SaveError;

/// 署名欄を列挙する（未署名・署名済みの両方。文書の順）。壊れた参照・循環は読み飛ばす。
/// 欄の数が `limits.max_signatures` を超えたら `TooLarge(Objects)`、名前・入れ子はフォームの上限。
pub fn list_signature_fields(
    data: &[u8],
    limits: &Limits,
) -> Result<Vec<SignatureFieldInfo>, OpenError> {
    guard(|| {
        let doc = open_fields(data, "", limits)?;
        signature_fields(&doc, limits)
    })
}

/// 復号して列挙する。パスワードは読んだら捨てる。
pub fn list_signature_fields_with_password(
    data: &[u8],
    password: Zeroizing<String>,
    limits: &Limits,
) -> Result<Vec<SignatureFieldInfo>, PasswordError> {
    guard(|| {
        Ok((|| {
            let doc = open_fields(data, &password, limits)
                .map_err(|e| crate::load::classify(e, &password))?;
            signature_fields(&doc, limits).map_err(PasswordError::Open)
        })())
    })
    .map_err(PasswordError::Open)?
}

fn signature_fields(
    doc: &lopdf::Document,
    limits: &Limits,
) -> Result<Vec<SignatureFieldInfo>, OpenError> {
    let info = crate::form::form_info(doc, &crate::form::FormOptions::from_limits(limits))?;
    // 読み飛ばした欄が署名かもしれないので、署名の一覧は断る（「署名なし」と言わない）。
    if info.too_big > 0 {
        return Err(OpenError::TooLarge(Limit::NameLength));
    }
    let v = info.signature_fields;
    if v.len() > limits.max_signatures {
        return Err(OpenError::TooLarge(Limit::Objects));
    }
    Ok(v)
}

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

impl SignTime {
    /// UTC の日時を日本時間（固定の +9 時間、注釈の日付と同じ）にする。
    pub fn to_jst(self) -> Self {
        let Self {
            mut year,
            mut month,
            mut day,
            mut hour,
            ..
        } = self;
        hour += 9;
        if hour >= 24 {
            (hour, day) = (hour - 24, day + 1);
            let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let last = match month {
                2 => 28 + u8::from(leap),
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            if day > last {
                (day, month) = (1, month + 1);
            }
            if month > 12 {
                (month, year) = (1, year.saturating_add(1));
            }
        }
        Self {
            year,
            month,
            day,
            hour,
            ..self
        }
    }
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
    /// 署名辞書の /Reason・/Location・/ContactInfo（各 `MAX_INFO_CHARS` 文字まで。超えたら `Invalid`）。
    pub reason: Option<String>,
    pub location: Option<String>,
    pub contact: Option<String>,
    /// 見た目の文字に使う TrueType（.ttf）。あれば名前の日本語も描く（使う文字だけ部分化）。
    /// 無ければ Helvetica で、ASCII 以外は `?`。フォントに無い文字があれば `Invalid`。
    pub appearance_font: Option<Vec<u8>>,
    /// 見た目の左側に描く手書きの線（y は下向き、単位は任意）。`Some` なら文字は右側に寄せる。
    /// 空なら左側を空けるだけ（画像を別に置くとき）。
    pub ink: Option<&'a [Vec<[f32; 2]>]>,
}

/// 左側（手書き・画像）が占める幅の割合。
pub const GRAPHIC_SHARE: f32 = 0.4;

/// 理由・場所・連絡先の最大の文字数。
pub const MAX_INFO_CHARS: usize = 256;

/// PDF の文字列にする。ASCII の表示できる文字だけならそのまま、それ以外は BOM つき UTF-16BE。
fn pdf_text(s: &str) -> Object {
    if s.chars().all(|c| (' '..='~').contains(&c)) {
        return Object::string_literal(s);
    }
    let mut b = vec![0xFE, 0xFF];
    b.extend(s.encode_utf16().flat_map(u16::to_be_bytes));
    Object::String(b, StringFormat::Literal)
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
    /// 見た目の文字に、フォントに無い字がある（字は持たない）。
    NoGlyph,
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
            Self::NoGlyph => "名前か理由に、同梱のフォントに無い字があります",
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

/// 外観の行（理由があれば3行）。
fn appearance_lines(name: &str, t: &SignTime, reason: Option<&str>) -> Vec<String> {
    let t = t.to_jst();
    let mut v = vec![
        format!("Digitally signed by {name}"),
        format!(
            "Date: {:04}-{:02}-{:02} {:02}:{:02}:{:02} JST",
            t.year, t.month, t.day, t.hour, t.minute, t.second
        ),
    ];
    if let Some(r) = reason {
        v.push(format!("Reason: {r}"));
    }
    v
}

/// 手書きの線を、縦横比を保って `(幅, 高さ)` の枠の中央に収める描画命令（y は上向きにする）。
fn ink_ops(strokes: &[Vec<[f32; 2]>], w: f32, h: f32) -> String {
    let pts = || {
        strokes
            .iter()
            .flatten()
            .filter(|p| p[0].is_finite() && p[1].is_finite())
    };
    let min = |i: usize| pts().map(|p| p[i]).fold(f32::INFINITY, f32::min);
    let max = |i: usize| pts().map(|p| p[i]).fold(f32::NEG_INFINITY, f32::max);
    let (x0, y0) = (min(0), min(1));
    let (sw, sh) = (max(0) - x0, max(1) - y0);
    let (bw, bh) = ((w - 4.0).max(0.0), (h - 4.0).max(0.0));
    let scale = (bw / sw).min(bh / sh);
    // 点が無い・1点・枠が無いときは描かない（一直線は片方が無限大でも min で有限になる）。
    if !scale.is_finite() || scale <= 0.0 {
        return String::new();
    }
    let (ox, oy) = (2.0 + (bw - sw * scale) / 2.0, 2.0 + (bh - sh * scale) / 2.0);
    let mut out = String::from("q 1 w 1 J 1 j ");
    for s in strokes {
        let mut op = "m";
        for p in s.iter().filter(|p| p[0].is_finite() && p[1].is_finite()) {
            let x = ox + (p[0] - x0) * scale;
            let y = h - (oy + (p[1] - y0) * scale);
            out.push_str(&format!("{x:.2} {y:.2} {op} "));
            op = "l";
        }
        if op == "l" {
            out.push_str("S ");
        }
    }
    out.push_str("Q ");
    out
}

/// Helvetica の文字列の幅（em）の多めの見積もり。
// shortcut: 字を幅の近い組に分けた上限。詰めるなら AFM の幅の表を持つ。
fn helvetica_em(s: &str) -> f32 {
    pdf_ascii(s)
        .chars()
        .map(|c| match c {
            'W' | 'M' | 'm' | '@' | '%' => 1.02,
            ' ' | '.' | ',' | ':' | ';' | '/' | '\\' | 'i' | 'j' | 'l' | 'I' | 'f' | 't' => 0.28,
            'r' | '(' | ')' | '-' => 0.34,
            'w' | 'A'..='Z' => 0.8,
            _ => 0.6,
        })
        .sum()
}

/// 外観の作成。`font` があれば（部分化したフォント、追記する Type0 の番号）それで描く。
fn appearance(
    rect: [f32; 4],
    lines: &[String],
    ink: Option<&[Vec<[f32; 2]>]>,
    font: Option<(&EmbeddedFont, lopdf::ObjectId)>,
) -> Result<Stream, SignError> {
    let (w, h) = ((rect[2] - rect[0]).abs(), (rect[3] - rect[1]).abs());
    let (res, name, shown) = match font {
        Some((ef, id)) => (
            dictionary! { ef.resource_name() => id },
            ef.resource_name(),
            lines
                .iter()
                .map(|l| ef.show(l).map_err(|_| SignError::Invalid))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        None => (
            dictionary! { "F1" => dictionary! {
                "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            } },
            "F1".to_owned(),
            lines
                .iter()
                .map(|l| format!("({}) Tj", pdf_ascii(l)))
                .collect(),
        ),
    };
    let (graphic, text_x) = match ink {
        Some(s) => (ink_ops(s, w * GRAPHIC_SHARE, h), w * GRAPHIC_SHARE + 2.0),
        None => (String::new(), 4.0),
    };
    let widest = lines
        .iter()
        .map(|l| match font {
            Some((ef, _)) => l.chars().filter_map(|c| ef.advance(c)).sum::<i64>() as f32 / 1000.0,
            None => helvetica_em(l),
        })
        .fold(0.0, f32::max);
    // 高さから決めた大きさを、いちばん長い行が枠に入るまで縮める（下限は置かない。切れるより小さい方がよい）。
    let size = (h / (lines.len() as f32 + 2.0)).clamp(4.0, 10.0);
    let size = size.min((w - text_x - 2.0).max(1.0) / widest.max(1.0));
    let text = shown.join(&format!(" 0 -{} Td ", size + 2.0));
    let content = format!(
        "0.5 w 0.25 0.25 {} {} re S {graphic}BT /{name} {size} Tf {text_x} {} Td {text} ET",
        (w - 0.5).max(0.0),
        (h - 0.5).max(0.0),
        h - size - 3.0,
    );
    let dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => vec![0.into(), 0.into(), w.into(), h.into()],
        "Resources" => dictionary! { "Font" => res },
    };
    Ok(Stream::new(dict, content.into_bytes()))
}

/// 欄の名前（PDFDocEncoding の ASCII か UTF-16BE）を文字列にする。
fn field_name(d: &Dictionary) -> Option<String> {
    text_string(d.get(b"T").ok()?.as_str().ok()?)
}

/// PDF の文字列（BOM つき UTF-16BE か、1バイト1文字）を読む。
fn text_string(s: &[u8]) -> Option<String> {
    match s.strip_prefix(&[0xFE, 0xFF]) {
        Some(u) => String::from_utf16(
            &u.as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect::<Vec<_>>(),
        )
        .ok(),
        // UTF-8 の BOM は PDF 2.0 の書き方。
        None => match s.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
            Some(u) => String::from_utf8(u.to_vec()).ok(),
            None => Some(s.iter().map(|&b| char::from(b)).collect()),
        },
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
    guard(|| Ok(sign(data, &request, None, limits))).map_err(SignError::from)?
}

/// [`sign_pdf`] の暗号化した PDF 版。`pdf_password` は PDF のパスワード（`request.password` は証明書の方）。
pub fn sign_pdf_with_password(
    data: &[u8],
    request: SignRequest<'_>,
    pdf_password: &str,
    limits: &Limits,
) -> Result<Vec<u8>, SignError> {
    guard(|| Ok(sign(data, &request, Some(pdf_password), limits))).map_err(SignError::from)?
}

fn sign(
    data: &[u8],
    req: &SignRequest<'_>,
    password: Option<&str>,
    limits: &Limits,
) -> Result<Vec<u8>, SignError> {
    let t = &req.time;
    let date_ok = (1950..=2049).contains(&t.year)
        && (1..=12).contains(&t.month)
        && (1..=31).contains(&t.day)
        && t.hour < 24
        && t.minute < 60
        && t.second < 60;
    let info_ok = [&req.reason, &req.location, &req.contact]
        .into_iter()
        .flatten()
        .all(|s| s.chars().count() <= MAX_INFO_CHARS);
    if !date_ok || !info_ok || !req.rect.iter().all(|v| v.is_finite()) {
        return Err(SignError::Invalid);
    }
    let identity = cms_sig::Identity::load(req.p12, &req.password, limits)?;

    if !data.starts_with(b"%PDF-") {
        return Err(SignError::Unsupported);
    }
    let doc = open_full(data, password, limits)?;
    // 利用者パスワードが空の暗号化文書は復号して読めてしまうので断る（注釈の追記と同じ）。
    if password.is_none() && doc.was_encrypted() {
        return Err(OpenError::Password.into());
    }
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
    let ap = if visible {
        let mut lines = appearance_lines(req.signer_name, t, req.reason.as_deref());
        let font = match &req.appearance_font {
            Some(ttf) => {
                // 異体字の指定は落として元の字を描く。
                lines.iter_mut().for_each(|l| l.retain(|c| !is_selector(c)));
                let ef = embed_subset(ttf, "PPEWSign", &lines.concat()).map_err(|e| match e {
                    SaveError::NoGlyph(_) => SignError::NoGlyph,
                    _ => SignError::Invalid,
                })?;
                let id = add_objects(&mut inc.new_document, &ef);
                Some((ef, id))
            }
            None => None,
        };
        let stream = appearance(rect, &lines, req.ink, font.as_ref().map(|(e, i)| (e, *i)))?;
        let id = inc.new_document.add_object(stream);
        Some(dictionary! { "N" => id })
    } else {
        None
    };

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
    for (key, v) in [
        ("Reason", &req.reason),
        ("Location", &req.location),
        ("ContactInfo", &req.contact),
    ] {
        if let Some(v) = v {
            sig.set(key, pdf_text(v));
        }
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

    // 置いた場所は署名辞書の中だけから探して、/ByteRange を本物にする。
    // 追記部分には元のページや欄の写しもあるので、同じ並びを含み得る。署名辞書より後ろは新しい欄だけ。
    let header = format!("\n{} {} obj\n<<", sig_id.0, sig_id.1);
    let start = out
        .windows(header.len())
        .rposition(|w| w == header.as_bytes())
        .filter(|&p| p + 1 >= data.len())
        .ok_or(SignError::Unsupported)?;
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
    check_written(&out, sig_id, range, &der, password, limits)?;
    Ok(out)
}

/// 書いた結果を読み直して、署名辞書の /ByteRange と /Contents が置いた値と同じことを確かめる。
fn check_written(
    out: &[u8],
    sig_id: lopdf::ObjectId,
    range: [usize; 4],
    der: &[u8],
    password: Option<&str>,
    limits: &Limits,
) -> Result<(), SignError> {
    let limits = Limits {
        max_input_bytes: out.len().max(limits.max_input_bytes),
        ..limits.clone()
    };
    let doc = open_lopdf(out, password.unwrap_or_default(), &limits)?;
    let sig = doc
        .get_dictionary(sig_id)
        .map_err(|_| SignError::Unsupported)?;
    let range_ok = sig
        .get(b"ByteRange")
        .and_then(Object::as_array)
        .is_ok_and(|a| {
            a.iter()
                .map(|o| o.as_i64().ok().and_then(|n| usize::try_from(n).ok()))
                .eq(range.map(Some))
        });
    let mut want = der.to_vec();
    want.resize(CAPACITY, 0);
    let contents_ok = matches!(sig.get(b"Contents"), Ok(Object::String(s, _)) if *s == want);
    if range_ok && contents_ok {
        Ok(())
    } else {
        Err(SignError::Unsupported)
    }
}

enum Target {
    Existing(lopdf::ObjectId, Dictionary),
    New(lopdf::ObjectId, Dictionary, String),
}

#[cfg(test)]
mod appearance_tests {
    use super::*;

    #[test]
    fn long_line_shrinks_to_fit_beside_ink() {
        let lines = appearance_lines(
            &"W".repeat(20),
            &SignTime {
                year: 2026,
                month: 1,
                day: 2,
                hour: 3,
                minute: 4,
                second: 5,
            },
            None,
        );
        let s = appearance([0.0, 0.0, 200.0, 60.0], &lines, Some(&[]), None).unwrap();
        let c = String::from_utf8(s.content).unwrap();
        let size: f32 = c
            .split(" Tf ")
            .next()
            .and_then(|a| a.rsplit(' ').next())
            .and_then(|a| a.parse().ok())
            .unwrap();
        let right = 200.0 * GRAPHIC_SHARE + 2.0 + size * helvetica_em(&lines[0]);
        assert!(right <= 200.0 && size > 1.0, "{size} {right}");
    }
}
