//! 表の画面の決まり（WR-M3-5b、SPEC:101・117）。GPUI なし。
//! 操作そのものは `ppew_wml` の `table_edit`（`Editor`）を呼ぶだけ。
//! セルの中の編集は本文と同じ `TextInput`（行き先がセルになるだけ）。ここはセルの移り方と行・列・見た目の操作。

use ppew_core::clip_table::ClipTable;
use ppew_core::model::Align as ClipAlign;
use ppew_wml::edit::{Edit, EditError, Editor};
use ppew_wml::model::{
    Align, Block, Border, CellMerge, Document, ParaProps, Paragraph, Run, Table, TableLayout,
    TableRow,
};

use crate::text_input::TextInput;

/// 選んでいるセル（行・列。0 始まり）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TableSel {
    pub row: usize,
    pub col: usize,
}

/// 新しい表の既定の大きさ。
pub const DEFAULT_ROWS: usize = 3;
pub const DEFAULT_COLS: usize = 3;
/// 列幅の増減の1歩（twip。約 0.35 cm）と、幅の指定が無い列の仮の幅。
pub const WIDTH_STEP: u32 = 200;
pub const WIDTH_DEFAULT: u32 = 2000;
const WIDTH_MIN: u32 = 400;

/// 塗りの候補（名前・`RRGGBB`。`None` は塗りなし）。
pub const FILLS: [(&str, Option<&str>); 6] = [
    ("塗りなし", None),
    ("薄い灰", Some("D9D9D9")),
    ("薄い黄", Some("FFF2CC")),
    ("薄い青", Some("DDEBF7")),
    ("薄い緑", Some("E2EFDA")),
    ("薄い赤", Some("F8D7DA")),
];

