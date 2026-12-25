//! 表の編集（M3-T06、AC-008）: 行・列の追加と削除、セルの結合と解除、列幅・行の高さ、セルの塗り。
//!
//! 操作はすべて既存の [`Op::ReplaceTable`]（表の外枠の大きさが変わるときは [`Op::SetTransform`] も）
//! の列として作る。[`History::apply_group`](super::History::apply_group) で適用すれば1回で元に戻せ、
//! [`Change`](super::Change) も記録される。
//!
//! 結合の決まり（OOXML と同じ）: 行の `cells` は列ごとに1つずつ並び、結合の左上のセル（起点）が
//! `grid_span`（横の数）と `row_span`（縦の数）を持ち、覆われたセルは `merged`。起点は 0 を 1 とみなす。
//! 編集の前に表がこの決まりを満たすか確かめ、満たさない表（壊れたファイル）は `WrongTarget` で拒む。
//! 編集後の表は必ず決まりを満たす（覆われたセルの `grid_span` / `row_span` は 1 にそろえる）。

use super::{EditError, Op, ShapeAddr};
use crate::model::{
    Emu, Fill, Paragraph, Presentation, Shape, ShapeKind, Table, TableCell, TableRow, TableStyle,
    TextBody,
};

/// 表のセルの範囲（行・列、両端を含む、順不同）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRange {
    pub first: (usize, usize),
    pub last: (usize, usize),
}

impl CellRange {
    /// 左上と右下（両端を含む）。
    fn bounds(self) -> (usize, usize, usize, usize) {
        let (a, b) = (self.first, self.last);
        (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
    }
}

/// 結合の起点が覆う四角形（1×1 も含む）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Block {
    r: usize,
    c: usize,
    rs: usize,
    cs: usize,
}

impl Block {
    fn contains(&self, r: usize, c: usize) -> bool {
        (self.r..self.r + self.rs).contains(&r) && (self.c..self.c + self.cs).contains(&c)
    }

    fn intersects(&self, (r0, c0, r1, c1): (usize, usize, usize, usize)) -> bool {
        self.r <= r1 && r0 < self.r + self.rs && self.c <= c1 && c0 < self.c + self.cs
    }

    fn inside(&self, (r0, c0, r1, c1): (usize, usize, usize, usize)) -> bool {
        self.r >= r0 && self.c >= c0 && self.r + self.rs <= r1 + 1 && self.c + self.cs <= c1 + 1
    }
}

/// 起点の一覧。決まりを満たさない表は `None`。
fn blocks_of(t: &Table) -> Option<Vec<Block>> {
    let (nr, nc) = (t.rows.len(), t.column_widths.len());
    if nr == 0 || nc == 0 || t.rows.iter().any(|row| row.cells.len() != nc) {
        return None;
    }
    let mut owned = vec![false; nr * nc];
    let mut blocks = Vec::new();
    for (r, row) in t.rows.iter().enumerate() {
        for (c, cell) in row.cells.iter().enumerate() {
            if cell.merged {
                continue;
            }
            let b = Block {
                r,
                c,
                rs: cell.row_span.max(1) as usize,
                cs: cell.grid_span.max(1) as usize,
            };
            // mutants: equivalent — `||` を `&&` にしても、はみ出した側は下の get(..)? で None になる
            if r + b.rs > nr || c + b.cs > nc {
                return None;
            }
            for rr in r..r + b.rs {
                for cc in c..c + b.cs {
                    let covered = t.rows.get(rr)?.cells.get(cc)?.merged;
                    let slot = owned.get_mut(rr * nc + cc)?;
                    if *slot || ((rr, cc) != (r, c) && !covered) {
                        return None;
                    }
                    *slot = true;
                }
            }
            blocks.push(b);
        }
    }
    owned.iter().all(|&o| o).then_some(blocks)
}

/// 表が結合の決まりを満たすか（保存の前の確かめ・テスト用）。
pub fn table_is_consistent(t: &Table) -> bool {
    blocks_of(t).is_some()
}

/// セル（行・列）を覆う結合の起点（結合していなければ自分）。表が決まりを満たさないか範囲外なら `None`。
pub fn cell_owner(t: &Table, row: usize, col: usize) -> Option<(usize, usize)> {
    blocks_of(t)?
        .into_iter()
        .find(|b| b.contains(row, col))
        .map(|b| (b.r, b.c))
}

/// 編集用の表。行・列の操作は行で書き、列は転置して同じ処理を使う。
struct Grid {
    widths: Vec<Emu>,
    heights: Vec<Emu>,
    /// 列・行の元の番号（`Table::column_sources` / `TableRow::source`）。足したものは `None`。
    col_src: Vec<Option<u32>>,
    row_src: Vec<Option<u32>>,
    cells: Vec<Vec<TableCell>>,
    blocks: Vec<Block>,
    first_row: bool,
    style: Option<TableStyle>,
    band_row: bool,
}

