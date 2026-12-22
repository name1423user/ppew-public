//! 危ないファイル・壊れたファイルは「開けません」の Err（AC-023〜028、WR-M2-1a）。
use ppew_wml::docx::{LoadError, XmlLimits, load_docx_bytes, parse_document_xml};
use std::io::Write;

const CT: &str = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#;
const DOC: &str = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"#;

fn rels(target: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="{target}"/></Relationships>"#
    )
}

fn zip_of(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in parts {
        w.start_file(*n, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn docx(rel_target: &str, document: &[u8]) -> Vec<u8> {
    zip_of(&[
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", rels(rel_target).as_bytes()),
        ("word/document.xml", document),
    ])
}

fn refused(b: Vec<u8>) {
    let e = load_docx_bytes(b).expect_err("must fail");
    assert!(e.to_string().starts_with("このファイルは開けません"), "{e}");
}

#[test]
fn good_file_opens() {
    assert!(load_docx_bytes(docx("word/document.xml", DOC.as_bytes())).is_ok());
}

#[test]
fn zip_bomb() {
    let zeros = vec![0u8; 16 << 20];
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    w.start_file("[Content_Types].xml", o).unwrap();
    w.write_all(CT.as_bytes()).unwrap();
    w.start_file("_rels/.rels", o).unwrap();
    w.write_all(rels("word/document.xml").as_bytes()).unwrap();
    w.start_file("word/document.xml", o).unwrap();
    w.write_all(DOC.as_bytes()).unwrap();
    w.start_file("word/media/bomb.bin", o).unwrap();
    w.write_all(&zeros).unwrap();
    refused(w.finish().unwrap().into_inner());
}

#[test]
fn xml_bomb_dtd() {
    let evil = r#"<?xml version="1.0"?><!DOCTYPE d [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;&a;&a;">]><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>&b;</w:t></w:r></w:p></w:body></w:document>"#;
    refused(docx("word/document.xml", evil.as_bytes()));
}

#[test]
fn path_traversal() {
    refused(docx("../../evil.xml", DOC.as_bytes()));
    refused(zip_of(&[
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", rels("word/document.xml").as_bytes()),
        ("word/document.xml", DOC.as_bytes()),
        ("../evil.xml", b"x"),
    ]));
}

#[test]
fn broken_files() {
    refused(vec![]);
    refused(b"PK\x03\x04 not a zip".to_vec());
    let good = docx("word/document.xml", DOC.as_bytes());
    refused(good[..good.len() / 2].to_vec());
    // 本文なし・関係なし・XML が壊れている
    refused(zip_of(&[("[Content_Types].xml", CT.as_bytes())]));
    refused(docx("word/missing.xml", DOC.as_bytes()));
    refused(docx("word/document.xml", b"<w:document><w:body><w:p>"));
    refused(docx("word/document.xml", b"\xFF\xFE not xml"));
}

fn nested(depth: usize) -> Vec<u8> {
    format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth)).into_bytes()
}

#[test]
fn xml_limits_exact() {
    let lim = XmlLimits {
        max_elements: 4,
        max_depth: 3,
    };
    assert!(parse_document_xml(&nested(3), "/p", &lim).is_ok());
    assert!(matches!(
        parse_document_xml(&nested(4), "/p", &lim),
        Err(LoadError::TooComplex)
    ));
    // 要素数: 浅いまま 4 個は可、5 個は不可
    let flat = |n: usize| format!("<a>{}</a>", "<b/>".repeat(n - 1)).into_bytes();
    assert!(parse_document_xml(&flat(4), "/p", &lim).is_ok());
    assert!(matches!(
        parse_document_xml(&flat(5), "/p", &lim),
        Err(LoadError::TooComplex)
    ));
}

/// 画像・ヘッダーは関係の ID と種類で引く。マクロは部品名を変えてあっても関係の種類で分かる。
#[test]
fn rels_resolve_by_id_and_type_and_renamed_vba_is_macro() {
    const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let doc = format!(
        r#"<w:document xmlns:w="w" xmlns:r="{R}" xmlns:wp="wp" xmlns:a="a"><w:body><w:p><w:r><w:drawing><wp:inline><a:blip r:embed="i1"/></wp:inline></w:drawing></w:r></w:p><w:sectPr><w:headerReference w:type="default" r:id="h1"/><w:headerReference w:type="first" r:id="h1"/></w:sectPr></w:body></w:document>"#
    );
    let rels_of = |items: &[(&str, &str, &str)]| {
        let body: String = items
            .iter()
            .map(|(id, ty, t)| format!(r#"<Relationship Id="{id}" Type="{ty}" Target="{t}"/>"#))
            .collect();
        format!("<Relationships>{body}</Relationships>")
    };
    let image = format!("{R}/image");
    let header = format!("{R}/header");
    let vba = "http://schemas.microsoft.com/office/2006/relationships/vbaProject";
    let part_rels = rels_of(&[
        ("i1", &header, "header1.xml"),
        ("i1", &image, "media/a.png"),
        ("i1", &image, "media/b.png"),
        ("h1", &header, "header1.xml"),
        ("v1", vba, "other.bin"),
    ]);
    let d = load_docx_bytes(zip_of(&[
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", rels("word/document.xml").as_bytes()),
        ("word/document.xml", doc.as_bytes()),
        ("word/_rels/document.xml.rels", part_rels.as_bytes()),
        ("word/header1.xml", b"<w:hdr xmlns:w=\"w\"><w:p/></w:hdr>"),
        ("word/media/a.png", b"a"),
        ("word/media/b.png", b"b"),
        ("word/other.bin", b"v"),
    ]))
    .unwrap();
    assert_eq!(d.images[0].part.as_deref(), Some("/word/media/a.png"));
    assert_eq!(d.headers_footers.len(), 1);
    let refs = &d.sections[0].header_footer_refs;
    assert!(
        refs.iter()
            .all(|r| r.part.as_deref() == Some("/word/header1.xml"))
    );
    assert!(d.has_macros);
}