/// 罫線の候補（名前・太さ 1/8 pt）。0 は罫線なし。
pub const BORDERS: [(&str, u32); 3] = [("罫線なし", 0), ("細い罫線", 4), ("太い罫線", 12)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableCmd {
    RowAbove,
    RowBelow,
    DeleteRow,
    ColLeft,
    ColRight,
    DeleteCol,
    DeleteTable,
    /// 右のセルと結合。
    MergeRight,
    /// 下のセルと結合。
    MergeDown,
    Unmerge,
    /// `FILLS` の番号。
    Fill(usize),
    /// `BORDERS` の番号。
    Border(usize),
    /// 選んだ列の幅を広げる（正）・狭める（負）。
    Widen(i32),
}

/// 右パネルとコマンド検索に並べる操作（名前・操作）。
pub const ITEMS: [(&str, TableCmd); 20] = [
    ("表: 上に行を追加", TableCmd::RowAbove),
    ("表: 下に行を追加", TableCmd::RowBelow),
    ("表: 行を削除", TableCmd::DeleteRow),
    ("表: 左に列を追加", TableCmd::ColLeft),
    ("表: 右に列を追加", TableCmd::ColRight),
    ("表: 列を削除", TableCmd::DeleteCol),
    ("表: 表を削除", TableCmd::DeleteTable),
    ("表: 右のセルと結合", TableCmd::MergeRight),
    ("表: 下のセルと結合", TableCmd::MergeDown),
    ("表: 結合を解除", TableCmd::Unmerge),
    ("表: 列幅を広げる", TableCmd::Widen(1)),
    ("表: 列幅を狭める", TableCmd::Widen(-1)),
    ("表: 塗りなし", TableCmd::Fill(0)),
    ("表: 塗り 薄い灰", TableCmd::Fill(1)),
    ("表: 塗り 薄い黄", TableCmd::Fill(2)),
    ("表: 塗り 薄い青", TableCmd::Fill(3)),
    ("表: 塗り 薄い緑", TableCmd::Fill(4)),
    ("表: 塗り 薄い赤", TableCmd::Fill(5)),
    ("表: 罫線なし", TableCmd::Border(0)),
    ("表: 罫線を引く", TableCmd::Border(1)),
];

/// `from`〜`to` の本文のブロックにかかる最初の表。
pub fn table_block(doc: &Document, from: usize, to: usize) -> Option<usize> {
    (from..=to).find(|&b| matches!(doc.body.get(b), Some(Block::Table(_))))
}

/// セルの塗りの色（`RRGGBB`）。
pub fn fill_at(doc: &Document, block: usize, sel: TableSel) -> Option<&str> {
    let fills = &table(doc, block)?.layout.fills;
    let f = fills.iter().find(|f| (f.0, f.1) == (sel.row, sel.col))?;
    Some(&f.2)
}

/// 表の (行数, 列数)。
pub fn dims(doc: &Document, block: usize) -> Option<(usize, usize)> {
    let Some(Block::Table(t)) = doc.body.get(block) else {
        return None;
    };
    let cols = t.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
    Some((t.rows.len(), cols))
}

fn table(doc: &Document, block: usize) -> Option<&Table> {
    match doc.body.get(block) {
        Some(Block::Table(t)) => Some(t),
        _ => None,
    }
}

/// 実在して見えているセルに寄せる（行ごとにセル数が違ってもよい）。
pub fn clamp(doc: &Document, block: usize, sel: TableSel) -> TableSel {
    let Some(t) = table(doc, block) else {
        return TableSel::default();
    };
    let row = sel.row.min(t.rows.len().saturating_sub(1));
    let cells = t.rows.get(row).map_or(0, |r| r.cells.len());
    let col = sel.col.min(cells.saturating_sub(1));
    let (row, col) = t.merge_head(row, col);
    TableSel { row, col }
}

pub fn step(doc: &Document, block: usize, sel: TableSel, d: Dir) -> TableSel {
    let Some(t) = table(doc, block) else {
        return sel;
    };
    let from = clamp(doc, block, sel);
    let mut at = from;
    // 結合したセルの続き（同じセル）は越える。
    loop {
        let to = match d {
            Dir::Up => at.row.checked_sub(1).map(|row| TableSel { row, ..at }),
            Dir::Down => (at.row + 1 < t.rows.len()).then_some(TableSel {
                row: at.row + 1,
                ..at
            }),
            Dir::Left => at.col.checked_sub(1).map(|col| TableSel { col, ..at }),
            Dir::Right => t
                .rows
                .get(at.row)
                .is_some_and(|r| at.col + 1 < r.cells.len())
                .then_some(TableSel {
                    col: at.col + 1,
                    ..at
                }),
        };
        let Some(to) = to else { return from };
        let shown = clamp(doc, block, to);
        if shown != from {
            return shown;
        }
        at = to;
    }
}

/// Tab（`back` は Shift+Tab）。読む順で次の見えているセル。端では動かない。
pub fn tab(doc: &Document, block: usize, sel: TableSel, back: bool) -> TableSel {
    let Some(t) = table(doc, block) else {
        return sel;
    };
    let from = clamp(doc, block, sel);
    let cells: Vec<TableSel> = t
        .rows
        .iter()
        .enumerate()
        .flat_map(|(row, r)| (0..r.cells.len()).map(move |col| TableSel { row, col }))
        .filter(|s| t.merge_head(s.row, s.col) == (s.row, s.col))
        .collect();
    let at = cells.iter().position(|&s| s == from);
    let to = at.and_then(|i| if back { i.checked_sub(1) } else { Some(i + 1) });
    to.and_then(|i| cells.get(i).copied()).unwrap_or(from)
}

/// 本文の `at` に空の表を入れる（新しい表のブロック番号を返す）。文書の最後なら、後ろに文字を打てるように
/// 空の段落も足す。1歩で元に戻る。
pub fn insert_at(ed: &mut Editor, at: usize, rows: usize, cols: usize) -> Result<usize, EditError> {
    insert_filled(ed, at, rows, cols, &[])
}

/// Sheets などから写したタブ区切りの文字を表のマス目に分ける。表と見なすのは、2行以上で
/// どの行にも同じ数（1つ以上）のタブがあるときだけ。
pub fn tab_grid(text: &str) -> Option<Vec<Vec<&str>>> {
    let grid: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
    let cols = grid.first()?.len();
    (grid.len() >= 2 && cols >= 2 && grid.iter().all(|r| r.len() == cols)).then_some(grid)
}

/// `insert_at` で、セルに `cells` の文字を入れて足す（元に戻すのは1回）。
pub fn insert_filled(
    ed: &mut Editor,
    at: usize,
    rows: usize,
    cols: usize,
    cells: &[Vec<&str>],
) -> Result<usize, EditError> {
    let mut made = Editor::new(Document::default());
    made.insert_table(0, rows, cols)?;
    for (r, row) in cells.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            made.set_cell_text(0, r, c, text)?;
        }
    }
    let mut with = made.into_document().body;
    // 読み込んだ文書では、最後の段落の後ろに節の設定（`Block::Other`）がある。
    let rest = ed.document().body.get(at..).unwrap_or_default();
    if rest.iter().all(|b| matches!(b, Block::Other(_))) {
        with.push(Block::Paragraph(Paragraph::default()));
    }
    ed.apply(Edit::Replace {
        at,
        remove: 0,
        with,
    })?;
    Ok(at)
}

