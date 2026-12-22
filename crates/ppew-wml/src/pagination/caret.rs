//! 本文のキャレット・クリック位置・選択範囲（WR-M3-11b-2a）。
//! 座標は `page_display` と同じ（単位 pt、原点はページの左上）。配置済みのグリフから求めるので描いた文字とそろう。
//! 対象外: 表の中・脚注・ヘッダーフッター・縦書き。
//! shortcut: 1グリフ=1文字・左から右だけ。折り返しの境目の位置は次の行の頭に出る。

use std::ops::Range;

use ppew_core::layout::TextRect;

use super::lines::empty_line_x;
use super::{LaidPage, Placement};
use crate::edit::Pos;
use crate::model::{Block, Document, Paragraph};
use crate::page_display::{BodyLayout, PageGeometry};
use crate::revisions::{RevisionView, view_chars};

/// `body`・`laid`・`view` は、描画に使った `layout_body_view`・`paginate_body` のもの。文書を変えたら作り直す。
pub struct CaretMap<'a> {
    body: &'a BodyLayout,
    laid: &'a [LaidPage],
    view: RevisionView,
    /// （`BodyLayout::blocks` の番号, `Document::body` の番号, 段落）。
    paras: Vec<(usize, usize, &'a Paragraph)>,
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
        let in_layout = (0..body.glyphs.len()).filter(|&k| body.glyphs[k].is_some());
        let paras = in_layout.zip(in_doc).map(|(k, (i, p))| (k, i, p)).collect();
        Self {
            body,
            laid,
            view,
            paras,
        }
    }

    /// ページ `page`（0 始まり）の点に一番近い本文の位置。段落の行が無いページは `None`。
    pub fn hit(&self, page: usize, x: f32, y: f32) -> Option<Pos> {
        let away = |v: f32, from: f32, len: f32| (from - v).max(v - from - len).max(0.0);
        let l = self
            .lines(page)
            .into_iter()
            .map(|l| {
                let d = (away(x, l.col.0, l.col.1), away(y, l.top, l.height));
                (d, l)
            })
            .min_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)))?
            .1;
        let range = self.line_range(&l);
        let text = self.text(l.para);
        // 改行・改ページの後ろは次の行なので、この行の末尾はその手前。
        let end = if text[range.clone()].ends_with(['\n', '\u{c}']) {
            range.end - 1
        } else {
            range.end
        };
        let byte = self
            .glyphs(&l)
            .map(|(b, _, _)| b)
            .filter(|&b| b < end)
            .chain([end])
            .min_by(|&a, &b| {
                let d = |byte| (l.x + self.x_of(&l, byte) - x).abs();
                d(a).total_cmp(&d(b))
            })?;
        let (_, block, _) = self.paras[l.para];
        Some(Pos {
            block,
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
                if l.para == para && self.line_range(&l).start <= byte {
                    found = Some(l);
                }
            }
        }
        let l = found?;
        Some((l.page, rect(&l, self.x_of(&l, byte), 0.0)))
    }

    /// `from`〜`to`（順不同）の反転する四角形（ページ番号つき、前から順）。
    /// 段落の終わりをまたぐ所は、改行の分として行の高さの 1/4 を足す。
    pub fn selection_rects(&self, from: Pos, to: Pos) -> Vec<(usize, TextRect)> {
        let (s, e) = (from.min(to), from.max(to));
        let mut out = vec![];
        if s == e {
            return out;
        }
        for page in 0..self.laid.len() {
            for l in self.lines(page) {
                let (_, block, _) = self.paras[l.para];
                if block < s.block || block > e.block {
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
                let last_line = self.body.glyphs[self.paras[l.para].0]
                    .as_ref()
                    .is_some_and(|g| l.line + 1 == g.para.ranges.len());
                if block < e.block && last_line {
                    out.push((page, rect(&l, self.x_of(&l, len), l.height * 0.25)));
                }
            }
        }
        out
    }

    fn para_at(&self, block: usize) -> Option<usize> {
        self.paras.iter().position(|p| p.1 == block)
    }

    /// ページの段落の行を描く順に返す（位置の決め方は `page_display` の `column_items` と同じ）。
    fn lines(&self, page: usize) -> Vec<Line> {
        let mut out = vec![];
        let g: &PageGeometry = &self.body.geo;
        let Some(laid) = self.laid.get(page).filter(|_| !self.body.vertical) else {
            return out;
        };
        for (c, col) in laid.columns.iter().enumerate() {
            let x0 = g.margins[3] + c as f32 * (g.column_width() + g.column_gap);
            for pl in &col.placements {
                let Placement::Para { block, lines, y } = pl else {
                    continue;
                };
                let Some(para) = self.paras.iter().position(|p| p.0 == *block) else {
                    continue;
                };
                let Some(Some(gl)) = self.body.glyphs.get(*block) else {
                    continue;
                };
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
                    });
                    top += height;
                }
            }
        }
        out
    }

    fn line_range(&self, l: &Line) -> Range<usize> {
        self.body.glyphs[self.paras[l.para].0]
            .as_ref()
            .and_then(|g| g.para.ranges.get(l.line).cloned())
            .unwrap_or(0..0)
    }

    /// 行のグリフ（段落の中のバイト位置, 左端, 右端）。
    fn glyphs(&self, l: &Line) -> impl Iterator<Item = (usize, f32, f32)> + '_ {
        let mut at = self.line_range(l).start;
        self.body.glyphs[self.paras[l.para].0]
            .as_ref()
            .and_then(|g| g.lines.get(l.line))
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
            self.body.glyphs[self.paras[l.para].0]
                .as_ref()
                .map_or(0.0, |g| {
                    let f = &g.para.fmt;
                    let indent = if l.line == 0 { f.first_line } else { 0.0 };
                    let avail = l.col.1 - f.indent_left - f.indent_right;
                    empty_line_x(f.align, avail, indent)
                })
        })
    }

    /// 表示の文字（変更履歴の見せ方を反映）と、本文の中の文字番号。
    fn chars(&self, para: usize) -> impl Iterator<Item = (char, Option<usize>)> {
        view_chars(self.paras[para].2, self.view)
            .into_iter()
            .map(|(c, _, i)| (c, i))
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
            .2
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
