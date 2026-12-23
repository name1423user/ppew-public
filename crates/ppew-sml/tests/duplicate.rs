//! シートの複製（`Edit::DuplicateSheet`）: 写る中身・保存して開き直し・元に戻す。

use ppew_core::package::{Limits, open_package_bytes};
use ppew_sml::*;

fn fixture(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).expect("見本を読めない")
}

fn part(bytes: &[u8], name: &str) -> String {
    let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).expect("開けない");
    String::from_utf8(pkg.read_part(name).expect("部品が無い")).expect("UTF-8")
}

/// 使う範囲の値・書式と、幅・高さ・固定。
fn look(wb: &Workbook, sheet: u32) -> String {
    let mut s = format!(
        "{:?}{:?}{:?}",
        wb.col_widths(sheet),
        wb.row_heights(sheet),
        wb.freeze_panes(sheet)
    );
    for r in 1..=20 {
        for c in 1..=8 {
            let style = wb.cell_style(sheet, r as u32, c as u32);
            s.push_str(&format!("\n{r},{c} {:?} {style:?}", wb.value(sheet, r, c)));
        }
    }
    s
}

fn prepared(o: &[u8]) -> Workbook {
    let mut wb = open_xlsx_bytes(o).unwrap();
    for (row, col, text) in [
        (10, 1, "100"),
        (10, 2, "=A10*2"),
        (10, 3, "=Data!B10+1"),
        (11, 1, "文字"),
    ] {
        wb.set_input(0, row, col, text).unwrap();
    }
    for edit in [
        Edit::SetFormat {
            sheet: 0,
            range: (10, 1, 11, 2),
            change: FormatChange {
                bold: Some(true),
                ..Default::default()
            },
        },
        Edit::Merge {
            sheet: 0,
            range: (12, 1, 12, 3),
        },
        Edit::SetColumnWidth {
            sheet: 0,
            first: 2,
            last: 2,
            width: 30.0,
        },
        Edit::SetRowHeight {
            sheet: 0,
            first: 10,
            last: 10,
            height: 40.0,
        },
        Edit::SetFreeze {
            sheet: 0,
            rows: 1,
            cols: 1,
        },
    ] {
        wb.apply(edit).unwrap();
    }
    wb
}

#[test]
fn duplicate_sheet_survives_save_and_reopen() {
    let o = fixture("sheet_ops.xlsx");
    let mut wb = prepared(&o);
    assert_eq!(wb.sheet_names()[0], "Data");
    let before = look(&wb, 0);
    let a = wb.apply(Edit::DuplicateSheet { sheet: 0 }).unwrap();
    assert_eq!((a.structure, a.sheets), (Some(1), true));
    assert_eq!(wb.sheet_names()[..2], ["Data", "Data (2)"]);
    assert_eq!(look(&wb, 1), before);

    // 自分のシートの参照は写しを指し、写しを変えても元は変わらない
    wb.set_input(1, 10, 1, "7").unwrap();
    assert_eq!(wb.value(1, 10, 2), Value::Number(14.0));
    assert_eq!(wb.value(0, 10, 2), Value::Number(200.0));

    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    let back = open_xlsx_bytes(&saved).unwrap();
    assert_eq!(back.sheet_names(), wb.sheet_names());
    for s in 0..2 {
        assert_eq!(look(&back, s), look(&wb, s), "シート {s}");
    }
    let xml = part(&saved, "/xl/worksheets/sheet4.xml");
    assert!(xml.contains("<mergeCell ref=\"A12:C12\"/>"), "{xml}");
    assert!(!xml.contains("tabSelected"), "{xml}");
}

#[test]
fn duplicate_sheet_undo_redo() {
    let o = fixture("sheet_ops.xlsx");
    let mut wb = prepared(&o);
    let names = wb.sheet_names();
    let plain = save_xlsx_preserving(&o, &wb).unwrap();
    wb.apply(Edit::DuplicateSheet { sheet: 0 }).unwrap();
    let dup = look(&wb, 1);
    wb.undo().unwrap().unwrap();
    assert_eq!(wb.sheet_names(), names);
    let undone = save_xlsx_preserving(&o, &wb).unwrap();
    assert!(undone == plain, "元に戻したら保存の中身も同じ");
    wb.redo().unwrap().unwrap();
    assert_eq!(look(&wb, 1), dup);

    // 元に戻した後に足した空のシートは、複製の設定を引き継がない
    wb.undo().unwrap().unwrap();
    wb.apply(Edit::AddSheet { at: 1, name: None }).unwrap();
    let back = open_xlsx_bytes(&save_xlsx_preserving(&o, &wb).unwrap()).unwrap();
    assert_eq!(back.freeze_panes(1), (0, 0));
    assert_eq!(back.value(1, 10, 1), Value::Empty);
}

#[test]
fn duplicate_sheet_names_and_losses() {
    let mut wb = open_xlsx_bytes(&fixture("sheet_ops.xlsx")).unwrap();
    let long = "あ".repeat(31);
    wb.apply(Edit::RenameSheet {
        sheet: 0,
        name: long,
    })
    .unwrap();
    wb.apply(Edit::DuplicateSheet { sheet: 0 }).unwrap();
    wb.apply(Edit::DuplicateSheet { sheet: 0 }).unwrap();
    let names = wb.sheet_names();
    assert_eq!(names[2], format!("{} (2)", "あ".repeat(27)));
    assert_eq!(names[1], format!("{} (3)", "あ".repeat(27)));

    let charts = open_xlsx_bytes(&fixture("sheet_charts.xlsx")).unwrap();
    let all: Vec<_> = (0..charts.sheet_names().len() as u32)
        .flat_map(|s| charts.duplicate_losses(s))
        .collect();
    assert!(all.contains(&"図形・画像・グラフ"), "{all:?}");
}

/// 全部の見本のシートを複製して、保存して開き直せる（断るシートは理由つきで何も変えない）。
#[test]
fn duplicate_every_fixture_sheet() {
    let dir = format!("{}/../../tests/fixtures", env!("CARGO_MANIFEST_DIR"));
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_none_or(|x| x != "xlsx") {
            continue;
        }
        let o = std::fs::read(&path).unwrap();
        let count = open_xlsx_bytes(&o).unwrap().sheet_names().len() as u32;
        for sheet in 0..count {
            let mut wb = open_xlsx_bytes(&o).unwrap();
            if let Err(why) = wb.apply(Edit::DuplicateSheet { sheet }) {
                println!("{path:?} {sheet}: {why}");
                assert_eq!(wb.sheet_names().len() as u32, count);
                continue;
            }
            let saved =
                save_xlsx_preserving(&o, &wb).unwrap_or_else(|e| panic!("{path:?} {sheet}: {e:?}"));
            let back = open_xlsx_bytes(&saved).unwrap_or_else(|e| panic!("{path:?}: {e:?}"));
            assert_eq!(back.sheet_names(), wb.sheet_names(), "{path:?}");
            let to = sheet + 1;
            // 大きな見本は写した先の先頭だけ比べる
            assert_eq!(look(&back, to), look(&wb, to), "{path:?} {sheet}");
            if let Some(d) = std::env::var_os("PPEW_DUMP_TMP") {
                let name = format!(
                    "{}-{sheet}.xlsx",
                    path.file_stem().unwrap().to_string_lossy()
                );
                std::fs::write(std::path::Path::new(&d).join(name), &saved).unwrap();
            }
        }
    }
}
