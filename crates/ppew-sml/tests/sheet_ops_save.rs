//! SH-M5-1b（AC-024）: シートの追加・削除・名前変更・並べ替えの保存。
//! 見本 sheet_ops.xlsx は scripts/make_fixtures.py の sheet_ops（Data・Calc・Notes）。

use ppew_core::package::{Limits, open_package_bytes};
use ppew_sml::*;
use std::collections::BTreeMap;

fn orig() -> Vec<u8> {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/sheet_ops.xlsx"
    );
    std::fs::read(p).expect("見本を読めない")
}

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

fn text(p: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(p[name].clone()).expect("UTF-8")
}

/// `PPEW_DUMP_TMP=<フォルダ>` があるとき、出力をそこへ書く（openpyxl での確認用）。
fn dump(name: &str, bytes: &[u8]) {
    if let Some(d) = std::env::var_os("PPEW_DUMP_TMP") {
        std::fs::write(std::path::Path::new(&d).join(name), bytes).expect("書き出せない");
    }
}

/// `changed` に挙げた部品と、足した・消した部品のほかは、元とバイト単位で同じ。
fn others_same(before: &[u8], after: &[u8], changed: &[&str]) {
    let a = parts(before);
    let b = parts(after);
    for (name, data) in &a {
        if changed.contains(&name.as_str()) || !b.contains_key(name) {
            continue;
        }
        assert_eq!(&b[name], data, "{name} が変わった");
    }
}

fn untouched(o: &[u8]) -> Vec<u8> {
    save_xlsx_preserving(o, &open_xlsx_bytes(o).unwrap()).unwrap()
}

const WB: &str = "/xl/workbook.xml";
const CALC: &str = "/xl/worksheets/sheet2.xml";
const CHART: &str = "/xl/charts/chart1.xml";
const APP: &str = "/docProps/app.xml";
const HDR: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const WB_HEAD: &str = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><bookViews><workbookView xWindow="0" yWindow="0" windowWidth="20000" windowHeight="10000" activeTab=""#;

fn app_xml(pairs: &str, size_pairs: usize, titles: &[&str]) -> String {
    let t: String = titles
        .iter()
        .map(|t| format!("<vt:lpstr>{t}</vt:lpstr>"))
        .collect();
    format!(
        "{HDR}<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\" xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\"><Application>Microsoft Excel</Application><HeadingPairs><vt:vector size=\"{size_pairs}\" baseType=\"variant\">{pairs}</vt:vector></HeadingPairs><TitlesOfParts><vt:vector size=\"{}\" baseType=\"lpstr\">{t}</vt:vector></TitlesOfParts></Properties>",
        titles.len()
    )
}

fn pairs(sheets: usize, names: usize) -> String {
    let mut s = format!(
        "<vt:variant><vt:lpstr>ワークシート</vt:lpstr></vt:variant><vt:variant><vt:i4>{sheets}</vt:i4></vt:variant>"
    );
    if names > 0 {
        s.push_str(&format!("<vt:variant><vt:lpstr>名前付き一覧</vt:lpstr></vt:variant><vt:variant><vt:i4>{names}</vt:i4></vt:variant>"));
    }
    s
}

