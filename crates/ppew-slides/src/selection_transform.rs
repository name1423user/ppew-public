//! 図形の選択・移動・サイズ変更・整列の決まり（PLAN M3-T02、AC-007）。
//!
//! ウィンドウなしでテストできるよう、座標はすべてスライドの EMU（整数）で扱い、
//! 結果は `ppew_core::edit::Op::SetTransform` の列にする。画面はこれを `History::apply_group`
//! に渡すだけ（整列や複数の図形の移動もまとめて1回の元に戻す）。
//!
//! 選べるのはスライド直下の図形だけ（グループは丸ごと）。マスター由来の飾り（`inherited`）は選べない。
//! shortcut: 回転・反転は無視して枠の四角で当たり判定とサイズ変更をする。回転したつまみは右パネル（M3-T04）の後で足す。

use ppew_core::edit::{Op, ShapeAddr};
use ppew_core::model::{Emu, Rect, Shape, ShapeKind, Slide};

/// まだ何も打っていない枠（タイトル・本文の場所）。描く物が無いので、編集画面で点線を出して場所を示す。
pub fn empty_placeholders(slide: &Slide) -> Vec<Rect> {
    slide
        .shapes
        .iter()
        .filter(|s| !s.inherited && s.placeholder.is_some())
        .filter(|s| {
            let ShapeKind::Geometry(g) = &s.kind else {
                return false;
            };
            g.text.as_ref().is_none_or(|t| {
                t.paragraphs
                    .iter()
                    .all(|p| p.runs.iter().all(|r| r.text.is_empty()))
            })
        })
        .map(|s| s.transform.rect)
        .collect()
}

/// 線を押せる幅（線から 6pt）。
const LINE_HIT: i64 = 76_200;
/// 一番小さい図形の大きさ（1pt）。サイズ変更でこれより小さくしない（裏返しはしない）。
pub const MIN_SIZE: i64 = 12_700;
/// 矢印キー1回で動かす量（6pt。PowerPoint のグリッドに近い値）と、細かく動かすとき（1pt）。
pub const NUDGE: i64 = 76_200;
pub const NUDGE_FINE: i64 = 12_700;

/// サイズ変更のつまみ（四隅と各辺の中央）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    NW,
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
}

impl Handle {
    pub const ALL: [Handle; 8] = [
        Handle::NW,
        Handle::N,
        Handle::NE,
        Handle::E,
        Handle::SE,
        Handle::S,
        Handle::SW,
        Handle::W,
    ];

    /// 横・縦の向き（-1 左上側、0 動かない、1 右下側）。
    fn dir(self) -> (i64, i64) {
        match self {
            Handle::NW => (-1, -1),
            Handle::N => (0, -1),
            Handle::NE => (1, -1),
            Handle::E => (1, 0),
            Handle::SE => (1, 1),
            Handle::S => (0, 1),
            Handle::SW => (-1, 1),
            Handle::W => (-1, 0),
        }
    }

    /// 四角 `r` の上でのつまみの中心。
    pub fn point(self, r: &Rect) -> (i64, i64) {
        let (dx, dy) = self.dir();
        let x = r.x.0 + r.width.0 * (dx + 1) / 2;
        let y = r.y.0 + r.height.0 * (dy + 1) / 2;
        (x, y)
    }
}

/// 整列の種類。図形が1つならスライドに対して揃える（PowerPoint と同じ）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
    /// 左右に等間隔（両端の図形は動かさない）。
    DistributeH,
    /// 上下に等間隔。
    DistributeV,
}

impl Align {
    pub const ALL: [Align; 8] = [
        Align::Left,
        Align::Center,
        Align::Right,
        Align::Top,
        Align::Middle,
        Align::Bottom,
        Align::DistributeH,
        Align::DistributeV,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Align::Left => "左揃え",
            Align::Center => "左右中央揃え",
            Align::Right => "右揃え",
            Align::Top => "上揃え",
            Align::Middle => "上下中央揃え",
            Align::Bottom => "下揃え",
            Align::DistributeH => "左右に等間隔",
            Align::DistributeV => "上下に等間隔",
        }
    }
}

/// 重ね順の操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZOrder {
    Front,
    Forward,
    Backward,
    Back,
}

