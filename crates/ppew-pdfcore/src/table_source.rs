//! PDF のページの一部を表にする。文字の位置と罫線を集めて [`ppew_core::table_grid`] に渡す（D-214）。

use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{Affine, BezPath, PathEl, Point, Rect};
use hayro_interpret::font::GlyphRun;
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, SoftMask, TransformExt, interpret_page,
};
use ppew_core::table_grid::{Glyph, Grid, Rule, build, image_rules};

use crate::load::{Limits, OpenError, guard};
use crate::render::{interpreter_settings, render_page};
use crate::text_edit::page_text_blocks_with_invisible;

/// 1ページで集める線の上限。超えた分は見ない（表の境目が足りなくなるだけ）。
const MAX_RULES: usize = 50_000;
/// 塗った形を線とみなす太さの上限（pt）。
const MAX_LINE: f64 = 3.0;
/// 範囲の外でも罫線を拾う幅（pt）。
const PAD: f32 = 4.0;

struct Lines {
    rules: Vec<Rule>,
}

impl Lines {
    fn segment(&mut self, a: Point, b: Point) {
        let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
        let horizontal = dy <= 0.5;
        if self.rules.len() >= MAX_RULES || !(horizontal || dx <= 0.5) || dx.max(dy) < 3.0 {
            return;
        }
        let (at, p, q) = if horizontal {
            (a.y, a.x, b.x)
        } else {
            (a.x, a.y, b.y)
        };
        self.rules.push(Rule {
            horizontal,
            at: at as f32,
            from: p.min(q) as f32,
            to: p.max(q) as f32,
        });
    }

    /// 塗った形は、細い帯だけを中心の線にする。面（影・網かけ）の端は罫線ではない。
    fn filled(&mut self, path: &BezPath, t: Affine) {
        let mut area: Option<Rect> = None;
        let mut flush = |area: &mut Option<Rect>| {
            let Some(r) = area.take() else {
                return;
            };
            let c = r.center();
            if r.width().min(r.height()) > MAX_LINE {
            } else if r.width() >= r.height() {
                self.segment(Point::new(r.x0, c.y), Point::new(r.x1, c.y));
            } else {
                self.segment(Point::new(c.x, r.y0), Point::new(c.x, r.y1));
            }
        };
        for el in path.elements() {
            let p = match *el {
                PathEl::MoveTo(p) => {
                    flush(&mut area);
                    p
                }
                PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => p,
                PathEl::ClosePath => continue,
            };
            let p = t * p;
            area = Some(area.map_or(Rect::from_points(p, p), |r| r.union_pt(p)));
        }
        flush(&mut area);
    }

    fn path(&mut self, path: &BezPath, t: Affine) {
        let (mut start, mut last) = (Point::ZERO, Point::ZERO);
        for el in path.elements() {
            match *el {
                PathEl::MoveTo(p) => (start, last) = (t * p, t * p),
                PathEl::LineTo(p) => {
                    self.segment(last, t * p);
                    last = t * p;
                }
                PathEl::ClosePath => {
                    self.segment(last, start);
                    last = start;
                }
                PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => last = t * p,
            }
        }
    }
}

impl<'a> Device<'a> for Lines {
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        match mode {
            DrawMode::Invisible => {}
            DrawMode::Fill(_) => self.filled(path, props.transform),
            _ => self.path(path, props.transform),
        }
    }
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
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

fn page_rules(pdf: &Pdf, index: usize) -> Result<Vec<Rule>, OpenError> {
    guard(|| {
        let page = pdf.pages().get(index).ok_or(OpenError::Invalid)?;
        let cache = InterpreterCache::new();
        let target = Rect::new(0.0, 0.0, f64::from(u16::MAX), f64::from(u16::MAX));
        let mut ctx = Context::new(
            page.initial_transform(true).to_kurbo(),
            target,
            &cache,
            page.xref(),
            interpreter_settings(),
        );
        let mut lines = Lines { rules: Vec::new() };
        interpret_page(page, &mut ctx, &mut lines);
        Ok(lines.rules)
    })
}