#[test]
fn sheet_ops_rename_rewrites_formulas_names_chart_and_app() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::RenameSheet {
        sheet: 0,
        name: "売上 2024".into(),
    })
    .unwrap();
    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    dump("sheet_ops_rename.xlsx", &saved);
    let p = parts(&saved);
    assert_eq!(
        text(&p, WB),
        format!(
            "{HDR}{WB_HEAD}1\"/></bookViews><sheets><sheet name=\"売上 2024\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"Calc\" sheetId=\"2\" r:id=\"rId2\"/><sheet name=\"Notes\" sheetId=\"3\" r:id=\"rId3\"/></sheets><definedNames><definedName name=\"_xlnm.Print_Area\" localSheetId=\"1\">Calc!$A$1:$C$3</definedName><definedName name=\"Memo\" localSheetId=\"2\">Notes!$A$1</definedName><definedName name=\"Total\">'売上 2024'!$A$1</definedName></definedNames><calcPr calcId=\"191029\"/></workbook>"
        )
    );
    let calc = text(&p, CALC);
    for want in [
        r#"<c r="A1"><f>'売上 2024'!A1*2</f><v>2</v></c>"#,
        r#"<c r="B1"><f>SUM('売上 2024'!A1:A3)</f><v>6</v></c>"#,
        r#"<c r="C1"><f>Notes!A1+1</f><v>6</v></c>"#,
        r#"<c r="A2"><f t="shared" ref="A2:A3" si="0">'売上 2024'!A2+10</f><v>12</v></c>"#,
        r#"<c r="B2" t="str"><f>"x"&amp;A1</f><v>x2</v></c>"#,
        r#"<c r="A3"><f t="shared" si="0"/><v>13</v></c>"#,
    ] {
        assert!(calc.contains(want), "{want} が無い: {calc}");
    }
    assert!(text(&p, CHART).contains("<c:f>'売上 2024'!$A$1:$A$3</c:f>"));
    assert_eq!(
        text(&p, APP),
        app_xml(
            &pairs(3, 1),
            4,
            &["売上 2024", "Calc", "Notes", "Calc!Print_Area"]
        )
    );
    others_same(&o, &saved, &[WB, CALC, CHART, APP]);
    assert_eq!(parts(&saved).len(), parts(&o).len());

    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.sheet_names(), ["売上 2024", "Calc", "Notes"]);
    assert_eq!(back.cell_input(1, 1, 1), "='売上 2024'!A1*2");
    assert_eq!(back.cell_input(1, 3, 1), "='売上 2024'!A3+10");
    for (c, v) in [(1, 2.0), (2, 6.0), (3, 6.0)] {
        assert_eq!(back.value(1, 1, c), Value::Number(v));
    }
    assert_eq!(back.value(1, 3, 1), Value::Number(13.0));

    // 元に戻すと元のバイト
    wb.undo().unwrap();
    assert_eq!(save_xlsx_preserving(&o, &wb).unwrap(), untouched(&o));
}

#[test]
fn sheet_ops_rename_moves_chart_values_in_model() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::RenameSheet {
        sheet: 0,
        name: "D".into(),
    })
    .unwrap();
    wb.set_input(0, 1, 1, "9").unwrap();
    let ChartContent::Chart(c) = &wb.charts(1)[0].content else {
        panic!("グラフが無い");
    };
    assert_eq!(c.series[0].values, [Some(9.0), Some(2.0), Some(3.0)]);
}

#[test]
fn sheet_ops_delete_drops_its_parts_and_names() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::DeleteSheet { sheet: 2 }).unwrap();
    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    dump("sheet_ops_delete.xlsx", &saved);
    let p = parts(&saved);
    for gone in [
        "/xl/worksheets/sheet3.xml",
        "/xl/worksheets/_rels/sheet3.xml.rels",
        "/xl/comments1.xml",
        "/xl/drawings/vmlDrawing1.vml",
        "/xl/calcChain.xml",
    ] {
        assert!(!p.contains_key(gone), "{gone} が残った");
    }
    assert_eq!(
        text(&p, WB),
        format!(
            "{HDR}{WB_HEAD}1\"/></bookViews><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"Calc\" sheetId=\"2\" r:id=\"rId2\"/></sheets><definedNames><definedName name=\"_xlnm.Print_Area\" localSheetId=\"1\">Calc!$A$1:$C$3</definedName><definedName name=\"Total\">Data!$A$1</definedName></definedNames><calcPr calcId=\"191029\"/></workbook>"
        )
    );
    let rels = text(&p, "/xl/_rels/workbook.xml.rels");
    assert!(
        !rels.contains("sheet3.xml") && !rels.contains("calcChain"),
        "{rels}"
    );
    let ct = text(&p, "/[Content_Types].xml");
    for gone in ["sheet3.xml", "comments1.xml", "calcChain.xml"] {
        assert!(!ct.contains(gone), "{gone} の Override が残った");
    }
    let calc = text(&p, CALC);
    assert!(
        calc.contains(r##"<c r="C1" t="e"><f>#REF!+1</f><v>#REF!</v></c>"##),
        "{calc}"
    );
    assert_eq!(
        text(&p, APP),
        app_xml(&pairs(2, 1), 4, &["Data", "Calc", "Calc!Print_Area"])
    );
    others_same(
        &o,
        &saved,
        &[
            WB,
            CALC,
            APP,
            "/xl/_rels/workbook.xml.rels",
            "/[Content_Types].xml",
        ],
    );
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.sheet_names(), ["Data", "Calc"]);
    assert_eq!(back.value(1, 1, 1), Value::Number(2.0));
    assert_eq!(back.cell_text(1, 1, 3), "#REF!");
    assert_eq!(back.charts(1).len(), 1);

    wb.undo().unwrap();
    assert_eq!(save_xlsx_preserving(&o, &wb).unwrap(), untouched(&o));
}

