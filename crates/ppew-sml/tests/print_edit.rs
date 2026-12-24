//! 印刷設定の変更: 元に戻す・.xlsx への保存と開き直し・行の挿入での範囲のずれ。

use ppew_sml::{
    Edit, PrintSetupInfo, Workbook, open_xlsx_bytes, save_xlsx_new, save_xlsx_preserving,
};

fn set(wb: &mut Workbook, f: impl FnOnce(&mut PrintSetupInfo)) {
    let mut setup = wb.print_setup(0);
    f(&mut setup);
    wb.apply(Edit::SetPrint { sheet: 0, setup }).unwrap();
}

fn view(s: &PrintSetupInfo) -> PrintSetupInfo {
    PrintSetupInfo {
        page_edited: false,
        area_edited: false,
        ..s.clone()
    }
}

#[test]
fn set_print_saves_reopens_and_undoes() {
    let base = save_xlsx_new(&ppew_sml::new_workbook().unwrap()).unwrap();
    let mut wb = open_xlsx_bytes(&base).unwrap();
    let before = wb.print_setup(0);
    set(&mut wb, |p| {
        p.paper = Some(8);
        p.landscape = true;
        p.fit_to_page = true;
        p.fit_to_width = true;
        p.fit_to_width_pages = Some(1);
        p.fit_to_height = None;
        p.print_area = Some((1, 1, 4, 3));
    });
    let want = view(&wb.print_setup(0));
    let saved = save_xlsx_preserving(&base, &wb).unwrap();
    assert_eq!(open_xlsx_bytes(&saved).unwrap().print_setup(0), want);

    // 開き直した本で拡大率に戻し、範囲を解除する
    let mut again = open_xlsx_bytes(&saved).unwrap();
    set(&mut again, |p| {
        p.fit_to_page = false;
        p.fit_to_width = false;
        p.fit_to_width_pages = None;
        p.scale_pct = Some(80);
        p.print_area = None;
    });
    let want = view(&again.print_setup(0));
    let second = save_xlsx_preserving(&saved, &again).unwrap();
    assert_eq!(open_xlsx_bytes(&second).unwrap().print_setup(0), want);

    wb.undo().unwrap();
    assert_eq!(wb.print_setup(0), before);
    assert_eq!(save_xlsx_preserving(&base, &wb).unwrap(), base);
    wb.redo().unwrap();
    assert_eq!(wb.print_setup(0).paper, Some(8));
}

#[test]
fn new_book_keeps_print_setup() {
    let mut wb = ppew_sml::new_workbook().unwrap();
    set(&mut wb, |p| {
        p.paper = Some(11);
        p.print_area = Some((0, 0, 2, 2));
    });
    let back = open_xlsx_bytes(&save_xlsx_new(&wb).unwrap()).unwrap();
    assert_eq!(back.print_setup(0).paper, Some(11));
    assert_eq!(back.print_setup(0).print_area, Some((0, 0, 2, 2)));
}

#[test]
fn print_area_follows_inserted_and_deleted_rows() {
    let base = save_xlsx_new(&ppew_sml::new_workbook().unwrap()).unwrap();
    let mut wb = open_xlsx_bytes(&base).unwrap();
    set(&mut wb, |p| p.print_area = Some((2, 0, 5, 1)));
    wb.apply(Edit::InsertRows {
        sheet: 0,
        at: 1,
        count: 2,
    })
    .unwrap();
    assert_eq!(wb.print_setup(0).print_area, Some((4, 0, 7, 1)));
    let saved = save_xlsx_preserving(&base, &wb).unwrap();
    assert_eq!(
        open_xlsx_bytes(&saved).unwrap().print_setup(0).print_area,
        Some((4, 0, 7, 1))
    );
    wb.apply(Edit::DeleteRows {
        sheet: 0,
        at: 6,
        count: 10,
    })
    .unwrap();
    assert_eq!(wb.print_setup(0).print_area, Some((4, 0, 4, 1)));
    wb.apply(Edit::DeleteRows {
        sheet: 0,
        at: 1,
        count: 10,
    })
    .unwrap();
    assert_eq!(wb.print_setup(0).print_area, None);
}
