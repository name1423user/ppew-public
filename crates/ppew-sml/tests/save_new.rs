//! SH-M5-3b: 元の zip が無いブック（.xls・.csv）を新しい .xlsx に書く（AC-004・005）。
#![allow(clippy::disallowed_methods)]

use ppew_sml::*;

fn fixture(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).expect("見本を読めない")
}

/// 環境変数 PPEW_SML_DUMP があれば保存したファイルを書き出す（openpyxl での確かめ用）。
fn dump(name: &str, bytes: &[u8]) {
    if let Ok(dir) = std::env::var("PPEW_SML_DUMP") {
        std::fs::write(format!("{dir}/{name}"), bytes).expect("書けない");
    }
}

fn reopen(wb: &Workbook, name: &str) -> Workbook {
    let out = save_xlsx_new(wb).expect("保存できない");
    dump(name, &out);
    // 上限つきの検証（ppew-core::package）を通る .xlsx であること
    open_xlsx_bytes(&out).expect("開き直せない")
}

fn t(s: &str) -> Value {
    Value::Text(s.into())
}

#[test]
fn save_new_xls_keeps_values_formulas_and_sheet_name() {
    let mut wb = open_bytes(&fixture("mini.xls")).expect("開けない");
    wb.set_input(0, 3, 1, "=A1+1").expect("入力");
    let back = reopen(&wb, "save_new_xls.xlsx");
    assert_eq!(back.sheet_names(), vec!["Data".to_string()]);
    assert_eq!(back.value(0, 1, 1), Value::Number(42.0));
    assert_eq!(back.value(0, 1, 2), t("hi"));
    // 文字の "=1" は文字のまま
    assert_eq!(back.value(0, 2, 1), t("=1"));
    assert_eq!(back.cell_input(0, 3, 1), "=A1+1");
    assert_eq!(back.value(0, 3, 1), Value::Number(43.0));
    let f = back.formula_cells();
    assert_eq!(f.len(), 1);
    assert_eq!((f[0].row, f[0].col, f[0].formula.as_str()), (3, 1, "=A1+1"));
}

#[test]
fn save_new_csv_text_is_not_evaluated() {
    let src = "=1+1,0012,1.50,3\n日本語,\"a,b\",-2.5,TRUE\n";
    let (wb, _) = open_csv_bytes(src.as_bytes(), &CsvOptions::default()).expect("開けない");
    let back = reopen(&wb, "save_new_csv.xlsx");
    assert!(back.formula_cells().is_empty());
    let row = |r| (1..=4).map(|c| back.value(0, r, c)).collect::<Vec<_>>();
    assert_eq!(
        row(1),
        [t("=1+1"), t("0012"), Value::Number(1.5), Value::Number(3.0)]
    );
    assert_eq!(
        row(2),
        [t("日本語"), t("a,b"), Value::Number(-2.5), t("TRUE")]
    );
    assert_eq!(back.cell_text(0, 1, 1), "=1+1");
}

#[test]
fn save_new_empty_csv_writes_an_openable_book() {
    let (wb, _) = open_csv_bytes(b"", &CsvOptions::default()).expect("開けない");
    let back = reopen(&wb, "save_new_empty.xlsx");
    assert_eq!(back.sheet_names().len(), 1);
    assert_eq!(back.sheet_dims(0), (0, 0));
}

#[test]
fn save_new_keeps_added_sheet_and_number_format() {
    let (mut wb, _) = open_csv_bytes(b"1,2\n", &CsvOptions::default()).expect("開けない");
    wb.apply(Edit::AddSheet {
        at: 1,
        name: Some("集計".into()),
    })
    .expect("シート");
    wb.set_input(1, 1, 1, "=SUM(Sheet1!A1:B1)").expect("入力");
    wb.apply(Edit::SetFormat {
        sheet: 0,
        range: (1, 1, 1, 1),
        change: FormatChange {
            num_fmt: Some("0.00".into()),
            ..Default::default()
        },
    })
    .expect("書式");
    let back = reopen(&wb, "save_new_sheets.xlsx");
    assert_eq!(back.sheet_names()[1], "集計");
    assert_eq!(back.cell_input(1, 1, 1), "=SUM(Sheet1!A1:B1)");
    assert_eq!(back.value(1, 1, 1), Value::Number(3.0));
    assert_eq!(back.cell_text(0, 1, 1), "1.00");
}

#[test]
fn save_new_keeps_filter_until_undone() {
    let (mut wb, _) = open_csv_bytes(b"a\n1\n2\n", &CsvOptions::default()).expect("開けない");
    wb.apply(Edit::SetAutoFilter {
        sheet: 0,
        range: (1, 1, 3, 1),
    })
    .expect("フィルター");
    let back = reopen(&wb, "save_new_filter.xlsx");
    assert_eq!(back.auto_filter(0), wb.auto_filter(0));
    assert!(back.auto_filter(0).is_some());
    wb.undo().expect("元に戻す");
    let back = reopen(&wb, "save_new_no_filter.xlsx");
    assert!(back.auto_filter(0).is_none());
}

/// SH-M5-5u2a: 新しい表（シート1つ・空）を書いて開き直せる。
#[test]
fn save_new_blank_workbook_reopens() {
    let mut wb = new_workbook().expect("作れない");
    assert_eq!(wb.sheet_names(), vec!["Sheet1".to_string()]);
    assert_eq!(wb.sheet_dims(0), (0, 0));
    assert!(wb.warnings().is_empty());
    let empty = reopen(&wb, "save_new_blank_empty.xlsx");
    assert_eq!(empty.sheet_names(), vec!["Sheet1".to_string()]);
    assert_eq!(empty.sheet_dims(0), (0, 0));
    wb.set_input(0, 1, 1, "2").expect("入力");
    wb.set_input(0, 2, 1, "=A1*3").expect("入力");
    let back = open_bytes(&save_xlsx_new(&wb).expect("保存")).expect("開き直せない");
    assert_eq!(back.value(0, 1, 1), Value::Number(2.0));
    assert_eq!(back.cell_input(0, 2, 1), "=A1*3");
    assert_eq!(back.value(0, 2, 1), Value::Number(6.0));
}
