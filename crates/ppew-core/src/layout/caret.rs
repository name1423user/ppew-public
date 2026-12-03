//! 文字の枠のカーソル・当たり判定・選択範囲（M3-T03）。
//!
//! 座標はすべて「文字の枠の座標」（図形の左上が原点、回転・反転の前、単位はポイント）。
//! 画面の座標からは `shape_affine(t, false)` の逆変換（[`invert`]）で戻してから渡す。
//! 配置は描画と同じ `text::place` を使うので、カーソルと描いた文字の位置は必ずそろう。

use parley::{Affinity, BoundingBox, Cursor, Layout, Selection};

use super::text::{Para, Placed, place};
use super::{FontSystem, Ink};
use crate::display_list::{Affine, Point, Size};
use crate::edit::TextPos;
use crate::model::TextBody;

/// 枠の座標の四角形（カーソルは幅 0）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// 配置済みの文字の枠。文字を変えたら作り直す。
pub struct TextBoxLayout {
    placed: Placed,
}

/// `body` を大きさ `size` の枠に配置する（描画の `layout_slide` と同じ結果）。
pub fn layout_text_box(fonts: &mut FontSystem, body: &TextBody, size: Size) -> TextBoxLayout {
    TextBoxLayout {
        placed: place(fonts, body, size),
    }
}

/// 逆変換。つぶれた変換（大きさ 0）は `None`。
pub fn invert(a: Affine) -> Option<Affine> {
    let [a0, b0, c0, d0, e0, f0] = a.0;
    let det = a0 * d0 - b0 * c0;
    if det.abs() < f32::EPSILON {
        return None;
    }
    let (ia, ib, ic, id) = (d0 / det, -b0 / det, -c0 / det, a0 / det);
    Some(Affine([
        ia,
        ib,
        ic,
        id,
        -(ia * e0 + ic * f0),
        -(ib * e0 + id * f0),
    ]))
}

/// 点に変換を掛ける。
pub fn transform_point(a: Affine, p: Point) -> Point {
    let [a0, b0, c0, d0, e0, f0] = a.0;
    Point {
        x: a0 * p.x + c0 * p.y + e0,
        y: b0 * p.x + d0 * p.y + f0,
    }
}

impl TextBoxLayout {
    /// 段落の数（0 なら文字が無い）。
    pub fn paragraph_count(&self) -> usize {
        self.placed.paras.len()
    }

    /// 段落の文字の長さ（バイト）。
    pub fn paragraph_len(&self, paragraph: usize) -> usize {
        self.placed.paras.get(paragraph).map_or(0, |p| p.text_len())
    }

    /// 点に一番近い文字の境目。枠の外は一番近い段落・行に寄せる。
    pub fn hit_test(&self, at: Point) -> TextPos {
        let n = self.placed.paras.len();
        let i = (0..n)
            .find(|&i| {
                let p = &self.placed.paras[i];
                at.y < self.top(i) + p.height + p.space_after
            })
            .unwrap_or(n.saturating_sub(1));
        let Some(p) = self.placed.paras.get(i) else {
            return TextPos::default();
        };
        let origin = self.origin(i);
        let c = Cursor::from_point(&p.layout, at.x - origin.x, at.y - origin.y);
        TextPos {
            paragraph: i,
            offset: c.index(),
        }
    }

    /// カーソルの位置（幅 0、高さは行の高さ）。
    pub fn caret(&self, pos: TextPos) -> TextRect {
        let Some(i) = self.clamp_para(pos.paragraph) else {
            return TextRect {
                x: self.placed.left,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            };
        };
        let p = &self.placed.paras[i];
        let o = self.origin(i);
        // 空の段落も parley が1行を作る（揃え・字下げも反映済み）ので、そのまま使える。
        let c = cursor(&p.layout, pos.offset.min(p.text_len()));
        rect(c.geometry(&p.layout, 0.0), o)
    }

