//! シートの複製（`Edit::DuplicateSheet`）: 写る中身・保存して開き直し・元に戻す。
#![allow(clippy::disallowed_methods)]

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
    // グラフは写る
    assert!(!all.contains(&"図形・画像・グラフ"), "{all:?}");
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

fn parts(bytes: &[u8]) -> Vec<String> {
    let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).expect("開けない");
    pkg.part_names().map(str::to_string).collect()
}

/// sheet_ops.xlsx の Notes はシートだけの名前があって複製できないので、その名前を外したもの。
fn without_local_name() -> Vec<u8> {
    let o = fixture("sheet_ops.xlsx");
    let book = part(&o, "/xl/workbook.xml");
    let book = book.replace(
        "<definedName name=\"Memo\" localSheetId=\"2\">Notes!$A$1</definedName>",
        "",
    );
    let pkg = open_package_bytes(o, &Limits::default()).unwrap();
    let changes = [("/xl/workbook.xml".to_string(), book.into_bytes())].into();
    ppew_ooxml::save_with_parts_to_vec(&pkg, &changes, &[]).unwrap()
}

fn index(wb: &Workbook, name: &str) -> u32 {
    wb.sheet_names().iter().position(|n| n == name).unwrap() as u32
}

#[test]
fn duplicate_copies_charts_and_comments() {
    let o = without_local_name();
    let base = open_xlsx_bytes(&o).unwrap();
    let names = base.sheet_names();
    let with_chart = (0..names.len() as u32)
        .find(|s| !base.charts(*s).is_empty())
        .unwrap();
    let chart_name = names[with_chart as usize].clone();
    // 見本はコメントが Notes に、グラフが別のシートにある
    for name in [chart_name.as_str(), "Notes"] {
        let mut wb = open_xlsx_bytes(&o).unwrap();
        let sheet = index(&wb, name);
        let lost = wb.duplicate_losses(sheet);
        assert!(lost.iter().all(|l| l.starts_with("名前の定義")), "{lost:?}");
        wb.apply(Edit::DuplicateSheet { sheet }).unwrap();
        assert_eq!(wb.charts(sheet + 1).len(), wb.charts(sheet).len());
        let saved = save_xlsx_preserving(&o, &wb).unwrap();
        if let Some(d) = std::env::var_os("PPEW_DUMP_TMP") {
            std::fs::write(
                std::path::Path::new(&d).join(format!("dup-{name}.xlsx")),
                &saved,
            )
            .unwrap();
        }
        let back = open_xlsx_bytes(&saved).unwrap();
        assert_eq!(back.charts(sheet + 1), {
            let mut c = wb.charts(sheet + 1);
            for (c, b) in c.iter_mut().zip(back.charts(sheet + 1)) {
                c.part = b.part;
            }
            c
        });
        // 元の部品はそのまま、写しは別の部品
        for p in parts(&o) {
            if p.contains("chart") || p.contains("comments") || p.contains("vml") {
                assert_eq!(part(&saved, &p), part(&o, &p), "{p}");
            }
        }
        let added: Vec<String> = parts(&saved)
            .into_iter()
            .filter(|p| !parts(&o).contains(p))
            .collect();
        if name == "Notes" {
            assert!(added.iter().any(|p| p == "/xl/comments2.xml"), "{added:?}");
            assert_eq!(
                part(&saved, "/xl/comments2.xml"),
                part(&o, "/xl/comments1.xml")
            );
            let vml = part(&saved, "/xl/drawings/vmlDrawing2.vml");
            assert_eq!(vml, part(&o, "/xl/drawings/vmlDrawing1.vml"));
        } else {
            // ほかのシート（Data）を指す参照はそのまま
            assert_eq!(
                part(&saved, "/xl/charts/chart2.xml"),
                part(&o, "/xl/charts/chart1.xml")
            );
            // 写しのグラフを消しても元は残る
            wb.apply(Edit::DeleteChart {
                sheet: sheet + 1,
                index: 0,
            })
            .unwrap();
            let saved = save_xlsx_preserving(&o, &wb).unwrap();
            let back = open_xlsx_bytes(&saved).unwrap();
            assert_eq!(back.charts(sheet + 1).len(), wb.charts(sheet + 1).len());
            assert_eq!(back.charts(sheet).len(), wb.charts(sheet).len());
        }
    }
}

