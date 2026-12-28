//! 段落スタイル（`w:style` の `rPr`）の太字・斜体が描画命令（画面と PDF の元）に出る。

mod common;

use ppew_core::display_list::DisplayItem;
use ppew_wml::model::{Block, Document, Style};
use ppew_wml::page_display::{layout_body, page_display, paginate_body};

#[test]
fn style_bold_and_italic_reach_the_glyphs() {
    let mut d = Document::new_blank();
    d.styles.push(Style {
        id: "Base".into(),
        is_paragraph: true,
        bold: Some(true),
        ..Default::default()
    });
    // 親の太字を引き継ぎ、斜体を足す。
    d.styles.push(Style {
        id: "Child".into(),
        is_paragraph: true,
        based_on: Some("Base".into()),
        italic: Some(true),
        ..Default::default()
    });
    let Some(Block::Paragraph(p)) = d.body.first_mut() else {
        panic!("段落");
    };
    p.style_id = Some("Child".into());
    p.runs = vec![ppew_wml::model::Run {
        text: "ab".into(),
        ..Default::default()
    }]
    .into();
    let b = layout_body(&d);
    let styled = page_display(&b, &paginate_body(&b)[0])
        .items
        .into_iter()
        .find_map(|i| match i {
            DisplayItem::Glyphs {
                variations, skew, ..
            } => Some((variations, skew)),
            _ => None,
        });
    assert_eq!(styled, Some((vec![(*b"wght", 700.0)], Some(14.0))));
}

#[test]
fn style_color_reaches_the_glyphs_and_a_run_color_wins() {
    let style = |id: &str, based: &str, rpr: &str| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"{id}\">{based}<w:rPr>{rpr}</w:rPr></w:style>"
        )
    };
    let styles = format!(
        "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">{}{}</w:styles>",
        style("Heading1", "", "<w:color w:val=\"345A8A\"/>"),
        style("Sub", "<w:basedOn w:val=\"Heading1\"/>", ""),
    );
    let body = "<w:p><w:pPr><w:pStyle w:val=\"Sub\"/></w:pPr><w:r><w:t>a</w:t></w:r>\
<w:r><w:rPr><w:color w:val=\"FF0000\"/></w:rPr><w:t>b</w:t></w:r></w:p>";
    let bytes = common::mini_docx(
        body,
        &[("word/styles.xml", &styles)],
        "<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>",
        "",
    );
    let d = ppew_wml::docx::load_docx_bytes(bytes).unwrap();
    let b = layout_body(&d);
    let colors: Vec<_> = page_display(&b, &paginate_body(&b)[0])
        .items
        .into_iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { color: c, .. } => Some((c.r, c.g, c.b)),
            _ => None,
        })
        .collect();
    assert_eq!(colors, [(0x34, 0x5A, 0x8A), (0xFF, 0, 0)]);
}
