//! `DisplayList` を画面に描く（M1-T04）。Slides と Sheets（表の上のグラフ）が共用する（D-053）。
//!
//! - `walk` が変換と切り抜きの入れ子を解き、命令ごとに「今の変換・切り抜き」を `Sink` に渡す。
//!   ここはウィンドウなしでテストできる。GPUI への出力は `paint` が受け持つ。
//! - 文字の配置・図形の形は計算し直さない。`DisplayList` の座標に変換を掛けるだけ。

mod face;
mod outline;
pub mod paint;
mod thumb;

use ppew_core::display_list::{
    Affine, DisplayItem, DisplayList, ImageId, Paint, Path, PathEl, Point, Size,
};
use ppew_core::layout::mul;

/// 画面上の軸に沿った矩形（論理ピクセル）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn intersect(self, o: Rect) -> Rect {
        Rect {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1),
            y1: self.y1.min(o.y1),
        }
    }

    pub fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    /// 点の集まりを囲む矩形。点が無ければ `None`。
    fn bounding(points: impl Iterator<Item = Point>) -> Option<Rect> {
        points.fold(None, |r, p| {
            Some(match r {
                None => Rect {
                    x0: p.x,
                    y0: p.y,
                    x1: p.x,
                    y1: p.y,
                },
                Some(r) => Rect {
                    x0: r.x0.min(p.x),
                    y0: r.y0.min(p.y),
                    x1: r.x1.max(p.x),
                    y1: r.y1.max(p.y),
                },
            })
        })
    }
}

/// スライド（ポイント）を、幅 `w`・高さ `h` の領域の中央に縦横比を保って収める変換。
/// `margin` は四辺の余白（ピクセル）。領域やスライドが潰れていれば `None`。
fn fit(slide: Size, w: f32, h: f32, margin: f32) -> Option<Affine> {
    let (aw, ah) = (w - 2.0 * margin, h - 2.0 * margin);
    if slide.width <= 0.0 || slide.height <= 0.0 || aw <= 0.0 || ah <= 0.0 {
        return None;
    }
    let s = (aw / slide.width).min(ah / slide.height);
    let (ox, oy) = ((w - slide.width * s) / 2.0, (h - slide.height * s) / 2.0);
    Some(Affine([s, 0.0, 0.0, s, ox, oy]))
}

fn apply(a: &Affine, p: Point) -> Point {
    let [a0, a1, a2, a3, a4, a5] = a.0;
    Point {
        x: a0 * p.x + a2 * p.y + a4,
        y: a1 * p.x + a3 * p.y + a5,
    }
}

/// 変換の拡大率（面積の比の平方根）。線の太さ・文字の大きさに掛ける。
fn scale_of(a: &Affine) -> f32 {
    let [a0, a1, a2, a3, ..] = a.0;
    (a0 * a3 - a1 * a2).abs().sqrt()
}

/// 線形グラデーションの向きを、GPUI（CSS）の角度に直す。0 = 上向き、時計回りに増える。
fn css_angle(a: &Affine, start: Point, end: Point) -> f32 {
    let (s, e) = (apply(a, start), apply(a, end));
    let (dx, dy) = (e.x - s.x, e.y - s.y);
    dx.atan2(-dy).to_degrees().rem_euclid(360.0)
}

/// 形を変換して、軸に沿って囲む矩形にする（制御点も含めるので少し大きめ）。
fn path_bounds(a: &Affine, path: &Path) -> Option<Rect> {
    Rect::bounding(path.0.iter().flat_map(|el| {
        let pts: Vec<Point> = match *el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => vec![p],
            PathEl::QuadTo(c, p) => vec![c, p],
            PathEl::CubicTo(c1, c2, p) => vec![c1, c2, p],
            PathEl::Close => vec![],
        };
        pts.into_iter().map(|p| apply(a, p))
    }))
}

/// 1つの命令を描くときの状態。
#[derive(Clone, Copy, Debug, PartialEq)]
struct State {
    /// スライドの座標 → 画面の論理ピクセル。
    transform: Affine,
    /// 画面の論理ピクセルでの切り抜き。
    clip: Rect,
}

/// `walk` から呼ばれる描き手。
trait Sink {
    fn fill(&mut self, path: &Path, paint: &Paint, st: &State);
    fn stroke(&mut self, path: &Path, paint: &Paint, width: f32, dash: &[f32], st: &State);
    fn image(&mut self, image: ImageId, origin: Point, size: Size, st: &State);
    /// `item` は必ず `DisplayItem::Glyphs`。
    fn glyphs(&mut self, item: &DisplayItem, st: &State);
}

