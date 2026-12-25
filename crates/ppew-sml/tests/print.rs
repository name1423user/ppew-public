//! SH-M2-10b: 印刷設定の取得（元の XML から）。

use ppew_sml::{PrintSetupInfo, open_xlsx_bytes};

fn open() -> ppew_sml::Workbook {
    open_fixture("print_setup.xlsx")
}

fn open_fixture(name: &str) -> ppew_sml::Workbook {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    open_xlsx_bytes(&std::fs::read(p).expect("見本")).expect("開く")
}

#[test]
fn sheet1_values() {
    assert_eq!(
        open().print_setup(0),
        PrintSetupInfo {
            paper: Some(8),
            landscape: true,
            margins_in: [0.5, 1.0, 0.25, 1.5],
            scale_pct: Some(80),
            fit_to_width: true,
            fit_to_height: None,
            print_area: Some((1, 1, 9, 3)),
            fit_to_page: true,
            fit_to_width_pages: Some(1),
            row_breaks: vec![],
            col_breaks: vec![],
            title_rows: None,
            page_edited: false,
            area_edited: false,
        }
    );
}

#[test]
fn other_and_out_of_range_are_default() {
    let w = open();
    assert_eq!(w.print_setup(1), PrintSetupInfo::default());
    assert_eq!(w.print_setup(9), PrintSetupInfo::default());
    assert_eq!(PrintSetupInfo::default().margins_in, [0.7, 0.75, 0.7, 0.75]);
}

/// SH-M5-5r2b: 手動の改ページと fitToPage（自動の幅・高さ）。
#[test]
fn manual_breaks_and_fit_to_page() {
    let w = open_fixture("print_breaks.xlsx");
    let s1 = w.print_setup(0);
    // 行 20 は man なし（自動）なので入らない
    assert_eq!((s1.row_breaks, s1.col_breaks), (vec![5, 10], vec![3]));
    assert!(s1.fit_to_page);
    assert_eq!(
        (
            s1.fit_to_width,
            s1.fit_to_width_pages,
            s1.fit_to_height,
            s1.scale_pct
        ),
        (false, None, None, Some(50))
    );
    // 壊れた brk だけのシートは改ページなし
    let s2 = w.print_setup(1);
    assert_eq!((s2.row_breaks, s2.col_breaks), (vec![], vec![]));
    assert!(s2.fit_to_page && s2.fit_to_width);
    assert_eq!(
        (s2.fit_to_width_pages, s2.fit_to_height),
        (Some(2), Some(3))
    );
}
