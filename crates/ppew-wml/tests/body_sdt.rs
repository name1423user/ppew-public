//! 本文直下の `w:sdt`（Word の自動目次など）の中身は、元の場所に出る。
mod common;

use ppew_core::display_list::DisplayItem;
use ppew_wml::page_display::{layout_body, page_display, paginate_body};

#[test]
fn contents_of_a_body_sdt_are_drawn_where_they_are() {
    let p = |t: &str| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>");
    let body = format!(
        "{}{}<w:sdt><w:sdtContent>{}</w:sdtContent></w:sdt>{}",
        p("one"),
        p("two"),
        p("toc"),
        p("end")
    );
    let bytes = common::mini_docx(&body, &[], "", "");
    let pkg = ppew_core::package::open_package_bytes(bytes, &Default::default()).unwrap();
    let doc = ppew_wml::docx::load_package(&pkg).unwrap();
    let layout = layout_body(&doc);
    let list = page_display(&layout, &paginate_body(&layout)[0]);
    let drawn: Vec<&str> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(drawn, ["one", "two", "toc", "end"]);
}
