//! 表の作成と編集（WR-M3-5a）。すべて `Editor::run` の本文差し替え1歩なので、1回で元に戻せる。
//!
//! 結合すると、隠れるセルの中身は先頭のセルへ移る（Word と同じ）。
//! shortcut: 罫線は表全体だけ。セルごとの罫線は、画面がセルの辺を選べるようになったら足す。

use crate::cell_edit::table;
use crate::edit::{EditError, Editor, Step};
use crate::model::*;

fn empty_cell() -> Vec<Block> {
    vec![Block::Paragraph(Paragraph::default())]
}

/// 文字も図も無い段落だけのセルか。
fn is_blank(cell: &[Block]) -> bool {
    cell.iter().all(|b| match b {
        Block::Paragraph(p) => {
            let blank = |r: &Run| {
                r.text.is_empty()
                    && r.note_ref.is_none()
                    && r.new_image.is_none()
                    && r.new_field.is_none()
            };
            p.runs.iter().all(blank) && p.images.is_empty() && p.revisions.is_empty()
        }
        Block::Table(_) => false,
        Block::Other(_) => true,
    })
}

/// セルの中身の元の位置を `by` だけ後ろへずらす（`TableRow::cell_from`）。
pub(crate) fn shift_sources(cell: &mut [Block], by: usize) {
    for b in cell {
        let s = match b {
            Block::Paragraph(p) => {
                for r in &mut p.runs {
                    // 段落をまたいで移したランの印（`edit::mark_moved`）
                    if let Some((part, i)) = r.source.part.rsplit_once('#')
                        && let Ok(i) = i.parse::<usize>()
                    {
                        r.source.part = format!("{part}#{}", i + by);
                    }
                }
                &mut p.source
            }
            Block::Table(t) => &mut t.source,
            Block::Other(s) => s,
        };
        if !s.part.is_empty() {
            s.index += by;
        }
    }
}

/// セルを元の記録ごと取り出す。
fn take_cell(t: &mut Table, row: usize, col: usize) -> (Vec<Block>, Vec<(usize, usize)>) {
    let r = &mut t.rows[row];
    let cell = std::mem::replace(&mut r.cells[col], empty_cell());
    let from = r.cell_from.get_mut(col).map(std::mem::take);
    (cell, from.unwrap_or_default())
}

fn put_cell(t: &mut Table, row: usize, col: usize, cell: (Vec<Block>, Vec<(usize, usize)>)) {
    let r = &mut t.rows[row];
    r.cells[col] = cell.0;
    if r.cell_from.len() <= col {
        r.cell_from.resize(col + 1, vec![]);
    }
    r.cell_from[col] = cell.1;
}

/// 結合の先頭の行（`rows`）か列 `at` を消す前に、中身と塗りを隣の隠れたセルへ移す。
fn keep_heads(t: &mut Table, at: usize, rows: bool) {
    for m in t.layout.merges.clone() {
        let to = if rows {
            (m.row + 1, m.col)
        } else {
            (m.row, m.col + 1)
        };
        let (start, span) = if rows {
            (m.row, m.row_span)
        } else {
            (m.col, m.col_span)
        };
        if start != at || span < 2 {
            continue;
        }
        let cell = take_cell(t, m.row, m.col);
        put_cell(t, to.0, to.1, cell);
        for f in &mut t.layout.fills {
            if (f.0, f.1) == (m.row, m.col) {
                (f.0, f.1) = to;
            }
        }
    }
}

