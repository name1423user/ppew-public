//! 線と、図形をつなぐコネクタ（`p:cxnSp`）。接続点・端の移動・つないだ図形への追従。
//!
//! 画面に依存しない。座標はスライドの EMU。
//! shortcut: 追従するのはスライド直下の図形だけ（グループの中の図形につないだ線は動かない）。
//! 四角と楕円以外の接続点も上下左右の4点とする（PowerPoint で作った線は、つないだ図形を動かすまで
//! 元の位置のまま）。

use ppew_core::edit::{Op, ShapeAddr};
use ppew_core::model::{Emu, Rect, Shape, ShapeKind, Slide, Transform};

/// 端を近くの接続点へ吸い付ける距離（10pt）。
pub const SNAP: i64 = 127_000;

/// つないだ先（図形の ID と接続点の番号）。
pub type Link = (u32, u32);

/// 端を動かせる線か（直線と、まっすぐなコネクタ）。
pub fn is_connector(s: &Shape) -> bool {
    matches!(&s.kind, ShapeKind::Geometry(g)
        if matches!(g.preset.as_deref(), Some("line" | "straightConnector1")))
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

/// 図形の接続点（番号と位置）。番号は PowerPoint の四角・楕円の並び（上から反時計回り）。
pub fn sites(s: &Shape) -> Vec<(u32, (i64, i64))> {
    let (w, h) = (s.transform.rect.width.0, s.transform.rect.height.0);
    let ellipse =
        matches!(&s.kind, ShapeKind::Geometry(g) if g.preset.as_deref() == Some("ellipse"));
    let ids: [u32; 4] = if ellipse { [0, 2, 4, 6] } else { [0, 1, 2, 3] };
    let at = [(w / 2, 0), (0, h / 2), (w / 2, h), (w, h / 2)];
    ids.into_iter()
        .zip(at)
        .map(|(i, (u, v))| (i, place(&s.transform, u, v)))
        .collect()
}

/// 2点を結ぶ線の枠。向きは反転で表す。
pub fn line_transform(a: (i64, i64), b: (i64, i64)) -> Transform {
    Transform {
        rect: Rect {
            x: Emu(a.0.min(b.0)),
            y: Emu(a.1.min(b.1)),
            width: Emu((a.0 - b.0).abs()),
            height: Emu((a.1 - b.1).abs()),
        },
        rotation: 0,
        flip_h: b.0 < a.0,
        flip_v: b.1 < a.1,
    }
}

/// 点 `p` が線から `tol` 以内か。
pub fn near_line(s: &Shape, p: (i64, i64), tol: i64) -> bool {
    let [a, b] = endpoints(s);
    let (dx, dy) = ((b.0 - a.0) as f64, (b.1 - a.1) as f64);
    let (px, py) = ((p.0 - a.0) as f64, (p.1 - a.1) as f64);
    let len = dx * dx + dy * dy;
    let k = if len > 0.0 {
        ((px * dx + py * dy) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (px - dx * k).hypot(py - dy * k) <= tol as f64
}

/// `p` に一番近い接続点（`SNAP` 以内）。線どうしはつながない。
pub fn snap(slide: &Slide, p: (i64, i64)) -> Option<(Link, (i64, i64))> {
    slide
        .shapes
        .iter()
        .filter(|s| !s.inherited && !is_connector(s))
        .flat_map(|s| sites(s).into_iter().map(move |(i, at)| ((s.id, i), at)))
        .map(|(link, at)| {
            let d = ((at.0 - p.0) as f64).hypot((at.1 - p.1) as f64);
            (d, link, at)
        })
        .filter(|x| x.0 <= SNAP as f64)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| (x.1, x.2))
}

/// 線の片方の端（`end` は 0 が始点、1 が終点）を `to` へ動かした後の線。接続点の近くならつなぐ。
pub fn moved_end(slide: &Slide, line: &Shape, end: usize, to: (i64, i64)) -> Shape {
    let mut ends = endpoints(line);
    let hit = snap(slide, to);
    if let Some(e) = ends.get_mut(end) {
        *e = hit.map_or(to, |h| h.1);
    }
    let mut new = line.clone();
    new.transform = line_transform(ends[0], ends[1]);
    if let ShapeKind::Geometry(g) = &mut new.kind
        && let Some(c) = g.connect.get_mut(end)
    {
        *c = hit.map(|h| h.0);
    }
    new
}

/// 図形を変えた操作の後で、つないだ線を合わせる操作。`changed` は位置や大きさを変えた図形の ID
/// （線を含む）、`removed` は消した図形の ID。線だけを動かしたら、動かしていない図形からは外れる。
pub fn follow_ops(slide: &Slide, index: usize, changed: &[u32], removed: &[u32]) -> Vec<Op> {
    let find = |id: u32| {
        slide
            .shapes
            .iter()
            .find(|s| s.id == id && !s.inherited && !is_connector(s))
    };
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
                let site = c.and_then(|(id, n)| {
                    let sites = sites(find(id)?);
                    sites.into_iter().find(|s| s.0 == n)
                });
                if let Some((_, at)) = site {
                    *end = at;
                }
            }
        }
        let mut new = line.clone();
        if touched && ends != endpoints(line) {
            new.transform = line_transform(ends[0], ends[1]);
        }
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

/// 操作の列が変える図形（スライド, 図形の ID）と、消す図形。`ops` を当てる前の資料で調べる。
pub fn touched(slides: &[Slide], ops: &[Op]) -> Vec<(usize, u32, bool)> {
    ops.iter()
        .filter_map(|op| {
            let (at, removed) = match op {
                Op::SetTransform { shape, .. } => (shape, false),
                Op::DeleteShape { shape } => (shape, true),
                _ => return None,
            };
            let &[i] = at.path.as_slice() else {
                return None;
            };
            let id = slides.get(at.slide)?.shapes.get(i)?.id;
            Some((at.slide, id, removed))
        })
        .collect()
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
}
