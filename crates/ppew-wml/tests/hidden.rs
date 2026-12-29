//! 隠し文字（`w:vanish`）は画面と PDF に出さず、保存では残す。
mod common;

use ppew_core::display_list::DisplayItem;
use ppew_wml::clipboard::Clip;
use ppew_wml::edit::{Editor, Pos};
use ppew_wml::page_display::{layout_body, page_display, paginate_body};

const BODY: &str = "<w:p><w:r><w:t>AB</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>MEMO</w:t></w:r><w:r><w:t>CD</w:t></w:r></w:p>";

fn drawn(e: &Editor) -> String {
    let body = layout_body(e.document());
    let pages = paginate_body(&body);
    let list = page_display(&body, &pages[0]);
    list.items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn hidden_text_is_not_drawn_but_is_saved_and_typing_stays_visible() {
    let bytes = common::mini_docx(BODY, &[], "", "");
    let pkg = ppew_core::package::open_package_bytes(bytes, &Default::default()).unwrap();
    let mut e = Editor::new(ppew_wml::docx::load_package(&pkg).unwrap());
    assert_eq!(drawn(&e), "ABCD");

    // 隠し文字の直後に打っても見える
    e.apply(ppew_wml::edit::Edit::InsertText {
        pos: Pos {
            block: 0,
            offset: 6,
        },
        text: "x".into(),
    })
    .unwrap();
    assert_eq!(drawn(&e), "ABxCD");

    // 写した隠し文字は隠れたまま
    let at = |offset| Pos { block: 0, offset };
    let c: Clip = e.copy(at(0), at(9)).unwrap();
    assert_eq!(c.plain_text(), "ABxCD");
    e.paste(at(9), &c).unwrap();
    assert_eq!(drawn(&e), "ABxCDABxCD");
    let saved = ppew_wml::save::save_edited(&pkg, &e).unwrap();
    let parts = common::read_parts(&saved);
    let doc = parts.iter().find(|p| p.0 == "word/document.xml").unwrap();
    let xml = String::from_utf8_lossy(&doc.1);
    assert_eq!(xml.matches("MEMO").count(), 2, "{xml}");
    assert_eq!(xml.matches("<w:vanish/>").count(), 2, "{xml}");
}

#[test]
fn hidden_text_and_hidden_character_styles_are_left_out_of_exports_and_copies() {
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let styles = format!(
        "<w:styles xmlns:w=\"{w}\"><w:style w:type=\"character\" w:styleId=\"Base\"><w:rPr><w:vanish/></w:rPr></w:style><w:style w:type=\"character\" w:styleId=\"Memo\"><w:basedOn w:val=\"Base\"/></w:style></w:styles>"
    );
    let rels = "<Relationship Id=\"rId9\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>";
    let run = |rpr: &str, t: &str| format!("<w:r><w:rPr>{rpr}</w:rPr><w:t>{t}</w:t></w:r>");
    let body = format!(
        "<w:p>{}{}{}{}</w:p><w:tbl><w:tr><w:tc><w:p>{}{}</w:p></w:tc></w:tr></w:tbl><w:p/>",
        run("", "AB"),
        run("<w:vanish/>", "SECRET1"),
        run("<w:rStyle w:val=\"Memo\"/>", "SECRET2"),
        run("<w:rStyle w:val=\"Memo\"/><w:vanish w:val=\"0\"/>", "CD"),
        run("", "EF"),
        run("<w:rStyle w:val=\"Memo\"/>", "SECRET3"),
    );
    let bytes = common::mini_docx(&body, &[("word/styles.xml", &styles)], rels, "");
    let pkg = ppew_core::package::open_package_bytes(bytes, &Default::default()).unwrap();
    let e = Editor::new(ppew_wml::docx::load_package(&pkg).unwrap());
    assert_eq!(drawn(&e), "ABCDEF");

    let doc = e.document();
    let fmt = ppew_wml::save_text::detect_format(b"x");
    let outputs = [
        ppew_wml::save_text::save_txt(doc, &fmt, false).unwrap(),
        ppew_wml::save_text::save_md(doc, false).unwrap(),
        ppew_wml::export::save_rtf(doc).unwrap(),
        ppew_wml::export::save_html(doc, "t").unwrap(),
    ];
    for out in outputs {
        let s = String::from_utf8(out).unwrap();
        assert!(!s.contains("SECRET") && s.contains("CD"), "{s}");
    }
    assert!(ppew_wml::save_text::markdown_losses(doc).contains(&"隠し文字".to_string()));
    let at = |block, offset| Pos { block, offset };
    let copied = e.copy(at(0, 0), at(2, 0)).unwrap().plain_text();
    assert!(
        !copied.contains("SECRET") && copied.contains("EF"),
        "{copied}"
    );
}
