//! WR-M5-4d-1: 書き直すランの知らない子・段落のブックマークを黙って消さない。XML に書けない文字は除く。
mod common;
use common::*;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::save::{save_edited, save_new};

fn p(offset: usize) -> Pos {
    Pos { block: 0, offset }
}

fn edit(body: &str, ed: Edit) -> Result<String, String> {
    let pkg = open_package_bytes(mini_docx(body, &[], "", ""), &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.apply(ed).unwrap();
    let out = save_edited(&pkg, &e).map_err(|e| e.to_string())?;
    assert_wellformed_docx(&out);
    Ok(part_text(&out, "word/document.xml"))
}

fn insert() -> Edit {
    Edit::InsertText {
        pos: p(1),
        text: "Z".into(),
    }
}

#[test]
fn run_children_that_cannot_be_rewritten_refuse_the_save() {
    for child in [
        "<w:sym w:font=\"Wingdings\" w:char=\"F04A\"/>",
        "<w:noBreakHyphen/>",
        "<w:softHyphen/>",
        "<w:br w:type=\"column\"/>",
        "<w:drawing/>",
        "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"/>",
    ] {
        let body = format!("<w:p><w:r><w:t>ab</w:t>{child}</w:r></w:p>");
        assert!(edit(&body, insert()).is_err(), "{child}");
        // ランの増える経路（一部だけ太字）も同じ
        let bold = Edit::SetRunStyle {
            from: p(0),
            to: p(1),
            font: None,
            size: Some(Some(30)),
            color: None,
        };
        assert!(edit(&body, bold).is_err(), "{child}");
    }
    let ok = "<w:p><w:r><w:lastRenderedPageBreak/><w:t>ab</w:t><w:br w:type=\"textWrapping\"/></w:r></w:p>";
    assert!(edit(ok, insert()).unwrap().contains("aZb"));
}

#[test]
fn run_count_change_keeps_bookmarks_and_refuses_unknown_paragraph_children() {
    let bold = || Edit::SetRunStyle {
        from: p(0),
        to: p(1),
        font: None,
        size: Some(Some(30)),
        color: None,
    };
    let body = "<w:p><w:bookmarkStart w:id=\"1\" w:name=\"here\"/><w:proofErr w:type=\"spellStart\"/><w:r><w:t>ab</w:t></w:r><w:bookmarkEnd w:id=\"1\"/></w:p>";
    let x = edit(body, bold()).unwrap();
    let (s, r, e) = (
        x.find("w:bookmarkStart").unwrap(),
        x.find("<w:r>").unwrap(),
        x.find("w:bookmarkEnd").unwrap(),
    );
    assert!(s < r && r < e, "{x}");
    let body = "<w:p><w:permStart w:id=\"1\"/><w:r><w:t>ab</w:t></w:r></w:p>";
    assert!(edit(body, bold()).is_err());
}

#[test]
fn control_characters_do_not_reach_the_xml() {
    let mut d = Document::new_blank();
    d.body = vec![Block::Paragraph(Paragraph {
        runs: vec![Run {
            text: "a\u{1}b\u{b}c\u{fffe}d".into(),
            ..Default::default()
        }],
        ..Default::default()
    })];
    let out = save_new(&d).unwrap();
    assert!(part_text(&out, "word/document.xml").contains(">abcd<"));
    assert!(load_docx_bytes(out).is_ok());
}

/// 段落をまたぐ削除で段落をつなぐ（WR-M5-4d-8）。
fn join(from: usize, to: usize) -> Edit {
    Edit::DeleteRange {
        from: p(from),
        to: Pos {
            block: 1,
            offset: to,
        },
    }
}

#[test]
fn joining_paragraphs_checks_the_second_paragraph() {
    for second in [
        "<w:r><w:sym w:font=\"Wingdings\" w:char=\"F04A\"/><w:t>cd</w:t></w:r>",
        "<w:r><w:t>cd</w:t></w:r><w:r><w:drawing/></w:r>",
        "<w:permStart w:id=\"1\"/><w:r><w:t>cd</w:t></w:r>",
    ] {
        let body = format!("<w:p><w:r><w:t>ab</w:t></w:r></w:p><w:p>{second}</w:p>");
        assert!(edit(&body, join(2, 0)).is_err(), "{second}");
    }
    // テキストの無い段落をつないでも、ブックマークは消さない
    let body = "<w:p><w:r><w:t>ab</w:t></w:r></w:p><w:p><w:bookmarkStart w:id=\"1\" w:name=\"here\"/><w:bookmarkEnd w:id=\"1\"/></w:p>";
    let x = edit(body, join(2, 0)).unwrap();
    assert!(
        x.contains("w:name=\"here\"") && x.contains("w:bookmarkEnd"),
        "{x}"
    );
    let body = "<w:p><w:r><w:t>ab</w:t></w:r></w:p><w:p><w:bookmarkStart w:id=\"1\" w:name=\"here\"/><w:r><w:t>cd</w:t></w:r><w:bookmarkEnd w:id=\"1\"/></w:p>";
    let x = edit(body, join(2, 0)).unwrap();
    assert_eq!(x.matches("w:bookmarkStart").count(), 1, "{x}");
    assert_eq!(x.matches("<w:p>").count(), 1, "{x}");
}

#[test]
fn joined_runs_keep_their_own_formatting() {
    let body = "<w:p><w:r><w:rPr><w:u w:val=\"single\"/></w:rPr><w:t>ab</w:t></w:r><w:r><w:t>x</w:t></w:r></w:p><w:p><w:r><w:t>q</w:t></w:r><w:r><w:rPr><w:strike/></w:rPr><w:t>cd</w:t></w:r></w:p>";
    // 1つ目の2番目のランを消して、2つ目の2番目のランをつなぐ（ランの数は元と同じ）
    let x = edit(body, join(2, 1)).unwrap();
    assert!(
        x.contains("<w:r><w:rPr><w:strike/></w:rPr><w:t>cd</w:t></w:r>"),
        "{x}"
    );
    assert_eq!(x.matches("<w:u ").count(), 1, "{x}");
}

#[test]
fn split_then_join_keeps_formatting_and_bookmarks_once() {
    let body = "<w:p><w:bookmarkStart w:id=\"1\" w:name=\"here\"/><w:r><w:rPr><w:u w:val=\"single\"/></w:rPr><w:t>ab</w:t></w:r><w:bookmarkEnd w:id=\"1\"/></w:p>";
    let pkg = open_package_bytes(mini_docx(body, &[], "", ""), &Limits::default()).unwrap();
    for steps in [
        vec![Edit::SplitParagraph { pos: p(1) }],
        vec![Edit::SplitParagraph { pos: p(1) }, join(1, 0)],
    ] {
        let mut e = Editor::new(load_package(&pkg).unwrap());
        for s in steps {
            e.apply(s).unwrap();
        }
        let x = part_text(&save_edited(&pkg, &e).unwrap(), "word/document.xml");
        assert_eq!(x.matches("<w:u ").count(), 2, "{x}");
        assert_eq!(x.matches("w:bookmarkStart").count(), 1, "{x}");
    }
}

#[test]
fn removing_an_empty_line_after_a_link_still_saves() {
    let body =
        "<w:p><w:hyperlink w:anchor=\"a\"><w:r><w:t>ab</w:t></w:r></w:hyperlink></w:p><w:p/>";
    assert!(edit(body, join(2, 0)).unwrap().contains("<w:hyperlink"));
}
