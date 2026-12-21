use ppew_wml::docx::load_docx;
use ppew_wml::model::Block;

fn fixtures() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

#[test]
fn load_fixtures() {
    let d = load_docx(fixtures().join("writer_basic.docx")).unwrap();
    assert_eq!(d.main_part, "/word/document.xml");
    // 見出し・本文・太字・通常+斜体・番号3つ・表・sectPr
    assert_eq!(d.body.len(), 10);
    let Block::Paragraph(h) = &d.body[0] else {
        panic!()
    };
    assert_eq!(h.style_id.as_deref(), Some("Heading1"));
    assert_eq!(h.runs[0].text, "見出しの例");
    let Block::Paragraph(b) = &d.body[2] else {
        panic!()
    };
    assert!(b.runs[0].bold);
    let Block::Paragraph(m) = &d.body[3] else {
        panic!()
    };
    assert_eq!(m.runs.len(), 2);
    assert!(m.runs[1].italic);
    assert_eq!(m.runs[1].text, "斜体&記号");
    let Block::Paragraph(n) = &d.body[5] else {
        panic!()
    };
    assert_eq!(
        (
            n.numbering.as_ref().unwrap().num_id,
            n.numbering.as_ref().unwrap().level
        ),
        (1, 1)
    );
    assert!(matches!(d.body[6], Block::Other(_)));

    // PPEW_FIXTURES の実物は開けることだけ確かめる（無ければ飛ばす）
    if let Some(dir) = std::env::var_os("PPEW_FIXTURES") {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().extension().is_some_and(|x| x == "docx") {
                assert!(load_docx(e.path()).is_ok());
            }
        }
    }
}
