//! 追記保存（PD-M1-3a、D-120）。元のバイト列は変えず、末尾に新しい物・xref・trailer を足したバイト列を返す。
//! ファイルに書くのは呼び出し側（ppew-ui::files、D-059）。
//!
//! 文書全体を lopdf に読ませない: ページの木だけを持つ文書（`load::open_for_edit`）に足す。
//! 署名のある文書・暗号化した文書は、いまは断る（署名は 5a、暗号化は後）。

use lopdf::{Dictionary, IncrementalDocument, Object, dictionary};

use crate::load::{Limits, OpenError, guard, open_for_edit};

/// 足せる注釈の種類（PDF 標準の注釈。見た目は表示側が作る）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotationKind {
    /// 付箋メモ（`Text`）。
    Note,
    /// 蛍光ペン（`Highlight`）。
    Highlight,
    /// 四角（`Square`）。
    Square,
}

/// 足す注釈1つ。座標は PDF の用紙の座標（左下が原点、1/72 インチ）。
#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub kind: AnnotationKind,
    /// 0 から数えるページ番号。
    pub page: usize,
    /// `[x1, y1, x2, y2]`。順は問わない。
    pub rect: [f32; 4],
    pub contents: String,
    /// RGB（0〜1）。
    pub color: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveError {
    /// 読めない・上限を超えた・パスワードが要る。
    Open(OpenError),
    /// ページが無い。
    NoPage,
    /// 注釈の値が不正（数でない・色が範囲外）。
    Invalid,
    /// 追記できない形（先頭が `%PDF-` でない・xref が壊れている・`/Annots` が配列でない・書き込み失敗）。
    Unsupported,
    /// フォントに無い文字（部分化フォントの作成・書き込み）。
    NoGlyph(char),
    /// フォントを部分化できない（壊れている・TrueType の輪郭でない・名前が不正）。
    Font,
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Open(e) => return e.fmt(f),
            Self::NoPage => "ページがありません",
            Self::Invalid => "注釈の値が正しくありません",
            Self::Unsupported => "このファイルには追記保存できません",
            Self::NoGlyph(_) => "フォントに無い文字があります",
            Self::Font => "このフォントは埋め込めません",
        })
    }
}

impl std::error::Error for SaveError {}

impl From<OpenError> for SaveError {
    fn from(e: OpenError) -> Self {
        Self::Open(e)
    }
}

fn reals(values: &[f32]) -> Object {
    Object::Array(
        values
            .iter()
            .map(|&v| Object::Real((f64::from(v) * 1000.0).round() / 1000.0))
            .collect(),
    )
}

/// 英数字だけなら PDFDocEncoding のまま、他は UTF-16BE（BOM つき）。
fn text(s: &str) -> Object {
    if s.is_ascii() {
        return Object::string_literal(s);
    }
    let mut bytes = vec![0xFE, 0xFF];
    bytes.extend(s.encode_utf16().flat_map(u16::to_be_bytes));
    Object::string_literal(bytes)
}

fn annot_dict(a: &Annotation, page: lopdf::ObjectId) -> Result<Dictionary, SaveError> {
    let finite = a.rect.iter().chain(&a.color).all(|v| v.is_finite());
    if !finite || a.color.iter().any(|c| !(0.0..=1.0).contains(c)) {
        return Err(SaveError::Invalid);
    }
    let [x1, y1, x2, y2] = a.rect;
    let (l, r, b, t) = (x1.min(x2), x1.max(x2), y1.min(y2), y1.max(y2));
    let mut d = dictionary! {
        "Type" => "Annot",
        "Rect" => reals(&[l, b, r, t]),
        "Contents" => text(&a.contents),
        "C" => reals(&a.color),
        "F" => 4, // 印刷する
        "P" => page,
    };
    match a.kind {
        AnnotationKind::Note => {
            d.set("Subtype", "Text");
            d.set("Name", "Note");
        }
        AnnotationKind::Highlight => {
            d.set("Subtype", "Highlight");
            d.set("QuadPoints", reals(&[l, t, r, t, l, b, r, b]));
        }
        AnnotationKind::Square => d.set("Subtype", "Square"),
    }
    Ok(d)
}

/// `data`（PDF）の末尾に注釈を1つ足した新しいバイト列を返す。先頭の `data.len()` バイトは `data` と同じ。
pub fn append_annotation(
    data: &[u8],
    annotation: &Annotation,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    guard(|| Ok(append(data, annotation, limits))).map_err(SaveError::from)?
}

fn append(data: &[u8], a: &Annotation, limits: &Limits) -> Result<Vec<u8>, SaveError> {
    // lopdf は `%PDF-` の前のゴミを除いた位置で xref の場所を数えるので、前にゴミがある物は断る。
    if !data.starts_with(b"%PDF-") {
        return Err(SaveError::Unsupported);
    }
    let doc = open_for_edit(data, limits)?;
    // 壊れた xref を作り直した文書には、元の xref の場所（/Prev）が無い。
    if doc.xref_recovery.is_some() {
        return Err(SaveError::Unsupported);
    }
    if a.page >= limits.max_pages {
        return Err(SaveError::NoPage);
    }
    let page_id = doc.page_iter().nth(a.page).ok_or(SaveError::NoPage)?;
    let mut inc = IncrementalDocument::create_from(data.to_vec(), doc);
    let annot = annot_dict(a, page_id)?;
    let annot_id = inc.new_document.add_object(annot);
    inc.opt_clone_object_to_new_document(page_id)
        .map_err(|_| SaveError::Unsupported)?;
    let annots = match inc
        .new_document
        .get_dictionary(page_id)
        .map_err(|_| SaveError::Unsupported)?
        .get(b"Annots")
    {
        Err(_) => None,
        Ok(Object::Reference(id)) => Some(*id),
        Ok(Object::Array(_)) => None,
        Ok(_) => return Err(SaveError::Unsupported),
    };
    let target = match annots {
        // 間接参照の配列は、その配列の方を書き直す（ページは変えない）。
        Some(id) => {
            inc.opt_clone_object_to_new_document(id)
                .map_err(|_| SaveError::Unsupported)?;
            inc.new_document.get_object_mut(id)
        }
        None => inc
            .new_document
            .get_dictionary_mut(page_id)
            .and_then(|page| {
                if !page.has(b"Annots") {
                    page.set("Annots", Vec::<Object>::new());
                }
                page.get_mut(b"Annots")
            }),
    };
    match target {
        Ok(Object::Array(list)) => list.push(annot_id.into()),
        _ => return Err(SaveError::Unsupported),
    }
    let mut out = Vec::with_capacity(data.len() + 4096);
    inc.save_to(&mut out).map_err(|_| SaveError::Unsupported)?;
    Ok(out)
}
