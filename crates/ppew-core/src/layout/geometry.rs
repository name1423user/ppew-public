//! プリセット形状・自由形状をパスにする。座標は図形の左上を原点にしたポイント。

use crate::display_list::{Paint, Path, PathEl, Point, Size};
use crate::model::{ArrowKind, Color, Geometry, PathCommand};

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

/// 線の端の矢印。`(塗る形, 線で描く形)` を端ごとに返す。向きは端に一番近い別の点から決める。
pub(crate) fn arrow_heads(g: &Geometry, path: &Path, width: f32) -> Vec<(Path, bool)> {
    let points: Vec<Point> = path
        .0
        .iter()
        .flat_map(|e| match *e {
            PathEl::MoveTo(a) | PathEl::LineTo(a) => vec![a],
            PathEl::QuadTo(a, b) => vec![a, b],
            PathEl::CubicTo(a, b, c) => vec![a, b, c],
            PathEl::Close => Vec::new(),
        })
        .collect();
    let base = width.max(2.0);
    let ends = [
        (
            g.arrows[0],
            points.first(),
            points.iter().skip(1).find(|q| Some(*q) != points.first()),
        ),
        (
            g.arrows[1],
            points.last(),
            points.iter().rev().find(|q| Some(*q) != points.last()),
        ),
    ];
    ends.into_iter()
        .filter_map(|(end, tip, from)| {
            let (end, tip, from) = (end?, *tip?, *from?);
            let (dx, dy) = (tip.x - from.x, tip.y - from.y);
            let d = dx.hypot(dy);
            let (ux, uy) = (dx / d, dy / d);
            let (w, l) = (base * f32::from(end.width), base * f32::from(end.length));
            // 端から `back` 戻り、`side` 横へずれた点
            let at = |back: f32, side: f32| {
                p(tip.x - ux * back - uy * side, tip.y - uy * back + ux * side)
            };
            let open = end.kind == ArrowKind::Open;
            let mut v = match end.kind {
                ArrowKind::Triangle | ArrowKind::Open => {
                    vec![at(l, w / 2.0), at(0.0, 0.0), at(l, -w / 2.0)]
                }
                ArrowKind::Diamond => vec![
                    at(0.0, 0.0),
                    at(l / 2.0, w / 2.0),
                    at(l, 0.0),
                    at(l / 2.0, -w / 2.0),
                ],
                ArrowKind::Oval => {
                    let c = at(0.0, 0.0);
                    let mut e = ellipse(w, l);
                    for el in &mut e.0 {
                        let mv = |q: &mut Point| *q = p(q.x + c.x - w / 2.0, q.y + c.y - l / 2.0);
                        match el {
                            PathEl::MoveTo(a) | PathEl::LineTo(a) => mv(a),
                            PathEl::QuadTo(a, b) => [a, b].into_iter().for_each(mv),
                            PathEl::CubicTo(a, b, c) => [a, b, c].into_iter().for_each(mv),
                            PathEl::Close => {}
                        }
                    }
                    return Some((e, false));
                }
            };
            let mut path: Vec<PathEl> = vec![PathEl::MoveTo(v.remove(0))];
            path.extend(v.into_iter().map(PathEl::LineTo));
            if !open {
                path.push(PathEl::Close);
            }
            Some((Path(path), open))
        })
        .collect()
}

