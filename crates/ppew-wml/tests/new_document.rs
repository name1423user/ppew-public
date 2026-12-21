use ppew_wml::model::*;
use ppew_wml::new_document::{A4_TWIP, BODY_FONT};

#[test]
fn new_document_is_a4_portrait_with_word_like_styles() {
    let d = Document::new_blank();
    let s = &d.sections[0];
    assert_eq!(s.page_size, Some(A4_TWIP));
    assert!(!s.landscape && s.columns == 1);
    assert_eq!(s.margins, Some([1985, 1701, 1701, 1701]));
    assert_eq!(d.default_size, Some(21));
    assert!(d.fonts.contains(BODY_FONT));
    assert_eq!(d.body.len(), 1);
    let h = d.resolve_style(Some("Heading2")).unwrap();
    assert_eq!((h.bold, h.size), (Some(true), Some(28)));
    assert_eq!(d.resolve_style(None).unwrap().id, "Normal");
}
