//! SH-M3-5a（PLAN sheets M3-T04、AC-012）: 行・列の挿入と削除、数式の参照の追従、元に戻す・やり直す。
use ppew_sml::*;

const LAST_ROW: i32 = 1_048_576;
const LAST_COL: i32 = 16_384;

fn read(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).unwrap()
}

fn open(name: &str) -> (Vec<u8>, Workbook) {
    let b = read(name);
    let wb = open_xlsx_bytes(&b).unwrap();
    (b, wb)
}

fn ins_rows(sheet: u32, at: i32, count: i32) -> Edit {
    Edit::InsertRows { sheet, at, count }
}
fn del_rows(sheet: u32, at: i32, count: i32) -> Edit {
    Edit::DeleteRows { sheet, at, count }
}
fn ins_cols(sheet: u32, at: i32, count: i32) -> Edit {
    Edit::InsertColumns { sheet, at, count }
}
fn del_cols(sheet: u32, at: i32, count: i32) -> Edit {
    Edit::DeleteColumns { sheet, at, count }
}

/// 表の見える状態（全シートの 8x8 の入力・表示・書式、結合、列幅、行の高さ）。
fn state(wb: &Workbook) -> Vec<String> {
    let mut out = Vec::new();
    for sh in 0..wb.sheet_names().len() as u32 {
        for r in 1..=8 {
            for c in 1..=8 {
                out.push(format!(
                    "{sh}:{r}:{c} {:?} {:?} {:?}",
                    wb.cell_input(sh, r, c),
                    wb.cell_text(sh, r, c),
                    wb.cell_style(sh, r as u32 - 1, c as u32 - 1)
                ));
            }
        }
        out.push(format!("merges {:?}", wb.merges(sh)));
        out.push(format!("widths {:?}", wb.col_widths(sh)));
        out.push(format!("heights {:?}", wb.row_heights(sh)));
    }
    out
}

/// preserve_parts.xlsx（Data: A1=10・A2=A1*2、Other: A1=7）に参照を足したもの。
fn refs_book() -> (Vec<u8>, Workbook) {
    let (b, mut wb) = open("preserve_parts.xlsx");
    for r in 3..=5 {
        wb.set_input(0, r, 1, &r.to_string()).unwrap();
    }
    wb.set_input(0, 6, 1, "=SUM(A1:A5)").unwrap();
    wb.set_input(1, 2, 1, "=Data!A2").unwrap();
    wb.set_input(1, 3, 1, "=Data!$A$1+Data!A5").unwrap();
    wb.set_input(1, 4, 1, "=SUM(Data!A2:A4)").unwrap();
    (b, wb)
}

#[test]
fn structure_edit_insert_rows_follows_references() {
    let mut wb = refs_book().1;
    let a = wb.apply(ins_rows(0, 2, 2)).unwrap();
    assert_eq!(a.structure, Some(0));
    assert!(a.cells.is_empty());
    // 同じシート
    assert_eq!(wb.cell_input(0, 4, 1), "=A1*2");
    assert_eq!(wb.cell_input(0, 8, 1), "=SUM(A1:A7)");
    assert_eq!(wb.value(0, 8, 1), Value::Number(42.0));
    assert_eq!(wb.cell_input(0, 2, 1), "");
    // 別のシートから（絶対参照の行より上には入れていないので $A$1 はそのまま）
    assert_eq!(wb.cell_input(1, 2, 1), "=Data!A4");
    assert_eq!(wb.cell_input(1, 3, 1), "=Data!$A$1+Data!A7");
    assert_eq!(wb.cell_input(1, 4, 1), "=SUM(Data!A4:A6)");
    assert_eq!(wb.value(1, 2, 1), Value::Number(20.0));
    // 別のシートの行は動かない
    assert_eq!(wb.cell_input(1, 1, 1), "7");
}

#[test]
fn structure_edit_insert_above_absolute_reference_moves_it() {
    let mut wb = refs_book().1;
    wb.apply(ins_rows(0, 1, 1)).unwrap();
    assert_eq!(wb.cell_input(1, 3, 1), "=Data!$A$2+Data!A6");
    assert_eq!(wb.value(1, 3, 1), Value::Number(15.0));
}

#[test]
fn structure_edit_insert_at_range_edges() {
    // 範囲の最後の行に挿入すると広がる
    let mut wb = refs_book().1;
    wb.apply(ins_rows(0, 5, 1)).unwrap();
    assert_eq!(wb.cell_input(0, 7, 1), "=SUM(A1:A6)");
    // 範囲のすぐ下に挿入しても変わらない
    let mut wb = refs_book().1;
    wb.apply(ins_rows(0, 6, 1)).unwrap();
    assert_eq!(wb.cell_input(0, 7, 1), "=SUM(A1:A5)");
    // 範囲の最初の行に挿入すると範囲ごと下へずれる
    let mut wb = refs_book().1;
    wb.apply(ins_rows(1, 1, 1)).unwrap();
    wb.apply(ins_rows(0, 1, 1)).unwrap();
    assert_eq!(wb.cell_input(0, 7, 1), "=SUM(A2:A6)");
}

#[test]
fn structure_edit_delete_rows_shrinks_and_gives_ref_error() {
    // 一部を消すと縮む。消えた1セルを指す参照は #REF!
    let mut wb = refs_book().1;
    wb.apply(del_rows(0, 2, 2)).unwrap();
    assert_eq!(wb.cell_input(0, 4, 1), "=SUM(A1:A3)");
    assert_eq!(wb.value(0, 4, 1), Value::Number(19.0));
    assert_eq!(wb.cell_input(1, 2, 1), "=#REF!");
    assert_eq!(wb.cell_text(1, 2, 1), "#REF!");
    assert_eq!(wb.cell_input(1, 3, 1), "=Data!$A$1+Data!A3");
    assert_eq!(wb.cell_input(1, 4, 1), "=SUM(Data!A2:A2)");
    // 範囲を全部消すと #REF!
    let mut wb = refs_book().1;
    wb.apply(del_rows(0, 2, 3)).unwrap();
    assert_eq!(wb.cell_text(1, 4, 1), "#REF!");
    assert_eq!(wb.cell_input(0, 3, 1), "=SUM(A1:A2)");
}