/// Sheets でコピーした表を、見た目ごと `at` に足す（元に戻すのは1回）。
/// 罫線は表全体で1種類なので、どこかに罫線があれば既定の線、どこにも無ければ線なしにする。
pub fn insert_copied(ed: &mut Editor, at: usize, t: &ClipTable) -> Result<usize, EditError> {
    // 本文の幅（twip）。これより広い表は縮める。
    // shortcut: A4・余白 25mm とみなす。横向きや段組みで合わせたくなったら節の幅を読む
    const BODY: f32 = 9000.0;
    let total: f32 = t.widths.iter().sum::<f32>() * 20.0;
    let scale = 20.0 * (BODY / total.max(1.0)).min(1.0);
    let lined = t
        .rows
        .iter()
        .flatten()
        .any(|c| c.borders.iter().any(Option::is_some));
    let mut layout = TableLayout {
        col_widths: t
            .widths
            .iter()
            .map(|w| Some((w * scale).round() as u32))
            .collect(),
        border: (!lined).then(|| Border {
            width: 0,
            color: "000000".into(),
        }),
        ..TableLayout::default()
    };
    let mut rows = Vec::new();
    for (r, row) in t.rows.iter().enumerate() {
        let mut cells = Vec::new();
        for (c, cell) in row.iter().enumerate() {
            if let Some(fill) = cell.fill {
                layout.fills.push((r, c, format!("{fill:06X}")));
            }
            let (col_span, row_span) = (cell.span.0 as usize, cell.span.1 as usize);
            if col_span > 1 || row_span > 1 {
                layout.merges.push(CellMerge {
                    row: r,
                    col: c,
                    row_span,
                    col_span,
                });
            }
            let lines: Vec<Block> = cell
                .text
                .split('\n')
                .map(|line| {
                    let run = Run {
                        text: line.chars().filter(|c| !c.is_control()).collect(),
                        bold: cell.bold,
                        italic: cell.italic,
                        underline: cell.underline,
                        size: Some((cell.size * 2.0).round() as u32),
                        color: cell.color.map(|c| format!("{c:06X}")),
                        ..Run::default()
                    };
                    Block::Paragraph(Paragraph {
                        runs: vec![run].into(),
                        props: ParaProps {
                            align: match cell.align {
                                ClipAlign::Center => Some(Align::Center),
                                ClipAlign::Right => Some(Align::Right),
                                _ => None,
                            },
                            ..ParaProps::default()
                        },
                        ..Paragraph::default()
                    })
                })
                .collect();
            cells.push(lines);
        }
        rows.push(TableRow {
            cells,
            ..TableRow::default()
        });
    }
    let mut with = vec![Block::Table(Table {
        rows,
        layout,
        ..Table::default()
    })];
    let rest = ed.document().body.get(at..).unwrap_or_default();
    if rest.iter().all(|b| matches!(b, Block::Other(_))) {
        with.push(Block::Paragraph(Paragraph::default()));
    }
    ed.apply(Edit::Replace {
        at,
        remove: 0,
        with,
    })?;
    Ok(at)
}

/// 表の操作を1つ行う。セルの中から行ったら、キャレットは操作後のセルへ移す。
pub fn run(t: &mut TextInput, block: usize, sel: TableSel, cmd: TableCmd) {
    let mut next = None;
    let inside = t.cell().is_some();
    let picked: Vec<_> = t.picked_cells().iter().map(|c| (c.row, c.cell)).collect();
    let ok = t.edit_document(|e| {
        next = Some(match picked.is_empty() {
            true => apply(e, block, sel, cmd)?,
            false => apply_picked(e, block, &picked, cmd)?,
        });
        Ok(())
    });
    if let Some(to) = next.filter(|&to| ok && inside && to != sel) {
        t.enter_cell(block, to, false);
    }
}

