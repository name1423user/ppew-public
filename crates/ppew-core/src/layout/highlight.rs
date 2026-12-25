//! 検索の当たりの強調（M6-T02、AC-033）。
//!
//! 当たり（[`Hit`]）の文字の範囲を、描画と同じ配置（`layout_text_box`）から行ごとの矩形にして
//! `DisplayItem::Highlight` にする。文字の枠ごとに `PushTransform`（図形・グループ・セルの変換）で包むので、
//! 回転した図形の中でも文字に重なる。画面は `layout_slide` の結果の後ろにそのまま足せばよい。

use super::caret::layout_text_box;
use super::table::table_cell_rect;
use super::{FontSystem, group_affine, mul, pt, shape_affine};
use crate::display_list::{Affine, DisplayItem, Point, Size};
use crate::edit::{TextPos, TextTarget};
use crate::model::{Color, Shape, ShapeKind, Slide, TextBody};
use crate::search::{Hit, Place};
use std::borrow::Cow;

/// 今の当たりの色（濃い橙・半透明）。白いスライドでも暗いスライドでも文字が透けて読める濃さ。
pub const HIGHLIGHT_CURRENT: Color = Color {
    r: 255,
    g: 140,
    b: 0,
    a: 150,
};

/// それ以外の当たりの色（黄・薄め）。今の当たりと見分けられるよう色相と濃さを変える。
pub const HIGHLIGHT_OTHER: Color = Color {
    r: 255,
    g: 214,
    b: 0,
    a: 90,
};

/// スライド `slide`（番号 `slide_index`）にある当たりの強調の描画命令。`current` は `hits` の中の今の当たりの番号。
/// 別のスライドの当たり・グラフのラベル・ノート・見つからない場所の当たりは飛ばす。
///
/// ui は `list.items.extend(highlight_hits(...))` で `layout_slide` の結果の後ろに足す。
pub fn highlight_hits(
    slide: &Slide,
    slide_index: usize,
    hits: &[Hit],
    current: Option<usize>,
    fonts: &mut FontSystem,
) -> Vec<DisplayItem> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < hits.len() {
        let Place::Text { target, .. } = &hits[i].place else {
            i += 1;
            continue;
        };
        // 同じ文字の枠の当たりは続いて並ぶ（`find` の順番）ので、1回の配置にまとめる。
        let end = hits[i..]
            .iter()
            .position(|h| !matches!(&h.place, Place::Text { target: t, .. } if t == target))
            .map_or(hits.len(), |n| i + n);
        if hits[i].slide == slide_index
            && let Some((affine, body, size)) = text_frame(slide, target)
        {
            let lay = layout_text_box(fonts, &body, size);
            out.push(DisplayItem::PushTransform(affine));
            for (k, h) in hits.iter().enumerate().take(end).skip(i) {
                let Place::Text { paragraph, .. } = h.place else {
                    continue;
                };
                let color = if current == Some(k) {
                    HIGHLIGHT_CURRENT
                } else {
                    HIGHLIGHT_OTHER
                };
                let at = |offset| TextPos { paragraph, offset };
                for r in lay.selection_rects(at(h.range.start), at(h.range.end)) {
                    out.push(DisplayItem::Highlight {
                        origin: Point { x: r.x, y: r.y },
                        size: Size {
                            width: r.width,
                            height: r.height,
                        },
                        color,
                    });
                }
            }
            out.push(DisplayItem::Pop);
        }
        i = end;
    }
    out
}

/// 文字の枠の「枠の座標 → スライドの座標」の変換・文字・枠の大きさ。描画（`Builder::shape`）と同じ変換。
fn text_frame<'a>(
    slide: &'a Slide,
    target: &TextTarget,
) -> Option<(Affine, Cow<'a, TextBody>, Size)> {
    let (first, rest) = target.shape.path.split_first()?;
    let mut s: &Shape = slide.shapes.get(*first)?;
    let mut acc = Affine::IDENTITY;
    // `find` は SmartArt（Diagram）の中にも降りるので、グループと同じく辿る。
    for &i in rest {
        let (a, children) = match &s.kind {
            ShapeKind::Group {
                child_rect,
                children,
            } => (group_affine(&s.transform, child_rect), children),
            ShapeKind::Diagram { children } => (shape_affine(&s.transform, true), children),
            _ => return None,
        };
        acc = mul(acc, a);
        s = children.get(i)?;
    }
    let t = &s.transform;
    let text = mul(acc, shape_affine(t, false));
    match (&s.kind, target.cell) {
        (ShapeKind::Geometry(g), None) => {
            let size = Size {
                width: pt(t.rect.width),
                height: pt(t.rect.height),
            };
            let (at, inner) = super::text_rect(g, size);
            Some((
                mul(text, Affine::translate(at.x, at.y)),
                Cow::Borrowed(g.text.as_ref()?),
                inner,
            ))
        }
        (ShapeKind::Table(table), Some((r, c))) => {
            let body = super::table_text(table, r, c)?;
            let rect = table_cell_rect(table, r, c)?;
            Some((
                mul(text, Affine::translate(rect.x, rect.y)),
                body,
                Size {
                    width: rect.width,
                    height: rect.height,
                },
            ))
        }
        _ => None,
    }
}
