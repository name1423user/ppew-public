//! PDF 書き出し（M2-T02、AC-014）。描画命令の一覧（`DisplayList`）を krilla でそのまま PDF にする。
//!
//! - 文字は配置済みのグリフを `draw_glyphs` で置く（配置し直さない。AS-004）。
//!   フォントは使った分だけ部分埋め込みされ、`text` と各グリフの範囲から ToUnicode が付く（検索・コピー用）。
//! - 1枚の `DisplayList` が1ページ。単位はどちらもポイント、y は下向き。

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use krilla::Document;
use krilla::action::LinkAction;
use krilla::annotation::{LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::destination::XyzDestination;
use krilla::geom::{PathBuilder, Point as KPoint, Rect, Size as KSize, Transform};
use krilla::image::Image;
use krilla::num::NormalizedF32;
use krilla::outline::{Outline, OutlineNode};
use krilla::page::PageSettings;
use krilla::paint::{Fill, FillRule, LinearGradient, Stop, Stroke, StrokeDash};
use krilla::surface::{Location, Surface};
use krilla::text::{Font, GlyphId, Tag};

use crate::display_list::{self as dl, DisplayItem, DisplayList};
use crate::fsio::Existing;
use crate::layout::{FontSystem, TextRect, layout_slide, link_areas};
use crate::model::{Color, Presentation};

/// 書き出しの失敗。`Display` は画面にそのまま出せる文言。
#[derive(Debug)]
pub enum PdfError {
    /// スライドが1枚も無い。
    NoPages,
    /// スライドの大きさが PDF のページにできない（0 以下や数でない値）。
    BadPageSize { page: usize },
    /// 描画命令が参照するフォントが読めない・一覧に無い。
    BadFont { page: usize },
    /// krilla が PDF を作れなかった。
    Encode(String),
    /// ファイルに書けなかった。
    Io(std::io::Error),
}

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPages => write!(f, "PDF に書き出せません（理由: スライドがありません）"),
            Self::BadPageSize { page } => write!(
                f,
                "PDF に書き出せません（理由: {} 枚目のスライドの大きさが正しくありません）",
                page + 1
            ),
            Self::BadFont { page } => write!(
                f,
                "PDF に書き出せません（理由: {} 枚目のフォントを読めません）",
                page + 1
            ),
            Self::Encode(e) => write!(f, "PDF に書き出せません（理由: {e}）"),
            Self::Io(e) => write!(f, "PDF を保存できません（理由: {e}）"),
        }
    }
}

impl std::error::Error for PdfError {}

impl From<std::io::Error> for PdfError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// 資料の全スライド（発表しないスライドも含む）を配置して `path` に PDF で保存する。
pub fn export_presentation(
    pres: &Presentation,
    fonts: &mut FontSystem,
    path: &Path,
    existing: Existing,
) -> Result<(), PdfError> {
    let mut lists = Vec::new();
    let mut links = Vec::new();
    for s in (0..pres.slides.len()).filter_map(|i| pres.shown_slide(i)) {
        lists.push(layout_slide(&s, pres.slide_size, fonts));
        let areas = link_areas(&s, fonts);
        links.push(
            areas
                .into_iter()
                .map(|(r, url)| (r, PdfLink::Url(url.to_owned())))
                .collect(),
        );
    }
    let bytes = render(&lists, &[], &links)?;
    Ok(crate::fsio::export(path, existing, &bytes)?)
}

/// 描画命令の一覧（1枚＝1ページ）を `path` に PDF で保存する。
/// 同じフォルダの一時ファイルに書き切ってから差し替えるので、失敗しても元のファイルは残る。
pub fn export_pdf(lists: &[DisplayList], path: &Path, existing: Existing) -> Result<(), PdfError> {
    export_pdf_with_outline(lists, &[], path, existing)
}

/// しおりと、ページごとの押せる所を付けて保存する。
pub fn export_pdf_with_links(
    lists: &[DisplayList],
    outline: &[OutlineEntry],
    links: &[PageLinks],
    path: &Path,
    existing: Existing,
) -> Result<(), PdfError> {
    let bytes = render(lists, outline, links)?;
    Ok(crate::fsio::export(path, existing, &bytes)?)
}

