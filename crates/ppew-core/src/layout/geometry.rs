//! プリセット形状・自由形状をパスにする。座標は図形の左上を原点にしたポイント。

use crate::display_list::{Paint, Path, PathEl, Point, Size};
use crate::model::{Color, Geometry, PathCommand};

use super::pt;

/// 円弧をベジェで近似するときの係数（4分の1円）。
const KAPPA: f32 = 0.552_284_8;

fn p(x: f32, y: f32) -> Point {
    Point { x, y }
}

pub(crate) fn rect(w: f32, h: f32) -> Path {
    Path(vec![
        PathEl::MoveTo(p(0.0, 0.0)),
        PathEl::LineTo(p(w, 0.0)),
        PathEl::LineTo(p(w, h)),
        PathEl::LineTo(p(0.0, h)),
        PathEl::Close,
    ])
}

/// 線だけの形（塗らない）。
pub(crate) fn is_line(g: &Geometry) -> bool {
    matches!(
        g.preset.as_deref(),
        Some(
            "line"
                | "straightConnector1"
                | "lineInv"
                | "bentConnector2"
                | "bentConnector3"
                | "bentConnector4"
                | "bentConnector5"
                | "curvedConnector2"
                | "curvedConnector3"
                | "curvedConnector4"
                | "curvedConnector5"
        )
    )
}

fn adjust(g: &Geometry, name: &str, default: i64) -> f32 {
    g.adjust
        .iter()
        .find(|(n, _)| n == name)
        .map_or(default, |(_, v)| *v) as f32
        / 100_000.0
}

/// 頂点を結んだ閉じた多角形。
fn polygon(pts: &[(f32, f32)]) -> Path {
    let mut els: Vec<PathEl> = pts
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            if i == 0 {
                PathEl::MoveTo(p(x, y))
            } else {
                PathEl::LineTo(p(x, y))
            }
        })
        .collect();
    els.push(PathEl::Close);
    Path(els)
}

/// 右向きの矢印の頂点（長さ `len`・太さ `th`）。軸の太さは `th * a1`、先の長さは `min * a2`。
fn right_arrow(len: f32, th: f32, a1: f32, a2: f32) -> Vec<(f32, f32)> {
    let half = th * a1.clamp(0.0, 1.0) / 2.0;
    let head = (len - len.min(th) * a2).max(0.0);
    let (c, t, b) = (th / 2.0, th / 2.0 - half, th / 2.0 + half);
    vec![
        (0.0, t),
        (head, t),
        (head, 0.0),
        (len, c),
        (head, th),
        (head, b),
        (0.0, b),
    ]
}

/// 枠に内接する星（`n` 個の先、内側の半径の比 `inner`）。上の頂点から時計回り。
fn star(w: f32, h: f32, n: usize, inner: f32) -> Path {
    let (cx, cy) = (w / 2.0, h / 2.0);
    let pts: Vec<(f32, f32)> = (0..n * 2)
        .map(|i| {
            let a = std::f32::consts::PI * i as f32 / n as f32 - std::f32::consts::FRAC_PI_2;
            let r = if i % 2 == 0 { 1.0 } else { inner };
            (cx + cx * r * a.cos(), cy + cy * r * a.sin())
        })
        .collect();
    polygon(&pts)
}