impl Grid {
    fn new(t: &Table) -> Result<Self, EditError> {
        let blocks = blocks_of(t).ok_or(EditError::WrongTarget)?;
        Ok(Self {
            widths: t.column_widths.clone(),
            heights: t.rows.iter().map(|r| r.height).collect(),
            // 長さが合わない（手で作った表など）ときは対応なしとして揃える
            col_src: (0..t.column_widths.len())
                .map(|i| t.column_sources.get(i).copied().flatten())
                .collect(),
            row_src: t.rows.iter().map(|r| r.source).collect(),
            cells: t.rows.iter().map(|r| r.cells.clone()).collect(),
            blocks,
            first_row: t.first_row,
            style: t.style,
            band_row: t.band_row,
        })
    }

    fn into_table(mut self) -> Table {
        for cell in self.cells.iter_mut().flatten() {
            cell.merged = true;
            cell.grid_span = 1;
            cell.row_span = 1;
        }
        for b in &self.blocks {
            if let Some(cell) = self.cells.get_mut(b.r).and_then(|row| row.get_mut(b.c)) {
                cell.merged = false;
                cell.grid_span = b.cs as u32;
                cell.row_span = b.rs as u32;
            }
        }
        Table {
            first_row: self.first_row,
            style: self.style,
            band_row: self.band_row,
            column_widths: self.widths,
            column_sources: self.col_src,
            rows: self
                .heights
                .into_iter()
                .zip(self.row_src)
                .zip(self.cells)
                .map(|((height, source), cells)| TableRow {
                    height,
                    cells,
                    source,
                })
                .collect(),
        }
    }

    fn transpose(self) -> Self {
        let mut cols: Vec<Vec<TableCell>> = self.widths.iter().map(|_| Vec::new()).collect();
        for row in self.cells {
            for (cell, col) in row.into_iter().zip(cols.iter_mut()) {
                col.push(cell);
            }
        }
        Self {
            widths: self.heights,
            heights: self.widths,
            col_src: self.row_src,
            row_src: self.col_src,
            first_row: self.first_row,
            style: self.style,
            band_row: self.band_row,
            cells: cols,
            blocks: self
                .blocks
                .into_iter()
                .map(|b| Block {
                    r: b.c,
                    c: b.r,
                    rs: b.cs,
                    cs: b.rs,
                })
                .collect(),
        }
    }

    fn cell(&self, r: usize, c: usize) -> Result<&TableCell, EditError> {
        self.cells
            .get(r)
            .and_then(|row| row.get(c))
            .ok_or(EditError::WrongTarget)
    }

    fn cell_mut(&mut self, r: usize, c: usize) -> Result<&mut TableCell, EditError> {
        self.cells
            .get_mut(r)
            .and_then(|row| row.get_mut(c))
            .ok_or(EditError::WrongTarget)
    }

    fn owner(&self, r: usize, c: usize) -> Result<Block, EditError> {
        self.blocks
            .iter()
            .find(|b| b.contains(r, c))
            .copied()
            .ok_or(EditError::WrongTarget)
    }

    /// 行 `at` の前に行を足す（`at` が行の数なら末尾）。高さと書式は隣の行（上、無ければ下）を写す。
    /// 縦の結合をまたぐ所は結合を1行のばす。
    fn insert_row(&mut self, at: usize) -> Result<(), EditError> {
        if at > self.heights.len() {
            return Err(EditError::WrongTarget);
        }
        let src = at.saturating_sub(1);
        let height = *self.heights.get(src).ok_or(EditError::WrongTarget)?;
        let row = (0..self.widths.len())
            .map(|c| {
                let o = self.owner(src, c)?;
                Ok(blank_like(self.cell(o.r, o.c)?))
            })
            .collect::<Result<Vec<_>, EditError>>()?;
        for b in &mut self.blocks {
            if b.r >= at {
                b.r += 1;
            } else if b.r + b.rs > at {
                b.rs += 1;
            }
        }
        for c in 0..self.widths.len() {
            if !self.blocks.iter().any(|b| b.contains(at, c)) {
                self.blocks.push(Block {
                    r: at,
                    c,
                    rs: 1,
                    cs: 1,
                });
            }
        }
        self.cells.insert(at, row);
        self.heights.insert(at, height);
        self.row_src.insert(at, None);
        Ok(())
    }

    /// 行 `r` を消す。最後の1行は消せない（表ごと消すのは `DeleteShape`）。
    /// その行から始まる縦の結合は、中身を下の行へ移して1行縮める。
    fn delete_row(&mut self, r: usize) -> Result<(), EditError> {
        if r >= self.heights.len() || self.heights.len() == 1 {
            return Err(EditError::WrongTarget);
        }
        let moving: Vec<usize> = self
            .blocks
            .iter()
            .filter(|b| b.r == r && b.rs > 1)
            .map(|b| b.c)
            .collect();
        let (upper, lower) = self.cells.split_at_mut(r + 1);
        if let (Some(a), Some(b)) = (upper.last_mut(), lower.first_mut()) {
            for c in moving {
                if let (Some(x), Some(y)) = (a.get_mut(c), b.get_mut(c)) {
                    std::mem::swap(x, y);
                }
            }
        }
        self.blocks.retain_mut(|b| {
            if b.r == r {
                b.rs -= 1;
                b.rs > 0
            } else {
                // mutants: equivalent — b.r == r は上の分岐で済んでいるので `>=` と同じ
                if b.r > r {
                    b.r -= 1;
                } else if b.r + b.rs > r {
                    b.rs -= 1;
                }
                true
            }
        });
        self.cells.remove(r);
        self.heights.remove(r);
        self.row_src.remove(r);
        Ok(())
    }

