//! SH-M3-6a（PLAN sheets M3-T05、AC-013）: コピー・切り取り・貼り付け（すべて・値だけ・書式だけ）と
//! タブ区切りの文字の書き出し・取り込み。
use ppew_sml::*;

const LAST_ROW: i32 = 1_048_576;
const LAST_COL: i32 = 16_384;

fn read(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).unwrap()
}

/// 見本に空のシート「S」と「T」を足したブックと、S・T の番号。
fn book() -> (Workbook, u32, u32) {
    let mut wb = open_xlsx_bytes(&read("preserve_parts.xlsx")).unwrap();
    let n = wb.sheet_names().len() as u32;
    wb.apply(Edit::AddSheet {
        at: n,
        name: Some("S".into()),
    })
    .unwrap();
    wb.apply(Edit::AddSheet {
        at: n + 1,
        name: Some("T".into()),
    })
    .unwrap();
    (wb, n, n + 1)
}

fn set(wb: &mut Workbook, sheet: u32, r: i32, c: i32, t: &str) {
    wb.set_input(sheet, r, c, t).unwrap();
}

fn paste(
    from_sheet: u32,
    from: CellRange,
    sheet: u32,
    to: CellRange,
    kind: PasteKind,
    cut: bool,
) -> Edit {
    Edit::Paste {
        from_sheet,
        from,
        sheet,
        to,
        kind,
        cut,
    }
}

fn copy(sheet: u32, from: CellRange, to: CellRange) -> Edit {
    paste(sheet, from, sheet, to, PasteKind::All, false)
}

fn cut(sheet: u32, from: CellRange, to: CellRange) -> Edit {
    paste(sheet, from, sheet, to, PasteKind::All, true)
}

/// 8x8 の入力の一覧（変わっていないことを確かめる）。
fn inputs(wb: &Workbook, sheet: u32) -> Vec<String> {
    let mut v = Vec::new();
    for r in 1..=8 {
        for c in 1..=8 {
            v.push(wb.cell_input(sheet, r, c));
        }
    }
    v
}

#[test]
fn clipboard_copy_shifts_relative_refs_and_keeps_dollar() {
    let (mut wb, s, _) = book();
    set(&mut wb, s, 1, 1, "1");
    set(&mut wb, s, 2, 1, "2");
    set(&mut wb, s, 1, 2, "=A1+$A$2+A$1+$A1+SUM(A1:A2)");
    let a = wb.apply(copy(s, (1, 2, 1, 2), (3, 3, 3, 3))).unwrap();
    assert_eq!(a.cells, vec![(s, 3, 3)]);
    assert_eq!(wb.cell_input(s, 3, 3), "=B3+$A$2+B$1+$A3+SUM(B3:B4)");
    // B3・B4・A3 は空、B1 は 1+2+1+1+3=8: 0+2+8+0+0
    assert_eq!(wb.value(s, 3, 3), Value::Number(10.0));
    // 元はそのまま
    assert_eq!(wb.cell_input(s, 1, 2), "=A1+$A$2+A$1+$A1+SUM(A1:A2)");
}

#[test]
fn clipboard_copy_off_sheet_refs_become_ref() {
    let (mut wb, s, _) = book();
    set(&mut wb, s, 2, 2, "=A1+1");
    set(&mut wb, s, 3, 2, "=SUM(A1:A2)");
    wb.apply(copy(s, (2, 2, 2, 2), (1, 1, 1, 1))).unwrap();
    assert_eq!(wb.cell_input(s, 1, 1), "=#REF!+1");
    assert_eq!(wb.cell_text(s, 1, 1), "#REF!");
    wb.apply(copy(s, (3, 2, 3, 2), (2, 3, 2, 3))).unwrap();
    assert_eq!(wb.cell_input(s, 2, 3), "=SUM(#REF!)");
    // 下の端: A2 を指す A1 の数式を最後の行へ
    set(&mut wb, s, 1, 4, "=D2");
    wb.apply(copy(s, (1, 4, 1, 4), (LAST_ROW, 4, LAST_ROW, 4)))
        .unwrap();
    assert_eq!(wb.cell_input(s, LAST_ROW, 4), "=#REF!");
    // 右の端
    set(&mut wb, s, 1, 5, "=F1");
    wb.apply(copy(s, (1, 5, 1, 5), (1, LAST_COL, 1, LAST_COL)))
        .unwrap();
    assert_eq!(wb.cell_input(s, 1, LAST_COL), "=#REF!");
    // $ 付きはずれないので #REF! にならない
    set(&mut wb, s, 2, 6, "=$A$1");
    wb.apply(copy(s, (2, 6, 2, 6), (1, 1, 1, 1))).unwrap();
    assert_eq!(wb.cell_input(s, 1, 1), "=$A$1");
}