pub(crate) fn shape_path(g: &Geometry, size: Size) -> Path {
    let (w, h) = (size.width, size.height);
    let ss = w.min(h);
    let a = |name: &str, default: i64| adjust(g, name, default);
    match g.preset.as_deref() {
        None => custom(&g.custom_path),
        Some("rect" | "flowChartProcess") => rect(w, h),
        Some("roundRect") => round_rect(w, h, ss * a("adj", 16_667)),
        Some("flowChartAlternateProcess") => round_rect(w, h, ss / 6.0),
        Some("flowChartTerminator") => round_rect(w, h, ss / 2.0),
        Some("ellipse" | "flowChartConnector") => ellipse(w, h),
        Some("rtTriangle") => polygon(&[(0.0, 0.0), (w, h), (0.0, h)]),
        Some("diamond" | "flowChartDecision") => {
            polygon(&[(w / 2.0, 0.0), (w, h / 2.0), (w / 2.0, h), (0.0, h / 2.0)])
        }
        Some("parallelogram") => {
            let x = (ss * a("adj", 25_000)).min(w);
            polygon(&[(x, 0.0), (w, 0.0), (w - x, h), (0.0, h)])
        }
        Some("trapezoid") => {
            let x = (ss * a("adj", 25_000)).min(w / 2.0);
            polygon(&[(x, 0.0), (w - x, 0.0), (w, h), (0.0, h)])
        }
        Some("pentagon") => polygon(&[
            (w / 2.0, 0.0),
            (w, h * 0.381_966),
            (w * 0.809_017, h),
            (w * 0.190_983, h),
            (0.0, h * 0.381_966),
        ]),
        Some("hexagon") => {
            let x = (ss * a("adj", 25_000)).min(w / 2.0);
            polygon(&[
                (x, 0.0),
                (w - x, 0.0),
                (w, h / 2.0),
                (w - x, h),
                (x, h),
                (0.0, h / 2.0),
            ])
        }
        Some("octagon") => {
            let x = (ss * a("adj", 29_289)).min(w.min(h) / 2.0);
            polygon(&[
                (x, 0.0),
                (w - x, 0.0),
                (w, x),
                (w, h - x),
                (w - x, h),
                (x, h),
                (0.0, h - x),
                (0.0, x),
            ])
        }
        Some("homePlate") => {
            let x = (w - ss * a("adj", 50_000)).max(0.0);
            polygon(&[(0.0, 0.0), (x, 0.0), (w, h / 2.0), (x, h), (0.0, h)])
        }
        Some("chevron") => {
            let x = (ss * a("adj", 50_000)).min(w);
            polygon(&[
                (0.0, 0.0),
                (w - x, 0.0),
                (w, h / 2.0),
                (w - x, h),
                (0.0, h),
                (x, h / 2.0),
            ])
        }
        Some("plus") => {
            let x = (ss * a("adj", 25_000)).min(w.min(h) / 2.0);
            polygon(&[
                (x, 0.0),
                (w - x, 0.0),
                (w - x, x),
                (w, x),
                (w, h - x),
                (w - x, h - x),
                (w - x, h),
                (x, h),
                (x, h - x),
                (0.0, h - x),
                (0.0, x),
                (x, x),
            ])
        }
        Some("snip1Rect") => {
            let x = (ss * a("adj", 16_667)).min(w.min(h));
            polygon(&[(0.0, 0.0), (w - x, 0.0), (w, x), (w, h), (0.0, h)])
        }
        Some(kind @ ("rightArrow" | "leftArrow" | "upArrow" | "downArrow")) => {
            let (a1, a2) = (a("adj1", 50_000), a("adj2", 50_000));
            let pts: Vec<(f32, f32)> = match kind {
                "rightArrow" => right_arrow(w, h, a1, a2),
                "leftArrow" => right_arrow(w, h, a1, a2)
                    .into_iter()
                    .map(|(x, y)| (w - x, y))
                    .collect(),
                "downArrow" => right_arrow(h, w, a1, a2)
                    .into_iter()
                    .map(|(x, y)| (y, x))
                    .collect(),
                _ => right_arrow(h, w, a1, a2)
                    .into_iter()
                    .map(|(x, y)| (y, h - x))
                    .collect(),
            };
            polygon(&pts)
        }
        Some("star4") => star(w, h, 4, a("adj", 12_500) * 2.0),
        Some("star5") => star(w, h, 5, 0.381_966),
        Some("star6") => star(w, h, 6, 0.577_35),
        Some("bentConnector2") => Path(vec![
            PathEl::MoveTo(p(0.0, 0.0)),
            PathEl::LineTo(p(w, 0.0)),
            PathEl::LineTo(p(w, h)),
        ]),
        // shortcut: 4・5 は曲がり角の調整値を無視して3と同じ形。崩れが目立つ見本が出たら足す
        Some("bentConnector3" | "bentConnector4" | "bentConnector5") => {
            let x = w * a("adj1", 50_000);
            Path(vec![
                PathEl::MoveTo(p(0.0, 0.0)),
                PathEl::LineTo(p(x, 0.0)),
                PathEl::LineTo(p(x, h)),
                PathEl::LineTo(p(w, h)),
            ])
        }
        Some("curvedConnector2") => Path(vec![
            PathEl::MoveTo(p(0.0, 0.0)),
            PathEl::CubicTo(p(w * KAPPA, 0.0), p(w, h * (1.0 - KAPPA)), p(w, h)),
        ]),
        Some("curvedConnector3" | "curvedConnector4" | "curvedConnector5") => {
            let x = w * a("adj1", 50_000);
            Path(vec![
                PathEl::MoveTo(p(0.0, 0.0)),
                PathEl::CubicTo(p(x, 0.0), p(x, h), p(w, h)),
            ])
        }
        Some("triangle") => {
            let top = w * adjust(g, "adj", 50_000);
            Path(vec![
                PathEl::MoveTo(p(top, 0.0)),
                PathEl::LineTo(p(w, h)),
                PathEl::LineTo(p(0.0, h)),
                PathEl::Close,
            ])
        }
        Some("line" | "straightConnector1") => {
            Path(vec![PathEl::MoveTo(p(0.0, 0.0)), PathEl::LineTo(p(w, h))])
        }
        Some("lineInv") => Path(vec![PathEl::MoveTo(p(0.0, h)), PathEl::LineTo(p(w, 0.0))]),
        // shortcut: 未知のプリセットは四角形で代用。見本で崩れが目立つ形から足す（M2-T01）。
        Some(_) => rect(w, h),
    }
}

