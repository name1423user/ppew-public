//! 配置の計算: 資料モデルのスライドを描画命令の一覧（`DisplayList`）にする（M1-T03）。
//!
//! - 文字は parley で配置し、グリフの位置をそのまま `DisplayItem::Glyphs` に焼き込む（AS-004）。
//! - 継承は資料モデルが解決済み。ここでは解決し直さない。
//! - 長さの変換（EMU → ポイント）は `pt` の1か所だけで行う。
//! - `PushTransform` は今の変換に掛け合わせる（入れ子）。`Pop` で1つ戻す。
//!   図形は自分の左上を原点にした座標で描く。

pub mod animation;
pub mod bundled;
mod caret;
mod fonts;
mod geometry;
mod highlight;
mod table;
pub(crate) mod text;

use std::collections::HashMap;
use std::sync::Arc;

pub use caret::{TextBoxLayout, TextRect, invert, layout_text_box, transform_point};
pub use fonts::{BUNDLED_FAMILY, FontSystem, same_families, same_metrics, similar_families};
pub use geometry::text_rect;
pub(crate) use highlight::link_areas;
pub use highlight::{HIGHLIGHT_CURRENT, HIGHLIGHT_OTHER, highlight_hits};
pub use table::{table_cell_at, table_cell_rect, table_text};

use crate::display_list::{
    Affine, Blob, DisplayItem, DisplayList, FontData, FontId, ImageId, Paint, Path, PathEl, Point,
    Size,
};
use crate::model::{self, Color, Dash, Emu, Fill, Line, Shadow, Shape, ShapeKind, Transform};

/// parley に渡す文字の色（`Brush` は `Default` が要るので包む）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    pub color: Color,
    /// 上付き・下付きで基線から上げる量（ポイント。負は下げる）。
    pub raise: f32,
}

impl Default for Ink {
    fn default() -> Self {
        Ink {
            color: Color::BLACK,
            raise: 0.0,
        }
    }
}

/// EMU → ポイント。描画側の長さの変換はここだけ。
pub(crate) fn pt(e: Emu) -> f32 {
    e.to_points()
}

/// 枠だけ描くとき（グラフ・未対応の物）の色。
const PLACEHOLDER: Color = Color::rgb(160, 160, 160);

/// 動画・音声の文言。再生できない（UI が再生側で使う）・外部は再生しない（AC-045、描画で使う）。
pub const MEDIA_UNPLAYABLE_VIDEO: &str = "この動画は再生できません";
pub const MEDIA_UNPLAYABLE_AUDIO: &str = "この音声は再生できません";
pub const MEDIA_EXTERNAL_VIDEO: &str = "外部の動画は再生しません";
pub const MEDIA_EXTERNAL_AUDIO: &str = "外部の音声は再生しません";

/// 読めない・まだ描けない種類のグラフに出す文言（SPEC 5章のエラー表）。
pub const UNSUPPORTED_CHART: &str = "このグラフの種類はまだ表示できません";

/// 1枚のスライドを描画命令の一覧にする。`slide_size` は `Presentation::slide_size`。
/// 代わりに使ったフォントは `fonts.substitutions()` に溜まる。
pub fn layout_slide(
    slide: &model::Slide,
    slide_size: (Emu, Emu),
    fonts: &mut FontSystem,
) -> DisplayList {
    let size = Size {
        width: pt(slide_size.0),
        height: pt(slide_size.1),
    };
    let mut b = Builder::new(size);
    if let Some(bg) = &slide.background {
        b.fill(geometry::rect(size.width, size.height), bg, size);
    }
    for shape in &slide.shapes {
        b.shape(shape, fonts);
    }
    b.list
}

/// `layout_slide` と同じだが、文字のある図形は図形の枠で切る（表のセル用。枠からはみ出した字が
/// 隣や上のセルに重ならない）。回転・グループは考えない。
pub fn layout_slide_clipped(
    slide: &model::Slide,
    slide_size: (Emu, Emu),
    fonts: &mut FontSystem,
) -> DisplayList {
    let size = Size {
        width: pt(slide_size.0),
        height: pt(slide_size.1),
    };
    let mut b = Builder::new(size);
    for shape in &slide.shapes {
        let text = matches!(&shape.kind, model::ShapeKind::Geometry(g) if g.text.is_some());
        if text {
            let r = shape.transform.rect;
            let (x, y) = (pt(r.x), pt(r.y));
            let (x1, y1) = (x + pt(r.width), y + pt(r.height));
            let at = |x, y| Point { x, y };
            b.push(DisplayItem::PushClip(Path(vec![
                PathEl::MoveTo(at(x, y)),
                PathEl::LineTo(at(x1, y)),
                PathEl::LineTo(at(x1, y1)),
                PathEl::LineTo(at(x, y1)),
                PathEl::Close,
            ])));
        }
        b.shape(shape, fonts);
        if text {
            b.push(DisplayItem::Pop);
        }
    }
    b.list
}

