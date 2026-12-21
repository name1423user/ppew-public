use ppew_wml::docx::load_docx_bytes;
use ppew_wml::model::*;
use ppew_wml::report::external_refs;
use std::io::Write;

#[test]
fn external_refs_recorded_not_read() {
    let ct = br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#;
    let rels = br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let drels = br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="http://example.com/a.png" TargetMode="External"/><Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="http://example.com/" TargetMode="External"/></Relationships>"#;
    let doc = br#"<?xml version="1.0"?><w:document xmlns:w="w"><w:body><w:p><w:fldSimple w:instr=" INCLUDETEXT &quot;x.docx&quot; "><w:r><w:t>c</w:t></w:r></w:fldSimple></w:p></w:body></w:document>"#;
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in [
        ("[Content_Types].xml", &ct[..]),
        ("_rels/.rels", rels),
        ("word/_rels/document.xml.rels", drels),
        ("word/document.xml", doc),
    ] {
        w.start_file(n, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b).unwrap();
    }
    let d = load_docx_bytes(w.finish().unwrap().into_inner()).unwrap();
    // 外部の画像は読まない（part なし）
    assert!(d.images.iter().all(|i| i.part.is_none()));
    let refs = external_refs(&d);
    let kinds: Vec<_> = refs.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        [
            ExternalKind::Image,
            ExternalKind::Hyperlink,
            ExternalKind::Field
        ]
    );
    assert_eq!(refs[2].target, "x.docx");
    // 確認なしでは参照先を渡さない。確認したときだけ渡す
    assert!(refs.iter().all(|r| r.open_target(false).is_none()));
    assert_eq!(refs[0].open_target(true), Some("http://example.com/a.png"));
}
