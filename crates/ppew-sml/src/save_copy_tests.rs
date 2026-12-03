//! SH-M5-4e3: `Workbook::save_copy` の写しを保存したバイト列が、元を保存したものと同じか。
//! `cargo test -p ppew-sml save_copy` で選ばれるよう、試験の名前は `save_copy_` で始める。
use crate::*;
use std::time::Instant;

fn read(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).unwrap()
}

/// 元と写しを往復保存（行の高さつき）・新規保存で比べる。元を2回保存して同じことも確かめる
/// （日時などで毎回変わると、写しの比べが意味を持たない）。
fn assert_same_save(orig: &[u8], wb: &Workbook) -> Vec<u8> {
    let copy = wb.save_copy().unwrap();
    let heights: Vec<(u32, u32, f64)> = wb
        .edited_rows()
        .into_iter()
        .map(|(s, r)| (s, r, 21.5))
        .collect();
    assert_eq!(copy.edited_rows(), wb.edited_rows());
    let a = save_xlsx_preserving_with_heights(orig, wb, &heights).unwrap();
    assert_eq!(
        a,
        save_xlsx_preserving_with_heights(orig, wb, &heights).unwrap()
    );
    assert_eq!(
        save_xlsx_preserving_with_heights(orig, &copy, &heights).unwrap(),
        a
    );
    // 新規保存は断る本もある（フィルター・入力規則など）。断る理由も同じか
    let n = new_save(wb);
    assert_eq!(n, new_save(wb));
    assert_eq!(new_save(&copy), n);
    a
}

/// 新規保存の部品ごとの中身。zip の時刻と docProps/core.xml の更新日時（IronCalc の
/// export/doc_props.rs が今の時刻を秒まで書く）は保存のたびに変わるので比べない。
fn new_save(wb: &Workbook) -> Result<Vec<(String, Vec<u8>)>, String> {
    let bytes = save_xlsx_new(wb).map_err(|e| format!("{e:?}"))?;
    let pkg = open_package_bytes(bytes, &Limits::default()).map_err(|e| format!("{e:?}"))?;
    pkg.part_names()
        .filter(|&n| n != "/docProps/core.xml")
        .map(|n| {
            Ok((
                n.to_string(),
                pkg.read_part(n).map_err(|e| format!("{e:?}"))?,
            ))
        })
        .collect()
}

fn bold(sheet: u32, range: CellRange) -> Edit {
    Edit::SetFormat {
        sheet,
        range,
        change: FormatChange {
            bold: Some(true),
            ..Default::default()
        },
    }
}

#[test]
fn save_copy_is_send() {
    fn send<T: Send>() {}
    send::<Workbook>();
}

#[test]
fn save_copy_unchanged_and_after_cell_format_freeze_filter() {
    let orig = read("5000rows.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    // 何も変えていない本は元と同じバイト
    assert_eq!(assert_same_save(&orig, &wb), orig);
    wb.set_input(0, 2, 2, "=A2*3").unwrap();
    wb.set_input(0, 7, 12, "書いた").unwrap();
    wb.apply(bold(0, (3, 1, 9, 4))).unwrap();
    // 広い範囲の書式（D-088。セルを作らない長方形）
    wb.apply(bold(0, (1, 1, 6000, 26))).unwrap();
    wb.apply(Edit::SetFreeze {
        sheet: 0,
        rows: 1,
        cols: 2,
    })
    .unwrap();
    wb.apply(Edit::SetAutoFilter {
        sheet: 0,
        range: (1, 1, 5000, 10),
    })
    .unwrap();
    wb.apply(Edit::SetColumnWidth {
        sheet: 0,
        first: 3,
        last: 4,
        width: 22.0,
    })
    .unwrap();
    assert_ne!(assert_same_save(&orig, &wb), orig);
}

#[test]
fn save_copy_after_insert_delete_and_sheet_ops() {
    let orig = read("struct_save.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.apply(Edit::InsertRows {
        sheet: 0,
        at: 3,
        count: 2,
    })
    .unwrap();
    wb.apply(Edit::InsertColumns {
        sheet: 0,
        at: 2,
        count: 1,
    })
    .unwrap();
    wb.set_input(0, 1, 1, "=SUM(B2:B9)").unwrap();
    assert_ne!(assert_same_save(&orig, &wb), orig);

    let orig = read("sheet_ops.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.apply(Edit::AddSheet { at: 1, name: None }).unwrap();
    wb.apply(Edit::RenameSheet {
        sheet: 0,
        name: "名前".into(),
    })
    .unwrap();
    wb.apply(Edit::MoveSheet { sheet: 0, to: 2 }).unwrap();
    wb.apply(Edit::DeleteSheet { sheet: 1 }).unwrap();
    assert_ne!(assert_same_save(&orig, &wb), orig);
    // 写しの後に足すシートの番号も元と同じ（消したシートの番号を使い回さない控えを写す）
    let mut copy = wb.save_copy().unwrap();
    wb.apply(Edit::AddSheet { at: 0, name: None }).unwrap();
    copy.apply(Edit::AddSheet { at: 0, name: None }).unwrap();
    assert_eq!(
        save_xlsx_preserving(&orig, &copy).unwrap(),
        save_xlsx_preserving(&orig, &wb).unwrap()
    );
}

#[test]
fn save_copy_after_validation_cond_format_pivot() {
    let orig = read("validation.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.apply(Edit::AddValidation {
        sheet: 0,
        rule: Validation {
            value1: "x,y".into(),
            ..Validation::new(vec![(1, 17, 3, 17)], ValidationKind::List)
        },
    })
    .unwrap();
    wb.apply(Edit::DeleteValidation { sheet: 0, index: 1 })
        .unwrap();
    assert_ne!(assert_same_save(&orig, &wb), orig);

    let orig = read("cond_basic.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.apply(Edit::AddCondFormat {
        sheet: 0,
        ranges: vec![(1, 1, 4, 1)],
        rule: CfRuleSpec::CellValue {
            op: CfOp::GreaterThan,
            value: "5".into(),
            value2: None,
            style: CfStyle {
                fill: Some(0x00FF00),
                ..Default::default()
            },
        },
    })
    .unwrap();
    wb.apply(Edit::DeleteCondFormat { sheet: 0, index: 2 })
        .unwrap();
    assert_ne!(assert_same_save(&orig, &wb), orig);

    let orig = read("pivot_basic.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.set_input(0, 2, 3, "999").unwrap();
    wb.apply(Edit::RefreshPivot { sheet: 1, index: 0 }).unwrap();
    assert_ne!(assert_same_save(&orig, &wb), orig);
}