pub(crate) struct Builder {
    pub(crate) list: DisplayList,
    font_ids: HashMap<(u64, u32), FontId>,
    image_ids: HashMap<usize, ImageId>,
    /// 外側のグループの拡大率（横・縦）。線の太さと影はこれで割り、拡大させない。
    // shortcut: 縦横比の違うグループの線は平均の太さ。グループの中の文字の大きさはまだ拡大される。
    scale: (f32, f32),
}

impl Builder {
    pub(crate) fn new(size: Size) -> Self {
        Self {
            list: DisplayList {
                size,
                ..DisplayList::default()
            },
            font_ids: HashMap::new(),
            image_ids: HashMap::new(),
            scale: (1.0, 1.0),
        }
    }

    pub(crate) fn push(&mut self, item: DisplayItem) {
        self.list.items.push(item);
    }

    pub(crate) fn font(&mut self, data: Blob<u8>, index: u32) -> FontId {
        let key = (data.id(), index);
        let fonts = &mut self.list.fonts;
        *self.font_ids.entry(key).or_insert_with(|| {
            fonts.push(FontData { data, index });
            FontId(fonts.len() as u32 - 1)
        })
    }

    fn image(&mut self, data: &Arc<[u8]>) -> ImageId {
        let key = Arc::as_ptr(data) as *const u8 as usize;
        let images = &mut self.list.images;
        *self.image_ids.entry(key).or_insert_with(|| {
            images.push(data.clone());
            ImageId(images.len() as u32 - 1)
        })
    }

    /// 塗る。画像の塗りは形で切り抜いて `size` いっぱいに描く。
    fn fill(&mut self, path: Path, fill: &Fill, size: Size) {
        match fill {
            Fill::Solid(c) => self.push(DisplayItem::Fill {
                path,
                paint: Paint::Solid(*c),
            }),
            Fill::LinearGradient { stops, angle } => {
                let paint = geometry::linear_gradient(stops, *angle, size);
                self.push(DisplayItem::Fill { path, paint });
            }
            Fill::Image(img) => {
                let image = self.image(&img.data);
                self.push(DisplayItem::PushClip(path));
                self.push(DisplayItem::Image {
                    image,
                    origin: Point::default(),
                    size,
                });
                self.push(DisplayItem::Pop);
            }
        }
    }

    /// グループの中の座標で、画面上 `v` ポイントになる太さ。
    fn unscaled(&self, v: f32) -> f32 {
        let k = (self.scale.0 * self.scale.1).abs().sqrt();
        if k.is_normal() { v / k } else { v }
    }

    /// 資料の線（線種つき）。
    fn line(&mut self, path: Path, line: &Line) {
        let width = self.unscaled(pt(line.width));
        // 長さは線の太さの倍数（OOXML の線種の決め方）。細い線でも間が見えるよう 0.75pt を下限にする
        let unit: &[f32] = match line.dash {
            Dash::Solid => return self.stroke(path, line.color, width),
            Dash::Dot => &[1.0, 3.0],
            Dash::Dash => &[4.0, 3.0],
            Dash::DashDot => &[4.0, 3.0, 1.0, 3.0],
            Dash::LongDash => &[8.0, 3.0],
        };
        self.push(DisplayItem::DashedStroke {
            path,
            paint: Paint::Solid(line.color),
            width,
            dash: unit
                .iter()
                .map(|u| u * width.max(self.unscaled(0.75)))
                .collect(),
        });
    }

    fn stroke(&mut self, path: Path, color: Color, width: f32) {
        self.push(DisplayItem::Stroke {
            path,
            paint: Paint::Solid(color),
            width,
        });
    }