/// 選んだ図形の重ね順を変える操作（順に適用する）と、適用後の選んでいる番号。
/// 選んだもの同士の上下は保ち、レイアウト由来の図形（並びの先頭）より後ろへは行かない。
/// 動かせなければ操作は空。
pub fn z_order_ops(
    slide: usize,
    shapes: &[Shape],
    selected: &[usize],
    to: ZOrder,
) -> (Vec<Op>, Vec<usize>) {
    let base = shapes.iter().take_while(|s| s.inherited).count();
    // 並びを番号の列で持ち、動かしながら操作にする。
    let mut order: Vec<usize> = (0..shapes.len()).collect();
    let mut picked: Vec<usize> = selected
        .iter()
        .copied()
        .filter(|&i| i >= base && i < shapes.len())
        .collect();
    picked.sort_unstable();
    if matches!(to, ZOrder::Forward) {
        picked.reverse();
    }
    let mut ops = Vec::new();
    for (k, &id) in picked.iter().enumerate() {
        let Some(i) = order.iter().position(|&x| x == id) else {
            continue;
        };
        let free = |j: usize| order.get(j).is_some_and(|x| !picked.contains(x));
        let j = match to {
            ZOrder::Front => shapes.len() - 1,
            ZOrder::Back => base + k,
            ZOrder::Forward if free(i + 1) => i + 1,
            ZOrder::Backward if i > base && free(i - 1) => i - 1,
            _ => i,
        };
        if i != j {
            order.remove(i);
            order.insert(j, id);
            ops.push(Op::MoveShape {
                shape: ShapeAddr::top(slide, i),
                to: j,
            });
        }
    }
    let now = selected
        .iter()
        .filter_map(|id| order.iter().position(|x| x == id))
        .collect();
    (ops, now)
}

/// 1枚の中で選んでいる図形（スライド直下の番号、選んだ順）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub shapes: Vec<usize>,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty()
    }

    pub fn contains(&self, i: usize) -> bool {
        self.shapes.contains(&i)
    }

    /// クリック: Shift / ⌘ なしなら選び直す（選択済みの上なら複数選択のまま。そのままドラッグで動かすため）、
    /// ありなら足す・外す。何も無い所なら（足すときを除き）外す。
    pub fn click(&mut self, hit: Option<usize>, add: bool) {
        match (hit, add) {
            (Some(i), true) => {
                if let Some(p) = self.shapes.iter().position(|&s| s == i) {
                    self.shapes.remove(p);
                } else {
                    self.shapes.push(i);
                }
            }
            (Some(i), false) => {
                if !self.contains(i) {
                    self.shapes = vec![i];
                }
            }
            (None, true) => {}
            (None, false) => self.shapes.clear(),
        }
    }

    /// 範囲選択の結果を入れる（足すときは今の選択に加える）。
    pub fn set_marquee(&mut self, found: Vec<usize>, add: bool) {
        if !add {
            self.shapes.clear();
        }
        for i in found {
            if !self.contains(i) {
                self.shapes.push(i);
            }
        }
    }

    /// 元に戻すなどで図形が減った・変わったときに、選べない番号を外す。
    pub fn retain_valid(&mut self, slide: Option<&Slide>) {
        self.shapes.retain(|&i| {
            slide
                .and_then(|s| s.shapes.get(i))
                .is_some_and(|s| !s.inherited)
        });
    }

    /// 選んでいる図形の枠（選んだ順）。
    pub fn rects(&self, slide: &Slide) -> Vec<Rect> {
        self.shapes
            .iter()
            .filter_map(|&i| slide.shapes.get(i).map(|s| s.transform.rect))
            .collect()
    }
}

fn contains(r: &Rect, x: i64, y: i64) -> bool {
    x >= r.x.0 && y >= r.y.0 && x <= r.x.0 + r.width.0 && y <= r.y.0 + r.height.0
}

/// 位置 (x, y) にある一番上の選べる図形。
pub fn hit(slide: &Slide, x: i64, y: i64) -> Option<usize> {
    slide
        .shapes
        .iter()
        .enumerate()
        .rev()
        .find(|(_, s)| {
            !s.inherited
                && if crate::connector::is_connector(s) {
                    crate::connector::near_line(s, (x, y), LINE_HIT)
                } else {
                    contains(&s.transform.rect, x, y)
                }
        })
        .map(|(i, _)| i)
}

