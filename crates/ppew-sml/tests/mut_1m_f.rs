//! SH-M5-1m-f: mutants（run 47263643359）の ppew-sml の missed のうち、保存の流れを通して確かめるもの。
//! 見本は scripts/make_fixtures.py の struct_save・sheet_ops。

use ppew_core::package::{Limits, open_package_bytes};
use ppew_sml::*;
use std::collections::BTreeMap;

fn fixture(name: &str) -> Vec<u8> {
    let p = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(p).expect("見本を読めない")
}

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).expect("開けない");
    let names: Vec<String> = pkg.part_names().map(str::to_string).collect();
    names
        .into_iter()
        .map(|n| {
            let d = pkg.read_part(&n).expect("部品を読めない");
            (n, d)
        })
        .collect()
}

fn text(p: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(p[name].clone()).expect("UTF-8")
}

fn zip(p: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, d) in p {
        z.start_file(
            n.trim_start_matches('/'),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        std::io::Write::write_all(&mut z, d).unwrap();
    }
    z.finish().unwrap().into_inner()
}

const THREADED: &str = "/xl/threadedComments/threadedComment1.xml";

/// シートの部品のうち、スレッドのコメントは動かし、プリンター設定は触らずに通す（断らない）。
#[test]
fn mut_insert_rows_moves_threaded_comment_and_passes_printer_settings() {
    let mut p = parts(&fixture("struct_save.xlsx"));
    let rels = "/xl/worksheets/_rels/sheet1.xml.rels";
    let x = text(&p, rels).replace(
        "</Relationships>",
        concat!(
            r#"<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/printerSettings" Target="../printerSettings/printerSettings1.bin"/>"#,
            r#"<Relationship Id="rId9" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment1.xml"/>"#,
            "</Relationships>"
        ),
    );
    p.insert(rels.to_string(), x.into_bytes());
    p.insert(
        THREADED.to_string(),
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
            r#"<threadedComment ref="A4" id="{00000000-0000-0000-0000-000000000001}"><text>x</text></threadedComment>"#,
            r#"</ThreadedComments>"#
        )
        .as_bytes()
        .to_vec(),
    );
    let o = zip(&p);
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::InsertRows {
        sheet: 0,
        at: 3,
        count: 1,
    })
    .unwrap();
    let out = save_xlsx_preserving(&o, &wb).expect("保存できない");
    let q = parts(&out);
    assert!(
        text(&q, THREADED).contains(r#"<threadedComment ref="A5" "#),
        "{}",
        text(&q, THREADED)
    );
}

/// シートを消して別のシートの名前を変えても、残るグラフの参照は新しい名前にする。
#[test]
fn mut_delete_and_rename_rewrites_remaining_chart() {
    let o = fixture("sheet_ops.xlsx");
    let mut wb = open_xlsx_bytes(&o).unwrap();
    wb.apply(Edit::DeleteSheet { sheet: 2 }).unwrap();
    wb.apply(Edit::RenameSheet {
        sheet: 0,
        name: "Main".into(),
    })
    .unwrap();
    let out = save_xlsx_preserving(&o, &wb).expect("保存できない");
    let p = parts(&out);
    let chart = text(&p, "/xl/charts/chart1.xml");
    assert!(chart.contains("<c:f>Main!$A$1:$A$3</c:f>"), "{chart}");
}
