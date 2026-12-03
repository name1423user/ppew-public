//! 文字の検索と置換（M6-T01、AC-033・034、D-020 の TBD-009）。
//!
//! - 対象は図形の文字・表のセル・グラフのラベル（題・分類・系列名）・ノート（[`Place::Notes`]。スライドの図形の後）。
//! - 正規表現は使わない。大文字と小文字、全角と半角の英数字・記号、全角の空白は区別しない。
//! - 当たりは段落の中のバイト位置（元の文字列で数える。[`crate::edit::Op`] と同じ数え方）。段落をまたいでは当たらない。
//! - 閲覧モードの全文検索（AC-032）も [`find`] を使う。

use std::ops::Range;

use crate::edit::{EditError, Op, ShapeAddr, TextTarget, text_body};
use crate::model::{Paragraph, Presentation, Shape, ShapeKind};

/// グラフのラベルの種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartLabel {
    Title,
    /// 分類（`Chart::categories` の番号）。
    Category(usize),
    /// 系列名（`Chart::series` の番号）。
    Series(usize),
}

/// 当たりのある場所。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// 図形の文字・表のセルの文字の段落。
    Text {
        target: TextTarget,
        paragraph: usize,
    },
    /// グラフのラベル（置換はしない）。
    ChartLabel { shape: ShapeAddr, label: ChartLabel },
    /// ノートの段落（文字の操作では [`TextTarget::notes`] で指す）。
    Notes { paragraph: usize },
}

/// 1つの当たり。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub slide: usize,
    pub place: Place,
    /// 段落（ラベル）の中のバイト範囲。
    pub range: Range<usize>,
    /// 置換できるか（マスター由来・SmartArt の中・グラフのラベルは偽）。
    pub editable: bool,
}

/// 比べるための形と、その各バイトが元の文字列の何バイト目の文字から来たか（最後に元の長さ）。
/// 英字は小文字、全角の英数字・記号は半角、全角の空白は半角の空白にする。
fn normalize(s: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(s.len());
    let mut map = Vec::with_capacity(s.len() + 1);
    for (i, c) in s.char_indices() {
        let c = match c {
            '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            '\u{3000}' => ' ',
            c => c,
        };
        for l in c.to_lowercase() {
            out.push(l);
            map.resize(out.len(), i);
        }
    }
    map.push(s.len());
    (out, map)
}

/// `text` の中の `query`（正規化済み）の当たりを、元の文字列のバイト範囲で返す（重ならない）。
fn matches(text: &str, query: &str) -> Vec<Range<usize>> {
    let (n, map) = normalize(text);
    n.match_indices(query)
        .filter_map(|(a, m)| {
            let start = *map.get(a)?;
            let last = *map.get(a + m.len() - 1)?;
            let end = last + text.get(last..)?.chars().next()?.len_utf8();
            Some(start..end)
        })
        .collect()
}

/// 資料全体から `query` を探す。順番はスライド → 図形（グループの中は続けて）→ ノート → 段落 → 位置。
/// `query` の前後の空白は無視し、空なら当たりなし。
pub fn find(pres: &Presentation, query: &str) -> Vec<Hit> {
    let q = normalize(query.trim()).0;
    let mut hits = Vec::new();
    if q.is_empty() {
        return hits;
    }
    for (si, slide) in pres.slides.iter().enumerate() {
        for (i, s) in slide.shapes.iter().enumerate() {
            find_in_shape(s, ShapeAddr::top(si, i), true, &q, &mut hits);
        }
        for (pi, p) in slide
            .notes
            .iter()
            .flat_map(|b| b.paragraphs.iter())
            .enumerate()
        {
            let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
            for range in matches(&text, &q) {
                hits.push(Hit {
                    slide: si,
                    place: Place::Notes { paragraph: pi },
                    range,
                    editable: true,
                });
            }
        }
    }
    hits
}

fn find_in_shape(s: &Shape, addr: ShapeAddr, editable: bool, q: &str, hits: &mut Vec<Hit>) {
    let editable = editable && !s.inherited;
    let mut push = |place: Place, text: &str, editable: bool| {
        for range in matches(text, q) {
            hits.push(Hit {
                slide: addr.slide,
                place: place.clone(),
                range,
                editable,
            });
        }
    };
    let paragraphs = |cell, ps: &[Paragraph], push: &mut dyn FnMut(Place, &str, bool)| {
        for (pi, p) in ps.iter().enumerate() {
            let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
            let place = Place::Text {
                target: TextTarget {
                    shape: addr.clone(),
                    cell,
                },
                paragraph: pi,
            };
            push(place, &text, editable);
        }
    };
    match &s.kind {
        ShapeKind::Geometry(g) => {
            if let Some(b) = &g.text {
                paragraphs(None, &b.paragraphs, &mut push);
            }
        }
        ShapeKind::Table(t) => {
            for (r, row) in t.rows.iter().enumerate() {
                for (c, cell) in row.cells.iter().enumerate() {
                    // 結合で隠れたセルは見えないので探さない。
                    if !cell.merged {
                        paragraphs(Some((r, c)), &cell.text.paragraphs, &mut push);
                    }
                }
            }
        }
        ShapeKind::Chart(c) => {
            let Some(ch) = &c.chart else { return };
            let label = |label| Place::ChartLabel {
                shape: addr.clone(),
                label,
            };
            if let Some(t) = &ch.title {
                push(label(ChartLabel::Title), t, false);
            }
            for (i, t) in ch.categories.iter().enumerate() {
                push(label(ChartLabel::Category(i)), t, false);
            }
            for (i, se) in ch.series.iter().enumerate() {
                push(label(ChartLabel::Series(i)), &se.name, false);
            }
        }
        ShapeKind::Group { children, .. } | ShapeKind::Diagram { children } => {
            // SmartArt の中は編集できない（`edit` が降りない）。
            let editable = editable && matches!(s.kind, ShapeKind::Group { .. });
            for (i, ch) in children.iter().enumerate() {
                let mut a = addr.clone();
                a.path.push(i);
                find_in_shape(ch, a, editable, q, hits);
            }
        }
        ShapeKind::Picture(_) | ShapeKind::Unsupported { .. } => {}
    }
}

