//! スライドの大きさの変更（ROADMAP UI-3c、D-164）。PowerPoint の「サイズに合わせて調整」と同じく、
//! 中身を同じ縮尺で縮めて（広げて）、新しいスライドの中央に置く。

use crate::model::{
    Emu, Geometry, Paragraph, PathCommand, Presentation, Rect, RunProps, Shape, ShapeKind, Table,
    TextBody,
};

/// スライドの1辺の下限と上限（ECMA-376 `ST_SlideSizeCoordinate`）。
const SIDE: std::ops::RangeInclusive<i64> = 914_400..=51_206_400;

pub(super) fn valid(size: (Emu, Emu)) -> bool {
    SIDE.contains(&size.0.0) && SIDE.contains(&size.1.0)
}

/// 1回の大きさの変更で、中身に掛ける縮尺と、中央に置くためのずれ。
/// 資料モデル（[`resize_slides`]）と保存（ppew-ooxml が元の XML に掛ける）で同じ計算を使う。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlideFit {
    pub size: (Emu, Emu),
    scale: f64,
    dx: i64,
    dy: i64,
}

impl SlideFit {
    pub fn new(old: (Emu, Emu), size: (Emu, Emu)) -> Self {
        let ratio = |new: Emu, old: Emu| new.0 as f64 / old.0 as f64;
        let scale = if old.0.0 > 0 && old.1.0 > 0 {
            ratio(size.0, old.0).min(ratio(size.1, old.1))
        } else {
            1.0
        };
        let mut fit = Self {
            size,
            scale,
            dx: 0,
            dy: 0,
        };
        fit.dx = (size.0.0 - fit.len(old.0.0)) / 2;
        fit.dy = (size.1.0 - fit.len(old.1.0)) / 2;
        fit
    }

    /// 長さ。
    pub fn len(&self, v: i64) -> i64 {
        (v as f64 * self.scale).round() as i64
    }

    /// 文字の大きさ（1/100 ポイント）。`ST_TextFontSize` の範囲に収める。
    pub fn font(&self, v: i64) -> i64 {
        if self.scale == 1.0 {
            v
        } else {
            self.len(v).clamp(100, 400_000)
        }
    }

    /// スライド直下の図形の枠。位置も大きさも無い枠（全部 0）はそのまま。
    pub fn frame(&self, r: Rect) -> Rect {
        if r == Rect::default() {
            return r;
        }
        let r = self.rect(r);
        Rect {
            x: Emu(r.x.0.saturating_add(self.dx)),
            y: Emu(r.y.0.saturating_add(self.dy)),
            ..r
        }
    }

    /// グループや SmartArt の中の枠（中の原点から測るので、ずれは足さない）。
    pub fn rect(&self, r: Rect) -> Rect {
        Rect {
            x: Emu(self.len(r.x.0)),
            y: Emu(self.len(r.y.0)),
            width: Emu(self.len(r.width.0)),
            height: Emu(self.len(r.height.0)),
        }
    }

    fn emu(&self, v: &mut Emu) {
        v.0 = self.len(v.0);
    }

    fn shape(&self, s: &mut Shape, top: bool) {
        let r = s.transform.rect;
        s.transform.rect = if top { self.frame(r) } else { self.rect(r) };
        match &mut s.kind {
            ShapeKind::Geometry(g) => self.geometry(g),
            ShapeKind::Table(t) => self.table(t),
            ShapeKind::Group {
                child_rect,
                children,
            } => {
                *child_rect = self.rect(*child_rect);
                children.iter_mut().for_each(|c| self.shape(c, false));
            }
            ShapeKind::Diagram { children } => {
                children.iter_mut().for_each(|c| self.shape(c, false));
            }
            ShapeKind::Picture(_) | ShapeKind::Chart(_) | ShapeKind::Unsupported { .. } => {}
        }
    }

    fn geometry(&self, g: &mut Geometry) {
        if let Some((w, h)) = &mut g.custom_size {
            self.emu(w);
            self.emu(h);
        }
        for c in &mut g.custom_path {
            match c {
                PathCommand::MoveTo(x, y) | PathCommand::LineTo(x, y) => {
                    [x, y].into_iter().for_each(|v| self.emu(v));
                }
                PathCommand::CubicTo(a, b, c, d, e, f) => {
                    [a, b, c, d, e, f].into_iter().for_each(|v| self.emu(v));
                }
                PathCommand::Close => {}
            }
        }
        if let Some(t) = &mut g.text {
            self.text(t);
        }
    }