#[test]
fn structure_edit_columns_follow_references() {
    let mut wb = open("preserve_parts.xlsx").1;
    for c in 1..=4 {
        wb.set_input(0, 1, c, &c.to_string()).unwrap();
    }
    wb.set_input(0, 2, 5, "=SUM(A1:D1)").unwrap();
    wb.set_input(0, 3, 5, "=C1").unwrap();
    wb.set_input(1, 5, 1, "=Data!D1*10").unwrap();
    wb.apply(ins_cols(0, 2, 1)).unwrap();
    assert_eq!(wb.cell_input(0, 2, 6), "=SUM(A1:E1)");
    assert_eq!(wb.cell_input(0, 3, 6), "=D1");
    assert_eq!(wb.cell_input(1, 5, 1), "=Data!E1*10");
    assert_eq!(wb.cell_input(0, 1, 2), "");
    wb.apply(del_cols(0, 4, 1)).unwrap();
    assert_eq!(wb.cell_input(0, 2, 5), "=SUM(A1:D1)");
    assert_eq!(wb.cell_text(0, 3, 5), "#REF!");
    assert_eq!(wb.value(0, 2, 5), Value::Number(7.0));
    assert_eq!(wb.cell_input(1, 5, 1), "=Data!D1*10");
    assert_eq!(wb.value(1, 5, 1), Value::Number(40.0));
}

#[test]
fn structure_edit_moves_format_merge_width_and_height() {
    // style_basic: A1 太字、B:C の幅 20、2行目の高さ 30pt、A3:B4 の結合
    let mut wb = open("style_basic.xlsx").1;
    let bold = wb.cell_style(0, 0, 0);
    let height = wb.row_heights(0)[0].1;
    let width = wb.col_widths(0)[0].1;
    wb.apply(ins_rows(0, 1, 1)).unwrap();
    assert_eq!(wb.cell_style(0, 1, 0), bold);
    assert_eq!(wb.row_heights(0), vec![(2, height)]);
    assert_eq!(wb.merges(0), vec![(3, 0, 4, 1)]);
    wb.apply(ins_cols(0, 1, 1)).unwrap();
    assert_eq!(wb.cell_style(0, 1, 1), bold);
    assert_eq!(wb.col_widths(0), vec![(2, width), (3, width)]);
    assert_eq!(wb.merges(0), vec![(3, 1, 4, 2)]);
    // 結合の中の行を消すと縮む
    wb.apply(del_rows(0, 5, 1)).unwrap();
    assert_eq!(wb.merges(0), vec![(3, 1, 3, 2)]);
}

#[test]
fn structure_edit_undo_restores_everything_in_one_step() {
    for edit in [
        ins_rows(0, 2, 3),
        del_rows(0, 1, 2),
        del_rows(0, 3, 2),
        ins_cols(0, 1, 2),
        del_cols(0, 1, 1),
        del_cols(0, 2, 2),
    ] {
        let (_, mut wb) = open("style_basic.xlsx");
        wb.set_input(0, 5, 1, "=SUM(A1:A3)").unwrap();
        wb.set_input(0, 6, 3, "=C1*2").unwrap();
        wb.apply(Edit::SetFormat {
            sheet: 0,
            range: (2, 2, 3, 3),
            change: FormatChange {
                fill: Some(Some(0xFFCC00)),
                ..Default::default()
            },
        })
        .unwrap();
        let before = state(&wb);
        wb.apply(edit.clone()).unwrap();
        let after = state(&wb);
        assert_ne!(after, before, "{edit:?}");
        let a = wb.undo().unwrap().unwrap();
        assert_eq!(a.structure, Some(0));
        assert_eq!(state(&wb), before, "{edit:?}");
        let a = wb.redo().unwrap().unwrap();
        assert_eq!(a.structure, Some(0));
        assert_eq!(state(&wb), after, "{edit:?}");
        wb.undo().unwrap();
        // 前の書式の操作・入力もそのまま元に戻せる
        wb.undo().unwrap();
        wb.undo().unwrap();
        wb.undo().unwrap();
        assert!(!wb.can_undo());
        assert_eq!(state(&wb), state(&open("style_basic.xlsx").1));
    }
}

#[test]
fn structure_edit_undo_restores_deleted_references_on_other_sheet() {
    let mut wb = refs_book().1;
    let before = state(&wb);
    wb.apply(del_rows(0, 1, 5)).unwrap();
    assert_eq!(wb.cell_text(1, 3, 1), "#REF!");
    wb.undo().unwrap();
    assert_eq!(state(&wb), before);
    assert_eq!(wb.cell_input(1, 3, 1), "=Data!$A$1+Data!A5");
    assert_eq!(wb.value(1, 3, 1), Value::Number(15.0));
}

#[test]
fn structure_edit_edits_after_structure_undo_in_order() {
    let mut wb = refs_book().1;
    let before = state(&wb);
    wb.apply(ins_rows(0, 1, 1)).unwrap();
    wb.set_input(0, 1, 1, "100").unwrap();
    wb.apply(del_cols(1, 1, 1)).unwrap();
    wb.undo().unwrap();
    assert_eq!(wb.cell_input(1, 3, 1), "=Data!$A$2+Data!A6");
    wb.undo().unwrap();
    assert_eq!(wb.cell_input(0, 1, 1), "");
    wb.undo().unwrap();
    assert_eq!(state(&wb), before);
}

#[test]
fn structure_edit_save_follows_undo_and_redo() {
    // 行の挿入は保存できる（SH-M5-1c）。元に戻す・やり直すの各段で、開き直すと同じ中身。
    let (orig, mut wb) = open("preserve_parts.xlsx");
    let untouched = save_xlsx_preserving(&orig, &open_xlsx_bytes(&orig).unwrap()).unwrap();
    wb.set_input(0, 5, 1, "3").unwrap();
    wb.apply(ins_rows(0, 1, 1)).unwrap();
    wb.set_input(0, 9, 2, "x").unwrap();
    let first = save_xlsx_preserving(&orig, &wb).unwrap();
    let back = open_xlsx_bytes(&first).unwrap();
    assert_eq!(back.cell_input(0, 6, 1), "3");
    assert_eq!(back.cell_input(0, 9, 2), "x");
    assert_eq!(back.cell_input(0, 2, 1), "10");
    assert_eq!(back.cell_input(0, 1, 1), "");
    wb.undo().unwrap();
    let back = open_xlsx_bytes(&save_xlsx_preserving(&orig, &wb).unwrap()).unwrap();
    assert_eq!(back.cell_input(0, 6, 1), "3");
    assert_eq!(back.cell_input(0, 9, 2), "");
    wb.undo().unwrap();
    // 構造を戻した後の入力の保存は書ける（位置は挿入前のもの）
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.cell_input(0, 5, 1), "3");
    assert_eq!(back.cell_input(0, 1, 1), "10");
    wb.undo().unwrap();
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), untouched);
    wb.redo().unwrap();
    wb.redo().unwrap();
    wb.redo().unwrap();
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), first);
}