/// 複数のセル `(行, セル)` への表の操作（まとめて1回で戻る）。塗り・結合・行と列の削除は全部に、
/// ほかは先頭のセルに行う。
fn apply_picked(
    ed: &mut Editor,
    block: usize,
    cells: &[(usize, usize)],
    cmd: TableCmd,
) -> Result<TableSel, EditError> {
    let mut rows: Vec<usize> = cells.iter().map(|c| c.0).collect();
    let mut cols: Vec<usize> = cells.iter().map(|c| c.1).collect();
    rows.sort_unstable();
    rows.dedup();
    cols.sort_unstable();
    cols.dedup();
    let (Some(&row), Some(&col)) = (rows.first(), cols.first()) else {
        return Err(EditError::OutOfRange);
    };
    let first = TableSel { row, col };
    ed.begin_group();
    let done = match cmd {
        TableCmd::Fill(_) => cells
            .iter()
            .try_for_each(|&(row, col)| apply(ed, block, TableSel { row, col }, cmd).map(drop)),
        TableCmd::DeleteRow => rows.iter().rev().try_for_each(|&r| ed.delete_row(block, r)),
        TableCmd::DeleteCol => cols.iter().rev().try_for_each(|&c| ed.delete_col(block, c)),
        TableCmd::MergeRight | TableCmd::MergeDown => {
            let last = |v: &[usize], from: usize| v.last().map_or(1, |&l| l - from + 1);
            ed.merge_cells(block, row, col, last(&rows, row), last(&cols, col))
        }
        _ => apply(ed, block, first, cmd).map(drop),
    };
    ed.end_group();
    done?;
    Ok(clamp(ed.document(), block, first))
}

/// 表の操作を1つ行い、操作後に選ぶセルを返す。
pub fn apply(
    ed: &mut Editor,
    block: usize,
    sel: TableSel,
    cmd: TableCmd,
) -> Result<TableSel, EditError> {
    let TableSel { row, col } = clamp(ed.document(), block, sel);
    match cmd {
        TableCmd::RowAbove => ed.insert_row(block, row)?,
        TableCmd::RowBelow => {
            ed.insert_row(block, row + 1)?;
            return Ok(TableSel { row: row + 1, col });
        }
        TableCmd::DeleteRow => ed.delete_row(block, row)?,
        TableCmd::ColLeft => ed.insert_col(block, col)?,
        TableCmd::ColRight => {
            ed.insert_col(block, col + 1)?;
            return Ok(TableSel { row, col: col + 1 });
        }
        TableCmd::DeleteCol => ed.delete_col(block, col)?,
        TableCmd::DeleteTable => {
            // 段落が1つも残らないと打てなくなるので、空の段落に置き換える。
            let body = &ed.document().body;
            let bare = !body.iter().any(|b| matches!(b, Block::Paragraph(_)));
            let with = bare.then(|| Block::Paragraph(Default::default()));
            ed.apply(Edit::Replace {
                at: block,
                remove: 1,
                with: with.into_iter().collect(),
            })?;
            return Ok(sel);
        }
        TableCmd::MergeRight => ed.merge_cells(block, row, col, 1, 2)?,
        TableCmd::MergeDown => ed.merge_cells(block, row, col, 2, 1)?,
        TableCmd::Unmerge => ed.unmerge_cells(block, row, col)?,
        TableCmd::Fill(i) => {
            let (_, c) = *FILLS.get(i).ok_or(EditError::OutOfRange)?;
            ed.set_cell_fill(block, row, col, c)?;
        }
        TableCmd::Border(i) => {
            let (_, w) = *BORDERS.get(i).ok_or(EditError::OutOfRange)?;
            // 0 も渡す。`None` は「指定なし」で、既定の線が残る。
            let b = Border {
                width: w,
                color: "000000".to_string(),
            };
            ed.set_table_border(block, Some(b))?;
        }
        TableCmd::Widen(dir) => {
            let now = match ed.document().body.get(block) {
                Some(Block::Table(t)) => t.layout.col_widths.get(col).copied().flatten(),
                _ => None,
            }
            .unwrap_or(WIDTH_DEFAULT);
            let delta = WIDTH_STEP.saturating_mul(dir.unsigned_abs());
            let w = if dir >= 0 {
                now.saturating_add(delta)
            } else {
                now.saturating_sub(delta).max(WIDTH_MIN)
            };
            ed.set_col_width(block, col, w)?;
        }
    }
    Ok(clamp(ed.document(), block, TableSel { row, col }))
}

#[cfg(test)]
#[allow(clippy::module_inception)]
mod table_ui {
    use super::*;

    fn ed() -> Editor {
        let mut e = Editor::new(Document::new_blank());
        insert_at(&mut e, 1, 2, 2).unwrap();
        e
    }