#[test]
fn duplicate_objects_and_row_edits() {
    let o = without_local_name();
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.set_save_target(SaveTarget::Preserving(std::sync::Arc::from(o.as_slice())));
    let notes = index(&wb, "Notes");
    wb.apply(Edit::DuplicateSheet { sheet: notes }).unwrap();
    // 写しのシートの挿入はコメントと VML も一緒に動く
    wb.apply(Edit::InsertRows {
        sheet: notes + 1,
        at: 1,
        count: 1,
    })
    .unwrap();
    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    let comments = part(&saved, "/xl/comments2.xml");
    let moved = part(&o, "/xl/comments1.xml").replace("ref=\"A1\"", "ref=\"A2\"");
    assert_eq!(comments, moved);
    assert_eq!(
        part(&saved, "/xl/comments1.xml"),
        part(&o, "/xl/comments1.xml")
    );
    // 元のシートの挿入は写しに関係ないので通る
    wb.apply(Edit::InsertRows {
        sheet: notes,
        at: 50,
        count: 1,
    })
    .unwrap();
    open_xlsx_bytes(&save_xlsx_preserving(&o, &wb).unwrap()).unwrap();
    // 挿入の後の複製は写さず知らせる
    let lost = wb.duplicate_losses(notes);
    assert!(lost.contains(&"コメント"), "{lost:?}");
}

#[test]
fn duplicate_chart_refs_follow_the_copy() {
    let o = fixture("chart_edit.xlsx");
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.set_save_target(SaveTarget::Preserving(std::sync::Arc::from(o.as_slice())));
    let name = wb.sheet_names()[0].clone();
    wb.apply(Edit::DuplicateSheet { sheet: 0 }).unwrap();
    let count = wb.charts(1).len();
    assert!(count > 0 && count == wb.charts(0).len());
    // 写しに行を足すと写しのグラフだけ下がる
    wb.apply(Edit::InsertRows {
        sheet: 1,
        at: 1,
        count: 2,
    })
    .unwrap();
    let saved = save_xlsx_preserving(&o, &wb).unwrap();
    let back = open_xlsx_bytes(&saved).unwrap();
    for s in 0..2 {
        let (a, b) = (back.charts(s), wb.charts(s));
        assert_eq!(a.len(), b.len(), "{s}");
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(a.anchor, b.anchor, "{s}");
            assert_eq!(a.content, b.content, "{s}");
        }
    }
    let copy = part(&saved, "/xl/charts/chart3.xml");
    assert!(copy.contains(&format!("{name} (2)")), "{copy}");
    assert_eq!(
        part(&saved, "/xl/charts/chart1.xml"),
        part(&o, "/xl/charts/chart1.xml")
    );
    assert_eq!(
        part(&saved, "/xl/drawings/drawing1.xml"),
        part(&o, "/xl/drawings/drawing1.xml")
    );
}

#[test]
fn duplicate_keeps_changes_made_before_and_after() {
    let o = fixture("chart_edit.xlsx");
    let mut wb = open_xlsx_bytes(&o).unwrap();
    let count = wb.charts(0).len();
    // 複製の前に足したグラフと、後で写しから消したグラフ
    let spec = ChartSpec {
        kind: ppew_core::model::ChartKind::Bar,
        title: Some("足した".into()),
        legend: true,
        gridlines: true,
        x_title: None,
        y_title: None,
        colors: vec![],
        data: Some((0, (1, 1, 3, 2))),
    };
    let anchor = ChartAnchor::OneCell {
        from: CellAnchor {
            row: 30,
            col: 1,
            row_off: 0,
            col_off: 0,
        },
        cx: 3_000_000,
        cy: 2_000_000,
    };
    wb.apply(Edit::AddChart {
        sheet: 0,
        anchor,
        spec,
    })
    .unwrap();
    wb.apply(Edit::DuplicateSheet { sheet: 0 }).unwrap();
    wb.apply(Edit::DeleteChart { sheet: 1, index: 0 }).unwrap();
    let back = open_xlsx_bytes(&save_xlsx_preserving(&o, &wb).unwrap()).unwrap();
    assert_eq!(back.charts(0).len(), count + 1);
    assert_eq!(back.charts(1).len(), count);
    let titles = |w: &Workbook, s| {
        let title = |c: SheetChart| match c.content {
            ChartContent::Chart(c) => c.title,
            _ => None,
        };
        w.charts(s).into_iter().map(title).collect::<Vec<_>>()
    };
    assert_eq!(titles(&back, 0), titles(&wb, 0));
    assert_eq!(titles(&back, 1), titles(&wb, 1));
}
