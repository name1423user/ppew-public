//! 1ページに入らない脚注は、次のページへ続く（画面も PDF も同じ描画命令）。
mod common;

use ppew_core::display_list::DisplayItem;
use ppew_wml::page_display::{layout_body, page_display, paginate_body};

#[test]
fn every_line_of_a_long_footnote_is_drawn() {
    let text: String = (0..400).map(|i| format!("これは{i:03}番の文。")).collect();
    let body = "<w:p><w:r><w:t>本文</w:t></w:r><w:r><w:footnoteReference w:id=\"1\"/></w:r></w:p>";
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let notes = format!(
        "<w:footnotes xmlns:w=\"{w}\"><w:footnote w:id=\"1\"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:footnote></w:footnotes>"
    );
    let rels = "<Relationship Id=\"rId9\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes\" Target=\"footnotes.xml\"/>";
    let bytes = common::mini_docx(body, &[("word/footnotes.xml", &notes)], rels, "");
    let pkg = ppew_core::package::open_package_bytes(bytes, &Default::default()).unwrap();
    let doc = ppew_wml::docx::load_package(&pkg).unwrap();
    let layout = layout_body(&doc);
    let pages = paginate_body(&layout);
    assert!(pages.len() > 1, "{}", pages.len());
    let mut drawn = String::new();
    for page in &pages {
        let list = page_display(&layout, page);
        for item in &list.items {
            if let DisplayItem::Glyphs { text, origin, .. } = item {
                assert!(origin.y < list.size.height, "{} {}", origin.y, text);
                drawn.push_str(text);
            }
        }
    }
    assert!(drawn.contains(&text), "{}", drawn.chars().count());
}
