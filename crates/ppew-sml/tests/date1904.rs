//! 1904年起点の日付（`workbookPr date1904="1"`）の表示・関数・入力・保存。
#![allow(clippy::disallowed_methods)]

use std::io::{Cursor, Write};

use ppew_sml::*;

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// A1 は 43538（1904年起点の 2023/3/15）。B 列は関数。
fn book(date1904: bool) -> Vec<u8> {
    let pr = if date1904 {
        r#"<workbookPr date1904="1"/>"#
    } else {
        ""
    };
    let ct = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    let f = |r: u32, f: &str| format!(r#"<row r="{r}"><c r="B{r}"><f>{f}</f></c></row>"#);
    let rows = format!(
        r#"<row r="1"><c r="A1" s="1"><v>43538</v></c><c r="B1"><f>YEAR(A1)</f></c></row>{}{}{}{}"#,
        f(2, "DATE(2023,3,15)"),
        f(3, "TEXT(A1,\"yyyy-mm-dd\")"),
        f(4, "WEEKDAY(A1)"),
        f(5, "DATE(1904,1,1)"),
    );
    let parts = [
        (
            "[Content_Types].xml",
            format!(
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/></Types>"#
            ),
        ),
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"<workbook xmlns="{NS}" xmlns:r="{REL}">{pr}<sheets><sheet name="s" sheetId="1" r:id="rId1"/></sheets></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/styles.xml",
            format!(
                r#"<styleSheet xmlns="{NS}"><fonts><font/></fonts><fills><fill/></fills><borders><border/></borders><cellStyleXfs><xf/></cellStyleXfs><cellXfs><xf/><xf numFmtId="14" applyNumberFormat="1"/></cellXfs><cellStyles><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(r#"<worksheet xmlns="{NS}"><sheetData>{rows}</sheetData></worksheet>"#),
        ),
    ];
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in parts {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn texts(wb: &Workbook, col: i32, rows: std::ops::RangeInclusive<i32>) -> Vec<String> {
    rows.map(|r| wb.cell_text(0, r, col)).collect()
}

#[test]
fn shows_and_calculates_from_1904() {
    let wb = open_bytes(&book(true)).unwrap();
    assert_eq!(wb.cell_text(0, 1, 1), "2023/3/15");
    // 2023/3/15 は水曜。
    assert_eq!(
        texts(&wb, 2, 1..=5),
        ["2023", "43538", "2023-03-15", "4", "0"]
    );
    assert!(wb.warnings().iter().all(|w| !w.contains("1904")));
    // 同じ数は、ふつうのブックでは 4年と1日前。
    assert_eq!(
        open_bytes(&book(false)).unwrap().cell_text(0, 1, 1),
        "2019/3/14"
    );
}

#[test]
fn typed_dates_and_save_keep_the_1904_base() {
    let original = book(true);
    let mut wb = open_bytes(&original).unwrap();
    for (row, text) in [
        (1, "2023/3/16"),
        (2, "2023年3月17日"),
        (3, "3月18日"),
        (4, "1900/1/1"),
    ] {
        wb.set_input(0, row, 3, text).unwrap();
    }
    assert_eq!(wb.cell_text(0, 1, 3), "2023/3/16");
    assert_eq!(wb.cell_text(0, 2, 3), "2023年3月17日");
    assert_eq!(wb.cell_text(0, 3, 3), "3月18日");
    // 起点より前の日は日付にしない。
    assert_eq!(wb.cell_text(0, 4, 3), "1900/1/1");
    wb.set_input(0, 6, 1, "=TEXT(C1-A1,\"0\")").unwrap();
    assert_eq!(wb.cell_text(0, 6, 1), "1");

    let saved = save_xlsx_preserving(&original, &wb).unwrap();
    let back = open_bytes(&saved).unwrap();
    assert_eq!(texts(&back, 3, 1..=2), ["2023/3/16", "2023年3月17日"]);
    assert_eq!(back.cell_text(0, 1, 1), "2023/3/15");
    // workbookPr を書けない新しい書き出しは断る。
    assert!(save_xlsx_new(&wb).is_err());
}