    fn table(&self, t: &mut Table) {
        t.column_widths.iter_mut().for_each(|w| self.emu(w));
        for row in &mut t.rows {
            self.emu(&mut row.height);
            row.cells.iter_mut().for_each(|c| self.text(&mut c.text));
        }
    }

    fn text(&self, t: &mut TextBody) {
        t.paragraphs.iter_mut().for_each(|p| self.paragraph(p));
    }

    fn paragraph(&self, p: &mut Paragraph) {
        self.emu(&mut p.indent);
        self.emu(&mut p.margin_left);
        self.emu(&mut p.space_before);
        self.emu(&mut p.space_after);
        if let Some(v) = &mut p.line_spacing_points {
            self.emu(v);
        }
        let font = |r: &mut RunProps| {
            r.size = u32::try_from(self.font(i64::from(r.size))).unwrap_or(r.size);
        };
        p.runs.iter_mut().for_each(|r| font(&mut r.props));
        font(&mut p.end_props);
    }
}

/// スライドの大きさを `size` にし、スライドとレイアウトの中身を合わせる（ノートは変えない）。
pub fn resize_slides(pres: &mut Presentation, size: (Emu, Emu)) {
    let fit = SlideFit::new(pres.slide_size, size);
    let slides = pres.slides.iter_mut().flat_map(|s| &mut s.shapes);
    let layouts = pres.layouts.iter_mut().flat_map(|l| {
        let holders = l.placeholders.iter_mut().map(|p| &mut p.shape);
        l.decor.iter_mut().chain(holders)
    });
    slides.chain(layouts).for_each(|s| fit.shape(s, true));
    pres.prev_sizes.push(pres.slide_size);
    pres.slide_size = size;
}

/// 開いてから今までの大きさの変更（行った順）。
pub fn slide_fits(pres: &Presentation) -> Vec<SlideFit> {
    let sizes = pres.prev_sizes.iter().chain([&pres.slide_size]);
    let next = sizes.clone().skip(1);
    sizes
        .zip(next)
        .map(|(old, new)| SlideFit::new(*old, *new))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: (Emu, Emu) = (Emu(12_192_000), Emu(6_858_000));
    const OLD: (Emu, Emu) = (Emu(9_144_000), Emu(6_858_000));

    fn rect(x: i64, y: i64, width: i64, height: i64) -> Rect {
        Rect {
            x: Emu(x),
            y: Emu(y),
            width: Emu(width),
            height: Emu(height),
        }
    }

    #[test]
    fn slide_fit_scales_and_centres() {
        // 16:9 → 4:3 は 0.75 倍。余る縦は上下に半分ずつ
        let f = SlideFit::new(WIDE, OLD);
        assert_eq!(
            f.frame(rect(0, 0, 12_192_000, 6_858_000)),
            rect(0, 857_250, 9_144_000, 5_143_500)
        );
        assert_eq!(f.rect(rect(400, 800, 40, 4)), rect(300, 600, 30, 3));
        assert_eq!((f.font(4400), f.font(100)), (3300, 100));
        assert_eq!(f.frame(Rect::default()), Rect::default());
        // 横に広がるだけなら大きさは変えず、中央に寄せる
        let f = SlideFit::new(OLD, WIDE);
        assert_eq!(f.frame(rect(10, 20, 30, 40)), rect(1_524_010, 20, 30, 40));
        assert_eq!(f.font(50), 50);
        // 同じ形で大きくなれば広げる
        let f = SlideFit::new(
            (Emu(1_000_000), Emu(1_000_000)),
            (Emu(2_000_000), Emu(2_000_000)),
        );
        assert_eq!(f.frame(rect(1, 2, 3, 4)), rect(2, 4, 6, 8));
        // 元の大きさが壊れていれば縮尺は変えない
        let f = SlideFit::new((Emu(0), Emu(0)), OLD);
        assert_eq!(f.len(7), 7);
    }

    #[test]
    fn slide_size_limits() {
        let ok = |w, h| valid((Emu(w), Emu(h)));
        assert!(ok(914_400, 51_206_400));
        assert!(!ok(914_399, 51_206_400));
        assert!(!ok(914_400, 51_206_401));
    }
}
