//! 線と、図形をつなぐコネクタ（`p:cxnSp`）。接続点・端の移動・つないだ図形への追従。
//!
//! 画面に依存しない。座標はスライドの EMU。接続点の位置と番号は PowerPoint の形の定義
//! （presetShapeDefinitions の `cxnLst`）に合わせる。
//! shortcut: 追従する線はスライド直下の物だけ（グループの中の線は、グループごと動く）。
//! 定義に無い形の接続点は上下左右の4点。

use ppew_core::edit::{Op, ShapeAddr};
use ppew_core::model::{Emu, Geometry, Rect, Shape, ShapeKind, Slide, Transform};

/// 端を近くの接続点へ吸い付ける距離（10pt）。
pub const SNAP: i64 = 127_000;

/// つないだ先（図形の ID と接続点の番号）。
pub type Link = (u32, u32);

/// 端を動かせる線か（直線と、まっすぐ・カギ・曲線のコネクタ）。
pub fn is_connector(s: &Shape) -> bool {
    matches!(&s.kind, ShapeKind::Geometry(g) if g.is_line())
}

/// 図形の中の点（左上からの位置）を、反転と回転を掛けたスライドの座標にする。
fn place(t: &Transform, u: i64, v: i64) -> (i64, i64) {
    let r = t.rect;
    let u = if t.flip_h { r.width.0 - u } else { u };
    let v = if t.flip_v { r.height.0 - v } else { v };
    let (x, y) = (r.x.0 + u, r.y.0 + v);
    if t.rotation == 0 {
        return (x, y);
    }
    let (cx, cy) = (r.x.0 + r.width.0 / 2, r.y.0 + r.height.0 / 2);
    let (sin, cos) = (f64::from(t.rotation) / 60_000.0).to_radians().sin_cos();
    let (dx, dy) = ((x - cx) as f64, (y - cy) as f64);
    (
        cx + (dx * cos - dy * sin).round() as i64,
        cy + (dx * sin + dy * cos).round() as i64,
    )
}

/// 線の始点と終点。
pub fn endpoints(s: &Shape) -> [(i64, i64); 2] {
    let (w, h) = (s.transform.rect.width.0, s.transform.rect.height.0);
    [place(&s.transform, 0, 0), place(&s.transform, w, h)]
}

