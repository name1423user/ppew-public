//! `t="n"` と書かれていて値も式も無いセル（罫線だけ）は空。0 にしない。

use ppew_core::package::{Limits, open_package_bytes};
use ppew_ooxml::PartChanges;
use ppew_sml::*;

const SHEET: &str = "/xl/worksheets/sheet1.xml";

fn sheet_xml(bytes: &[u8]) -> String {
    let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).unwrap();
    String::from_utf8(pkg.read_xml_part(SHEET).unwrap()).unwrap()
}

#[test]
fn blank_number_cell_is_empty_and_not_saved_as_zero() {
    let mut wb = new_workbook().unwrap();
    wb.set_input(0, 1, 1, "4").unwrap();
    wb.set_input(0, 2, 1, "6").unwrap();
    wb.set_input(0, 3, 1, "99").unwrap();
    wb.set_input(0, 1, 2, "=AVERAGE(A1:A3)").unwrap();
    wb.set_input(0, 2, 2, "=COUNT(A1:A3)").unwrap();
    let base = save_xlsx_new(&wb).unwrap();

    // A3 を「t="n" で値も式も無い」セルにする
    let xml = sheet_xml(&base);
    let a = xml.find("<c r=\"A3\"").unwrap();
    let b = a + xml[a..].find("</c>").unwrap() + 4;
    let xml = format!("{}<c r=\"A3\" t=\"n\"/>{}", &xml[..a], &xml[b..]);
    let pkg = open_package_bytes(base, &Limits::default()).unwrap();
    let mut changes = PartChanges::new();
    changes.insert(SHEET.to_string(), xml.into_bytes());
    let orig = ppew_ooxml::save_with_parts_to_vec(&pkg, &changes, &[]).unwrap();

    let mut wb = open_xlsx_bytes(&orig).unwrap();
    assert_eq!(wb.cell_text(0, 3, 1), "");
    // 別の編集で再計算させる
    wb.set_input(0, 1, 1, "2").unwrap();
    assert_eq!(wb.cell_text(0, 1, 2), "4");
    assert_eq!(wb.cell_text(0, 2, 2), "2");
    for out in [
        save_xlsx_preserving(&orig, &wb).unwrap(),
        save_xlsx_new(&wb).unwrap(),
    ] {
        let xml = sheet_xml(&out);
        let a = xml.find("<c r=\"A3\"").unwrap();
        let end = a + xml[a..].find('>').unwrap();
        assert!(xml[..end].ends_with('/'), "{xml}");
    }
}

/// 空のマス（数の 0）の年・月・日は Excel と同じく 1900・1・0（#NUM! にしない）。
#[test]
fn blank_cell_date_parts_match_excel() {
    let mut wb = new_workbook().unwrap();
    for (col, f) in ["=YEAR(A20)", "=MONTH(A20)", "=DAY(A20)"]
        .into_iter()
        .enumerate()
    {
        wb.set_input(0, 1, col as i32 + 1, f).unwrap();
    }
    let got: Vec<_> = (1..=3).map(|c| wb.cell_text(0, 1, c)).collect();
    assert_eq!(got, ["1900", "1", "0"]);
}
