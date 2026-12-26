//! 精度の設定「正確に見せる」（plan の試す項目1〜11）。

use ppew_sml::{
    Edit, FormatChange, Precision, SaveTarget, Value, Workbook, new_workbook, on_calc_stack,
    open_xlsx_bytes, save_xlsx_new, save_xlsx_preserving,
};
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

fn book(cells: &[(i32, i32, &str)]) -> Workbook {
    let mut wb = new_workbook().unwrap();
    for &(r, c, t) in cells {
        wb.set_input(0, r, c, t).unwrap();
    }
    wb
}

fn exact_book(cells: &[(i32, i32, &str)]) -> Workbook {
    let mut wb = book(cells);
    wb.set_precision(Precision::ExactView).unwrap();
    wb
}

fn short(wb: &Workbook, r: i32, c: i32) -> Option<String> {
    wb.exact_text(0, r, c).map(|t| t.short)
}

#[test]
fn exact_values_and_recurring_dots() {
    let cases = [
        ("=0.1+0.2", "0.3"),
        ("=0.1+0.2-0.3", "0"),
        ("=1/3*3", "1"),
        ("=1/3", "0.3\u{307}"),
        ("=1/7", "0.1\u{307}42857\u{307}"),
        ("=1/6", "0.16\u{307}"),
        ("=-1/3", "-0.3\u{307}"),
        ("=1/8", "0.125"),
        ("=1/97", "0.0103092783505154…"),
        ("=50%+1/4", "0.75"),
        ("=(2/3)^2", "0.4\u{307}"),
        ("=2^-2", "0.25"),
    ];
    for (formula, want) in cases {
        let wb = exact_book(&[(1, 1, formula)]);
        assert_eq!(short(&wb, 1, 1).as_deref(), Some(want), "{formula}");
    }
    let wb = exact_book(&[(1, 1, "=1/3"), (2, 1, "=1/97")]);
    assert_eq!(wb.exact_text(0, 1, 1).unwrap().full, "1/3 = 0.3\u{307}");
    let full = wb.exact_text(0, 2, 1).unwrap().full;
    assert!(full.starts_with("1/97 = 0.0\u{307}1030927835"), "{full}");
    assert!(full.ends_with("7\u{307}") && !full.contains('…'), "{full}");
    // cell_text は変えない
    assert_eq!(
        wb.cell_text(0, 1, 1),
        book(&[(1, 1, "=1/3")]).cell_text(0, 1, 1)
    );
}

#[test]
fn unsupported_and_errors_stay_normal() {
    let wb = exact_book(&[
        (1, 1, "=SQRT(2)"),
        (2, 1, "=1/3+SQRT(2)"),
        (3, 1, "=A1+1"),
        (4, 1, "=1/0"),
        (5, 1, "=Z9+1"),
        (6, 1, "abc"),
        (7, 1, "=A6&\"\""),
        (8, 1, "=A6+1"),
        (9, 1, "=A4+1"),
        (10, 1, "5"),
        (11, 1, "=SUM(A10:A12)"),
        (13, 1, "=10^40"),
    ]);
    for r in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 13] {
        assert_eq!(short(&wb, r, 1), None, "row {r}");
    }
    // SUM の範囲の空は足さない
    let wb = exact_book(&[(1, 1, "5"), (2, 1, "x"), (4, 2, "=SUM(A1:A3)/3")]);
    assert_eq!(short(&wb, 4, 2).as_deref(), Some("1.6\u{307}"));
}

#[test]
fn off_by_default_and_only_general_format() {
    let mut wb = book(&[(1, 1, "=1/3"), (2, 1, "=1/3")]);
    assert_eq!(wb.precision(), Precision::Excel);
    assert_eq!(wb.exact_text(0, 1, 1), None);
    wb.set_precision(Precision::ExactView).unwrap();
    wb.apply(Edit::SetFormat {
        sheet: 0,
        range: (2, 1, 2, 1),
        change: FormatChange {
            num_fmt: Some("0.00".into()),
            ..Default::default()
        },
    })
    .unwrap();
    assert!(wb.exact_text(0, 1, 1).is_some());
    assert_eq!(wb.exact_text(0, 2, 1), None);
    assert_eq!(wb.cell_text(0, 2, 1), "0.33");
}

