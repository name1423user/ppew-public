//! 保存できなくなる操作は始めない（`Workbook::apply`）。どの入口でも本は保存できるまま。

use ppew_sml::*;

fn insert(at: i32) -> Edit {
    Edit::InsertRows {
        sheet: 0,
        at,
        count: 1,
    }
}

/// 元の無い新しい表: 保存できない組み合わせ（ピボットと行の挿入）は始めない。やり直しの列は残る。
#[test]
fn a_new_book_refuses_what_it_cannot_write() {
    let mut wb = new_workbook().unwrap();
    wb.set_save_target(SaveTarget::New);
    for (r, (a, b)) in [("店", "数"), ("東", "1"), ("西", "2")]
        .into_iter()
        .enumerate()
    {
        wb.set_input(0, r as i32 + 1, 1, a).unwrap();
        wb.set_input(0, r as i32 + 1, 2, b).unwrap();
    }
    wb.apply(Edit::AddPivot {
        source_sheet: 0,
        source: (1, 1, 3, 2),
        dest: PivotDest::Cell {
            sheet: 0,
            row: 1,
            col: 5,
        },
        rows: vec![AxisField::Field(0)],
        cols: vec![],
        pages: vec![],
        data: vec![DataField {
            field: 1,
            name: "合計 / 数".into(),
            subtotal: Subtotal::Sum,
        }],
    })
    .unwrap();
    wb.set_input(0, 9, 1, "3").unwrap();
    wb.undo().unwrap();
    let e = wb.apply(insert(1)).unwrap_err();
    assert!(e.contains("ピボット") && e.contains("開き直す"), "{e}");
    assert!(save_xlsx_new(&wb).is_ok());
    assert!(wb.redo().unwrap().is_some());
    assert_eq!(wb.cell_input(0, 9, 1), "3");
    // 保存できる操作はそのまま。
    wb.apply(Edit::SetAutoFilter {
        sheet: 0,
        range: (1, 1, 3, 2),
    })
    .unwrap();
    assert!(save_xlsx_new(&wb).is_ok());
}

/// 開いた本: 行の挿入と条件付き書式の変更は、どちらの順でも保存できる。
#[test]
fn an_opened_book_saves_both_a_rule_change_and_an_insert() {
    let mut wb = new_workbook().unwrap();
    for (r, t) in ["a", "a", "b"].into_iter().enumerate() {
        wb.set_input(0, r as i32 + 1, 1, t).unwrap();
    }
    let original: std::sync::Arc<[u8]> = save_xlsx_new(&wb).unwrap().into();
    let open = || {
        let mut wb = open_xlsx_bytes(&original).unwrap();
        wb.set_save_target(SaveTarget::Preserving(original.clone()));
        wb
    };
    let cf = Edit::AddCondFormat {
        sheet: 0,
        ranges: vec![(1, 1, 3, 1)],
        rule: CfRuleSpec::CellValue {
            op: CfOp::GreaterThan,
            value: "1".into(),
            value2: None,
            style: CfStyle {
                fill: Some(0xff0000),
                ..Default::default()
            },
        },
    };
    let mut wb = open();
    wb.apply(insert(1)).unwrap();
    wb.apply(cf.clone()).unwrap();
    let back = open_xlsx_bytes(&save_xlsx_preserving(&original, &wb).unwrap()).unwrap();
    assert_eq!(back.cond_formats(0)[0].sqref, "A1:A3");
    wb.undo().unwrap();
    wb.undo().unwrap();
    wb.apply(cf).unwrap();
    wb.apply(insert(1)).unwrap();
    let back = open_xlsx_bytes(&save_xlsx_preserving(&original, &wb).unwrap()).unwrap();
    assert_eq!(back.cond_formats(0)[0].sqref, "A2:A4");

    // 掃除（重複した行の削除）は `apply_clean` から来る。シートの操作のあとでも保存できる。
    let mut wb = open();
    wb.apply(Edit::AddSheet { at: 0, name: None }).unwrap();
    let all = (1, 1, 1_048_576, 16_384);
    let mut picks = wb.clean_scan(1, all).unwrap();
    picks.retain(|c| c.kind == CleanKind::DuplicateRow);
    assert!(!picks.is_empty());
    wb.apply_clean(1, all, &picks).unwrap();
    let back = open_xlsx_bytes(&save_xlsx_preserving(&original, &wb).unwrap()).unwrap();
    assert_eq!(back.sheet_names(), wb.sheet_names());
    assert_eq!(back.cell_input(1, 2, 1), "b");
}