#[test]
fn structure_edit_moves_frozen_saved_values() {
    // calc_special: A2 AGGREGATE(保存値 99)、A3 WEBSERVICE("cached")、A4 外部参照(42)
    let mut wb = open("calc_special.xlsx").1;
    let agg = wb.cell_input(0, 2, 1);
    wb.apply(ins_rows(0, 1, 2)).unwrap();
    assert_eq!(wb.cell_text(0, 4, 1), "99");
    assert_eq!(wb.cell_text(0, 5, 1), "cached");
    assert_eq!(wb.cell_text(0, 6, 1), "42");
    assert_eq!(wb.cell_text(0, 2, 1), "");
    assert_eq!(wb.cell_input(0, 6, 1), "=[1]Sheet1!$A$1");
    assert_eq!(agg, "=AGGREGATE(9,6,A1:A1)");
    assert_eq!(wb.cell_input(0, 4, 1), "=AGGREGATE(9,6,A3:A3)");
    assert_eq!(wb.unsupported_function_cells(), vec![(0, 4, 1)]);
    wb.apply(del_rows(0, 5, 1)).unwrap();
    assert!(wb.web_function_cells().is_empty());
    assert_eq!(wb.external_ref_cells(), vec![(0, 5, 1)]);
    assert_eq!(wb.cell_text(0, 5, 1), "42");
    wb.undo().unwrap();
    wb.undo().unwrap();
    assert_eq!(wb.web_function_cells(), vec![(0, 3, 1)]);
    assert_eq!(wb.cell_text(0, 2, 1), "99");
}

/// 断ったら何も変えず、履歴にも積まない。
fn refused(wb: &mut Workbook, edit: Edit) {
    let before = state(wb);
    let undo = wb.can_undo();
    assert!(wb.apply(edit.clone()).is_err(), "{edit:?}");
    assert_eq!(state(wb), before, "{edit:?}");
    assert_eq!(wb.can_undo(), undo, "{edit:?}");
}

#[test]
fn structure_edit_range_limits() {
    let mut wb = open("preserve_parts.xlsx").1;
    for e in [
        ins_rows(0, 0, 1),
        ins_rows(0, 1, 0),
        ins_rows(0, LAST_ROW, 2),
        ins_rows(0, LAST_ROW + 1, 1),
        ins_rows(0, 2, i32::MAX),
        del_rows(0, 0, 1),
        del_rows(0, LAST_ROW, 2),
        del_rows(0, 1, -1),
        ins_cols(0, LAST_COL, 2),
        ins_cols(0, 0, 1),
        del_cols(0, LAST_COL, 2),
        del_cols(0, LAST_COL + 1, 1),
        ins_rows(9, 1, 1),
    ] {
        refused(&mut wb, e);
    }
    // ちょうど最後の行・列
    wb.apply(ins_rows(0, LAST_ROW, 1)).unwrap();
    wb.apply(del_rows(0, LAST_ROW, 1)).unwrap();
    wb.apply(ins_cols(0, LAST_COL, 1)).unwrap();
    wb.apply(del_cols(0, LAST_COL, 1)).unwrap();
    wb.apply(del_rows(0, 3, LAST_ROW - 2)).unwrap();
    assert_eq!(wb.cell_input(0, 2, 1), "=A1*2");
}

#[test]
fn structure_edit_insert_refused_when_last_row_or_column_has_data() {
    let mut wb = open("preserve_parts.xlsx").1;
    wb.set_input(1, LAST_ROW - 1, 1, "x").unwrap();
    wb.set_input(1, 1, LAST_COL - 1, "y").unwrap();
    // 1つ手前までならちょうど押し出せる
    wb.apply(ins_rows(1, 1, 1)).unwrap();
    assert_eq!(wb.cell_input(1, LAST_ROW, 1), "x");
    wb.apply(ins_cols(1, 1, 1)).unwrap();
    assert_eq!(wb.cell_input(1, 2, LAST_COL), "y");
    // 最後の行・列に中身があると断る
    refused(&mut wb, ins_rows(1, 1, 1));
    refused(&mut wb, ins_cols(1, 1, 1));
    // 別のシートは関係ない
    wb.apply(ins_rows(0, 1, 1)).unwrap();
}

#[test]
fn structure_edit_whole_column_format_at_the_edge_is_dropped() {
    let mut wb = open("preserve_parts.xlsx").1;
    let bold = FormatChange {
        bold: Some(true),
        ..Default::default()
    };
    wb.apply(Edit::SetFormat {
        sheet: 0,
        range: (1, LAST_COL - 1, LAST_ROW, LAST_COL),
        change: bold.clone(),
    })
    .unwrap();
    wb.apply(Edit::SetFormat {
        sheet: 0,
        range: (LAST_ROW, 1, LAST_ROW, LAST_COL),
        change: bold,
    })
    .unwrap();
    let last = (LAST_ROW - 1) as u32;
    let lastc = (LAST_COL - 1) as u32;
    assert!(wb.cell_style(0, 5, lastc).bold);
    assert!(wb.cell_style(0, last, 5).bold);
    wb.apply(ins_cols(0, 1, 1)).unwrap();
    // 押し出された XFD 列の書式は消え、XFC 列のものが XFD に来る
    assert!(wb.cell_style(0, 5, lastc).bold);
    assert!(!wb.cell_style(0, 5, lastc - 1).bold);
    wb.apply(ins_cols(0, 1, 1)).unwrap();
    assert!(!wb.cell_style(0, 5, lastc).bold);
    wb.apply(ins_rows(0, 1, 1)).unwrap();
    assert!(!wb.cell_style(0, last, 5).bold);
    // 元に戻すと戻る
    wb.undo().unwrap();
    wb.undo().unwrap();
    wb.undo().unwrap();
    assert!(wb.cell_style(0, 5, lastc - 1).bold);
    assert!(wb.cell_style(0, last, 5).bold);
}

#[test]
fn structure_edit_redo_is_cleared_by_new_edit_and_undo_limit_counts_it() {
    let mut wb = open("preserve_parts.xlsx").1;
    wb.apply(ins_rows(0, 1, 1)).unwrap();
    wb.undo().unwrap();
    wb.set_input(0, 1, 2, "z").unwrap();
    assert!(!wb.can_redo());
    for _ in 0..UNDO_LIMIT {
        wb.apply(ins_cols(1, 1, 1)).unwrap();
    }
    for _ in 0..UNDO_LIMIT {
        assert!(wb.undo().unwrap().is_some());
    }
    // 入力の1歩は 200 歩の外に落ちた
    assert!(!wb.can_undo());
    assert_eq!(wb.cell_input(0, 1, 2), "z");
}

