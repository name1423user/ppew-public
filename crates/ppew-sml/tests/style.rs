//! SH-M2-5a: 書式・結合・列幅・行高・使用セルの取得。

use ppew_sml::{BorderSide, HAlign, LineStyle, Workbook, open_xlsx_bytes};

fn wb() -> Workbook {
    let p = format!(
        "{}/../../tests/fixtures/style_basic.xlsx",
        env!("CARGO_MANIFEST_DIR")
    );
    open_xlsx_bytes(&std::fs::read(p).expect("見本")).expect("開く")
}

#[test]
fn style_values() {
    let w = wb();
    let a1 = w.cell_style(0, 0, 0);
    assert!(a1.bold && !a1.italic && a1.fill.is_none());
    let b1 = w.cell_style(0, 0, 1);
    assert!(b1.italic && b1.underline && !b1.bold);
    assert_eq!(
        (b1.size, b1.text_color, b1.fill),
        (14.0, Some(0xFF0000), Some(0x00FF00))
    );
    let c1 = w.cell_style(0, 0, 2);
    assert_eq!(
        c1.left,
        Some(BorderSide {
            width: 1.0,
            color: 0,
            style: LineStyle::Thin,
        })
    );
    assert_eq!(
        c1.right,
        Some(BorderSide {
            width: 2.0,
            color: 0x0000FF,
            style: LineStyle::Medium,
        })
    );
    assert_eq!(
        c1.top,
        Some(BorderSide {
            width: 3.0,
            color: 0xFF0000,
            style: LineStyle::Thick,
        })
    );
    assert_eq!(c1.bottom, None);
    let d1 = w.cell_style(0, 0, 3);
    assert!(d1.wrap);
    assert_eq!(d1.h_align, HAlign::Center);
    assert_eq!(w.cell_style(0, 5, 5).h_align, HAlign::General);
}

#[test]
fn out_of_range_is_default() {
    let w = wb();
    let d = ppew_sml::CellFmt::default();
    assert_eq!(w.cell_style(9, 0, 0), d);
    assert_eq!(w.cell_style(0, u32::MAX, 0), d);
    // 範囲内の空セルは既定の書式（フォント名は既定のフォントの名前）。
    let empty = ppew_sml::CellFmt {
        font_name: Some("Calibri".into()),
        ..d.clone()
    };
    assert_eq!(w.cell_style(0, 2_000_000, 0), empty);
    assert!(w.merges(9).is_empty() && w.col_widths(9).is_empty() && w.row_heights(9).is_empty());
    assert_eq!(w.non_empty_cells(9).count(), 0);
}

#[test]
fn merges_sizes_cells() {
    let w = wb();
    assert_eq!(w.merges(0), vec![(2, 0, 3, 1)]);
    // xlsx の width=20.7109375（20 字）-> Truncate((256*w+18)/256*7)=145px（B と C。ECMA-376 18.3.1.13）、ht=30pt -> 30*96/72=40px。
    assert_eq!(w.col_widths(0), vec![(1, 145.0), (2, 145.0)]);
    assert_eq!(w.row_heights(0), vec![(1, 40.0)]);
    let mut c: Vec<_> = w.non_empty_cells(0).collect();
    c.sort();
    assert_eq!(c, vec![(0, 0), (0, 1), (0, 2), (0, 3), (1, 0), (2, 0)]);
}

#[test]
fn font_names() {
    let p = format!(
        "{}/../../tests/fixtures/style_fonts.xlsx",
        env!("CARGO_MANIFEST_DIR")
    );
    let w = open_xlsx_bytes(&std::fs::read(p).expect("見本")).expect("開く");
    let name = |r, c| w.cell_style(0, r, c).font_name;
    assert_eq!(name(0, 0).as_deref(), Some("MS Gothic"));
    assert_eq!(name(0, 1).as_deref(), Some("Yu Mincho"));
    assert_eq!(name(1, 0).as_deref(), Some("Calibri"));
    let mut u = w.used_font_names();
    u.sort();
    assert_eq!(u, ["Calibri", "MS Gothic", "Yu Mincho"]);
}

