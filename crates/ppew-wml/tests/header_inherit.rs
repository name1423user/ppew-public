use ppew_wml::edit::Editor;
use ppew_wml::model::*;

/// 前の節から引き継いだヘッダーは中身が出て、直すと書式を残して元の部品が変わる。
#[test]
fn an_inherited_header_is_shown_and_edited_in_place() {
    let mut doc = Document::new_blank();
    doc.sections.push(doc.sections[0].clone());
    let mut e = Editor::new(doc);
    let (kind, scope) = (HeaderFooterKind::Header, HeaderFooterScope::Default);
    e.set_header_footer_text(0, kind.clone(), scope.clone(), "abc")
        .unwrap();
    let mut hfs = e.document().headers_footers.clone();
    let Block::Paragraph(p) = &mut hfs[0].blocks[0] else {
        panic!()
    };
    p.runs[0].bold = true;
    e.edit_headers_footers(hfs).unwrap();
    assert_eq!(e.header_footer_line(1, &kind, &scope), "abc");
    e.set_header_footer_text(1, kind.clone(), scope.clone(), "abcd")
        .unwrap();
    let d = e.document();
    assert_eq!(d.headers_footers.len(), 1);
    assert_eq!(e.header_footer_line(0, &kind, &scope), "abcd");
    let Block::Paragraph(p) = &d.headers_footers[0].blocks[0] else {
        panic!()
    };
    assert!(p.runs.iter().all(|r| r.bold));
}
