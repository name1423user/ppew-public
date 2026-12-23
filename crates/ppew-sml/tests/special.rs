//! SH-M2-9: 循環参照の警告、外部参照・Web 関数・未対応の関数は評価せず保存値を出す。
use ppew_sml::*;

fn open_special() -> (Vec<u8>, Workbook) {
    let b = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/calc_special.xlsx"
    ))
    .unwrap();
    let wb = open_xlsx_bytes(&b).unwrap();
    (b, wb)
}

fn circ(row: i32, col: i32) -> Warning {
    Warning::Circular { sheet: 0, row, col }
}

#[test]
fn circular_self_two_cells_and_resolved() {
    let (_, mut wb) = open_special();
    let w = wb.set_input(0, 10, 1, "=A10").unwrap();
    assert_eq!(w, vec![circ(10, 1)]);
    assert_eq!(wb.cell_text(0, 10, 1), "#CIRC!");
    wb.set_input(0, 11, 1, "=B12").unwrap();
    let w = wb.set_input(0, 12, 2, "=A11").unwrap();
    assert_eq!(w, vec![circ(10, 1), circ(11, 1), circ(12, 2)]);
    // 解消: 3 つとも消える。
    wb.set_input(0, 10, 1, "7").unwrap();
    assert!(wb.set_input(0, 12, 2, "3").unwrap().is_empty());
    assert_eq!(wb.value(0, 11, 1), Value::Number(3.0));
    assert!(wb.circular_cells().is_empty());
}

#[test]
fn circular_error_is_saved_without_breaking() {
    let (orig, mut wb) = open_special();
    wb.set_input(0, 10, 1, "=A10").unwrap();
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    let again = open_xlsx_bytes(&out).unwrap();
    assert_eq!(again.cell_input(0, 10, 1), "=A10");
}

#[test]
fn special_cells_show_saved_values_and_are_marked() {
    let (_, mut wb) = open_special();
    assert_eq!(wb.unsupported_function_cells(), vec![(0, 2, 1)]);
    assert_eq!(wb.web_function_cells(), vec![(0, 3, 1)]);
    assert_eq!(wb.external_ref_cells(), vec![(0, 4, 1)]);
    assert_eq!(wb.warnings().len(), 2);
    assert!(wb.warnings()[0].contains("外部参照は保存された値"));
    assert!(wb.warnings()[1].contains("Web 関数は更新しません"));
    // 別のセルを編集して再計算しても、保存値のまま。普通の数式は再計算される。
    wb.set_input(0, 1, 1, "6").unwrap();
    assert_eq!(wb.value(0, 2, 1), Value::Number(99.0));
    assert_eq!(wb.cell_text(0, 3, 1), "cached");
    assert_eq!(wb.value(0, 4, 1), Value::Number(42.0));
    assert_eq!(wb.value(0, 5, 1), Value::Number(12.0));
    assert_eq!(wb.formula_cells()[0].value, Value::Number(99.0));
    // 上書きすると評価に戻る。
    wb.set_input(0, 2, 1, "=1+1").unwrap();
    assert_eq!(wb.value(0, 2, 1), Value::Number(2.0));
    assert!(wb.unsupported_function_cells().is_empty());
}

#[test]
fn save_keeps_original_f_and_v_of_special_cells() {
    let (orig, mut wb) = open_special();
    wb.set_input(0, 1, 1, "6").unwrap();
    let out = save_xlsx_preserving(&orig, &wb).unwrap();
    let pkg = ppew_core::package::open_package_bytes(out, &ppew_core::package::Limits::default())
        .unwrap();
    let xml = String::from_utf8(pkg.read_xml_part("/xl/worksheets/sheet1.xml").unwrap()).unwrap();
    for want in [
        "<f>AGGREGATE(9,6,A1:A1)</f><v>99</v>",
        "<f>WEBSERVICE(\"http://example.invalid/x\")</f><v>cached</v>",
        "<f>[1]Sheet1!$A$1</f><v>42</v>",
        "<f>A1*2</f><v>12</v>",
    ] {
        assert!(xml.contains(want), "{want}\n{xml}");
    }
    assert!(
        pkg.read_xml_part("/xl/externalLinks/externalLink1.xml")
            .is_ok()
    );
}

#[test]
fn string_literals_are_not_classified() {
    let (_, mut wb) = open_special();
    wb.set_input(0, 8, 1, "=\"WEBSERVICE(\"&\"[1]\"").unwrap();
    assert_eq!(wb.web_function_cells(), vec![(0, 3, 1)]);
}