/// 2点で囲んだ範囲にすっかり入る選べる図形（下から順）。
pub fn marquee(slide: &Slide, a: (i64, i64), b: (i64, i64)) -> Vec<usize> {
    let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
    let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
    slide
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            let r = s.transform.rect;
            !s.inherited
                && r.x.0 >= x0
                && r.y.0 >= y0
                && r.x.0 + r.width.0 <= x1
                && r.y.0 + r.height.0 <= y1
        })
        .map(|(i, _)| i)
        .collect()
}

/// 四角をすべて囲む四角。
pub fn bounds(rects: &[Rect]) -> Option<Rect> {
    let first = rects.first()?;
    let (mut x0, mut y0) = (first.x.0, first.y.0);
    let (mut x1, mut y1) = (x0 + first.width.0, y0 + first.height.0);
    for r in &rects[1..] {
        x0 = x0.min(r.x.0);
        y0 = y0.min(r.y.0);
        x1 = x1.max(r.x.0 + r.width.0);
        y1 = y1.max(r.y.0 + r.height.0);
    }
    Some(rect(x0, y0, x1 - x0, y1 - y0))
}

fn rect(x: i64, y: i64, w: i64, h: i64) -> Rect {
    Rect {
        x: Emu(x),
        y: Emu(y),
        width: Emu(w),
        height: Emu(h),
    }
}

/// 位置 (x, y) から `tol` 以内のつまみ。
pub fn handle_at(r: &Rect, x: i64, y: i64, tol: i64) -> Option<Handle> {
    Handle::ALL.into_iter().find(|h| {
        let (hx, hy) = h.point(r);
        (x - hx).abs() <= tol && (y - hy).abs() <= tol
    })
}

pub fn moved(r: Rect, dx: i64, dy: i64) -> Rect {
    rect(r.x.0 + dx, r.y.0 + dy, r.width.0, r.height.0)
}

/// つまみ `h` を (dx, dy) だけ動かした後の四角。反対側の辺（角）は動かない。
/// `keep_ratio`（Shift。写真は逆で、何も押さないとき）なら角のつまみで縦横比を保つ（大きく変わった方に合わせる）。
pub fn resize(r: Rect, h: Handle, dx: i64, dy: i64, keep_ratio: bool) -> Rect {
    let (sx, sy) = h.dir();
    let mut w = (r.width.0 + sx * dx).max(MIN_SIZE);
    let mut hh = (r.height.0 + sy * dy).max(MIN_SIZE);
    if sx == 0 {
        w = r.width.0;
    }
    if sy == 0 {
        hh = r.height.0;
    }
    // shortcut: 辺のつまみでは比率を保たない（PowerPoint は中心で反対の向きも伸ばす）。必要になったら足す。
    if keep_ratio && sx != 0 && sy != 0 && r.width.0 > 0 && r.height.0 > 0 {
        let kw = w as f64 / r.width.0 as f64;
        let kh = hh as f64 / r.height.0 as f64;
        let k = if (kw - 1.0).abs() >= (kh - 1.0).abs() {
            kw
        } else {
            kh
        };
        w = ((r.width.0 as f64 * k).round() as i64).max(MIN_SIZE);
        hh = ((r.height.0 as f64 * k).round() as i64).max(MIN_SIZE);
    }
    let x = if sx < 0 { r.x.0 + r.width.0 - w } else { r.x.0 };
    let y = if sy < 0 {
        r.y.0 + r.height.0 - hh
    } else {
        r.y.0
    };
    rect(x, y, w, hh)
}