#[test]
fn clipboard_paste_at_sheet_edge_exact_and_one_over() {
    let (mut wb, s, _) = book();
    set(&mut wb, s, 1, 1, "a");
    set(&mut wb, s, 2, 1, "b");
    // 2行の範囲: 最後の行の1つ上ならちょうど収まる
    wb.apply(copy(s, (1, 1, 2, 1), (LAST_ROW - 1, 1, LAST_ROW - 1, 1)))
        .unwrap();
    assert_eq!(wb.cell_input(s, LAST_ROW, 1), "b");
    let before = inputs(&wb, s);
    let e = wb
        .apply(copy(s, (1, 1, 2, 1), (LAST_ROW, 2, LAST_ROW, 2)))
        .unwrap_err();
    assert!(e.contains("はみ出す"), "{e}");
    assert_eq!(wb.cell_input(s, LAST_ROW, 2), "");
    assert_eq!(inputs(&wb, s), before);
    // 列も
    set(&mut wb, s, 1, 2, "c");
    wb.apply(copy(s, (1, 1, 1, 2), (3, LAST_COL - 1, 3, LAST_COL - 1)))
        .unwrap();
    assert_eq!(wb.cell_input(s, 3, LAST_COL), "c");
    assert!(
        wb.apply(copy(s, (1, 1, 1, 2), (4, LAST_COL, 4, LAST_COL)))
            .is_err()
    );
}

#[test]
fn clipboard_tiles_multiple_and_refuses_other_sizes() {
    let (mut wb, s, _) = book();
    set(&mut wb, s, 1, 1, "=B1*2");
    set(&mut wb, s, 1, 2, "5");
    // 1x2 を 3x4 に: 縦3回・横2回
    let a = wb.apply(copy(s, (1, 1, 1, 2), (4, 1, 6, 4))).unwrap();
    assert_eq!(a.cells.len(), 12);
    for r in 4..=6 {
        assert_eq!(wb.cell_input(s, r, 1), format!("=B{r}*2"));
        assert_eq!(wb.cell_input(s, r, 3), format!("=D{r}*2"));
        assert_eq!(wb.cell_input(s, r, 4), "5");
        assert_eq!(wb.value(s, r, 3), Value::Number(10.0));
    }
    // 倍数でない
    let before = inputs(&wb, s);
    let e = wb.apply(copy(s, (1, 1, 1, 2), (8, 1, 8, 3))).unwrap_err();
    assert!(e.contains("大きさが違う"), "{e}");
    assert_eq!(inputs(&wb, s), before);
    // 切り取りは繰り返さない
    assert!(wb.apply(cut(s, (1, 1, 1, 2), (8, 1, 8, 4))).is_err());
}

#[test]
fn clipboard_copy_limit_exact_and_one_over() {
    assert_eq!(PASTE_MAX_CELLS, 1_048_576);
    let (mut wb, s, _) = book();
    set(&mut wb, s, 1, 1, "1");
    set(&mut wb, s, 1, 2, "2");
    // 2セルを 2 列 x 全行 に: 2,097,152 セルは多すぎる（何も変えない）
    let e = wb
        .apply(copy(s, (1, 1, 1, 2), (1, 3, LAST_ROW, 4)))
        .unwrap_err();
    assert!(e.contains("広すぎ"), "{e}");
    assert_eq!(wb.cell_input(s, 2, 3), "");
    assert!(!wb.can_redo());
    // 空の1セルを列全体へはちょうど上限。シート全体へは多すぎる（すぐ断る）
    wb.apply(copy(s, (1, 9, 1, 9), (1, 10, LAST_ROW, 10)))
        .unwrap();
    let e = wb
        .apply(copy(s, (1, 9, 1, 9), (1, 1, LAST_ROW, LAST_COL)))
        .unwrap_err();
    assert!(e.contains("広すぎ"), "{e}");
    assert_eq!(wb.cell_input(s, 1, 1), "1");
}