    /// 列の操作: 転置して行の操作を使う。
    fn on_columns(
        &mut self,
        f: impl FnOnce(&mut Grid) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let taken = std::mem::replace(
            self,
            Grid {
                widths: Vec::new(),
                heights: Vec::new(),
                col_src: Vec::new(),
                row_src: Vec::new(),
                cells: Vec::new(),
                blocks: Vec::new(),
                first_row: false,
                band_row: false,
                style: None,
            },
        );
        let mut t = taken.transpose();
        let result = f(&mut t);
        *self = t.transpose();
        result
    }

    /// 範囲を1つのセルに結合する。範囲の外にはみ出す結合があれば `WrongTarget`。
    /// 文字のあるセルの段落を読む順に起点へ集める（PowerPoint と同じ）。
    fn merge(&mut self, range: CellRange) -> Result<(), EditError> {
        let rect @ (r0, c0, r1, c1) = range.bounds();
        if r1 >= self.heights.len() || c1 >= self.widths.len() {
            return Err(EditError::WrongTarget);
        }
        let (mut inside, outside): (Vec<Block>, Vec<Block>) =
            self.blocks.iter().partition(|b| b.intersects(rect));
        if inside.iter().any(|b| !b.inside(rect)) {
            return Err(EditError::WrongTarget);
        }
        inside.sort_by_key(|b| (b.r, b.c));
        let mut paragraphs: Vec<Paragraph> = Vec::new();
        for b in &inside {
            let cell = self.cell_mut(b.r, b.c)?;
            let has_text = cell
                .text
                .paragraphs
                .iter()
                .any(|p| p.runs.iter().any(|run| !run.text.is_empty()));
            if has_text {
                let blank = blank_like(cell).text.paragraphs;
                paragraphs.extend(std::mem::replace(&mut cell.text.paragraphs, blank));
            }
        }
        if !paragraphs.is_empty() {
            self.cell_mut(r0, c0)?.text.paragraphs = paragraphs;
        }
        self.blocks = outside;
        self.blocks.push(Block {
            r: r0,
            c: c0,
            rs: r1 - r0 + 1,
            cs: c1 - c0 + 1,
        });
        Ok(())
    }

    /// セル（行・列）を含む結合を解く。現れたセルは起点の塗りを写し、段落が無ければ空の段落を持つ。
    fn split(&mut self, r: usize, c: usize) -> Result<(), EditError> {
        let b = self.owner(r, c)?;
        let origin = self.cell(b.r, b.c)?;
        let (fill, blank) = (origin.fill.clone(), blank_like(origin).text);
        self.blocks.retain(|x| *x != b);
        for rr in b.r..b.r + b.rs {
            for cc in b.c..b.c + b.cs {
                if (rr, cc) != (b.r, b.c) {
                    let cell = self.cell_mut(rr, cc)?;
                    cell.fill = fill.clone();
                    if cell.text.paragraphs.is_empty() {
                        cell.text = blank.clone();
                    }
                }
                self.blocks.push(Block {
                    r: rr,
                    c: cc,
                    rs: 1,
                    cs: 1,
                });
            }
        }
        Ok(())
    }
}

/// `cell` と同じ書式（余白・配置・塗り・罫線・最初の段落と文字の書式）の空のセル。
fn blank_like(cell: &TableCell) -> TableCell {
    let mut p = cell.text.paragraphs.first().cloned().unwrap_or(Paragraph {
        line_spacing: 1.0,
        ..Paragraph::default()
    });
    if let Some(run) = p.runs.first() {
        p.end_props = run.props.clone();
    }
    p.runs.clear();
    TableCell {
        text: TextBody {
            insets: cell.text.insets,
            anchor: cell.text.anchor,
            wrap: cell.text.wrap,
            autofit: cell.text.autofit,
            paragraphs: vec![p],
        },
        fill: cell.fill.clone(),
        borders: cell.borders.clone(),
        grid_span: 1,
        row_span: 1,
        merged: false,
        source: None,
    }
}

fn find_shape<'a>(pres: &'a Presentation, addr: &ShapeAddr) -> Option<&'a Shape> {
    let (first, rest) = addr.path.split_first()?;
    let mut s = pres.slides.get(addr.slide)?.shapes.get(*first)?;
    for &i in rest {
        let ShapeKind::Group { children, .. } = &s.kind else {
            return None;
        };
        s = children.get(i)?;
    }
    Some(s)
}

