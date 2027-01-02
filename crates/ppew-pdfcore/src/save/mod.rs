//! 追記保存（PD-M1-3a、D-120）。元のバイト列は変えず、末尾に新しい物・xref・trailer を足したバイト列を返す。
//! ファイルに書くのは呼び出し側（ppew-ui::files、D-059）。
//!
//! 文書全体を lopdf に読ませない: ページの木だけを持つ文書（`load::open_for_edit`）に足す。
//! 暗号化した文書は、いまは断る。保存方式の切り替えは [`save_document`]。

use lopdf::{Dictionary, IncrementalDocument, Object, Stream, dictionary};

mod existing;
pub(crate) use existing::INNER as FADE_INNER;
mod fill;
mod image;
mod modes;
pub use existing::{
    MAX_LOADED_ANNOTATIONS, ViewAnnotations, load_annotations, load_annotations_for_view,
    load_annotations_with_password,
};
pub use fill::{save_form_values, save_form_values_sized, save_form_values_with_password};
pub use image::{append_image_stamp, append_image_stamp_with_password, image_size};
pub use modes::{
    SaveMode, SaveRequest, Saved, has_signatures, has_signatures_with_password, save_document,
    save_document_with_password,
};

use crate::font_embed::{self, EmbeddedFont};
use crate::load::{Limits, OpenError, guard, open_fields, open_full, open_lopdf, open_tree};
use crate::text_layer::FONT;

/// 足せる注釈の種類（PDF 標準の注釈。見た目は表示側が作る）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AnnotationKind {
    /// 付箋メモ（`Text`）。
    #[default]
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
    /// 丸（`Circle`）。`append_shape` で足す。
    Circle,
    /// 線・矢印（`Line`）。`append_line` で足す。
    Line,
    /// スタンプ（`Stamp`）。`append_stamp` で足す。
    Stamp,
}

/// 線の端の形（`/LE`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    None,
    /// 開いた矢印（`/OpenArrow`）。
    OpenArrow,
    /// 閉じた矢印（`/ClosedArrow`。`fill` があればその色で塗る）。
    ClosedArrow,
}

/// 図形の見た目。枠の色は `Annotation::color`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeStyle {
    /// 線の太さ（0 より大きく 1000 まで）。
    pub width: f32,
    /// 0〜1。
    pub opacity: f32,
    /// 塗り（`/IC`、RGB 0〜1）。`None` は塗らない。
    pub fill: Option<[f32; 3]>,
    /// 点線の長さ（`/BS /S /D`。0 より大きく 1000 まで）。`None` は実線。
    pub dash: Option<f32>,
}

/// スタンプに使える標準の名前（`/Name`）と表示する文字。
pub const STAMP_NAMES: [(&str, &str); 14] = [
    ("Approved", "APPROVED"),
    ("Experimental", "EXPERIMENTAL"),
    ("NotApproved", "NOT APPROVED"),
    ("AsIs", "AS IS"),
    ("Expired", "EXPIRED"),
    ("NotForPublicRelease", "NOT FOR PUBLIC RELEASE"),
    ("Confidential", "CONFIDENTIAL"),
    ("Final", "FINAL"),
    ("Sold", "SOLD"),
    ("Departmental", "DEPARTMENTAL"),
    ("ForComment", "FOR COMMENT"),
    ("TopSecret", "TOP SECRET"),
    ("Draft", "DRAFT"),
    ("ForPublicRelease", "FOR PUBLIC RELEASE"),
];

/// [`save_changes`] が足す文字注釈の大きさ（ポイント）。
pub const FREETEXT_SIZE: f32 = 12.0;
const FONT_NAME: &str = "NotoSansJP-Regular";

/// 手書き1注釈の線数の上限。
pub const MAX_INK_STROKES: usize = 4096;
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
    /// `font` が `None` は中身の無い文字注釈（枠だけ描く）。
    FreeText {
        font: Option<&'a EmbeddedFont>,
        size: f32,
    },
    Shape {
        style: ShapeStyle,
        line: Option<([f32; 2], [f32; 2], LineEnding)>,
    },
    Stamp {
        font: &'a EmbeddedFont,
        name: &'a str,
        label: &'a str,
    },
    /// 画像の署名（`image.rs`）。`angle` は度。
    Image {
        img: &'a image::Prepared,
        angle: f32,
    },
}

/// 1つの注釈に持たせられる行（QuadPoints の組）の上限。
pub const MAX_MARKUP_LINES: usize = 4096;

/// 注釈の形（外観の元）。`None` は `rect` だけで決まる種類（付箋・四角・マーカーは `rect` が1行）。
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Geometry {
    #[default]
    None,
    /// マーカー・下線・取り消し線の行（各行 `[x1,y1,x2,y2]`）。
    Lines(Vec<[f32; 4]>),
    /// 手書きの線（各線は `[x, y]` の点列）。
    Strokes(Vec<Vec<[f32; 2]>>),
    /// 線・矢印。
    Line {
        from: [f32; 2],
        to: [f32; 2],
        end: LineEnding,
    },
}

