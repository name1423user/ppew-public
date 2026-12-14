//! 追記保存（PD-M1-3a、D-120）。元のバイト列は変えず、末尾に新しい物・xref・trailer を足したバイト列を返す。
//! ファイルに書くのは呼び出し側（ppew-ui::files、D-059）。
//!
//! 文書全体を lopdf に読ませない: ページの木だけを持つ文書（`load::open_for_edit`）に足す。
//! 署名のある文書・暗号化した文書は、いまは断る（署名は 5a、暗号化は後）。

use lopdf::{Dictionary, IncrementalDocument, Object, Stream, dictionary};

use crate::font_embed::{self, EmbeddedFont};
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
    /// 手書き（`Ink`）。`append_ink` で足す。
    Ink,
    /// 文字（`FreeText`）。`append_freetext` で足す。
    FreeText,
}

/// 手書き1注釈の線数の上限。
pub const MAX_INK_STROKES: usize = 256;
/// 手書き1注釈の点数（全部の線の合計）の上限。
pub const MAX_INK_POINTS: usize = 65536;

/// 注釈の種類ごとの追加の入力（外観の元）。
enum Spec<'a> {
    Plain,
    Markup {
        lines: &'a [[f32; 4]],
        opacity: f32,
    },
    Ink {
        strokes: &'a [Vec<[f32; 2]>],
        width: f32,
        opacity: f32,
    },
    FreeText {
        font: &'a EmbeddedFont,
        size: f32,
    },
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