#[test]
fn clipboard_cut_moves_and_others_follow() {
    let (mut wb, s, t) = book();
    set(&mut wb, s, 1, 1, "5");
    set(&mut wb, s, 2, 1, "1");
    set(&mut wb, s, 1, 2, "=A1*2");
    set(&mut wb, s, 1, 3, "=SUM(A1:A2)");
    set(&mut wb, s, 2, 3, "=SUM(A1:A3)");
    set(&mut wb, s, 3, 1, "=A1+A2");
    set(&mut wb, t, 1, 1, "=S!A1");
    let a = wb.apply(cut(s, (1, 1, 2, 1), (5, 4, 5, 4))).unwrap();
    // 元は空、行き先に中身
    assert_eq!(wb.cell_input(s, 1, 1), "");
    assert_eq!(wb.cell_input(s, 2, 1), "");
    assert_eq!(wb.cell_input(s, 5, 4), "5");
    assert_eq!(wb.cell_input(s, 6, 4), "1");
    // 指していた数式は新しい位置へ。一部だけ掛かる範囲はそのまま
    assert_eq!(wb.cell_input(s, 1, 2), "=D5*2");
    assert_eq!(wb.cell_input(s, 1, 3), "=SUM(D5:D6)");
    assert_eq!(wb.cell_input(s, 2, 3), "=SUM(A1:A3)");
    assert_eq!(wb.cell_input(s, 3, 1), "=D5+D6");
    assert_eq!(wb.cell_input(t, 1, 1), "=S!D5");
    assert_eq!(wb.value(s, 1, 2), Value::Number(10.0));
    assert_eq!(wb.value(t, 1, 1), Value::Number(5.0));
    let mut cells = a.cells.clone();
    cells.sort();
    let mut want = vec![
        (s, 1, 1),
        (s, 2, 1),
        (s, 5, 4),
        (s, 6, 4),
        (s, 1, 2),
        (s, 1, 3),
        (s, 3, 1),
        (t, 1, 1),
    ];
    want.sort();
    assert_eq!(cells, want);
    // 元に戻すは1歩
    let u = wb.undo().unwrap().unwrap();
    let mut uc = u.cells.clone();
    uc.sort();
    assert_eq!(uc, want);
    assert_eq!(wb.cell_input(s, 1, 1), "5");
    assert_eq!(wb.cell_input(s, 1, 2), "=A1*2");
    assert_eq!(wb.cell_input(t, 1, 1), "=S!A1");
    assert_eq!(wb.cell_input(s, 5, 4), "");
    wb.redo().unwrap().unwrap();
    assert_eq!(wb.cell_input(s, 1, 2), "=D5*2");
}

#[test]
fn clipboard_cut_moved_formula_keeps_outside_refs() {
    let (mut wb, s, t) = book();
    set(&mut wb, s, 1, 2, "3");
    set(&mut wb, s, 1, 1, "=B1+A2");
    set(&mut wb, s, 2, 1, "4");
    // A1:A2 を C5 へ: 中を指す A2 は動き、外の B1 は同じセルのまま
    wb.apply(cut(s, (1, 1, 2, 1), (5, 3, 5, 3))).unwrap();
    assert_eq!(wb.cell_input(s, 5, 3), "=B1+C6");
    assert_eq!(wb.value(s, 5, 3), Value::Number(7.0));
    // 別のシートへ: 外の参照にはシート名が付く
    wb.apply(paste(
        s,
        (5, 3, 6, 3),
        t,
        (1, 1, 1, 1),
        PasteKind::All,
        true,
    ))
    .unwrap();
    assert_eq!(wb.cell_input(t, 1, 1), "=S!B1+A2");
    assert_eq!(wb.value(t, 1, 1), Value::Number(7.0));
    assert_eq!(wb.cell_input(s, 5, 3), "");
}