/// 足す注釈1つ。座標は PDF の用紙の座標（左下が原点、1/72 インチ）。
/// 欄を足すときは `..Default::default()` で書ける（`Default` は付箋・0 ページ・空）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Annotation {
    pub kind: AnnotationKind,
    /// 0 から数えるページ番号。
    pub page: usize,
    /// `[x1, y1, x2, y2]`。順は問わない。
    pub rect: [f32; 4],
    pub contents: String,
    /// RGB（0〜1）。
    pub color: [f32; 3],
    /// 太さ・透明度・塗り・点線。`None` は太さ 1・不透明・塗りなし・実線（四角は外観なしの素の四角）。
    pub style: Option<ShapeStyle>,
    pub geometry: Geometry,
    /// 作者（`/T`）。空なら書かない。
    pub author: String,
    /// 更新日時（`/M`。`D:YYYYMMDDHHmmSS+09'00'` の形）。空なら書かない。
    pub modified: String,
    /// スタンプの種類（`/Name`）。空なら `contents` から決める（`contents` はメモに使える）。
    pub stamp: String,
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
    /// 読み取り専用の欄には書けない。
    ReadOnly,
    /// その名前の欄が無い（署名欄を含む）。
    NoField,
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
            Self::ReadOnly => "読み取り専用の欄には書き込めません",
            Self::NoField => "その名前の欄がありません",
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
    rotate: i64,
    sheet: Option<[f32; 4]>,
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
    if !a.author.is_empty() {
        d.set("T", text(&a.author));
    }
    if !a.modified.is_empty() {
        d.set("M", text(&a.modified));
    }
    let mut ap;
    match a.kind {
        AnnotationKind::Note => {
            d.set("Subtype", "Text");
            d.set("Name", "Note");
            d.set("Open", false);
            ap = Some(note_appearance(&[l, b, r, t], &a.color));
        }
        AnnotationKind::Square | AnnotationKind::Circle | AnnotationKind::Line => {
            let Spec::Shape { style, line } = *spec else {
                return Err(SaveError::Invalid);
            };
            let ok = style.width.is_finite()
                && style.width > 0.0
                && style.width <= MAX_STROKE_WIDTH
                && (0.0..=1.0).contains(&style.opacity)
                && style
                    .fill
                    .is_none_or(|f| f.iter().all(|c| (0.0..=1.0).contains(c)))
                && style
                    .dash
                    .is_none_or(|v| v.is_finite() && v > 0.0 && v <= MAX_STROKE_WIDTH);
            if !ok {
                return Err(SaveError::Invalid);
            }
            let mut rect = [l, b, r, t];
            let mut bs = dictionary! { "W" => f64::from(style.width) };
            if let Some(v) = style.dash {
                bs.set("S", "D");
                bs.set("D", reals(&[v, v]));
            }
            d.set("BS", bs);
            d.set("CA", Object::Real(f64::from(style.opacity)));
            if let Some(f) = style.fill {
                d.set("IC", reals(&f));
            }
            match (a.kind, line) {
                (AnnotationKind::Square, None) => d.set("Subtype", "Square"),
                (AnnotationKind::Circle, None) => d.set("Subtype", "Circle"),
                (AnnotationKind::Line, Some((p, q, end))) => {
                    if !(p.iter().chain(&q).all(|v| v.is_finite())) || p == q {
                        return Err(SaveError::Invalid);
                    }
                    let pad = style.width / 2.0 + arrow_len(style.width);
                    rect = [
                        p[0].min(q[0]) - pad,
                        p[1].min(q[1]) - pad,
                        p[0].max(q[0]) + pad,
                        p[1].max(q[1]) + pad,
                    ];
                    d.set("Rect", reals(&rect));
                    d.set("Subtype", "Line");
                    d.set("L", reals(&[p[0], p[1], q[0], q[1]]));
                    let le = |n: &str| Object::Name(n.as_bytes().to_vec());
                    d.set(
                        "LE",
                        vec![
                            le("None"),
                            le(match end {
                                LineEnding::None => "None",
                                LineEnding::OpenArrow => "OpenArrow",
                                LineEnding::ClosedArrow => "ClosedArrow",
                            }),
                        ],
                    );
                }
                _ => return Err(SaveError::Invalid),
            }
            ap = Some(shape_appearance(a.kind, &rect, &style, &a.color, line));
        }
        AnnotationKind::Stamp if matches!(spec, Spec::Image { .. }) => {
            let Spec::Image { angle, .. } = *spec else {
                return Err(SaveError::Invalid);
            };
            if r <= l || t <= b {
                return Err(SaveError::Invalid);
            }
            let (rect, st) = image::appearance([l, b, r, t], angle)?;
            d.set("Subtype", "Stamp");
            d.set("Name", "Signature");
            d.set("Rect", reals(&rect));
            ap = Some(st);
        }
        AnnotationKind::Stamp => {
            let Spec::Stamp { font, name, label } = *spec else {
                return Err(SaveError::Invalid);
            };
            if r <= l || t <= b {
                return Err(SaveError::Invalid);
            }
            d.set("Subtype", "Stamp");
            d.set("Name", name);
            let (rect, matrix) = upright(&[l, b, r, t], rotate);
            ap = Some(with_matrix(
                stamp_appearance(label, font, &rect, &a.color)?,
                matrix,
            ));
        }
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
                    font.map_or_else(|| "Helv".to_owned(), EmbeddedFont::resource_name)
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
            // 大きい字・行を足した文字が切れないように、枠を広げる。
            // 紙の幅より長い行は紙の幅で折り返す（/Contents は打ったまま）。
            let shown = match (font, sheet) {
                (Some(f), Some([x0, y0, x1, y1])) => {
                    let max = match rotate.rem_euclid(360) {
                        90 | 270 => y1 - y0,
                        _ => x1 - x0,
                    };
                    wrap_lines(&a.contents, f, size, max)
                }
                _ => a.contents.clone(),
            };
            let grown = match font {
                Some(f) => grow_to_text([l, b, r, t], rotate, &shown, f, size),
                None => [l, b, r, t],
            };
            d.set("Rect", reals(&grown));
            let (rect, matrix) = upright(&grown, rotate);
            let st = match font {
                Some(f) => freetext_appearance(&shown, f, size, &rect, &a.color)?,
                // shortcut: 中身の無い文字注釈は枠だけ。画面に文字の入力欄が付くまでの形。
                None => {
                    let [x0, y0, x1, y1] = rect;
                    let c = format!(
                        "{cr:.3} {cg:.3} {cb:.3} RG 1 w {:.3} {:.3} {:.3} {:.3} re S",
                        x0 + 0.5,
                        y0 + 0.5,
                        x1 - x0 - 1.0,
                        y1 - y0 - 1.0
                    );
                    form(&rect, c, Dictionary::new())
                }
            };
            ap = Some(with_matrix(st, matrix));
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
    // 文字・スタンプの透明度と太さ（他の種類は各外観の中で扱う）。
    let text_like = matches!(a.kind, AnnotationKind::FreeText | AnnotationKind::Stamp)
        && !matches!(spec, Spec::Image { .. });
    if text_like {
        d.set(existing::OURS, true);
    }
    if let (true, Some(s), Some(st)) = (text_like, a.style, ap.as_mut()) {
        if crate::model::check_style(&s).is_err() {
            return Err(SaveError::Invalid);
        }
        d.set("CA", Object::Real(f64::from(s.opacity)));
        if let Ok(Object::Dictionary(res)) = st.dict.get_mut(b"Resources") {
            for (k, v) in gs_resources(s.opacity) {
                res.set(k, v);
            }
        }
        let mut c = b"/GS gs\n".to_vec();
        c.append(&mut st.content);
        // 太さは枠線。1（モデルの既定値）は「指定なし」: 文字は枠なし、スタンプは元の枠のまま。
        // shortcut: スタンプの枠は上に重ねるだけなので、元の枠（3pt まで）より細くは見えない。
        if s.width != 1.0 {
            d.set("BS", dictionary! { "W" => f64::from(s.width) });
            if let Ok([x0, y0, x1, y1]) = st.dict.get(b"BBox").and_then(Object::as_array).map(|b| {
                let mut r = [0.0_f32; 4];
                r.iter_mut()
                    .zip(b)
                    .for_each(|(r, v)| *r = v.as_float().unwrap_or(0.0));
                r
            }) {
                let [cr, cg, cb] = a.color;
                let h = (s.width / 2.0).min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
                c.extend_from_slice(
                    format!(
                        "\nq {cr:.3} {cg:.3} {cb:.3} RG {:.3} w {:.3} {:.3} {:.3} {:.3} re S Q",
                        s.width,
                        x0 + h,
                        y0 + h,
                        x1 - x0 - 2.0 * h,
                        y1 - y0 - 2.0 * h
                    )
                    .as_bytes(),
                );
            }
        }
        st.set_content(c);
    }
    Ok((d, ap))
}