/// 形の定義にある接続点（番号順。枠の左上からの位置）。
fn local_sites(g: Option<&Geometry>, w: i64, h: i64) -> Vec<(i64, i64)> {
    let preset = g.and_then(|g| g.preset.as_deref()).unwrap_or("rect");
    let (wf, hf) = (w as f64, h as f64);
    let ss = wf.min(hf);
    let adj = |default: f64| {
        let v = g.and_then(|g| g.adjust.iter().find(|a| a.0 == "adj" || a.0 == "adj2"));
        v.map_or(default, |a| a.1 as f64) / 100_000.0
    };
    let (hc, vc, r, b) = (wf / 2.0, hf / 2.0, wf, hf);
    let four =
        |t: f64, l: f64, bottom: f64, right: f64| vec![(hc, t), (l, vc), (hc, bottom), (right, vc)];
    let at: Vec<(f64, f64)> = match preset {
        "ellipse" | "donut" | "flowChartConnector" => {
            let k = std::f64::consts::FRAC_1_SQRT_2;
            let (l, t) = (hc - hc * k, vc - vc * k);
            let (x, y) = (hc + hc * k, vc + vc * k);
            vec![
                (hc, 0.0),
                (l, t),
                (0.0, vc),
                (l, y),
                (hc, b),
                (x, y),
                (r, vc),
                (x, t),
            ]
        }
        "triangle" => {
            let x = wf * adj(50_000.0).clamp(0.0, 1.0);
            vec![
                (x, 0.0),
                (x / 2.0, vc),
                (0.0, b),
                (x, b),
                (r, b),
                (x / 2.0 + hc, vc),
            ]
        }
        "rtTriangle" => vec![(0.0, 0.0), (0.0, vc), (0.0, b), (hc, b), (r, b), (hc, vc)],
        "parallelogram" => {
            let a = adj(25_000.0).clamp(0.0, wf / ss.max(1.0));
            let (x1, x2) = (ss * a / 2.0, ss * a);
            let y1 = if x2 > 0.0 { (hf * hc / x2).min(hf) } else { hf };
            let x3 = (r - x2) / 2.0;
            vec![
                (r - x3, 0.0),
                (r - x1, vc),
                (x3, b),
                (hc, y1),
                (x1, vc),
                (hc, b - y1),
            ]
        }
        "trapezoid" => {
            let x = ss * adj(25_000.0) / 2.0;
            four(0.0, x, b, r - x)
        }
        "hexagon" => {
            let x = ss * adj(25_000.0);
            let dy = vc * 1.154_7 * 60_f64.to_radians().sin();
            let (y1, y2) = (vc - dy, vc + dy);
            vec![
                (r, vc),
                (r - x, y2),
                (x, y2),
                (0.0, vc),
                (x, y1),
                (r - x, y1),
            ]
        }
        "octagon" => {
            let x = ss * adj(29_289.0).clamp(0.0, 0.5);
            vec![
                (r, x),
                (r, b - x),
                (r - x, b),
                (x, b),
                (0.0, b - x),
                (0.0, x),
                (x, 0.0),
                (r - x, 0.0),
            ]
        }
        "pentagon" | "star5" => {
            let (sw, sh, mid) = (hc * 1.051_46, vc * 1.105_57, vc * 1.105_57);
            let at = |deg: f64| (sw * deg.to_radians().cos(), sh * deg.to_radians().sin());
            let ((dx1, dy1), (dx2, dy2)) = (at(18.0), at(306.0));
            let (y1, y2) = (mid - dy1, mid - dy2);
            let p = vec![
                (hc, 0.0),
                (hc - dx1, y1),
                (hc - dx2, y2),
                (hc + dx2, y2),
                (hc + dx1, y1),
            ];
            if preset == "star5" {
                p
            } else {
                // 五角形は下の辺の中央が増えて、左回りに並ぶ
                vec![p[0], p[1], p[2], (hc, b), p[3], p[4]]
            }
        }
        "chevron" => {
            let x = ss * adj(50_000.0);
            four(0.0, x, b, r)
                .into_iter()
                .enumerate()
                .map(|(i, p)| match i {
                    0 | 2 => ((r - x) / 2.0, p.1),
                    _ => p,
                })
                .collect()
        }
        "homePlate" => {
            let x1 = r - ss * adj(50_000.0);
            vec![(x1 / 2.0, 0.0), (0.0, vc), (x1, b), (r, vc)]
        }
        "rightArrow" => {
            let x = r - ss * adj(50_000.0).clamp(0.0, wf / ss.max(1.0));
            vec![(x, 0.0), (0.0, vc), (x, b), (r, vc)]
        }
        "leftArrow" => {
            let x = ss * adj(50_000.0).clamp(0.0, wf / ss.max(1.0));
            vec![(x, 0.0), (0.0, vc), (x, b), (r, vc)]
        }
        "upArrow" | "downArrow" => {
            let d = ss * adj(50_000.0).clamp(0.0, hf / ss.max(1.0));
            let y = if preset == "upArrow" { d } else { b - d };
            vec![(hc, 0.0), (0.0, y), (hc, b), (r, y)]
        }
        "can" => {
            let y = ss * adj(25_000.0) / 2.0;
            let mut p = vec![(hc, y)];
            p.extend(four(0.0, 0.0, b, r));
            p
        }
        "flowChartInputOutput" => vec![
            (wf * 0.6, 0.0),
            (hc, 0.0),
            (wf / 10.0, vc),
            (wf * 0.4, b),
            (hc, b),
            (wf * 0.9, vc),
        ],
        "flowChartDocument" => four(0.0, 0.0, hf * 20_172.0 / 21_600.0, r),
        "flowChartManualOperation" => four(0.0, wf / 10.0, b, wf * 0.9),
        _ => four(0.0, 0.0, b, r),
    };
    at.into_iter()
        .map(|(x, y)| (x.round() as i64, y.round() as i64))
        .collect()
}

/// つなげる点。
#[derive(Clone, Copy, Debug)]
pub struct Site {
    pub link: Link,
    pub at: (i64, i64),
    /// 線が上下の向きに出る点か（カギ線と曲線の曲がり方を決める）。
    pub vertical: bool,
}

