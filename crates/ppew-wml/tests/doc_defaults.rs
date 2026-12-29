use ppew_core::display_list::DisplayItem;
use ppew_wml::docx::load_docx_bytes;
use ppew_wml::model::*;
use ppew_wml::page_display::{layout_body, page_display, paginate_body};
use ppew_wml::save::save_new;

/// 文書の既定の段落の間隔と、段落の罫線が画面に出る。
#[test]
fn default_spacing_and_paragraph_border_are_drawn() {
    let mut doc = Document::new_blank();
    let p = |t: &str| {
        Block::Paragraph(Paragraph {
            runs: vec![Run {
                text: t.into(),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        })
    };
    doc.body = vec![p("a"), p("b")];
    let zip = save_new(&doc).unwrap();
    let pkg = ppew_core::package::open_package_bytes(zip, &Default::default()).unwrap();
    let mut changes = ppew_ooxml::PartChanges::new();
    let styles = String::from_utf8(pkg.read_xml_part("/word/styles.xml").unwrap()).unwrap();
    let styles = styles.replace(
        "</w:rPrDefault>",
        "</w:rPrDefault><w:pPrDefault><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"8\" w:color=\"FF0000\"/></w:pBdr><w:spacing w:after=\"400\"/></w:pPr></w:pPrDefault>",
    );
    changes.insert("/word/styles.xml".into(), styles.into_bytes());
    let bytes = ppew_ooxml::save_with_changes_to_vec(&pkg, &changes).unwrap();
    let back = load_docx_bytes(bytes).unwrap();
    assert_eq!(back.default_para.after, Some(400));
    let body = layout_body(&back);
    assert_eq!(
        body.glyphs[0].as_ref().map(|g| g.para.fmt.space_after),
        Some(20.0)
    );
    let pages = paginate_body(&body);
    let drawn = page_display(&body, &pages[0]);
    let lines = drawn
        .items
        .iter()
        .filter(|i| matches!(i, DisplayItem::Stroke { .. }));
    assert_eq!(lines.count(), 2);
}
