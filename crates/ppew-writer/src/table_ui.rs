//! 表の画面の決まり（WR-M3-5b、SPEC:101・117）。GPUI なし。
//! 操作そのものは `ppew_wml` の `table_edit`（`Editor`）を呼ぶだけ。
//! セルは紙の上のクリックか、矢印・Tab で選ぶ。文字は `set_text` で段落の中だけを変え、セルの設定
//! （`tcPr`）と段落・文字の書式は残す。中身が失われるセルは開かない（`editable`）。
//! shortcut: セルの中にキャレットは無い（セル内の編集は UI-2i）。

use ppew_wml::edit::{Edit, EditError, Editor};
use ppew_wml::model::{Block, Border, Document, Paragraph, Run, Table};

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

fn table(doc: &Document, block: usize) -> Option<&Table> {
    match doc.body.get(block) {
        Some(Block::Table(t)) => Some(t),
        _ => None,
    }
}

/// 結合で隠れるセルは、結合の左上にする。
fn origin(t: &Table, sel: TableSel) -> TableSel {
    t.layout
        .merges
        .iter()
        .find(|m| {
            (m.row..m.row + m.row_span).contains(&sel.row)
                && (m.col..m.col + m.col_span).contains(&sel.col)
        })
        .map_or(sel, |m| TableSel {
            row: m.row,
            col: m.col,
        })
}

/// 実在して見えているセルに寄せる（行ごとにセル数が違ってもよい）。
pub fn clamp(doc: &Document, block: usize, sel: TableSel) -> TableSel {
    let Some(t) = table(doc, block) else {
        return TableSel::default();
    };
    let row = sel.row.min(t.rows.len().saturating_sub(1));
    let cells = t.rows.get(row).map_or(0, |r| r.cells.len());
    let col = sel.col.min(cells.saturating_sub(1));
    origin(t, TableSel { row, col })
}

pub fn step(doc: &Document, block: usize, sel: TableSel, d: Dir) -> TableSel {
    let Some(t) = table(doc, block) else {
        return sel;
    };
    let from = clamp(doc, block, sel);
    // 右と下は、結合したセルの幅・高さを越える。
    let (rs, cs) = t
        .layout
        .merges
        .iter()
        .find(|m| (m.row, m.col) == (from.row, from.col))
        .map_or((1, 1), |m| (m.row_span, m.col_span));
    let TableSel { row, col } = from;
    let to = match d {
        Dir::Up => row.checked_sub(1).map(|row| TableSel { row, col }),
        Dir::Down => (row + rs < t.rows.len()).then_some(TableSel { row: row + rs, col }),
        Dir::Left => col.checked_sub(1).map(|col| TableSel { row, col }),
        Dir::Right => t
            .rows
            .get(row)
            .is_some_and(|r| col + cs < r.cells.len())
            .then_some(TableSel { row, col: col + cs }),
    };
    to.map_or(from, |s| clamp(doc, block, s))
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
        .filter(|&s| origin(t, s) == s)
        .collect();
    let at = cells.iter().position(|&s| s == from);
    let to = at.and_then(|i| if back { i.checked_sub(1) } else { Some(i + 1) });
    to.and_then(|i| cells.get(i).copied()).unwrap_or(from)
}

/// 1行の欄で変えても中身が失われないセルか。段落が1つまでで、文字の書式がそろい、画像・フィールド・
/// 注・変更履歴が無いもの。`Block::Other`（`tcPr` など）は `set_text` が残すので数えない。
pub fn editable(doc: &Document, block: usize, sel: TableSel) -> bool {
    let cell = table(doc, block)
        .and_then(|t| t.rows.get(sel.row))
        .and_then(|r| r.cells.get(sel.col));
    let Some(cell) = cell else {
        return false;
    };
    let mut blocks = cell.iter().filter(|b| !matches!(b, Block::Other(_)));
    let p = match (blocks.next(), blocks.next()) {
        (None, _) => return true,
        (Some(Block::Paragraph(p)), None) => p,
        _ => return false,
    };
    let format = |r: &Run| Run {
        text: String::new(),
        source: Default::default(),
        ..r.clone()
    };
    let first = p.runs.first().map(format).unwrap_or_default();
    first.note_ref.is_none()
        && first.new_image.is_none()
        && first.new_field.is_none()
        && first.md_link.is_none()
        && p.fields.is_empty()
        && p.images.is_empty()
        && p.revisions.is_empty()
        && p.runs
            .iter()
            .all(|r| format(r) == first && !r.text.chars().any(char::is_control))
}

/// セルの文字を `text` にする。`Editor::set_cell_text` はセルを丸ごと作り直して `tcPr` と書式を落とすので、
/// 段落の中の文字だけを差し替えた表を1回の操作で入れる。
pub fn set_text(ed: &mut Editor, block: usize, sel: TableSel, text: &str) -> Result<(), EditError> {
    if !editable(ed.document(), block, sel) {
        return Err(EditError::OutOfRange);
    }
    let mut t = table(ed.document(), block)
        .ok_or(EditError::NotTable)?
        .clone();
    let cell = t
        .rows
        .get_mut(sel.row)
        .and_then(|r| r.cells.get_mut(sel.col))
        .ok_or(EditError::OutOfRange)?;
    if !cell.iter().any(|b| matches!(b, Block::Paragraph(_))) {
        cell.push(Block::Paragraph(Paragraph::default()));
    }
    for b in cell {
        if let Block::Paragraph(p) = b {
            let mut run = p.runs.first().cloned().unwrap_or_default();
            run.text = text.to_string();
            p.runs = if text.is_empty() { vec![] } else { vec![run] };
        }
    }
    ed.apply(Edit::Replace {
        at: block,
        remove: 1,
        with: vec![Block::Table(t)],
    })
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
    fn set_text_keeps_cell_settings_and_formatting() {
        let z = TableSel::default();
        let run = |text: &str, bold| Run {
            text: text.into(),
            bold,
            ..Default::default()
        };
        let doc_with = |cell: Vec<Block>| {
            let mut d = ed().document().clone();
            if let Some(Block::Table(t)) = d.body.get_mut(1) {
                t.rows[0].cells[0] = cell;
            }
            d
        };
        let para = |runs| {
            Block::Paragraph(Paragraph {
                runs,
                ..Default::default()
            })
        };
        let other = Block::Other(Default::default());
        let cell = vec![other.clone(), para(vec![run("a", true), run("b", true)])];
        let mut e = Editor::new(doc_with(cell.clone()));
        set_text(&mut e, 1, z, "c").unwrap();
        let now = |e: &Editor| table(e.document(), 1).unwrap().rows[0].cells[0].clone();
        assert_eq!(now(&e), [other.clone(), para(vec![run("c", true)])]);
        assert!(e.undo());
        assert_eq!(now(&e), cell);
        for lossy in [
            vec![para(vec![run("a", true), run("b", false)])],
            vec![para(vec![]), para(vec![])],
            vec![para(vec![run("a\tb", false)])],
        ] {
            let d = doc_with(lossy);
            assert!(!editable(&d, 1, z));
            assert!(set_text(&mut Editor::new(d), 1, z, "c").is_err());
        }
        assert!(editable(&doc_with(vec![other]), 1, z));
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