/// グループの子の座標の点を、グループの外の座標にする。
fn outward(group: &Transform, child: Rect, p: (i64, i64)) -> (i64, i64) {
    let r = group.rect;
    let scale = |v: i64, from: i64, size: i64, to: i64| {
        let k = if size > 0 {
            to as f64 / size as f64
        } else {
            1.0
        };
        ((v - from) as f64 * k).round() as i64
    };
    let u = scale(p.0, child.x.0, child.width.0, r.width.0);
    let v = scale(p.1, child.y.0, child.height.0, r.height.0);
    place(group, u, v)
}

fn shape_sites(s: &Shape, groups: &[(&Transform, Rect)], out: &mut Vec<Site>) {
    if s.inherited || is_connector(s) {
        return;
    }
    let g = match &s.kind {
        ShapeKind::Group {
            child_rect,
            children,
        } => {
            let mut inner = vec![(&s.transform, *child_rect)];
            inner.extend_from_slice(groups);
            for c in children {
                shape_sites(c, &inner, out);
            }
            return;
        }
        ShapeKind::Geometry(g) => Some(g),
        _ => None,
    };
    let (w, h) = (s.transform.rect.width.0, s.transform.rect.height.0);
    let turns: i64 = std::iter::once(&s.transform)
        .chain(groups.iter().map(|g| g.0))
        .map(|t| (i64::from(t.rotation) + 2_700_000) / 5_400_000)
        .sum();
    for (n, (u, v)) in (0..).zip(local_sites(g, w, h)) {
        let at = groups
            .iter()
            .fold(place(&s.transform, u, v), |p, (t, c)| outward(t, *c, p));
        let side = |d: i64, size: i64| (d - size / 2).unsigned_abs() as f64 / size.max(1) as f64;
        out.push(Site {
            link: (s.id, n),
            at,
            vertical: (side(v, h) > side(u, w)) != (turns % 2 != 0),
        });
    }
}

/// スライドのすべての接続点（グループの中の図形も）。
pub fn sites(slide: &Slide) -> Vec<Site> {
    let mut out = Vec::new();
    for s in &slide.shapes {
        shape_sites(s, &[], &mut out);
    }
    out
}

/// 上下の向きに立てた（90度回した）コネクタか。
fn stands(t: &Transform) -> bool {
    matches!(t.rotation, 5_400_000 | 16_200_000)
}

/// 線の形に沿った点の列（当たり判定に使う）。
fn path(s: &Shape) -> Vec<(i64, i64)> {
    let (w, h) = (s.transform.rect.width.0, s.transform.rect.height.0);
    let ShapeKind::Geometry(g) = &s.kind else {
        return Vec::new();
    };
    let preset = g.preset.as_deref().unwrap_or("line");
    let adj = g.adjust.iter().find(|a| a.0 == "adj1");
    let x = (w as f64 * adj.map_or(50_000, |a| a.1) as f64 / 100_000.0) as i64;
    let local = match preset {
        "bentConnector2" => vec![(0, 0), (w, 0), (w, h)],
        "curvedConnector2" => vec![(0, 0), (w * 3 / 8, h / 16), (w * 3 / 4, h / 4), (w, h)],
        p if p.starts_with("bentConnector") => vec![(0, 0), (x, 0), (x, h), (w, h)],
        p if p.starts_with("curvedConnector") => vec![
            (0, 0),
            (x * 3 / 4, h / 8),
            (x, h / 2),
            ((x + w) / 2, h * 15 / 16),
            (w, h),
        ],
        _ => vec![(0, 0), (w, h)],
    };
    local
        .into_iter()
        .map(|(u, v)| place(&s.transform, u, v))
        .collect()
}

