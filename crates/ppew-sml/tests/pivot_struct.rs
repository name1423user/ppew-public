//! ピボットのある本の行・列の挿入削除（struct_pivot.rs）。見本 pivot_basic.xlsx は Data!A1:D6 が元で、
//! Report（2枚目）の A3 に表（上にフィルター1つ）。

use ppew_core::package::{Limits, open_package_bytes};
use ppew_sml::*;
use std::sync::Arc;

fn orig() -> Vec<u8> {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/pivot_basic.xlsx"
    );
    std::fs::read(p).expect("見本を読めない")
}

fn part(bytes: &[u8], name: &str) -> String {
    let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).expect("開けない");
    String::from_utf8(pkg.read_part(name).expect("部品が無い")).expect("UTF-8")
}

fn book(o: &[u8]) -> Workbook {
    let mut wb = open_xlsx_bytes(o).unwrap();
    wb.set_save_target(SaveTarget::Preserving(Arc::from(o)));
    wb
}

const TABLE: &str = "/xl/pivotTables/pivotTable1.xml";
const CACHE: &str = "/xl/pivotCache/pivotCacheDefinition1.xml";

#[test]
fn pivot_struct_moves_table_and_source() {
    let o = orig();
    let mut wb = book(&o);
    let before = wb.pivots(1)[0].location;
    for edit in [
        // Data: 元の範囲の上に2行、中に1行、左に1列
        Edit::InsertRows {
            sheet: 0,
            at: 1,
            count: 2,
        },
        Edit::InsertRows {
            sheet: 0,
            at: 5,
            count: 1,
        },
        Edit::InsertColumns {
            sheet: 0,
            at: 1,
            count: 1,
        },
        // Report: 表の上に2行、左に1列
        Edit::InsertRows {
            sheet: 1,
            at: 1,
            count: 2,
        },
        Edit::InsertColumns {
            sheet: 1,
            at: 1,
            count: 1,
        },
    ] {
        wb.apply(edit).unwrap();
    }
    let (r0, c0, r1, c1) = before;
    assert_eq!(wb.pivots(1)[0].location, (r0 + 2, c0 + 1, r1 + 2, c1 + 1));
    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    let table = part(&saved, TABLE);
    assert!(table.contains("<location ref=\"B5:G8\""), "{table}");
    let cache = part(&saved, CACHE);
    assert!(cache.contains("ref=\"B3:E9\""), "{cache}");
    assert_eq!(
        part(&saved, TABLE).replace("B5:G8", "A3:F6"),
        part(&o, TABLE)
    );
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.pivots(1)[0].location, wb.pivots(1)[0].location);
    assert_eq!(back.pivots(1)[0].cache.source, wb.pivots(1)[0].cache.source);

    // 元に戻すと表も元の位置
    while wb.can_undo() {
        wb.undo().unwrap();
    }
    assert_eq!(wb.pivots(1)[0].location, before);
}

#[test]
fn pivot_struct_refuses_cuts_before_starting() {
    let o = orig();
    let mut wb = book(&o);
    let before = wb.pivots(1)[0].location;
    for edit in [
        // 表の中・フィルターとの間の空き行・表を消す
        Edit::InsertRows {
            sheet: 1,
            at: 4,
            count: 1,
        },
        Edit::InsertRows {
            sheet: 1,
            at: 2,
            count: 1,
        },
        Edit::DeleteRows {
            sheet: 1,
            at: 3,
            count: 1,
        },
        Edit::InsertColumns {
            sheet: 1,
            at: 2,
            count: 1,
        },
        // 元の範囲の列・見出し・全データ行
        Edit::InsertColumns {
            sheet: 0,
            at: 2,
            count: 1,
        },
        Edit::DeleteColumns {
            sheet: 0,
            at: 4,
            count: 1,
        },
        Edit::DeleteRows {
            sheet: 0,
            at: 1,
            count: 1,
        },
        Edit::DeleteRows {
            sheet: 0,
            at: 2,
            count: 5,
        },
    ] {
        let why = wb.apply(edit.clone()).unwrap_err();
        assert!(why.contains("ピボット"), "{edit:?}: {why}");
        assert_eq!(wb.pivots(1)[0].location, before);
        assert!(!wb.can_undo());
    }
    // データ行の削除は通る
    wb.apply(Edit::DeleteRows {
        sheet: 0,
        at: 3,
        count: 1,
    })
    .unwrap();
    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    assert!(part(&saved, CACHE).contains("ref=\"A1:D5\""));
    open_xlsx_bytes(&saved).unwrap();
}

#[test]
fn pivot_struct_with_source_rename() {
    let o = orig();
    let mut wb = book(&o);
    wb.apply(Edit::InsertRows {
        sheet: 0,
        at: 1,
        count: 1,
    })
    .unwrap();
    wb.apply(Edit::RenameSheet {
        sheet: 0,
        name: "Src".into(),
    })
    .unwrap();
    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    let cache = part(&saved, CACHE);
    assert!(cache.contains("ref=\"A2:D7\" sheet=\"Src\""), "{cache}");
    open_xlsx_bytes(&saved).unwrap();
}