#[test]
fn sheet_ops_move_remaps_local_names_active_tab_and_cells() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::MoveSheet { sheet: 1, to: 0 }).unwrap();
    // 動かしたシートに入力すると、元の部品（sheet2.xml）に書く
    wb.set_input(0, 1, 4, "7").unwrap();
    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    dump("sheet_ops_move.xlsx", &saved);
    let p = parts(&saved);
    assert_eq!(
        text(&p, WB),
        format!(
            "{HDR}{WB_HEAD}0\"/></bookViews><sheets><sheet name=\"Calc\" sheetId=\"2\" r:id=\"rId2\"/><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"Notes\" sheetId=\"3\" r:id=\"rId3\"/></sheets><definedNames><definedName name=\"_xlnm.Print_Area\" localSheetId=\"0\">Calc!$A$1:$C$3</definedName><definedName name=\"Memo\" localSheetId=\"2\">Notes!$A$1</definedName><definedName name=\"Total\">Data!$A$1</definedName></definedNames><calcPr calcId=\"191029\"/></workbook>"
        )
    );
    assert!(text(&p, CALC).contains(r#"<c r="D1"><v>7</v></c>"#));
    assert_eq!(
        text(&p, APP),
        app_xml(
            &pairs(3, 1),
            4,
            &["Calc", "Data", "Notes", "Calc!Print_Area"]
        )
    );
    others_same(&o, &saved, &[WB, CALC, APP]);
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.sheet_names(), ["Calc", "Data", "Notes"]);
    assert_eq!(back.value(0, 1, 4), Value::Number(7.0));
    assert_eq!(back.value(0, 1, 1), Value::Number(2.0));
    assert_eq!(back.charts(0).len(), 1);
    assert_eq!(back.print_setup(0).print_area, Some((0, 0, 2, 2)));

    wb.undo().unwrap();
    wb.undo().unwrap();
    assert_eq!(save_xlsx_preserving(&o, &wb).unwrap(), untouched(&o));
}

#[test]
fn sheet_ops_add_writes_new_part_rel_and_override() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::AddSheet {
        at: 1,
        name: Some("New".into()),
    })
    .unwrap();
    wb.set_input(1, 1, 1, "hello").unwrap();
    wb.set_input(1, 2, 1, "=Data!A3+1").unwrap();
    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    dump("sheet_ops_add.xlsx", &saved);
    let p = parts(&saved);
    assert_eq!(
        text(&p, "/xl/worksheets/sheet4.xml"),
        format!(
            "{HDR}<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t xml:space=\"preserve\">hello</t></is></c></row><row r=\"2\"><c r=\"A2\"><f>Data!A3+1</f><v>4</v></c></row></sheetData></worksheet>"
        )
    );
    assert_eq!(
        text(&p, WB),
        format!(
            "{HDR}{WB_HEAD}2\"/></bookViews><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"New\" sheetId=\"4\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:id=\"rId6\"/><sheet name=\"Calc\" sheetId=\"2\" r:id=\"rId2\"/><sheet name=\"Notes\" sheetId=\"3\" r:id=\"rId3\"/></sheets><definedNames><definedName name=\"_xlnm.Print_Area\" localSheetId=\"2\">Calc!$A$1:$C$3</definedName><definedName name=\"Memo\" localSheetId=\"3\">Notes!$A$1</definedName><definedName name=\"Total\">Data!$A$1</definedName></definedNames><calcPr calcId=\"191029\"/></workbook>"
        )
    );
    assert!(
        text(&p, "/xl/_rels/workbook.xml.rels").contains(r#"<Relationship Id="rId6" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet4.xml"/>"#)
    );
    assert!(text(&p, "/[Content_Types].xml").contains(r#"<Override PartName="/xl/worksheets/sheet4.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#));
    assert_eq!(
        text(&p, APP),
        app_xml(
            &pairs(4, 1),
            4,
            &["Data", "New", "Calc", "Notes", "Calc!Print_Area"]
        )
    );
    others_same(
        &o,
        &saved,
        &[
            WB,
            APP,
            "/xl/_rels/workbook.xml.rels",
            "/[Content_Types].xml",
        ],
    );
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.sheet_names(), ["Data", "New", "Calc", "Notes"]);
    assert_eq!(back.cell_text(1, 1, 1), "hello");
    assert_eq!(back.value(1, 2, 1), Value::Number(4.0));

    for _ in 0..3 {
        wb.undo().unwrap();
    }
    assert_eq!(save_xlsx_preserving(&o, &wb).unwrap(), untouched(&o));
}

#[test]
fn sheet_ops_add_after_delete_gets_fresh_id_and_part() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    // いちばん大きい sheetId（Notes=3）を消してから足す: 3 を使い回さない
    wb.apply(Edit::DeleteSheet { sheet: 2 }).unwrap();
    wb.apply(Edit::AddSheet {
        at: 2,
        name: Some("Notes".into()),
    })
    .unwrap();
    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    let p = parts(&saved);
    let wbx = text(&p, WB);
    assert!(
        wbx.contains(r#"<sheet name="Notes" sheetId="4" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rId3"/>"#),
        "{wbx}"
    );
    assert!(!wbx.contains("Memo"), "{wbx}");
    assert!(!p.contains_key("/xl/worksheets/sheet3.xml"));
    assert!(!p.contains_key("/xl/comments1.xml"));
    assert!(p.contains_key("/xl/worksheets/sheet4.xml"));
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.sheet_names(), ["Data", "Calc", "Notes"]);
    // 消したシートの参照は同じ名前のシートを足しても #REF! のまま（Excel と同じ）
    assert_eq!(back.cell_text(1, 1, 3), "#REF!");
    assert_eq!(back.cell_text(2, 1, 1), "");
}