/// 点 `p` が線から `tol` 以内か。
pub fn near_line(s: &Shape, p: (i64, i64), tol: i64) -> bool {
    path(s).windows(2).any(|w| {
        let [a, b] = [w[0], w[1]];
        let (dx, dy) = ((b.0 - a.0) as f64, (b.1 - a.1) as f64);
        let (px, py) = ((p.0 - a.0) as f64, (p.1 - a.1) as f64);
        let len = dx * dx + dy * dy;
        let k = if len > 0.0 {
            ((px * dx + py * dy) / len).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (px - dx * k).hypot(py - dy * k) <= tol as f64
    })
}

/// 2点を結ぶ線の枠。向きは反転で表す。`stand` は始点から上下に出る形（90度回す）。
pub fn line_transform(a: (i64, i64), b: (i64, i64), stand: bool) -> Transform {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (w, h) = if stand {
        (dy.abs(), dx.abs())
    } else {
        (dx.abs(), dy.abs())
    };
    Transform {
        rect: Rect {
            x: Emu((a.0 + b.0 - w) / 2),
            y: Emu((a.1 + b.1 - h) / 2),
            width: Emu(w),
            height: Emu(h),
        },
        rotation: if stand { 5_400_000 } else { 0 },
        flip_h: if stand { dy < 0 } else { dx < 0 },
        flip_v: if stand { dx > 0 } else { dy < 0 },
    }
}

/// 線を両端 `ends` に合わせて引き直す。カギ線と曲線は、つないだ点の向きで曲がり方を選ぶ。
fn route(line: &Shape, ends: [(i64, i64); 2], connect: [Option<Link>; 2], all: &[Site]) -> Shape {
    let mut new = line.clone();
    let ShapeKind::Geometry(g) = &mut new.kind else {
        return new;
    };
    g.connect = connect;
    let family = ["bentConnector", "curvedConnector"]
        .into_iter()
        .find(|f| g.preset.as_deref().is_some_and(|p| p.starts_with(f)));
    let Some(family) = family else {
        new.transform = line_transform(ends[0], ends[1], false);
        return new;
    };
    let side = |c: Option<Link>| all.iter().find(|s| Some(s.link) == c).map(|s| s.vertical);
    let [a, b] = connect.map(side);
    let start = a.or(b).unwrap_or_else(|| stands(&line.transform));
    let turns = if start == b.unwrap_or(start) {
        "3"
    } else {
        "2"
    };
    let preset = format!("{family}{turns}");
    // 曲がり方が変わったら、曲がり角の調整値は意味が変わるので捨てる
    if g.preset.as_deref() != Some(&preset) || stands(&line.transform) != start {
        g.adjust.clear();
    }
    g.preset = Some(preset);
    new.transform = line_transform(ends[0], ends[1], start);
    new
}

/// `p` に一番近い接続点（`SNAP` 以内）。線どうしはつながない。
pub fn snap(all: &[Site], p: (i64, i64)) -> Option<Site> {
    all.iter()
        .map(|s| {
            let d = ((s.at.0 - p.0) as f64).hypot((s.at.1 - p.1) as f64);
            (d, s)
        })
        .filter(|x| x.0 <= SNAP as f64)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| *x.1)
}

/// 線の片方の端（`end` は 0 が始点、1 が終点）を `to` へ動かした後の線。接続点の近くならつなぐ。
pub fn moved_end(slide: &Slide, line: &Shape, end: usize, to: (i64, i64)) -> Shape {
    let mut ends = endpoints(line);
    let all = sites(slide);
    let hit = snap(&all, to);
    if let Some(e) = ends.get_mut(end) {
        *e = hit.map_or(to, |h| h.at);
    }
    let mut connect = match &line.kind {
        ShapeKind::Geometry(g) => g.connect,
        _ => [None; 2],
    };
    if let Some(c) = connect.get_mut(end) {
        *c = hit.map(|h| h.link);
    }
    route(line, ends, connect, &all)
}

/// 図形を変えた操作の後で、つないだ線を合わせる操作。`changed` は位置や大きさを変えた図形の ID
/// （線を含む）、`removed` は消した図形の ID。線だけを動かしたら、動かしていない図形からは外れる。
pub fn follow_ops(slide: &Slide, index: usize, changed: &[u32], removed: &[u32]) -> Vec<Op> {
    let all = sites(slide);
    let mut ops = Vec::new();
    for (i, line) in slide.shapes.iter().enumerate() {
        let ShapeKind::Geometry(g) = &line.kind else {
            continue;
        };
        if line.inherited || g.connect == [None; 2] {
            continue;
        }
        let dragged = changed.contains(&line.id);
        let mut connect = g.connect;
        for c in &mut connect {
            if c.is_some_and(|(id, _)| removed.contains(&id) || (dragged && !changed.contains(&id)))
            {
                *c = None;
            }
        }
        let mut ends = endpoints(line);
        let touched = connect.iter().flatten().any(|c| changed.contains(&c.0));
        if touched {
            for (end, c) in ends.iter_mut().zip(connect) {
                if let Some(site) = all.iter().find(|s| Some(s.link) == c) {
                    *end = site.at;
                }
            }
        }
        // 回した線の端は丸めで 1 EMU ずれることがある
        let moved = ends
            .iter()
            .zip(endpoints(line))
            .any(|(a, b)| (a.0 - b.0).abs() > 2 || (a.1 - b.1).abs() > 2);
        let mut new = if moved {
            route(line, ends, connect, &all)
        } else {
            line.clone()
        };
        if let ShapeKind::Geometry(g) = &mut new.kind {
            g.connect = connect;
        }
        if new != *line {
            ops.push(Op::ReplaceShape {
                shape: ShapeAddr::top(index, i),
                new: Box::new(new),
            });
        }
    }
    ops
}