    /// 外側の影。形を影の色で、ずらした位置に描く（`fill` が偽なら線だけ）。
    /// shortcut: 描画命令にぼかしが無いので、ぼかしは半透明の縁取り1本で近似する。描画命令にぼかしが入ったら差し替える。
    fn shadow(&mut self, shadow: &Shadow, t: &Transform, path: Path, fill: bool, line_width: f32) {
        let by = |v: f32, s: f32| if s.is_normal() { v / s } else { v };
        let at = mul(
            Affine::translate(
                by(pt(shadow.offset_x), self.scale.0),
                by(pt(shadow.offset_y), self.scale.1),
            ),
            shape_affine(t, true),
        );
        self.push(DisplayItem::PushTransform(at));
        let blur = self.unscaled(pt(shadow.blur));
        if blur > 0.0 {
            let soft = Color {
                a: shadow.color.a / 2,
                ..shadow.color
            };
            self.stroke(path.clone(), soft, blur.max(line_width));
        }
        if fill {
            self.push(DisplayItem::Fill {
                path,
                paint: Paint::Solid(shadow.color),
            });
        } else {
            self.stroke(path, shadow.color, line_width);
        }
        self.push(DisplayItem::Pop);
    }

    /// 枠と、その中央に文言（未対応のグラフなど）。
    fn placeholder_frame(&mut self, fonts: &mut FontSystem, size: Size, message: Option<&str>) {
        self.stroke(geometry::rect(size.width, size.height), PLACEHOLDER, 1.0);
        if let Some(message) = message {
            self.centered_text(fonts, size, message, PLACEHOLDER);
        }
    }

    fn centered_text(&mut self, fonts: &mut FontSystem, size: Size, message: &str, color: Color) {
        let props = model::RunProps {
            size: 1200,
            color,
            ..model::RunProps::default()
        };
        let body = model::TextBody {
            insets: [Emu(91_440), Emu(45_720), Emu(91_440), Emu(45_720)],
            anchor: model::VerticalAnchor::Middle,
            wrap: true,
            paragraphs: vec![model::Paragraph {
                align: model::Align::Center,
                line_spacing: 1.0,
                runs: vec![model::Run {
                    text: message.to_string(),
                    props: props.clone(),
                }],
                end_props: props,
                ..model::Paragraph::default()
            }],
            ..model::TextBody::default()
        };
        text::layout_text(self, fonts, &body, size);
    }