/// 回転したページ（`/Rotate`）でも正しい向きに見えるように、外観を描く枠（見た目の向きの大きさ）と `/Matrix` を返す。
/// 表示側は `/Matrix` で変換した BBox を `/Rect` に合わせるので、平行移動は要らない。回転が無ければ `rect` のまま。
fn upright(rect: &[f32; 4], rotate: i64) -> ([f32; 4], Option<[f32; 6]>) {
    let (w, h) = (rect[2] - rect[0], rect[3] - rect[1]);
    match rotate {
        90 => ([0.0, 0.0, h, w], Some([0.0, 1.0, -1.0, 0.0, 0.0, 0.0])),
        180 => ([0.0, 0.0, w, h], Some([-1.0, 0.0, 0.0, -1.0, 0.0, 0.0])),
        270 => ([0.0, 0.0, h, w], Some([0.0, -1.0, 1.0, 0.0, 0.0, 0.0])),
        _ => (*rect, None),
    }
}

fn with_matrix(mut st: Stream, matrix: Option<[f32; 6]>) -> Stream {
    if let Some(m) = matrix {
        st.dict.set("Matrix", reals(&m));
    }
    st
}

/// ページの `/Rotate`（親から受け継ぐ）を 0..360 で返す。
fn page_rotation(doc: &lopdf::Document, mut id: lopdf::ObjectId) -> i64 {
    // 親の循環に備えて段数を限る。
    for _ in 0..64 {
        let Ok(d) = doc.get_dictionary(id) else { break };
        if let Ok(v) = d.get(b"Rotate") {
            let v = doc.dereference(v).map_or(v, |(_, v)| v);
            return v.as_i64().unwrap_or(0).rem_euclid(360);
        }
        let Ok(parent) = d.get(b"Parent").and_then(Object::as_reference) else {
            break;
        };
        id = parent;
    }
    0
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

/// ページの見える範囲（MediaBox と CropBox の重なり。親から受け継ぐ）。
fn page_box(doc: &lopdf::Document, page: lopdf::ObjectId) -> Option<[f32; 4]> {
    let find = |key: &[u8]| {
        let mut id = page;
        for _ in 0..64 {
            let d = doc.get_dictionary(id).ok()?;
            if let Ok(v) = d.get(key) {
                let a = doc.dereference(v).ok()?.1.as_array().ok()?;
                let n: Vec<f32> = a
                    .iter()
                    .filter_map(|n| doc.dereference(n).ok()?.1.as_float().ok())
                    .collect();
                let [x0, y0, x1, y1] = n[..] else { return None };
                return Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]);
            }
            id = d.get(b"Parent").ok()?.as_reference().ok()?;
        }
        None
    };
    let m = find(b"MediaBox")?;
    let c = find(b"CropBox").unwrap_or(m);
    Some([
        m[0].max(c[0]),
        m[1].max(c[1]),
        m[2].min(c[2]),
        m[3].min(c[3]),
    ])
}

/// 文字の枠を字に合わせて広げた結果がページからはみ出すときは、ページの中へ寄せる。
/// ページより大きい枠は、左上（書き出し）を残す。広げていない枠は動かさない。
fn keep_on_page(annot: &mut Dictionary, before: [f32; 4], page: Option<[f32; 4]>) {
    let (Some([x0, y0, x1, y1]), Ok(a)) = (page, annot.get(b"Rect").and_then(Object::as_array))
    else {
        return;
    };
    let v: Vec<f32> = a.iter().filter_map(|n| n.as_float().ok()).collect();
    let [l, b, r, t] = v[..] else { return };
    if [l, b, r, t]
        .iter()
        .zip(before)
        .all(|(n, o)| (n - o).abs() < 0.01)
    {
        return;
    }
    let mut dx = (x1 - r).min(0.0);
    dx += (x0 - (l + dx)).max(0.0);
    let mut dy = (y0 - b).max(0.0);
    dy += (y1 - (t + dy)).min(0.0);
    annot.set("Rect", reals(&[l + dx, b + dy, r + dx, t + dy]));
}

