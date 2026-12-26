//! UX-02 出す前の点検（AC-036）。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::cell_edit::CellAt;
use ppew_wml::check::{Kind, Place, check};
use ppew_wml::docx::load_package;
use ppew_wml::edit::Pos;

#[test]
fn finds_leftovers_in_order_without_changing_the_document() {
    let p = |t: &str| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>");
    let body = format!(
        "{}{}{}<w:tbl><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>\
         <w:p><w:ins w:id=\"1\" w:author=\"甲\"><w:r><w:rPr><w:rFonts w:ascii=\"Nai Font\" w:eastAsia=\"ＭＳ 明朝\"/></w:rPr><w:t>追加 a</w:t></w:r></w:ins></w:p>",
        p("子どもと子どもの会"),
        p("子供は 1+1=3"),
        p("こどもの日"),
        p("○○様"),
    );
    let core = "<cp:coreProperties xmlns:cp=\"cp\" xmlns:dc=\"dc\"><dc:creator>A &amp; B</dc:creator><cp:lastModifiedBy></cp:lastModifiedBy></cp:coreProperties>";
    let bytes = mini_docx(&body, &[("docProps/core.xml", core)], "", "");
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let doc = load_package(&pkg).unwrap();
    let before = doc.clone();
    let found = check(&doc, Some(&pkg), &["MS Mincho".into()]);
    assert_eq!(doc, before);
    let kinds: Vec<Kind> = found.iter().map(|f| f.kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::Spelling,
            Kind::Sum,
            Kind::Blank,
            Kind::Revision,
            Kind::MissingFont,
            Kind::Author
        ],
        "{found:#?}"
    );
    let pos = |block, offset| Pos { block, offset };
    assert_eq!(
        found[0].place,
        Place::Text {
            cell: None,
            from: pos(1, 0),
            to: pos(1, 2)
        }
    );
    assert_eq!(
        found[2].place,
        Place::Text {
            cell: Some(CellAt {
                block: 3,
                row: 0,
                cell: 0
            }),
            from: pos(0, 0),
            to: pos(0, 2)
        }
    );
    assert!(found[5].message.ends_with("A & B"));
    // 書体の一覧が無ければ書体は調べない
    assert!(
        check(&doc, None, &[])
            .iter()
            .all(|f| !matches!(f.kind, Kind::MissingFont | Kind::Author))
    );
}