#[test]
fn clipboard_cut_onto_referenced_cell_makes_ref() {
    let (mut wb, s, _) = book();
    set(&mut wb, s, 1, 1, "5");
    set(&mut wb, s, 1, 3, "7");
    set(&mut wb, s, 1, 2, "=C1");
    wb.apply(cut(s, (1, 1, 1, 1), (1, 3, 1, 3))).unwrap();
    // C1 は上書きされたので、C1 を指していた数式は #REF!（Excel と同じ）
    assert_eq!(wb.cell_input(s, 1, 2), "=#REF!");
    assert_eq!(wb.cell_input(s, 1, 3), "5");
}

#[test]
fn clipboard_cut_ref_only_for_overwritten_cells() {
    let (mut wb, s, t) = book();
    set(&mut wb, s, 1, 1, "5");
    set(&mut wb, s, 2, 1, "6");
    // 行き先と同じ番地でも別のシートのセル、端だけ行き先に掛かる範囲は上書きされていないのでそのまま
    set(&mut wb, t, 1, 1, "=C1");
    set(&mut wb, s, 1, 5, "=SUM(B1:C1)");
    wb.apply(cut(s, (1, 1, 2, 1), (1, 3, 2, 3))).unwrap();
    assert_eq!(wb.cell_input(t, 1, 1), "=C1");
    assert_eq!(wb.cell_input(s, 1, 5), "=SUM(B1:C1)");
    assert_eq!(wb.value(s, 1, 5), Value::Number(5.0));
    // 別のシートへ切り取る: 行き先と元が同じ番地でも、行き先を指していた参照は #REF!
    set(&mut wb, t, 1, 3, "9");
    set(&mut wb, s, 2, 5, "=T!C1");
    wb.apply(paste(
        s,
        (1, 3, 2, 3),
        t,
        (1, 3, 1, 3),
        PasteKind::All,
        true,
    ))
    .unwrap();
    assert_eq!(wb.cell_input(s, 2, 5), "=#REF!");
    assert_eq!(wb.cell_input(t, 1, 3), "5");
}

#[test]
fn clipboard_overlapping_same_sheet() {
    let (mut wb, s, _) = book();
    for r in 1..=3 {
        set(&mut wb, s, r, 1, &r.to_string());
    }
    wb.apply(copy(s, (1, 1, 3, 1), (2, 1, 2, 1))).unwrap();
    let col: Vec<String> = (1..=4).map(|r| wb.cell_input(s, r, 1)).collect();
    assert_eq!(col, ["1", "1", "2", "3"]);
    wb.undo().unwrap();
    // 切り取りで重なる: A1:A3 を A2 へ。A1 は空になる
    set(&mut wb, s, 1, 2, "=A3");
    wb.apply(cut(s, (1, 1, 3, 1), (2, 1, 2, 1))).unwrap();
    let col: Vec<String> = (1..=4).map(|r| wb.cell_input(s, r, 1)).collect();
    assert_eq!(col, ["", "1", "2", "3"]);
    assert_eq!(wb.cell_input(s, 1, 2), "=A4");
}

#[test]
fn clipboard_copy_to_other_sheet() {
    let (mut wb, s, t) = book();
    set(&mut wb, s, 1, 1, "2");
    set(&mut wb, s, 1, 2, "=A1*3");
    set(&mut wb, s, 1, 3, "=T!A1");
    wb.apply(paste(
        s,
        (1, 1, 1, 3),
        t,
        (2, 2, 2, 2),
        PasteKind::All,
        false,
    ))
    .unwrap();
    assert_eq!(wb.cell_input(t, 2, 2), "2");
    // シート名の無い参照は貼り付け先のシートを指す（Excel と同じ）
    assert_eq!(wb.cell_input(t, 2, 3), "=B2*3");
    assert_eq!(wb.value(t, 2, 3), Value::Number(6.0));
    assert_eq!(wb.cell_input(t, 2, 4), "=T!B2");
}