    fn shape(&mut self, shape: &Shape, fonts: &mut FontSystem) {
        let t = &shape.transform;
        let size = Size {
            width: pt(t.rect.width),
            height: pt(t.rect.height),
        };
        match &shape.kind {
            ShapeKind::Geometry(g) => {
                let path = geometry::shape_path(g, size);
                let is_line = geometry::is_line(g);
                let filled = g.fill.is_some() && !is_line;
                // 影は自分で図形の変換を積むので、図形の変換より先に出す。
                if let (Some(sh), true) = (&g.shadow, filled || g.line.is_some()) {
                    let w = g.line.as_ref().map_or(0.0, |l| self.unscaled(pt(l.width)));
                    // 影の濃さは形の濃さに合わせる（半透明の形の下で影が透けて灰色に見えない）。
                    let alpha = match (&g.fill, &g.line) {
                        (Some(Fill::Solid(c)), _) if filled => c.a,
                        (Some(Fill::LinearGradient { stops, .. }), _) if filled => {
                            stops.iter().map(|(_, c)| c.a).max().unwrap_or(255)
                        }
                        (_, Some(l)) if !filled => l.color.a,
                        _ => 255,
                    };
                    let mut sh = *sh;
                    sh.color.a = (u16::from(sh.color.a) * u16::from(alpha) / 255) as u8;
                    self.shadow(&sh, t, path.clone(), filled, w);
                }
                self.push(DisplayItem::PushTransform(shape_affine(t, true)));
                if let (Some(fill), false) = (&g.fill, is_line) {
                    self.fill(path.clone(), fill, size);
                }
                if let Some(line) = &g.line {
                    let width = self.unscaled(pt(line.width));
                    let heads = if is_line {
                        geometry::arrow_heads(g, &path, width)
                    } else {
                        Vec::new()
                    };
                    self.line(path, line);
                    for (head, open) in heads {
                        if open {
                            self.stroke(head, line.color, width);
                        } else {
                            self.push(DisplayItem::Fill {
                                path: head,
                                paint: Paint::Solid(line.color),
                            });
                        }
                    }
                }
                self.push(DisplayItem::Pop);
                if let Some(body) = &g.text {
                    // 文字は反転しない。上下反転は180度回転として扱う（PowerPoint と同じ見え方）。
                    let (at, inner) = geometry::text_rect(g, size);
                    let base = shape_affine(t, false);
                    self.push(DisplayItem::PushTransform(mul(
                        base,
                        Affine::translate(at.x, at.y),
                    )));
                    text::layout_text(self, fonts, body, inner);
                    self.push(DisplayItem::Pop);
                }
            }
            ShapeKind::Picture(p) => {
                if let Some(sh) = &p.shadow {
                    self.shadow(sh, t, geometry::rect(size.width, size.height), true, 0.0);
                }
                self.push(DisplayItem::PushTransform(shape_affine(t, true)));
                let image = self.image(p.shown.as_ref().unwrap_or(&p.image.data));
                let [l, top, r, btm] = p.crop.map(|v| v as f32 / 100_000.0);
                let full = Size {
                    width: size.width / (1.0 - l - r).max(0.001),
                    height: size.height / (1.0 - top - btm).max(0.001),
                };
                let cropped = p.crop != [0; 4];
                if cropped {
                    self.push(DisplayItem::PushClip(geometry::rect(
                        size.width,
                        size.height,
                    )));
                }
                if !p.image.data.is_empty() {
                    self.push(DisplayItem::Image {
                        image,
                        origin: Point {
                            x: -l * full.width,
                            y: -top * full.height,
                        },
                        size: full,
                    });
                }
                if cropped {
                    self.push(DisplayItem::Pop);
                }
                if let Some(line) = &p.line {
                    self.line(geometry::rect(size.width, size.height), line);
                }
                if let Some(m) = &p.media {
                    self.media_overlay(fonts, m, !p.image.data.is_empty(), size);
                }
                self.push(DisplayItem::Pop);
            }
            ShapeKind::Table(table) => {
                self.push(DisplayItem::PushTransform(shape_affine(t, false)));
                self.table(table, fonts);
                self.push(DisplayItem::Pop);
            }
            ShapeKind::Group {
                child_rect,
                children,
            } => {
                self.push(DisplayItem::PushTransform(group_affine(t, child_rect)));
                let outer = self.scale;
                let k = |now: Emu, was: Emu| {
                    if now.0 == 0 || was.0 == 0 {
                        1.0
                    } else {
                        now.0 as f32 / was.0 as f32
                    }
                };
                self.scale.0 *= k(t.rect.width, child_rect.width);
                self.scale.1 *= k(t.rect.height, child_rect.height);
                for child in children {
                    self.shape(child, fonts);
                }
                self.scale = outer;
                self.push(DisplayItem::Pop);
            }
            ShapeKind::Unsupported {
                fallback: Some(img),
            } => {
                self.push(DisplayItem::PushTransform(shape_affine(t, true)));
                let image = self.image(&img.data);
                self.push(DisplayItem::Image {
                    image,
                    origin: Point::default(),
                    size,
                });
                self.push(DisplayItem::Pop);
            }
            ShapeKind::Chart(c) => {
                self.push(DisplayItem::PushTransform(shape_affine(t, false)));
                let drawn = c
                    .chart
                    .as_ref()
                    .is_some_and(|c| crate::chart::layout_chart(self, fonts, c, size));
                if !drawn {
                    self.placeholder_frame(fonts, size, Some(UNSUPPORTED_CHART));
                }
                self.push(DisplayItem::Pop);
            }
            ShapeKind::Unsupported { fallback: None } => {
                self.push(DisplayItem::PushTransform(shape_affine(t, true)));
                self.placeholder_frame(fonts, size, None);
                self.push(DisplayItem::Pop);
            }
            ShapeKind::Diagram { children } => {
                self.push(DisplayItem::PushTransform(shape_affine(t, true)));
                for child in children {
                    self.shape(child, fonts);
                }
                self.push(DisplayItem::Pop);
            }
        }
    }