#[test]
fn structure_edit_delete_range_ends_shrink_like_excel() {
    let mut wb = open("preserve_parts.xlsx").1;
    for r in 1..=5 {
        wb.set_input(1, r, 1, &r.to_string()).unwrap();
        wb.set_input(1, 1, r + 1, &(r * 10).to_string()).unwrap();
    }
    wb.set_input(1, 8, 1, "=SUM(A1:A5)").unwrap();
    wb.set_input(1, 9, 1, "=SUM($A$2:$A$5)").unwrap();
    wb.set_input(1, 10, 1, "=SUM(A3:A4)").unwrap();
    wb.set_input(1, 11, 1, "=SUM(A:A)-SUM(A8:A10)").unwrap();
    wb.set_input(1, 12, 1, "=SUM(B1:F1)").unwrap();
    wb.set_input(0, 8, 1, "=SUM(Other!A4:A5)").unwrap();
    // 最後の行を消す: 末尾が縮む
    wb.apply(del_rows(1, 5, 1)).unwrap();
    assert_eq!(wb.cell_input(1, 7, 1), "=SUM(A1:A4)");
    assert_eq!(wb.cell_input(1, 8, 1), "=SUM($A$2:$A$4)");
    assert_eq!(wb.cell_input(1, 10, 1), "=SUM(A:A)-SUM(A7:A9)");
    assert_eq!(wb.cell_input(0, 8, 1), "=SUM(Other!A4:A4)");
    assert_eq!(wb.value(0, 8, 1), Value::Number(4.0));
    // 最初の行を消す: 先頭が縮む（位置は消した行へ詰まる）
    wb.apply(del_rows(1, 2, 1)).unwrap();
    assert_eq!(wb.cell_input(1, 6, 1), "=SUM(A1:A3)");
    assert_eq!(wb.cell_input(1, 7, 1), "=SUM($A$2:$A$3)");
    assert_eq!(wb.cell_input(1, 8, 1), "=SUM(A2:A3)");
    assert_eq!(wb.value(1, 7, 1), Value::Number(7.0));
    // 範囲を全部消す（行 8〜12 の数式は行 4〜8 へ）
    wb.apply(del_rows(1, 2, 2)).unwrap();
    assert_eq!(wb.cell_input(1, 6, 1), "=SUM(#REF!)");
    assert_eq!(wb.cell_text(1, 6, 1), "#REF!");
    assert_eq!(wb.cell_input(1, 4, 1), "=SUM(A1:A1)");
    assert_eq!(wb.cell_input(0, 8, 1), "=SUM(#REF!)");
    // 列でも同じ
    wb.apply(del_cols(1, 5, 2)).unwrap();
    assert_eq!(wb.cell_input(1, 8, 1), "=SUM(B1:D1)");
    assert_eq!(wb.value(1, 8, 1), Value::Number(60.0));
    wb.apply(del_cols(1, 2, 1)).unwrap();
    assert_eq!(wb.cell_input(1, 8, 1), "=SUM(B1:C1)");
    // 全部戻る
    for _ in 0..5 {
        wb.undo().unwrap();
    }
    assert_eq!(wb.cell_input(1, 8, 1), "=SUM(A1:A5)");
    assert_eq!(wb.cell_input(0, 8, 1), "=SUM(Other!A4:A5)");
}

#[test]
fn structure_edit_defined_names_follow() {
    // preserve_parts: 名前 Limit = Data!$A$1（=10）
    let mut wb = open("preserve_parts.xlsx").1;
    wb.set_input(1, 5, 1, "=Limit").unwrap();
    wb.set_input(0, 1, 3, "=Limit*2").unwrap();
    wb.apply(ins_rows(0, 1, 2)).unwrap();
    assert_eq!(wb.value(1, 5, 1), Value::Number(10.0));
    assert_eq!(wb.value(0, 3, 3), Value::Number(20.0));
    // 別のシートの挿入では動かない
    wb.apply(ins_cols(1, 1, 1)).unwrap();
    assert_eq!(wb.value(1, 5, 2), Value::Number(10.0));
    wb.apply(ins_cols(0, 1, 1)).unwrap();
    assert_eq!(wb.value(1, 5, 2), Value::Number(10.0));
    wb.set_input(0, 3, 2, "11").unwrap();
    assert_eq!(wb.value(1, 5, 2), Value::Number(11.0));
    // 指す行を消すと名前は #REF! を指す。IronCalc は参照でない名前を #NAME? にする（Excel は #REF!）
    wb.apply(del_rows(0, 3, 1)).unwrap();
    assert_eq!(wb.cell_text(1, 5, 2), "#NAME?");
    for _ in 0..5 {
        wb.undo().unwrap();
    }
    assert_eq!(wb.value(1, 5, 1), Value::Number(10.0));
    assert_eq!(wb.cell_input(1, 5, 1), "=Limit");
}

/// calc_basic.xlsx の E1 に、評価で IronCalc が panic する `XNPV(1,2)` を足したもの（SH-M3-3d）。
fn xnpv_book() -> Vec<u8> {
    use std::io::{Cursor, Read, Write};
    let mut zin = zip::ZipArchive::new(Cursor::new(read("calc_basic.xlsx"))).unwrap();
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            let s = String::from_utf8(data).unwrap().replace(
                "<c r=\"B1\"><v>3</v></c>",
                "<c r=\"B1\"><v>3</v></c><c r=\"E1\"><f>XNPV(1,2)</f><v>0</v></c>",
            );
            assert!(s.contains("XNPV"));
            data = s.into_bytes();
        }
        zout.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zout.write_all(&data).unwrap();
    }
    zout.finish().unwrap().into_inner()
}

#[test]
fn structure_edit_calc_panic_after_insert_marks_broken() {
    let mut wb = open_xlsx_bytes(&xnpv_book()).unwrap();
    let broken =
        "計算で問題が起きたため、この表はこれ以上編集できません。保存せずに開き直してください";
    // 挿入後の計算も、控えに戻した後の計算も落ちる → 以後の編集を断る（中身は挿入前のまま）
    assert_eq!(wb.apply(ins_rows(0, 1, 1)).unwrap_err(), broken);
    assert_eq!(wb.cell_input(0, 1, 1), "10");
    assert!(!wb.can_undo());
    assert_eq!(wb.apply(del_cols(0, 1, 1)).unwrap_err(), broken);
    assert_eq!(wb.undo().unwrap_err(), broken);
}

