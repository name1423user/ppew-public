//! POC-002: 往復保存。IronCalc が保持しない部品・要素が、保存後も元のまま残ること。
#![allow(clippy::disallowed_methods)]

use ppew_core::package::{Limits, open_package_bytes};
use ppew_sml::{open_xlsx_bytes, save_xlsx_preserving};
use std::collections::BTreeMap;

fn fixture() -> Vec<u8> {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/preserve_parts.xlsx"
    );
    std::fs::read(p).expect("見本を読めない")
}

/// 部品名 → 中身。
fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).expect("開けない");
    let names: Vec<String> = pkg.part_names().map(str::to_string).collect();
    names
        .into_iter()
        .map(|n| {
            let d = pkg.read_part(&n).expect("部品を読めない");
            (n, d)
        })
        .collect()
}

/// `PPEW_DUMP_TMP=<フォルダ>` があるとき、編集後の出力をそこへ書く（scripts/check_xlsx_external.py 用）。
fn dump(name: &str, bytes: &[u8]) {
    if let Some(d) = std::env::var_os("PPEW_DUMP_TMP") {
        std::fs::write(std::path::Path::new(&d).join(name), bytes).expect("書き出せない");
    }
}

const SHEET1: &str = "/xl/worksheets/sheet1.xml";

#[test]
fn unchanged_save_keeps_every_part_byte_for_byte() {
    let orig = fixture();
    let wb = open_xlsx_bytes(&orig).expect("開けない");
    let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
    assert_eq!(parts(&orig), parts(&out));
}