/// `text` が切れない大きさまで枠を広げる（縮めない）。見た目の左上は動かさない。
fn grow_to_text(
    [l, b, r, t]: [f32; 4],
    rotate: i64,
    text: &str,
    font: &EmbeddedFont,
    size: f32,
) -> [f32; 4] {
    let (mut w, mut lines) = (0_i64, 0_u16);
    for line in text_lines(text).split('\n') {
        w = w.max(line.chars().filter_map(|c| font.advance(c)).sum());
        lines = lines.saturating_add(1);
    }
    let w = w as f32 * size / 1000.0;
    let h = size * (0.4 + 1.2 * f32::from(lines));
    match rotate.rem_euclid(360) {
        90 => [l, b, r.max(l + h), t.max(b + w)],
        180 => [l.min(r - w), b, r, t.max(b + h)],
        270 => [l.min(r - h), b.min(t - w), r, t],
        _ => [l, b.min(t - h), r.max(l + w), t],
    }
}

/// 改行を `\n` にそろえる（他の閲覧ソフトは `\r` だけのことがある）。
fn text_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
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
    for (i, line) in text_lines(text).split('\n').enumerate() {
        if line.is_empty() {
            continue;
        }
        let y = t - size * (1.0 + 1.2 * i as f32);
        c.push_str(&format!("1 0 0 1 {l:.3} {y:.3} Tm {}\n", font.show(line)?));
    }
    c.push_str("ET");
    Ok(form(rect, c, Dictionary::new()))
}

/// 矢じりの長さ。
fn arrow_len(width: f32) -> f32 {
    (width * 6.0).max(8.0)
}

/// 四角・丸・線（矢印）の外観。枠は線幅の半分だけ内側に描き、BBox（=Rect）からはみ出さない。
fn shape_appearance(
    kind: AnnotationKind,
    rect: &[f32; 4],
    s: &ShapeStyle,
    color: &[f32; 3],
    line: Option<([f32; 2], [f32; 2], LineEnding)>,
) -> Stream {
    let [l, b, r, t] = *rect;
    let [cr, cg, cb] = *color;
    let w = s.width;
    let mut c = format!("/GS gs {cr:.3} {cg:.3} {cb:.3} RG {w:.3} w 1 j\n");
    if let Some(v) = s.dash {
        c.push_str(&format!("[{v:.3} {v:.3}] 0 d\n"));
    }
    if let Some([fr, fg, fb]) = s.fill {
        c.push_str(&format!("{fr:.3} {fg:.3} {fb:.3} rg\n"));
    }
    let op = if s.fill.is_some() { "B" } else { "S" };
    let h = (w / 2.0).min((r - l) / 2.0).min((t - b) / 2.0);
    let (x0, y0, x1, y1) = (l + h, b + h, r - h, t - h);
    match (kind, line) {
        (AnnotationKind::Circle, _) => {
            let (cx, cy, rx, ry) = (
                (x0 + x1) / 2.0,
                (y0 + y1) / 2.0,
                (x1 - x0) / 2.0,
                (y1 - y0) / 2.0,
            );
            let (kx, ky) = (rx * 0.5523, ry * 0.5523);
            c.push_str(&format!(
                "{:.3} {cy:.3} m {:.3} {:.3} {:.3} {:.3} {cx:.3} {:.3} c {:.3} {:.3} {:.3} {:.3} {:.3} {cy:.3} c {:.3} {:.3} {:.3} {:.3} {cx:.3} {:.3} c {:.3} {:.3} {:.3} {:.3} {:.3} {cy:.3} c {op}\n",
                cx + rx, cx + rx, cy + ky, cx + kx, cy + ry, cy + ry,
                cx - kx, cy + ry, cx - rx, cy + ky, cx - rx,
                cx - rx, cy - ky, cx - kx, cy - ry, cy - ry,
                cx + kx, cy - ry, cx + rx, cy - ky, cx + rx,
            ));
        }
        (AnnotationKind::Line, Some((p, q, end))) => {
            c.push_str(&format!(
                "{:.3} {:.3} m {:.3} {:.3} l S\n[] 0 d\n",
                p[0], p[1], q[0], q[1]
            ));
            if end != LineEnding::None {
                let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
                let len = dx.hypot(dy);
                let (ux, uy) = (dx / len, dy / len);
                let al = arrow_len(w);
                // 軸から±30度に戻した2点。
                let wing = |sign: f32| {
                    // mutants: equivalent — sign は 1.0 と -1.0 だけなので `0.5 / sign` は `0.5 * sign` と同じ
                    let (cs, sn) = (0.866_f32, 0.5 * sign);
                    [
                        q[0] - al * (ux * cs - uy * sn),
                        q[1] - al * (uy * cs + ux * sn),
                    ]
                };
                let (a, bb) = (wing(1.0), wing(-1.0));
                let tail = if end == LineEnding::ClosedArrow {
                    if s.fill.is_none() {
                        c.push_str(&format!("{cr:.3} {cg:.3} {cb:.3} rg\n"));
                    }
                    "h B"
                } else {
                    "S"
                };
                c.push_str(&format!(
                    "{:.3} {:.3} m {:.3} {:.3} l {:.3} {:.3} l {tail}\n",
                    a[0], a[1], q[0], q[1], bb[0], bb[1]
                ));
            }
        }
        _ => c.push_str(&format!(
            "{x0:.3} {y0:.3} {:.3} {:.3} re {op}\n",
            x1 - x0,
            y1 - y0
        )),
    }
    form(rect, c, gs_resources(s.opacity))
}