#[test]
fn structure_edit_moved_constants_keep_their_type() {
    let mut wb = open("preserve_parts.xlsx").1;
    let texts = [
        "'0012",
        "'09012345678",
        "'TRUE",
        "'1/2",
        "'=A1",
        "2026/1/1",
        "TRUE",
        "1.50",
    ];
    for (i, t) in texts.iter().enumerate() {
        wb.set_input(0, 5, i as i32 + 1, t).unwrap();
    }
    wb.apply(Edit::SetFormat {
        sheet: 0,
        range: (6, 1, 6, 1),
        change: FormatChange {
            num_fmt: Some("@".into()),
            ..Default::default()
        },
    })
    .unwrap();
    wb.set_input(0, 6, 1, "00123").unwrap();
    let snap = |wb: &Workbook, r: i32, c0: i32| -> Vec<(String, Value, String)> {
        (0..texts.len() as i32)
            .map(|i| {
                (
                    wb.cell_input(0, r, c0 + i),
                    wb.value(0, r, c0 + i),
                    wb.cell_text(0, r, c0 + i),
                )
            })
            .chain([(
                wb.cell_input(0, r + 1, c0),
                wb.value(0, r + 1, c0),
                wb.cell_text(0, r + 1, c0),
            )])
            .collect()
    };
    let before = snap(&wb, 5, 1);
    wb.apply(ins_rows(0, 3, 1)).unwrap();
    assert_eq!(snap(&wb, 6, 1), before);
    wb.apply(ins_cols(0, 1, 2)).unwrap();
    assert_eq!(snap(&wb, 6, 3), before);
    wb.apply(del_rows(0, 4, 2)).unwrap();
    assert_eq!(snap(&wb, 4, 3), before);
    wb.apply(del_cols(0, 1, 2)).unwrap();
    assert_eq!(snap(&wb, 4, 1), before);
}

// ---- SH-M3-5b: 幅・高さ・非表示、シートの追加・削除・名前変更・並べ替え、列・行の書式 ----

fn width(sheet: u32, first: i32, last: i32, width: f64) -> Edit {
    Edit::SetColumnWidth {
        sheet,
        first,
        last,
        width,
    }
}
fn height(sheet: u32, first: i32, last: i32, height: f64) -> Edit {
    Edit::SetRowHeight {
        sheet,
        first,
        last,
        height,
    }
}
fn hide_cols(sheet: u32, first: i32, last: i32, hidden: bool) -> Edit {
    Edit::HideColumns {
        sheet,
        first,
        last,
        hidden,
    }
}
fn hide_rows(sheet: u32, first: i32, last: i32, hidden: bool) -> Edit {
    Edit::HideRows {
        sheet,
        first,
        last,
        hidden,
    }
}
fn add(at: u32, name: Option<&str>) -> Edit {
    Edit::AddSheet {
        at,
        name: name.map(str::to_string),
    }
}
fn rename(sheet: u32, name: &str) -> Edit {
    Edit::RenameSheet {
        sheet,
        name: name.to_string(),
    }
}

/// 見える状態に、固定した行と列・行の書式も足したもの。
fn layout(wb: &Workbook) -> Vec<String> {
    let mut out = state(wb);
    for sh in 0..wb.sheet_names().len() as u32 {
        out.push(format!("fixed {:?}", wb.fixed_rows(sh)));
        out.push(format!("colfmt {:?}", wb.col_formats(sh)));
        out.push(format!("rowfmt {:?}", wb.row_formats(sh)));
    }
    out.push(format!("names {:?}", wb.sheet_names()));
    out
}

#[test]
fn structure_edit_column_width_and_row_height_in_one_step() {
    // style_basic: B:C の幅 20 文字（145px）、2行目の高さ 30pt（40px）
    let mut wb = open("style_basic.xlsx").1;
    let before = layout(&wb);
    assert_eq!(wb.col_widths(0), vec![(1, 145.0), (2, 145.0)]);
    // B:C の範囲の中の C だけを変えると、B は元のまま
    let a = wb.apply(width(0, 3, 5, 10.0)).unwrap();
    assert_eq!((a.structure, a.sheets, a.cells.len()), (None, false, 0));
    assert_eq!(
        wb.col_widths(0),
        vec![(1, 145.0), (2, 75.0), (3, 75.0), (4, 75.0)]
    );
    wb.apply(height(0, 4, 5, 30.0)).unwrap();
    assert_eq!(wb.row_heights(0), vec![(1, 40.0), (3, 40.0), (4, 40.0)]);
    assert_eq!(wb.fixed_rows(0), vec![1, 3, 4]);
    // 1歩ずつ戻る
    wb.undo().unwrap();
    assert_eq!(wb.row_heights(0), vec![(1, 40.0)]);
    assert_eq!(wb.fixed_rows(0), vec![1]);
    wb.undo().unwrap();
    assert_eq!(layout(&wb), before);
    wb.redo().unwrap();
    assert_eq!(wb.col_widths(0)[1], (2, 75.0));
    // 既定と同じ高さでも手で決めた高さ（文字に合わせて広げない）
    wb.apply(height(0, 7, 7, 15.0)).unwrap();
    assert_eq!(wb.fixed_rows(0), vec![1, 6]);
    assert!(!wb.row_heights(0).iter().any(|x| x.0 == 6));
}

#[test]
fn structure_edit_hide_and_show_rows_and_columns() {
    let mut wb = open("style_basic.xlsx").1;
    let before = layout(&wb);
    wb.apply(hide_cols(0, 3, 4, true)).unwrap();
    assert_eq!(wb.col_widths(0), vec![(1, 145.0), (2, 0.0), (3, 0.0)]);
    wb.apply(hide_rows(0, 2, 3, true)).unwrap();
    assert_eq!(wb.row_heights(0), vec![(1, 0.0), (2, 0.0)]);
    assert_eq!(wb.fixed_rows(0), vec![1, 2]);
    // 別の歩で再表示すると、幅・高さは元のまま戻る
    wb.apply(hide_cols(0, 1, 16_384, false)).unwrap();
    wb.apply(hide_rows(0, 1, LAST_ROW, false)).unwrap();
    assert_eq!(layout(&wb), before);
    for _ in 0..2 {
        wb.undo().unwrap();
    }
    assert_eq!(wb.col_widths(0), vec![(1, 145.0), (2, 0.0), (3, 0.0)]);
    for _ in 0..2 {
        wb.undo().unwrap();
    }
    assert_eq!(layout(&wb), before);
}

