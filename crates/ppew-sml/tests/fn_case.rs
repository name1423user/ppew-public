//! SH-M5-5u3b: IronCalc に無い関数の名前を元の綴りで出し・保存し、開いた後に入力したセルにも
//! 未対応の関数の印を付ける。

use ppew_core::package::{Limits, open_package_bytes};
use ppew_sml::*;

fn read(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).unwrap()
}

fn sheet_xml(bytes: Vec<u8>) -> String {
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    String::from_utf8(pkg.read_xml_part("/xl/worksheets/sheet1.xml").unwrap()).unwrap()
}

#[test]
fn functions_unsupported_name_case_in_input_and_preserving_save() {
    // calc_special: A2 `AGGREGATE(9,6,A1:A1)`（保存値 99）
    let orig = read("calc_special.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    assert_eq!(wb.cell_input(0, 2, 1), "=AGGREGATE(9,6,A1:A1)");
    wb.set_input(0, 20, 1, "=aggregate(9,0,A1)+jis(\"aggregate(\")")
        .unwrap();
    assert_eq!(
        wb.cell_input(0, 20, 1),
        "=AGGREGATE(9,0,A1)+JIS(\"aggregate(\")"
    );
    assert_eq!(wb.unsupported_function_cells(), vec![(0, 2, 1), (0, 20, 1)]);
    // 入力したセルは保存値が無いので、IronCalc の計算を出す
    assert_eq!(wb.cell_text(0, 20, 1), "#NAME?");
    let f = wb.formula_cells();
    let typed = f.iter().find(|c| c.row == 20).unwrap();
    assert_eq!(typed.formula, "=AGGREGATE(9,0,A1)+JIS(\"aggregate(\")");
    assert_eq!(typed.value, Value::Error("#NAME?".into()));
    // 行の挿入で式を書き直す保存（struct_save）と、入力したセルの保存（render_cell）
    wb.apply(Edit::InsertRows {
        sheet: 0,
        at: 1,
        count: 1,
    })
    .unwrap();
    assert_eq!(wb.cell_input(0, 3, 1), "=AGGREGATE(9,6,A2:A2)");
    let xml = sheet_xml(save_xlsx_preserving(&orig, &wb).unwrap());
    for want in [
        "<f>_xlfn.AGGREGATE(9,6,A2:A2)</f><v>99</v>",
        "<c r=\"A21\" t=\"e\"><f>_xlfn.AGGREGATE(9,0,A2)+JIS(\"aggregate(\")</f><v>#NAME?</v>",
    ] {
        assert!(xml.contains(want), "{want}\n{xml}");
    }
    assert!(!xml.contains("aggregate(9"), "{xml}");
    assert!(!xml.contains("jis("), "{xml}");
}

#[test]
fn functions_typed_unsupported_marked_undone_and_saved_new() {
    let mut wb = new_workbook().unwrap();
    wb.set_input(0, 1, 1, "=AGGREGATE(9,0,B1)").unwrap();
    assert_eq!(wb.unsupported_function_cells(), vec![(0, 1, 1)]);
    wb.undo().unwrap();
    assert!(wb.unsupported_function_cells().is_empty());
    wb.redo().unwrap();
    assert_eq!(wb.unsupported_function_cells(), vec![(0, 1, 1)]);
    // 文字として入れたものは数式ではない
    wb.set_input(0, 2, 1, "AGGREGATE(1)").unwrap();
    wb.set_input(0, 3, 1, "'=AGGREGATE(1)").unwrap();
    assert_eq!(wb.cell_text(0, 2, 1), "AGGREGATE(1)");
    assert_eq!(wb.cell_text(0, 3, 1), "=AGGREGATE(1)");
    // コピーした先にも印が付き、普通の式で上書きすると外れる
    wb.apply(Edit::Paste {
        from_sheet: 0,
        from: (1, 1, 1, 1),
        sheet: 0,
        to: (1, 4, 1, 4),
        kind: PasteKind::All,
        cut: false,
    })
    .unwrap();
    assert_eq!(wb.cell_input(0, 1, 4), "=AGGREGATE(9,0,E1)");
    assert_eq!(wb.unsupported_function_cells(), vec![(0, 1, 1), (0, 1, 4)]);
    wb.set_input(0, 1, 4, "=1+1").unwrap();
    assert_eq!(wb.unsupported_function_cells(), vec![(0, 1, 1)]);
    // 新しい .xlsx: 断らず、`<f>` は大文字で `_xlfn.` 付き（IronCalc の書き出しは動的配列の形）
    let out = save_xlsx_new(&wb).unwrap();
    let xml = sheet_xml(out.clone());
    assert!(xml.contains(">_xlfn.AGGREGATE(9,0,B1)</f>"), "{xml}");
    assert!(!xml.contains("aggregate"), "{xml}");
    // 開き直すと `_xlfn.` 付きでも未対応の関数として保存値を出す
    let back = open_xlsx_bytes(&out).unwrap();
    assert_eq!(back.unsupported_function_cells(), vec![(0, 1, 1)]);
    assert_eq!(back.cell_input(0, 1, 1), "=AGGREGATE(9,0,B1)");
    assert_eq!(back.cell_text(0, 1, 1), "#NAME?");
}

fn cell_xml<'a>(xml: &'a str, r: &str) -> &'a str {
    let key = format!("<c r=\"{r}\"");
    let i = xml.find(&key).unwrap_or_else(|| panic!("{r}\n{xml}"));
    &xml[i..i + xml[i..].find("</c>").unwrap()]
}