/// プリセット形状の中の文字の枠（図形の左上からのずれと大きさ）。PowerPoint の presetShapeDefinitions の
/// text rect。指定の無い形は図形の枠そのまま。
pub fn text_rect(g: &Geometry, size: Size) -> (Point, Size) {
    let (w, h) = (size.width, size.height);
    let ss = w.min(h);
    let a = |name: &str, default: i64| adjust(g, name, default);
    let inset = |l: f32, t: f32, r: f32, b: f32| {
        (
            p(l, t),
            Size {
                width: (w - l - r).max(0.0),
                height: (h - t - b).max(0.0),
            },
        )
    };
    // 45度の点: 1 - cos45° の半分
    const E: f32 = 0.146_447;
    match g.preset.as_deref() {
        Some("ellipse" | "flowChartConnector") => inset(w * E, h * E, w * E, h * E),
        Some("diamond" | "flowChartDecision") => inset(w / 4.0, h / 4.0, w / 4.0, h / 4.0),
        Some("roundRect") => {
            let d = (ss * a("adj", 16_667)).min(ss / 2.0) * E * 2.0;
            inset(d, d, d, d)
        }
        Some("flowChartTerminator") => inset(w * 0.047, h * 0.146, w * 0.047, h * 0.146),
        Some("triangle" | "flowChartExtract") => {
            let x = w * a("adj", 50_000).clamp(0.0, 1.0) / 2.0;
            inset(x, h / 2.0, w / 2.0 - x, 0.0)
        }
        Some("can") => {
            let ry = (ss * a("adj", 25_000)).min(h / 2.0) / 2.0;
            inset(0.0, ry * 2.0, 0.0, ry)
        }
        Some("cloud" | "cloudCallout") => inset(w * 0.14, h * 0.15, w * 0.14, h * 0.15),
        _ => inset(0.0, 0.0, 0.0, 0.0),
    }
}

/// 円筒。上の面の楕円と胴の2つの部分。
fn can(w: f32, h: f32, ry: f32) -> Path {
    let (rx, k) = (w / 2.0, KAPPA);
    let half = |y: f32, dir: f32, from: f32, to: f32| {
        let mid = p(rx, y + dir * ry);
        [
            PathEl::CubicTo(
                p(from, y + dir * ry * k),
                p(rx + (from - rx) * k, mid.y),
                mid,
            ),
            PathEl::CubicTo(
                p(rx + (to - rx) * k, mid.y),
                p(to, y + dir * ry * k),
                p(to, y),
            ),
        ]
    };
    let mut v = vec![PathEl::MoveTo(p(0.0, ry))];
    v.extend(half(ry, -1.0, 0.0, w));
    v.extend(half(ry, 1.0, w, 0.0));
    v.push(PathEl::Close);
    v.push(PathEl::MoveTo(p(0.0, ry)));
    v.push(PathEl::LineTo(p(0.0, h - ry)));
    v.extend(half(h - ry, 1.0, 0.0, w));
    v.push(PathEl::LineTo(p(w, ry)));
    v.extend(half(ry, 1.0, w, 0.0));
    v.push(PathEl::Close);
    Path(v)
}

/// 雲: 楕円の周りに11個のふくらみ。
// shortcut: PowerPoint の雲の定義ではなく近似。見本で差が目立ったら定義の弧に差し替える。
fn cloud(w: f32, h: f32) -> Path {
    const N: usize = 11;
    let at = |i: f32, r: f32| {
        let a = std::f32::consts::TAU * i / N as f32;
        p(w / 2.0 * (1.0 + r * a.cos()), h / 2.0 * (1.0 + r * a.sin()))
    };
    let mut v = vec![PathEl::MoveTo(at(0.0, 0.84))];
    for i in 0..N {
        let i = i as f32;
        v.push(PathEl::CubicTo(
            at(i + 0.1, 1.07),
            at(i + 0.9, 1.07),
            at(i + 1.0, 0.84),
        ));
    }
    v.push(PathEl::Close);
    Path(v)
}