impl Editor {
    fn edit_table(
        &mut self,
        block: usize,
        f: impl FnOnce(&mut Table) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let mut t = table(self.document(), block)?.clone();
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
            cells: (0..cols).map(|_| empty_cell()).collect(),
            ..Default::default()
        };
        let t = Table {
            rows: vec![row; rows],
            ..Default::default()
        };
        // 節の設定（`sectPr`）の後ろには置かない
        let end = crate::edit::end_of_text(self.document());
        let at = if at == self.document().body.len() {
            end
        } else {
            at
        };
        self.run(Step::Body(at, 0, vec![Block::Table(t)]))
    }

    /// `at` 行目の前に空の行を入れる（`at == 行数` で末尾）。
    pub fn insert_row(&mut self, block: usize, at: usize) -> Result<(), EditError> {
        self.edit_table(block, |t| {
            if at > t.rows.len() {
                return Err(EditError::OutOfRange);
            }
            let row = TableRow {
                cells: (0..t.cols().max(1)).map(|_| empty_cell()).collect(),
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
            keep_heads(t, row, true);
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
            if at > t.cols() || t.cols() >= 63 {
                return Err(EditError::OutOfRange);
            }
            let cols = t.cols();
            for r in &mut t.rows {
                let at = at.min(r.cells.len());
                let before = at < r.grid_before;
                r.grid_before += usize::from(before);
                r.cells
                    .insert(at, if before { vec![] } else { empty_cell() });
                if at < r.cell_from.len() {
                    r.cell_from.insert(at, vec![]);
                }
            }
            let l = &mut t.layout;
            let all: Option<Vec<u32>> = l.col_widths.iter().copied().collect();
            match all.filter(|w| w.len() == cols) {
                // 隣の列と同じ幅で足し、表の幅は変えない
                Some(mut w) => {
                    let total: u64 = w.iter().map(|w| u64::from(*w)).sum();
                    w.insert(at, w[at.saturating_sub(1)]);
                    let wide: u64 = w.iter().map(|w| u64::from(*w)).sum();
                    let fit = |w: u32| (u64::from(w) * total / wide.max(1)).max(1) as u32;
                    l.col_widths = w.into_iter().map(|w| Some(fit(w))).collect();
                }
                None if at <= l.col_widths.len() => l.col_widths.insert(at, None),
                None => {}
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
            if col >= t.cols() || t.cols() == 1 {
                return Err(EditError::OutOfRange);
            }
            keep_heads(t, col, false);
            for r in &mut t.rows {
                r.grid_before -= usize::from(col < r.grid_before);
                if col < r.cells.len() {
                    r.cells.remove(col);
                }
                if col < r.cell_from.len() {
                    r.cell_from.remove(col);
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
        let source = &table(self.document(), block)?.source;
        let old = match self.original_body().get(source.index) {
            Some(Block::Table(o)) if !source.part.is_empty() => Some(o.clone()),
            _ => None,
        };
        // 元のセルの子の数
        let kids = |(r, c): (usize, usize)| -> usize {
            let row = old.as_ref().and_then(|o| o.rows.get(r));
            row.and_then(|r| r.cells.get(c)).map_or(0, Vec::len)
        };
        self.edit_table(block, |t| {
            if row_span == 0 || col_span == 0 || row_span * col_span < 2 {
                return Err(EditError::OutOfRange);
            }
            let (Some(re), Some(ce)) = (row.checked_add(row_span), col.checked_add(col_span))
            else {
                return Err(EditError::OutOfRange);
            };
            let short = |r: &TableRow| ce > r.cells.len() || col < r.grid_before;
            if re > t.rows.len() || t.rows[row..re].iter().any(short) {
                return Err(EditError::OutOfRange);
            }
            let hit = |m: &CellMerge| {
                row < m.row + m.row_span && m.row < re && col < m.col + m.col_span && m.col < ce
            };
            if t.layout.merges.iter().any(hit) {
                return Err(EditError::OutOfRange);
            }
            // 隠れるセルの中身を先頭のセルへ移す
            let mut head = take_cell(t, row, col);
            for (r, c) in (row..re).flat_map(|r| (col..ce).map(move |c| (r, c))) {
                let own = t.rows[r].from(c).first().copied();
                let (mut cell, from) = take_cell(t, r, c);
                // セルの設定は元のまま残す
                put_cell(t, r, c, (empty_cell(), own.into_iter().collect()));
                // 空の段落は移さない。理解しない要素（ブックマークなど）は空のセルのものも移す
                if is_blank(&cell) {
                    cell.retain(|b| matches!(b, Block::Other(_)));
                } else if is_blank(&head.0) {
                    head.0.retain(|b| matches!(b, Block::Other(_)));
                }
                shift_sources(&mut cell, head.1.iter().map(|&at| kids(at)).sum());
                head.0.extend(cell);
                head.1.extend(from);
            }
            put_cell(t, row, col, head);
            t.layout.fills.retain(|f| {
                (f.0, f.1) == (row, col) || !((row..re).contains(&f.0) && (col..ce).contains(&f.1))
            });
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
            let mut merges = t.layout.merges.iter();
            let at = merges.position(|m| (m.row, m.col) == (row, col));
            let m = t.layout.merges.remove(at.ok_or(EditError::OutOfRange)?);
            // 読み込んだ横の結合で隠れていたセルは中身が無い
            for r in t.rows.iter_mut().skip(m.row).take(m.row_span) {
                for c in r.cells.iter_mut().skip(m.col).take(m.col_span) {
                    if c.is_empty() {
                        *c = empty_cell();
                    }
                }
            }
            Ok(())
        })
    }

    /// 列の幅（twip。0 は不可）。
    pub fn set_col_width(&mut self, block: usize, col: usize, twip: u32) -> Result<(), EditError> {
        self.edit_table(block, |t| {
            if twip == 0 || col >= t.cols() {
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
            let missing = |r: &TableRow| col >= r.cells.len() || col < r.grid_before;
            if t.rows.get(row).is_none_or(missing) {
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