#[test]
fn functions_future_prefix_saved_and_stripped_on_open() {
    let orig = read("calc_special.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    let inputs = [
        (20, "=CONCAT(A1,\"x\")", "_xlfn.CONCAT(A1,\"x\")"),
        (21, "=IFS(A1>0,1,TRUE,2)", "_xlfn.IFS(A1&gt;0,1,TRUE,2)"),
        (
            22,
            "=TEXTJOIN(\",\",TRUE,A1,A2)",
            "_xlfn.TEXTJOIN(\",\",TRUE,A1,A2)",
        ),
        (
            23,
            "=XLOOKUP(2,B1:B2,B1:B2)",
            "_xlfn.XLOOKUP(2,B1:B2,B1:B2)",
        ),
        // 昔からある関数は付けない（IronCalc は CEILING に付けるので外す）
        (
            24,
            "=CEILING(2.5,1)+CEILING.MATH(2.5)",
            "CEILING(2.5,1)+_xlfn.CEILING.MATH(2.5)",
        ),
        (25, "=SUM(A1)", "SUM(A1)"),
    ];
    for (row, f, _) in inputs {
        wb.set_input(0, row, 1, f).unwrap();
        assert_eq!(wb.cell_input(0, row, 1), f);
    }
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    let xml = sheet_xml(out.clone());
    for (row, _, want) in inputs {
        let c = cell_xml(&xml, &format!("A{row}"));
        assert!(c.contains(&format!("<f>{want}</f>")), "{c}");
    }
    assert!(!xml.contains("_xlfn.CEILING("), "{xml}");
    // 開き直すと `_xlfn.`・`_xlpm.` は外れ、値も同じ
    let back = open_xlsx_bytes(&out).unwrap();
    for (row, f, _) in inputs {
        assert_eq!(back.cell_input(0, row, 1), f);
        assert_eq!(back.cell_text(0, row, 1), wb.cell_text(0, row, 1));
    }
    assert_eq!(back.cell_text(0, 24, 1), "6");
    // 行の挿入で式を書き直す保存（struct_save）でも二重に付かない
    let mut wb2 = open_xlsx_bytes(&out).unwrap();
    wb2.apply(Edit::InsertRows {
        sheet: 0,
        at: 1,
        count: 1,
    })
    .unwrap();
    let xml = sheet_xml(save_xlsx_preserving(&out, &wb2).unwrap());
    let c = cell_xml(&xml, "A21");
    assert!(c.contains("<f>_xlfn.CONCAT(A2,\"x\")</f>"), "{c}");
    assert!(!xml.contains("_xlfn._xlfn."), "{xml}");
    assert!(!xml.contains("_xlpm._xlpm."), "{xml}");
    // 新しい .xlsx（IronCalc の書き出し）。LET の変数には `_xlpm.` が付く
    let mut wb = new_workbook().unwrap();
    let f = "=CONCAT(\"a\",\"b\")&CEILING(2.5,1)";
    wb.set_input(0, 1, 1, f).unwrap();
    wb.set_input(0, 2, 1, "=LET(x,2,x*3)").unwrap();
    let out = save_xlsx_new(&wb).unwrap();
    let xml = sheet_xml(out.clone());
    for want in [
        ">_xlfn.CONCAT(\"a\",\"b\")&amp;CEILING(2.5,1)</f>",
        ">_xlfn.LET(_xlpm.x,2,_xlpm.x*3)</f>",
    ] {
        assert!(xml.contains(want), "{want}\n{xml}");
    }
    let back = open_xlsx_bytes(&out).unwrap();
    assert_eq!(back.cell_input(0, 1, 1), f);
    assert_eq!(back.cell_text(0, 1, 1), "ab3");
    assert_eq!(back.cell_input(0, 2, 1), "=LET(x,2,x*3)");
    assert_eq!(back.cell_text(0, 2, 1), "6");
}

#[test]
fn functions_typo_function_saves_as_plain_formula() {
    let orig = read("calc_special.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.set_input(0, 20, 1, "=SUMM(A1)").unwrap();
    assert_eq!(wb.cell_input(0, 20, 1), "=SUMM(A1)");
    assert_eq!(wb.cell_text(0, 20, 1), "#NAME?");
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    let xml = sheet_xml(out.clone());
    assert_eq!(
        cell_xml(&xml, "A20"),
        "<c r=\"A20\" t=\"e\"><f>SUMM(A1)</f><v>#NAME?</v>"
    );
    // 開き直すと IronCalc が知らない名前を小文字にする（fn_case.rs の shortcut。Excel は区別しない）
    let back = open_xlsx_bytes(&out).unwrap();
    assert_eq!(back.cell_input(0, 20, 1), "=summ(A1)");
    // 触らずに保存し直すと、元の `<f>` のまま
    let xml = sheet_xml(save_xlsx_preserving(&out, &back).unwrap());
    assert!(cell_xml(&xml, "A20").contains("<f>SUMM(A1)</f>"), "{xml}");
    // 動的配列の関数でも、答えが1マスなら書ける（境目）。知らない関数を含んでも、こぼれる式は断る
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.set_input(0, 20, 1, "=SEQUENCE(1)").unwrap();
    let xml = sheet_xml(save_xlsx_preserving(&orig, &wb).unwrap());
    assert!(
        cell_xml(&xml, "A20").contains("<f>_xlfn.SEQUENCE(1)</f><v>1</v>"),
        "{xml}"
    );
    for f in ["=IF(TRUE,SEQUENCE(2),SUMM(1))", "=SUMM(1)+SEQUENCE(2)"] {
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        wb.set_input(0, 20, 1, f).unwrap();
        let e = save_xlsx_preserving(&orig, &wb).unwrap_err();
        assert!(format!("{e:?}").contains("配列数式"), "{f} {e:?}");
    }
}
