//! 計算値が保存されていない数式（openpyxl の出力）を開くと計算して見せる。

use std::io::{Cursor, Read, Write};

use ppew_sml::*;

const SHEET: &str = "xl/worksheets/sheet1.xml";

/// 新しい表の sheet1 の sheetData を差し替えた .xlsx。
fn book(rows: &str) -> Vec<u8> {
    let base = save_xlsx_new(&new_workbook().expect("new")).expect("save");
    let mut src = zip::ZipArchive::new(Cursor::new(base)).expect("zip");
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..src.len() {
        let mut f = src.by_index(i).expect("entry");
        let name = f.name().expect("name").into_owned();
        let mut body = String::new();
        f.read_to_string(&mut body).expect("read");
        if name == SHEET {
            let a = body.find("<sheetData").expect("sheetData");
            let b = a + body[a..].find('>').expect(">") + 1;
            let end = if body[..b].ends_with("/>") {
                b
            } else {
                body.find("</sheetData>").expect("end") + "</sheetData>".len()
            };
            body.replace_range(a..end, &format!("<sheetData>{rows}</sheetData>"));
        }
        out.start_file(name, zip::write::SimpleFileOptions::default())
            .expect("start");
        out.write_all(body.as_bytes()).expect("write");
    }
    out.finish().expect("finish").into_inner()
}

fn sheet_xml(bytes: &[u8]) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut s = String::new();
    z.by_name(SHEET)
        .expect("sheet")
        .read_to_string(&mut s)
        .expect("read");
    s
}

fn n(v: f64) -> Value {
    Value::Number(v)
}

#[test]
fn formulas_without_saved_values_are_calculated_on_open() {
    // openpyxl の形（`<v></v>`・`<v />`）と `<v>` が無い形。後ろのセルを先に参照する
    let src = book(concat!(
        r#"<row r="1"><c r="A1"><v>2</v></c><c r="B1"><f>C1+1</f><v></v></c>"#,
        r#"<c r="C1"><f>A1*10</f><v /></c><c r="D1"><f>"a"&amp;A1</f></c>"#,
        "<c r=\"E1\"><f>A1&gt;1</f><v/>\n</c>",
        r#"<c r="F1"><f>AGGREGATE(9,0,A1)</f><v></v></c></row>"#,
    ));
    let mut wb = open_xlsx_bytes(&src).expect("open");
    assert_eq!(wb.value(0, 1, 2), n(21.0));
    assert_eq!(wb.value(0, 1, 3), n(20.0));
    assert_eq!(wb.value(0, 1, 4), Value::Text("a2".into()));
    assert_eq!(wb.value(0, 1, 5), Value::Bool(true));
    // 未対応の関数は 0 ではなくエラーと印
    assert_eq!(wb.cell_text(0, 1, 6), "#NAME?");
    assert_eq!(wb.unsupported_function_cells(), vec![(0, 1, 6)]);
    assert!(wb.edited_rows().is_empty());

    // 編集せずに保存してもファイルはそのまま
    let same = save_xlsx_preserving(&src, &wb).expect("save");
    assert_eq!(sheet_xml(&same), sheet_xml(&src));

    // 編集して保存すると計算値が入り、`<v>` は1セルに1つ
    wb.set_input(0, 1, 1, "3").expect("input");
    let out = save_xlsx_preserving(&src, &wb).expect("save");
    let xml = sheet_xml(&out);
    assert!(xml.contains("<f>C1+1</f><v>31</v></c>"), "{xml}");
    assert!(xml.contains("<f>A1*10</f><v>30</v></c>"), "{xml}");
    assert!(xml.contains("<f>AGGREGATE(9,0,A1)</f><v></v></c>"), "{xml}");
    assert_eq!(xml.matches("<v").count(), 6, "{xml}");
    let back = open_xlsx_bytes(&out).expect("reopen");
    assert_eq!(back.value(0, 1, 2), n(31.0));
    assert_eq!(back.value(0, 1, 5), Value::Bool(true));
}

#[test]
fn saved_values_are_kept_without_recalculation() {
    // 保存値がそろっている本は計算しない（古い値も、文字列の式の空の値もそのまま）
    let src = book(concat!(
        r#"<row r="1"><c r="A1"><v>2</v></c><c r="B1"><f>A1*10</f><v>999</v></c>"#,
        r#"<c r="C1" t="str"><f>""</f><v></v></c><c r="D1" t="str"><f>""</f><v/></c></row>"#,
    ));
    let wb = open_xlsx_bytes(&src).expect("open");
    assert_eq!(wb.value(0, 1, 2), n(999.0));
    let out = save_xlsx_preserving(&src, &wb).expect("save");
    assert_eq!(sheet_xml(&out), sheet_xml(&src));
}
