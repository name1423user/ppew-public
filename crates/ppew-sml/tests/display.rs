//! よその表を開いたときの「画面に出る文字」を固定する。表はここで組み立てる（外のファイルは入れない）。
//! 期待する文字は日本の Excel の表示。表示の食い違いを直したら、ここに1行足す。
#![allow(clippy::disallowed_methods)]

use std::io::{Cursor, Write};

use ppew_sml::*;

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// (組み込みの番号か 0, 表示形式, セルの値, 出る文字)
const CASES: &[(u32, &str, &str, &str)] = &[
    (0, "", "1234.5", "1234.5"),
    (3, "", "1234567", "1,234,567"),
    (10, "", "0.005", "0.50%"),
    (14, "", "45000", "2023/3/15"),
    (22, "", "45000.5", "2023/3/15 12:00"),
    (31, "", "45000", "2023年3月15日"),
    (57, "", "45000", "R5.3.15"),
    (0, "\"¥\"#,##0;[Red]\"¥\"\\-#,##0", "1234", "¥1,234"),
    (0, "¥#,##0", "-1234", "-¥1,234"),
    (0, "#,##0円", "1234", "1,234円"),
    (0, "m\"月\"d\"日\"(aaa)", "45000", "3月15日(水)"),
    (
        0,
        "[$-411]ggge\"年\"m\"月\"d\"日\"",
        "43586",
        "令和1年5月1日",
    ),
    (0, "h:mm:ss AM/PM", "49.99999999999996", "12:00:00 AM"),
    (0, "[h]:mm", "1.5", "36:00"),
    (0, "#,##0;\"\";0", "-1", ""),
    (0, "#", "0", ""),
    (0, "\\<0\\>", "310", "<310>"),
];

fn book() -> Vec<u8> {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let (mut fmts, mut xfs, mut rows) = (String::new(), String::from("<xf/>"), String::new());
    for (i, (id, code, value, _)) in CASES.iter().enumerate() {
        let id = if code.is_empty() {
            *id
        } else {
            let id = 164 + i as u32;
            fmts += &format!(r#"<numFmt numFmtId="{id}" formatCode="{}"/>"#, esc(code));
            id
        };
        xfs += &format!(r#"<xf numFmtId="{id}" applyNumberFormat="1"/>"#);
        let r = i + 1;
        rows += &format!(r#"<row r="{r}"><c r="A{r}" s="{r}"><v>{value}</v></c></row>"#);
    }
    // ふりがな付きの文字は、ふりがなを出さない。
    let r = CASES.len() + 1;
    rows += &format!(r#"<row r="{r}"><c r="A{r}" t="s"><v>0</v></c></row>"#);
    let ct = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    let parts = [
        (
            "[Content_Types].xml",
            format!(
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{ct}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ct}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{ct}.styles+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="{ct}.sharedStrings+xml"/></Types>"#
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
                r#"<workbook xmlns="{NS}" xmlns:r="{REL}"><sheets><sheet name="s" sheetId="1" r:id="rId1"/></sheets></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{REL}/styles" Target="styles.xml"/><Relationship Id="rId3" Type="{REL}/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/styles.xml",
            format!(
                r#"<styleSheet xmlns="{NS}"><numFmts>{fmts}</numFmts><fonts><font/></fonts><fills><fill/></fills><borders><border/></borders><cellStyleXfs><xf/></cellStyleXfs><cellXfs>{xfs}</cellXfs><cellStyles><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#
            ),
        ),
        (
            "xl/sharedStrings.xml",
            format!(
                r#"<sst xmlns="{NS}"><si><t>人口</t><rPh sb="0" eb="2"><t>ジンコウ</t></rPh></si></sst>"#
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

#[test]
fn shown_text_matches_excel() {
    let wb = open_bytes(&book()).unwrap();
    let mut wrong = Vec::new();
    for (row, (id, code, value, want)) in (1..).zip(CASES) {
        let got = wb.cell_text(0, row, 1);
        if got != *want {
            wrong.push(format!("{id} {code} {value}: {got:?} != {want:?}"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
    assert_eq!(wb.cell_text(0, CASES.len() as i32 + 1, 1), "人口");
}
