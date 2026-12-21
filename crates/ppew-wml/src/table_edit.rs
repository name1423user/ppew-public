//! 表の作成と編集（WR-M3-5a）。すべて `Editor::run` の本文差し替え1歩なので、1回で元に戻せる。
//!
//! shortcut: 結合は範囲の記録だけ（隠れるセルの中身は残す）、罫線は表全体だけ。セルごとの罫線は
//! 保存（WR-M5）と一緒に足す。

use crate::edit::{EditError, Editor, Step};
use crate::model::*;

fn cell(text: &str) -> Vec<Block> {
    let runs = if text.is_empty() {
        vec![]
    } else {
        vec![Run {
            text: text.to_string(),
            ..Default::default()
        }]
    };
    vec![Block::Paragraph(Paragraph {
        runs,
        ..Default::default()
    })]
}

fn width(t: &Table) -> usize {
    t.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0)
}

impl Editor {
    fn table(&self, block: usize) -> Result<&Table, EditError> {
        match self.document().body.get(block) {
            Some(Block::Table(t)) => Ok(t),
            Some(_) => Err(EditError::NotTable),
            None => Err(EditError::NoSuchBlock),
        }
    }

    fn edit_table(
        &mut self,
        block: usize,
        f: impl FnOnce(&mut Table) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let mut t = self.table(block)?.clone();
        f(&mut t)?;
        self.run(Step::Body(block, 1, vec![Block::Table(t)]))
    }

    /// `at` の位置に `rows`×`cols` の空の表を入れる（1〜1000 行・1〜63 列）。
    pub fn insert_table(&mut self, at: usize, rows: usize, cols: usize) -> Result<(), EditError> {
        if !(1..=1000).contains(&rows) || !(1..=63).contains(&cols) {
            return Err(EditError::OutOfRange);
        }
        if at > self.document().body.len() {
            return Err(EditError::NoSuchBlock);
        }
        let row = TableRow {
            cells: (0..cols).map(|_| cell("")).collect(),
            ..Default::default()
        };
        let t = Table {
            rows: vec![row; rows],
            ..Default::default()
        };
        self.run(Step::Body(at, 0, vec![Block::Table(t)]))
    }

    /// セルの中身を `text`（1段落）に置き換える。
    pub fn set_cell_text(
        &mut self,
        block: usize,
        row: usize,
        col: usize,
        text: &str,
    ) -> Result<(), EditError> {
        self.edit_table(block, |t| {
            let c = t
                .rows
                .get_mut(row)
                .and_then(|r| r.cells.get_mut(col))
                .ok_or(EditError::OutOfRange)?;
            *c = cell(text);
            Ok(())
        })
    }

    /// `at` 行目の前に空の行を入れる（`at == 行数` で末尾）。
    pub fn insert_row(&mut self, block: usize, at: usize) -> Result<(), EditError> {
        self.edit_table(block, |t| {
            if at > t.rows.len() {
                return Err(EditError::OutOfRange);
            }
            let row = TableRow {
                cells: (0..width(t).max(1)).map(|_| cell("")).collect(),
                ..Default::default()
            };
            t.rows.insert(at, row);
            let l = &mut t.layout;
            for m in &mut l.merges {
                if m.row >= at {
                    m.row += 1;
                } else if m.row + m.row_span > at {
                    m.row_span += 1;
                }
            }
            for f in &mut l.fills {
                if f.0 >= at {
                    f.0 += 1;
                }
            }
            Ok(())
        })
    }

    /// 行を消す。最後の1行は消せない（表ごと消すなら `Replace`）。
    pub fn delete_row(&mut self, block: usize, row: usize) -> Result<(), EditError> {
        self.edit_table(block, |t| {
            if row >= t.rows.len() || t.rows.len() == 1 {
                return Err(EditError::OutOfRange);
            }
            t.rows.remove(row);
            let l = &mut t.layout;
            l.fills.retain(|f| f.0 != row);
            for f in &mut l.fills {
                if f.0 > row {
                    f.0 -= 1;
                }
            }
            shrink(&mut l.merges, row, true);
            Ok(())
        })
    }

    /// `at` 列目の前に空の列を入れる（`at == 列数` で末尾）。
    pub fn insert_col(&mut self, block: usize, at: usize) -> Result<(), EditError> {
        self.edit_table(block, |t| {
            if at > width(t) || width(t) >= 63 {
                return Err(EditError::OutOfRange);
            }
            for r in &mut t.rows {
                r.cells.insert(at.min(r.cells.len()), cell(""));
            }
            let l = &mut t.layout;
            if at <= l.col_widths.len() {
                l.col_widths.insert(at, None);
            }
            for m in &mut l.merges {
                if m.col >= at {
                    m.col += 1;
                } else if m.col + m.col_span > at {
                    m.col_span += 1;
                }
            }
            for f in &mut l.fills {
                if f.1 >= at {
                    f.1 += 1;
                }
            }
            Ok(())
        })
    }