/// style_basic.xlsx の行の部分を `rows` に差し替えて開く。
fn with_rows(rows: &str) -> Workbook {
    use std::io::{Cursor, Read, Write};
    let p = format!(
        "{}/../../tests/fixtures/style_basic.xlsx",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut zin = zip::ZipArchive::new(Cursor::new(std::fs::read(p).expect("見本"))).expect("zip");
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).expect("部品");
        let name = f.name().expect("名前").to_string();
        let mut data = Vec::new();
        f.read_to_end(&mut data).expect("読めない");
        if name == "xl/worksheets/sheet1.xml" {
            let s = String::from_utf8(data).expect("UTF-8");
            let (a, rest) = s.split_once("<sheetData>").expect("sheetData");
            let (_, b) = rest.split_once("</sheetData>").expect("sheetData");
            data = format!("{a}<sheetData>{rows}</sheetData>{b}").into_bytes();
        }
        zout.start_file(name, zip::write::SimpleFileOptions::default())
            .expect("書き込み");
        zout.write_all(&data).expect("書き込み");
    }
    open_xlsx_bytes(&zout.finish().expect("閉じる").into_inner()).expect("開く")
}

#[test]
fn style_fixed_rows_follow_custom_height() {
    // customHeight あり／なし × ht あり（既定と違う）／既定と同じ 15pt／なし。と非表示。
    let w = with_rows(concat!(
        r#"<row r="1" ht="30" customHeight="1"><c r="A1"><v>1</v></c></row>"#,
        r#"<row r="2" ht="18.75"><c r="A2"><v>1</v></c></row>"#,
        r#"<row r="3" ht="15" customHeight="1"><c r="A3"><v>1</v></c></row>"#,
        r#"<row r="4" ht="15"><c r="A4"><v>1</v></c></row>"#,
        r#"<row r="5" customHeight="1"><c r="A5"><v>1</v></c></row>"#,
        r#"<row r="6"><c r="A6"><v>1</v></c></row>"#,
        r#"<row r="7" ht="18.75" hidden="1"><c r="A7"><v>1</v></c></row>"#,
        r#"<row r="8" ht="18.75" customHeight="0"><c r="A8"><v>1</v></c></row>"#,
    ));
    // 18.75pt = 25px、30pt = 40px。既定（15pt=20px）と同じ行は row_heights に出ない。
    // ht の無い行 5 は IronCalc の既定 14.5pt（19.33px）になる（Excel は customHeight に必ず ht を付ける）。
    assert_eq!(
        w.row_heights(0),
        vec![
            (0, 40.0),
            (1, 25.0),
            (4, 14.5 * 96.0 / 72.0),
            (6, 0.0),
            (7, 25.0)
        ]
    );
    assert_eq!(w.fixed_rows(0), vec![0, 2, 4, 6]);
    assert!(w.fixed_rows(9).is_empty());
    // 元の見本: 行 2 だけ customHeight。
    assert_eq!(wb().fixed_rows(0), vec![1]);
}

fn height_of(w: &Workbook, s: u32, r: u32, c: u32) -> (f32, bool, Option<String>) {
    let f = w.cell_style(s, r, c);
    (f.size, f.wrap, f.font_name)
}

/// SH-M5-4c5: `cell_height_style` は `cell_style` の大きさ・折り返し・フォント名と同じ
/// （列・行の書式、範囲の書式の長方形、セル、範囲の外を含む）。
#[test]
fn style_height_style_matches_cell_style() {
    let dir = format!("{}/../../tests/fixtures", env!("CARGO_MANIFEST_DIR"));
    let (mut wrapped, mut books) = (0, 0);
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_none_or(|x| x != "xlsx") {
            continue;
        }
        let Ok(mut w) = open_xlsx_bytes(&std::fs::read(&p).unwrap()) else {
            continue;
        };
        books += 1;
        let ch = |size, wrap| ppew_sml::FormatChange {
            size: Some(size),
            wrap: Some(wrap),
            font_name: Some("Meiryo".to_string()),
            ..Default::default()
        };
        // 列 AD 全体・行 35 全体・範囲の書式（長方形）・1セル
        for (range, change) in [
            ((1, 30, 1_048_576, 30), ch(20, true)),
            ((35, 1, 35, 16_384), ch(9, false)),
            ((3, 3, 2000, 40), ch(16, true)),
            ((5, 5, 5, 5), ch(30, false)),
        ] {
            w.apply(ppew_sml::Edit::SetFormat {
                sheet: 0,
                range,
                change,
            })
            .unwrap();
        }
        for s in 0..w.sheet_names().len() as u32 + 1 {
            for r in (0..45).chain([1998, 1999, 2000, u32::MAX - 1, u32::MAX]) {
                for c in (0..45).chain([u32::MAX]) {
                    let (size, wrap, name) = w.cell_height_style(s, r, c);
                    let got = (size, wrap, name.map(str::to_string));
                    assert_eq!(got, height_of(&w, s, r, c), "{p:?} {s} {r} {c}");
                    wrapped += usize::from(wrap);
                }
            }
        }
    }
    assert!(books >= 10, "{books}");
    assert!(wrapped > 1000, "折り返しのセルを比べていない（{wrapped}）");
}