/// ページを描いた絵の長い黒の線。座標は pt。
fn picture_rules(pdf: &Pdf, index: usize, limits: &Limits) -> Result<Vec<Rule>, OpenError> {
    const SCALE: f32 = 2.0;
    let page = render_page(pdf, index, SCALE, limits)?;
    let (w, h) = (page.width as usize, page.height as usize);
    let gray: Vec<u8> = page
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| ((u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2])) / 3) as u8)
        .collect();
    Ok(image_rules(w, h, &gray, w / 12)
        .into_iter()
        .take(MAX_RULES)
        .map(|r| Rule {
            at: r.at / SCALE,
            from: r.from / SCALE,
            to: r.to / SCALE,
            ..r
        })
        .collect())
}

/// `index` ページの `area`（左上が原点・pt、`[x0, y0, x1, y1]`）を表にする。表にならなければ `None`。
pub fn table_in_area(
    pdf: &Pdf,
    index: usize,
    area: [f32; 4],
    limits: &Limits,
) -> Result<Option<Grid>, OpenError> {
    let [x0, y0, x1, y1] = area;
    let mut rules = page_rules(pdf, index)?;
    // 線を1本も描いていないページはスキャンかもしれないので、描いた絵から罫線を拾う。
    let scanned = rules.is_empty();
    if scanned {
        rules = picture_rules(pdf, index, limits)?;
    }
    let mut glyphs = Vec::new();
    for l in page_text_blocks_with_invisible(pdf, index, limits)?
        .into_iter()
        .flat_map(|b| b.lines)
        // shortcut: 横倒しの行は行の座標が違うので表にしない。要るときは表の範囲と罫線も向きを戻す。
        .filter(|l| l.turn == 0)
    {
        let size = l.font_size as f32;
        let y = l.baseline as f32 - 0.35 * size;
        if y < y0 || y > y1 {
            continue;
        }
        // 位置の分からない行（回転・縦書き）は `cells` が空なので入らない。
        let mut space = false;
        for (ch, &(a, b)) in l.text.chars().zip(&l.cells) {
            let (a, b) = (a as f32, b as f32);
            if (x0..=x1).contains(&((a + b) / 2.0)) {
                glyphs.push(Glyph {
                    ch,
                    x0: a,
                    // 1回の描画で離れた字が続くと、前の字の幅が次の字まで伸びる。
                    x1: b.min(a + 1.1 * size),
                    y,
                    size,
                    // 文字認識の層は、離れたマスが空白1つでつながることがある。
                    starts: scanned && space,
                });
            }
            space = ch.is_whitespace();
        }
    }
    // 範囲に切り詰める。範囲の外の線は捨てる。
    let rules: Vec<Rule> = rules
        .into_iter()
        .filter_map(|r| {
            let (lo, hi, a, b) = if r.horizontal {
                (y0, y1, x0, x1)
            } else {
                (x0, x1, y0, y1)
            };
            // 外枠は字より少し外にある。
            let (from, to) = (r.from.max(a - PAD), r.to.min(b + PAD));
            ((lo - PAD..=hi + PAD).contains(&r.at) && from < to).then_some(Rule { from, to, ..r })
        })
        .collect();
    Ok(build(&glyphs, &rules).map(|mut g| {
        if scanned {
            g.mark_odd_numbers();
        }
        g
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hayro::kurbo::Shape;

    #[test]
    fn table_source_takes_only_thin_fills_as_lines() {
        let mut lines = Lines { rules: Vec::new() };
        // 影や網かけの面は線にしない。
        lines.filled(
            &Rect::new(10.0, 10.0, 200.0, 40.0).to_path(0.1),
            Affine::IDENTITY,
        );
        assert!(lines.rules.is_empty());
        // 細い帯は中心の1本。
        lines.filled(
            &Rect::new(10.0, 50.0, 200.0, 51.0).to_path(0.1),
            Affine::IDENTITY,
        );
        assert_eq!(
            lines.rules,
            [Rule {
                horizontal: true,
                at: 50.5,
                from: 10.0,
                to: 200.0
            }]
        );
    }
}