    /// 動画・音声の枠の上の印。色は固定（暗い半透明の地に白）で、背景やテーマに左右されない。
    fn media_overlay(
        &mut self,
        fonts: &mut FontSystem,
        m: &model::Media,
        has_image: bool,
        size: Size,
    ) {
        let ink = Color::rgb(255, 255, 255);
        let back = Color {
            a: 160,
            ..Color::rgb(0, 0, 0)
        };
        let p = |x, y| Point { x, y };
        let (cx, cy) = (size.width / 2.0, size.height / 2.0);
        let r = (size.width.min(size.height) * 0.2).clamp(8.0, 40.0);
        let k = r * 0.5523;
        match m.kind {
            model::MediaKind::Video => {
                let circle = Path(vec![
                    PathEl::MoveTo(p(cx + r, cy)),
                    PathEl::CubicTo(p(cx + r, cy + k), p(cx + k, cy + r), p(cx, cy + r)),
                    PathEl::CubicTo(p(cx - k, cy + r), p(cx - r, cy + k), p(cx - r, cy)),
                    PathEl::CubicTo(p(cx - r, cy - k), p(cx - k, cy - r), p(cx, cy - r)),
                    PathEl::CubicTo(p(cx + k, cy - r), p(cx + r, cy - k), p(cx + r, cy)),
                    PathEl::Close,
                ]);
                self.fill_solid(circle, back);
                let tri = Path(vec![
                    PathEl::MoveTo(p(cx - r * 0.3, cy - r * 0.5)),
                    PathEl::LineTo(p(cx + r * 0.55, cy)),
                    PathEl::LineTo(p(cx - r * 0.3, cy + r * 0.5)),
                    PathEl::Close,
                ]);
                self.fill_solid(tri, ink);
            }
            _ => {
                self.stroke(geometry::rect(size.width, size.height), PLACEHOLDER, 1.0);
                // 画像が無い音声は、スピーカー（本体と音の線）を図形で描く。
                if !has_image {
                    let body = Path(vec![
                        PathEl::MoveTo(p(cx - r, cy - r * 0.3)),
                        PathEl::LineTo(p(cx - r * 0.4, cy - r * 0.3)),
                        PathEl::LineTo(p(cx + r * 0.1, cy - r * 0.8)),
                        PathEl::LineTo(p(cx + r * 0.1, cy + r * 0.8)),
                        PathEl::LineTo(p(cx - r * 0.4, cy + r * 0.3)),
                        PathEl::LineTo(p(cx - r, cy + r * 0.3)),
                        PathEl::Close,
                    ]);
                    self.fill_solid(body, PLACEHOLDER);
                    let wave = Path(vec![
                        PathEl::MoveTo(p(cx + r * 0.4, cy - r * 0.4)),
                        PathEl::QuadTo(p(cx + r * 0.8, cy), p(cx + r * 0.4, cy + r * 0.4)),
                    ]);
                    self.stroke(wave, PLACEHOLDER, 2.0);
                }
            }
        }
        if m.external {
            let text = match m.kind {
                model::MediaKind::Video => MEDIA_EXTERNAL_VIDEO,
                _ => MEDIA_EXTERNAL_AUDIO,
            };
            let band = 24.0_f32.min(size.height);
            let strip = Size {
                width: size.width,
                height: band,
            };
            self.push(DisplayItem::PushTransform(Affine::translate(
                0.0,
                size.height - band,
            )));
            self.fill_solid(geometry::rect(strip.width, band), back);
            self.centered_text(fonts, strip, text, ink);
            self.push(DisplayItem::Pop);
        }
    }

    fn fill_solid(&mut self, path: Path, color: Color) {
        self.push(DisplayItem::Fill {
            path,
            paint: Paint::Solid(color),
        });
    }

