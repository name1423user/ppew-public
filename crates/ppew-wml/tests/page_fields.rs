//! WR-M2-13（AC-011）: ページ番号・総ページ数のフィールドの挿入・元に戻す・保存・読み直し。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, EditError, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::save::save_edited;

const BODY: &str = "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>abcd</w:t></w:r></w:p>";

fn text(b: &Block) -> String {
    let Block::Paragraph(p) = b else { panic!() };
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

fn instrs(b: &Block) -> Vec<&str> {
    let Block::Paragraph(p) = b else { panic!() };
    p.fields.iter().map(|f| f.instr.as_str()).collect()
}

fn pos(offset: usize) -> Pos {
    Pos { block: 0, offset }
}

#[test]
fn page_field_body_and_footer_saved_and_reloaded() {
    let pkg = open_package_bytes(mini_docx(BODY, &[], "", ""), &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    let before = e.document().clone();
    e.insert_field(pos(2), PageField::Page).unwrap();
    let (kind, scope) = (HeaderFooterKind::Footer, HeaderFooterScope::Default);
    e.set_header_footer_text(0, kind.clone(), scope.clone(), " / ")
        .unwrap();
    for (at, f) in [(0, PageField::Page), (4, PageField::NumPages)] {
        e.insert_header_footer_field(0, kind.clone(), scope.clone(), at, f)
            .unwrap();
    }
    assert_eq!(
        e.insert_header_footer_field(0, kind, scope, 9, PageField::Page),
        Err(EditError::OutOfRange)
    );
    assert_eq!(text(&e.document().body[0]), "ab1cd");

    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    let back = load_docx_bytes(out).unwrap();
    assert_eq!(text(&back.body[0]), "ab1cd");
    assert_eq!(instrs(&back.body[0]), ["PAGE"]);
    let Block::Paragraph(p) = &back.body[0] else {
        panic!()
    };
    assert!(p.runs.iter().all(|r| r.bold));
    let footer = &back.headers_footers[0].blocks[0];
    assert_eq!(text(footer), "1 / 1");
    assert_eq!(instrs(footer), ["PAGE", "NUMPAGES"]);

    for _ in 0..4 {
        assert!(e.undo());
    }
    assert_eq!(e.document().body, before.body);
    assert_eq!(e.document().headers_footers, before.headers_footers);
    assert_eq!(e.document().sections, before.sections);
}

#[test]
fn page_field_is_not_typed_into_or_split() {
    let mut e = Editor::new(Document::new_blank());
    e.insert_field(pos(0), PageField::Page).unwrap();
    for (offset, t) in [(1, "後"), (0, "前")] {
        let text = t.into();
        e.apply(Edit::InsertText {
            pos: pos(offset),
            text,
        })
        .unwrap();
    }
    let Block::Paragraph(p) = &e.document().body[0] else {
        panic!()
    };
    let runs: Vec<_> = p
        .runs
        .iter()
        .map(|r| (r.text.as_str(), r.new_field.is_some()))
        .collect();
    assert_eq!(runs, [("前", false), ("1", true), ("後", false)]);
}

#[test]
fn page_field_tracked_insert_with_format_change_stays_wellformed() {
    let pkg = open_package_bytes(mini_docx(BODY, &[], "", ""), &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.set_tracking("t", "2026-01-01T00:00:00Z");
    e.insert_field(pos(4), PageField::Page).unwrap();
    e.apply(Edit::SetRunFormat {
        from: pos(4),
        to: pos(5),
        bold: Some(false),
        italic: Some(true),
    })
    .unwrap();
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    assert_eq!(instrs(&load_docx_bytes(out).unwrap().body[0]), ["PAGE"]);
}

/// WR-M3-13: 脚注の参照を別の段落へ動かして保存すると、元のランの書式ごと移る。
#[test]
fn footnote_moves_to_another_paragraph_and_saves() {
    const NOTE: &str = "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/><w:i/></w:rPr><w:footnoteReference w:id=\"1\"/></w:r>";
    let body =
        format!("<w:p><w:r><w:t>ab</w:t></w:r>{NOTE}</w:p><w:p><w:r><w:t>cd</w:t></w:r></w:p>");
    let pkg = open_package_bytes(mini_docx(&body, &[], "", ""), &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    let before = e.document().body.clone();
    e.move_note_ref(
        1,
        false,
        Pos {
            block: 1,
            offset: 1,
        },
    )
    .unwrap();
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    let back = load_docx_bytes(out).unwrap();
    assert_eq!(
        (text(&back.body[0]).as_str(), text(&back.body[1]).as_str()),
        ("ab", "cd")
    );
    let at = |b: &Block| {
        let Block::Paragraph(p) = b else { panic!() };
        let i = p.runs.iter().position(|r| r.note_ref.is_some());
        i.map(|i| (i, p.runs[i].italic, p.runs[i].vert_align))
    };
    assert_eq!(at(&back.body[0]), None);
    assert_eq!(
        at(&back.body[1]),
        Some((1, true, Some(VertAlign::Superscript)))
    );
    assert!(e.undo());
    assert_eq!(e.document().body, before);
}

#[test]
fn header_text_edits_keep_fields_formatting_and_other_blocks() {
    let page = |instr: &str| {
        format!(
            "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> {instr} </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>3</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"
        )
    };
    let ftr = format!(
        "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">- </w:t></w:r>{}<w:r><w:t xml:space=\"preserve\"> / </w:t></w:r><w:fldSimple w:instr=\" NUMPAGES \"><w:r><w:t>9</w:t></w:r></w:fldSimple></w:p><w:p><w:r><w:t>社内</w:t></w:r></w:p>",
        page("PAGE")
    );
    let part = format!(
        "<w:ftr xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">{ftr}</w:ftr>"
    );
    let body = "<w:p><w:pPr><w:sectPr><w:footerReference w:type=\"default\" r:id=\"rId7\"/></w:sectPr></w:pPr></w:p><w:p/>";
    let bytes = mini_docx(
        body,
        &[("word/footer1.xml", &part)],
        "<Relationship Id=\"rId7\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer1.xml\"/>",
        "<Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>",
    );
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let e0 = Editor::new(load_package(&pkg).unwrap());
    let (kind, scope) = (HeaderFooterKind::Footer, HeaderFooterScope::Default);
    assert_eq!(
        e0.header_footer_line(0, &kind, &scope),
        "- {ページ} / {総ページ}{改行}社内"
    );
    for (to, instrs_after) in [
        // 前後と間の文字を直す
        (
            "頁 {ページ} of {総ページ}{改行}社外秘",
            vec!["PAGE", "NUMPAGES"],
        ),
        // フィールドの前後ぎりぎりに足す・末尾に番号を足す
        (
            "- a{ページ}b / {総ページ}c{改行}社内{ページ}",
            vec!["PAGE", "NUMPAGES"],
        ),
        // 番号を1つ消す
        ("- {ページ}{改行}社内", vec!["PAGE"]),
        ("{総ページ}{改行}", vec!["NUMPAGES"]),
    ] {
        let mut e = Editor::new(load_package(&pkg).unwrap());
        e.set_header_footer_text(0, kind.clone(), scope.clone(), to)
            .unwrap();
        assert_eq!(e.header_footer_line(0, &kind, &scope), to, "編集直後");
        let out = save_edited(&pkg, &e).unwrap_or_else(|err| panic!("{to}: {err:?}"));
        assert_wellformed_docx(&out);
        let back = Editor::new(load_docx_bytes(out).unwrap());
        assert_eq!(back.header_footer_line(0, &kind, &scope), to, "読み直し");
        let first = &back.document().headers_footers[0].blocks[0];
        let got: Vec<_> = instrs(first)
            .into_iter()
            .map(|i| i.split_whitespace().next().unwrap().to_string())
            .collect();
        assert_eq!(got, instrs_after, "{to}");
    }
    let mut e = Editor::new(load_package(&pkg).unwrap());
    assert!(
        e.set_header_footer_text(0, kind, scope, "1行だけ").is_err(),
        "段落の数は変えられない"
    );
}
