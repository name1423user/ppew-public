//! SH-M3-9a（PLAN sheets M3-T06、AC-018）: 枠の固定。
use ppew_sml::*;

fn read(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).unwrap()
}

fn freeze(sheet: u32, rows: i32, cols: i32) -> Edit {
    Edit::SetFreeze { sheet, rows, cols }
}

#[test]
fn freeze_reads_panes_from_file() {
    let wb = open_xlsx_bytes(&read("freeze_panes.xlsx")).unwrap();
    assert_eq!(wb.freeze_panes(0), (2, 1));
    assert_eq!(wb.freeze_panes(1), (3, 0));
    // 固定でない分割は固定なし
    assert_eq!(wb.freeze_panes(2), (0, 0));
    assert_eq!(wb.freeze_panes(9), (0, 0));
}

fn sheet_xml(b: &[u8], n: u32) -> String {
    use std::io::{Cursor, Read};
    let mut z = zip::ZipArchive::new(Cursor::new(b.to_vec())).unwrap();
    let mut s = String::new();
    z.by_name(&format!("xl/worksheets/sheet{n}.xml"))
        .unwrap()
        .read_to_string(&mut s)
        .unwrap();
    s
}

#[test]
fn freeze_set_undo_redo_and_save() {
    let orig = read("freeze_panes.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    let a = wb.apply(freeze(2, 4, 2)).unwrap();
    assert!(a.cells.is_empty());
    assert_eq!(wb.freeze_panes(2), (4, 2));
    assert!(wb.can_undo());
    // 固定でない分割（state="split"）を固定に置き換えて保存する
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    assert_eq!(open_xlsx_bytes(&out).unwrap().freeze_panes(2), (4, 2));
    assert!(sheet_xml(&out, 3).contains(
        r#"<sheetView workbookViewId="0"><pane xSplit="2" ySplit="4" topLeftCell="C5" activePane="bottomRight" state="frozen"/><selection pane="bottomRight" activeCell="C5" sqref="C5"/></sheetView>"#
    ));
    // 他のシートは元のまま
    assert_eq!(sheet_xml(&out, 1), sheet_xml(&orig, 1));
    // 解除も1歩
    wb.apply(freeze(2, 0, 0)).unwrap();
    assert_eq!(wb.freeze_panes(2), (0, 0));
    // 開いた時と同じに戻ったので保存できる
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), saved);
    wb.undo().unwrap();
    assert_eq!(wb.freeze_panes(2), (4, 2));
    wb.undo().unwrap();
    assert_eq!(wb.freeze_panes(2), (0, 0));
    assert_eq!(save_xlsx_preserving(&orig, &wb).unwrap(), saved);
    wb.redo().unwrap();
    assert_eq!(wb.freeze_panes(2), (4, 2));
    // 他のシートは変わらない
    assert_eq!(wb.freeze_panes(0), (2, 1));
}

#[test]
fn freeze_same_value_is_not_a_step() {
    let mut wb = open_xlsx_bytes(&read("freeze_panes.xlsx")).unwrap();
    wb.apply(freeze(0, 2, 1)).unwrap();
    assert!(!wb.can_undo());
}

#[test]
fn freeze_limits_exact_and_one_over() {
    let mut wb = open_xlsx_bytes(&read("freeze_panes.xlsx")).unwrap();
    wb.apply(freeze(2, 1_048_575, 16_383)).unwrap();
    assert_eq!(wb.freeze_panes(2), (1_048_575, 16_383));
    assert!(wb.apply(freeze(2, 1_048_576, 0)).is_err());
    assert!(wb.apply(freeze(2, 0, 16_384)).is_err());
    assert!(wb.apply(freeze(2, -1, 0)).is_err());
    assert!(wb.apply(freeze(2, 0, -1)).is_err());
    assert!(wb.apply(freeze(9, 1, 1)).is_err());
    // 断ったら何も変えない
    assert_eq!(wb.freeze_panes(2), (1_048_575, 16_383));
}

#[test]
fn freeze_survives_sheet_move_and_undo() {
    let mut wb = open_xlsx_bytes(&read("freeze_panes.xlsx")).unwrap();
    wb.apply(freeze(2, 5, 0)).unwrap();
    wb.apply(Edit::MoveSheet { sheet: 2, to: 0 }).unwrap();
    assert_eq!(wb.freeze_panes(0), (5, 0));
    wb.undo().unwrap();
    assert_eq!(wb.freeze_panes(2), (5, 0));
    wb.undo().unwrap();
    assert_eq!(wb.freeze_panes(2), (0, 0));
}

