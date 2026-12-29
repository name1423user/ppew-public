//! XML に書けない字は、どの入力の経路でも .xlsx に出ない。

use ppew_sml::*;

const DIRTY: &str = "a\u{b}b\u{1}c\u{1f}d\u{fffe}e";

#[test]
fn dirty_text_from_every_input_is_saved_as_clean_xml() {
    let mut wb = new_workbook().unwrap();
    wb.set_input(0, 1, 1, DIRTY).unwrap();
    wb.apply(Edit::SetInputs {
        sheet: 0,
        cells: vec![(2, 1, DIRTY.into()), (3, 1, format!("=\"{DIRTY}\""))],
    })
    .unwrap();
    wb.apply(Edit::RenameSheet {
        sheet: 0,
        name: DIRTY.into(),
    })
    .unwrap();
    let (csv, _) = open_csv_bytes(DIRTY.as_bytes(), &CsvOptions::default()).unwrap();
    assert_eq!(csv.cell_input(0, 1, 1), "a\nbcde");

    let orig = save_xlsx_new(&wb).unwrap();
    let back = open_xlsx_bytes(&orig).unwrap();
    assert_eq!(back.sheet_names(), ["abcde"]);
    for row in 1..=3 {
        assert_eq!(back.cell_text(0, row, 1), "a\nbcde", "{row}");
    }
    // 読んだままの部品を残す保存でも同じ
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.set_save_target(SaveTarget::Preserving(orig.clone().into()));
    wb.set_input(0, 4, 1, DIRTY).unwrap();
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    assert_eq!(open_xlsx_bytes(&out).unwrap().cell_text(0, 4, 1), "a\nbcde");
}