    fn table(&mut self, table: &model::Table, fonts: &mut FontSystem) {
        let col_x: Vec<f32> = prefix_sums(table.column_widths.iter().map(|w| pt(*w)));
        let row_y: Vec<f32> = prefix_sums(table.rows.iter().map(|r| pt(r.height)));
        let edge = |v: &[f32], i: usize| v.get(i).or(v.last()).copied().unwrap_or(0.0);
        for (ri, row) in table.rows.iter().enumerate() {
            // 結合の後ろのセル（hMerge）も列を1つずつ占めるので、列は常に1つ進める。
            for (ci, cell) in row.cells.iter().enumerate() {
                let span = cell.grid_span.max(1) as usize;
                let rspan = cell.row_span.max(1) as usize;
                let (x0, x1) = (edge(&col_x, ci), edge(&col_x, ci + span));
                let (y0, y1) = (edge(&row_y, ri), edge(&row_y, ri + rspan));
                if cell.merged {
                    continue;
                }
                let size = Size {
                    width: x1 - x0,
                    height: y1 - y0,
                };
                self.push(DisplayItem::PushTransform(Affine::translate(x0, y0)));
                let r = geometry::rect(size.width, size.height);
                let styled = table::style_fill(table, ri, ci).map(Fill::Solid);
                if let Some(fill) = cell.fill.as_ref().or(styled.as_ref()) {
                    self.fill(r.clone(), fill, size);
                }
                // 罫線（左・上・右・下）を辺ごとに引く
                let (w, h) = (size.width, size.height);
                let sides = [
                    ((0.0, 0.0), (0.0, h)),
                    ((0.0, 0.0), (w, 0.0)),
                    ((w, 0.0), (w, h)),
                    ((0.0, h), (w, h)),
                ];
                // 表の外周の辺か（左・上・右・下）
                let outer = [
                    ci == 0,
                    ri == 0,
                    ci + span >= table.column_widths.len(),
                    ri + rspan >= table.rows.len(),
                ];
                for ((line, (a, b)), outer) in cell.borders.iter().zip(sides).zip(outer) {
                    // 様式のある表の指定の無い辺は白い線。本文が透明な様式は外枠だけテーマの色。
                    let white = table.style.filter(|s| s.base.a > 0 || outer).map(|s| Line {
                        dash: Default::default(),
                        color: if s.base.a > 0 {
                            Color::rgb(255, 255, 255)
                        } else {
                            s.accent
                        },
                        width: Emu(12_700),
                    });
                    if let Some(line) = line.as_ref().or(white.as_ref()) {
                        let path = Path(vec![
                            PathEl::MoveTo(Point { x: a.0, y: a.1 }),
                            PathEl::LineTo(Point { x: b.0, y: b.1 }),
                        ]);
                        self.line(path, line);
                    }
                }
                if let Some(body) = table::table_text(table, ri, ci) {
                    text::layout_text(self, fonts, &body, size);
                }
                self.push(DisplayItem::Pop);
            }
        }
    }
}

/// 先頭の 0 を含む累積和（列・行の境界の位置）。
fn prefix_sums(it: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut acc = 0.0;
    std::iter::once(0.0)
        .chain(it.map(|v| {
            acc += v;
            acc
        }))
        .collect()
}

/// `a` の後に `b` を掛ける（先に `b` を適用する）。
pub fn mul(a: Affine, b: Affine) -> Affine {
    let [a0, a1, a2, a3, a4, a5] = a.0;
    let [b0, b1, b2, b3, b4, b5] = b.0;
    Affine([
        a0 * b0 + a2 * b1,
        a1 * b0 + a3 * b1,
        a0 * b2 + a2 * b3,
        a1 * b2 + a3 * b3,
        a0 * b4 + a2 * b5 + a4,
        a1 * b4 + a3 * b5 + a5,
    ])
}

/// グループの中の座標（子の座標系）→ 親の座標。
pub(crate) fn group_affine(t: &Transform, child_rect: &model::Rect) -> Affine {
    let sx = if child_rect.width.0 == 0 {
        1.0
    } else {
        t.rect.width.0 as f32 / child_rect.width.0 as f32
    };
    let sy = if child_rect.height.0 == 0 {
        1.0
    } else {
        t.rect.height.0 as f32 / child_rect.height.0 as f32
    };
    let to_child = mul(
        Affine([sx, 0.0, 0.0, sy, 0.0, 0.0]),
        Affine::translate(-pt(child_rect.x), -pt(child_rect.y)),
    );
    mul(shape_affine(t, true), to_child)
}

/// 図形の左上を原点にした座標 → 親の座標。中心で回転・反転する。
/// `with_flip` が偽なら反転を使わず、上下反転を180度回転にする（文字用）。
pub fn shape_affine(t: &Transform, with_flip: bool) -> Affine {
    let (x, y) = (pt(t.rect.x), pt(t.rect.y));
    let (w, h) = (pt(t.rect.width), pt(t.rect.height));
    let mut deg = t.rotation as f32 / 60_000.0;
    let (fx, fy) = if with_flip {
        (
            if t.flip_h { -1.0 } else { 1.0 },
            if t.flip_v { -1.0 } else { 1.0 },
        )
    } else {
        if t.flip_v {
            deg += 180.0;
        }
        (1.0, 1.0)
    };
    let (s, c) = deg.to_radians().sin_cos();
    let center = Affine::translate(x + w / 2.0, y + h / 2.0);
    let rot = Affine([c, s, -s, c, 0.0, 0.0]);
    let flip = Affine([fx, 0.0, 0.0, fy, 0.0, 0.0]);
    mul(
        mul(center, rot),
        mul(flip, Affine::translate(-w / 2.0, -h / 2.0)),
    )
}