#[test]
fn clipboard_merge_part_is_refused() {
    let (mut wb, s, _) = book();
    set(&mut wb, s, 1, 1, "x");
    set(&mut wb, s, 2, 1, "y");
    wb.apply(Edit::Merge {
        sheet: s,
        range: (1, 5, 1, 6),
    })
    .unwrap();
    let before = inputs(&wb, s);
    let e = wb.apply(copy(s, (1, 1, 2, 1), (1, 5, 1, 5))).unwrap_err();
    assert_eq!(e, "結合したセルの一部には貼り付けられません");
    let e = wb.apply(copy(s, (1, 1, 1, 1), (1, 6, 1, 6))).unwrap_err();
    assert_eq!(e, "結合したセルの一部には貼り付けられません");
    assert_eq!(inputs(&wb, s), before);
    assert_eq!(wb.merges(s), vec![(0, 4, 0, 5)]);
    // 1セルを結合の左上へは貼れる（結合は残る）
    wb.apply(copy(s, (1, 1, 1, 1), (1, 5, 1, 5))).unwrap();
    assert_eq!(wb.cell_input(s, 1, 5), "x");
    assert_eq!(wb.merges(s), vec![(0, 4, 0, 5)]);
    // 結合が全部入る範囲へは貼れて、結合は消える
    wb.apply(copy(s, (1, 1, 2, 2), (1, 5, 1, 5))).unwrap();
    assert_eq!(wb.merges(s), Vec::<(u32, u32, u32, u32)>::new());
    // 元の結合は一緒に貼られる
    wb.apply(Edit::Merge {
        sheet: s,
        range: (1, 1, 1, 2),
    })
    .unwrap();
    wb.apply(copy(s, (1, 1, 2, 2), (10, 1, 10, 1))).unwrap();
    assert!(wb.merges(s).contains(&(9, 0, 9, 1)));
    wb.undo().unwrap();
    assert!(!wb.merges(s).contains(&(9, 0, 9, 1)));
}

#[test]
fn clipboard_values_only_keeps_target_format() {
    let (mut wb, s, _) = book();
    set(&mut wb, s, 1, 1, "=1+2");
    set(&mut wb, s, 1, 2, "=\"a\"&\"b\"");
    set(&mut wb, s, 1, 3, "=1/0");
    set(&mut wb, s, 2, 1, "old");
    set(&mut wb, s, 2, 4, "gone");
    wb.apply(Edit::SetFormat {
        sheet: s,
        range: (2, 1, 2, 4),
        change: FormatChange {
            bold: Some(true),
            ..Default::default()
        },
    })
    .unwrap();
    wb.apply(paste(
        s,
        (1, 1, 1, 4),
        s,
        (2, 1, 2, 1),
        PasteKind::Values,
        false,
    ))
    .unwrap();
    assert_eq!(wb.cell_input(s, 2, 1), "3");
    assert_eq!(wb.value(s, 2, 1), Value::Number(3.0));
    assert_eq!(wb.cell_input(s, 2, 2), "ab");
    // エラーはエラーのまま（文字の "#DIV/0!" ではない）
    assert_eq!(wb.cell_input(s, 2, 3), "#DIV/0!");
    set(&mut wb, s, 5, 1, "=ISERROR(C2)");
    assert_eq!(wb.value(s, 5, 1), Value::Bool(true));
    // 元が空なら中身を消す
    assert_eq!(wb.cell_input(s, 2, 4), "");
    for c in 0..4 {
        assert!(wb.cell_style(s, 1, c).bold, "列 {c}");
    }
}

#[test]
fn clipboard_formats_only_keeps_target_content() {
    let (mut wb, s, _) = book();
    set(&mut wb, s, 1, 1, "x");
    wb.apply(Edit::SetFormat {
        sheet: s,
        range: (1, 1, 1, 1),
        change: FormatChange {
            bold: Some(true),
            fill: Some(Some(0xFF0000)),
            ..Default::default()
        },
    })
    .unwrap();
    set(&mut wb, s, 3, 3, "=1+1");
    wb.apply(paste(
        s,
        (1, 1, 1, 1),
        s,
        (3, 3, 3, 3),
        PasteKind::Formats,
        false,
    ))
    .unwrap();
    assert_eq!(wb.cell_input(s, 3, 3), "=1+1");
    assert_eq!(wb.value(s, 3, 3), Value::Number(2.0));
    let f = wb.cell_style(s, 2, 2);
    assert!(f.bold);
    assert_eq!(f.fill, Some(0xFF0000));
    // 元に戻すで書式も戻る
    wb.undo().unwrap();
    assert!(!wb.cell_style(s, 2, 2).bold);
    assert_eq!(wb.cell_input(s, 3, 3), "=1+1");
}

