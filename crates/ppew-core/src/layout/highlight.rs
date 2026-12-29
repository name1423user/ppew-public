//! 検索の当たりの強調（M6-T02、AC-033）。
//!
//! 当たり（[`Hit`]）の文字の範囲を、描画と同じ配置（`layout_text_box`）から行ごとの矩形にして
//! `DisplayItem::Highlight` にする。文字の枠ごとに `PushTransform`（図形・グループ・セルの変換）で包むので、
//! 回転した図形の中でも文字に重なる。画面は `layout_slide` の結果の後ろにそのまま足せばよい。

use super::caret::{TextRect, layout_text_box, transform_point};
use super::table::table_cell_rect;
use super::{FontSystem, group_affine, mul, pt, shape_affine};
use crate::display_list::{Affine, DisplayItem, Point, Size};
use crate::edit::{TextPos, TextTarget};
use crate::model::{Color, Paragraph, Shape, ShapeKind, Slide, TextBody};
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

/// PDF に付けるリンクの範囲（スライドのポイント。回転は外接する四角）と URL。図形のリンクは枠全体、
/// 文字のリンクは行ごと。
pub(crate) fn link_areas<'a>(slide: &'a Slide, fonts: &mut FontSystem) -> Vec<(TextRect, &'a str)> {
    let mut out = Vec::new();
    for s in &slide.shapes {
        links_in(s, Affine::IDENTITY, fonts, &mut out);
    }
    out
}

fn links_in<'a>(
    s: &'a Shape,
    acc: Affine,
    fonts: &mut FontSystem,
    out: &mut Vec<(TextRect, &'a str)>,
) {
    let t = &s.transform;
    let at = mul(acc, shape_affine(t, false));
    let size = Size {
        width: pt(t.rect.width),
        height: pt(t.rect.height),
    };
    if let Some(url) = &s.hyperlink {
        out.push((bounds(at, 0.0, 0.0, size.width, size.height), url));
        return;
    }
    match &s.kind {
        ShapeKind::Group {
            child_rect,
            children,
        } => {
            let a = mul(acc, group_affine(t, child_rect));
            for c in children {
                links_in(c, a, fonts, out);
            }
        }
        ShapeKind::Geometry(g) => {
            let Some(body) = &g.text else { return };
            let (o, inner) = super::text_rect(g, size);
            text_links(
                body,
                mul(at, Affine::translate(o.x, o.y)),
                inner,
                fonts,
                out,
            );
        }
        ShapeKind::Table(table) => {
            for (r, row) in table.rows.iter().enumerate() {
                for (c, cell) in row.cells.iter().enumerate() {
                    let linked = cell.text.paragraphs.iter().flat_map(|p| &p.runs);
                    if cell.merged || !linked.into_iter().any(|r| r.props.hyperlink.is_some()) {
                        continue;
                    }
                    let (Some(rect), Some(body)) =
                        (table_cell_rect(table, r, c), super::table_text(table, r, c))
                    else {
                        continue;
                    };
                    let inner = Size {
                        width: rect.width,
                        height: rect.height,
                    };
                    let m = mul(at, Affine::translate(rect.x, rect.y));
                    // 表の文字は作り直すことがあるので、URL は元のセルのものを借りる。
                    let urls = cell.text.paragraphs.iter();
                    cell_links(urls, &body, m, inner, fonts, out);
                }
            }
        }
        _ => {}
    }
}

fn text_links<'a>(
    body: &'a TextBody,
    m: Affine,
    size: Size,
    fonts: &mut FontSystem,
    out: &mut Vec<(TextRect, &'a str)>,
) {
    let mut runs = body.paragraphs.iter().flat_map(|p| &p.runs);
    if runs.any(|r| r.props.hyperlink.is_some()) {
        cell_links(body.paragraphs.iter(), body, m, size, fonts, out);
    }
}

/// `body` の配置から、`paragraphs` のリンクの付いた文字の矩形を集める。
fn cell_links<'a>(
    paragraphs: impl Iterator<Item = &'a Paragraph>,
    body: &TextBody,
    m: Affine,
    size: Size,
    fonts: &mut FontSystem,
    out: &mut Vec<(TextRect, &'a str)>,
) {
    let lay = layout_text_box(fonts, body, size);
    for (paragraph, p) in paragraphs.enumerate() {
        let mut start = 0;
        for run in &p.runs {
            let end = start + run.text.len();
            if let Some(url) = &run.props.hyperlink {
                let pos = |offset| TextPos { paragraph, offset };
                for r in lay.selection_rects(pos(start), pos(end)) {
                    out.push((bounds(m, r.x, r.y, r.width, r.height), url));
                }
            }
            start = end;
        }
    }
}

/// 矩形を `m` で移したものを囲む四角。
fn bounds(m: Affine, x: f32, y: f32, w: f32, h: f32) -> TextRect {
    let pts = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)]
        .map(|(x, y)| transform_point(m, Point { x, y }));
    let min = |f: fn(&Point) -> f32| pts.iter().map(f).fold(f32::INFINITY, f32::min);
    let max = |f: fn(&Point) -> f32| pts.iter().map(f).fold(f32::NEG_INFINITY, f32::max);
    let (x, y) = (min(|p| p.x), min(|p| p.y));
    TextRect {
        x,
        y,
        width: max(|p| p.x) - x,
        height: max(|p| p.y) - y,
    }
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