/// 四角の吹き出し。先の向きに近い辺に三角を足す（`adj1`・`adj2` は中心から先までのずれ）。
fn rect_callout(w: f32, h: f32, dx: f32, dy: f32) -> Path {
    let tip = (w / 2.0 + w * dx, h / 2.0 + h * dy);
    let at = |len: f32, positive: bool| {
        if positive {
            (len * 7.0 / 12.0, len * 10.0 / 12.0)
        } else {
            (len * 2.0 / 12.0, len * 5.0 / 12.0)
        }
    };
    let mut v = vec![(0.0, 0.0)];
    let vertical = dy.abs() >= dx.abs();
    let (x1, x2) = at(w, dx > 0.0);
    let (y1, y2) = at(h, dy > 0.0);
    if vertical && dy <= 0.0 {
        v.extend([(x1, 0.0), tip, (x2, 0.0)]);
    }
    v.push((w, 0.0));
    if !vertical && dx > 0.0 {
        v.extend([(w, y1), tip, (w, y2)]);
    }
    v.push((w, h));
    if vertical && dy > 0.0 {
        v.extend([(x2, h), tip, (x1, h)]);
    }
    v.push((0.0, h));
    if !vertical && dx <= 0.0 {
        v.extend([(0.0, y2), tip, (0.0, y1)]);
    }
    polygon(&v)
}

pub(crate) fn shape_path(g: &Geometry, size: Size) -> Path {
    let (w, h) = (size.width, size.height);
    let ss = w.min(h);
    let a = |name: &str, default: i64| adjust(g, name, default);
    match g.preset.as_deref() {
        None => {
            let ratio =
                |now: f32, then: crate::model::Emu| if then.0 > 0 { now / pt(then) } else { 1.0 };
            let (sx, sy) = g
                .custom_size
                .map_or((1.0, 1.0), |(cw, ch)| (ratio(w, cw), ratio(h, ch)));
            custom(&g.custom_path, sx, sy)
        }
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
            PathEl::CubicTo(p(w / 2.0, 0.0), p(w, h / 2.0), p(w, h)),
        ]),
        Some("curvedConnector3" | "curvedConnector4" | "curvedConnector5") => {
            let x = w * a("adj1", 50_000);
            Path(vec![
                PathEl::MoveTo(p(0.0, 0.0)),
                PathEl::CubicTo(p(x / 2.0, 0.0), p(x, h / 4.0), p(x, h / 2.0)),
                PathEl::CubicTo(p(x, h * 0.75), p((x + w) / 2.0, h), p(w, h)),
            ])
        }
        Some("triangle" | "flowChartExtract") => {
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
        Some("can") => can(w, h, (ss * a("adj", 25_000)).min(h / 2.0) / 2.0),
        Some("cloud" | "cloudCallout") => cloud(w, h),
        // shortcut: 角丸・楕円の吹き出しも四角の吹き出しで描く。
        Some("wedgeRectCallout" | "wedgeRoundRectCallout" | "wedgeEllipseCallout") => {
            rect_callout(w, h, a("adj1", -20_833), a("adj2", 62_500))
        }
        // shortcut: 未知のプリセットは四角形で代用。見本で崩れが目立つ形から足す（M2-T01）。
        Some(_) => rect(w, h),
    }
}

fn custom(cmds: &[PathCommand], sx: f32, sy: f32) -> Path {
    let at = |x, y| p(pt(x) * sx, pt(y) * sy);
    Path(
        cmds.iter()
            .map(|c| match *c {
                PathCommand::MoveTo(x, y) => PathEl::MoveTo(at(x, y)),
                PathCommand::LineTo(x, y) => PathEl::LineTo(at(x, y)),
                PathCommand::CubicTo(x1, y1, x2, y2, x, y) => {
                    PathEl::CubicTo(at(x1, y1), at(x2, y2), at(x, y))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Emu, PathCommand};

    #[test]
    fn custom_path_stretches_with_the_shape() {
        let g = Geometry {
            custom_path: vec![PathCommand::LineTo(Emu(12_700), Emu(25_400))],
            custom_size: Some((Emu(12_700), Emu(25_400))),
            ..Geometry::default()
        };
        let size = Size {
            width: 3.0,
            height: 4.0,
        };
        assert_eq!(shape_path(&g, size).0, vec![PathEl::LineTo(p(3.0, 4.0))]);
    }
}
