//! 共用部品の約束（docs/ROADMAP.md「自動で見張っていること」）。
//! Sheets・Writer が ppew-core に頼る部分が、Slides 以外の形でも動くことを確かめる。
//! ここが落ちたら、Slides の作業で共用部品を Slides 専用にしてしまった印。
//! `cargo test -p ppew-core --test shared_contract`

use std::io::{Cursor, Write};

use ppew_core::display_list::{DisplayItem, DisplayList, Paint, Path, PathEl, Point, Size};
use ppew_core::model::Color;
use ppew_core::package::{Limits, OpenError, open_package_bytes, resolve_target};
use ppew_core::pdf::render_pdf;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const CT: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#;

fn build(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        w.start_file(*name, SimpleFileOptions::default()).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// Sheets（sheets/PLAN M2-T01: ppew-core の上限つき読み込みを通す）が開く .xlsm の形。
#[test]
fn opens_xlsx_shaped_package() {
    let sheet = "<worksheet><sheetData><row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c></row></sheetData></worksheet>";
    let strings = "<sst><si><t>売上</t></si></sst>";
    let vba: &[u8] = b"\xd0\xcf\x11\xe0 macro bytes";
    let pkg = open_package_bytes(
        build(&[
            ("[Content_Types].xml", CT.as_bytes()),
            ("_rels/.rels", b"<Relationships/>"),
            ("xl/workbook.xml", b"<workbook/>"),
            ("xl/_rels/workbook.xml.rels", b"<Relationships/>"),
            ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
            ("xl/sharedStrings.xml", strings.as_bytes()),
            ("xl/vbaProject.bin", vba),
        ]),
        &Limits::default(),
    )
    .unwrap();

    let wb = resolve_target("/", "xl/workbook.xml").unwrap();
    assert_eq!(pkg.read_xml_part(&wb).unwrap(), b"<workbook/>");
    let s1 = resolve_target(&wb, "worksheets/sheet1.xml").unwrap();
    assert_eq!(s1, "/xl/worksheets/sheet1.xml");
    assert_eq!(pkg.read_xml_part(&s1).unwrap(), sheet.as_bytes());
    // 日本語の共有文字列はそのままのバイト列で読める
    assert_eq!(
        pkg.read_xml_part("/xl/sharedStrings.xml").unwrap(),
        strings.as_bytes()
    );
    // マクロは実行せず、バイト列のまま取り出せる（保存で書き戻すため）
    assert_eq!(pkg.read_part("/xl/vbaProject.bin").unwrap(), vba);
}

/// Writer（writer/PLAN M1-T01）が開く .docx の形。
#[test]
fn opens_docx_shaped_package_and_refuses_outside_targets() {
    let doc = "<w:document xmlns:w=\"urn:w\"><w:body><w:p><w:r><w:t>本文</w:t></w:r></w:p></w:body></w:document>";
    let pkg = open_package_bytes(
        build(&[
            ("[Content_Types].xml", CT.as_bytes()),
            ("_rels/.rels", b"<Relationships/>"),
            ("word/document.xml", doc.as_bytes()),
            ("word/_rels/document.xml.rels", b"<Relationships/>"),
            ("word/styles.xml", b"<w:styles xmlns:w=\"urn:w\"/>"),
            ("customXml/item1.xml", b"<item/>"),
        ]),
        &Limits::default(),
    )
    .unwrap();

    let main = resolve_target("/", "word/document.xml").unwrap();
    assert_eq!(pkg.read_xml_part(&main).unwrap(), doc.as_bytes());
    assert!(pkg.contains(&resolve_target(&main, "styles.xml").unwrap()));
    // 1つ上のフォルダへの関係は辿れる
    let item = resolve_target(&main, "../customXml/item1.xml").unwrap();
    assert_eq!(pkg.read_xml_part(&item).unwrap(), b"<item/>");
    // パッケージの外を指す関係先は辿らない
    for outside in [
        "../../secret.xml",
        "file:///etc/passwd",
        "C:/x.xml",
        "//host/x.xml",
    ] {
        assert!(
            matches!(
                resolve_target(&main, outside),
                Err(OpenError::InvalidPartName)
            ),
            "{outside}"
        );
    }
}

/// .docx の本文に DTD（XML 爆弾・外部実体）があれば断る。
#[test]
fn refuses_dtd_in_docx_body() {
    let xml = br#"<?xml version="1.0"?><!DOCTYPE w [<!ENTITY x SYSTEM "file:///etc/passwd">]><w:document xmlns:w="urn:w">&x;</w:document>"#;
    let pkg = open_package_bytes(build(&[("word/document.xml", xml)]), &Limits::default()).unwrap();
    assert!(matches!(
        pkg.read_xml_part("/word/document.xml"),
        Err(OpenError::DtdForbidden)
    ));
}

fn page(width: f32, height: f32) -> DisplayList {
    let p = |x, y| Point { x, y };
    DisplayList {
        size: Size { width, height },
        items: vec![DisplayItem::Fill {
            path: Path(vec![
                PathEl::MoveTo(p(72.0, 72.0)),
                PathEl::LineTo(p(width - 72.0, 72.0)),
                PathEl::LineTo(p(width - 72.0, 144.0)),
                PathEl::Close,
            ]),
            paint: Paint::Solid(Color::BLACK),
        }],
        ..DisplayList::default()
    }
}

/// ページ数。krilla はページを圧縮しないので、ページの辞書を数える（`/Pages` は除く）。
fn count_pages(pdf: &[u8]) -> usize {
    let s = String::from_utf8_lossy(pdf);
    ["/Type/Page", "/Type /Page"]
        .iter()
        .map(|p| s.matches(p).count() - s.matches(&format!("{p}s")).count())
        .sum()
}

/// Writer・Sheets の PDF 書き出し（各 PLAN M2）は A4 で、横向きのページも混ざる。
/// Slides は 16:9 しか試していないので、ここで確かめる。単位はポイント。
#[test]
fn pdf_mixes_a4_portrait_and_landscape_pages() {
    let (w, h) = (595.0, 842.0);
    let pdf = render_pdf(&[page(w, h), page(w, h), page(h, w)]).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    assert_eq!(count_pages(&pdf), 3);
    let s = String::from_utf8_lossy(&pdf);
    assert!(s.contains("595 842"), "縦の A4 が無い");
    assert!(s.contains("842 595"), "横の A4 が無い");
}