#[test]
fn structure_edit_width_height_and_range_limits() {
    let mut wb = open("style_basic.xlsx").1;
    for e in [
        width(0, 1, 1, COL_WIDTH_MAX + 0.01),
        width(0, 1, 1, 0.0),
        width(0, 1, 1, -1.0),
        width(0, 1, 1, f64::NAN),
        width(0, 1, 1, f64::INFINITY),
        width(0, 0, 1, 10.0),
        width(0, 2, 1, 10.0),
        width(0, 1, LAST_COL + 1, 10.0),
        width(5, 1, 1, 10.0),
        height(0, 1, 1, ROW_HEIGHT_MAX + 0.01),
        height(0, 1, 1, 0.0),
        height(0, 1, LAST_ROW + 1, 10.0),
        hide_cols(0, 0, 1, true),
        hide_rows(0, 3, 2, true),
        hide_rows(0, 1, LAST_ROW + 1, true),
    ] {
        refused(&mut wb, e);
    }
    // ちょうど上限
    wb.apply(width(0, LAST_COL, LAST_COL, COL_WIDTH_MAX))
        .unwrap();
    assert_eq!(
        wb.col_widths(0).last(),
        Some(&((LAST_COL - 1) as u32, 255.0 * 7.0 + 5.0))
    );
    wb.apply(height(0, LAST_ROW, LAST_ROW, ROW_HEIGHT_MAX))
        .unwrap();
    assert_eq!(
        wb.row_heights(0).last(),
        Some(&((LAST_ROW - 1) as u32, 409.0 * 96.0 / 72.0))
    );
    wb.apply(width(0, 1, 1, 0.01)).unwrap();
    // 全行の高さ（行の範囲のちょうど上限）も1歩で戻る
    let before = layout(&wb);
    wb.apply(height(0, 1, LAST_ROW, 20.0)).unwrap();
    assert_eq!(wb.row_heights(0).len(), LAST_ROW as usize);
    assert_eq!(wb.row_heights(0)[7], (7, 20.0 * 96.0 / 72.0));
    wb.undo().unwrap();
    assert_eq!(layout(&wb), before);
    wb.apply(hide_cols(0, 1, LAST_COL, true)).unwrap();
    assert_eq!(wb.col_widths(0).len(), LAST_COL as usize);
}

#[test]
fn structure_edit_add_sheet_default_names_and_position() {
    let (orig, mut wb) = open("preserve_parts.xlsx");
    let before = layout(&wb);
    let a = wb.apply(add(1, None)).unwrap();
    assert_eq!((a.structure, a.sheets), (Some(1), true));
    assert_eq!(wb.sheet_names(), ["Data", "Sheet1", "Other"]);
    wb.apply(add(3, None)).unwrap();
    assert_eq!(wb.sheet_names(), ["Data", "Sheet1", "Other", "Sheet2"]);
    // 空き番号: Sheet1 を消すと次は Sheet1
    wb.apply(Edit::DeleteSheet { sheet: 1 }).unwrap();
    wb.apply(add(0, None)).unwrap();
    assert_eq!(wb.sheet_names(), ["Sheet1", "Data", "Other", "Sheet2"]);
    // 別のシートの数式はシート名で引くので値は同じ
    assert_eq!(wb.value(1, 2, 1), Value::Number(20.0));
    wb.set_input(2, 2, 1, "=Data!A2+1").unwrap();
    assert_eq!(wb.value(2, 2, 1), Value::Number(21.0));
    refused(&mut wb, add(0, Some("sheet1")));
    refused(&mut wb, add(5, None));
    wb.apply(add(4, Some("末尾"))).unwrap();
    assert_eq!(wb.sheet_names()[4], "末尾");
    // シートの操作は保存できる（SH-M5-1b。中身は tests/sheet_ops_save.rs）
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    assert_eq!(
        open_xlsx_bytes(&saved).unwrap().sheet_names(),
        wb.sheet_names()
    );
    for _ in 0..6 {
        let a = wb.undo().unwrap().unwrap();
        assert!(
            a.structure
                .is_none_or(|s| s < wb.sheet_names().len() as u32)
        );
    }
    assert_eq!(layout(&wb), before);
    assert_eq!(
        save_xlsx_preserving(&orig, &wb).unwrap(),
        save_xlsx_preserving(&orig, &open_xlsx_bytes(&orig).unwrap()).unwrap()
    );
}

#[test]
fn structure_edit_delete_sheet_gives_ref_errors() {
    let (orig, mut wb) = refs_book();
    let untouched = save_xlsx_preserving(&orig, &wb).unwrap();
    wb.set_input(1, 5, 1, "=Limit").unwrap();
    let before = layout(&wb);
    let a = wb.apply(Edit::DeleteSheet { sheet: 0 }).unwrap();
    assert_eq!((a.structure, a.sheets), (Some(0), true));
    assert_eq!(wb.sheet_names(), ["Other"]);
    assert_eq!(wb.cell_input(0, 1, 1), "7");
    assert_eq!(wb.cell_input(0, 2, 1), "=#REF!");
    assert_eq!(wb.cell_text(0, 2, 1), "#REF!");
    assert_eq!(wb.cell_input(0, 3, 1), "=#REF!+#REF!");
    assert_eq!(wb.cell_text(0, 4, 1), "#REF!");
    // 名前 Limit（Data!$A$1）は #REF! を指す。IronCalc は参照でない名前を #NAME? にする（Excel は #REF!）
    assert_eq!(wb.cell_text(0, 5, 1), "#NAME?");
    // 同じ名前のシートを足しても参照は生き返らない（Excel と同じ）
    wb.apply(add(0, Some("Data"))).unwrap();
    wb.set_input(0, 2, 1, "5").unwrap();
    assert_eq!(wb.cell_text(1, 2, 1), "#REF!");
    // 最後の1枚は消せない
    wb.apply(Edit::DeleteSheet { sheet: 0 }).unwrap();
    refused(&mut wb, Edit::DeleteSheet { sheet: 0 });
    refused(&mut wb, Edit::DeleteSheet { sheet: 1 });
    for _ in 0..4 {
        wb.undo().unwrap();
    }
    assert_eq!(layout(&wb), before);
    assert_eq!(wb.value(1, 3, 1), Value::Number(15.0));
    assert_eq!(wb.value(1, 5, 1), Value::Number(10.0));
    wb.undo().unwrap();
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), untouched);
}

