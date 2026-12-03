//! SH-M5-4e: 開いた時から変えたセルのある行（`Workbook::edited_rows`）と、保存を画面の外で作れること。
use ppew_sml::*;

fn open() -> (Vec<u8>, Workbook) {
    let p = format!(
        "{}/../../tests/fixtures/preserve_parts.xlsx",
        env!("CARGO_MANIFEST_DIR")
    );
    let b = std::fs::read(p).unwrap();
    let wb = open_xlsx_bytes(&b).unwrap();
    (b, wb)
}

#[test]
fn edited_rows_lists_sheet_and_zero_based_row_once() {
    let (_, mut wb) = open();
    assert_eq!(wb.edited_rows(), vec![]);
    wb.set_input(1, 9, 2, "x").unwrap();
    wb.set_input(0, 5, 1, "1").unwrap();
    wb.set_input(0, 5, 3, "2").unwrap();
    wb.set_input(0, 1, 4, "3").unwrap();
    assert_eq!(wb.edited_rows(), vec![(0, 0), (0, 4), (1, 8)]);
}

#[test]
fn edited_rows_follow_undo_and_redo() {
    let (_, mut wb) = open();
    wb.set_input(0, 5, 1, "1").unwrap();
    wb.set_input(0, 7, 1, "2").unwrap();
    wb.undo().unwrap();
    assert_eq!(wb.edited_rows(), vec![(0, 4)]);
    wb.redo().unwrap();
    assert_eq!(wb.edited_rows(), vec![(0, 4), (0, 6)]);
    wb.undo().unwrap();
    wb.undo().unwrap();
    assert_eq!(wb.edited_rows(), vec![]);
    // 開いた時と同じ中身に戻した行も外れる（A1=10）
    wb.set_input(0, 1, 1, "11").unwrap();
    assert_eq!(wb.edited_rows(), vec![(0, 0)]);
    wb.set_input(0, 1, 1, "10").unwrap();
    assert_eq!(wb.edited_rows(), vec![]);
}

#[test]
fn edited_rows_survive_save() {
    let (orig, mut wb) = open();
    wb.set_input(0, 5, 1, "1").unwrap();
    save_xlsx_preserving(&orig, &wb).unwrap();
    // 保存は毎回開いた時のバイト列から作るので、前の保存より前の編集も次の保存で要る（D-043）
    assert_eq!(wb.edited_rows(), vec![(0, 4)]);
}

#[test]
fn edited_rows_move_with_inserted_and_deleted_rows() {
    let (_, mut wb) = open();
    wb.set_input(0, 5, 1, "1").unwrap();
    wb.set_input(0, 8, 1, "2").unwrap();
    wb.apply(Edit::InsertRows {
        sheet: 0,
        at: 2,
        count: 3,
    })
    .unwrap();
    assert_eq!(wb.edited_rows(), vec![(0, 7), (0, 10)]);
    // 編集した 8 行目（今の 11 行目）を消すと外れる
    wb.apply(Edit::DeleteRows {
        sheet: 0,
        at: 11,
        count: 1,
    })
    .unwrap();
    assert_eq!(wb.edited_rows(), vec![(0, 7)]);
    wb.undo().unwrap();
    wb.undo().unwrap();
    assert_eq!(wb.edited_rows(), vec![(0, 4), (0, 7)]);
}

#[test]
fn edited_rows_follow_sheet_order() {
    let (_, mut wb) = open();
    wb.set_input(0, 2, 1, "1").unwrap();
    wb.set_input(1, 3, 1, "2").unwrap();
    wb.apply(Edit::MoveSheet { sheet: 0, to: 1 }).unwrap();
    assert_eq!(wb.edited_rows(), vec![(0, 2), (1, 1)]);
    wb.apply(Edit::DeleteSheet { sheet: 0 }).unwrap();
    assert_eq!(wb.edited_rows(), vec![(0, 1)]);
}

/// 保存のバイト列づくりに `&Workbook` を別のスレッドへ渡せる（Sync）。持ち主ごと渡すこともできる（Send）。
#[test]
fn workbook_can_be_saved_off_thread() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<Workbook>();
    let (orig, mut wb) = open();
    wb.set_input(0, 5, 1, "1").unwrap();
    let here = save_xlsx_preserving(&orig, &wb).unwrap();
    let there = std::thread::spawn(move || save_xlsx_preserving(&orig, &wb).unwrap())
        .join()
        .unwrap();
    assert_eq!(here, there);
}
