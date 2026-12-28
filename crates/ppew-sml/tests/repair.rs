//! よその道具が作った .xlsx（styles の節が無い・styles.xml が無い・番地が無い）を開けて、
//! 編集して保存し直せることを確かめる。
#![allow(clippy::disallowed_methods)]

use std::io::{Cursor, Write};

use ppew_sml::*;

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn book(styles: Option<&str>, sheet_data: &str) -> Vec<u8> {
    let styles_type = if styles.is_some() {
        r#"<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#
    } else {
        ""
    };
    let styles_rel = if styles.is_some() {
        format!(r#"<Relationship Id="rId2" Type="{REL}/styles" Target="styles.xml"/>"#)
    } else {
        String::new()
    };
    let mut parts = vec![
        (
            "[Content_Types].xml",
            format!(
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>{styles_type}</Types>"#
            ),
        ),
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"<workbook xmlns="{NS}" xmlns:r="{REL}"><sheets><sheet name="s" sheetId="1" r:id="rId1"/></sheets></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/>{styles_rel}</Relationships>"#
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(r#"<worksheet xmlns="{NS}"><sheetData>{sheet_data}</sheetData></worksheet>"#),
        ),
    ];
    if let Some(s) = styles {
        parts.push(("xl/styles.xml", s.to_string()));
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in parts {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

const ROWS: &str = r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c></row>"#;

/// 開く → 値と書式を変える → 保存 → 開き直す。
fn round_trip(bytes: &[u8]) {
    let mut wb = open_bytes(bytes).unwrap();
    assert_eq!(wb.cell_text(0, 1, 1), "1");
    assert_eq!(wb.cell_text(0, 1, 2), "2");
    wb.apply(Edit::SetInput {
        sheet: 0,
        row: 2,
        col: 1,
        text: "=A1+B1".into(),
    })
    .unwrap();
    wb.apply(Edit::SetFormat {
        sheet: 0,
        range: (1, 1, 1, 1),
        change: FormatChange {
            bold: Some(true),
            num_fmt: Some("0.00".into()),
            ..Default::default()
        },
    })
    .unwrap();
    let saved = save_xlsx_preserving(bytes, &wb).unwrap();
    let again = open_bytes(&saved).unwrap();
    assert_eq!(again.cell_text(0, 1, 1), "1.00");
    assert_eq!(again.cell_text(0, 1, 2), "2");
    assert_eq!(again.cell_text(0, 2, 1), "3");
    assert!(again.cell_style(0, 0, 0).bold);
}

#[test]
fn styles_without_cell_styles_opens() {
    // Apache POI の形（cellStyles が無い）
    let s = format!(
        r#"<styleSheet xmlns="{NS}"><numFmts count="0"/><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="1"><xf xfId="0"/></cellXfs></styleSheet>"#
    );
    round_trip(&book(Some(&s), ROWS));
}

#[test]
fn empty_style_sheet_opens() {
    round_trip(&book(Some(&format!(r#"<styleSheet xmlns="{NS}"/>"#)), ROWS));
}

#[test]
fn prefixed_style_sheet_opens() {
    let s = format!(r#"<x:styleSheet xmlns:x="{NS}"><x:fonts count="0"/></x:styleSheet>"#);
    round_trip(&book(Some(&s), ROWS));
}

#[test]
fn missing_styles_part_opens() {
    round_trip(&book(None, ROWS));
}

#[test]
fn rows_and_cells_without_references_open() {
    round_trip(&book(None, "<row><c><v>1</v></c><c><v>2</v></c></row>"));
}

/// 3D 参照と読めない式は、計算し直しても保存された値のまま。
#[test]
fn unreadable_formulas_keep_saved_values() {
    let rows = r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c><c r="C1"><f>SUM(s:s!A1:B1)</f><v>3</v></c><c r="D1"><f>RANK(A1,(A1,B1),1)</f><v>1</v></c></row>"#;
    let mut wb = open_bytes(&book(None, rows)).unwrap();
    wb.recalculate().unwrap();
    assert_eq!(wb.cell_text(0, 1, 3), "3");
    assert_eq!(wb.cell_text(0, 1, 4), "1");
}

/// .NET の道具の形（要素に接頭辞が付く）は、保存もできる。
#[test]
fn prefixed_sheet_can_be_saved() {
    let plain = book(None, ROWS);
    let mut zip = zip::ZipArchive::new(Cursor::new(plain)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut body = String::new();
        std::io::Read::read_to_string(&mut f, &mut body).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            body = format!(
                r#"<x:worksheet xmlns:x="{NS}"><x:sheetData><x:row r="1"><x:c r="A1"><x:v>1</x:v></x:c><x:c r="B1"><x:v>2</x:v></x:c></x:row></x:sheetData></x:worksheet>"#
            );
        }
        out.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(body.as_bytes()).unwrap();
    }
    round_trip(&out.finish().unwrap().into_inner());
}

/// ふりがな（rPh）はセルの値に入れない（Excel で日本語を打つと付く）。
#[test]
fn phonetic_runs_are_not_part_of_the_text() {
    let ph = r#"<rPh sb="0" eb="2"><t>ジンコウ</t></rPh><phoneticPr fontId="1"/>"#;
    let rows = format!(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>人口</t>{ph}</is></c><c r="B1" t="inlineStr"><is><r><t>人</t></r><r><t>口</t></r>{ph}</is></c></row>"#
    );
    let wb = open_bytes(&book(None, &rows)).unwrap();
    assert_eq!(wb.cell_text(0, 1, 1), "人口");
    assert_eq!(wb.cell_text(0, 1, 2), "人口");
}
