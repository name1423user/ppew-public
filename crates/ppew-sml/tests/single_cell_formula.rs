//! 答えが1マスの式は書き戻して保存でき、広がる式は入れた時に断る。

use ppew_core::package::{Limits, open_package_bytes};
use ppew_sml::*;

fn sheet_xml(bytes: &[u8]) -> String {
    let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).unwrap();
    String::from_utf8(pkg.read_xml_part("/xl/worksheets/sheet1.xml").unwrap()).unwrap()
}

/// A2:A13 は月初の日付、B は文字、C は 1〜12、D は 2〜5、H1 は名前 tax の指す 3。
fn original() -> Vec<u8> {
    let mut wb = new_workbook().unwrap();
    for m in 1..=12 {
        wb.set_input(0, m + 1, 1, &format!("2026/{m}/1")).unwrap();
        wb.set_input(0, m + 1, 2, "ab").unwrap();
        wb.set_input(0, m + 1, 3, &m.to_string()).unwrap();
    }
    for row in 2..=5 {
        wb.set_input(0, row, 4, &row.to_string()).unwrap();
    }
    wb.set_input(0, 1, 8, "3").unwrap();
    let base = save_xlsx_new(&wb).unwrap();
    let pkg = open_package_bytes(base, &Limits::default()).unwrap();
    let book = String::from_utf8(pkg.read_xml_part("/xl/workbook.xml").unwrap()).unwrap();
    let name = "<definedName name=\"tax\">Sheet1!$H$1</definedName>";
    let book = if book.contains("<definedNames/>") {
        book.replace(
            "<definedNames/>",
            &format!("<definedNames>{name}</definedNames>"),
        )
    } else if book.contains("</definedNames>") {
        book.replace("</definedNames>", &format!("{name}</definedNames>"))
    } else {
        book.replace(
            "</sheets>",
            &format!("</sheets><definedNames>{name}</definedNames>"),
        )
    };
    let changes = [("/xl/workbook.xml".to_string(), book.into_bytes())].into();
    ppew_ooxml::save_with_parts_to_vec(&pkg, &changes, &[]).unwrap()
}

fn open(orig: &[u8]) -> Workbook {
    let mut wb = open_xlsx_bytes(orig).unwrap();
    wb.set_save_target(SaveTarget::Preserving(orig.into()));
    wb
}

#[test]
fn single_cell_formulas_survive_save_and_reopen() {
    let orig = original();
    // (式, 答え, Excel に配列数式として書く)
    let cases = [
        ("=tax*2", "6", false),
        ("=ROUND(tax,0)", "3", false),
        ("=SUM(tax)", "3", false),
        ("=SUMPRODUCT((MONTH(A2:A13)=1)*C2:C13)", "1", false),
        ("=SUMPRODUCT(LEN(B2:B13))", "24", false),
        // 1つの値を取る関数も、SUMPRODUCT の中では範囲を1つずつ計算する
        ("=SUMPRODUCT(ROUND(C2:C13,0))", "78", false),
        ("=SUMPRODUCT(ISNUMBER(C2:C13)*C2:C13)", "78", false),
        ("=SUMPRODUCT(1/COUNTIF(C2:C13,C2:C13))", "12", false),
        ("=SUMPRODUCT((MOD(C2:C13,2)=0)*C2:C13)", "42", false),
        ("=SUMPRODUCT(--ISBLANK(C2:C15))", "2", false),
        (
            "=SUMPRODUCT(--ISNUMBER(SEARCH(\"a\",B2:B13)),C2:C13)",
            "78",
            false,
        ),
        ("=LOOKUP(2,1/(C2:C13>0),C2:C13)", "12", false),
        ("=SUM(C2:C13)", "78", false),
        ("=SUM(LEN(B2:B13))", "24", true),
        ("=SUM((C2:C13>6)*C2:C13)", "57", true),
        ("=SUMPRODUCT(IF(C2:C13>6,C2:C13,0))", "57", true),
    ];
    for (f, answer, array) in cases {
        let mut wb = open(&orig);
        wb.set_input(0, 1, 9, f).unwrap();
        assert_eq!(wb.cell_text(0, 1, 9), answer, "{f}");
        let out = save_xlsx_preserving(&orig, &wb).unwrap_or_else(|e| panic!("{f} {e:?}"));
        let xml = sheet_xml(&out);
        assert_eq!(
            xml.contains("<f t=\"array\" ref=\"I1\">"),
            array,
            "{f}\n{xml}"
        );
        // 新しい .xlsx も同じ意味で開ける
        let new = open_xlsx_bytes(&save_xlsx_new(&wb).unwrap()).unwrap();
        assert_eq!(new.cell_text(0, 1, 9), answer, "{f}");

        let mut back = open(&out);
        assert_eq!(back.cell_input(0, 1, 9), f);
        assert_eq!(back.cell_text(0, 1, 9), answer, "{f}");
        // その後の別の編集も保存され、式の保存値も追う
        back.set_input(0, 13, 3, "22").unwrap();
        back.set_input(0, 1, 8, "4").unwrap();
        let again = save_xlsx_preserving(&out, &back).unwrap_or_else(|e| panic!("{f} {e:?}"));
        let want = back.cell_text(0, 1, 9);
        let xml = sheet_xml(&again);
        let cell = &xml[xml.find("<c r=\"I1\"").unwrap()..];
        let cell = &cell[..cell.find("</c>").unwrap()];
        assert!(cell.ends_with(&format!("<v>{want}</v>")), "{f} {cell}");
        assert_eq!(open(&again).cell_text(0, 1, 8), "4");
    }
}

#[test]
fn spilling_formula_is_refused_and_later_edits_save() {
    let orig = original();
    let mut wb = open(&orig);
    let e = wb.set_input(0, 1, 9, "=D2:D5*2").unwrap_err();
    assert!(e.starts_with("I1 の式は"), "{e}");
    assert_eq!(wb.cell_input(0, 1, 9), "");
    assert_eq!(wb.cell_text(0, 2, 9), "");
    // 貼り付けなど他の入力も同じ
    let e = wb
        .apply(Edit::SetInputs {
            sheet: 0,
            cells: vec![(1, 10, "1".into()), (1, 11, "=D2:D5*2".into())],
        })
        .unwrap_err();
    assert!(e.starts_with("K1 の式は"), "{e}");
    assert_eq!(wb.cell_input(0, 1, 10), "");
    // 広がれない（下が埋まっている）式も断る
    let e = wb.set_input(0, 1, 3, "=D2:D5*2").unwrap_err();
    assert!(e.starts_with("C1 の式は"), "{e}");
    wb.set_input(0, 1, 12, "=SUM(D2:D5)").unwrap();
    wb.set_input(0, 1, 9, "5").unwrap();
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    assert_eq!(open(&out).cell_text(0, 1, 9), "5");
}
