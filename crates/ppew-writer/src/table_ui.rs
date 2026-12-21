//! 表の画面の決まり（WR-M3-5b、SPEC:101・117）。GPUI なし。
//! 操作そのものは `ppew_wml` の `table_edit`（`Editor`）を呼ぶだけ。
//! shortcut: 表のセルは描画側から当たりを引けないので、セルは右パネルの矢印で選ぶ（クリック選択は WR-M5 以降）。

use ppew_wml::edit::{EditError, Editor};
use ppew_wml::model::{Block, Border, Document};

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
pub const FILLS: [(&str, Option<&str>); 4] = [
    ("塗りなし", None),
    ("薄い灰", Some("D9D9D9")),
    ("薄い黄", Some("FFF2CC")),
    ("薄い青", Some("DDEBF7")),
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
pub const ITEMS: [(&str, TableCmd); 15] = [
    ("表: 上に行を追加", TableCmd::RowAbove),
    ("表: 下に行を追加", TableCmd::RowBelow),
    ("表: 行を削除", TableCmd::DeleteRow),
    ("表: 左に列を追加", TableCmd::ColLeft),
    ("表: 右に列を追加", TableCmd::ColRight),
    ("表: 列を削除", TableCmd::DeleteCol),
    ("表: 右のセルと結合", TableCmd::MergeRight),
    ("表: 下のセルと結合", TableCmd::MergeDown),
    ("表: 結合を解除", TableCmd::Unmerge),
    ("表: 列幅を広げる", TableCmd::Widen(1)),
    ("表: 列幅を狭める", TableCmd::Widen(-1)),
    ("表: 塗りなし", TableCmd::Fill(0)),
    ("表: セルを灰色にする", TableCmd::Fill(1)),
    ("表: 罫線なし", TableCmd::Border(0)),
    ("表: 罫線を引く", TableCmd::Border(1)),
];

/// `from`〜`to` の本文のブロックにかかる最初の表。
pub fn table_block(doc: &Document, from: usize, to: usize) -> Option<usize> {
    (from..=to).find(|&b| matches!(doc.body.get(b), Some(Block::Table(_))))
}

/// 表の (行数, 列数)。
pub fn dims(doc: &Document, block: usize) -> Option<(usize, usize)> {
    let Some(Block::Table(t)) = doc.body.get(block) else {
        return None;
    };
    let cols = t.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
    Some((t.rows.len(), cols))
}

/// 表の外にはみ出さないように寄せる。
pub fn clamp(doc: &Document, block: usize, sel: TableSel) -> TableSel {
    let (r, c) = dims(doc, block).unwrap_or((1, 1));
    TableSel {
        row: sel.row.min(r.saturating_sub(1)),
        col: sel.col.min(c.saturating_sub(1)),
    }
}

pub fn step(doc: &Document, block: usize, sel: TableSel, d: Dir) -> TableSel {
    let s = match d {
        Dir::Up => TableSel {
            row: sel.row.saturating_sub(1),
            ..sel
        },
        Dir::Down => TableSel {
            row: sel.row + 1,
            ..sel
        },
        Dir::Left => TableSel {
            col: sel.col.saturating_sub(1),
            ..sel
        },
        Dir::Right => TableSel {
            col: sel.col + 1,
            ..sel
        },
    };
    clamp(doc, block, s)
}

/// セルの文字（先頭の段落の文字を連ねたもの）。
pub fn cell_text(doc: &Document, block: usize, sel: TableSel) -> String {
    let Some(Block::Table(t)) = doc.body.get(block) else {
        return String::new();
    };
    t.rows
        .get(sel.row)
        .and_then(|r| r.cells.get(sel.col))
        .map(|c| {
            c.iter()
                .filter_map(|b| match b {
                    Block::Paragraph(p) => Some(p.runs.iter().map(|r| r.text.as_str()).collect()),
                    _ => None,
                })
                .collect::<Vec<String>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// 本文の `at` に空の表を入れる（新しい表のブロック番号を返す）。
pub fn insert_at(ed: &mut Editor, at: usize, rows: usize, cols: usize) -> Result<usize, EditError> {
    ed.insert_table(at, rows, cols)?;
    Ok(at)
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
        TableCmd::MergeRight => ed.merge_cells(block, row, col, 1, 2)?,
        TableCmd::MergeDown => ed.merge_cells(block, row, col, 2, 1)?,
        TableCmd::Unmerge => ed.unmerge_cells(block, row, col)?,
        TableCmd::Fill(i) => {
            let (_, c) = *FILLS.get(i).ok_or(EditError::OutOfRange)?;
            ed.set_cell_fill(block, row, col, c)?;
        }
        TableCmd::Border(i) => {
            let (_, w) = *BORDERS.get(i).ok_or(EditError::OutOfRange)?;
            let b = (w > 0).then(|| Border {
                width: w,
                color: "000000".to_string(),
            });
            ed.set_table_border(block, b)?;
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
        assert_eq!(t.layout.border.as_ref().map(|b| b.width), Some(12));
        assert_eq!(t.layout.col_widths[0], Some(WIDTH_MIN));
        assert!(e.undo());
        assert!(apply(&mut e, 1, z, TableCmd::Fill(9)).is_err());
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
        assert_eq!(cell_text(d, 1, TableSel::default()), "");
    }
}