#[test]
fn recalc_cost_is_small() {
    let b = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/5000rows.xlsx"
    ))
    .unwrap();
    // 時間は負荷で揺れるので、同じ時に測った「開く（全部を読んで計算する）」時間と比べる
    // （ふだんは開くの 1/20 ほど）。入力ごとの印付け・循環の確認が開くのと同じ桁になれば落ちる。
    let t = std::time::Instant::now();
    let mut wb = open_xlsx_bytes(&b).unwrap();
    let open = t.elapsed();
    let t = std::time::Instant::now();
    wb.set_input(0, 1, 1, "1").unwrap();
    let input = t.elapsed();
    assert!(input * 4 < open, "入力 {input:?}・開く {open:?}");
}

/// calc_special.xlsx の sheet1 の sheetData を差し替えたもの。
fn with_sheet_data(data: &str) -> Vec<u8> {
    use std::io::{Cursor, Read, Write};
    let (orig, _) = open_special();
    let mut z = zip::ZipArchive::new(Cursor::new(orig)).unwrap();
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let name = f.name().unwrap().into_owned();
        let mut d = Vec::new();
        f.read_to_end(&mut d).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            d = format!(
                r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{data}</sheetData></worksheet>"#
            )
            .into_bytes();
        }
        w.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(&d).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[test]
fn shared_formula_is_classified_once_and_every_cell_is_frozen() {
    // A1:A3 は1つの共有数式（番号は1つ）、B1 は普通の数式。値はセルごとの保存値
    let f1 = r#"<f t="shared" ref="A1:A3" si="0">WEBSERVICE("http://example.invalid/"&amp;C1)</f>"#;
    let rows: String = (1..=3)
        .map(|r| {
            let (f, b) = match r {
                1 => (f1, r#"<c r="B1"><f>1+1</f><v>2</v></c>"#),
                _ => (r#"<f t="shared" si="0"/>"#, ""),
            };
            format!(r#"<row r="{r}"><c r="A{r}" t="str">{f}<v>w{r}</v></c>{b}</row>"#)
        })
        .collect();
    let wb = open_xlsx_bytes(&with_sheet_data(&rows)).unwrap();
    assert_eq!(
        wb.web_function_cells(),
        vec![(0, 1, 1), (0, 2, 1), (0, 3, 1)]
    );
    for r in 1..=3 {
        assert_eq!(wb.cell_text(0, r, 1), format!("w{r}"));
    }
    assert_eq!(wb.value(0, 1, 2), Value::Number(2.0));
    assert!(wb.unsupported_function_cells().is_empty());
}

#[test]
fn dependents_of_external_ref_keep_the_saved_value_after_recalculation() {
    let (_, mut wb) = open_special();
    wb.set_input(0, 20, 1, "=A4+1").unwrap();
    assert_eq!(wb.value(0, 20, 1), Value::Number(43.0));
    assert_eq!(wb.value(0, 4, 1), Value::Number(42.0));
}

#[test]
fn refresh_reads_external_values_only_when_asked_and_saves_them() {
    let (orig, mut wb) = open_special();
    assert_eq!(external_links(&orig), vec![Some("/other.xlsx".to_string())]);
    wb.set_input(0, 20, 1, "=A4+1").unwrap();
    // 相手が読めなければ前の値のまま
    assert_eq!(wb.refresh_external(&[None]).unwrap(), 0);
    let mut other = new_workbook().unwrap();
    other.set_input(0, 1, 1, "7").unwrap();
    assert_eq!(wb.refresh_external(&[Some(other)]).unwrap(), 1);
    assert_eq!(wb.value(0, 4, 1), Value::Number(7.0));
    assert_eq!(wb.value(0, 20, 1), Value::Number(8.0));
    assert_eq!(wb.sheet_names(), ["Sheet1"]);
    let again = open_xlsx_bytes(&save_xlsx_preserving(&orig, &wb).unwrap()).unwrap();
    assert_eq!(again.cell_input(0, 4, 1), "=[1]Sheet1!$A$1");
    assert_eq!(again.value(0, 4, 1), Value::Number(7.0));
}

/// まとめ読みは1件ずつの読みと同じ（保存値を出すセル・エラー・文字を含む）。
#[test]
fn cell_values_matches_value() {
    let (_, mut wb) = open_special();
    wb.set_input(0, 10, 1, "=A10").unwrap();
    wb.set_input(0, 11, 1, "文字").unwrap();
    wb.set_input(0, 12, 1, "=1/0").unwrap();
    let one: Vec<_> = wb
        .non_empty_cells(0)
        .map(|(r, c)| ((r, c), wb.value(0, r as i32 + 1, c as i32 + 1)))
        .collect();
    assert_eq!(wb.cell_values(0).collect::<Vec<_>>(), one);
}