/// スタンプの外観: 枠と、枠に収まる大きさで中央に置いた文字。
fn stamp_appearance(
    label: &str,
    font: &EmbeddedFont,
    rect: &[f32; 4],
    color: &[f32; 3],
) -> Result<Stream, SaveError> {
    let [l, b, r, t] = *rect;
    let [cr, cg, cb] = *color;
    let (w, h) = (r - l, t - b);
    let mut em = 0_i64; // 1pt のときの幅（1/1000）
    for ch in label.chars() {
        em += font.advance(ch).ok_or(SaveError::NoGlyph(ch))?;
    }
    let size = (h * 0.5)
        // mutants: equivalent — em == 0 でも `>=` は inf と min して h * 0.5、元の else は h と min して h * 0.5 で同じ
        .min(if em > 0 {
            w * 0.85 * 1000.0 / em as f32
        } else {
            h
        })
        .clamp(0.1, MAX_STROKE_WIDTH);
    let tw = em as f32 * size / 1000.0;
    let bw = (h * 0.06).clamp(0.5, 3.0);
    let c = format!(
        "{cr:.3} {cg:.3} {cb:.3} RG {cr:.3} {cg:.3} {cb:.3} rg {bw:.3} w {:.3} {:.3} {:.3} {:.3} re S\nBT /{} {size:.3} Tf 1 0 0 1 {:.3} {:.3} Tm {}\nET",
        l + bw / 2.0,
        b + bw / 2.0,
        w - bw,
        h - bw,
        font.resource_name(),
        l + (w - tw) / 2.0,
        b + (h - size * 0.7) / 2.0,
        font.show(label)?
    );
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
        AnnotationKind::Ink
        | AnnotationKind::FreeText
        | AnnotationKind::Circle
        | AnnotationKind::Line
        | AnnotationKind::Stamp => return Err(SaveError::Invalid),
        // 外観が無いと何も描かれないので、四角も必ず作る。
        AnnotationKind::Square => Spec::Shape {
            style: existing::DEFAULT_STYLE,
            line: None,
        },
        AnnotationKind::Note => Spec::Plain,
    };
    guard(|| Ok(append(data, annotation, &spec, Act::Add, None, limits)))
        .map_err(SaveError::from)?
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
    ink(data, annotation, strokes, width, opacity, None, limits)
}

/// [`append_ink`] の暗号化した PDF 版（暗号を保ったまま追記する。[`crate::load::open_for_save_with_password`]）。
pub fn append_ink_with_password(
    data: &[u8],
    annotation: &Annotation,
    strokes: &[Vec<[f32; 2]>],
    width: f32,
    opacity: f32,
    password: &str,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    let pw = Some(password);
    ink(data, annotation, strokes, width, opacity, pw, limits)
}

fn ink(
    data: &[u8],
    annotation: &Annotation,
    strokes: &[Vec<[f32; 2]>],
    width: f32,
    opacity: f32,
    password: Option<&str>,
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
    guard(|| Ok(append(data, annotation, &spec, Act::Add, password, limits)))
        .map_err(SaveError::from)?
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
    one(data, None, limits, |inc| {
        freetext(inc, annotation, font, font_name, size, limits)
    })
}

fn freetext(
    inc: &mut IncrementalDocument,
    annotation: &Annotation,
    font: &[u8],
    font_name: &str,
    size: f32,
    limits: &Limits,
) -> Result<(), SaveError> {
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
    let spec = Spec::FreeText {
        font: Some(&font),
        size,
    };
    add(inc, annotation, &spec, Act::Add, limits)
}

/// 四角（`Square`）・丸（`Circle`）を足す。`annotation.rect` が外接の枠、`annotation.color` が枠の色。
pub fn append_shape(
    data: &[u8],
    annotation: &Annotation,
    style: &ShapeStyle,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    if !matches!(
        annotation.kind,
        AnnotationKind::Square | AnnotationKind::Circle
    ) || crate::model::check_len(&annotation.contents).is_err()
    {
        return Err(SaveError::Invalid);
    }
    let spec = Spec::Shape {
        style: *style,
        line: None,
    };
    guard(|| Ok(append(data, annotation, &spec, Act::Add, None, limits)))
        .map_err(SaveError::from)?
}

/// 線・矢印（`Line`）を `from` から `to` へ足す（`to` 側に `end` の形。同じ点は不可）。`annotation.rect` は使わない。
pub fn append_line(
    data: &[u8],
    annotation: &Annotation,
    from: [f32; 2],
    to: [f32; 2],
    end: LineEnding,
    style: &ShapeStyle,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    if annotation.kind != AnnotationKind::Line
        || crate::model::check_len(&annotation.contents).is_err()
    {
        return Err(SaveError::Invalid);
    }
    let spec = Spec::Shape {
        style: *style,
        line: Some((from, to, end)),
    };
    guard(|| Ok(append(data, annotation, &spec, Act::Add, None, limits)))
        .map_err(SaveError::from)?
}

/// スタンプ（`Stamp`）を足す。`name` は [`STAMP_NAMES`] の名前（それ以外は `Invalid`）。`annotation.rect` が枠（面積が要る）、
/// `annotation.color` が枠と文字の色。文字は標準の英語のラベルを `font`（TrueType）で部分化して描く。
pub fn append_stamp(
    data: &[u8],
    annotation: &Annotation,
    name: &str,
    font: &[u8],
    font_name: &str,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    one(data, None, limits, |inc| {
        stamp(inc, annotation, name, font, font_name, limits)
    })
}