#[test]
fn structure_edit_sheet_ops_move_print_setups() {
    // print_setup: Sheet1 だけの印刷範囲（名前の定義）
    let mut wb = open("print_setup.xlsx").1;
    let print0 = wb.print_setup(0);
    let print1 = wb.print_setup(1);
    assert!(print0.print_area.is_some());
    wb.apply(add(0, None)).unwrap();
    assert_eq!(wb.sheet_names(), ["Sheet3", "Sheet1", "Sheet2"]);
    assert_eq!(wb.print_setup(1), print0);
    assert_eq!(wb.print_setup(2), print1);
    wb.apply(Edit::DeleteSheet { sheet: 1 }).unwrap();
    assert_eq!(wb.print_setup(1), print1);
    wb.apply(add(1, Some("Sheet1"))).unwrap();
    assert_eq!(wb.print_setup(1), PrintSetupInfo::default());
    wb.undo().unwrap();
    wb.undo().unwrap();
    assert_eq!(wb.print_setup(1), print0);
}

#[test]
fn structure_edit_rename_sheet_follows_references() {
    let (orig, mut wb) = refs_book();
    let untouched = save_xlsx_preserving(&orig, &wb).unwrap();
    wb.set_input(1, 5, 1, "=Limit").unwrap();
    let before = layout(&wb);
    let a = wb.apply(rename(0, "My Data")).unwrap();
    assert_eq!((a.structure, a.sheets), (Some(0), true));
    assert_eq!(wb.sheet_names(), ["My Data", "Other"]);
    assert_eq!(wb.cell_input(1, 2, 1), "='My Data'!A2");
    assert_eq!(wb.cell_input(1, 4, 1), "=SUM('My Data'!A2:A4)");
    assert_eq!(wb.value(1, 3, 1), Value::Number(15.0));
    assert_eq!(wb.value(1, 5, 1), Value::Number(10.0));
    wb.set_input(0, 1, 1, "11").unwrap();
    assert_eq!(wb.value(1, 5, 1), Value::Number(11.0));
    // 大文字小文字だけの変更は通る。同じ名前のままは履歴に積まない
    wb.apply(rename(1, "OTHER")).unwrap();
    let undo_len = wb.can_undo();
    let a = wb.apply(rename(1, "OTHER")).unwrap();
    assert!(!a.sheets && wb.can_undo() == undo_len);
    for _ in 0..3 {
        wb.undo().unwrap();
    }
    assert_eq!(layout(&wb), before);
    assert_eq!(wb.cell_input(1, 2, 1), "=Data!A2");
    wb.undo().unwrap();
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), untouched);
}

#[test]
fn structure_edit_sheet_name_rules() {
    let mut wb = open("preserve_parts.xlsx").1;
    let max = "あ".repeat(SHEET_NAME_MAX_CHARS);
    wb.apply(rename(1, &max)).unwrap();
    assert_eq!(wb.sheet_names()[1], max);
    for bad in [
        "あ".repeat(SHEET_NAME_MAX_CHARS + 1),
        String::new(),
        "a:b".into(),
        "a\\b".into(),
        "a/b".into(),
        "a?b".into(),
        "a*b".into(),
        "a[b".into(),
        "a]b".into(),
        "'ab".into(),
        "ab'".into(),
        "data".into(),
        "history".into(),
    ] {
        refused(&mut wb, rename(1, &bad));
        refused(&mut wb, add(0, Some(&bad)));
    }
    wb.apply(rename(1, "Bob's")).unwrap();
    wb.set_input(0, 3, 3, "='Bob''s'!A1+1").unwrap();
    assert_eq!(wb.value(0, 3, 3), Value::Number(8.0));
    refused(&mut wb, rename(2, "x"));
}

#[test]
fn structure_edit_move_sheet_keeps_references_and_saved_values() {
    // calc_special: A4 の外部参照は保存値 42 を見せる
    let (orig, mut wb) = open("calc_special.xlsx");
    let untouched = save_xlsx_preserving(&orig, &wb).unwrap();
    wb.apply(add(1, Some("Two"))).unwrap();
    wb.set_input(1, 1, 1, "=Sheet1!A4&\"!\"").unwrap();
    let before = layout(&wb);
    let a = wb.apply(Edit::MoveSheet { sheet: 0, to: 1 }).unwrap();
    assert_eq!((a.structure, a.sheets), (Some(1), true));
    assert_eq!(wb.sheet_names(), ["Two", "Sheet1"]);
    assert_eq!(wb.external_ref_cells(), vec![(1, 4, 1)]);
    assert_eq!(wb.cell_text(1, 4, 1), "42");
    assert_eq!(wb.cell_input(0, 1, 1), "=Sheet1!A4&\"!\"");
    refused(&mut wb, Edit::MoveSheet { sheet: 0, to: 2 });
    refused(&mut wb, Edit::MoveSheet { sheet: 2, to: 0 });
    let a = wb.apply(Edit::MoveSheet { sheet: 1, to: 1 }).unwrap();
    assert!(!a.sheets);
    let a = wb.undo().unwrap().unwrap();
    assert_eq!((a.structure, a.sheets), (Some(0), true));
    assert_eq!(layout(&wb), before);
    let a = wb.redo().unwrap().unwrap();
    assert_eq!((a.structure, a.sheets), (Some(1), true));
    assert_eq!(wb.cell_text(1, 4, 1), "42");
    for _ in 0..3 {
        wb.undo().unwrap();
    }
    assert!(!wb.can_undo());
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), untouched);
}

#[test]
fn structure_edit_layout_save_returns_to_original_bytes() {
    let (orig, mut wb) = open("style_basic.xlsx");
    let untouched = save_xlsx_preserving(&orig, &open_xlsx_bytes(&orig).unwrap()).unwrap();
    // 幅・高さ・非表示は保存できる（SH-M5-1a）。元と同じ状態に戻せば元のバイト。
    let changed = |wb: &Workbook| save_xlsx_preserving(&orig, wb).is_ok_and(|out| out != untouched);
    wb.apply(width(0, 2, 2, 12.0)).unwrap();
    assert!(changed(&wb));
    wb.undo().unwrap();
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), untouched);
    // 隠して別の歩で戻す・元と同じ幅を入れ直すのは変更なし
    wb.apply(hide_rows(0, 5, 6, true)).unwrap();
    wb.apply(hide_cols(0, 1, 3, true)).unwrap();
    assert!(changed(&wb));
    wb.apply(hide_rows(0, 5, 6, false)).unwrap();
    wb.apply(hide_cols(0, 1, 3, false)).unwrap();
    wb.apply(width(0, 2, 3, 20.0)).unwrap();
    wb.apply(height(0, 2, 2, 30.0)).unwrap();
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), untouched);
    wb.apply(height(0, 3, 3, 30.0)).unwrap();
    assert!(changed(&wb));
}

