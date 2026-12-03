//! `walk` の結果を GPUI のウィンドウに描く。
//!
//! グリフは GPUI の `paint_glyph` で描く。GPUI はフォントをバイト列や番号では引けないので、
//! `DisplayList` のフォントデータを `TextSystem::add_fonts` で登録し、ファミリー名と太さで引き直す。
//! shortcut: `paint_glyph` は軸に沿ったビットマップなので、回転・斜体（skew）・可変フォントの軸・
//! 合成の太字は反映しない。輪郭をパスで描く方式（フォント解析の crate が要る）に替えれば直る。

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use gpui::{
    App, Background, Bounds, ContentMask, Font, FontStyle, FontWeight, GlyphId, Hsla, Image,
    ImageFormat, PathBuilder, Pixels, Rgba, TextSystem, Window, linear_color_stop, linear_gradient,
    point, px, size,
};
use ppew_core::display_list::{
    Affine, DisplayItem, DisplayList, ImageId, Paint, Path, PathEl, Point, Size,
};
use ppew_core::model::Color;

use super::face::face_info;
use super::{Rect, Sink, State, apply, css_angle, fit, scale_of, walk};

/// スライドの周りの余白（論理ピクセル）。
pub const MARGIN: f32 = 24.0;

/// 画面に出す準備ができた1枚。フォントの登録と画像の読み込み口を済ませてある。
pub struct PreparedSlide {
    pub list: DisplayList,
    images: Vec<Option<Arc<Image>>>,
    fonts: Vec<Option<gpui::FontId>>,
}

/// GPUI で描けない形式は `None`。
type CachedImage = Option<Arc<Image>>;

/// `DisplayList` のフォント（データの場所と番号）→ GPUI のフォント。ウィンドウで1つ持つ。
#[derive(Default)]
pub struct FontRegistry {
    resolved: HashMap<(usize, u32), Option<gpui::FontId>>,
    families: Option<HashSet<String>>,
    /// 資料モデルの画像（`Arc<[u8]>` の場所）→ GPUI の画像。編集のたびに同じ画像を写し・ハッシュし直さない。
    /// `Weak` が場所の使い回しを防ぐ。資料から消えた画像（強い参照 0）は次に足すときに捨てる。
    images: HashMap<usize, (Weak<[u8]>, CachedImage)>,
}

impl FontRegistry {
    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn resolve(&mut self, data: &Arc<[u8]>, index: u32, ts: &TextSystem) -> Option<gpui::FontId> {
        let key = (Arc::as_ptr(data) as *const u8 as usize, index);
        if let Some(id) = self.resolved.get(&key) {
            return *id;
        }
        let id = face_info(data, index).and_then(|info| {
            let families = self
                .families
                .get_or_insert_with(|| ts.all_font_names().into_iter().collect());
            // 端末に同じ名前のフォントがあれば、それは parley が使ったのと同じファイル（同じ端末のフォント）。
            // 無いもの（同梱フォントなど）だけ登録する。登録できなければその文字は描かない。
            if !families.contains(&info.family) {
                ts.add_fonts(vec![Cow::Owned(data.to_vec())]).ok()?;
                families.insert(info.family.clone());
            }
            Some(ts.resolve_font(&Font {
                family: info.family.into(),
                weight: FontWeight(info.weight as f32),
                style: if info.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                ..Font::default()
            }))
        });
        self.resolved.insert(key, id);
        id
    }

    /// 描画命令の画像を GPUI の画像にする（`PreparedSlide::new` と計測の bench-input が使う）。
    pub fn images(&mut self, list: &DisplayList) -> Vec<Option<Arc<Image>>> {
        list.images
            .iter()
            .map(|d| {
                let key = Arc::as_ptr(d) as *const u8 as usize;
                if let Some((_, image)) = self.images.get(&key) {
                    return image.clone();
                }
                self.images.retain(|_, (w, _)| w.strong_count() > 0);
                let image = image_format(d).map(|f| Arc::new(Image::from_bytes(f, d.to_vec())));
                self.images.insert(key, (Arc::downgrade(d), image.clone()));
                image
            })
            .collect()
    }
}

impl PreparedSlide {
    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    pub fn new(list: DisplayList, registry: &mut FontRegistry, ts: &TextSystem) -> Self {
        let fonts = list
            .fonts
            .iter()
            .map(|f| registry.resolve(&f.data, f.index, ts))
            .collect();
        let images = registry.images(&list);
        Self {
            list,
            images,
            fonts,
        }
    }
}

