//! 段落の無い .docx（python-docx の `Document()` をそのまま保存した物）にも打てる。
mod common;

use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::Block;

#[test]
fn a_document_with_only_sectpr_takes_text_and_a_table_before_it() {
    let bytes = common::mini_docx("", &[], "", "");
    let pkg = ppew_core::package::open_package_bytes(bytes, &Default::default()).unwrap();
    let mut e = Editor::new(ppew_wml::docx::load_package(&pkg).unwrap());
    assert!(!e.is_modified());
    assert!(matches!(e.document().body[0], Block::Paragraph(_)));
    let pos = Pos {
        block: 0,
        offset: 0,
    };
    e.apply(Edit::InsertText {
        pos,
        text: "hello".into(),
    })
    .unwrap();
    // 末尾を指しても、表は節の設定の前
    e.insert_table(e.document().body.len(), 1, 1).unwrap();
    assert!(matches!(e.document().body[1], Block::Table(_)));
    let saved = ppew_wml::save::save_edited(&pkg, &e).unwrap();
    let parts = common::read_parts(&saved);
    let doc = parts.iter().find(|p| p.0 == "word/document.xml").unwrap();
    let xml = String::from_utf8_lossy(&doc.1);
    let at = |s: &str| xml.find(s).unwrap_or_else(|| panic!("{s}: {xml}"));
    assert!(
        at("hello") < at("<w:tbl>") && at("<w:tbl>") < at("<w:sectPr"),
        "{xml}"
    );
}