#[test]
fn follows_edits_other_sheets_and_undo() {
    let mut wb = exact_book(&[(1, 1, "1"), (1, 2, "=A1/3")]);
    wb.apply(Edit::AddSheet {
        at: 1,
        name: Some("別 の".into()),
    })
    .unwrap();
    wb.set_input(1, 1, 1, "='Sheet1'!A1/7").unwrap();
    let other = |wb: &Workbook| wb.exact_text(1, 1, 1).map(|t| t.short);
    assert_eq!(other(&wb).as_deref(), Some("0.1\u{307}42857\u{307}"));
    wb.set_input(0, 1, 1, "7").unwrap();
    assert_eq!(other(&wb).as_deref(), Some("1"));
    assert_eq!(short(&wb, 1, 2).as_deref(), Some("2.3\u{307}"));
    wb.undo().unwrap();
    assert_eq!(other(&wb).as_deref(), Some("0.1\u{307}42857\u{307}"));

    // 設定の切り替えも元に戻す・やり直すの対象
    let mut wb = book(&[(1, 1, "=1/3")]);
    wb.set_precision(Precision::ExactView).unwrap();
    wb.undo().unwrap();
    assert_eq!(wb.precision(), Precision::Excel);
    wb.redo().unwrap();
    assert_eq!(wb.precision(), Precision::ExactView);
    assert!(wb.exact_text(0, 1, 1).is_some());
}

#[test]
fn cycles_and_long_chains_do_not_hang() {
    on_calc_stack(|| {
        let mut wb = new_workbook().unwrap();
        let mut cells = vec![(1, 1, "1".to_string()), (1, 2, "=A1".to_string())];
        for r in 2..=10_000 {
            cells.push((r, 1, "0.1".to_string()));
            cells.push((r, 2, format!("=B{}+A{r}", r - 1)));
        }
        cells.push((1, 4, "=D2+1".to_string()));
        cells.push((2, 4, "=D1+1".to_string()));
        cells.push((3, 4, "=D3".to_string()));
        cells.push((4, 4, "=SUM($A$1:A10000)".to_string()));
        wb.apply(Edit::SetInputs { sheet: 0, cells }).unwrap();
        wb.set_precision(Precision::ExactView).unwrap();
        // 1MB のスタックで呼んでも落ちない
        std::thread::scope(|s| {
            std::thread::Builder::new()
                .stack_size(1 << 20)
                .spawn_scoped(s, || {
                    assert_eq!(short(&wb, 10_000, 2).as_deref(), Some("1000.9"));
                    assert_eq!(short(&wb, 4, 4).as_deref(), Some("1000.9"));
                    for r in 1..=3 {
                        assert_eq!(short(&wb, r, 4), None, "cycle row {r}");
                    }
                })
                .unwrap()
                .join()
                .unwrap();
        });
        // 分母のあふれ
        let cells = (1..=80)
            .map(|r| (r, 6, format!("=1/{}+F{}", 1000 + r, r - 1)))
            .map(|(r, c, f)| (r, c, f.replace("+F0", "")))
            .collect();
        wb.apply(Edit::SetInputs { sheet: 0, cells }).unwrap();
        assert_eq!(short(&wb, 80, 6), None);
    })
    .unwrap();
}

#[test]
fn rounding_mismatch_and_fix() {
    let mut wb = exact_book(&[
        (1, 1, "49"),
        (2, 1, "=INT(1/A1*A1)"),
        (3, 1, "=ROUND(1/3,2)"),
    ]);
    assert_eq!(wb.value(0, 2, 1), Value::Number(0.0));
    let m = wb.rounding_mismatch(0, 2, 1).unwrap();
    assert_eq!((m.exact.short.as_str(), m.current), ("1", 0.0));
    let fixed = m.fixed_formula.unwrap();
    assert_eq!(fixed, "=INT(ROUND(1/A1*A1,10))");
    wb.set_input(0, 2, 1, &fixed).unwrap();
    assert_eq!(wb.value(0, 2, 1), Value::Number(1.0));
    assert_eq!(wb.rounding_mismatch(0, 2, 1), None);
    // 合っている丸め・丸めの無い式は出さない。丸めのあるセルは exact_text を出さない
    assert_eq!(wb.rounding_mismatch(0, 3, 1), None);
    assert_eq!(wb.exact_text(0, 3, 1), None);
    let wb = exact_book(&[(1, 1, "=0.1+0.2")]);
    assert_eq!(wb.rounding_mismatch(0, 1, 1), None);
    let wb = book(&[(1, 1, "=INT(1/49*49)")]);
    assert_eq!(wb.rounding_mismatch(0, 1, 1), None);
}

fn parts(bytes: &[u8]) -> BTreeMap<String, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            (
                f.name().unwrap().into_owned(),
                String::from_utf8_lossy(&b).into_owned(),
            )
        })
        .collect()
}