#[test]
fn freeze_save_replaces_pane_and_pane_selections() {
    let orig = read("freeze_panes.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    // 上2行・左1列 → 上1行だけ（topRight・bottomRight の選択は無くなった区画を指すので外す）
    wb.apply(freeze(0, 1, 0)).unwrap();
    // 上3行 → 解除
    wb.apply(freeze(1, 0, 0)).unwrap();
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    let back = open_xlsx_bytes(&out).unwrap();
    assert_eq!(back.freeze_panes(0), (1, 0));
    assert_eq!(back.freeze_panes(1), (0, 0));
    assert_eq!(back.freeze_panes(2), (0, 0));
    let s1 = sheet_xml(&out, 1);
    assert!(s1.contains(
        r#"<sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/><selection pane="bottomLeft" activeCell="A2" sqref="A2"/></sheetView>"#
    ), "{s1}");
    assert!(sheet_xml(&out, 2).contains(r#"<sheetView workbookViewId="0"></sheetView>"#));
    assert_eq!(sheet_xml(&out, 3), sheet_xml(&orig, 3));
}

/// sheetViews の無いシート・`<sheetView/>` だけのシート・sheetView が2つのシート。
fn views_book(view: &str) -> Vec<u8> {
    use std::io::{Cursor, Read, Write};
    let mut zin = zip::ZipArchive::new(Cursor::new(read("freeze_panes.xlsx"))).unwrap();
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        if name == "xl/worksheets/sheet3.xml" {
            let s = String::from_utf8(data).unwrap();
            let a = s.find("<sheetViews>").unwrap();
            let b = s.find("</sheetViews>").unwrap() + "</sheetViews>".len();
            data = format!("{}{view}{}", &s[..a], &s[b..]).into_bytes();
        }
        zout.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zout.write_all(&data).unwrap();
    }
    zout.finish().unwrap().into_inner()
}

#[test]
fn freeze_save_without_sheet_views_and_empty_sheet_view() {
    for (view, want) in [
        (
            "",
            r#"<sheetViews><sheetView workbookViewId="0"><pane ySplit="2" topLeftCell="A3" activePane="bottomLeft" state="frozen"/><selection pane="bottomLeft" activeCell="A3" sqref="A3"/></sheetView></sheetViews><sheetData>"#,
        ),
        (
            r#"<sheetViews><sheetView tabSelected="1" workbookViewId="0"/></sheetViews>"#,
            r#"<sheetViews><sheetView tabSelected="1" workbookViewId="0"><pane ySplit="2" topLeftCell="A3" activePane="bottomLeft" state="frozen"/><selection pane="bottomLeft" activeCell="A3" sqref="A3"/></sheetView></sheetViews><sheetData>"#,
        ),
    ] {
        let orig = views_book(view);
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        wb.apply(freeze(2, 2, 0)).unwrap();
        let out = save_xlsx_preserving(&orig, &wb).unwrap();
        assert!(sheet_xml(&out, 3).contains(want), "{}", sheet_xml(&out, 3));
        assert_eq!(open_xlsx_bytes(&out).unwrap().freeze_panes(2), (2, 0));
    }
}

#[test]
fn freeze_save_two_sheet_views_is_unsupported() {
    let orig = views_book(
        r#"<sheetViews><sheetView workbookViewId="0"/><sheetView workbookViewId="1"/></sheetViews>"#,
    );
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.apply(freeze(2, 1, 1)).unwrap();
    match save_xlsx_preserving(&orig, &wb) {
        Err(SaveError::Unsupported(m)) => assert!(m.contains("枠の固定"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn freeze_save_two_sheet_views_elements_is_unsupported() {
    let orig = views_book(concat!(
        r#"<sheetViews><sheetView workbookViewId="0"/></sheetViews>"#,
        r#"<sheetViews><sheetView workbookViewId="0"/></sheetViews>"#
    ));
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.apply(freeze(2, 1, 1)).unwrap();
    match save_xlsx_preserving(&orig, &wb) {
        Err(SaveError::Unsupported(m)) => assert!(m.contains("枠の固定"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn freeze_save_keeps_selection_without_pane() {
    // 区画を指さない <selection> は残す
    let orig = views_book(
        r#"<sheetViews><sheetView workbookViewId="0"><selection activeCell="B2" sqref="B2"/></sheetView></sheetViews>"#,
    );
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.apply(freeze(2, 2, 0)).unwrap();
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    let s = sheet_xml(&out, 3);
    assert!(
        s.contains(r#"<selection activeCell="B2" sqref="B2"/></sheetView>"#),
        "{s}"
    );
    assert!(s.contains(r#"state="frozen"/>"#), "{s}");
}