/// 当たりのあるスライドの番号（重複なし、順番どおり）。閲覧モードの当たりの単位。
pub fn hit_slides(hits: &[Hit]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for h in hits {
        if out.last() != Some(&h.slide) {
            out.push(h.slide);
        }
    }
    out
}

/// 段落の `ranges`（昇順・重ならない）を `with` に置き換えた段落。書式は各当たりの先頭の文字のランのものを使い、
/// ほかのランの分け方は変えない（中身が空になったランは取り除く）。
fn replace_ranges(
    p: &Paragraph,
    ranges: &[Range<usize>],
    with: &str,
) -> Result<Paragraph, EditError> {
    let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
    let mut prev = 0;
    for r in ranges {
        if r.start < prev
            || r.start >= r.end
            || !text.is_char_boundary(r.start)
            || !text.is_char_boundary(r.end)
            || r.end > text.len()
        {
            return Err(EditError::BadOffset);
        }
        prev = r.end;
    }
    let mut out = p.clone();
    let mut start = 0;
    out.runs.retain_mut(|run| {
        let (rs, re) = (start, start + run.text.len());
        start = re;
        // 後ろから置き換えて、前の位置をずらさない。
        for r in ranges.iter().rev() {
            let (s, e) = (r.start.clamp(rs, re) - rs, r.end.clamp(rs, re) - rs);
            let here = r.start >= rs && r.start < re;
            // mutants: equivalent — 始まり < 終わりなので s <= e は常に成り立ち、s == e の空の置き換えは何も変えない
            if s < e || here {
                run.text.replace_range(s..e, if here { with } else { "" });
            }
        }
        !run.text.is_empty()
    });
    Ok(out)
}

fn text_place(hit: &Hit) -> Result<(TextTarget, usize), EditError> {
    match &hit.place {
        Place::Text { target, paragraph } if hit.editable => Ok((target.clone(), *paragraph)),
        Place::Notes { paragraph } => Ok((TextTarget::notes(hit.slide), *paragraph)),
        Place::Text { target, .. } => Err(EditError::Locked(target.shape.clone())),
        _ => Err(EditError::WrongTarget),
    }
}

/// 当たり1件を `with` に置き換える操作（[`crate::edit::History::apply`] に渡す）。
/// 置換できない当たり（`editable` が偽・グラフのラベル）は `Locked` / `WrongTarget`。
pub fn replace_op(pres: &Presentation, hit: &Hit, with: &str) -> Result<Op, EditError> {
    let (target, paragraph) = text_place(hit)?;
    let p = text_body(pres, &target)
        .and_then(|b| b.paragraphs.get(paragraph))
        .ok_or(EditError::WrongTarget)?;
    Ok(Op::ReplaceParagraph {
        target,
        paragraph,
        new: Box::new(replace_ranges(p, std::slice::from_ref(&hit.range), with)?),
    })
}

/// `query` の置換できる当たりをすべて `with` に置き換える操作の列（段落ごとに1つ）。
/// [`crate::edit::History::apply_group`] に渡すと元に戻す1回分になる。当たりが無ければ空。
pub fn replace_all_ops(pres: &Presentation, query: &str, with: &str) -> Result<Vec<Op>, EditError> {
    let hits: Vec<Hit> = find(pres, query)
        .into_iter()
        .filter(|h| text_place(h).is_ok())
        .collect();
    let mut ops = Vec::new();
    // `find` は同じ段落の当たりを続けて返す（ノートの場所はスライドを持たないので番号も比べる）。
    for group in hits.chunk_by(|a, b| a.slide == b.slide && a.place == b.place) {
        let ranges: Vec<Range<usize>> = group.iter().map(|h| h.range.clone()).collect();
        let Some(first) = group.first() else { continue };
        let (target, paragraph) = text_place(first)?;
        let p = text_body(pres, &target)
            .and_then(|b| b.paragraphs.get(paragraph))
            .ok_or(EditError::WrongTarget)?;
        ops.push(Op::ReplaceParagraph {
            target,
            paragraph,
            new: Box::new(replace_ranges(p, &ranges, with)?),
        });
    }
    Ok(ops)
}

#[cfg(test)]
mod tests;
