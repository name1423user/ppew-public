use ppew_core::layout::FontSystem;
use ppew_wml::docx::{XmlLimits, parse_document_xml};
use ppew_wml::report::{LayoutRisk, layout_risks, missing_fonts};

#[test]
fn fonts_and_risks() {
    let x = br#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:rPr><w:rFonts w:ascii="Nonexistent Font XYZ"/></w:rPr><w:t>a</w:t></w:r><w:fldSimple w:instr="PAGE"/></w:p></w:body></w:document>"#;
    let d = parse_document_xml(x, "d", &XmlLimits::default()).unwrap();
    assert!(d.fonts.contains("Nonexistent Font XYZ"));
    let m = missing_fonts(&d, &mut FontSystem::bundled_only());
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].0, "Nonexistent Font XYZ");
    assert_eq!(layout_risks(&d), [LayoutRisk::Fields]);
}