fn stamp(
    inc: &mut IncrementalDocument,
    annotation: &Annotation,
    name: &str,
    font: &[u8],
    font_name: &str,
    limits: &Limits,
) -> Result<(), SaveError> {
    let Some((name, label)) = STAMP_NAMES.iter().find(|(n, _)| *n == name) else {
        return Err(SaveError::Invalid);
    };
    if annotation.kind != AnnotationKind::Stamp
        || crate::model::check_len(&annotation.contents).is_err()
    {
        return Err(SaveError::Invalid);
    }
    let font = font_embed::embed_subset(font, font_name, label)?;
    let spec = Spec::Stamp {
        font: &font,
        name,
        label,
    };
    add(inc, annotation, &spec, Act::Add, limits)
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
    guard(|| Ok(append(data, annotation, &spec, Act::Add, None, limits)))
        .map_err(SaveError::from)?
}

/// 追記の中身。
#[derive(Clone, Copy)]
enum Act {
    /// 新しい注釈を足す。
    Add,
    /// ページの /Annots から外す（付箋の窓があれば一緒に）。
    Remove(lopdf::ObjectId, Option<lopdf::ObjectId>),
}

fn append(
    data: &[u8],
    a: &Annotation,
    spec: &Spec,
    act: Act,
    password: Option<&str>,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    one(data, password, limits, |inc| add(inc, a, spec, act, limits))
}

/// この PDF に追記保存できる形か（壊れた xref などは偽）。開いた時点で編集を断るために使う。
pub fn can_append(data: &[u8], password: Option<&str>, limits: &Limits) -> bool {
    open_increment(data, password, limits).is_ok()
}

/// 文字注釈の本文のうち、同梱フォントで書けない最初の字。保存まで待たずに確定のときに確かめる。
pub fn missing_glyph(text: &str) -> Option<char> {
    let shown: String = text.chars().filter(|c| !matches!(c, '\n' | '\r')).collect();
    match font_embed::embed_subset(FONT, FONT_NAME, &shown) {
        Err(SaveError::NoGlyph(c)) => Some(c),
        _ => None,
    }
}

/// 開いて、`edit` で足して、1版として書き出す。
fn one(
    data: &[u8],
    password: Option<&str>,
    limits: &Limits,
    edit: impl FnOnce(&mut IncrementalDocument) -> Result<(), SaveError>,
) -> Result<Vec<u8>, SaveError> {
    let mut inc = open_increment(data, password, limits)?;
    edit(&mut inc)?;
    write_increment(inc, data.len())
}

/// 索引（xref）が壊れていて追記保存できない文書を、新しい索引で丸ごと書き直す。別の名前で保存すること。
/// 元のバイト列は残らないので署名は無効になり、読めなかった部分は落ちる。
pub fn rebuild(data: &[u8], limits: &Limits) -> Result<Vec<u8>, SaveError> {
    let mut doc = open_lopdf(data, "", limits)?;
    // 古い索引の場所を引き継ぐと、開き直したときに迷う。
    for key in [&b"Prev"[..], b"XRefStm"] {
        doc.trailer.remove(key);
    }
    let mut out = Vec::with_capacity(data.len());
    guard(|| Ok(doc.save_to(&mut out)))?.map_err(|_| SaveError::Unsupported)?;
    Ok(out)
}

fn open_increment(
    data: &[u8],
    password: Option<&str>,
    limits: &Limits,
) -> Result<IncrementalDocument, SaveError> {
    // lopdf は `%PDF-` の前のゴミを除いた位置で xref の場所を数えるので、前にゴミがある物は断る。
    if !data.starts_with(b"%PDF-") {
        return Err(SaveError::Unsupported);
    }
    let doc = open_tree(data, password, limits)?;
    // 壊れた xref を作り直した文書には、元の xref の場所（/Prev）が無い。
    if doc.xref_recovery.is_some() {
        return Err(SaveError::Unsupported);
    }
    Ok(IncrementalDocument::create_from(data.to_vec(), doc))
}

fn write_increment(mut inc: IncrementalDocument, len: usize) -> Result<Vec<u8>, SaveError> {
    let mut out = Vec::with_capacity(len + 4096);
    guard(|| Ok(inc.save_to(&mut out)))?.map_err(|_| SaveError::Unsupported)?;
    Ok(out)
}

/// 開いた文書（`inc`）に注釈を1件足す（外す）。何度呼んでも書き出しは1版。
fn add(
    inc: &mut IncrementalDocument,
    a: &Annotation,
    spec: &Spec,
    act: Act,
    limits: &Limits,
) -> Result<(), SaveError> {
    let doc = inc.get_prev_documents();
    if a.page >= limits.max_pages {
        return Err(SaveError::NoPage);
    }
    let page_id = doc.page_iter().nth(a.page).ok_or(SaveError::NoPage)?;
    let rotate = page_rotation(doc, page_id);
    let (mut annot, ap) = match act {
        Act::Remove(..) => (Dictionary::new(), None),
        _ => annot_dict(a, spec, page_id, rotate, page_box(doc, page_id))?,
    };
    if matches!(spec, Spec::FreeText { .. }) {
        keep_on_page(&mut annot, a.rect, page_box(doc, page_id));
    }
    if let Some(mut ap) = ap {
        if let Spec::Image { img, .. } = spec {
            image::add_objects(&mut inc.new_document, img, &mut ap);
        }
        if let Spec::FreeText {
            font: Some(font), ..
        }
        | Spec::Stamp { font, .. } = spec
        {
            let type0 = font_embed::add_objects(&mut inc.new_document, font);
            if let Ok(Object::Dictionary(res)) = ap.dict.get_mut(b"Resources") {
                res.set("Font", dictionary! { font.resource_name() => type0 });
            }
        }
        let ap_id = inc.new_document.add_object(ap);
        annot.set("AP", dictionary! { "N" => ap_id });
    }
    let (annot_id, popup) = match act {
        Act::Add => (inc.new_document.add_object(annot), None),
        Act::Remove(id, popup) => (id, popup),
    };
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
    match (target, act) {
        (Ok(Object::Array(list)), Act::Remove(..)) => {
            // 配列に無い（モデルと文書が合わない）ときは何も書かない。
            if !list.iter().any(|o| o.as_reference().ok() == Some(annot_id)) {
                return Err(SaveError::Unsupported);
            }
            list.retain(|o| {
                let id = o.as_reference().ok();
                id != Some(annot_id) && (id.is_none() || id != popup)
            });
        }
        (Ok(Object::Array(list)), _) => list.push(annot_id.into()),
        _ => return Err(SaveError::Unsupported),
    }
    Ok(())
}

