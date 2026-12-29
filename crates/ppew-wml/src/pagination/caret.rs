//! 本文のキャレット・クリック位置・選択範囲（WR-M3-11b-2a）。
//! 座標は `page_display` と同じ（単位 pt、原点はページの左上）。配置済みのグリフから求めるので描いた文字とそろう。
//! 表のセルの中は `CaretMap::for_cell`（`Pos::block` はセルの中の位置）。対象外: 入れ子の表・脚注・ヘッダーフッター・縦書き。
//! shortcut: 1グリフ=1文字・左から右だけ。折り返しの境目の位置は次の行の頭に出る。

use std::ops::Range;

use ppew_core::layout::TextRect;

use super::lines::empty_line_x;
use super::{GlyphLayout, LaidPage, Placement};
use crate::cell_edit::{CellAt, cell_range};
use crate::edit::Pos;
use crate::model::{Block, Document, Paragraph};
use crate::page_display::{BodyLayout, PageGeometry, cell_lines, cell_paras, page_cells};
use crate::revisions::{RevisionView, view_chars};

/// `body`・`laid`・`view` は、描画に使った `layout_body_view`・`paginate_body` のもの。文書を変えたら作り直す。
pub struct CaretMap<'a> {
    body: &'a BodyLayout,
    laid: &'a [LaidPage],
    view: RevisionView,
    paras: Vec<Para<'a>>,
    /// セルの中を見るとき、そのセルと末尾の位置。
    cell: Option<(CellAt, Pos)>,
}

struct Para<'a> {
    /// `BodyLayout::blocks` の番号（セルの中では使わない）。
    layout: usize,
    /// `Pos::block`（本文かセルの中のブロックの位置）。
    block: usize,
    p: &'a Paragraph,
    glyphs: &'a GlyphLayout,
}

/// ページに置かれた段落の1行。
struct Line {
    page: usize,
    para: usize,
    line: usize,
    /// 段の左端と幅（どの段をクリックしたかの判定）。
    col: (f32, f32),
    /// 行の文字の原点（グリフの x の基準）。
    x: f32,
    top: f32,
    height: f32,
    /// 繰り返した見出し行（押せるが、キャレットと選択は元の行にだけ出す）。
    repeated: bool,
}

impl<'a> CaretMap<'a> {
    pub fn new(
        doc: &'a Document,
        body: &'a BodyLayout,
        laid: &'a [LaidPage],
        view: RevisionView,
    ) -> Self {
        let in_doc = doc.body.iter().enumerate().filter_map(|(i, b)| match b {
            Block::Paragraph(p) => Some((i, p)),
            _ => None,
        });
        let in_layout = body.glyphs.iter().enumerate();
        let in_layout = in_layout.filter(|(k, _)| !body.frozen.contains(k));
        let paras = in_layout
            .filter_map(|(k, g)| Some((k, g.as_ref()?)))
            .zip(in_doc)
            .map(|((layout, glyphs), (block, p))| Para {
                layout,
                block,
                p,
                glyphs,
            })
            .collect();
        Self {
            body,
            laid,
            view,
            paras,
            cell: None,
        }
    }

    /// 表のセルの中。位置の `block` はセルの中のブロックの位置。結合で隠れたセルと縦書きは `None`。
    pub fn for_cell(
        doc: &'a Document,
        body: &'a BodyLayout,
        laid: &'a [LaidPage],
        view: RevisionView,
        at: CellAt,
    ) -> Option<Self> {
        let blocks = at.blocks(doc)?;
        let Some(Block::Table(t)) = doc.body.get(at.block) else {
            return None;
        };
        if body.vertical || t.merge_head(at.row, at.cell) != (at.row, at.cell) {
            return None;
        }
        let paras = cell_paras(body, at)?
            .into_iter()
            .enumerate()
            .filter_map(|(layout, (block, glyphs))| match blocks.get(block) {
                Some(Block::Paragraph(p)) => Some(Para {
                    layout,
                    block,
                    p,
                    glyphs,
                }),
                _ => None,
            })
            .collect();
        Some(Self {
            body,
            laid,
            view,
            paras,
            cell: Some((at, cell_range(blocks).1)),
        })
    }

