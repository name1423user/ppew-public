use ppew_wml::edit::{EditError, Editor};
use ppew_wml::model::*;

fn ed() -> Editor {
    Editor::new(Document::new_blank())
}

#[test]
fn sections_page_setup_columns_undo() {
    let mut e = ed();
    let before = e.document().sections.clone();
    e.set_page_setup(0, (16838, 11906), [1000, 1000, 1000, 1000], true)
        .unwrap();
    e.set_columns(0, 2, 720).unwrap();
    e.set_section_break(0, SectionBreak::Continuous).unwrap();
    e.set_title_page(0, true).unwrap();
    let s = &e.document().sections[0];
    assert_eq!(
        (s.page_size, s.landscape, s.columns),
        (Some((16838, 11906)), true, 2)
    );
    assert!(s.title_pg && s.break_kind == SectionBreak::Continuous);
    for _ in 0..4 {
        assert!(e.undo());
    }
    assert_eq!(e.document().sections, before);
    assert!(e.redo());
}

#[test]
fn sections_rejects_bad_values() {
    let mut e = ed();
    let m = [100; 4];
    assert_eq!(
        e.set_page_setup(0, (11906, 16838), m, true),
        Err(EditError::OutOfRange)
    );
    assert_eq!(
        e.set_page_setup(0, (0, 100), m, false),
        Err(EditError::OutOfRange)
    );
    assert_eq!(
        e.set_page_setup(0, (200, 16838), [0, 100, 0, 100], false),
        Err(EditError::OutOfRange)
    );
    assert_eq!(
        e.set_page_setup(3, (11906, 16838), m, false),
        Err(EditError::OutOfRange)
    );
    assert_eq!(e.set_columns(0, 0, 0), Err(EditError::OutOfRange));
    assert!(!e.can_undo());
}

#[test]
fn sections_header_footer_new_and_replace() {
    let mut e = ed();
    let (h, d) = (HeaderFooterKind::Header, HeaderFooterScope::Default);
    e.set_header_footer_text(0, h.clone(), d.clone(), "上")
        .unwrap();
    e.set_header_footer_text(0, h.clone(), d.clone(), "下")
        .unwrap();
    e.set_header_footer_text(0, HeaderFooterKind::Footer, HeaderFooterScope::First, "F")
        .unwrap();
    let doc = e.document();
    assert_eq!(doc.headers_footers.len(), 2);
    assert_eq!(doc.sections[0].header_footer_refs.len(), 2);
    let Block::Paragraph(p) = &doc.headers_footers[0].blocks[0] else {
        panic!()
    };
    assert_eq!(p.runs[0].text, "下");
    assert!(e.undo() && e.undo());
    let Block::Paragraph(p) = &e.document().headers_footers[0].blocks[0] else {
        panic!()
    };
    assert_eq!(p.runs[0].text, "上");
    assert!(e.undo());
    assert!(
        e.document().headers_footers.is_empty()
            && e.document().sections[0].header_footer_refs.is_empty()
    );
    assert_eq!(
        e.set_header_footer_text(2, h, d, "x"),
        Err(EditError::OutOfRange)
    );
}