#[test]
fn sheet_ops_rename_back_and_forth_is_byte_identical() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    for name in ["X", "Data"] {
        wb.apply(Edit::RenameSheet {
            sheet: 0,
            name: name.into(),
        })
        .unwrap();
    }
    assert_eq!(save_xlsx_preserving(&o, &wb).unwrap(), untouched(&o));
}

#[test]
fn sheet_ops_swap_names_does_not_double_rename() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    for (sheet, name) in [(0, "T"), (2, "Data"), (0, "Notes")] {
        wb.apply(Edit::RenameSheet {
            sheet,
            name: name.into(),
        })
        .unwrap();
    }
    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    let p = parts(&saved);
    let calc = text(&p, CALC);
    assert!(calc.contains("<f>Notes!A1*2</f>"), "{calc}");
    assert!(calc.contains("<f>Data!A1+1</f>"), "{calc}");
    assert!(text(&p, CHART).contains("<c:f>Notes!$A$1:$A$3</c:f>"));
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.sheet_names(), ["Notes", "Calc", "Data"]);
    assert_eq!(back.value(1, 1, 1), Value::Number(2.0));
    assert_eq!(back.value(1, 1, 3), Value::Number(6.0));
}

#[test]
fn sheet_ops_other_changes_still_refused() {
    let o = orig();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::MoveSheet { sheet: 0, to: 2 }).unwrap();
    wb.apply(Edit::InsertRows {
        sheet: 0,
        at: 1,
        count: 1,
    })
    .unwrap();
    assert!(matches!(
        save_xlsx_preserving(&o, &wb),
        Err(SaveError::Unsupported(m)) if m.contains("行・列の挿入")
    ));
}

#[test]
fn sheet_ops_add_before_sheet_with_validations_saves() {
    // 開いた時の入力規則の控えもシートと一緒に番号を付け直す（付け直さないと「入力規則の変更」で断る）
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/validation.xlsx"
    );
    let o = std::fs::read(p).unwrap();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    let n = wb.validations(0).len();
    assert!(n > 0);
    wb.apply(Edit::AddSheet { at: 0, name: None }).unwrap();
    assert_eq!(wb.validations(1).len(), n);
    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.sheet_names(), wb.sheet_names());
    assert_eq!(back.validations(1).len(), n);
    assert_eq!(
        parts(&saved)["/xl/worksheets/sheet1.xml"],
        parts(&o)["/xl/worksheets/sheet1.xml"]
    );
    wb.undo().unwrap();
    assert_eq!(save_xlsx_preserving(&o, &wb).unwrap(), untouched(&o));
}