/// `export_pdf` にしおり（アウトライン）を付ける。`outline` が空なら `export_pdf` と同じバイト列。
pub fn export_pdf_with_outline(
    lists: &[DisplayList],
    outline: &[OutlineEntry],
    path: &Path,
    existing: Existing,
) -> Result<(), PdfError> {
    let bytes = render_pdf_with_outline(lists, outline)?;
    Ok(crate::fsio::export(path, existing, &bytes)?)
}

/// 描画命令の一覧を PDF のバイト列にする。
pub fn render_pdf(lists: &[DisplayList]) -> Result<Vec<u8>, PdfError> {
    render_pdf_with_outline(lists, &[])
}

/// しおりの1項目。`level` は 1 が最上位（飛ばした段は直前の親の子にする）、`page` は 0 始まり、`y` はページ上端からのポイント。
/// ページ数の範囲外の項目は捨てる（krilla は範囲外で panic するため）。
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineEntry {
    pub level: u8,
    pub title: String,
    pub page: usize,
    pub y: f32,
}

/// 項目の並びを段で入れ子にした krilla のしおりにする。有効な項目が無ければ `None`。
fn build_outline(entries: &[OutlineEntry], pages: usize) -> Option<Outline> {
    fn attach(stack: &mut Vec<(u8, OutlineNode)>, out: &mut Outline, until: u8) {
        while stack.last().is_some_and(|(l, _)| *l >= until) {
            let Some((_, node)) = stack.pop() else { break };
            match stack.last_mut() {
                Some((_, parent)) => parent.push_child(node),
                None => out.push_child(node),
            }
        }
    }
    let mut out = Outline::new();
    let mut stack: Vec<(u8, OutlineNode)> = vec![];
    let mut any = false;
    for e in entries.iter().filter(|e| e.page < pages) {
        any = true;
        attach(&mut stack, &mut out, e.level);
        let dest = XyzDestination::new(e.page, KPoint::from_xy(0.0, e.y.max(0.0)));
        stack.push((
            e.level,
            OutlineNode::new(e.title.clone(), dest).with_open(true),
        ));
    }
    attach(&mut stack, &mut out, 0);
    any.then_some(out)
}

/// `render_pdf` にしおりを付ける。`outline` が空（または全部範囲外）なら `render_pdf` と同じバイト列。
pub fn render_pdf_with_outline(
    lists: &[DisplayList],
    outline: &[OutlineEntry],
) -> Result<Vec<u8>, PdfError> {
    render(lists, outline, &[])
}

/// PDF の中で押せる所の行き先。
#[derive(Debug, Clone, PartialEq)]
pub enum PdfLink {
    Url(String),
    /// 文書の中のページ（0 始まり）と、上端からのポイント。
    Page(usize, f32),
}

/// ページごとのリンク（範囲と行き先）。
pub type PageLinks = Vec<(TextRect, PdfLink)>;

/// PDF を開いた側が黙って実行しないように、アプリで開くのと同じ種類（http・https・mailto）だけ付ける。
fn link_annotation(area: &TextRect, link: &PdfLink, pages: usize) -> Option<LinkAnnotation> {
    let rect = Rect::from_xywh(area.x, area.y, area.width, area.height)?;
    let url = match link {
        PdfLink::Url(url) => url,
        // 範囲の外のページは krilla が panic する
        PdfLink::Page(page, y) => {
            let dest = XyzDestination::new(*page, KPoint::from_xy(0.0, y.max(0.0)));
            return (*page < pages)
                .then(|| LinkAnnotation::new(rect, Target::Destination(dest.into())));
        }
    };
    let (scheme, _) = url.split_once(':')?;
    if !["http", "https", "mailto"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s))
    {
        return None;
    }
    let action = LinkAction::new(url.to_owned());
    Some(LinkAnnotation::new(rect, Target::Action(action.into())))
}

