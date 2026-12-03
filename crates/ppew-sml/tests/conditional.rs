//! SH-M2-6a: 条件付き書式（IronCalc が読み、計算結果で評価）と書式だけのセルの取得。

use ppew_sml::{Workbook, open_xlsx_bytes};

fn open(name: &str) -> Workbook {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    open_xlsx_bytes(&std::fs::read(p).expect("見本")).expect("開く")
}

#[test]
fn cell_is_boundary() {
    let w = open("cond_basic.xlsx");
    // A = 5, 10, 11, 20（> 10）。ちょうど 10 は当たらない。
    assert_eq!(w.conditional_format(0, 0, 0), None);
    assert_eq!(w.conditional_format(0, 1, 0), None);
    for row in [2, 3] {
        let d = w.conditional_format(0, row, 0).expect("当たる");
        assert_eq!(d.fill, Some(0xFF0000));
        assert_eq!((d.bold, d.data_bar, d.icon), (None, None, None));
    }
}

#[test]
fn color_scale_two_colors() {
    let w = open("cond_basic.xlsx");
    let fills: Vec<_> = (0..3)
        .map(|r| w.conditional_format(0, r, 1).and_then(|d| d.fill))
        .collect();
    assert_eq!(fills, [Some(0xFFFFFF), Some(0xFF8080), Some(0xFF0000)]);
}

#[test]
fn data_bar_length() {
    let w = open("cond_basic.xlsx");
    let lens: Vec<_> = (0..3)
        .map(|r| {
            w.conditional_format(0, r, 2)
                .and_then(|d| d.data_bar)
                .map(|b| b.len)
        })
        .collect();
    assert_eq!(lens, [Some(0.0), Some(1.0 / 3.0), Some(1.0)]);
    let bar = w
        .conditional_format(0, 2, 2)
        .and_then(|d| d.data_bar)
        .expect("bar");
    assert_eq!(bar.color, 0x638EC6);
}

#[test]
fn expression_bold_blue() {
    let w = open("cond_basic.xlsx");
    assert_eq!(w.conditional_format(0, 0, 3), None);
    for row in [1, 2] {
        let d = w.conditional_format(0, row, 3).expect("当たる");
        assert_eq!(
            (d.bold, d.text_color, d.fill),
            (Some(true), Some(0x0000FF), None)
        );
    }
}

#[test]
fn edit_changes_result() {
    let mut w = open("cond_basic.xlsx");
    // A2 = 10 → 11 で当たり、A4 = 20 → 3 で外れる（行・列は 1 始まり）。
    w.set_input(0, 2, 1, "11").expect("入力");
    assert!(w.conditional_format(0, 1, 0).is_some());
    w.set_input(0, 4, 1, "3").expect("入力");
    assert_eq!(w.conditional_format(0, 3, 0), None);
}

#[test]
fn out_of_range_is_none() {
    let w = open("cond_basic.xlsx");
    assert_eq!(w.conditional_format(0, 1_048_576, 0), None);
    assert_eq!(w.conditional_format(9, 0, 0), None);
    assert_eq!(w.conditional_format(0, u32::MAX, 0), None);
}

#[test]
fn styled_cells_lists_fill_only_cells() {
    let w = open("cond_basic.xlsx");
    assert_eq!(w.styled_cells(0), [(0, 4)]);
    assert!(w.styled_cells(5).is_empty());
    assert_eq!(w.cell_style(0, 0, 4).fill, Some(0xFFFF00));
}

#[test]
fn warning_only_for_unread_rules() {
    assert!(open("cond_basic.xlsx").warnings().is_empty());
    let w = open("cond_unread.xlsx");
    assert_eq!(w.warnings(), ["条件付き書式の一部は表示のみ・未対応です"]);
    assert!(w.conditional_format(0, 2, 0).is_some());
}