/// 操作の列が変える図形（スライド, 図形の ID）と、消す図形。グループは中の図形も含める。
/// `ops` を当てる前の資料で調べる。
pub fn touched(slides: &[Slide], ops: &[Op]) -> Vec<(usize, u32, bool)> {
    fn ids(s: &Shape, out: &mut Vec<u32>) {
        out.push(s.id);
        if let ShapeKind::Group { children, .. } = &s.kind {
            for c in children {
                ids(c, out);
            }
        }
    }
    let mut out = Vec::new();
    for op in ops {
        let (at, removed) = match op {
            Op::SetTransform { shape, .. } => (shape, false),
            Op::DeleteShape { shape } => (shape, true),
            _ => continue,
        };
        let mut list = slides.get(at.slide).map(|s| &s.shapes);
        let mut found = None;
        for &i in &at.path {
            found = list.and_then(|l| l.get(i));
            list = found.and_then(|s| match &s.kind {
                ShapeKind::Group { children, .. } => Some(children),
                _ => None,
            });
        }
        if let Some(s) = found {
            let mut v = Vec::new();
            ids(s, &mut v);
            out.extend(v.into_iter().map(|id| (at.slide, id, removed)));
        }
    }
    out
}

/// [`touched`] の結果から、当てた後の資料で線を合わせる操作。
pub fn follow_touched(slides: &[Slide], touched: &[(usize, u32, bool)]) -> Vec<Op> {
    let mut at: Vec<usize> = touched.iter().map(|t| t.0).collect();
    at.sort_unstable();
    at.dedup();
    at.into_iter()
        .filter_map(|n| Some((n, slides.get(n)?)))
        .flat_map(|(n, slide)| {
            let ids = |removed| {
                touched
                    .iter()
                    .filter(move |t| t.0 == n && t.2 == removed)
                    .map(|t| t.1)
                    .collect::<Vec<_>>()
            };
            follow_ops(slide, n, &ids(false), &ids(true))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::insert::{Insert, ShapePreset, insert_op};
    use ppew_core::edit::History;
    use ppew_core::model::Presentation;

    fn add(pres: &mut Presentation, what: ShapePreset, rect: [i64; 4]) {
        let (mut op, _) = insert_op(pres, 0, Insert::Shape(what), |_| false).unwrap();
        if let Op::InsertShape { new, .. } = &mut op {
            let [x, y, w, h] = rect.map(Emu);
            new.transform.rect = Rect {
                x,
                y,
                width: w,
                height: h,
            };
        }
        History::new().apply(pres, op).unwrap();
    }

    fn apply(pres: &mut Presentation, ops: Vec<Op>) {
        let t = touched(&pres.slides, &ops);
        History::new().apply_group(pres, ops).unwrap();
        let more = follow_touched(&pres.slides, &t);
        History::new().apply_group(pres, more).unwrap();
    }

    #[test]
    fn a_line_snaps_follows_and_lets_go() {
        let mut pres = Presentation {
            slides: vec![Slide::default()],
            slide_size: (Emu(9_000_000), Emu(9_000_000)),
            ..Presentation::default()
        };
        add(&mut pres, ShapePreset::Rect, [0, 0, 1_000_000, 1_000_000]);
        add(
            &mut pres,
            ShapePreset::Ellipse,
            [3_000_000, 0, 1_000_000, 1_000_000],
        );
        add(
            &mut pres,
            ShapePreset::Line,
            [500_000, 3_000_000, 1_000_000, 0],
        );
        // 両端を接続点の近くへ
        for (end, to) in [(0, (1_010_000, 505_000)), (1, (2_990_000, 500_000))] {
            let slide = &pres.slides[0];
            let new = Box::new(moved_end(slide, &slide.shapes[2], end, to));
            let shape = ShapeAddr::top(0, 2);
            apply(&mut pres, vec![Op::ReplaceShape { shape, new }]);
        }
        let connect = |pres: &Presentation| match &pres.slides[0].shapes[2].kind {
            ShapeKind::Geometry(g) => g.connect,
            _ => [None; 2],
        };
        let ids: Vec<u32> = pres.slides[0].shapes.iter().map(|s| s.id).collect();
        assert_eq!(connect(&pres), [Some((ids[0], 3)), Some((ids[1], 2))]);
        let ends = |pres: &Presentation| endpoints(&pres.slides[0].shapes[2]);
        assert_eq!(ends(&pres), [(1_000_000, 500_000), (3_000_000, 500_000)]);
        // 楕円を左下へ動かすと、終点が付いていく（向きは反転で表す）
        let mut t = pres.slides[0].shapes[1].transform;
        t.rect.x = Emu(0);
        t.rect.y = Emu(4_000_000);
        let shape = ShapeAddr::top(0, 1);
        apply(
            &mut pres,
            vec![Op::SetTransform {
                shape,
                transform: t,
            }],
        );
        assert_eq!(ends(&pres), [(1_000_000, 500_000), (0, 4_500_000)]);
        // 線だけを動かすと外れる
        let mut t = pres.slides[0].shapes[2].transform;
        t.rect.x.0 += 100_000;
        let shape = ShapeAddr::top(0, 2);
        apply(
            &mut pres,
            vec![Op::SetTransform {
                shape,
                transform: t,
            }],
        );
        assert_eq!(connect(&pres), [None, None]);
    }

    #[test]
    fn an_elbow_bends_toward_the_sites_and_follows_a_group() {
        let mut pres = Presentation {
            slides: vec![Slide::default()],
            slide_size: (Emu(9_000_000), Emu(9_000_000)),
            ..Presentation::default()
        };
        add(&mut pres, ShapePreset::Rect, [0, 0, 1_000_000, 1_000_000]);
        add(
            &mut pres,
            ShapePreset::Rect,
            [3_000_000, 2_000_000, 1_000_000, 1_000_000],
        );
        // 2つ目の四角をグループに入れる（子の座標はそのまま）
        let inner = pres.slides[0].shapes.pop().unwrap();
        let mut group = inner.clone();
        group.id = inner.id + 100;
        group.kind = ShapeKind::Group {
            child_rect: inner.transform.rect,
            children: vec![inner],
        };
        pres.slides[0].shapes.push(group);
        add(
            &mut pres,
            ShapePreset::Elbow,
            [0, 5_000_000, 1_000_000, 500_000],
        );
        // 右の点から出て、上の点へ入る
        for (end, to) in [(0, (1_000_000, 500_000)), (1, (3_500_000, 2_000_000))] {
            let slide = &pres.slides[0];
            let new = Box::new(moved_end(slide, &slide.shapes[2], end, to));
            let shape = ShapeAddr::top(0, 2);
            apply(&mut pres, vec![Op::ReplaceShape { shape, new }]);
        }
        let line = |pres: &Presentation| {
            let s = &pres.slides[0].shapes[2];
            let ShapeKind::Geometry(g) = &s.kind else {
                panic!("線でない")
            };
            (g.preset.clone().unwrap(), endpoints(s), g.connect)
        };
        let (preset, ends, connect) = line(&pres);
        assert_eq!(preset, "bentConnector2");
        assert_eq!(ends, [(1_000_000, 500_000), (3_500_000, 2_000_000)]);
        assert!(connect.iter().all(Option::is_some));
        // グループを動かすと、中の図形につないだ端が付いていく
        let mut t = pres.slides[0].shapes[1].transform;
        t.rect.y.0 += 1_000_000;
        let shape = ShapeAddr::top(0, 1);
        apply(
            &mut pres,
            vec![Op::SetTransform {
                shape,
                transform: t,
            }],
        );
        assert_eq!(line(&pres).1[1], (3_500_000, 3_000_000));
        assert!(near_line(
            &pres.slides[0].shapes[2],
            (3_500_000, 500_000),
            10
        ));
    }
}