/// 画像の形式を先頭のバイトで見分ける。GPUI で描けない形式（EMF・WMF など）は `None`。
pub fn image_format(d: &[u8]) -> Option<ImageFormat> {
    Some(match d {
        [0x89, b'P', b'N', b'G', ..] => ImageFormat::Png,
        [0xFF, 0xD8, 0xFF, ..] => ImageFormat::Jpeg,
        [b'G', b'I', b'F', b'8', ..] => ImageFormat::Gif,
        [b'B', b'M', ..] => ImageFormat::Bmp,
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => ImageFormat::Tiff,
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
        ] => ImageFormat::Webp,
        _ => return None,
    })
}

// mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
fn color(c: Color) -> Hsla {
    Rgba {
        r: c.r as f32 / 255.0,
        g: c.g as f32 / 255.0,
        b: c.b as f32 / 255.0,
        a: c.a as f32 / 255.0,
    }
    .into()
}

// mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
fn bounds(r: Rect) -> Bounds<Pixels> {
    Bounds {
        origin: point(px(r.x0), px(r.y0)),
        size: size(px(r.x1 - r.x0), px(r.y1 - r.y0)),
    }
}

/// スライドの白地の位置（論理ピクセル）。描けない大きさなら `None`。
pub fn slide_rect(list: &DisplayList, area: Bounds<Pixels>, margin: f32) -> Option<(Affine, Rect)> {
    let a = fit(
        list.size,
        area.size.width.into(),
        area.size.height.into(),
        margin,
    )?;
    let mut a = a.0;
    a[4] += f32::from(area.origin.x);
    a[5] += f32::from(area.origin.y);
    let base = Affine(a);
    let tl = apply(&base, Point::default());
    let br = apply(
        &base,
        Point {
            x: list.size.width,
            y: list.size.height,
        },
    );
    Some((
        base,
        Rect {
            x0: tl.x,
            y0: tl.y,
            x1: br.x,
            y1: br.y,
        },
    ))
}

/// 1枚を `area` の中央に、周りに `margin` 論理ピクセルを空けて描く（中央は `MARGIN`、サムネイルは小さく）。スライド自体の色はそのまま（地は白、PowerPoint と同じ）。
// mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
pub fn paint_slide(
    slide: &PreparedSlide,
    area: Bounds<Pixels>,
    margin: f32,
    window: &mut Window,
    cx: &mut App,
) {
    paint_layer(slide, area, margin, true, window, cx);
}

/// `paint_slide` と同じ位置に描く。`opaque` が偽なら白地を敷かない（発表で上に重ねる層）。
// mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
pub fn paint_layer(
    slide: &PreparedSlide,
    area: Bounds<Pixels>,
    margin: f32,
    opaque: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some((base, rect)) = slide_rect(&slide.list, area, margin) else {
        return;
    };
    if opaque {
        window.paint_quad(gpui::fill(bounds(rect), color(Color::WHITE)));
    }
    let mut sink = GpuiSink { slide, window, cx };
    walk(&slide.list, base, rect, &mut sink);
}

struct GpuiSink<'a> {
    slide: &'a PreparedSlide,
    window: &'a mut Window,
    cx: &'a mut App,
}

// mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
fn build(path: &Path, st: &State, mut b: PathBuilder) -> Option<gpui::Path<Pixels>> {
    let p = |q: Point| {
        let q = apply(&st.transform, q);
        point(px(q.x), px(q.y))
    };
    for el in &path.0 {
        match *el {
            PathEl::MoveTo(a) => b.move_to(p(a)),
            PathEl::LineTo(a) => b.line_to(p(a)),
            PathEl::QuadTo(c, a) => b.curve_to(p(a), p(c)),
            PathEl::CubicTo(c1, c2, a) => b.cubic_bezier_to(p(a), p(c1), p(c2)),
            PathEl::Close => b.close(),
        }
    }
    b.build().ok()
}

// mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
fn background(paint: &Paint, st: &State) -> Background {
    match paint {
        Paint::Solid(c) => color(*c).into(),
        // shortcut: GPUI のグラデーションは2色で、形の外接矩形いっぱいに掛かる。
        // 途中の色と始点・終点の位置は捨てる。3色以上の見本で崩れたら自前で塗り分ける。
        Paint::LinearGradient { start, end, stops } => {
            let first = stops.first().map_or(Color::BLACK, |s| s.1);
            let last = stops.last().map_or(first, |s| s.1);
            linear_gradient(
                css_angle(&st.transform, *start, *end),
                linear_color_stop(color(first), 0.0),
                linear_color_stop(color(last), 1.0),
            )
        }
    }
}

impl GpuiSink<'_> {
    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn masked(&mut self, st: &State, f: impl FnOnce(&mut Window, &mut App)) {
        let cx = &mut *self.cx;
        self.window.with_content_mask(
            Some(ContentMask {
                bounds: bounds(st.clip),
            }),
            |w| f(w, cx),
        );
    }
}