fn with_part(bytes: &[u8], name: &str, body: &str) -> Vec<u8> {
    let mut all = parts(bytes);
    let ct = all["[Content_Types].xml"].replace(
        "</Types>",
        "<Override PartName=\"/docProps/custom.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.custom-properties+xml\"/></Types>",
    );
    all.insert("[Content_Types].xml".into(), ct);
    all.insert(name.into(), body.into());
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, b) in all {
        zip.start_file(n, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn open(bytes: &[u8]) -> Workbook {
    let mut wb = open_xlsx_bytes(bytes).unwrap();
    wb.set_save_target(SaveTarget::Preserving(bytes.into()));
    wb
}

#[test]
fn saving_keeps_cells_and_restores_the_setting() {
    let base = save_xlsx_new(&book(&[(1, 1, "=1/3"), (2, 1, "7")])).unwrap();
    let mut wb = open(&base);
    assert_eq!(
        parts(&save_xlsx_preserving(&base, &wb).unwrap()),
        parts(&base)
    );

    wb.set_precision(Precision::ExactView).unwrap();
    let saved = save_xlsx_preserving(&base, &wb).unwrap();
    let (before, after) = (parts(&base), parts(&saved));
    for (name, body) in &before {
        if name != "[Content_Types].xml" && name != "_rels/.rels" {
            assert_eq!(&after[name], body, "{name}");
        }
    }
    assert!(after["docProps/custom.xml"].contains(">exact-view<"));
    let again = open(&saved);
    assert_eq!(again.precision(), Precision::ExactView);
    assert_eq!(short(&again, 1, 1).as_deref(), Some("0.3\u{307}"));
    assert_eq!(parts(&save_xlsx_preserving(&saved, &again).unwrap()), after);

    // 戻して保存すれば、足さない
    wb.set_precision(Precision::Excel).unwrap();
    assert_eq!(parts(&save_xlsx_preserving(&base, &wb).unwrap()), before);
    // 切り替え済みのファイルを excel に
    let mut again = open(&saved);
    again.set_precision(Precision::Excel).unwrap();
    let off = save_xlsx_preserving(&saved, &again).unwrap();
    assert!(parts(&off)["docProps/custom.xml"].contains(">excel<"));
    assert_eq!(open(&off).precision(), Precision::Excel);

    // 新しい表の別名保存でも残る
    let new = save_xlsx_new(&exact_book(&[(1, 1, "=1/3")])).unwrap();
    assert_eq!(open(&new).precision(), Precision::ExactView);
}

#[test]
fn unknown_values_other_properties_and_broken_xml() {
    let base = save_xlsx_new(&book(&[(1, 1, "=1/3")])).unwrap();
    let props = |mine: &str| {
        format!(
            "<?xml version=\"1.0\"?><Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties\" xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\"><property fmtid=\"{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}\" pid=\"2\" name=\"Other\"><vt:lpwstr>keep</vt:lpwstr></property>{mine}</Properties>"
        )
    };
    let unknown = "<property fmtid=\"{D5CDD505-2E9C-101B-9397-08002B2CF9AE}\" pid=\"3\" name=\"PPEW.Precision\"><vt:lpwstr>exact-all</vt:lpwstr></property>";
    for mine in [unknown, ""] {
        let file = with_part(&base, "docProps/custom.xml", &props(mine));
        let mut wb = open(&file);
        assert_eq!(wb.precision(), Precision::Excel);
        // 選び直すまで書き換えない
        wb.set_input(0, 2, 1, "1").unwrap();
        let kept = save_xlsx_preserving(&file, &wb).unwrap();
        assert_eq!(parts(&kept)["docProps/custom.xml"], props(mine));
        wb.set_precision(Precision::ExactView).unwrap();
        let out = save_xlsx_preserving(&file, &wb).unwrap();
        let xml = &parts(&out)["docProps/custom.xml"];
        assert!(xml.contains("name=\"Other\"><vt:lpwstr>keep<"), "{xml}");
        assert_eq!(xml.matches("PPEW.Precision").count(), 1, "{xml}");
        assert!(xml.contains("pid=\"3\""), "{xml}");
        assert_eq!(open(&out).precision(), Precision::ExactView);
    }
    // 知らない値のファイルで excel を選び直すと書き換える
    let file = with_part(&base, "docProps/custom.xml", &props(unknown));
    let mut wb = open(&file);
    wb.set_precision(Precision::Excel).unwrap();
    let out = save_xlsx_preserving(&file, &wb).unwrap();
    assert!(parts(&out)["docProps/custom.xml"].contains(">excel<"));

    // 壊れた部品は触らない。切り替えは理由を返して断る
    let broken = "<Properties><property name=";
    let file = with_part(&base, "docProps/custom.xml", broken);
    let mut wb = open(&file);
    wb.set_input(0, 2, 1, "1").unwrap();
    let kept = save_xlsx_preserving(&file, &wb).unwrap();
    assert_eq!(parts(&kept)["docProps/custom.xml"], broken);
    let why = wb.set_precision(Precision::ExactView).unwrap_err();
    assert!(why.contains("精度の設定"), "{why}");
    assert_eq!(wb.precision(), Precision::Excel);
}