#[test]
fn clipboard_cut_needs_all_and_same_place_is_noop() {
    let (mut wb, s, _) = book();
    set(&mut wb, s, 1, 1, "1");
    let e = wb
        .apply(paste(
            s,
            (1, 1, 1, 1),
            s,
            (2, 2, 2, 2),
            PasteKind::Values,
            true,
        ))
        .unwrap_err();
    assert!(e.contains("切り取った"), "{e}");
    let n = wb.can_undo();
    let a = wb.apply(cut(s, (1, 1, 1, 1), (1, 1, 1, 1))).unwrap();
    assert!(a.cells.is_empty());
    assert_eq!(wb.can_undo(), n);
    assert_eq!(wb.cell_input(s, 1, 1), "1");
}

#[test]
fn clipboard_paste_is_one_undo_step() {
    let (mut wb, s, _) = book();
    set(&mut wb, s, 1, 1, "1");
    set(&mut wb, s, 1, 2, "=A1+1");
    set(&mut wb, s, 5, 1, "keep");
    let a = wb.apply(copy(s, (1, 1, 1, 2), (5, 1, 7, 2))).unwrap();
    assert_eq!(a.cells.len(), 6);
    assert_eq!(wb.value(s, 7, 2), Value::Number(2.0));
    let u = wb.undo().unwrap().unwrap();
    assert_eq!(u.cells, a.cells);
    assert_eq!(wb.cell_input(s, 5, 1), "keep");
    assert_eq!(wb.cell_input(s, 6, 1), "");
    assert_eq!(wb.cell_input(s, 7, 2), "");
    // 1つ前は「1」でなく A1+1 の入力
    assert_eq!(wb.cell_input(s, 1, 2), "=A1+1");
    let r = wb.redo().unwrap().unwrap();
    assert_eq!(r.cells, a.cells);
    assert_eq!(wb.cell_input(s, 6, 2), "=A6+1");
}

#[test]
fn clipboard_text_quotes_tabs_and_newlines() {
    let (mut wb, s, _) = book();
    set(&mut wb, s, 1, 1, "1.5");
    set(&mut wb, s, 1, 2, "=A1*2");
    set(&mut wb, s, 2, 1, "a\tb");
    set(&mut wb, s, 2, 2, "line1\nline2");
    set(&mut wb, s, 3, 1, "\"q\" x");
    set(&mut wb, s, 3, 2, "say \"hi\"");
    let t = wb.copy_text(s, (1, 1, 3, 2));
    assert_eq!(
        t,
        "1.5\t3\r\n\"a\tb\"\t\"line1\nline2\"\r\n\"\"\"q\"\" x\"\tsay \"hi\"\r\n"
    );
    // 列全体を選んでも使用範囲で切る
    assert_eq!(
        wb.copy_text(s, (1, 1, LAST_ROW, 1)).matches("\r\n").count(),
        3
    );
}

#[test]
fn clipboard_text_round_trip() {
    let (mut wb, s, t) = book();
    let vals = [
        "x",
        "a\tb",
        "l1\nl2",
        "\"q\"",
        "say \"hi\"",
        "",
        "12",
        "-3.5",
    ];
    for (i, v) in vals.iter().enumerate() {
        set(&mut wb, s, 1 + (i / 2) as i32, 1 + (i % 2) as i32, v);
    }
    let text = wb.copy_text(s, (1, 1, 4, 2));
    let e = wb.paste_text_edit(t, 3, 3, &text).unwrap();
    let a = wb.apply(e).unwrap();
    assert!(!a.cells.is_empty());
    for (i, v) in vals.iter().enumerate() {
        let (r, c) = (3 + (i / 2) as i32, 3 + (i % 2) as i32);
        assert_eq!(wb.cell_input(t, r, c), *v, "{i}");
    }
    assert_eq!(wb.value(t, 6, 4), Value::Number(-3.5));
    // 1歩で戻る
    wb.undo().unwrap();
    assert_eq!(wb.cell_input(t, 3, 3), "");
}

