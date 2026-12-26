//! 新しいスタイルを作る・スタイルに反映: 元に戻す・保存して開き直す。
#![allow(clippy::disallowed_methods)]

mod common;

use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{EditError, Editor};
use ppew_wml::model::*;
use ppew_wml::save::{save_edited, save_new};

fn para(text: &str, bold: bool) -> Block {
    Block::Paragraph(Paragraph {
        runs: vec![Run {
            text: text.into(),
            bold,
            size: bold.then_some(32),
            ..Default::default()
        }]
        .into(),
        props: ParaProps {
            after: bold.then_some(240),
            align: bold.then_some(Align::Center),
            ..Default::default()
        },
        ..Default::default()
    })
}

fn paragraph(d: &Document, i: usize) -> &Paragraph {
    match &d.body[i] {
        Block::Paragraph(p) => p,
        other => panic!("{other:?}"),
    }
}

fn style<'a>(d: &'a Document, name: &str) -> &'a Style {
    d.styles.iter().find(|s| s.name == name).expect("style")
}

fn check_created(d: &Document) {
    let s = style(d, "見出し <A>");
    assert_eq!(
        (s.bold, s.size, s.para.after, s.para.align),
        (Some(true), Some(32), Some(240), Some(Align::Center))
    );
    let p = paragraph(d, 0);
    assert_eq!(p.style_id.as_deref(), Some(s.id.as_str()));
    assert_eq!(p.props, ParaProps::default());
    assert_eq!((p.runs[0].bold, p.runs[0].size), (true, None));
}

#[test]
fn create_in_a_new_document_saves_and_reopens() {
    let mut doc = Document::new_blank();
    doc.body = vec![para("題", true), para("本文", false)];
    let before = doc.clone();
    let mut e = Editor::new(doc);
    e.create_style(0, " 見出し <A> ").expect("create");
    check_created(e.document());
    assert_eq!(e.create_style(1, "見出し <a>"), Err(EditError::StyleName));
    assert_eq!(e.create_style(1, "  "), Err(EditError::StyleName));
    assert_eq!(e.create_style(1, "a\u{1}"), Err(EditError::StyleName));
    assert_eq!(e.create_style(9, "x"), Err(EditError::OutOfRange));

    // 1歩で戻り、やり直せる
    assert!(e.undo());
    assert_eq!(e.document(), &before);
    assert!(e.redo());

    let out = save_new(e.document()).expect("save");
    check_created(&load_docx_bytes(out).expect("reopen"));
}

#[test]
fn create_and_reflect_in_a_loaded_document() {
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let styles = format!(
        "<w:styles xmlns:w=\"{w}\"><w:style w:type=\"paragraph\" w:styleId=\"H\"><w:name w:val=\"h\"/><w:qFormat/><w:rPr><w:sz w:val=\"28\"/></w:rPr></w:style></w:styles>"
    );
    let p = |ppr: &str, rpr: &str, t: &str| {
        format!(
            "<w:p><w:pPr><w:pStyle w:val=\"H\"/>{ppr}</w:pPr><w:r>{rpr}<w:t>{t}</w:t></w:r></w:p>"
        )
    };
    let body = p(
        "<w:jc w:val=\"right\"/>",
        "<w:rPr><w:i/><w:sz w:val=\"40\"/></w:rPr>",
        "a",
    ) + &p("", "", "b");
    let bytes = common::mini_docx(
        &body,
        &[("word/styles.xml", &styles)],
        &format!("<Relationship Id=\"rId2\" Type=\"{r}/styles\" Target=\"styles.xml\"/>"),
        "",
    );
    let pkg = open_package_bytes(bytes, &Limits::default()).expect("pkg");
    let mut e = Editor::new(load_package(&pkg).expect("load"));
    let before = e.document().clone();

    e.update_style_from_paragraph(0).expect("reflect");
    let s = style(e.document(), "h").clone();
    assert_eq!(
        (s.italic, s.size, s.para.align),
        (Some(true), Some(40), Some(Align::Right))
    );
    assert!(e.undo());
    assert_eq!(e.document(), &before);
    assert!(e.redo());

    e.create_style(1, "mine").expect("create");
    let out = save_edited(&pkg, &e).expect("save");
    assert!(common::part_text(&out, "word/styles.xml").contains("<w:qFormat/>"));
    let d = load_docx_bytes(out).expect("reopen");
    let h = style(&d, "h");
    assert_eq!(
        (h.italic, h.size, h.para.align),
        (Some(true), Some(40), Some(Align::Right))
    );
    let p0 = paragraph(&d, 0);
    assert_eq!((p0.props.align, p0.runs[0].size), (None, None));
    let mine = style(&d, "mine");
    assert_eq!(mine.based_on.as_deref(), Some("H"));
    assert_eq!(paragraph(&d, 1).style_id.as_deref(), Some(mine.id.as_str()));
}
