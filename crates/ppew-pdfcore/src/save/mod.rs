//! 追記保存（PD-M1-3a、D-120）。元のバイト列は変えず、末尾に新しい物・xref・trailer を足したバイト列を返す。
//! ファイルに書くのは呼び出し側（ppew-ui::files、D-059）。
//!
//! 文書全体を lopdf に読ませない: ページの木だけを持つ文書（`load::open_for_edit`）に足す。
//! 署名のある文書・暗号化した文書は、いまは断る（署名は 5a、暗号化は後）。

use lopdf::{Dictionary, IncrementalDocument, Object, Stream, dictionary};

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
    /// 下線（`Underline`）。
    Underline,
    /// 取り消し線（`StrikeOut`）。
    StrikeOut,
}

/// 1つの注釈に持たせられる行（QuadPoints の組）の上限。
pub const MAX_MARKUP_LINES: usize = 4096;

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

fn is_markup(k: AnnotationKind) -> bool {
    matches!(
        k,
        AnnotationKind::Highlight | AnnotationKind::Underline | AnnotationKind::StrikeOut
    )
}

/// `[x1,y1,x2,y2]` を `[左, 下, 右, 上]` にそろえる。
fn norm([x1, y1, x2, y2]: [f32; 4]) -> [f32; 4] {
    [x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)]
}

/// 注釈の辞書と、あれば外観ストリーム。`lines` はマーカー系の各行（空なら `a.rect` の1行）。
fn annot_dict(
    a: &Annotation,
    lines: &[[f32; 4]],
    opacity: f32,
    page: lopdf::ObjectId,
) -> Result<(Dictionary, Option<Stream>), SaveError> {
    let finite = a.rect.iter().chain(&a.color).all(|v| v.is_finite());
    if !finite || a.color.iter().any(|c| !(0.0..=1.0).contains(c)) {
        return Err(SaveError::Invalid);
    }
    let [l, b, r, t] = norm(a.rect);
    let mut d = dictionary! {
        "Type" => "Annot",
        "Rect" => reals(&[l, b, r, t]),
        "Contents" => text(&a.contents),
        "C" => reals(&a.color),
        "F" => 4, // 印刷する
        "P" => page,
    };
    let mut ap = None;
    match a.kind {
        AnnotationKind::Note => {
            d.set("Subtype", "Text");
            d.set("Name", "Note");
        }
        AnnotationKind::Square => d.set("Subtype", "Square"),
        k => {
            let ok = !lines.is_empty()
                && lines.len() <= MAX_MARKUP_LINES
                && lines.iter().flatten().all(|v| v.is_finite())
                && (0.0..=1.0).contains(&opacity);
            if !ok {
                return Err(SaveError::Invalid);
            }
            let lines: Vec<[f32; 4]> = lines.iter().map(|&q| norm(q)).collect();
            // Rect は各行の和（線は行の内側に描くので広げなくてよい）。
            let u = lines
                .iter()
                .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |u, q| {
                    [
                        u[0].min(q[0]),
                        u[1].min(q[1]),
                        u[2].max(q[2]),
                        u[3].max(q[3]),
                    ]
                });
            let rect = u;
            d.set("Rect", reals(&rect));
            // Acrobat の順: 左上・右上・左下・右下。
            let quads: Vec<f32> = lines
                .iter()
                .flat_map(|&[l, b, r, t]| [l, t, r, t, l, b, r, b])
                .collect();
            d.set("QuadPoints", reals(&quads));
            d.set(
                "CA",
                Object::Real((f64::from(opacity) * 1000.0).round() / 1000.0),
            );
            d.set(
                "Subtype",
                match k {
                    AnnotationKind::Highlight => "Highlight",
                    AnnotationKind::Underline => "Underline",
                    _ => "StrikeOut",
                },
            );
            ap = Some(appearance(k, &lines, &rect, &a.color, opacity));
        }
    }
    Ok((d, ap))
}

/// 外観ストリーム（Form XObject）。マーカーは Multiply で重ねて文字を隠さない。
fn appearance(
    kind: AnnotationKind,
    lines: &[[f32; 4]],
    rect: &[f32; 4],
    color: &[f32; 3],
    opacity: f32,
) -> Stream {
    let [cr, cg, cb] = *color;
    let mut c = String::new();
    c.push_str("/GS gs\n");
    let hl = kind == AnnotationKind::Highlight;
    c.push_str(&if hl {
        format!("{cr:.3} {cg:.3} {cb:.3} rg\n")
    } else {
        format!("{cr:.3} {cg:.3} {cb:.3} RG\n")
    });
    for &[l, b, r, t] in lines {
        let h = t - b;
        if hl {
            c.push_str(&format!("{l:.3} {b:.3} {:.3} {h:.3} re f\n", r - l));
        } else {
            let w = (h * 0.06).clamp(0.5, 3.0);
            let y = if kind == AnnotationKind::Underline {
                b + w / 2.0
            } else {
                (b + t) / 2.0
            };
            c.push_str(&format!("{w:.3} w {l:.3} {y:.3} m {r:.3} {y:.3} l S\n"));
        }
    }
    let op = f64::from(opacity);
    let gs = dictionary! {
        "Type" => "ExtGState",
        "BM" => if hl { "Multiply" } else { "Normal" },
        "CA" => op,
        "ca" => op,
    };
    Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => reals(rect),
            "Resources" => dictionary! { "ExtGState" => dictionary! { "GS" => gs } },
        },
        c.into_bytes(),
    )
}

/// `data`（PDF）の末尾に注釈を1つ足した新しいバイト列を返す。先頭の `data.len()` バイトは `data` と同じ。
pub fn append_annotation(
    data: &[u8],
    annotation: &Annotation,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    let lines = [annotation.rect];
    guard(|| Ok(append(data, annotation, &lines, 1.0, limits))).map_err(SaveError::from)?
}

/// マーカー・下線・取り消し線を、複数行（各行 `[x1,y1,x2,y2]`、1〜`MAX_MARKUP_LINES`）と透明度（0〜1）つきで足す。
/// `annotation.kind` がマーカー系でなければ `Invalid`。`annotation.rect` は使わない（行の和になる）。
pub fn append_markup(
    data: &[u8],
    annotation: &Annotation,
    lines: &[[f32; 4]],
    opacity: f32,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    if !is_markup(annotation.kind) || crate::model::check_len(&annotation.contents).is_err() {
        return Err(SaveError::Invalid);
    }
    if lines.iter().any(|q| crate::model::check_rect(q).is_err()) {
        return Err(SaveError::Invalid);
    }
    guard(|| Ok(append(data, annotation, lines, opacity, limits))).map_err(SaveError::from)?
}

fn append(
    data: &[u8],
    a: &Annotation,
    lines: &[[f32; 4]],
    opacity: f32,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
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
    let (mut annot, ap) = annot_dict(a, lines, opacity, page_id)?;
    if let Some(ap) = ap {
        let ap_id = inc.new_document.add_object(ap);
        annot.set("AP", dictionary! { "N" => ap_id });
    }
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