/// 表を編集して操作の列にする。列幅・行の高さの合計が変わったら外枠の大きさも同じだけ変える。
fn edit(
    pres: &Presentation,
    shape: &ShapeAddr,
    f: impl FnOnce(&mut Grid) -> Result<(), EditError>,
) -> Result<Vec<Op>, EditError> {
    let s = find_shape(pres, shape).ok_or_else(|| EditError::NoShape(shape.clone()))?;
    let ShapeKind::Table(table) = &s.kind else {
        return Err(EditError::WrongTarget);
    };
    let mut grid = Grid::new(table)?;
    f(&mut grid)?;
    let new = grid.into_table();
    let ((w0, h0), (w1, h1)) = (totals(table), totals(&new));
    let (dw, dh) = (w1 - w0, h1 - h0);
    let mut ops = vec![Op::ReplaceTable {
        shape: shape.clone(),
        new: Box::new(new),
    }];
    if dw != 0 || dh != 0 {
        let mut transform = s.transform;
        transform.rect.width = Emu(transform.rect.width.0 + dw);
        transform.rect.height = Emu(transform.rect.height.0 + dh);
        ops.push(Op::SetTransform {
            shape: shape.clone(),
            transform,
        });
    }
    Ok(ops)
}

/// 列幅の合計と行の高さの合計。
fn totals(t: &Table) -> (i64, i64) {
    (
        t.column_widths.iter().map(|w| w.0).sum(),
        t.rows.iter().map(|r| r.height.0).sum(),
    )
}

/// 行 `at` の前に行を足す（`at` = 行の数で末尾）。高さと書式は上の行（先頭なら下の行）を写す。
pub fn insert_row_op(
    pres: &Presentation,
    shape: &ShapeAddr,
    at: usize,
) -> Result<Vec<Op>, EditError> {
    edit(pres, shape, |g| g.insert_row(at))
}

/// 行 `row` を消す。最後の1行は消せない（`WrongTarget`）。
pub fn delete_row_op(
    pres: &Presentation,
    shape: &ShapeAddr,
    row: usize,
) -> Result<Vec<Op>, EditError> {
    edit(pres, shape, |g| g.delete_row(row))
}

/// 列 `at` の前に列を足す（`at` = 列の数で末尾）。幅と書式は左の列（先頭なら右の列）を写す。
pub fn insert_column_op(
    pres: &Presentation,
    shape: &ShapeAddr,
    at: usize,
) -> Result<Vec<Op>, EditError> {
    edit(pres, shape, |g| g.on_columns(|t| t.insert_row(at)))
}

/// 列 `col` を消す。最後の1列は消せない（`WrongTarget`）。
pub fn delete_column_op(
    pres: &Presentation,
    shape: &ShapeAddr,
    col: usize,
) -> Result<Vec<Op>, EditError> {
    edit(pres, shape, |g| g.on_columns(|t| t.delete_row(col)))
}

/// 範囲のセルを結合する。範囲の外にはみ出す結合があると `WrongTarget`。
pub fn merge_cells_op(
    pres: &Presentation,
    shape: &ShapeAddr,
    range: CellRange,
) -> Result<Vec<Op>, EditError> {
    edit(pres, shape, |g| g.merge(range))
}

/// セル（行・列。覆われたセルでもよい）を含む結合を解く。
pub fn split_cell_op(
    pres: &Presentation,
    shape: &ShapeAddr,
    row: usize,
    col: usize,
) -> Result<Vec<Op>, EditError> {
    edit(pres, shape, |g| g.split(row, col))
}

/// 列の幅を変える（1 EMU 以上）。表の外枠の幅も同じだけ変わる。
pub fn set_column_width_op(
    pres: &Presentation,
    shape: &ShapeAddr,
    col: usize,
    width: Emu,
) -> Result<Vec<Op>, EditError> {
    edit(pres, shape, |g| set_len(&mut g.widths, col, width))
}

/// 行の高さを変える（1 EMU 以上）。表の外枠の高さも同じだけ変わる。
pub fn set_row_height_op(
    pres: &Presentation,
    shape: &ShapeAddr,
    row: usize,
    height: Emu,
) -> Result<Vec<Op>, EditError> {
    edit(pres, shape, |g| set_len(&mut g.heights, row, height))
}

fn set_len(v: &mut [Emu], i: usize, len: Emu) -> Result<(), EditError> {
    if len.0 <= 0 {
        return Err(EditError::WrongTarget);
    }
    *v.get_mut(i).ok_or(EditError::WrongTarget)? = len;
    Ok(())
}