    #[test]
    fn rows_and_cols_follow_the_selected_cell() {
        let mut e = ed();
        let s = apply(&mut e, 1, TableSel { row: 0, col: 0 }, TableCmd::RowBelow).unwrap();
        assert_eq!((s.row, dims(e.document(), 1)), (1, Some((3, 2))));
        let s = apply(&mut e, 1, s, TableCmd::ColRight).unwrap();
        assert_eq!((s.col, dims(e.document(), 1)), (1, Some((3, 3))));
        let s = apply(&mut e, 1, s, TableCmd::DeleteCol).unwrap();
        assert_eq!(dims(e.document(), 1), Some((3, 2)));
        // 消した後も表の外に出ない。
        assert!(s.col < 2);
    }

    #[test]
    fn last_row_cannot_be_deleted_and_error_is_returned() {
        let mut e = Editor::new(Document::new_blank());
        insert_at(&mut e, 1, 1, 1).unwrap();
        assert!(apply(&mut e, 1, TableSel::default(), TableCmd::DeleteRow).is_err());
        assert!(apply(&mut e, 0, TableSel::default(), TableCmd::RowAbove).is_err());
    }

    #[test]
    fn a_table_can_be_deleted_and_undone() {
        let mut e = ed();
        let before = e.document().body.clone();
        apply(&mut e, 1, TableSel::default(), TableCmd::DeleteTable).unwrap();
        assert_eq!(e.document().body.len(), before.len() - 1);
        assert!(e.undo());
        assert_eq!(e.document().body, before);
    }

    #[test]
    fn merge_fill_border_width_and_undo() {
        let mut e = ed();
        let z = TableSel::default();
        apply(&mut e, 1, z, TableCmd::MergeRight).unwrap();
        // 重なる結合は断る。
        assert!(apply(&mut e, 1, z, TableCmd::MergeDown).is_err());
        apply(&mut e, 1, z, TableCmd::Unmerge).unwrap();
        apply(&mut e, 1, z, TableCmd::Fill(1)).unwrap();
        apply(&mut e, 1, z, TableCmd::Border(2)).unwrap();
        apply(&mut e, 1, z, TableCmd::Widen(2)).unwrap();
        apply(&mut e, 1, z, TableCmd::Widen(-100)).unwrap();
        let Some(Block::Table(t)) = e.document().body.get(1) else {
            panic!()
        };
        assert_eq!(t.layout.fills, [(0, 0, "D9D9D9".to_string())]);
        assert_eq!(fill_at(e.document(), 1, z), Some("D9D9D9"));
        assert_eq!(fill_at(e.document(), 1, TableSel { row: 1, col: 0 }), None);
        assert_eq!(t.layout.border.as_ref().map(|b| b.width), Some(12));
        assert_eq!(t.layout.col_widths[0], Some(WIDTH_MIN));
        assert!(e.undo());
        assert!(apply(&mut e, 1, z, TableCmd::Fill(9)).is_err());
    }

    #[test]
    fn arrows_and_tab_skip_hidden_and_missing_cells() {
        let mut e = Editor::new(Document::new_blank());
        insert_at(&mut e, 1, 3, 3).unwrap();
        e.merge_cells(1, 0, 0, 2, 2).unwrap();
        let at = |row, col| TableSel { row, col };
        let d = e.document();
        assert_eq!(step(d, 1, at(0, 0), Dir::Right), at(0, 2));
        assert_eq!(step(d, 1, at(0, 0), Dir::Down), at(2, 0));
        assert_eq!(clamp(d, 1, at(1, 1)), at(0, 0));
        assert_eq!(tab(d, 1, at(0, 2), false), at(1, 2));
        assert_eq!(tab(d, 1, at(1, 2), false), at(2, 0));
        assert_eq!(tab(d, 1, at(0, 2), true), at(0, 0));
        assert_eq!(tab(d, 1, at(2, 2), false), at(2, 2));
        // 行ごとにセル数が違う表（読み込んだ結合）。
        let mut d = d.clone();
        if let Some(Block::Table(t)) = d.body.get_mut(1) {
            t.layout.merges.clear();
            t.rows[1].cells.truncate(1);
        }
        assert_eq!(step(&d, 1, at(0, 2), Dir::Down), at(1, 0));
        assert_eq!(tab(&d, 1, at(1, 0), false), at(2, 0));
    }

    #[test]
    fn selection_moves_inside_the_table() {
        let e = ed();
        let d = e.document();
        let s = step(d, 1, TableSel::default(), Dir::Up);
        assert_eq!(s, TableSel::default());
        let s = step(d, 1, TableSel { row: 1, col: 1 }, Dir::Right);
        assert_eq!(s, TableSel { row: 1, col: 1 });
        assert_eq!(table_block(d, 0, 1), Some(1));
        assert_eq!(table_block(d, 0, 0), None);
    }
}