/// 枠 `from` を `to` に変えたとき、中の四角 `r` が移る先（複数選択のサイズ変更）。
pub fn rescale(r: Rect, from: &Rect, to: &Rect) -> Rect {
    let map = |v: i64, o0: i64, l0: i64, o1: i64, l1: i64| -> i64 {
        if l0 == 0 {
            return o1 + (v - o0);
        }
        o1 + ((v - o0) as f64 * l1 as f64 / l0 as f64).round() as i64
    };
    let x0 = map(r.x.0, from.x.0, from.width.0, to.x.0, to.width.0);
    let y0 = map(r.y.0, from.y.0, from.height.0, to.y.0, to.height.0);
    let x1 = map(
        r.x.0 + r.width.0,
        from.x.0,
        from.width.0,
        to.x.0,
        to.width.0,
    );
    let y1 = map(
        r.y.0 + r.height.0,
        from.y.0,
        from.height.0,
        to.y.0,
        to.height.0,
    );
    rect(x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
}

/// 整列の後の四角（入力と同じ順）。図形が1つならスライド `(幅, 高さ)` に対して揃える。
pub fn align(rects: &[Rect], how: Align, slide: (i64, i64)) -> Vec<Rect> {
    let frame = if rects.len() == 1 {
        rect(0, 0, slide.0, slide.1)
    } else {
        match bounds(rects) {
            Some(b) => b,
            None => return Vec::new(),
        }
    };
    let (fx, fy, fw, fh) = (frame.x.0, frame.y.0, frame.width.0, frame.height.0);
    match how {
        Align::DistributeH if rects.len() > 1 => distribute(rects, true),
        Align::DistributeV if rects.len() > 1 => distribute(rects, false),
        _ => rects
            .iter()
            .map(|r| {
                let (w, h) = (r.width.0, r.height.0);
                let (x, y) = match how {
                    Align::Left => (fx, r.y.0),
                    Align::Center | Align::DistributeH => (fx + (fw - w) / 2, r.y.0),
                    Align::Right => (fx + fw - w, r.y.0),
                    Align::Top => (r.x.0, fy),
                    Align::Middle | Align::DistributeV => (r.x.0, fy + (fh - h) / 2),
                    Align::Bottom => (r.x.0, fy + fh - h),
                };
                rect(x, y, w, h)
            })
            .collect(),
    }
}

/// 端の2つを動かさず、間の隙間を同じにする。隙間の端数は丸めて、累積でずれないようにする。
fn distribute(rects: &[Rect], horizontal: bool) -> Vec<Rect> {
    let pos = |r: &Rect| if horizontal { r.x.0 } else { r.y.0 };
    let len = |r: &Rect| {
        if horizontal { r.width.0 } else { r.height.0 }
    };
    let mut order: Vec<usize> = (0..rects.len()).collect();
    order.sort_by_key(|&i| (pos(&rects[i]), i));
    let (Some(&first), Some(&last)) = (order.first(), order.last()) else {
        return Vec::new();
    };
    let start = pos(&rects[first]);
    let span = pos(&rects[last]) + len(&rects[last]) - start;
    let total: i64 = rects.iter().map(len).sum();
    let gaps = (span - total) as f64;
    let n = (rects.len() - 1) as f64;
    let mut out = rects.to_vec();
    let mut used = 0;
    for (k, &i) in order.iter().enumerate() {
        let p = start + used + (gaps * k as f64 / n).round() as i64;
        used += len(&rects[i]);
        out[i] = if horizontal {
            rect(p, rects[i].y.0, rects[i].width.0, rects[i].height.0)
        } else {
            rect(rects[i].x.0, p, rects[i].width.0, rects[i].height.0)
        };
    }
    out
}

/// 矢印キーで動かす量。矢印以外は `None`。
pub fn nudge(key: &str, fine: bool) -> Option<(i64, i64)> {
    let d = if fine { NUDGE_FINE } else { NUDGE };
    match key {
        "left" => Some((-d, 0)),
        "right" => Some((d, 0)),
        "up" => Some((0, -d)),
        "down" => Some((0, d)),
        _ => None,
    }
}

/// 選んだ図形に新しい枠 `rects`（選んだ順）を当てる操作。変わらない図形の操作は作らない
/// （クリックだけで履歴を増やさない）。回転・反転はそのまま。
pub fn transform_ops(slide: &Slide, index: usize, sel: &Selection, rects: &[Rect]) -> Vec<Op> {
    sel.shapes
        .iter()
        .zip(rects)
        .filter_map(|(&i, &r)| {
            let s = slide.shapes.get(i)?;
            (s.transform.rect != r).then(|| {
                let mut transform = s.transform;
                transform.rect = r;
                Op::SetTransform {
                    shape: ShapeAddr::top(index, i),
                    transform,
                }
            })
        })
        .collect()
}

/// 画面の位置（論理ピクセル）を EMU に直す。`area` はスライドの白地の (左, 上, 右, 下)。
/// ドラッグはスライドの外にも出るので、範囲で切らない。
pub fn to_emu(area: (f32, f32, f32, f32), size: (i64, i64), x: f32, y: f32) -> (i64, i64) {
    let (w, h) = (area.2 - area.0, area.3 - area.1);
    if w <= 0.0 || h <= 0.0 {
        return (0, 0);
    }
    (
        (f64::from((x - area.0) / w) * size.0 as f64).round() as i64,
        (f64::from((y - area.1) / h) * size.1 as f64).round() as i64,
    )
}

/// EMU の四角を画面の (左, 上, 幅, 高さ) に直す。
pub fn to_px(area: (f32, f32, f32, f32), size: (i64, i64), r: &Rect) -> (f32, f32, f32, f32) {
    let sx = if size.0 > 0 {
        (area.2 - area.0) / size.0 as f32
    } else {
        0.0
    };
    let sy = if size.1 > 0 {
        (area.3 - area.1) / size.1 as f32
    } else {
        0.0
    };
    (
        area.0 + r.x.0 as f32 * sx,
        area.1 + r.y.0 as f32 * sy,
        r.width.0 as f32 * sx,
        r.height.0 as f32 * sy,
    )
}

/// マウスで行っている操作。押した位置からの差で結果を出し、離したときに1回だけ適用する。
#[derive(Clone, Debug, PartialEq)]
pub enum Gesture {
    /// 選んだ図形をまとめて動かす。
    Move { start: (i64, i64), now: (i64, i64) },
    /// つまみでサイズを変える（複数選択なら全体の枠を変え、中の図形を同じ比率で変える）。
    Resize {
        handle: Handle,
        start: (i64, i64),
        now: (i64, i64),
        keep_ratio: bool,
    },
    /// 選んだ線の端（0 が始点、1 が終点）を動かす。
    End {
        end: usize,
        start: (i64, i64),
        now: (i64, i64),
    },
    /// 何も無い所から囲んで選ぶ。
    Marquee {
        start: (i64, i64),
        now: (i64, i64),
        add: bool,
    },
}

impl Gesture {
    pub fn update(&mut self, p: (i64, i64), shift: bool) {
        match self {
            Gesture::Move { now, .. } | Gesture::Marquee { now, .. } | Gesture::End { now, .. } => {
                *now = p
            }
            Gesture::Resize {
                now, keep_ratio, ..
            } => {
                *now = p;
                *keep_ratio = shift;
            }
        }
    }

    /// 選んだ図形の、操作の途中（または終わり）の枠。囲んで選ぶときは `None`。
    pub fn preview(&self, rects: &[Rect]) -> Option<Vec<Rect>> {
        match *self {
            Gesture::Move { start, now } => Some(
                rects
                    .iter()
                    .map(|&r| moved(r, now.0 - start.0, now.1 - start.1))
                    .collect(),
            ),
            Gesture::Resize {
                handle,
                start,
                now,
                keep_ratio,
            } => {
                let from = bounds(rects)?;
                let to = resize(from, handle, now.0 - start.0, now.1 - start.1, keep_ratio);
                Some(if rects.len() == 1 {
                    vec![to]
                } else {
                    rects.iter().map(|&r| rescale(r, &from, &to)).collect()
                })
            }
            Gesture::End { .. } | Gesture::Marquee { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::edit::History;
    use ppew_core::model::{Presentation, Shape, ShapeKind, Transform};

    fn shape(x: i64, y: i64, w: i64, h: i64) -> Shape {
        Shape {
            id: 1,
            name: String::new(),
            transform: Transform {
                rect: rect(x, y, w, h),
                rotation: 0,
                flip_h: false,
                flip_v: false,
            },
            kind: ShapeKind::Unsupported { fallback: None },
            source: Default::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }
    }

    #[test]
    fn z_order_moves_and_undoes() {
        let mut slide = slide();
        for (i, s) in slide.shapes.iter_mut().enumerate() {
            s.id = i as u32;
        }
        let mut pres = Presentation {
            slides: vec![slide],
            ..Default::default()
        };
        let ids = |p: &Presentation| p.slides[0].shapes.iter().map(|s| s.id).collect::<Vec<_>>();
        // 0 はレイアウト由来。(選択, 操作, 後の並び, 後の選択)
        for (selected, to, want, now) in [
            (&[1][..], ZOrder::Front, [0, 2, 3, 1], &[3][..]),
            (&[1], ZOrder::Forward, [0, 2, 1, 3], &[2]),
            (&[3], ZOrder::Backward, [0, 1, 3, 2], &[2]),
            (&[3], ZOrder::Back, [0, 3, 1, 2], &[1]),
            (&[2, 1], ZOrder::Front, [0, 3, 1, 2], &[3, 2]),
            (&[3, 2], ZOrder::Back, [0, 2, 3, 1], &[2, 1]),
            (&[1, 2], ZOrder::Forward, [0, 3, 1, 2], &[2, 3]),
            (&[2, 3], ZOrder::Backward, [0, 2, 3, 1], &[1, 2]),
        ] {
            let (ops, after) = z_order_ops(0, &pres.slides[0].shapes, selected, to);
            let mut h = History::new();
            h.apply_group(&mut pres, ops).unwrap();
            assert_eq!(ids(&pres), want, "{selected:?} {to:?}");
            assert_eq!(after, now, "{selected:?} {to:?}");
            h.undo(&mut pres).unwrap();
            assert_eq!(ids(&pres), [0, 1, 2, 3], "{selected:?} {to:?}");
            h.redo(&mut pres).unwrap();
            assert_eq!(ids(&pres), want, "{selected:?} {to:?}");
            h.undo(&mut pres).unwrap();
        }
        // これ以上動かせないもの・レイアウト由来の図形は何もしない
        for (selected, to) in [
            (&[3][..], ZOrder::Front),
            (&[3], ZOrder::Forward),
            (&[1], ZOrder::Back),
            (&[1], ZOrder::Backward),
            (&[2, 3], ZOrder::Forward),
            (&[0], ZOrder::Front),
        ] {
            let (ops, _) = z_order_ops(0, &pres.slides[0].shapes, selected, to);
            assert!(ops.is_empty(), "{selected:?} {to:?}");
        }
    }

    fn slide() -> Slide {
        let mut decor = shape(0, 0, 1000, 1000);
        decor.inherited = true;
        Slide {
            shapes: vec![
                decor,
                shape(100, 100, 200, 100),
                shape(250, 150, 200, 200),
                shape(600, 600, 100, 100),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn selection_transform_hit_picks_topmost_and_skips_master() {
        let s = slide();
        assert_eq!(hit(&s, 260, 160), Some(2));
        assert_eq!(hit(&s, 150, 150), Some(1));
        assert_eq!(hit(&s, 310, 100), None); // 飾りしか無い
        assert_eq!(hit(&s, 100, 100), Some(1)); // 辺の上も当たり
        assert_eq!(hit(&s, 99, 100), None);
        assert_eq!(marquee(&s, (500, 0), (0, 500)), vec![1, 2]);
        assert_eq!(marquee(&s, (0, 0), (449, 500)), vec![1]);
    }

    #[test]
    fn selection_transform_click_and_shift_click() {
        let mut sel = Selection::default();
        sel.click(Some(1), false);
        sel.click(Some(2), true);
        assert_eq!(sel.shapes, vec![1, 2]);
        sel.click(Some(2), false); // 選択済みの上はそのまま（まとめて動かす）
        assert_eq!(sel.shapes, vec![1, 2]);
        sel.click(Some(1), true);
        assert_eq!(sel.shapes, vec![2]);
        sel.click(None, true);
        assert_eq!(sel.shapes, vec![2]);
        sel.click(None, false);
        assert!(sel.is_empty());
        sel.set_marquee(vec![1, 3], false);
        sel.set_marquee(vec![3, 2], true);
        assert_eq!(sel.shapes, vec![1, 3, 2]);
        let mut s = slide();
        s.shapes.truncate(3);
        sel.retain_valid(Some(&s));
        assert_eq!(sel.shapes, vec![1, 2]);
        sel.shapes.push(0); // 飾りは外れる
        sel.retain_valid(Some(&s));
        assert_eq!(sel.shapes, vec![1, 2]);
    }

    #[test]
    fn selection_transform_handles() {
        let r = rect(100, 200, 400, 300);
        assert_eq!(Handle::NW.point(&r), (100, 200));
        assert_eq!(Handle::SE.point(&r), (500, 500));
        assert_eq!(Handle::E.point(&r), (500, 350));
        assert_eq!(handle_at(&r, 305, 495, 10), Some(Handle::S));
        assert_eq!(handle_at(&r, 300, 350, 10), None);
    }

    /// 1000 倍した四角（つまみの最小の大きさより十分大きい値で試す）。
    fn rk(x: i64, y: i64, w: i64, h: i64) -> Rect {
        rect(x * K, y * K, w * K, h * K)
    }
    const K: i64 = 1000;

    #[test]
    fn selection_transform_resize_keeps_opposite_side() {
        let r = rk(100, 100, 400, 200);
        let rs = |h, dx: i64, dy: i64| resize(r, h, dx * K, dy * K, false);
        assert_eq!(rs(Handle::SE, 100, 50), rk(100, 100, 500, 250));
        assert_eq!(rs(Handle::NW, 100, 50), rk(200, 150, 300, 150));
        assert_eq!(rs(Handle::E, 100, 999), rk(100, 100, 500, 200));
        assert_eq!(rs(Handle::N, 999, -50), rk(100, 50, 400, 250));
        // 小さくしすぎない・裏返さない
        let tiny = rs(Handle::W, 10_000, 0);
        assert_eq!(tiny, rect(500 * K - MIN_SIZE, 100 * K, MIN_SIZE, 200 * K));
    }

    #[test]
    fn selection_transform_shift_keeps_ratio() {
        let r = rk(0, 0, 400, 200);
        let rs = |h, dx: i64, dy: i64| resize(r, h, dx * K, dy * K, true);
        // 横が大きく変わった → 横に合わせる（2倍）
        assert_eq!(rs(Handle::SE, 400, 10), rk(0, 0, 800, 400));
        // 左上の角でも右下は動かない
        assert_eq!(rs(Handle::NW, -10, -200), rk(-400, -200, 800, 400));
        // 辺のつまみは比率を見ない
        assert_eq!(rs(Handle::E, 400, 0), rk(0, 0, 800, 200));
    }

    #[test]
    fn selection_transform_multi_resize_scales_members() {
        let big = [rk(0, 0, 100, 100), rk(200, 100, 200, 100)];
        let g = Gesture::Resize {
            handle: Handle::SE,
            start: (400 * K, 200 * K),
            now: (800 * K, 400 * K),
            keep_ratio: false,
        };
        assert_eq!(
            g.preview(&big),
            Some(vec![rk(0, 0, 200, 200), rk(400, 200, 400, 200)])
        );
        let rects = [rect(0, 0, 100, 100), rect(200, 100, 200, 100)];
        let m = Gesture::Move {
            start: (0, 0),
            now: (5, -7),
        };
        assert_eq!(
            m.preview(&rects),
            Some(vec![rect(5, -7, 100, 100), rect(205, 93, 200, 100)])
        );
    }

    #[test]
    fn selection_transform_align_and_distribute() {
        let rs = [
            rect(100, 0, 50, 10),
            rect(300, 40, 100, 20),
            rect(0, 90, 20, 30),
        ];
        let left = align(&rs, Align::Left, (1000, 1000));
        assert!(left.iter().all(|r| r.x.0 == 0));
        let right = align(&rs, Align::Right, (1000, 1000));
        assert!(right.iter().all(|r| r.x.0 + r.width.0 == 400));
        let top = align(&rs, Align::Top, (1000, 1000));
        assert!(top.iter().all(|r| r.y.0 == 0));
        let bottom = align(&rs, Align::Bottom, (1000, 1000));
        assert!(bottom.iter().all(|r| r.y.0 + r.height.0 == 120));
        let center = align(&rs, Align::Center, (1000, 1000));
        assert_eq!(center[1].x.0, 150);
        let middle = align(&rs, Align::Middle, (1000, 1000));
        assert_eq!(middle[2].y.0, 45);
        // 等間隔: 左から 0..20, 100..150, 300..400 → 隙間 (400-170)/2 = 115
        let d = align(&rs, Align::DistributeH, (1000, 1000));
        assert_eq!(d[2].x.0, 0);
        assert_eq!(d[0].x.0, 135);
        assert_eq!(d[1].x.0, 300);
        assert_eq!(d[0].y, rs[0].y);
        let v = align(&rs, Align::DistributeV, (1000, 1000));
        assert_eq!(v.iter().map(|r| r.y.0).collect::<Vec<_>>(), vec![0, 40, 90]);
        // 1つならスライドに揃える
        let one = align(&rs[..1], Align::Center, (1000, 1000));
        assert_eq!(one[0].x.0, 475);
        let one = align(&rs[..1], Align::Bottom, (1000, 1000));
        assert_eq!(one[0].y.0, 990);
        assert!(align(&[], Align::Left, (1, 1)).is_empty());
    }

    #[test]
    fn selection_transform_pixel_conversion() {
        let area = (100.0, 50.0, 300.0, 150.0);
        let size = (2000, 1000);
        assert_eq!(to_emu(area, size, 100.0, 50.0), (0, 0));
        assert_eq!(to_emu(area, size, 200.0, 100.0), (1000, 500));
        assert_eq!(to_emu(area, size, 0.0, 0.0), (-1000, -500)); // 外も直す
        assert_eq!(to_emu((0.0, 0.0, 0.0, 10.0), size, 5.0, 5.0), (0, 0));
        assert_eq!(
            to_px(area, size, &rect(1000, 500, 200, 100)),
            (200.0, 100.0, 20.0, 10.0)
        );
    }

    #[test]
    fn selection_transform_nudge_keys() {
        assert_eq!(nudge("left", false), Some((-NUDGE, 0)));
        assert_eq!(nudge("down", true), Some((0, NUDGE_FINE)));
        assert_eq!(nudge("a", false), None);
    }

    #[test]
    fn selection_transform_align_is_one_undo() -> Result<(), ppew_core::edit::EditError> {
        let mut pres = Presentation {
            slide_size: (Emu(1000), Emu(1000)),
            slides: vec![slide()],
            fonts_used: Vec::new(),
            layouts: Vec::new(),
            ..Presentation::default()
        };
        let orig = pres.clone();
        let sel = Selection {
            shapes: vec![1, 2, 3],
        };
        let rects = align(&sel.rects(&pres.slides[0]), Align::Left, (1000, 1000));
        let ops = transform_ops(&pres.slides[0], 0, &sel, &rects);
        assert_eq!(ops.len(), 2); // 1つ目は動かない
        let mut h = History::new();
        h.apply_group(&mut pres, ops)?;
        assert!(
            pres.slides[0].shapes[1..]
                .iter()
                .all(|s| s.transform.rect.x.0 == 100)
        );
        assert!(h.undo(&mut pres)?);
        assert_eq!(pres, orig);
        assert!(!h.can_undo());
        // 動かないクリックは操作を作らない
        let same = sel.rects(&pres.slides[0]);
        assert!(transform_ops(&pres.slides[0], 0, &sel, &same).is_empty());
        Ok(())
    }

    #[test]
    fn only_empty_placeholders_of_the_slide_are_outlined() {
        use ppew_core::model::{Geometry, Placeholder, Run, Shape, ShapeKind, Slide, TextBody};
        let shape = |placeholder: bool, text: &str, inherited: bool| {
            let mut body = TextBody::default();
            let mut p = ppew_core::model::Paragraph::default();
            p.runs.push(Run {
                text: text.into(),
                ..Run::default()
            });
            body.paragraphs.push(p);
            Shape {
                id: 1,
                name: String::new(),
                transform: Default::default(),
                kind: ShapeKind::Geometry(Geometry {
                    text: Some(body),
                    ..Geometry::default()
                }),
                source: Default::default(),
                inherited,
                hyperlink: None,
                placeholder: placeholder.then(|| Placeholder {
                    kind: "title".into(),
                    idx: None,
                }),
            }
        };
        let slide = Slide {
            shapes: vec![
                shape(true, "", false),
                shape(true, "a", false),
                shape(false, "", false),
                shape(true, "", true),
            ],
            ..Slide::default()
        };
        assert_eq!(super::empty_placeholders(&slide).len(), 1);
    }
}