fn render(
    lists: &[DisplayList],
    outline: &[OutlineEntry],
    links: &[PageLinks],
) -> Result<Vec<u8>, PdfError> {
    if lists.is_empty() {
        return Err(PdfError::NoPages);
    }
    let mut doc = Document::new();
    let mut images = Images::new();
    for (page_no, list) in lists.iter().enumerate() {
        let settings = PageSettings::from_wh(list.size.width, list.size.height)
            .ok_or(PdfError::BadPageSize { page: page_no })?;
        let fonts = load_fonts(list).ok_or(PdfError::BadFont { page: page_no })?;
        let mut page = doc.start_page_with(settings);
        let mut surface = page.surface();
        let drawn = draw_list(&mut surface, list, &fonts, &mut images);
        surface.finish();
        for (area, link) in links.get(page_no).into_iter().flatten() {
            if let Some(a) = link_annotation(area, link, lists.len()) {
                page.add_annotation(a.into());
            }
        }
        page.finish();
        drawn.map_err(|()| PdfError::BadFont { page: page_no })?;
    }
    if let Some(o) = build_outline(outline, lists.len()) {
        doc.set_outline(o);
    }
    doc.finish().map_err(|e| PdfError::Encode(format!("{e:?}")))
}

fn data<T: AsRef<[u8]> + Clone + Send + Sync + 'static>(bytes: &T) -> krilla::Data {
    let shared: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(bytes.clone());
    shared.into()
}

/// 一覧のフォントを先に全部読む（読めなければ `None`）。可変フォントの軸は描くときに付け直す。
fn load_fonts(list: &DisplayList) -> Option<Vec<Font>> {
    list.fonts
        .iter()
        .map(|f| Font::new(data(&f.data), f.index))
        .collect()
}

/// 読んだ画像（データの番地が鍵。`lists` を借りている間は変わらない）。同じ画像をページごとに読み直さない。
type Images = HashMap<*const u8, Option<Image>>;