#[test]
fn editing_one_cell_changes_only_that_sheet() {
    let orig = fixture();
    let mut wb = open_xlsx_bytes(&orig).expect("開けない");
    wb.set_input(0, 1, 1, "42").expect("入力できない");
    let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
    dump("edit_one_cell.xlsx", &out);
    let (a, b) = (parts(&orig), parts(&out));
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (name, data) in &a {
        if name != SHEET1 {
            assert_eq!(Some(data), b.get(name), "{name} が変わった");
        }
    }
    let new = r#"<c r="A1"><v>42</v></c>"#;
    let xml = String::from_utf8(b[SHEET1].clone()).expect("UTF-8");
    assert!(xml.contains(new), "{xml}");
    // 同じシートの他の要素と他のセルは元のまま（A1 だけが違う）。
    let old = String::from_utf8(a[SHEET1].clone()).expect("UTF-8");
    // 依存する A2（=A1*2）の保存値だけ 20 -> 84 に更新される。
    let back = xml
        .replace(new, r#"<c r="A1"><v>10</v></c>"#)
        .replace("<f>A1*2</f><v>84</v>", "<f>A1*2</f><v>20</v>");
    assert_eq!(back, old);
    // 保存したものを開き直せる。
    let again = open_xlsx_bytes(&out).expect("開き直せない");
    assert_eq!(again.formula_cells().len(), 1);
}

#[test]
fn preserved_parts_survive_edits() {
    let orig = fixture();
    let mut wb = open_xlsx_bytes(&orig).expect("開けない");
    // 既存セルの置き換え・文字列・新しい行・新しい列。
    wb.set_input(0, 1, 2, "a<b&c").expect("入力できない");
    wb.set_input(0, 5, 3, "=A1+1").expect("入力できない");
    wb.set_input(0, 2, 3, "true").expect("入力できない");
    let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
    dump("edit_inputs.xlsx", &out);
    let b = parts(&out);
    let xml = String::from_utf8(b[SHEET1].clone()).expect("UTF-8");
    for kept in [
        "<dataValidations count=\"1\">",
        "<conditionalFormatting sqref=\"A1:A2\">",
        "<drawing r:id=\"rId1\"/>",
    ] {
        assert!(xml.contains(kept), "{kept} が消えた: {xml}");
    }
    assert!(xml.contains("a&lt;b&amp;c"), "{xml}");
    assert!(
        xml.contains(r#"<row r="5"><c r="C5"><f>A1+1</f><v>11</v></c></row>"#),
        "{xml}"
    );
    assert!(xml.contains(r#"<c r="C2" t="b"><v>1</v></c>"#), "{xml}");
    // IronCalc が保持しない部品は全て元と同じバイト。
    let a = parts(&orig);
    for name in [
        "/xl/charts/chart1.xml",
        "/xl/drawings/drawing1.xml",
        "/xl/drawings/_rels/drawing1.xml.rels",
        "/xl/worksheets/_rels/sheet1.xml.rels",
        "/xl/vbaProject.bin",
        "/xl/workbook.xml",
        "/xl/styles.xml",
        "/xl/sharedStrings.xml",
        "/xl/worksheets/sheet2.xml",
    ] {
        assert!(a.contains_key(name), "見本に {name} が無い");
        assert_eq!(a.get(name), b.get(name), "{name} が変わった");
    }
    // 開き直せて、数式がある。
    let again = open_xlsx_bytes(&out).expect("開き直せない");
    assert!(again.formula_cells().iter().any(|c| c.formula == "=A1+1"));
}

#[test]
fn recalculated_formula_values_are_written_back() {
    let orig = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/calc_basic.xlsx"
    ))
    .expect("見本を読めない");
    let mut wb = open_xlsx_bytes(&orig).expect("開けない");
    // A1=10,B1=3 -> A1=-1,B1=0: A2=-1(数), D2=#DIV/0!(数->エラー), B3="small"(文字列),
    // D9=FALSE(真偽), A3=SUM=-1, E2(1/0)は変わらず元のまま。
    wb.set_input(0, 1, 1, "-1").expect("入力できない");
    wb.set_input(0, 1, 2, "0").expect("入力できない");
    let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
    dump("recalc.xlsx", &out);
    let xml = String::from_utf8(parts(&out)[SHEET1].clone()).expect("UTF-8");
    for want in [
        r#"<c r="A2"><f>A1+B1</f><v>-1</v></c>"#,
        r#"<c r="D2" t="e"><f>A1/B1</f><v>#DIV/0!</v></c>"#,
        r#"<c r="B3" t="str"><f>IF(A1&gt;B1,"big","small")</f><v>small</v></c>"#,
        r#"<c r="D9" t="b"><f>A1&gt;B1</f><v>0</v></c>"#,
        r#"<c r="E2" t="e"><f>1/0</f><v>#DIV/0!</v></c>"#,
    ] {
        assert!(xml.contains(want), "{want} が無い: {xml}");
    }
    // 値が変わらない数式セルは元のバイトのまま（A8 は文字列 "two"）。
    let old = String::from_utf8(parts(&orig)[SHEET1].clone()).expect("UTF-8");
    let a8 = r#"<c r="A8" t="str"><f>VLOOKUP(2,A5:B7,2,FALSE)</f><v>two</v></c>"#;
    assert!(old.contains(a8) && xml.contains(a8));
}

// ---- SH-M5-1a 列の幅・行の高さ・非表示の保存 ----

use ppew_sml::{Edit, Workbook, save_xlsx_preserving_with_heights};

fn read_fixture(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).expect("見本を読めない")
}

fn sheet_xml(bytes: &[u8]) -> String {
    String::from_utf8(parts(bytes)[SHEET1].clone()).expect("UTF-8")
}

fn apply(wb: &mut Workbook, e: Edit) {
    wb.apply(e).expect("操作できない");
}

fn width(first: i32, last: i32, width: f64) -> Edit {
    Edit::SetColumnWidth {
        sheet: 0,
        first,
        last,
        width,
    }
}

fn height(first: i32, last: i32, height: f64) -> Edit {
    Edit::SetRowHeight {
        sheet: 0,
        first,
        last,
        height,
    }
}

fn hide_cols(first: i32, last: i32, hidden: bool) -> Edit {
    Edit::HideColumns {
        sheet: 0,
        first,
        last,
        hidden,
    }
}

fn hide_rows(first: i32, last: i32, hidden: bool) -> Edit {
    Edit::HideRows {
        sheet: 0,
        first,
        last,
        hidden,
    }
}

type Layout = (Vec<(u32, f64)>, Vec<(u32, f64)>, Vec<u32>);

/// 表示に使う幅・高さ・手で決めた行（保存して開き直しても同じであるべきもの）。
fn layout(wb: &Workbook) -> Layout {
    (wb.col_widths(0), wb.row_heights(0), wb.fixed_rows(0))
}

const STYLE_COLS: &str =
    r#"<cols><col min="2" max="3" width="20.7109375" customWidth="1"/></cols>"#;

#[test]
fn layout_save_rewrites_only_cols_and_row_attributes() {
    let orig = read_fixture("style_basic.xlsx");
    let mut wb = open_xlsx_bytes(&orig).expect("開けない");
    apply(&mut wb, width(3, 3, 12.0)); // B:C の範囲を分ける
    apply(&mut wb, hide_cols(5, 5, true)); // 設定の無い列
    apply(&mut wb, height(2, 2, 40.0)); // 手で決めた高さを変える
    apply(&mut wb, hide_rows(3, 3, true)); // 属性の無い行
    apply(&mut wb, height(6, 6, 25.5)); // <row> の無い行（中身の後ろ）
    let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
    dump("layout_edit.xlsx", &out);
    let (a, b) = (parts(&orig), parts(&out));
    for (name, data) in &a {
        if name != SHEET1 {
            assert_eq!(Some(data), b.get(name), "{name} が変わった");
        }
    }
    let xml = sheet_xml(&out);
    let cols = concat!(
        r#"<cols><col min="2" max="2" width="20.7109375" customWidth="1"/>"#,
        r#"<col min="3" max="3" width="12.7109375" customWidth="1"/>"#,
        r#"<col min="5" max="5" width="9.140625" hidden="1"/></cols>"#
    );
    assert!(xml.contains(cols), "{xml}");
    let rows = [
        (
            r#"<row r="2" ht="40" customHeight="1">"#,
            r#"<row r="2" ht="30" customHeight="1">"#,
        ),
        (r#"<row r="3" hidden="1">"#, r#"<row r="3">"#),
        (
            r#"<row r="6" ht="25.5" customHeight="1"/></sheetData>"#,
            "</sheetData>",
        ),
    ];
    let mut back = xml.replace(cols, STYLE_COLS);
    for (new, old) in rows {
        assert!(xml.contains(new), "{new} が無い: {xml}");
        back = back.replace(new, old);
    }
    assert_eq!(back, sheet_xml(&orig), "変えた所のほかが変わった");
    // 開き直すと同じ幅・高さ・非表示。
    let again = open_xlsx_bytes(&out).expect("開き直せない");
    assert_eq!(layout(&again), layout(&wb));
    assert_eq!(
        again.col_widths(0),
        vec![(1, 145.0), (2, 89.0), (4, 0.0)],
        "B=20 字・C=12 字（×7+5 px）・E は非表示"
    );
    assert_eq!(again.fixed_rows(0), vec![1, 2, 5]);
    // 全部元に戻すと全部品が元のバイト。
    for _ in 0..5 {
        wb.undo().expect("戻せない");
    }
    assert_eq!(
        parts(&save_xlsx_preserving(&orig, &wb).expect("保存できない")),
        a
    );
}

#[test]
fn column_width_is_saved_with_padding_like_excel() {
    // Excel の既定 8.43 字はファイルに 9.140625 で書かれ、64px で表示される（ECMA-376 Part 1 18.3.1.13）。
    let orig = fixture();
    let mut wb = open_xlsx_bytes(&orig).expect("開けない");
    apply(&mut wb, width(1, 1, 8.43));
    apply(&mut wb, width(2, 2, 10.0));
    let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
    let xml = sheet_xml(&out);
    assert!(
        xml.contains(concat!(
            r#"<cols><col min="1" max="1" width="9.140625" customWidth="1"/>"#,
            r#"<col min="2" max="2" width="10.7109375" customWidth="1"/></cols>"#
        )),
        "{xml}"
    );
    let again = open_xlsx_bytes(&out).expect("開き直せない");
    assert_eq!(
        again.col_widths(0),
        vec![(1, 75.0)],
        "A は既定の 64px、B=10 字は 75px"
    );
    assert_eq!(layout(&again), layout(&wb));
}

#[test]
fn layout_save_merges_adjacent_equal_columns() {
    let orig = read_fixture("style_basic.xlsx");
    let mut wb = open_xlsx_bytes(&orig).expect("開けない");
    // 画面の 20 字はファイルの 20.7109375（B:C と同じ）
    apply(&mut wb, width(4, 5, 20.0));
    let xml = sheet_xml(&save_xlsx_preserving(&orig, &wb).expect("保存できない"));
    assert!(
        xml.contains(r#"<cols><col min="2" max="5" width="20.7109375" customWidth="1"/></cols>"#),
        "{xml}"
    );
    // 真ん中を隠すと分かれ、再表示すると1つに戻る。
    apply(&mut wb, hide_cols(3, 4, true));
    let xml = sheet_xml(&save_xlsx_preserving(&orig, &wb).expect("保存できない"));
    assert!(
        xml.contains(concat!(
            r#"<cols><col min="2" max="2" width="20.7109375" customWidth="1"/>"#,
            r#"<col min="3" max="4" width="20.7109375" customWidth="1" hidden="1"/>"#,
            r#"<col min="5" max="5" width="20.7109375" customWidth="1"/></cols>"#
        )),
        "{xml}"
    );
    apply(&mut wb, hide_cols(3, 4, false));
    let xml = sheet_xml(&save_xlsx_preserving(&orig, &wb).expect("保存できない"));
    assert!(
        xml.contains(r#"<cols><col min="2" max="5" width="20.7109375" customWidth="1"/></cols>"#),
        "{xml}"
    );
    for _ in 0..3 {
        wb.undo().expect("戻せない");
    }
    assert_eq!(
        parts(&save_xlsx_preserving(&orig, &wb).expect("保存できない")),
        parts(&orig)
    );
}

#[test]
fn layout_save_inserts_cols_before_sheet_data_and_rows_in_place() {
    let orig = fixture(); // preserve_parts: <cols> が無い
    let mut wb = open_xlsx_bytes(&orig).expect("開けない");
    apply(&mut wb, width(1, 1, 15.25));
    apply(&mut wb, hide_rows(2, 2, true));
    apply(&mut wb, hide_rows(1, 1, true));
    apply(&mut wb, height(1, 1, 18.75)); // 隠したまま高さも決める
    let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
    dump("layout_insert.xlsx", &out);
    let xml = sheet_xml(&out);
    let back = xml
        .replace(
            r#"<cols><col min="1" max="1" width="15.9609375" customWidth="1"/></cols><sheetData>"#,
            "<sheetData>",
        )
        .replace(
            r#"<row r="1" ht="18.75" customHeight="1" hidden="1">"#,
            r#"<row r="1">"#,
        )
        .replace(r#"<row r="2" hidden="1">"#, r#"<row r="2">"#);
    assert_eq!(back, sheet_xml(&orig), "{xml}");
    let again = open_xlsx_bytes(&out).expect("開き直せない");
    assert_eq!(layout(&again), layout(&wb));
    assert_eq!(again.fixed_rows(0), vec![0, 1]);
    assert_eq!(again.cell_text(0, 1, 1), "10", "隠した行の中身は残る");
}

#[test]
fn layout_save_limits_exact() {
    let orig = fixture();
    let mut wb = open_xlsx_bytes(&orig).expect("開けない");
    apply(&mut wb, width(2, 2, ppew_sml::COL_WIDTH_MAX));
    apply(&mut wb, height(3, 3, ppew_sml::ROW_HEIGHT_MAX));
    apply(&mut wb, hide_cols(16_384, 16_384, true));
    apply(&mut wb, hide_rows(1_048_576, 1_048_576, true));
    // 1つ超えは操作で断る（保存まで来ない）。
    assert!(
        wb.apply(width(2, 2, ppew_sml::COL_WIDTH_MAX + 0.01))
            .is_err()
    );
    assert!(
        wb.apply(height(2, 2, ppew_sml::ROW_HEIGHT_MAX + 0.01))
            .is_err()
    );
    assert!(wb.apply(hide_cols(16_385, 16_385, true)).is_err());
    assert!(wb.apply(hide_rows(1_048_577, 1_048_577, true)).is_err());
    let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
    dump("layout_limits.xlsx", &out);
    let xml = sheet_xml(&out);
    for want in [
        r#"<cols><col min="2" max="2" width="255.7109375" customWidth="1"/>"#,
        r#"<col min="16384" max="16384" width="9.140625" hidden="1"/></cols>"#,
        r#"<row r="3" ht="409" customHeight="1"/>"#,
        r#"<row r="1048576" hidden="1"/></sheetData>"#,
    ] {
        assert!(xml.contains(want), "{want} が無い: {xml}");
    }
    let again = open_xlsx_bytes(&out).expect("開き直せない");
    assert_eq!(layout(&again), layout(&wb));
    assert_eq!(again.col_widths(0)[0], (1, 1790.0));
    assert!(again.row_heights(0).contains(&(2, 409.0 * 96.0 / 72.0)));
}

#[test]
fn layout_save_with_format_change() {
    let orig = read_fixture("style_basic.xlsx");
    let mut wb = open_xlsx_bytes(&orig).expect("開けない");
    apply(&mut wb, width(3, 3, 12.0));
    apply(
        &mut wb,
        Edit::SetFormat {
            sheet: 0,
            range: (1, 1, 1, 1),
            change: ppew_sml::FormatChange {
                bold: Some(false),
                ..Default::default()
            },
        },
    );
    // 幅と書式を一緒に保存できる（SH-M5-1d）。A1 は太字を外すと元の xf 0 と同じ（s を書かない）
    let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
    let again = open_xlsx_bytes(&out).expect("開き直せない");
    assert_eq!(layout(&again), layout(&wb));
    assert!(!again.cell_style(0, 0, 0).bold);
    assert!(
        sheet_xml(&out).contains(r#"<c r="A1" t="inlineStr">"#),
        "{}",
        sheet_xml(&out)
    );
    let mut wb = open_xlsx_bytes(&orig).expect("開けない");
    apply(&mut wb, hide_rows(2, 2, true));
    apply(
        &mut wb,
        Edit::InsertRows {
            sheet: 0,
            at: 1,
            count: 1,
        },
    );
    // 行の挿入は保存できる（SH-M5-1c）。隠した行も一緒に動く。
    let out = save_xlsx_preserving(&orig, &wb).expect("保存できない");
    let again = open_xlsx_bytes(&out).expect("開き直せない");
    assert_eq!(layout(&again), layout(&wb));
    assert!(
        sheet_xml(&out).contains(r#"<row r="3" ht="30" customHeight="1" hidden="1">"#),
        "{}",
        sheet_xml(&out)
    );
}

#[test]
fn layout_save_auto_heights_only_on_edited_rows() {
    let orig = read_fixture("style_basic.xlsx");
    // 編集が無ければ、画面の広げた高さを渡しても全部品が元のバイト（B1 は 14pt で ht が無い）。
    let wb = open_xlsx_bytes(&orig).expect("開けない");
    let grown = [(0, 0, 27.0), (0, 1, 60.0), (0, 2, 30.0)];
    let out = save_xlsx_preserving_with_heights(&orig, &wb, &grown).expect("保存できない");
    assert_eq!(parts(&out), parts(&orig));
    // 1 行目と 2 行目（手で決めた高さ）を編集: 1 行目だけ ht を customHeight なしで書く。
    let mut wb = open_xlsx_bytes(&orig).expect("開けない");
    wb.set_input(0, 1, 3, "6").expect("入力できない");
    wb.set_input(0, 2, 1, "2").expect("入力できない");
    let out = save_xlsx_preserving_with_heights(&orig, &wb, &grown).expect("保存できない");
    dump("layout_auto.xlsx", &out);
    let xml = sheet_xml(&out);
    assert!(xml.contains(r#"<row r="1" ht="20.25">"#), "{xml}");
    assert!(
        xml.contains(r#"<row r="2" ht="30" customHeight="1">"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<row r="3">"#),
        "編集していない行は書かない: {xml}"
    );
    let again = open_xlsx_bytes(&out).expect("開き直せない");
    assert_eq!(
        again.fixed_rows(0),
        vec![1],
        "自動の高さは手で決めた扱いにならない"
    );
    assert!(again.row_heights(0).contains(&(0, 27.0)));
}

// ---- SH-M5-6b 実物の見本（AC-004・023・024・030）。PPEW_FIXTURES が無ければ飛ばす ----
// 失敗の文言には見本の名前・中身を出さない（名前順の番号・部品名・番地だけ）。

mod real {
    use super::parts;
    use ppew_sml::{
        CacheSource, CsvEncoding, CsvOptions, Edit, Subtotal, Value, Workbook, open_bytes,
        open_csv_bytes, save_xlsx_preserving,
    };
    use std::collections::{BTreeSet, HashSet};
    use std::path::{Path, PathBuf};

    /// 拡張子が `ext` の見本（名前順）。None は PPEW_FIXTURES なし。探し方は calc_match と同じ。
    fn samples(ext: &str) -> Option<Vec<PathBuf>> {
        let Some(dir) = std::env::var_os("PPEW_FIXTURES") else {
            println!("PPEW_FIXTURES が無いので飛ばす");
            return None;
        };
        let dir = PathBuf::from(dir);
        let dir = if dir.join("sheets").is_dir() {
            dir.join("sheets")
        } else {
            dir
        };
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        files.retain(|p| p.extension().is_some_and(|e| e == ext));
        files.sort();
        Some(files)
    }

    fn read(path: &Path, what: &str) -> Vec<u8> {
        let Ok(b) = std::fs::read(path) else {
            panic!("{what}: 読めない");
        };
        b
    }

    fn open(bytes: &[u8], what: &str) -> Workbook {
        let Ok(wb) = open_bytes(bytes) else {
            panic!("{what}: 開けない");
        };
        wb
    }

    fn save(orig: &[u8], wb: &Workbook, what: &str) -> Vec<u8> {
        let Ok(out) = save_xlsx_preserving(orig, wb) else {
            panic!("{what}: 保存できない");
        };
        out
    }

    /// 中身が違う（片方にしか無いものを含む）部品の名前。
    fn changed(a: &[u8], b: &[u8]) -> Vec<String> {
        let (a, b) = (parts(a), parts(b));
        let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        keys.into_iter()
            .filter(|k| a.get(*k) != b.get(*k))
            .cloned()
            .collect()
    }

    fn same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => {
                (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.0)
            }
            _ => a == b,
        }
    }

    fn formulas(wb: &Workbook) -> Vec<(u32, i32, i32, String)> {
        let cells = wb.formula_cells().into_iter();
        cells.map(|c| (c.sheet, c.row, c.col, c.formula)).collect()
    }

    fn formula_positions(wb: &Workbook) -> HashSet<(u32, i32, i32)> {
        formulas(wb).into_iter().map(|f| (f.0, f.1, f.2)).collect()
    }

    /// 使用範囲の番地（`a` と `b` の広い方）。
    fn cells(a: &Workbook, b: &Workbook) -> Vec<(u32, i32, i32)> {
        let mut out = Vec::new();
        for s in 0..a.sheet_names().len() as u32 {
            let ((r1, c1), (r2, c2)) = (a.sheet_dims(s), b.sheet_dims(s));
            for r in 1..=r1.max(r2) {
                out.extend((1..=c1.max(c2)).map(|c| (s, r, c)));
            }
        }
        out
    }

    /// `<sheetData>` の前と後ろ。
    fn outside_sheet_data(xml: &[u8]) -> Option<(String, String)> {
        let s = std::str::from_utf8(xml).ok()?;
        let a = s.find("<sheetData")?;
        let end = "</sheetData>";
        let b = match s.find(end) {
            Some(i) => i + end.len(),
            None => a + s[a..].find('>')? + 1,
        };
        Some((s[..a].into(), s[b..].into()))
    }

    /// AC-024: (a) 何も変えない保存は全部品が同じ (b) 1か所足した保存は、ワークシート以外の部品と
    /// `<sheetData>` の外が同じで、他のセルと式が変わらない。
    #[test]
    fn real_books_round_trip_unchanged_and_with_one_edit() {
        let (Some(xlsx), Some(xlsm)) = (samples("xlsx"), samples("xlsm")) else {
            return;
        };
        assert!(xlsx.len() >= 10, ".xlsx が {} 個", xlsx.len());
        for (i, path) in xlsx.iter().chain(&xlsm).enumerate() {
            let what = format!("{i}番目");
            let orig = read(path, &what);
            let mut wb = open(&orig, &what);
            let out = save(&orig, &wb, &what);
            let diff = changed(&orig, &out);
            assert!(diff.is_empty(), "{what} 無編集: {diff:?}");

            let row = wb.sheet_dims(0).0 + 2;
            let typed = wb.set_input(0, row, 1, "12345").is_ok();
            assert!(typed, "{what}: 入力できない");
            let out = save(&orig, &wb, &what);
            let (a, b) = (parts(&orig), parts(&out));
            assert!(a.keys().eq(b.keys()), "{what}: 部品の並びが変わった");
            for name in changed(&orig, &out) {
                assert!(
                    name.starts_with("/xl/worksheets/sheet"),
                    "{what}: {name} が変わった"
                );
                let before = outside_sheet_data(&a[&name]);
                assert!(
                    before.is_some() && before == outside_sheet_data(&b[&name]),
                    "{what}: {name} の sheetData の外が変わった"
                );
            }
            let base = open(&orig, &what);
            let again = open(&out, &what);
            assert!(
                base.sheet_names() == again.sheet_names(),
                "{what}: シート名"
            );
            assert!(base.warnings() == again.warnings(), "{what}: 警告");
            assert!(formulas(&base) == formulas(&again), "{what}: 式が変わった");
            let formula = formula_positions(&base);
            let diff: Vec<_> = cells(&base, &again)
                .into_iter()
                .filter(|&(s, r, c)| {
                    (s, r, c) != (0, row, 1)
                        && !formula.contains(&(s, r, c))
                        && base.value(s, r, c) != again.value(s, r, c)
                })
                .collect();
            assert!(
                diff.is_empty(),
                "{what}: 違うセル {} 個、最初 {:?}",
                diff.len(),
                diff.first()
            );
            assert!(
                again.value(0, row, 1) == Value::Number(12345.0),
                "{what}: 足した値"
            );
        }
    }

    /// AC-030: .xlsm は編集して保存しても vbaProject と関係・内容の種類が残る。
    /// 「実行されない」は実行する仕組みが無いことによる（テストでは判定しない）。
    #[test]
    fn real_xlsm_keeps_the_macro_project() {
        let Some(files) = samples("xlsm") else { return };
        assert!(files.len() >= 2, ".xlsm が {} 個", files.len());
        for (i, path) in files.iter().enumerate() {
            let what = format!("{i}番目");
            let orig = read(path, &what);
            let mut wb = open(&orig, &what);
            let row = wb.sheet_dims(0).0 + 2;
            let typed = wb.set_input(0, row, 1, "1").is_ok();
            assert!(typed, "{what}: 入力できない");
            let out = save(&orig, &wb, &what);
            let (a, b) = (parts(&orig), parts(&out));
            for name in [
                "/xl/vbaProject.bin",
                "/xl/_rels/workbook.xml.rels",
                "/[Content_Types].xml",
            ] {
                assert!(a.contains_key(name), "{what}: {name} が無い");
                assert!(a.get(name) == b.get(name), "{what}: {name} が変わった");
            }
            let types = String::from_utf8_lossy(&b["/[Content_Types].xml"]);
            assert!(
                types.contains("macroEnabled") && types.contains("vbaProject"),
                "{what}: 内容の種類"
            );
        }
    }

    /// sharedStrings の文字（ふりがなは除く）。
    fn shared_strings(xml: &str) -> HashSet<String> {
        let mut out = HashSet::new();
        for si in xml.split("<si>").skip(1) {
            let mut rest = si.split("</si>").next().unwrap_or_default().to_string();
            while let Some(a) = rest.find("<rPh") {
                let Some(b) = rest[a..].find("</rPh>") else {
                    break;
                };
                rest.replace_range(a..a + b + "</rPh>".len(), "");
            }
            let mut text = String::new();
            for t in rest.split("</t>") {
                let Some(open) = t.rfind("<t>").or_else(|| t.rfind("<t ")) else {
                    continue;
                };
                let body = t[open..].split_once('>').map_or("", |x| x.1);
                text.push_str(&quick_xml::escape::unescape(body).unwrap_or_default());
            }
            out.insert(text);
        }
        out
    }

    /// AC-004: .xls は同じ名前の .xlsx と同じ文字・数値になる。.xlsm の文字はファイルの中の文字列。
    #[test]
    fn real_xls_and_xlsm_show_the_right_text() {
        let (Some(xls), Some(xlsm)) = (samples("xls"), samples("xlsm")) else {
            return;
        };
        assert!(xls.len() >= 3, ".xls が {} 個", xls.len());
        assert!(xlsm.len() >= 2, ".xlsm が {} 個", xlsm.len());
        for (i, path) in xls.iter().enumerate() {
            let what = format!(".xls {i}番目");
            let a = open(&read(path, &what), &what);
            let b = open(&read(&path.with_extension("xlsx"), &what), &what);
            assert!(a.sheet_names() == b.sheet_names(), "{what}: シート名");
            assert!(
                a.warnings().iter().any(|w| w.contains("別名保存")),
                "{what}: 別名保存の案内"
            );
            let diff: Vec<_> = cells(&a, &b)
                .into_iter()
                .filter(|&(s, r, c)| match (a.value(s, r, c), b.value(s, r, c)) {
                    // .xls はエラー値を文字として取り込む
                    (Value::Text(x), Value::Error(y)) => x != y,
                    (x, y) => !same(&x, &y),
                })
                .collect();
            assert!(
                diff.is_empty(),
                "{what}: 違うセル {} 個、最初 {:?}",
                diff.len(),
                diff.first()
            );
        }
        for (i, path) in xlsm.iter().enumerate() {
            let what = format!(".xlsm {i}番目");
            let bytes = read(path, &what);
            let wb = open(&bytes, &what);
            let p = parts(&bytes);
            let sst = p.get("/xl/sharedStrings.xml").map(Vec::as_slice);
            let known = shared_strings(&String::from_utf8_lossy(sst.unwrap_or_default()));
            let formula = formula_positions(&wb);
            let mut texts = 0;
            for (s, r, c) in cells(&wb, &wb) {
                if let Value::Text(t) = wb.value(s, r, c)
                    && !formula.contains(&(s, r, c))
                {
                    texts += 1;
                    assert!(known.contains(&t), "{what}: シート{s} R{r}C{c} の文字");
                }
            }
            assert!(texts > 0, "{what}: 文字のセルが無い");
        }
    }

    /// AC-004: CSV・TSV は文字コードと区切りを当て、全部の欄が元の文字（数値は同じ数値）で、式にしない。
    #[test]
    fn real_csv_and_tsv_show_the_right_text() {
        let (Some(csvs), Some(tsvs)) = (samples("csv"), samples("tsv")) else {
            return;
        };
        assert!(csvs.len() >= 2, ".csv が {} 個", csvs.len());
        assert!(!tsvs.is_empty(), ".tsv が無い");
        let all = csvs
            .iter()
            .map(|p| (p, b','))
            .chain(tsvs.iter().map(|p| (p, b'\t')));
        let mut seen_sjis = HashSet::new();
        for (i, (path, delimiter)) in all.enumerate() {
            let what = format!("{i}番目");
            let bytes = read(path, &what);
            let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
            let (encoding, text) = match std::str::from_utf8(body) {
                Ok(t) if body.len() < bytes.len() => (CsvEncoding::Utf8Bom, t.to_string()),
                Ok(t) => (CsvEncoding::Utf8, t.to_string()),
                Err(_) => {
                    let (t, _, bad) = encoding_rs::SHIFT_JIS.decode(body);
                    assert!(!bad, "{what}: Shift_JIS でもない");
                    (CsvEncoding::ShiftJis, t.into_owned())
                }
            };
            seen_sjis.insert(encoding == CsvEncoding::ShiftJis);
            let Ok((wb, info)) = open_csv_bytes(&bytes, &CsvOptions::default()) else {
                panic!("{what}: 開けない");
            };
            assert!(
                (info.encoding, info.delimiter, info.replaced) == (encoding, delimiter, 0),
                "{what}: 判定 {:?} {}",
                info.encoding,
                info.delimiter
            );
            assert!(wb.formula_cells().is_empty(), "{what}: 式にした");
            let mut rd = csv::ReaderBuilder::new()
                .has_headers(false)
                .flexible(true)
                .delimiter(delimiter)
                .from_reader(text.as_bytes());
            let mut fields = 0;
            for (r, rec) in rd.records().enumerate() {
                let Ok(rec) = rec else {
                    panic!("{what}: {r} 件目を読めない");
                };
                for (c, f) in rec.iter().enumerate() {
                    let (r, c) = (r as i32 + 1, c as i32 + 1);
                    let ok = match wb.value(0, r, c) {
                        Value::Empty => f.is_empty(),
                        Value::Text(t) => t == f,
                        Value::Number(n) => n.to_string() == f,
                        _ => false,
                    };
                    assert!(ok, "{what}: R{r}C{c}");
                    fields += 1;
                }
            }
            assert!(fields > 0, "{what}: 空");
        }
        assert!(seen_sjis.len() == 2, "UTF-8 と Shift_JIS の両方が要る");
    }

    /// 数値のセルが違う最初の番地（数は出さない）。
    fn first_diff(a: &[(i32, i32, f64)], b: &[(i32, i32, f64)]) -> Option<(i32, i32)> {
        let differs = |i: usize| match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) => {
                (x.0, x.1) != (y.0, y.1) || !same(&Value::Number(x.2), &Value::Number(y.2))
            }
            _ => true,
        };
        let i = (0..a.len().max(b.len())).find(|&i| differs(i))?;
        a.get(i).or(b.get(i)).map(|x| (x.0, x.1))
    }

    /// "B3" → (行, 列)。
    fn cell_ref(s: &str) -> Option<(i32, i32)> {
        let s = s.replace('$', "");
        let digits = s.find(|c: char| c.is_ascii_digit())?;
        let col = s[..digits].bytes().fold(0, |a, b| {
            a * 26 + i32::from(b.to_ascii_uppercase() - b'A') + 1
        });
        Some((s[digits..].parse().ok()?, col))
    }

    /// AC-023: 実物のピボット。無編集の「更新」は Excel の保存した数値と同じ、元データを +1 して
    /// 「更新」すると集計が +1 され、保存して開き直しても同じ。
    #[test]
    fn real_pivot_refresh_recalculates() {
        let Some(files) = samples("xlsx") else { return };
        let mut tested = 0;
        for (i, path) in files.iter().enumerate() {
            let what = format!("{i}番目");
            let orig = read(path, &what);
            let mut wb = open(&orig, &what);
            let sheets = wb.sheet_names().len() as u32;
            let Some(sheet) = (0..sheets).find(|&s| !wb.pivots(s).is_empty()) else {
                continue;
            };
            tested += 1;
            let warnings = wb.warnings().to_vec();
            let table = wb.pivots(sheet)[0].clone();
            let (r0, c0, r1, c1) = table.location;
            let numbers = |wb: &Workbook| -> Vec<(i32, i32, f64)> {
                (r0..=r1)
                    .flat_map(|r| (c0..=c1).map(move |c| (r, c)))
                    .filter_map(|(r, c)| match wb.value(sheet, r, c) {
                        Value::Number(n) => Some((r, c, n)),
                        _ => None,
                    })
                    .collect()
            };
            // 前提: 値の欄は合計1つで、絞り込みなし
            assert!(
                table.data.len() == 1
                    && table.data[0].subtotal == Subtotal::Sum
                    && table.pages.iter().all(|p| p.item.is_none())
                    && table.hidden.iter().all(Vec::is_empty),
                "{what}: 見本のピボットの形が前提と違う"
            );
            let saved = numbers(&wb);
            assert!(!saved.is_empty(), "{what}: 数値が無い");
            let refresh = Edit::RefreshPivot { sheet, index: 0 };
            assert!(wb.apply(refresh.clone()).is_ok(), "{what}: 更新できない");
            let now = numbers(&wb);
            let diff = first_diff(&saved, &now);
            assert!(
                diff.is_none(),
                "{what}: 無編集の更新で数値が変わった（{} → {} 個、最初 {diff:?}）",
                saved.len(),
                now.len()
            );

            let CacheSource::Range {
                sheet: source,
                range,
            } = &table.cache.source
            else {
                panic!("{what}: 元データが範囲でない");
            };
            let Some(src) = wb.sheet_names().iter().position(|n| n == source) else {
                panic!("{what}: 元のシートが無い");
            };
            let Some((top, left)) = range.split(':').next().and_then(cell_ref) else {
                panic!("{what}: 元の範囲を読めない");
            };
            let (src, row, col) = (src as u32, top + 1, left + table.data[0].field as i32);
            let Value::Number(v) = wb.value(src, row, col) else {
                panic!("{what}: シート{src} R{row}C{col} が数値でない");
            };
            let typed = wb.set_input(src, row, col, &(v + 1.0).to_string()).is_ok();
            assert!(typed, "{what}: 入力できない");
            assert!(wb.apply(refresh).is_ok(), "{what}: 更新できない");
            let after = numbers(&wb);
            assert!(after.len() == now.len(), "{what}: 数値のセルの数が変わった");
            let mut raised = 0;
            for (a, b) in now.iter().zip(&after) {
                let d = b.2 - a.2;
                assert!(
                    (a.0, a.1) == (b.0, b.1) && (d.abs() < 1e-6 || (d - 1.0).abs() < 1e-6),
                    "{what}: R{}C{} の差",
                    a.0,
                    a.1
                );
                raised += usize::from(d > 0.5);
            }
            assert!(raised > 0, "{what}: 集計し直されていない");

            let out = save(&orig, &wb, &what);
            for name in changed(&orig, &out) {
                assert!(
                    [
                        "/xl/pivotCache/",
                        "/xl/pivotTables/",
                        "/xl/worksheets/sheet"
                    ]
                    .iter()
                    .any(|p| name.starts_with(p)),
                    "{what}: {name} が変わった"
                );
            }
            let again = open(&out, &what);
            assert!(again.warnings() == warnings, "{what}: 警告");
            let reopened = numbers(&again);
            let diff = first_diff(&after, &reopened);
            assert!(
                diff.is_none(),
                "{what}: 開き直すと数値が違う（{} → {} 個、最初 {diff:?}）",
                after.len(),
                reopened.len()
            );
            assert!(
                again.pivots(sheet) == wb.pivots(sheet),
                "{what}: ピボットの定義が違う"
            );
        }
        assert!(tested > 0, "ピボットのある .xlsx が無い");
    }
}