#[test]
fn clipboard_text_parse() {
    assert_eq!(parse_tsv(""), Vec::<Vec<String>>::new());
    assert_eq!(parse_tsv("a\tb\r\nc\n"), vec![vec!["a", "b"], vec!["c"]]);
    assert_eq!(parse_tsv("a\r\r\nb"), vec![vec!["a"], vec![""], vec!["b"]]);
    assert_eq!(parse_tsv("\t\n"), vec![vec!["", ""]]);
    assert_eq!(parse_tsv("\"a\tb\"\tc"), vec![vec!["a\tb", "c"]]);
    assert_eq!(parse_tsv("\"x\"\"y\"\n"), vec![vec!["x\"y"]]);
    assert_eq!(parse_tsv("\"l1\r\nl2\""), vec![vec!["l1\r\nl2"]]);
    // 閉じていない・閉じた後に文字が続く " は文字のまま
    assert_eq!(parse_tsv("\"ab\tc"), vec![vec!["\"ab", "c"]]);
    assert_eq!(parse_tsv("\"a\"b\tc"), vec![vec!["\"a\"b", "c"]]);
    // 囲みの中の `""` とタブ・改行。`"` で始まらない値は囲みとして読まない
    assert_eq!(
        parse_tsv("\"a\"\"\tb\"\tx\"\t\"\"\"\"\n"),
        vec![vec!["a\"\tb", "x\"", "\""]]
    );
}

#[test]
fn clipboard_text_is_user_input() {
    let (mut wb, s, _) = book();
    let e = wb.paste_text_edit(s, 1, 1, "2\t=A1*5\n0012\tTRUE").unwrap();
    wb.apply(e).unwrap();
    assert_eq!(wb.value(s, 1, 2), Value::Number(10.0));
    assert_eq!(wb.value(s, 2, 1), Value::Number(12.0));
    assert_eq!(wb.value(s, 2, 2), Value::Bool(true));
}

#[test]
fn clipboard_text_limits() {
    let (mut wb, s, _) = book();
    // シートの端: ちょうど収まる・1つはみ出す
    let e = wb.paste_text_edit(s, LAST_ROW - 1, 1, "a\nb").unwrap();
    wb.apply(e).unwrap();
    assert_eq!(wb.cell_input(s, LAST_ROW, 1), "b");
    let e = wb.paste_text_edit(s, LAST_ROW, 1, "a\nb").unwrap_err();
    assert!(e.contains("はみ出す"), "{e}");
    assert!(wb.paste_text_edit(s, 1, LAST_COL, "a\tb").is_err());
    assert!(wb.paste_text_edit(s, 1, LAST_COL - 1, "a\tb").is_ok());
    // セルの数: ちょうど上限は通り、1つ超えは断る
    let exact = "\n".repeat(PASTE_MAX_CELLS as usize);
    assert!(wb.paste_text_edit(s, 1, 1, &exact).is_ok());
    assert_eq!(parse_tsv(&exact).len() as u64, PASTE_MAX_CELLS);
    let over = exact + "x";
    assert_eq!(parse_tsv(&over).len() as u64, PASTE_MAX_CELLS + 1);
    let e = wb.paste_text_edit(s, 1, 1, &over).unwrap_err();
    assert!(e.contains("広すぎ"), "{e}");
}

#[test]
fn clipboard_text_into_merge_part_is_refused() {
    let (mut wb, s, _) = book();
    wb.apply(Edit::Merge {
        sheet: s,
        range: (1, 2, 2, 2),
    })
    .unwrap();
    assert!(wb.paste_text_edit(s, 2, 1, "a\tb").is_err());
    // 左上の1セルへは貼れる
    let e = wb.paste_text_edit(s, 1, 2, "z").unwrap();
    wb.apply(e).unwrap();
    assert_eq!(wb.cell_input(s, 1, 2), "z");
}

#[test]
fn clipboard_text_trims_only_over_limit_or_to_sheet_end() {
    let (mut wb, s, _) = book();
    set(&mut wb, s, 1, 1, "a");
    // ちょうど上限は選んだ範囲の空の値も書く
    let line = "\t".repeat(1023) + "\r\n";
    let want = format!("a{line}{}", line.repeat(1023));
    assert!(wb.copy_text(s, (1, 1, 1024, 1024)) == want);
    // 1つ超え（61681 x 17 = 上限 + 1）と行全体は使用範囲で切る
    assert_eq!(wb.copy_text(s, (1, 1, 61_681, 17)), "a\r\n");
    assert_eq!(wb.copy_text(s, (1, 1, 2, LAST_COL)), "a\r\n");
}