fn draw_list(
    s: &mut Surface<'_>,
    list: &DisplayList,
    fonts: &[Font],
    images: &mut Images,
) -> Result<(), ()> {
    // 一覧の Push と Pop が釣り合わなくても krilla 側の積み重ねを壊さないよう、深さを数える。
    let mut depth = 0usize;
    let mut result = Ok(());
    for item in &list.items {
        match item {
            DisplayItem::PushTransform(a) => {
                let [sx, ky, kx, sy, tx, ty] = a.0;
                s.push_transform(&Transform::from_row(sx, ky, kx, sy, tx, ty));
                depth += 1;
            }
            DisplayItem::PushClip(p) => {
                // 空の切り抜きは何も見せない。krilla の Path は空を作れないので 0 幅の矩形で代える。
                let path = to_path(p).or_else(|| {
                    let mut b = PathBuilder::new();
                    b.move_to(0.0, 0.0);
                    b.line_to(0.0, 0.0);
                    b.close();
                    b.finish()
                });
                match path {
                    Some(path) => {
                        s.push_clip_path(&path, &FillRule::NonZero);
                        depth += 1;
                    }
                    // shortcut: 切り抜きが作れないときは切り抜かずに描く。1つ分の Pop を空振りさせる。
                    None => {
                        s.push_transform(&Transform::identity());
                        depth += 1;
                    }
                }
            }
            DisplayItem::Pop => {
                if depth > 0 {
                    s.pop();
                    depth -= 1;
                }
            }
            // 検索の強調は画面だけのもの。
            DisplayItem::Highlight { .. } => {}
            DisplayItem::Fill { path, paint } => {
                if let Some(path) = to_path(path) {
                    s.set_stroke(None);
                    s.set_fill(Some(fill(paint)));
                    s.draw_path(&path);
                }
            }
            DisplayItem::Stroke { path, paint, width } => stroke(s, path, paint, *width, None),
            DisplayItem::DashedStroke {
                path,
                paint,
                width,
                dash,
            } => stroke(s, path, paint, *width, Some(dash)),
            DisplayItem::Image {
                image,
                origin,
                size,
            } => {
                let img = list.images.get(image.0 as usize).and_then(|bytes| {
                    images
                        .entry(bytes.as_ptr())
                        .or_insert_with(|| decode_image(bytes))
                        .clone()
                });
                if let (Some(img), Some(sz)) = (img, KSize::from_wh(size.width, size.height)) {
                    s.push_transform(&Transform::from_translate(origin.x, origin.y));
                    s.draw_image(img, sz);
                    s.pop();
                }
            }
            DisplayItem::Glyphs {
                font,
                size,
                color,
                origin,
                text,
                glyphs,
                variations,
                synthetic_bold,
                skew,
            } => {
                let Some(base) = fonts.get(font.0 as usize) else {
                    result = Err(());
                    continue;
                };
                let font = if variations.is_empty() {
                    base.clone()
                } else {
                    let coords: Vec<(Tag, f32)> =
                        variations.iter().map(|(t, v)| (Tag::new(t), *v)).collect();
                    list.fonts
                        .get(font.0 as usize)
                        .and_then(|f| Font::new_variable(data(&f.data), f.index, &coords))
                        .unwrap_or_else(|| base.clone())
                };
                draw_glyphs(
                    s,
                    font,
                    *size,
                    *color,
                    *origin,
                    text,
                    glyphs,
                    *synthetic_bold,
                    *skew,
                );
            }
        }
    }
    for _ in 0..depth {
        s.pop();
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn draw_glyphs(
    s: &mut Surface<'_>,
    font: Font,
    size: f32,
    color: Color,
    origin: dl::Point,
    text: &str,
    glyphs: &[dl::Glyph],
    synthetic_bold: bool,
    skew: Option<f32>,
) {
    // 位置はグリフごとの絶対位置で持っているので、krilla の「送り幅の積み上げ」からの差を offset にする。
    // krilla はサイズ 1 での値も問い合わせるので、フォントサイズ1あたりの値で持つ。
    let per = if size > 0.0 { 1.0 / size } else { 0.0 };
    let mut cur_x = 0.0;
    let placed: Vec<Placed> = glyphs
        .iter()
        .map(|g| {
            let p = Placed {
                id: GlyphId::new(g.id),
                range: g.text_range.clone(),
                x_offset: (g.x - cur_x) * per,
                y_offset: -g.y * per,
                x_advance: g.advance * per,
            };
            cur_x += g.advance;
            p
        })
        .collect();
    let f = fill(&dl::Paint::Solid(color));
    s.set_fill(Some(f.clone()));
    s.set_stroke(synthetic_bold.then(|| Stroke {
        paint: f.paint.clone(),
        opacity: f.opacity,
        width: size * 0.03,
        ..Stroke::default()
    }));
    s.push_transform(&Transform::from_translate(origin.x, origin.y));
    if let Some(deg) = skew {
        s.push_transform(&Transform::from_skew(-deg.to_radians().tan(), 0.0));
    }
    s.draw_glyphs(KPoint::from_xy(0.0, 0.0), &placed, font, text, size, false);
    if skew.is_some() {
        s.pop();
    }
    s.pop();
    s.set_stroke(None);
}

/// krilla に渡すグリフ。値はフォントサイズ1あたりのポイントで、`size` 倍して返す。
struct Placed {
    id: GlyphId,
    range: Range<usize>,
    x_offset: f32,
    y_offset: f32,
    x_advance: f32,
}

impl krilla::text::Glyph for Placed {
    fn glyph_id(&self) -> GlyphId {
        self.id
    }
    fn text_range(&self) -> Range<usize> {
        self.range.clone()
    }
    fn x_advance(&self, size: f32) -> f32 {
        self.x_advance * size
    }
    fn x_offset(&self, size: f32) -> f32 {
        self.x_offset * size
    }
    fn y_offset(&self, size: f32) -> f32 {
        self.y_offset * size
    }
    fn y_advance(&self, _size: f32) -> f32 {
        0.0
    }
    fn location(&self) -> Option<Location> {
        None
    }
}

fn stroke(
    s: &mut Surface<'_>,
    path: &dl::Path,
    paint: &dl::Paint,
    width: f32,
    dash: Option<&Vec<f32>>,
) {
    if let Some(path) = to_path(path) {
        let f = fill(paint);
        s.set_fill(None);
        s.set_stroke(Some(Stroke {
            paint: f.paint,
            opacity: f.opacity,
            width,
            dash: dash.map(|d| StrokeDash {
                array: d.clone(),
                offset: 0.0,
            }),
            ..Stroke::default()
        }));
        s.draw_path(&path);
    }
}

fn to_path(p: &dl::Path) -> Option<krilla::geom::Path> {
    let mut b = PathBuilder::new();
    for el in &p.0 {
        match *el {
            dl::PathEl::MoveTo(a) => b.move_to(a.x, a.y),
            dl::PathEl::LineTo(a) => b.line_to(a.x, a.y),
            dl::PathEl::QuadTo(c, a) => b.quad_to(c.x, c.y, a.x, a.y),
            dl::PathEl::CubicTo(c1, c2, a) => b.cubic_to(c1.x, c1.y, c2.x, c2.y, a.x, a.y),
            dl::PathEl::Close => b.close(),
        }
    }
    b.finish()
}

fn color(c: Color) -> krilla::color::Color {
    krilla::color::RegularColor::from(rgb::Color::new(c.r, c.g, c.b)).into()
}

fn alpha(c: Color) -> NormalizedF32 {
    NormalizedF32::new(f32::from(c.a) / 255.0).unwrap_or(NormalizedF32::ONE)
}

fn fill(p: &dl::Paint) -> Fill {
    match p {
        dl::Paint::Solid(c) => Fill {
            paint: color(*c).into(),
            opacity: alpha(*c),
            rule: FillRule::NonZero,
        },
        dl::Paint::LinearGradient { start, end, stops } => Fill {
            paint: LinearGradient {
                x1: start.x,
                y1: start.y,
                x2: end.x,
                y2: end.y,
                transform: Transform::identity(),
                spread_method: Default::default(),
                stops: stops
                    .iter()
                    .map(|(pos, c)| Stop {
                        offset: NormalizedF32::new(pos.clamp(0.0, 1.0))
                            .unwrap_or(NormalizedF32::ZERO),
                        color: color(*c),
                        opacity: alpha(*c),
                    })
                    .collect(),
                anti_alias: false,
            }
            .into(),
            opacity: NormalizedF32::ONE,
            rule: FillRule::NonZero,
        },
    }
}

/// 画像の形式は先頭のバイトで見分ける。読めない形式（EMF など）と大きすぎる画像は描かない。
fn decode_image(bytes: &Arc<[u8]>) -> Option<Image> {
    let bytes: Arc<[u8]> = match crate::image::drawable(bytes)? {
        std::borrow::Cow::Borrowed(_) => bytes.clone(),
        std::borrow::Cow::Owned(v) => v.into(),
    };
    let d = data(&bytes);
    let r = match &bytes[..] {
        [0x89, b'P', b'N', b'G', ..] => Image::from_png(d, true),
        [0xFF, 0xD8, ..] => Image::from_jpeg(d, true),
        [b'G', b'I', b'F', ..] => Image::from_gif(d, true),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Image::from_webp(d, true),
        [b'B', b'M', ..] | [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => {
            return decode_bitmap(&bytes);
        }
        _ => return None,
    };
    r.ok()
}

/// krilla が読めない BMP と TIFF は画素にしてから渡す。画素数は呼ぶ前に `drawable` が確かめる。
fn decode_bitmap(bytes: &[u8]) -> Option<Image> {
    let mut reader = ::image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = ::image::Limits::default();
    // 上限いっぱいの画素を 1 画素 8 バイト（16 bit の RGBA）で持てる分まで。
    limits.max_alloc = Some(crate::image::MAX_IMAGE_PIXELS * 8);
    reader.limits(limits);
    let rgba = reader.decode().ok()?.into_rgba8();
    let (w, h) = rgba.dimensions();
    Some(Image::from_rgba8(rgba.into_raw(), w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bmp_and_tiff_are_decoded_within_the_pixel_limit() {
        for format in [::image::ImageFormat::Bmp, ::image::ImageFormat::Tiff] {
            let mut out = std::io::Cursor::new(Vec::new());
            ::image::RgbaImage::from_pixel(3, 2, ::image::Rgba([200, 0, 0, 255]))
                .write_to(&mut out, format)
                .unwrap();
            let bytes: Arc<[u8]> = out.into_inner().into();
            assert_eq!(decode_image(&bytes).map(|i| i.size()), Some((3, 2)));
            // 中身が途中で切れていれば描かない。
            assert!(decode_image(&bytes[..20].into()).is_none());
        }
        // 大きさだけ上限超えの BMP は復号しない。
        let mut huge = b"BM".to_vec();
        huge.resize(14, 0);
        for v in [40i32, 10_000, 10_001] {
            huge.extend(v.to_le_bytes());
        }
        assert!(decode_image(&huge.into()).is_none());
    }
}
