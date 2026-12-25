//! 段落スタイル（`w:style` の `rPr`）の太字・斜体が描画命令（画面と PDF の元）に出る。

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