#[test]
fn clipboard_text_limit_counts_rows_times_columns() {
    let (wb, s, _) = book();
    let exact = "\t".to_string() + &"\n".repeat(PASTE_MAX_CELLS as usize / 2);
    assert!(wb.paste_text_edit(s, 1, 1, &exact).is_ok());
    // 61681 行 x 17 列 = 上限 + 1
    let over = "\t".repeat(16) + &"\n".repeat(61_681);
    let e = wb.paste_text_edit(s, 1, 1, &over).unwrap_err();
    assert!(e.contains("広すぎ"), "{e}");
}

#[test]
fn clipboard_text_merge_check_by_position() {
    let (mut wb, s, _) = book();
    wb.apply(Edit::Merge {
        sheet: s,
        range: (1, 2, 2, 2),
    })
    .unwrap();
    // 掛からない結合があっても貼れる
    assert!(wb.paste_text_edit(s, 5, 5, "a\tb").is_ok());
    // 左上でも2セル以上で結合の一部に掛かるなら断る。1セルでも左上でなければ断る
    assert!(wb.paste_text_edit(s, 1, 2, "a\tb").is_err());
    assert!(wb.paste_text_edit(s, 2, 2, "z").is_err());
}

#[test]
fn clipboard_save_writes_format_paste_and_values() {
    let bytes = read("preserve_parts.xlsx");
    let mut wb = open_xlsx_bytes(&bytes).unwrap();
    set(&mut wb, 0, 100, 1, "7");
    wb.apply(Edit::SetFormat {
        sheet: 0,
        range: (100, 1, 100, 1),
        change: FormatChange {
            bold: Some(true),
            ..Default::default()
        },
    })
    .unwrap();
    wb.apply(paste(
        0,
        (100, 1, 100, 1),
        0,
        (101, 1, 101, 1),
        PasteKind::Formats,
        false,
    ))
    .unwrap();
    // 書式の貼り付けも保存でき、開き直すと太字（SH-M5-1d）
    let out = save_xlsx_preserving(&bytes, &wb).unwrap();
    let back = open_xlsx_bytes(&out).unwrap();
    assert!(back.cell_style(0, 99, 0).bold);
    assert!(back.cell_style(0, 100, 0).bold);
    assert!(!back.cell_style(0, 101, 0).bold);
    // 書式を戻し、値だけ貼り付けたものも保存できる
    wb.undo().unwrap();
    wb.undo().unwrap();
    wb.apply(paste(
        0,
        (100, 1, 100, 1),
        0,
        (102, 1, 102, 1),
        PasteKind::Values,
        false,
    ))
    .unwrap();
    let out = save_xlsx_preserving(&bytes, &wb).unwrap();
    let back = open_xlsx_bytes(&out).unwrap();
    assert_eq!(back.value(0, 102, 1), Value::Number(7.0));
}

#[test]
fn clipboard_values_paste_saves_with_types() {
    let bytes = read("preserve_parts.xlsx");
    let mut wb = open_xlsx_bytes(&bytes).unwrap();
    set(&mut wb, 0, 100, 1, "=\"t\"&\"x\"");
    set(&mut wb, 0, 100, 2, "=1=1");
    set(&mut wb, 0, 100, 3, "=1/0");
    wb.apply(paste(
        0,
        (100, 1, 100, 3),
        0,
        (101, 1, 101, 1),
        PasteKind::Values,
        false,
    ))
    .unwrap();
    let out = save_xlsx_preserving(&bytes, &wb).unwrap();
    let mut back = open_xlsx_bytes(&out).unwrap();
    assert_eq!(back.cell_input(0, 101, 1), "tx");
    assert_eq!(back.value(0, 101, 1), Value::Text("tx".into()));
    assert_eq!(back.value(0, 101, 2), Value::Bool(true));
    assert_eq!(back.cell_input(0, 101, 3), "#DIV/0!");
    set(&mut back, 0, 102, 1, "=ISERROR(C101)");
    assert_eq!(back.value(0, 102, 1), Value::Bool(true));
}