#[test]
fn save_copy_csv_matches() {
    let (mut wb, info) = open_csv_bytes(b"a,b\n1,=1+1\n", &CsvOptions::default()).unwrap();
    wb.set_input(0, 2, 1, "=10*2").unwrap();
    let copy = wb.save_copy().unwrap();
    let a = save_csv_checked(&wb, &info).unwrap();
    assert_eq!(a, b"a,b\r\n20,=1+1\r\n");
    assert_eq!(save_csv_checked(&copy, &info).unwrap(), a);
}

#[test]
fn save_copy_does_not_follow_later_edits_and_has_no_history() {
    let orig = read("calc_basic.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.set_input(0, 1, 1, "7").unwrap();
    let copy = wb.save_copy().unwrap();
    let before = save_xlsx_preserving(&orig, &copy).unwrap();
    assert!(!copy.can_undo() && !copy.can_redo());
    wb.set_input(0, 1, 1, "8").unwrap();
    wb.apply(bold(0, (1, 1, 3, 3))).unwrap();
    wb.undo().unwrap();
    assert_eq!(copy.value(0, 1, 1), Value::Number(7.0));
    assert_eq!(save_xlsx_preserving(&orig, &copy).unwrap(), before);
    assert_ne!(save_xlsx_preserving(&orig, &wb).unwrap(), before);
}

#[test]
fn save_copy_of_broken_book_refuses_to_save() {
    let orig = read("calc_basic.xlsx");
    let mut wb = open_xlsx_bytes(&orig).unwrap();
    wb.set_input(0, 1, 1, "7").unwrap();
    wb.mark_broken();
    let copy = wb.save_copy().unwrap();
    for b in [&wb, &copy] {
        assert!(matches!(
            save_xlsx_preserving(&orig, b),
            Err(SaveError::Unsupported(m)) if m == crate::edit::BROKEN
        ));
        assert!(matches!(
            save_xlsx_new(b),
            Err(SaveError::Unsupported(m)) if m == crate::edit::BROKEN
        ));
    }
}

/// 写しを作る費用。5000rows.xlsx（5000×10）に数式 5 万個を足した 5000×20 で、写しの保存と並べて出す。
/// 数式は、同じ形（IronCalc は R1C1 の共有の式にまとめる）と、1つずつ違う形（定数が違う）の両方。
/// `cargo test -p ppew-sml --release save_copy_cost -- --ignored --nocapture`
#[test]
#[ignore]
fn save_copy_cost() {
    let orig = read("5000rows.xlsx");
    for unique in [false, true] {
        let mut wb = open_xlsx_bytes(&orig).unwrap();
        let cells: Vec<_> = (1..=5000)
            .flat_map(|r| {
                (11..=20).map(move |c| match unique {
                    false => (r, c, format!("=A{r}+B{r}*{c}")),
                    true => (r, c, format!("=A{r}+{}", r * 100 + c)),
                })
            })
            .collect();
        let t = Instant::now();
        wb.apply(Edit::SetInputs { sheet: 0, cells }).unwrap();
        println!(
            "1つずつ違う式={unique}: 数式 5 万個の入力 {:?}",
            t.elapsed()
        );
        let t = Instant::now();
        let w = wb.model.workbook.clone();
        println!("  IronCalc Workbook の clone {:?}", t.elapsed());
        on_calc_stack(move || drop(w)).unwrap();
        for _ in 0..3 {
            let t = Instant::now();
            let copy = wb.save_copy().unwrap();
            let made = t.elapsed();
            let t = Instant::now();
            let out = save_xlsx_preserving(&orig, &copy).unwrap();
            let saved = t.elapsed();
            println!(
                "  save_copy {made:?}、写しの保存 {saved:?}（{} バイト）",
                out.len()
            );
            on_calc_stack(move || drop(copy)).unwrap();
        }
        on_calc_stack(move || drop(wb)).unwrap();
    }
}