/// 注釈の辞書と、あれば外観ストリーム。`spec` は種類ごとの追加の入力。
fn annot_dict(
    a: &Annotation,
    spec: &Spec,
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
            d.set("Open", false);
            ap = Some(note_appearance(&[l, b, r, t], &a.color));
        }
        AnnotationKind::Square => d.set("Subtype", "Square"),
        AnnotationKind::Ink => {
            let Spec::Ink {
                strokes,
                width,
                opacity,
            } = *spec
            else {
                return Err(SaveError::Invalid);
            };
            let n: usize = strokes.iter().map(Vec::len).sum();
            let ok = (1..=MAX_INK_STROKES).contains(&strokes.len())
                && n <= MAX_INK_POINTS
                && strokes.iter().all(|s| !s.is_empty())
                && strokes.iter().flatten().flatten().all(|v| v.is_finite())
                && width.is_finite()
                && width > 0.0
                && width <= MAX_STROKE_WIDTH
                && (0.0..=1.0).contains(&opacity);
            if !ok {
                return Err(SaveError::Invalid);
            }
            let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
            for p in strokes.iter().flatten() {
                for i in 0..2 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
            let h = width / 2.0;
            let rect = [lo[0] - h, lo[1] - h, hi[0] + h, hi[1] + h];
            d.set("Rect", reals(&rect));
            d.set("Subtype", "Ink");
            d.set(
                "InkList",
                Object::Array(
                    strokes
                        .iter()
                        .map(|s| reals(&s.iter().flatten().copied().collect::<Vec<f32>>()))
                        .collect(),
                ),
            );
            d.set("BS", dictionary! { "W" => f64::from(width) });
            d.set("CA", Object::Real(f64::from(opacity)));
            ap = Some(ink_appearance(strokes, width, &rect, &a.color, opacity));
        }
        AnnotationKind::FreeText => {
            let Spec::FreeText { font, size } = *spec else {
                return Err(SaveError::Invalid);
            };
            if !(size.is_finite() && size > 0.0 && size <= MAX_STROKE_WIDTH) {
                return Err(SaveError::Invalid);
            }
            let [cr, cg, cb] = a.color;
            d.set("Subtype", "FreeText");
            d.set(
                "DA",
                Object::string_literal(format!(
                    "/{} {size:.3} Tf {cr:.3} {cg:.3} {cb:.3} rg",
                    font.resource_name()
                )),
            );
            d.set(
                "DS",
                Object::string_literal(format!(
                    "font: {size:.3}pt; color: #{:02X}{:02X}{:02X}",
                    hex(cr),
                    hex(cg),
                    hex(cb)
                )),
            );
            // 文字の色は /DA に持たせ、/C（枠・背景の色）は置かない。
            d.remove(b"C");
            ap = Some(freetext_appearance(
                &a.contents,
                font,
                size,
                &[l, b, r, t],
                &a.color,
            )?);
        }
        k => {
            let Spec::Markup { lines, opacity } = *spec else {
                return Err(SaveError::Invalid);
            };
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

/// 手書き・文字の太さ・大きさの上限（異常な値を断る）。
const MAX_STROKE_WIDTH: f32 = 1000.0;

fn hex(c: f32) -> u8 {
    (c.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn form(rect: &[f32; 4], content: String, resources: Dictionary) -> Stream {
    Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => reals(rect),
            "Resources" => resources,
        },
        content.into_bytes(),
    )
}

fn gs_resources(opacity: f32) -> Dictionary {
    let op = f64::from(opacity);
    dictionary! { "ExtGState" => dictionary! { "GS" => dictionary! {
        "Type" => "ExtGState", "CA" => op, "ca" => op,
    } } }
}

/// 付箋のアイコン: `rect` の左上に正方形（色は注釈の色）と3本の線。
fn note_appearance(rect: &[f32; 4], color: &[f32; 3]) -> Stream {
    let [l, b, r, t] = *rect;
    let s = (r - l).min(t - b).max(0.0);
    let (x, y) = (l, t - s);
    let [cr, cg, cb] = *color;
    let mut c = format!("{cr:.3} {cg:.3} {cb:.3} rg 0 G 0.5 w {x:.3} {y:.3} {s:.3} {s:.3} re B\n");
    for i in 1..=3 {
        let ly = y + s * (0.2 + 0.2 * f64::from(i) as f32);
        c.push_str(&format!(
            "{:.3} {ly:.3} m {:.3} {ly:.3} l S\n",
            x + s * 0.2,
            x + s * 0.8
        ));
    }
    form(rect, c, Dictionary::new())
}

/// 手書きの外観: 丸い端・丸い継ぎ目の折れ線（1点だけの線は点になる）。
fn ink_appearance(
    strokes: &[Vec<[f32; 2]>],
    width: f32,
    rect: &[f32; 4],
    color: &[f32; 3],
    opacity: f32,
) -> Stream {
    let [cr, cg, cb] = *color;
    let mut c = format!("/GS gs {cr:.3} {cg:.3} {cb:.3} RG {width:.3} w 1 J 1 j\n");
    for s in strokes {
        for (i, p) in s.iter().enumerate() {
            c.push_str(&format!(
                "{:.3} {:.3} {}\n",
                p[0],
                p[1],
                if i == 0 { "m" } else { "l" }
            ));
        }
        if s.len() == 1 {
            c.push_str(&format!("{:.3} {:.3} l\n", s[0][0], s[0][1]));
        }
        c.push_str("S\n");
    }
    form(rect, c, gs_resources(opacity))
}

/// 文字の外観。改行で行を分け、左上から並べる（折り返しはしない: 呼び出し側が行を決める）。
/// 枠の外は切る。フォントは呼び出し側が [`append`] で足す。
fn freetext_appearance(
    text: &str,
    font: &EmbeddedFont,
    size: f32,
    rect: &[f32; 4],
    color: &[f32; 3],
) -> Result<Stream, SaveError> {
    let [l, b, r, t] = *rect;
    let [cr, cg, cb] = *color;
    let mut c = format!(
        "{l:.3} {b:.3} {:.3} {:.3} re W n BT /{} {size:.3} Tf {cr:.3} {cg:.3} {cb:.3} rg\n",
        r - l,
        t - b,
        font.resource_name()
    );
    for (i, line) in text.split('\n').enumerate() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let y = t - size * (1.0 + 1.2 * i as f32);
        c.push_str(&format!("1 0 0 1 {l:.3} {y:.3} Tm {}\n", font.show(line)?));
    }
    c.push_str("ET");
    Ok(form(rect, c, Dictionary::new()))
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
    let spec = match annotation.kind {
        AnnotationKind::Highlight | AnnotationKind::Underline | AnnotationKind::StrikeOut => {
            Spec::Markup {
                lines: &lines,
                opacity: 1.0,
            }
        }
        // 手書き・文字は専用の関数で足す。
        AnnotationKind::Ink | AnnotationKind::FreeText => return Err(SaveError::Invalid),
        _ => Spec::Plain,
    };
    guard(|| Ok(append(data, annotation, &spec, limits))).map_err(SaveError::from)?
}

/// 手書き（`Ink`）を足す。`strokes` は線の並び（各線は `[x, y]` の点列、1〜`MAX_INK_STROKES` 本・合計 `MAX_INK_POINTS` 点まで）、
/// `width` は線の太さ（0 より大きく 1000 まで）、`opacity` は 0〜1。`annotation.rect` は使わない（点の外接＋線幅の半分になる）。
pub fn append_ink(
    data: &[u8],
    annotation: &Annotation,
    strokes: &[Vec<[f32; 2]>],
    width: f32,
    opacity: f32,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    if annotation.kind != AnnotationKind::Ink
        || crate::model::check_len(&annotation.contents).is_err()
    {
        return Err(SaveError::Invalid);
    }
    let spec = Spec::Ink {
        strokes,
        width,
        opacity,
    };
    guard(|| Ok(append(data, annotation, &spec, limits))).map_err(SaveError::from)?
}

/// 文字（`FreeText`）を足す。`annotation.contents` が表示する文字（改行で行を分ける。折り返しはしない）、`annotation.rect` が枠、
/// `annotation.color` が文字の色。`font` は TrueType（.ttf）のバイト列で、使う文字だけを部分化して外観に埋め込む
/// （[`font_embed`]）。`font_name` は PostScript 名（英数字と `-`）、`size` はポイント（0 より大きく 1000 まで）。
/// 文字が空・フォントに無い文字があるときはエラー。
pub fn append_freetext(
    data: &[u8],
    annotation: &Annotation,
    font: &[u8],
    font_name: &str,
    size: f32,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    if annotation.kind != AnnotationKind::FreeText
        || crate::model::check_len(&annotation.contents).is_err()
    {
        return Err(SaveError::Invalid);
    }
    let shown: String = annotation
        .contents
        .chars()
        .filter(|c| !matches!(c, '\n' | '\r'))
        .collect();
    let font = font_embed::embed_subset(font, font_name, &shown)?;
    let spec = Spec::FreeText { font: &font, size };
    guard(|| Ok(append(data, annotation, &spec, limits))).map_err(SaveError::from)?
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
    let spec = Spec::Markup { lines, opacity };
    guard(|| Ok(append(data, annotation, &spec, limits))).map_err(SaveError::from)?
}

fn append(data: &[u8], a: &Annotation, spec: &Spec, limits: &Limits) -> Result<Vec<u8>, SaveError> {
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
    let (mut annot, ap) = annot_dict(a, spec, page_id)?;
    if let Some(mut ap) = ap {
        if let Spec::FreeText { font, .. } = spec {
            let type0 = font_embed::add_objects(&mut inc.new_document, font);
            if let Ok(Object::Dictionary(res)) = ap.dict.get_mut(b"Resources") {
                res.set("Font", dictionary! { font.resource_name() => type0 });
            }
        }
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