/// 既にある注釈に、値から作った見た目（`/AP`）を追記する（表示用の写し）。他の鍵は変えない。
fn add_appearances(
    data: &[u8],
    password: Option<&str>,
    limits: &Limits,
    missing: &[(lopdf::ObjectId, &Dictionary, &Annotation)],
) -> Result<Vec<u8>, SaveError> {
    // 編集を断る文書（権限の制限・壊れた索引）は追記できないので、丸ごと書いた写しにする。
    one(data, password, limits, |inc| appear(inc, missing))
        .or_else(|_| rewritten_copy(data, password, limits, missing))
}

/// [`add_appearances`] の追記できない文書の版。画面に描くだけで保存しないので、復号して書いてよい。
fn rewritten_copy(
    data: &[u8],
    password: Option<&str>,
    limits: &Limits,
    missing: &[(lopdf::ObjectId, &Dictionary, &Annotation)],
) -> Result<Vec<u8>, SaveError> {
    let doc = open_lopdf(data, password.unwrap_or(""), limits)?;
    let mut inc = IncrementalDocument::create_from(Vec::new(), doc);
    appear(&mut inc, missing)?;
    let mut full = inc.get_prev_documents().clone();
    full.objects
        .extend(std::mem::take(&mut inc.new_document.objects));
    full.max_id = inc.new_document.max_id;
    full.encryption_state = None;
    for key in [&b"Encrypt"[..], b"Prev", b"XRefStm"] {
        full.trailer.remove(key);
    }
    let mut out = Vec::with_capacity(data.len());
    guard(|| Ok(full.save_to(&mut out)))?.map_err(|_| SaveError::Unsupported)?;
    Ok(out)
}

fn appear(
    inc: &mut IncrementalDocument,
    missing: &[(lopdf::ObjectId, &Dictionary, &Annotation)],
) -> Result<(), SaveError> {
    guard(|| {
            let pages: Vec<_> = inc.get_prev_documents().page_iter().collect();
            for &(id, dict, a) in missing {
                let Some(&page) = pages.get(a.page) else {
                    continue;
                };
                let rect = [a.rect];
                let style = a.style.unwrap_or(existing::DEFAULT_STYLE);
                let rotate = page_rotation(inc.get_prev_documents(), page);
                let mut d = dict.clone();
                let ap = if a.kind == AnnotationKind::FreeText {
                    let Ok(Some(ap)) = bare_freetext(inc, dict, a, rotate) else {
                        continue;
                    };
                    ap
                } else {
                    let Some(spec) = spec_for(a, style, &rect) else {
                        continue;
                    };
                    let Ok((_, Some(mut ap))) = annot_dict(a, &spec, page, rotate, None) else {
                        continue;
                    };
                    // 閲覧側は BBox を /Rect に引き伸ばすので、両方を同じ枠にする（手書き・線の形が動かない）。
                    let both = cover(&ap, norm(a.rect));
                    ap.dict.set("BBox", reals(&both));
                    d.set("Rect", reals(&both));
                    ap
                };
                let ap = inc.new_document.add_object(ap);
                d.set("AP", dictionary! { "N" => ap });
                inc.new_document.objects.insert(id, d.into());
            }
        Ok(())
    })
    .map_err(SaveError::from)
}

/// `st` の BBox と `rect` の両方を含む枠。
fn cover(st: &Stream, rect: [f32; 4]) -> [f32; 4] {
    let mut out = rect;
    let Ok(b) = st.dict.get(b"BBox").and_then(Object::as_array) else {
        return out;
    };
    for (i, v) in b.iter().take(4).enumerate() {
        let v = v.as_float().unwrap_or(out[i]);
        out[i] = if i < 2 { out[i].min(v) } else { out[i].max(v) };
    }
    out
}

/// 見た目の無い文字の注釈の、表示用の見た目。枠は変えず、枠の幅で折り返す。中身が空なら `None`。
fn bare_freetext(
    inc: &mut IncrementalDocument,
    dict: &Dictionary,
    a: &Annotation,
    rotate: i64,
) -> Result<Option<Stream>, SaveError> {
    if a.contents.trim().is_empty() {
        return Ok(None);
    }
    let size = existing::da_of(inc.get_prev_documents(), dict)
        .1
        .unwrap_or(FREETEXT_SIZE);
    // `drawable` は改行も置き換えるので、行ごとに渡す。
    let lines: Vec<String> = text_lines(&a.contents)
        .split('\n')
        .map(|l| font_embed::drawable(FONT, l))
        .collect();
    let font = font_embed::embed_subset(FONT, FONT_NAME, &lines.concat())?;
    let (rect, matrix) = upright(&norm(a.rect), rotate);
    let text = wrap_lines(&lines.join("\n"), &font, size, rect[2] - rect[0]);
    let mut st = freetext_appearance(&text, &font, size, &rect, &a.color)?;
    let type0 = font_embed::add_objects(&mut inc.new_document, &font);
    if let Ok(Object::Dictionary(res)) = st.dict.get_mut(b"Resources") {
        res.set("Font", dictionary! { font.resource_name() => type0 });
    }
    Ok(Some(with_matrix(st, matrix)))
}

