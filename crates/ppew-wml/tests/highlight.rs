use ppew_core::display_list::DisplayItem;
use ppew_wml::docx::load_docx_bytes;
use ppew_wml::model::*;
use ppew_wml::page_display::{layout_body, page_display, paginate_body};
use ppew_wml::save::save_new;

/// 蛍光ペンは保存でも残り、読むと画面に下地が出る。
#[test]
fn highlight_round_trips_and_is_drawn() {
    let mut doc = Document::new_blank();
    doc.body = vec![Block::Paragraph(Paragraph {
        runs: vec![Run {
            text: "abc".into(),
            highlight: Some("yellow"),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })];
    let back = load_docx_bytes(save_new(&doc).unwrap()).unwrap();
    let Block::Paragraph(p) = &back.body[0] else {
        panic!()
    };
    assert_eq!(p.runs[0].highlight, Some("yellow"));
    let body = layout_body(&back);
    let drawn = page_display(&body, &paginate_body(&body)[0]);
    let fills = drawn
        .items
        .iter()
        .filter(|i| matches!(i, DisplayItem::Fill { .. }));
    // 紙の白と、下地。
    assert_eq!(fills.count(), 2);
}
