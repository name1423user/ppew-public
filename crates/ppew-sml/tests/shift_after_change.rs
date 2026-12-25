//! 開いた後に変えたもの（後から出来たシートを指す式・入力規則）も、行と列の挿入の後に保存できる。
use ppew_sml::*;

fn insert_col(sheet: u32) -> Edit {
    Edit::InsertColumns {
        sheet,
        at: 1,
        count: 1,
    }
}

#[test]
fn a_formula_to_a_sheet_added_later_is_saved_shifted() {
    let mut new = new_workbook().unwrap();
    new.set_input(0, 1, 1, "=Later!A1").unwrap();
    let orig = save_xlsx_new(&new).unwrap();
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.apply(Edit::AddSheet {
        at: 1,
        name: Some("Later".into()),
    })
    .unwrap();
    wb.apply(insert_col(1)).unwrap();
    assert_eq!(wb.cell_input(0, 1, 1), "=Later!B1");
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.cell_input(0, 1, 1), "=Later!B1");
}

#[test]
fn a_changed_validation_is_saved_after_inserting() {
    let mut new = new_workbook().unwrap();
    new.set_input(0, 1, 1, "x").unwrap();
    let orig = save_xlsx_new(&new).unwrap();
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    let rule = Validation {
        value1: "=$C$1:$C$3".into(),
        ..Validation::new(vec![(2, 2, 4, 2)], ValidationKind::List)
    };
    wb.apply(Edit::AddValidation { sheet: 0, rule }).unwrap();
    wb.apply(insert_col(0)).unwrap();
    let saved = save_xlsx_preserving(&orig, &wb).unwrap();
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.validations(0), wb.validations(0));
    assert_eq!(back.validations(0)[0].ranges, [(2, 3, 4, 3)]);
    assert_eq!(back.validations(0)[0].value1, "=$D$1:$D$3");
}

#[test]
fn a_formula_to_a_sheet_added_then_renamed_is_saved_with_the_new_name() {
    let mut new = new_workbook().unwrap();
    new.set_input(0, 1, 1, "=Later!A1").unwrap();
    let orig = save_xlsx_new(&new).unwrap();
    for (edit, want) in [
        (
            Edit::RenameSheet {
                sheet: 1,
                name: "集計".into(),
            },
            "=集計!A1",
        ),
        (Edit::DeleteSheet { sheet: 1 }, "=#REF!"),
    ] {
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        wb.apply(Edit::AddSheet {
            at: 1,
            name: Some("Later".into()),
        })
        .unwrap();
        wb.apply(edit).unwrap();
        assert_eq!(wb.cell_input(0, 1, 1), want);
        let saved = save_xlsx_preserving(&orig, &wb).unwrap();
        let back = open_xlsx_bytes(&saved).unwrap();
        assert_eq!(back.cell_input(0, 1, 1), want);
    }
}
