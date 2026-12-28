//! 1ページ（またはその一部のタイル）を RGBA の画像に描く（D-117）。
//!
//! 描く前に、画素数だけ数える Device でページを一度なぞり、画像の宣言が上限を超えたら断る（D-119）。
//! ページ全体の `render()` は使わず、決まった大きさのタイルだけを `render_into` で描く。

use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{Affine, BezPath, Rect};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings};
use hayro_interpret::font::GlyphRun;
use hayro_interpret::hayro_syntax::page::{Page, Rotation};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, TransformExt, interpret_page,
};

mod fallback;
pub(crate) use fallback::{interpreter_settings, page_only_settings};

use crate::load::{Limit, Limits, OpenError, guard};

/// 描いた画像。`rgba` は幅×高さ×4 バイトで、白い不透明の背景に描く（アルファは常に 255）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 描く範囲。`scale` 倍したページの画素座標（左上が原点）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// `scale` 倍にしたときのページ全体の大きさ（画素）。
pub fn page_size(pdf: &Pdf, index: usize, scale: f32) -> Result<(u32, u32), OpenError> {
    let page = pdf.pages().get(index).ok_or(OpenError::Invalid)?;
    size_of(page, scale)
}

/// ページの用紙の幾何（画面が表示の点と用紙の座標を行き来するのに使う）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageGeometry {
    /// 見える範囲（CropBox と MediaBox の重なり）の左下。
    pub origin: [f32; 2],
    /// 回転する前の幅と高さ（ポイント）。
    pub width: f32,
    pub height: f32,
    /// `/Rotate`（0・90・180・270、時計回り）。
    pub rotation: i32,
}

pub fn page_geometry(pdf: &Pdf, index: usize) -> Result<PageGeometry, OpenError> {
    guard(|| {
        let page = pdf.pages().get(index).ok_or(OpenError::Invalid)?;
        let b = page.intersected_crop_box();
        let (width, height) = page.base_dimensions();
        Ok(PageGeometry {
            origin: [b.x0 as f32, b.y0 as f32],
            width,
            height,
            rotation: match page.rotation() {
                Rotation::None => 0,
                Rotation::Horizontal => 90,
                Rotation::Flipped => 180,
                Rotation::FlippedHorizontal => 270,
            },
        })
    })
}

fn size_of(page: &Page<'_>, scale: f32) -> Result<(u32, u32), OpenError> {
    let (w, h) = page.render_dimensions();
    let (w, h) = (
        f64::from(w) * f64::from(scale),
        f64::from(h) * f64::from(scale),
    );
    let ok = |v: f64| v.is_finite() && v >= 1.0 && v <= f64::from(u16::MAX);
    // mutants: equivalent — 倍率0は幅が0になり `ok` が落とすので `scale > 0.0` は `>=` でも同じ
    if !(scale.is_finite() && scale > 0.0 && ok(w.ceil()) && ok(h.ceil())) {
        return Err(OpenError::Invalid);
    }
    Ok((w.ceil() as u32, h.ceil() as u32))
}

/// ページ全体を描く。
pub fn render_page(
    pdf: &Pdf,
    index: usize,
    scale: f32,
    limits: &Limits,
) -> Result<RenderedPage, OpenError> {
    let (width, height) = page_size(pdf, index, scale)?;
    let tile = Tile {
        x: 0,
        y: 0,
        width,
        height,
    };
    render_tile(pdf, index, scale, tile, limits)
}

/// ページの一部だけを描く。範囲がページの外にはみ出すときは Invalid。
pub fn render_tile(
    pdf: &Pdf,
    index: usize,
    scale: f32,
    tile: Tile,
    limits: &Limits,
) -> Result<RenderedPage, OpenError> {
    guard(|| {
        let page = pdf.pages().get(index).ok_or(OpenError::Invalid)?;
        let (pw, ph) = size_of(page, scale)?;
        let fits = |pos: u32, len: u32, all: u32| len >= 1 && pos.checked_add(len) <= Some(all);
        if !fits(tile.x, tile.width, pw) || !fits(tile.y, tile.height, ph) {
            return Err(OpenError::Invalid);
        }
        if u64::from(tile.width) * u64::from(tile.height) > limits.max_image_pixels {
            return Err(OpenError::TooLarge(Limit::ImagePixels));
        }
        let transform = Affine::translate((-f64::from(tile.x), -f64::from(tile.y)))
            * Affine::scale(f64::from(scale))
            * page.initial_transform(true).to_kurbo();
        let settings = interpreter_settings();

        check_images(page, transform, &settings, limits)?;

        let (w, h) = (tile.width as u16, tile.height as u16);
        let mut ctx = RenderContext::new(w, h);
        hayro::render_into(
            page,
            &RenderCache::new(),
            &settings,
            &RenderSettings::default(),
            &mut ctx,
            transform,
        );
        ctx.flush();
        let mut pixmap = Pixmap::new(w, h);
        ctx.render_with(
            &mut pixmap,
            &mut Resources::default(),
            RasterizerSettings {
                target_init: TargetInit::Clear(WHITE),
                ..Default::default()
            },
        );
        Ok(RenderedPage {
            width: tile.width,
            height: tile.height,
            rgba: pixmap.data_as_u8_slice().to_vec(),
        })
    })
}

/// 画像の宣言の画素数を数えるだけの Device。
struct PixelCounter {
    max: u64,
    over: bool,
}

impl<'a> Device<'a> for PixelCounter {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_glyph_run(&mut self, _: &GlyphRun<'_, 'a>, _: DrawProps<'a>, _: &DrawMode) {}
    fn draw_image(&mut self, image: Image<'a, '_>, _: ImageDrawProps<'a>) {
        if u64::from(image.width()) * u64::from(image.height()) > self.max {
            self.over = true;
        }
    }
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

fn check_images(
    page: &Page<'_>,
    transform: Affine,
    settings: &InterpreterSettings,
    limits: &Limits,
) -> Result<(), OpenError> {
    let cache = InterpreterCache::new();
    let target = Rect::new(0.0, 0.0, f64::from(u16::MAX), f64::from(u16::MAX));
    let mut state = Context::new(transform, target, &cache, page.xref(), settings.clone());
    let mut counter = PixelCounter {
        max: limits.max_image_pixels,
        over: false,
    };
    interpret_page(page, &mut state, &mut counter);
    if counter.over {
        Err(OpenError::TooLarge(Limit::ImagePixels))
    } else {
        Ok(())
    }
}