#[test]
fn structure_edit_calc_panic_in_sheet_op_marks_broken() {
    let mut wb = open_xlsx_bytes(&xnpv_book()).unwrap();
    let broken =
        "計算で問題が起きたため、この表はこれ以上編集できません。保存せずに開き直してください";
    assert_eq!(wb.apply(add(0, None)).unwrap_err(), broken);
    assert_eq!(wb.sheet_names().len(), 1);
    assert!(!wb.can_undo());
    assert_eq!(wb.apply(width(0, 1, 1, 3.0)).unwrap_err(), broken);
}

#[test]
fn structure_edit_column_and_row_formats() {
    let mut wb = open("style_basic.xlsx").1;
    assert!(wb.col_formats(0).is_empty());
    assert!(wb.row_formats(0).is_empty());
    wb.apply(Edit::SetFormat {
        sheet: 0,
        range: (1, 4, LAST_ROW, 5),
        change: FormatChange {
            bold: Some(true),
            ..Default::default()
        },
    })
    .unwrap();
    wb.apply(Edit::SetFormat {
        sheet: 0,
        range: (9, 1, 9, LAST_COL),
        change: FormatChange {
            fill: Some(Some(0x00FF00)),
            ..Default::default()
        },
    })
    .unwrap();
    // 列の書式は1列ずつ持つ。フォントはブックの既定（Calibri 11）のまま
    let bold = CellFmt {
        bold: true,
        ..wb.cell_style(0, 100, 0)
    };
    assert_eq!(bold.font_name.as_deref(), Some("Calibri"));
    assert_eq!(
        wb.col_formats(0),
        vec![(3, 3, bold.clone()), (4, 4, bold.clone())]
    );
    let rows = wb.row_formats(0);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, 8);
    assert_eq!(rows[0].1.fill, Some(0x00FF00));
    assert_eq!(rows[0].1.font_name.as_deref(), Some("Calibri"));
    assert_eq!(rows[0].1, wb.cell_style(0, 8, 100));
    assert_eq!(wb.col_formats(0)[0].2, wb.cell_style(0, 100, 3));
    // 範囲をまたいで幅を変えても列の書式は残る
    wb.apply(width(0, 4, 6, 3.0)).unwrap();
    assert_eq!(wb.col_formats(0), vec![(3, 3, bold.clone()), (4, 4, bold)]);
    assert_eq!(wb.col_widths(0)[2..], [(3, 26.0), (4, 26.0), (5, 26.0)]);
}

/// sheet_ops.xlsx（Data・Calc・Notes）の部品を `edit(部品名, 中身)` で書き換えたもの。
fn rewrite(name: &str, edit: impl Fn(&str, String) -> String) -> Vec<u8> {
    use std::io::{Cursor, Read, Write};
    let mut zin = zip::ZipArchive::new(Cursor::new(read(name))).unwrap();
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).unwrap();
        let part = f.name().unwrap().to_string();
        let mut data = String::new();
        f.read_to_string(&mut data).unwrap();
        let data = edit(&part, data);
        zout.start_file(part, zip::write::SimpleFileOptions::default())
            .unwrap();
        zout.write_all(data.as_bytes()).unwrap();
    }
    zout.finish().unwrap().into_inner()
}

/// SH-M5-5u6a: シートの表示の状態と見出しの色。
#[test]
fn structure_edit_sheet_visibility_and_tab_color() {
    let tab = |c: &str| format!("<sheetPr><tabColor {c}/></sheetPr>");
    let bytes = rewrite("sheet_ops.xlsx", |part, x| match part {
        "xl/workbook.xml" => x
            .replace("sheetId=\"2\"", "sheetId=\"2\" state=\"hidden\"")
            .replace("sheetId=\"3\"", "sheetId=\"3\" state=\"veryHidden\""),
        // ARGB・テーマの色（0 は lt1 の白。tint で暗く）・テーマの 1（dk1 の黒）
        "xl/worksheets/sheet1.xml" => x.replacen(
            "<sheetData>",
            &format!("{}<sheetData>", tab("rgb=\"FF00B050\"")),
            1,
        ),
        "xl/worksheets/sheet2.xml" => x.replacen(
            "<sheetViews>",
            &format!("{}<sheetViews>", tab("theme=\"0\" tint=\"-0.5\"")),
            1,
        ),
        "xl/worksheets/sheet3.xml" => x.replacen(
            "<sheetData>",
            &format!("{}<sheetData>", tab("theme=\"1\"")),
            1,
        ),
        _ => x,
    });
    let mut wb = open_xlsx_bytes(&bytes).unwrap();
    let vis = |wb: &Workbook| (0..4).map(|i| wb.sheet_visibility(i)).collect::<Vec<_>>();
    let color = |wb: &Workbook| (0..4).map(|i| wb.sheet_tab_color(i)).collect::<Vec<_>>();
    use SheetVisibility::*;
    assert_eq!(
        vis(&wb),
        [Some(Visible), Some(Hidden), Some(VeryHidden), None]
    );
    // 白の 50% 暗くは IronCalc の計算で 0x808080（Excel は 0x7F7F7F）
    assert_eq!(
        color(&wb),
        [Some(0x00B050), Some(0x808080), Some(0x000000), None]
    );
    // シートを動かしても番号が sheet_names() と揃う
    wb.apply(Edit::MoveSheet { sheet: 0, to: 2 }).unwrap();
    assert_eq!(wb.sheet_names(), ["Calc", "Notes", "Data"]);
    assert_eq!(
        vis(&wb),
        [Some(Hidden), Some(VeryHidden), Some(Visible), None]
    );
    assert_eq!(
        color(&wb),
        [Some(0x808080), Some(0x000000), Some(0x00B050), None]
    );
    // 並べ替えて保存しても非表示と色は残る
    let back = open_xlsx_bytes(&save_xlsx_preserving(&bytes, &wb).unwrap()).unwrap();
    assert_eq!(back.sheet_names(), ["Calc", "Notes", "Data"]);
    assert_eq!(vis(&back), vis(&wb));
    assert_eq!(color(&back), color(&wb));
    // 色の無い・表示中のシート
    let plain = open_xlsx_bytes(&read("sheet_ops.xlsx")).unwrap();
    assert_eq!(vis(&plain)[..3], [Some(Visible); 3]);
    assert_eq!(color(&plain), [None; 4]);
}