/// 描画命令を順に解き、`base`（スライド → 画面）と `clip` から始めて `Sink` に渡す。
/// `Pop` が多すぎても少なすぎても落ちない（多い分は無視、足りない分は最後に捨てる）。
fn walk(list: &DisplayList, base: Affine, clip: Rect, sink: &mut impl Sink) {
    let mut st = State {
        transform: base,
        clip,
    };
    let mut stack: Vec<State> = Vec::new();
    for item in &list.items {
        match item {
            DisplayItem::PushTransform(a) => {
                stack.push(st);
                st.transform = mul(st.transform, *a);
            }
            DisplayItem::PushClip(path) => {
                stack.push(st);
                // shortcut: 切り抜きは形を囲む矩形で近似（GPUI の切り抜きは軸に沿った矩形だけ）。
                // 円や回転した形の切り抜きが崩れる見本が出たら、形のマスクを検討する。
                st.clip = match path_bounds(&st.transform, path) {
                    Some(r) => st.clip.intersect(r),
                    None => Rect {
                        x1: st.clip.x0,
                        y1: st.clip.y0,
                        ..st.clip
                    },
                };
            }
            DisplayItem::Pop => {
                if let Some(prev) = stack.pop() {
                    st = prev;
                }
            }
            _ if st.clip.is_empty() => {}
            DisplayItem::Fill { path, paint } => sink.fill(path, paint, &st),
            DisplayItem::Stroke { path, paint, width } => {
                sink.stroke(path, paint, *width, &[], &st)
            }
            DisplayItem::DashedStroke {
                path,
                paint,
                width,
                dash,
            } => sink.stroke(path, paint, *width, dash, &st),
            DisplayItem::Image {
                image,
                origin,
                size,
            } => sink.image(*image, *origin, *size, &st),
            DisplayItem::Glyphs { .. } => sink.glyphs(item, &st),
            DisplayItem::Highlight {
                origin: o,
                size,
                color,
            } => {
                let (x1, y1) = (o.x + size.width, o.y + size.height);
                let p = |x, y| Point { x, y };
                let els = vec![
                    PathEl::MoveTo(*o),
                    PathEl::LineTo(p(x1, o.y)),
                    PathEl::LineTo(p(x1, y1)),
                    PathEl::LineTo(p(o.x, y1)),
                    PathEl::Close,
                ];
                sink.fill(&Path(els), &Paint::Solid(*color), &st);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::model::Color;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn fit_keeps_aspect_and_centers() {
        // 16:9 のスライドを横長の領域へ: 高さで決まり、左右に余白。
        let s = Size {
            width: 960.0,
            height: 540.0,
        };
        let a = fit(s, 1600.0, 600.0, 0.0).unwrap();
        let [sx, _, _, sy, ox, oy] = a.0;
        assert!(approx(sx, 600.0 / 540.0) && approx(sx, sy));
        assert!(approx(oy, 0.0));
        assert!(approx(ox, (1600.0 - 960.0 * sx) / 2.0));
        // 縦長の領域へ: 幅で決まり、上下に余白。余白の分だけ内側に収まる。
        let a = fit(s, 500.0, 1000.0, 10.0).unwrap();
        let [sx, _, _, _, ox, oy] = a.0;
        assert!(approx(sx, 480.0 / 960.0));
        assert!(approx(ox, 10.0));
        assert!(approx(oy, (1000.0 - 540.0 * sx) / 2.0));
    }

    #[test]
    fn fit_rejects_degenerate() {
        let s = Size {
            width: 960.0,
            height: 540.0,
        };
        assert!(fit(s, 10.0, 10.0, 8.0).is_none());
        assert!(fit(Size::default(), 100.0, 100.0, 0.0).is_none());
    }

    #[test]
    fn css_angle_directions() {
        let id = Affine::IDENTITY;
        let o = Point::default();
        let right = Point { x: 1.0, y: 0.0 };
        let down = Point { x: 0.0, y: 1.0 };
        assert!(approx(css_angle(&id, o, right), 90.0));
        assert!(approx(css_angle(&id, o, down), 180.0));
        assert!(approx(css_angle(&id, o, Point { x: 0.0, y: -1.0 }), 0.0));
        // 90度回転（x → y）で右向きは下向きになる。
        let rot = Affine([0.0, 1.0, -1.0, 0.0, 0.0, 0.0]);
        assert!(approx(css_angle(&rot, o, right), 180.0));
    }

    #[derive(Default)]
    struct Rec(Vec<(&'static str, State)>);

    impl Sink for Rec {
        fn fill(&mut self, _: &Path, _: &Paint, st: &State) {
            self.0.push(("fill", *st));
        }
        fn stroke(&mut self, _: &Path, _: &Paint, _: f32, _: &[f32], st: &State) {
            self.0.push(("stroke", *st));
        }
        fn image(&mut self, _: ImageId, _: Point, _: Size, st: &State) {
            self.0.push(("image", *st));
        }
        fn glyphs(&mut self, _: &DisplayItem, st: &State) {
            self.0.push(("glyphs", *st));
        }
    }

    fn rect_path(x0: f32, y0: f32, x1: f32, y1: f32) -> Path {
        Path(vec![
            PathEl::MoveTo(Point { x: x0, y: y0 }),
            PathEl::LineTo(Point { x: x1, y: y0 }),
            PathEl::LineTo(Point { x: x1, y: y1 }),
            PathEl::LineTo(Point { x: x0, y: y1 }),
            PathEl::Close,
        ])
    }

    fn fill() -> DisplayItem {
        DisplayItem::Fill {
            path: rect_path(0.0, 0.0, 1.0, 1.0),
            paint: Paint::Solid(Color::BLACK),
        }
    }

    const BIG: Rect = Rect {
        x0: -1e6,
        y0: -1e6,
        x1: 1e6,
        y1: 1e6,
    };

    #[test]
    fn highlight_is_drawn_as_fill() {
        let list = DisplayList {
            items: vec![DisplayItem::Highlight {
                origin: Point { x: 1.0, y: 2.0 },
                size: Size {
                    width: 3.0,
                    height: 4.0,
                },
                color: Color::BLACK,
            }],
            ..DisplayList::default()
        };
        let mut rec = Rec::default();
        walk(&list, Affine::IDENTITY, BIG, &mut rec);
        assert_eq!(rec.0.len(), 1);
        assert_eq!(rec.0[0].0, "fill");
    }

    #[test]
    fn nested_transforms_compose_and_pop_restores() {
        let list = DisplayList {
            items: vec![
                DisplayItem::PushTransform(Affine::translate(10.0, 0.0)),
                DisplayItem::PushTransform(Affine([2.0, 0.0, 0.0, 2.0, 0.0, 5.0])),
                fill(),
                DisplayItem::Pop,
                fill(),
                DisplayItem::Pop,
                fill(),
            ],
            ..DisplayList::default()
        };
        let base = Affine([0.5, 0.0, 0.0, 0.5, 100.0, 0.0]);
        let mut rec = Rec::default();
        walk(&list, base, BIG, &mut rec);
        let t: Vec<Affine> = rec.0.iter().map(|(_, s)| s.transform).collect();
        // 内側: base · translate(10,0) · scale2+translate(0,5)。点 (1,1) → base(10+2, 2+5)。
        let p = apply(&t[0], Point { x: 1.0, y: 1.0 });
        assert!(approx(p.x, 100.0 + 0.5 * 12.0) && approx(p.y, 0.5 * 7.0));
        assert!(approx(scale_of(&t[0]), 1.0));
        assert_eq!(t[1], mul(base, Affine::translate(10.0, 0.0)));
        assert_eq!(t[2], base);
    }

    #[test]
    fn clip_intersects_and_skips_empty() {
        let list = DisplayList {
            items: vec![
                DisplayItem::PushClip(rect_path(0.0, 0.0, 50.0, 50.0)),
                DisplayItem::PushTransform(Affine::translate(40.0, 40.0)),
                DisplayItem::PushClip(rect_path(0.0, 0.0, 50.0, 50.0)),
                fill(),
                DisplayItem::Pop,
                // 外側の切り抜き（0〜50）と重ならない切り抜き（平行移動で 100〜110）の中は描かない。
                DisplayItem::PushClip(rect_path(60.0, 60.0, 70.0, 70.0)),
                fill(),
                DisplayItem::Pop,
                DisplayItem::Pop,
                DisplayItem::Pop,
                fill(),
            ],
            ..DisplayList::default()
        };
        let mut rec = Rec::default();
        walk(&list, Affine::IDENTITY, BIG, &mut rec);
        assert_eq!(rec.0.len(), 2);
        assert_eq!(
            rec.0[0].1.clip,
            Rect {
                x0: 40.0,
                y0: 40.0,
                x1: 50.0,
                y1: 50.0
            }
        );
        assert_eq!(rec.0[1].1.clip, BIG);
    }

    #[test]
    fn unbalanced_pops_do_not_panic() {
        let list = DisplayList {
            items: vec![
                DisplayItem::Pop,
                fill(),
                DisplayItem::PushTransform(Affine::translate(1.0, 1.0)),
            ],
            ..DisplayList::default()
        };
        let mut rec = Rec::default();
        walk(&list, Affine::IDENTITY, BIG, &mut rec);
        assert_eq!(rec.0.len(), 1);
        assert_eq!(rec.0[0].1.transform, Affine::IDENTITY);
    }
}