impl Sink for GpuiSink<'_> {
    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn fill(&mut self, path: &Path, paint: &Paint, st: &State) {
        if let Some(p) = build(path, st, PathBuilder::fill()) {
            let bg = background(paint, st);
            self.masked(st, |w, _| w.paint_path(p, bg));
        }
    }

    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn stroke(&mut self, path: &Path, paint: &Paint, width: f32, st: &State) {
        // 細い線も消えないよう、画面で最低1ピクセルにする。
        let w = (width * scale_of(&st.transform)).max(1.0);
        if let Some(p) = build(path, st, PathBuilder::stroke(px(w))) {
            let bg = background(paint, st);
            self.masked(st, |win, _| win.paint_path(p, bg));
        }
    }

    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn image(&mut self, image: ImageId, origin: Point, sz: Size, st: &State) {
        let Some(Some(img)) = self.slide.images.get(image.0 as usize) else {
            return;
        };
        let img = img.clone();
        // shortcut: 画像は回転を反映せず、変換後の外接矩形に描く（GPUI の画像は軸に沿う）。
        let Some(r) = super::path_bounds(
            &st.transform,
            &Path(vec![
                PathEl::MoveTo(origin),
                PathEl::LineTo(Point {
                    x: origin.x + sz.width,
                    y: origin.y + sz.height,
                }),
            ]),
        ) else {
            return;
        };
        let visible = r.intersect(st.clip);
        if visible.is_empty() {
            return;
        }
        self.masked(st, |w, cx| {
            // 読み込み（デコード）は GPUI が裏で行い、終わったら描き直す。
            if let Some(data) = img.use_render_image(w, cx) {
                let _ = w.paint_image(
                    bounds(visible),
                    bounds(r),
                    Default::default(),
                    data,
                    0,
                    false,
                );
            }
        });
    }

    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn glyphs(&mut self, item: &DisplayItem, st: &State) {
        let DisplayItem::Glyphs {
            font,
            size: font_size,
            color: c,
            origin,
            glyphs,
            ..
        } = item
        else {
            return;
        };
        let Some(Some(font_id)) = self.slide.fonts.get(font.0 as usize).copied() else {
            return;
        };
        let fs = px(font_size * scale_of(&st.transform));
        if f32::from(fs) < 0.5 {
            return;
        }
        let c = color(*c);
        self.masked(st, |w, _| {
            for g in glyphs {
                let p = apply(
                    &st.transform,
                    Point {
                        x: origin.x + g.x,
                        y: origin.y + g.y,
                    },
                );
                let _ = w.paint_glyph(point(px(p.x), px(p.y)), font_id, GlyphId(g.id), fs, c);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_image_formats() {
        assert_eq!(
            image_format(&[0x89, b'P', b'N', b'G', 0x0d]),
            Some(ImageFormat::Png)
        );
        assert_eq!(
            image_format(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some(ImageFormat::Jpeg)
        );
        assert_eq!(
            image_format(b"RIFF\0\0\0\0WEBPVP8 "),
            Some(ImageFormat::Webp)
        );
        // EMF（先頭は 1）や空は描けない。
        assert_eq!(image_format(&[1, 0, 0, 0]), None);
        assert_eq!(image_format(&[]), None);
    }

    #[test]
    fn images_are_reused_until_dropped() {
        let png: Arc<[u8]> = Arc::from(&[0x89, b'P', b'N', b'G', 1][..]);
        let other: Arc<[u8]> = Arc::from(&[0x89, b'P', b'N', b'G', 2][..]);
        let list = |imgs: Vec<Arc<[u8]>>| DisplayList {
            images: imgs,
            ..DisplayList::default()
        };
        let mut reg = FontRegistry::default();
        let a = reg.images(&list(vec![png.clone(), other.clone()]));
        let b = reg.images(&list(vec![png.clone()]));
        let (Some(a0), Some(a1), Some(b0)) = (&a[0], &a[1], &b[0]) else {
            panic!("PNG が画像にならない");
        };
        assert!(Arc::ptr_eq(a0, b0), "同じ画像は作り直さない");
        assert_eq!(a1.bytes, other.to_vec());
        drop(other);
        let fresh: Arc<[u8]> = Arc::from(&[0x89, b'P', b'N', b'G', 3][..]);
        let c = reg.images(&list(vec![fresh.clone()]));
        assert_eq!(c[0].as_ref().map(|i| i.bytes.clone()), Some(fresh.to_vec()));
        assert_eq!(reg.images.len(), 2, "消えた画像は捨てる");
    }
}