    /// ページ `page`（0 始まり）の点に一番近い本文の位置。段落の行が無いページは `None`
    /// （結合したセルの、文字の無い続きを押したときはセルの末尾）。
    pub fn hit(&self, page: usize, x: f32, y: f32) -> Option<Pos> {
        let away = |v: f32, from: f32, len: f32| (from - v).max(v - from - len).max(0.0);
        let l = self
            .lines(page)
            .into_iter()
            .map(|l| {
                let d = (away(x, l.col.0, l.col.1), away(y, l.top, l.height));
                (d, l)
            })
            .min_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)));
        let Some((_, l)) = l else {
            let (at, end) = self.cell?;
            let shown = page_cells(self.body, self.laid.get(page)?);
            let here = |c: &crate::page_display::CellRect| {
                (c.block, c.row, c.cell) == (at.block, at.row, at.cell)
            };
            return shown.iter().any(here).then_some(end);
        };
        Some(self.nearest(&l, x))
    }

    /// 行 `l` の上で、x（ページの左からの pt）に一番近い位置。
    fn nearest(&self, l: &Line, x: f32) -> Pos {
        let range = self.line_range(l);
        let text = self.text(l.para);
        // 改行・改ページの後ろは次の行なので、この行の末尾はその手前。
        let end = if text[range.clone()].ends_with(['\n', '\u{c}']) {
            range.end - 1
        } else {
            range.end
        };
        let d = |byte| (l.x + self.x_of(l, byte) - x).abs();
        let byte = self
            .glyphs(l)
            .map(|(b, _, _)| b)
            .filter(|&b| b < end)
            .fold(end, |best, b| if d(b) <= d(best) { b } else { best });
        Pos {
            block: self.paras[l.para].block,
            offset: self.offset_of(l.para, byte),
        }
    }

    /// 全ページの行（繰り返した見出し行は除く）と、`pos` のキャレットが乗る行の番号。
    fn lines_around(&self, pos: Pos) -> Option<(Vec<Line>, usize, usize)> {
        let para = self.para_at(pos.block)?;
        let byte = self.byte_of(para, pos.offset);
        let lines: Vec<Line> = (0..self.laid.len())
            .flat_map(|page| self.lines(page))
            .filter(|l| !l.repeated)
            .collect();
        let at = lines
            .iter()
            .rposition(|l| l.para == para && self.line_range(l).start <= byte)?;
        Some((lines, at, byte))
    }

    /// `pos` から `delta` 行下（負は上）。`goal` は保ちたい x（無ければいまの位置）。
    /// 返すのは位置と、次に渡す x。もう端の行なら `None`。
    pub fn line_move(&self, pos: Pos, delta: isize, goal: Option<f32>) -> Option<(Pos, f32)> {
        let (lines, at, byte) = self.lines_around(pos)?;
        let to = at.saturating_add_signed(delta).min(lines.len() - 1);
        if to == at {
            return None;
        }
        let x = goal.unwrap_or_else(|| lines[at].x + self.x_of(&lines[at], byte));
        Some((self.nearest(&lines[to], x), x))
    }

    /// `pos` のある表示の行の頭（`end` なら末尾）。
    pub fn line_edge(&self, pos: Pos, end: bool) -> Option<Pos> {
        let (lines, at, _) = self.lines_around(pos)?;
        let l = &lines[at];
        let range = self.line_range(l);
        let byte = if !end {
            range.start
        } else {
            // 折り返しの空白・改行の手前。空白の無い折り返し（和文）は行の終わり＝次の行の頭。
            let last = self.text(l.para)[range.clone()].chars().next_back();
            let wraps = l.line + 1 < self.paras[l.para].glyphs.para.ranges.len();
            match last {
                Some(c) if c == '\n' || c == '\u{c}' || (wraps && c.is_whitespace()) => {
                    range.end - c.len_utf8()
                }
                _ => range.end,
            }
        };
        Some(Pos {
            block: self.paras[l.para].block,
            offset: self.offset_of(l.para, byte),
        })
    }

    /// 位置のページ番号（0 始まり）とキャレット（幅 0、高さは行の高さ）。段落でない所は `None`。
    pub fn caret(&self, pos: Pos) -> Option<(usize, TextRect)> {
        let para = self.para_at(pos.block)?;
        let byte = self.byte_of(para, pos.offset);
        let mut found = None;
        for page in 0..self.laid.len() {
            for l in self.lines(page) {
                // 始まりが `byte` 以下の最後の行。
                if !l.repeated && l.para == para && self.line_range(&l).start <= byte {
                    found = Some(l);
                }
            }
        }
        let l = found?;
        Some((l.page, rect(&l, self.x_of(&l, byte), 0.0)))
    }

    /// `from`〜`to`（順不同）の反転する四角形（ページ番号つき、前から順）。
    /// 段落の終わりをまたぐ所は、改行の分として行の高さの 1/4 を足す。
    /// 本文では、間にはさんだ表はセル全体を足す（削除・コピーは表を丸ごと扱う）。
    pub fn selection_rects(&self, from: Pos, to: Pos) -> Vec<(usize, TextRect)> {
        let (s, e) = (from.min(to), from.max(to));
        let mut out = vec![];
        if s == e {
            return out;
        }
        for page in 0..self.laid.len() {
            for l in self.lines(page) {
                let block = self.paras[l.para].block;
                if l.repeated || block < s.block || block > e.block {
                    continue;
                }
                let len = self.text(l.para).len();
                let a = if block == s.block {
                    self.byte_of(l.para, s.offset)
                } else {
                    0
                };
                let b = if block == e.block {
                    self.byte_of(l.para, e.offset)
                } else {
                    len
                };
                let r = self.line_range(&l);
                let (a, b) = (a.max(r.start), b.min(r.end));
                if a < b {
                    let x = self.x_of(&l, a);
                    out.push((page, rect(&l, x, self.x_of(&l, b) - x)));
                }
                let last_line = l.line + 1 == self.paras[l.para].glyphs.para.ranges.len();
                if block < e.block && last_line {
                    out.push((page, rect(&l, self.x_of(&l, len), l.height * 0.25)));
                }
            }
            if let (None, Some(laid), false) = (self.cell, self.laid.get(page), self.body.vertical)
            {
                let inside = page_cells(self.body, laid).into_iter();
                let inside = inside.filter(|c| s.block < c.block && c.block < e.block);
                out.extend(inside.map(|c| (page, c.rect)));
            }
        }
        out
    }

    fn para_at(&self, block: usize) -> Option<usize> {
        self.paras.iter().position(|p| p.block == block)
    }

    /// ページの段落の行を描く順に返す（位置の決め方は `page_display` の `column_items` と同じ）。
    fn lines(&self, page: usize) -> Vec<Line> {
        let mut out = vec![];
        let Some(laid) = self.laid.get(page).filter(|_| !self.body.vertical) else {
            return out;
        };
        let g: &PageGeometry = self.body.page_geo(laid);
        if let Some((at, _)) = self.cell {
            let lines = cell_lines(self.body, laid, at).into_iter();
            return lines
                .map(|l| Line {
                    page,
                    para: l.para,
                    line: l.line,
                    col: l.col,
                    x: l.x,
                    top: l.top,
                    height: l.height,
                    repeated: l.repeated,
                })
                .collect();
        }
        for (c, col) in laid.columns.iter().enumerate() {
            let x0 = g.margins[3] + c as f32 * (g.column_width() + g.column_gap);
            for pl in &col.placements {
                let Placement::Para { block, lines, y } = pl else {
                    continue;
                };
                let Some(para) = self.paras.iter().position(|p| p.layout == *block) else {
                    continue;
                };
                let gl = self.paras[para].glyphs;
                let before = if lines.start == 0 && *y > 0.0 {
                    gl.para.fmt.space_before
                } else {
                    0.0
                };
                let mut top = g.margins[0] + y + before;
                for line in lines.clone() {
                    let height = gl.para.heights[line];
                    out.push(Line {
                        page,
                        para,
                        line,
                        col: (x0, g.column_width()),
                        x: x0 + gl.para.fmt.indent_left,
                        top,
                        height,
                        repeated: false,
                    });
                    top += height;
                }
            }
        }
        out
    }

    fn line_range(&self, l: &Line) -> Range<usize> {
        let ranges = &self.paras[l.para].glyphs.para.ranges;
        ranges.get(l.line).cloned().unwrap_or(0..0)
    }

    /// 行のグリフ（段落の中のバイト位置, 左端, 右端）。
    fn glyphs(&self, l: &Line) -> impl Iterator<Item = (usize, f32, f32)> + '_ {
        let mut at = self.line_range(l).start;
        let lines = &self.paras[l.para].glyphs.lines;
        lines
            .get(l.line)
            .into_iter()
            .flat_map(|lg| &lg.runs)
            .flat_map(move |r| {
                let start = at;
                at += r.text.len();
                r.glyphs
                    .iter()
                    .map(move |g| (start + g.text_range.start, g.x, g.x + g.advance))
            })
    }

    /// 行の原点からの、バイト位置の x。
    fn x_of(&self, l: &Line, byte: usize) -> f32 {
        let mut before = None;
        for (b, x0, x1) in self.glyphs(l) {
            if b == byte {
                return x0;
            }
            if b < byte {
                before = Some(x1);
            }
        }
        before.unwrap_or_else(|| {
            let f = &self.paras[l.para].glyphs.para.fmt;
            let indent = if l.line == 0 { f.first_line } else { 0.0 };
            let avail = l.col.1 - f.indent_left - f.indent_right;
            empty_line_x(f.align, avail, indent)
        })
    }

    /// 表示の文字（変更履歴の見せ方を反映）と、本文の中の文字番号。
    fn chars(&self, para: usize) -> impl Iterator<Item = (char, Option<usize>)> {
        let computed = match self.cell {
            Some(_) => None,
            None => self.body.field_chars.get(&self.paras[para].layout),
        };
        match computed {
            Some(chars) => chars.clone(),
            None => view_chars(self.paras[para].p, self.view)
                .into_iter()
                .map(|(c, _, i)| (c, i))
                .collect(),
        }
        .into_iter()
    }

    fn text(&self, para: usize) -> String {
        self.chars(para).map(|(c, _)| c).collect()
    }

    fn byte_of(&self, para: usize, offset: usize) -> usize {
        let mut byte = 0;
        for (c, i) in self.chars(para) {
            if i.is_some_and(|i| i >= offset) {
                break;
            }
            byte += c.len_utf8();
        }
        byte
    }

    fn offset_of(&self, para: usize, byte: usize) -> usize {
        let mut at = 0;
        for (c, i) in self.chars(para) {
            if let (true, Some(i)) = (at >= byte, i) {
                return i;
            }
            at += c.len_utf8();
        }
        self.paras[para]
            .p
            .runs
            .iter()
            .map(|r| r.text.chars().count())
            .sum()
    }
}

fn rect(l: &Line, x: f32, width: f32) -> TextRect {
    TextRect {
        x: l.x + x,
        y: l.top,
        width,
        height: l.height,
    }
}