/// 範囲のセル（結合されたセルは起点）の塗りを変える。`None` は塗りなし。
pub fn cell_fill_op(
    pres: &Presentation,
    shape: &ShapeAddr,
    range: CellRange,
    fill: Option<Fill>,
) -> Result<Vec<Op>, EditError> {
    edit(pres, shape, |g| {
        let (r0, c0, r1, c1) = range.bounds();
        for r in r0..=r1 {
            for c in c0..=c1 {
                let o = g.owner(r, c)?;
                g.cell_mut(o.r, o.c)?.fill = fill.clone();
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{Change, History, TextTarget, text_body};
    use crate::model::{Color, Rect, Run, Slide, SourceRef, Transform};

    fn cell(text: &str) -> TableCell {
        TableCell {
            text: TextBody {
                paragraphs: vec![Paragraph {
                    line_spacing: 1.0,
                    runs: vec![Run {
                        text: text.into(),
                        ..Run::default()
                    }],
                    ..Paragraph::default()
                }],
                ..TextBody::default()
            },
            grid_span: 1,
            row_span: 1,
            ..TableCell::default()
        }
    }

    fn covered() -> TableCell {
        // 読み込みと同じく、覆われたセルの span は 1。
        TableCell {
            merged: true,
            grid_span: 1,
            row_span: 1,
            ..TableCell::default()
        }
    }

    /// 3×3。左上の2×2が結合（起点 "A"）。
    ///   A  A  c
    ///   A  A  f
    ///   g  h  i
    fn merged_table() -> Table {
        let mut a = cell("A");
        a.grid_span = 2;
        a.row_span = 2;
        Table {
            style: None,
            band_row: false,
            first_row: false,
            column_widths: vec![Emu(100), Emu(200), Emu(300)],
            column_sources: vec![Some(0), Some(1), Some(2)],
            rows: vec![
                TableRow {
                    height: Emu(10),
                    source: Some(0),
                    cells: vec![a, covered(), cell("c")],
                },
                TableRow {
                    height: Emu(20),
                    source: Some(1),
                    cells: vec![covered(), covered(), cell("f")],
                },
                TableRow {
                    height: Emu(30),
                    source: Some(2),
                    cells: vec![cell("g"), cell("h"), cell("i")],
                },
            ],
        }
    }

    fn pres(table: Table) -> Presentation {
        let (width, height) = totals(&table);
        Presentation {
            slides: vec![Slide {
                shapes: vec![Shape {
                    id: 7,
                    name: "表".into(),
                    transform: Transform {
                        rect: Rect {
                            x: Emu(5),
                            y: Emu(5),
                            width: Emu(width),
                            height: Emu(height),
                        },
                        ..Transform::default()
                    },
                    kind: ShapeKind::Table(table),
                    source: SourceRef {
                        part: "/ppt/slides/slide1.xml".into(),
                        path: vec![2, 2],
                    },
                    inherited: false,
                    hyperlink: None,
                    placeholder: None,
                }],
                source: SourceRef {
                    part: "/ppt/slides/slide1.xml".into(),
                    path: vec![],
                },
                ..Slide::default()
            }],
            ..Presentation::default()
        }
    }

    fn addr() -> ShapeAddr {
        ShapeAddr::top(0, 0)
    }

    fn table(p: &Presentation) -> &Table {
        match &p.slides[0].shapes[0].kind {
            ShapeKind::Table(t) => t,
            _ => panic!("表ではない"),
        }
    }

    /// 各セルの文字（覆われたセルは "-"）。
    fn texts(t: &Table) -> Vec<Vec<String>> {
        t.rows
            .iter()
            .map(|r| {
                r.cells
                    .iter()
                    .map(|c| {
                        if c.merged {
                            "-".into()
                        } else {
                            c.text
                                .paragraphs
                                .iter()
                                .flat_map(|p| &p.runs)
                                .map(|r| r.text.as_str())
                                .collect()
                        }
                    })
                    .collect()
            })
            .collect()
    }

    fn spans(t: &Table) -> Vec<(u32, u32)> {
        t.rows
            .iter()
            .flat_map(|r| &r.cells)
            .filter(|c| !c.merged)
            .map(|c| (c.grid_span, c.row_span))
            .collect()
    }

    /// 操作を適用し、決まりを満たすこと・元に戻すと元どおりになること・変更が記録されることを確かめる。
    fn run(
        table0: Table,
        make: impl Fn(&Presentation) -> Result<Vec<Op>, EditError>,
    ) -> Result<Presentation, EditError> {
        let mut p = pres(table0);
        let orig = p.clone();
        let mut h = History::new();
        let ops = make(&p)?;
        h.apply_group(&mut p, ops)?;
        assert!(table_is_consistent(table(&p)));
        let width: i64 = table(&p).column_widths.iter().map(|w| w.0).sum();
        let height: i64 = table(&p).rows.iter().map(|r| r.height.0).sum();
        let rect = p.slides[0].shapes[0].transform.rect;
        assert_eq!((rect.width.0, rect.height.0), (width, height));
        assert_eq!(
            h.changes(),
            &[Change::Shape {
                slide_part: "/ppt/slides/slide1.xml".into(),
                shape: SourceRef {
                    part: "/ppt/slides/slide1.xml".into(),
                    path: vec![2, 2],
                },
            }]
        );
        let edited = p.clone();
        assert!(h.undo(&mut p)?);
        assert_eq!(p, orig);
        assert!(h.redo(&mut p)?);
        assert_eq!(p, edited);
        Ok(edited)
    }

    #[test]
    fn table_edit_consistency_check() {
        assert!(table_is_consistent(&merged_table()));
        let mut t = merged_table();
        t.rows[0].cells[0].grid_span = 3; // c と重なる
        assert!(!table_is_consistent(&t));
        let mut t = merged_table();
        t.rows[1].cells[1].merged = false; // 結合の中に起点
        assert!(!table_is_consistent(&t));
        let mut t = merged_table();
        t.rows[2].cells[0].merged = true; // 起点の無い覆われたセル
        assert!(!table_is_consistent(&t));
        let mut t = merged_table();
        t.rows[2].cells.pop(); // 列の数が合わない
        assert!(!table_is_consistent(&t));
        assert_eq!(cell_owner(&merged_table(), 1, 1), Some((0, 0)));
        assert_eq!(cell_owner(&merged_table(), 1, 2), Some((1, 2)));
        assert_eq!(cell_owner(&merged_table(), 3, 0), None);
    }

    #[test]
    fn table_edit_insert_rows() -> Result<(), EditError> {
        // 結合をまたぐ所に足すと結合がのびる。
        let p = run(merged_table(), |p| insert_row_op(p, &addr(), 1))?;
        let t = table(&p);
        assert_eq!(t.rows[1].height, Emu(10));
        assert_eq!(texts(t)[1], ["-", "-", ""]);
        assert_eq!(t.rows[0].cells[0].row_span, 3);
        // 先頭・末尾に足すと結合は動くだけ。
        let p = run(merged_table(), |p| insert_row_op(p, &addr(), 0))?;
        assert_eq!(texts(table(&p))[0], ["", "", ""]);
        assert_eq!(table(&p).rows[1].cells[0].row_span, 2);
        let p = run(merged_table(), |p| insert_row_op(p, &addr(), 3))?;
        assert_eq!(table(&p).rows[3].height, Emu(30));
        assert!(insert_row_op(&pres(merged_table()), &addr(), 4).is_err());
        Ok(())
    }

    #[test]
    fn table_edit_new_cells_copy_format() -> Result<(), EditError> {
        let mut t = merged_table();
        t.rows[2].cells[2].fill = Some(Fill::Solid(Color::rgb(1, 2, 3)));
        t.rows[2].cells[2].text.paragraphs[0].runs[0].props.bold = true;
        let p = run(t, |p| insert_row_op(p, &addr(), 3))?;
        let c = &table(&p).rows[3].cells[2];
        assert_eq!(c.fill, Some(Fill::Solid(Color::rgb(1, 2, 3))));
        assert!(c.text.paragraphs[0].runs.is_empty());
        assert!(c.text.paragraphs[0].end_props.bold);
        Ok(())
    }

    #[test]
    fn table_edit_delete_rows() -> Result<(), EditError> {
        // 結合の始まりの行を消すと、中身が下の行へ移り結合が縮む。
        let p = run(merged_table(), |p| delete_row_op(p, &addr(), 0))?;
        let t = table(&p);
        assert_eq!(texts(t), [["A", "-", "f"], ["g", "h", "i"]]);
        assert_eq!(t.rows[0].cells[0].grid_span, 2);
        assert_eq!(t.rows[0].cells[0].row_span, 1);
        // 結合の途中の行を消すと結合が縮む。
        let p = run(merged_table(), |p| delete_row_op(p, &addr(), 1))?;
        assert_eq!(texts(table(&p)), [["A", "-", "c"], ["g", "h", "i"]]);
        let p = run(merged_table(), |p| delete_row_op(p, &addr(), 2))?;
        assert_eq!(table(&p).rows.len(), 2);
        assert!(delete_row_op(&pres(merged_table()), &addr(), 3).is_err());
        // 最後の1行は消せない。
        let mut one = merged_table();
        one.rows.truncate(1);
        one.rows[0].cells[0].row_span = 1;
        assert!(delete_row_op(&pres(one), &addr(), 0).is_err());
        Ok(())
    }

    #[test]
    fn table_edit_columns() -> Result<(), EditError> {
        let p = run(merged_table(), |p| insert_column_op(p, &addr(), 1))?;
        let t = table(&p);
        assert_eq!(t.column_widths, [Emu(100), Emu(100), Emu(200), Emu(300)]);
        assert_eq!(texts(t)[0], ["A", "-", "-", "c"]);
        assert_eq!(texts(t)[2], ["g", "", "h", "i"]);
        assert_eq!(t.rows[0].cells[0].grid_span, 3);
        let p = run(merged_table(), |p| delete_column_op(p, &addr(), 0))?;
        let t = table(&p);
        assert_eq!(texts(t), [["A", "c"], ["-", "f"], ["h", "i"]]);
        assert_eq!(
            (t.rows[0].cells[0].grid_span, t.rows[0].cells[0].row_span),
            (1, 2)
        );
        let p = run(merged_table(), |p| delete_column_op(p, &addr(), 2))?;
        assert_eq!(table(&p).column_widths, [Emu(100), Emu(200)]);
        // 行と列を1つずつ足して1つずつ消すと元の表に戻る（AC-008 の手順）。
        let mut p = pres(merged_table());
        let mut h = History::new();
        for make in [
            insert_row_op as fn(&Presentation, &ShapeAddr, usize) -> _,
            insert_column_op,
            delete_row_op,
            delete_column_op,
        ] {
            let ops = make(&p, &addr(), 3)?;
            h.apply_group(&mut p, ops)?;
        }
        assert_eq!(p, pres(merged_table()));
        Ok(())
    }

    /// 元の a:tr / a:tc / a:gridCol への対応: 足したものは `None`、残ったものは元の番号のまま。
    #[test]
    fn table_edit_keeps_sources() -> Result<(), EditError> {
        let mut t0 = merged_table();
        for row in &mut t0.rows {
            for (c, cell) in row.cells.iter_mut().enumerate() {
                cell.source = Some(c as u32);
            }
        }
        let rows = |t: &Table| t.rows.iter().map(|r| r.source).collect::<Vec<_>>();
        let cells =
            |t: &Table, r: usize| t.rows[r].cells.iter().map(|c| c.source).collect::<Vec<_>>();
        let p = run(t0.clone(), |p| insert_row_op(p, &addr(), 1))?;
        assert_eq!(rows(table(&p)), [Some(0), None, Some(1), Some(2)]);
        assert_eq!(cells(table(&p), 1), [None, None, None]);
        assert_eq!(cells(table(&p), 3), [Some(0), Some(1), Some(2)]);
        let p = run(t0.clone(), |p| delete_row_op(p, &addr(), 2))?;
        assert_eq!(rows(table(&p)), [Some(0), Some(1)]);
        let p = run(t0.clone(), |p| insert_column_op(p, &addr(), 3))?;
        assert_eq!(table(&p).column_sources, [Some(0), Some(1), Some(2), None]);
        assert_eq!(cells(table(&p), 2), [Some(0), Some(1), Some(2), None]);
        assert_eq!(rows(table(&p)), [Some(0), Some(1), Some(2)]);
        let p = run(t0, |p| delete_column_op(p, &addr(), 0))?;
        assert_eq!(table(&p).column_sources, [Some(1), Some(2)]);
        assert_eq!(cells(table(&p), 2), [Some(1), Some(2)]);
        Ok(())
    }

    #[test]
    fn table_edit_merge_and_split() -> Result<(), EditError> {
        // h と i を結合: 文字は読む順に起点へ集まる。
        let range = CellRange {
            first: (2, 2),
            last: (2, 1),
        };
        let p = run(merged_table(), |p| merge_cells_op(p, &addr(), range))?;
        let t = table(&p);
        assert_eq!(texts(t)[2], ["g", "hi", "-"]);
        assert_eq!(t.rows[2].cells[1].text.paragraphs.len(), 2);
        assert_eq!(t.rows[2].cells[2].text.paragraphs.len(), 1);
        // 既存の結合を含む範囲は丸ごとなら結合できる。
        let all = CellRange {
            first: (0, 0),
            last: (2, 2),
        };
        let p = run(merged_table(), |p| merge_cells_op(p, &addr(), all))?;
        assert_eq!(spans(table(&p)), [(3, 3)]);
        // 結合の一部だけを含む範囲は拒む。
        let part = CellRange {
            first: (1, 1),
            last: (2, 1),
        };
        assert_eq!(
            merge_cells_op(&pres(merged_table()), &addr(), part),
            Err(EditError::WrongTarget)
        );
        // 覆われたセルを指して解除すると、2×2 が4つのセルに戻り、起点の塗りが写る。
        let mut t = merged_table();
        t.rows[0].cells[0].fill = Some(Fill::Solid(Color::WHITE));
        let p = run(t, |p| split_cell_op(p, &addr(), 1, 1))?;
        let t = table(&p);
        assert_eq!(spans(t), [(1, 1); 9]);
        assert_eq!(texts(t)[1], ["", "", "f"]);
        assert_eq!(t.rows[1].cells[1].fill, Some(Fill::Solid(Color::WHITE)));
        // 現れたセルにはすぐ文字を打てる（空の段落がある）。
        let target = TextTarget {
            shape: addr(),
            cell: Some((1, 1)),
        };
        assert_eq!(text_body(&p, &target).map(|b| b.paragraphs.len()), Some(1));
        Ok(())
    }

    #[test]
    fn table_edit_sizes_and_fill() -> Result<(), EditError> {
        let p = run(merged_table(), |p| {
            set_column_width_op(p, &addr(), 1, Emu(250))
        })?;
        assert_eq!(p.slides[0].shapes[0].transform.rect.width, Emu(650));
        let p = run(merged_table(), |p| set_row_height_op(p, &addr(), 2, Emu(5)))?;
        assert_eq!(p.slides[0].shapes[0].transform.rect.height, Emu(35));
        assert!(set_row_height_op(&pres(merged_table()), &addr(), 0, Emu(0)).is_err());
        assert!(set_column_width_op(&pres(merged_table()), &addr(), 3, Emu(9)).is_err());
        let red = Some(Fill::Solid(Color::rgb(255, 0, 0)));
        let range = CellRange {
            first: (1, 1),
            last: (1, 2),
        };
        let p = run(merged_table(), |p| {
            cell_fill_op(p, &addr(), range, red.clone())
        })?;
        let t = table(&p);
        assert_eq!(t.rows[0].cells[0].fill, red); // 覆われたセルを指すと起点が塗られる
        assert_eq!(t.rows[1].cells[2].fill, red);
        assert_eq!(t.rows[2].cells[2].fill, None);
        // 外枠の大きさは変わらない（SetTransform を出さない）。
        assert_eq!(cell_fill_op(&p, &addr(), range, None)?.len(), 1);
        Ok(())
    }

    #[test]
    fn table_edit_rejects_broken_tables_and_non_tables() {
        let mut t = merged_table();
        t.rows[0].cells[0].grid_span = 9;
        let p = pres(t);
        let before = p.clone();
        assert_eq!(insert_row_op(&p, &addr(), 0), Err(EditError::WrongTarget));
        assert_eq!(p, before);
        assert_eq!(
            insert_row_op(&p, &ShapeAddr::top(0, 1), 0),
            Err(EditError::NoShape(ShapeAddr::top(0, 1)))
        );
        let mut p = pres(merged_table());
        p.slides[0].shapes[0].kind = ShapeKind::Unsupported { fallback: None };
        assert_eq!(insert_row_op(&p, &addr(), 0), Err(EditError::WrongTarget));
    }

    /// 幅 100・高さ 10 の格子。
    fn grid(rows: Vec<Vec<TableCell>>) -> Table {
        Table {
            style: None,
            band_row: false,
            first_row: false,
            column_widths: vec![Emu(100); rows.first().map_or(0, Vec::len)],
            column_sources: vec![],
            rows: rows
                .into_iter()
                .map(|cells| TableRow {
                    height: Emu(10),
                    source: None,
                    cells,
                })
                .collect(),
        }
    }

    fn spanned(text: &str, gs: u32, rs: u32) -> TableCell {
        TableCell {
            grid_span: gs,
            row_span: rs,
            ..cell(text)
        }
    }

    #[test]
    fn table_edit_consistency_edges() {
        // 行が無い・列が無い表
        assert!(!table_is_consistent(&grid(vec![])));
        let mut t = grid(vec![vec![]]);
        assert!(!table_is_consistent(&t));
        t.column_widths.push(Emu(100));
        t.rows.clear();
        assert!(!table_is_consistent(&t));
        // 行の末尾に余分な覆われたセル
        let mut t = merged_table();
        t.rows[2].cells.push(covered());
        assert!(!table_is_consistent(&t));
        // 表の端まで届く結合（下・右）は正しい
        let mut col: Vec<Vec<TableCell>> = (0..5).map(|i| vec![cell(&i.to_string())]).collect();
        col[3][0].row_span = 2;
        col[4][0] = covered();
        assert!(table_is_consistent(&grid(col)));
        let mut row: Vec<TableCell> = (0..5).map(|i| cell(&i.to_string())).collect();
        row[3].grid_span = 2;
        row[4] = covered();
        assert!(table_is_consistent(&grid(vec![row])));
    }

    #[test]
    fn table_edit_merge_rejects_partial_spans_and_out_of_range() {
        let range = |first, last| CellRange { first, last };
        // 縦の結合（行1〜2）の上半分だけを含む範囲
        let t = grid(vec![
            vec![cell("a")],
            vec![spanned("b", 1, 2)],
            vec![covered()],
        ]);
        assert_eq!(
            merge_cells_op(&pres(t), &addr(), range((0, 0), (1, 0))),
            Err(EditError::WrongTarget)
        );
        // 横の結合（列1〜2）の左半分だけを含む範囲
        let t = grid(vec![vec![cell("a"), spanned("b", 2, 1), covered()]]);
        assert_eq!(
            merge_cells_op(&pres(t), &addr(), range((0, 0), (0, 1))),
            Err(EditError::WrongTarget)
        );
        // 行だけがはみ出す範囲
        assert_eq!(
            merge_cells_op(&pres(merged_table()), &addr(), range((0, 2), (5, 2))),
            Err(EditError::WrongTarget)
        );
    }

    #[test]
    fn table_edit_delete_row_above_horizontal_merge() -> Result<(), EditError> {
        let t = grid(vec![
            vec![cell("x"), cell("y")],
            vec![spanned("z", 2, 1), covered()],
        ]);
        let p = run(t, |p| delete_row_op(p, &addr(), 0))?;
        assert_eq!(texts(table(&p)), [["z", "-"]]);
        assert_eq!(spans(table(&p)), [(2, 1)]);
        Ok(())
    }

    #[test]
    fn table_edit_new_row_from_cell_without_paragraphs() -> Result<(), EditError> {
        let t = grid(vec![vec![TableCell::default()]]);
        let p = run(t, |p| insert_row_op(p, &addr(), 1))?;
        let paras = &table(&p).rows[1].cells[0].text.paragraphs;
        assert_eq!(paras.len(), 1);
        assert_eq!(paras[0].line_spacing, 1.0);
        Ok(())
    }
}