    /// 列を消す。最後の1列は消せない。
    pub fn delete_col(&mut self, block: usize, col: usize) -> Result<(), EditError> {
        self.edit_table(block, |t| {
            if col >= width(t) || width(t) == 1 {
                return Err(EditError::OutOfRange);
            }
            for r in &mut t.rows {
                if col < r.cells.len() {
                    r.cells.remove(col);
                }
            }
            let l = &mut t.layout;
            if col < l.col_widths.len() {
                l.col_widths.remove(col);
            }
            l.fills.retain(|f| f.1 != col);
            for f in &mut l.fills {
                if f.1 > col {
                    f.1 -= 1;
                }
            }
            shrink(&mut l.merges, col, false);
            Ok(())
        })
    }

    /// 左上 `row`・`col` から `row_span`×`col_span` を1つのセルにする。結合済みのセルと重なるときは断る。
    pub fn merge_cells(
        &mut self,
        block: usize,
        row: usize,
        col: usize,
        row_span: usize,
        col_span: usize,
    ) -> Result<(), EditError> {
        self.edit_table(block, |t| {
            if row_span == 0 || col_span == 0 || row_span * col_span < 2 {
                return Err(EditError::OutOfRange);
            }
            let (re, ce) = (row + row_span, col + col_span);
            if re > t.rows.len() || t.rows[row..re].iter().any(|r| ce > r.cells.len()) {
                return Err(EditError::OutOfRange);
            }
            let hit = |m: &CellMerge| {
                row < m.row + m.row_span && m.row < re && col < m.col + m.col_span && m.col < ce
            };
            if t.layout.merges.iter().any(hit) {
                return Err(EditError::OutOfRange);
            }
            t.layout.merges.push(CellMerge {
                row,
                col,
                row_span,
                col_span,
            });
            Ok(())
        })
    }

    /// 左上が `row`・`col` の結合を解く。
    pub fn unmerge_cells(&mut self, block: usize, row: usize, col: usize) -> Result<(), EditError> {
        self.edit_table(block, |t| {
            let n = t.layout.merges.len();
            t.layout.merges.retain(|m| (m.row, m.col) != (row, col));
            if t.layout.merges.len() == n {
                return Err(EditError::OutOfRange);
            }
            Ok(())
        })
    }

    /// 列の幅（twip。0 は不可）。
    pub fn set_col_width(&mut self, block: usize, col: usize, twip: u32) -> Result<(), EditError> {
        self.edit_table(block, |t| {
            if twip == 0 || col >= width(t) {
                return Err(EditError::OutOfRange);
            }
            let l = &mut t.layout.col_widths;
            if l.len() <= col {
                l.resize(col + 1, None);
            }
            l[col] = Some(twip);
            Ok(())
        })
    }

    /// 表全体の罫線。`None` で指定を消す。色は `RRGGBB`。
    pub fn set_table_border(
        &mut self,
        block: usize,
        border: Option<Border>,
    ) -> Result<(), EditError> {
        if let Some(b) = &border
            && !valid_color(&b.color)
        {
            return Err(EditError::OutOfRange);
        }
        self.edit_table(block, |t| {
            t.layout.border = border;
            Ok(())
        })
    }

    /// セルの塗り（`RRGGBB`）。`None` で消す。
    pub fn set_cell_fill(
        &mut self,
        block: usize,
        row: usize,
        col: usize,
        color: Option<&str>,
    ) -> Result<(), EditError> {
        if color.is_some_and(|c| !valid_color(c)) {
            return Err(EditError::OutOfRange);
        }
        self.edit_table(block, |t| {
            if t.rows.get(row).is_none_or(|r| col >= r.cells.len()) {
                return Err(EditError::OutOfRange);
            }
            t.layout.fills.retain(|f| (f.0, f.1) != (row, col));
            if let Some(c) = color {
                t.layout.fills.push((row, col, c.to_ascii_uppercase()));
            }
            Ok(())
        })
    }
}

fn valid_color(c: &str) -> bool {
    c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 行（`rows`）か列 `at` を消したあとの結合の直し。結合が1つのセルに縮んだら外す。
fn shrink(merges: &mut Vec<CellMerge>, at: usize, rows: bool) {
    for m in merges.iter_mut() {
        let (start, span) = if rows {
            (&mut m.row, &mut m.row_span)
        } else {
            (&mut m.col, &mut m.col_span)
        };
        if at < *start {
            *start -= 1;
        } else if at < *start + *span {
            *span -= 1;
        }
    }
    merges.retain(|m| m.row_span >= 1 && m.col_span >= 1 && m.row_span * m.col_span >= 2);
}