    /// `start`〜`end`（順不同）の選択範囲の四角形。段落の終わりをまたぐ所は改行の分の幅を足す。
    pub fn selection_rects(&self, start: TextPos, end: TextPos) -> Vec<TextRect> {
        let (s, e) = if (start.paragraph, start.offset) <= (end.paragraph, end.offset) {
            (start, end)
        } else {
            (end, start)
        };
        let mut out = Vec::new();
        let last = self.placed.paras.len().saturating_sub(1);
        for i in s.paragraph..=e.paragraph.min(last) {
            let p = &self.placed.paras[i];
            let o = self.origin(i);
            let len = p.text_len();
            let from = if i == s.paragraph {
                s.offset.min(len)
            } else {
                0
            };
            let to = if i == e.paragraph {
                e.offset.min(len)
            } else {
                len
            };
            // mutants: equivalent — from == to の選択は parley が四角形を返さない
            if from < to {
                let sel = Selection::new(cursor(&p.layout, from), cursor(&p.layout, to));
                out.extend(sel.geometry(&p.layout).into_iter().map(|(b, _)| rect(b, o)));
            }
            if i < e.paragraph {
                // 段落の終わり（改行）も選ばれていることを示す。幅は行の高さの 1/4（parley と同じ比率）。
                let c = self.caret(TextPos {
                    paragraph: i,
                    offset: len,
                });
                out.push(TextRect {
                    width: c.height * 0.25,
                    ..c
                });
            }
        }
        out
    }

    /// 上下の行へ動かした位置。`delta` は -1 で上、+1 で下。`x` は保っている横位置
    /// （最初の移動では `None`、以降は戻り値の横位置を渡す）。
    /// 一番上より上は先頭、一番下より下は末尾へ動く。
    pub fn move_lines(&self, pos: TextPos, delta: isize, x: Option<f32>) -> (TextPos, f32) {
        let c = self.caret(pos);
        let x = x.unwrap_or(c.x);
        let lines = self.line_centers();
        // mutants: equivalent — c.y は行の上端なので、/ を % にしても同じ行の中に収まる
        let mid = c.y + c.height / 2.0;
        let current = lines
            .iter()
            // mutants: equivalent — mid は行の中央なので下端ちょうどにならない
            .position(|&(top, bottom)| mid >= top && mid < bottom)
            .unwrap_or(0);
        let Some(target) = current
            .checked_add_signed(delta)
            .filter(|&t| t < lines.len())
        else {
            // mutants: equivalent — delta == 0 で範囲外になるのは段落が無いときだけで、どちらも先頭
            let to = if delta < 0 {
                TextPos::default()
            } else {
                let last = self.placed.paras.len().saturating_sub(1);
                TextPos {
                    paragraph: last,
                    offset: self.paragraph_len(last),
                }
            };
            return (to, x);
        };
        let (top, bottom) = lines[target];
        (
            self.hit_test(Point {
                x,
                y: (top + bottom) / 2.0,
            }),
            x,
        )
    }

    /// 全段落の行の上端と下端（枠の座標、上から順）。空の段落も parley では1行。
    fn line_centers(&self) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        for (i, p) in self.placed.paras.iter().enumerate() {
            let o = self.origin(i);
            for line in p.layout.lines() {
                let m = line.metrics();
                out.push((o.y + m.block_min_coord, o.y + m.block_max_coord));
            }
        }
        out
    }

    fn clamp_para(&self, i: usize) -> Option<usize> {
        let n = self.placed.paras.len();
        (n > 0).then(|| i.min(n - 1))
    }

    fn top(&self, i: usize) -> f32 {
        self.placed.tops.get(i).copied().unwrap_or(0.0)
    }

    /// 段落の配置の原点（枠の座標）。
    fn origin(&self, i: usize) -> Point {
        Point {
            x: self.placed.left + self.placed.paras.get(i).map_or(0.0, |p| p.x),
            y: self.top(i),
        }
    }
}

impl Para {
    fn text_len(&self) -> usize {
        self.text.len()
    }
}

/// shortcut: カーソルは常に後ろ寄り（Downstream）。折り返しの境目では次の行の頭に出る。
/// 行末に置きたい要望が出たら `TextPos` に寄り（affinity）を足す。
fn cursor(layout: &Layout<Ink>, offset: usize) -> Cursor {
    Cursor::from_byte_index(layout, offset, Affinity::Downstream)
}

fn rect(b: BoundingBox, o: Point) -> TextRect {
    TextRect {
        x: o.x + b.x0 as f32,
        y: o.y + b.y0 as f32,
        width: (b.x1 - b.x0) as f32,
        height: (b.y1 - b.y0) as f32,
    }
}