/// `max`（pt）を超える行を折り返す。
fn wrap_lines(text: &str, font: &EmbeddedFont, size: f32, max: f32) -> String {
    text_lines(text)
        .split('\n')
        .flat_map(|l| fill::wrap(font, l, size, max))
        .collect::<Vec<_>>()
        .join("\n")
}

/// モデルの変更（`Model::changes()`）を追記保存で書き出す。変更が無ければ `data` のまま。
/// 順は削除→変更→新規。変更は元の辞書を同じオブジェクト番号で書き直す（[`load_annotations`] で読んだ物が対象）。
/// 付箋・四角・丸・マーカー・下線・取り消し線・手書き・線は `style` と `geometry` から外観を作る。
/// 文字は同梱の Noto Sans JP（新規は [`FREETEXT_SIZE`] ポイント）、スタンプは `contents` が [`STAMP_NAMES`] の名前か表示の文字なら
/// その種類、それ以外は `Draft`。
/// フォームの欄・署名欄の変更はまだ書けない（`Unsupported`）。
pub fn save_changes(
    data: &[u8],
    model: &crate::model::Model,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    changes(data, model, None, limits)
}

/// [`save_changes`] の暗号化した PDF 版（暗号を保ったまま追記する）。
pub fn save_changes_with_password(
    data: &[u8],
    model: &crate::model::Model,
    password: &str,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    changes(data, model, Some(password), limits)
}

fn changes(
    data: &[u8],
    model: &crate::model::Model,
    password: Option<&str>,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    use crate::model::Change;
    let c = model.changes();
    if !c.fields.is_empty() || !c.signatures.is_empty() {
        return Err(SaveError::Unsupported);
    }
    if c.annotations.is_empty() {
        return Ok(data.to_vec());
    }
    // 開くのは追記用と読み取り用の1回ずつで、件数が増えても1版にまとめる。
    let mut inc = open_increment(data, password, limits)?;
    let mut full = None;
    for want in [Change::Deleted, Change::Modified, Change::New] {
        for e in c.annotations.iter().filter(|e| e.change == want) {
            match (want, e.id) {
                (Change::Deleted, Some(id)) => {
                    let popup =
                        existing::popup_of(full_doc(&mut full, data, password, limits)?, id);
                    save_model_annotation(&mut inc, &e.value, Act::Remove(id, popup), limits)?
                }
                (Change::Modified, Some(id)) => {
                    let full = full_doc(&mut full, data, password, limits)?;
                    existing::modify(&mut inc, full, &e.value, id, limits)?
                }
                (Change::New, _) => save_model_annotation(&mut inc, &e.value, Act::Add, limits)?,
                _ => return Err(SaveError::Invalid),
            };
        }
    }
    // 変更の値が元と同じだけなら、何も足さない。
    if inc.new_document.objects.is_empty() {
        return Ok(data.to_vec());
    }
    write_increment(inc, data.len())
}

/// 読み取り用の文書全体を、要るときに1回だけ開く。
fn full_doc<'a>(
    slot: &'a mut Option<lopdf::Document>,
    data: &[u8],
    password: Option<&str>,
    limits: &Limits,
) -> Result<&'a lopdf::Document, SaveError> {
    if slot.is_none() {
        *slot = Some(match password {
            None => open_fields(data, "", limits)?,
            Some(_) => open_full(data, password, limits)?,
        });
    }
    slot.as_ref().ok_or(SaveError::Unsupported)
}

fn save_model_annotation(
    inc: &mut IncrementalDocument,
    a: &Annotation,
    act: Act,
    limits: &Limits,
) -> Result<(), SaveError> {
    let rect = [a.rect];
    let style = a.style.unwrap_or(existing::DEFAULT_STYLE);
    if crate::model::check_len(&a.contents).is_err() {
        return Err(SaveError::Invalid);
    }
    let spec = match a.kind {
        _ if matches!(act, Act::Remove(..)) => Spec::Plain,
        AnnotationKind::FreeText => {
            if a.contents.trim().is_empty() {
                Spec::FreeText {
                    font: None,
                    size: FREETEXT_SIZE,
                }
            } else {
                return freetext(inc, a, FONT, FONT_NAME, FREETEXT_SIZE, limits);
            }
        }
        AnnotationKind::Stamp => {
            let name = STAMP_NAMES
                .iter()
                .find(|(n, label)| {
                    let want = if a.stamp.is_empty() {
                        &a.contents
                    } else {
                        &a.stamp
                    };
                    want == n || want == label
                })
                .map_or("Draft", |(n, _)| n);
            return stamp(inc, a, name, FONT, FONT_NAME, limits);
        }
        _ => spec_for(a, style, &rect).ok_or(SaveError::Unsupported)?,
    };
    guard(|| Ok(add(inc, a, &spec, act, limits))).map_err(SaveError::from)?
}

/// モデルの値（文字・スタンプ以外）から外観の元を作る。形が種類に合わなければ `None`。
fn spec_for<'a>(a: &'a Annotation, style: ShapeStyle, rect: &'a [[f32; 4]; 1]) -> Option<Spec<'a>> {
    Some(match (a.kind, &a.geometry) {
        (AnnotationKind::Note, _) => Spec::Plain,
        (k, Geometry::Lines(lines)) if is_markup(k) => Spec::Markup {
            lines,
            opacity: style.opacity,
        },
        (k, Geometry::None) if is_markup(k) => Spec::Markup {
            lines: rect,
            opacity: style.opacity,
        },
        (AnnotationKind::Ink, Geometry::Strokes(strokes)) => Spec::Ink {
            strokes,
            width: style.width,
            opacity: style.opacity,
        },
        (AnnotationKind::Square | AnnotationKind::Circle, Geometry::None) => {
            Spec::Shape { style, line: None }
        }
        (AnnotationKind::Line, Geometry::Line { from, to, end }) => Spec::Shape {
            style,
            line: Some((*from, *to, *end)),
        },
        _ => return None,
    })
}