fn custom(cmds: &[PathCommand]) -> Path {
    Path(
        cmds.iter()
            .map(|c| match *c {
                PathCommand::MoveTo(x, y) => PathEl::MoveTo(p(pt(x), pt(y))),
                PathCommand::LineTo(x, y) => PathEl::LineTo(p(pt(x), pt(y))),
                PathCommand::CubicTo(x1, y1, x2, y2, x, y) => {
                    PathEl::CubicTo(p(pt(x1), pt(y1)), p(pt(x2), pt(y2)), p(pt(x), pt(y)))
                }
                PathCommand::Close => PathEl::Close,
            })
            .collect(),
    )
}

fn round_rect(w: f32, h: f32, r: f32) -> Path {
    let r = r.clamp(0.0, w.min(h) / 2.0);
    let k = r * (1.0 - KAPPA);
    Path(vec![
        PathEl::MoveTo(p(r, 0.0)),
        PathEl::LineTo(p(w - r, 0.0)),
        PathEl::CubicTo(p(w - k, 0.0), p(w, k), p(w, r)),
        PathEl::LineTo(p(w, h - r)),
        PathEl::CubicTo(p(w, h - k), p(w - k, h), p(w - r, h)),
        PathEl::LineTo(p(r, h)),
        PathEl::CubicTo(p(k, h), p(0.0, h - k), p(0.0, h - r)),
        PathEl::LineTo(p(0.0, r)),
        PathEl::CubicTo(p(0.0, k), p(k, 0.0), p(r, 0.0)),
        PathEl::Close,
    ])
}

fn ellipse(w: f32, h: f32) -> Path {
    let (cx, cy, rx, ry) = (w / 2.0, h / 2.0, w / 2.0, h / 2.0);
    let (kx, ky) = (rx * KAPPA, ry * KAPPA);
    Path(vec![
        PathEl::MoveTo(p(cx + rx, cy)),
        PathEl::CubicTo(p(cx + rx, cy + ky), p(cx + kx, cy + ry), p(cx, cy + ry)),
        PathEl::CubicTo(p(cx - kx, cy + ry), p(cx - rx, cy + ky), p(cx - rx, cy)),
        PathEl::CubicTo(p(cx - rx, cy - ky), p(cx - kx, cy - ry), p(cx, cy - ry)),
        PathEl::CubicTo(p(cx + kx, cy - ry), p(cx + rx, cy - ky), p(cx + rx, cy)),
        PathEl::Close,
    ])
}

/// OOXML の `a:lin`（角度は 1/60000 度、0 が左→右、時計回り）を、図形の枠いっぱいの始点・終点にする。
pub(crate) fn linear_gradient(stops: &[(u32, Color)], angle: i32, size: Size) -> Paint {
    let (s, c) = (angle as f32 / 60_000.0).to_radians().sin_cos();
    let half = (size.width * c.abs() + size.height * s.abs()) / 2.0;
    let (cx, cy) = (size.width / 2.0, size.height / 2.0);
    Paint::LinearGradient {
        start: p(cx - c * half, cy - s * half),
        end: p(cx + c * half, cy + s * half),
        stops: stops
            .iter()
            .map(|(pos, col)| (*pos as f32 / 100_000.0, *col))
            .collect(),
    }
}
