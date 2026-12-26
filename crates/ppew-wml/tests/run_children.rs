//! WR-M5-4d-1: 書き直すランの知らない子・段落のブックマークを黙って消さない。XML に書けない文字は除く。
#![allow(clippy::disallowed_methods)]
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
fn run_count_change_keeps_bookmarks_and_unknown_paragraph_children() {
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
    let x = edit(body, bold()).unwrap();
    assert!(x.contains("<w:p><w:permStart w:id=\"1\"/><w:r>"), "{x}");
}

#[test]
fn control_characters_do_not_reach_the_xml() {
    let mut d = Document::new_blank();
    d.body = vec![Block::Paragraph(Paragraph {
        runs: vec![Run {
            text: "a\u{1}b\u{b}c\u{fffe}d".into(),
            ..Default::default()
        }]
        .into(),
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
    let two = |second: &str| format!("<w:p><w:r><w:t>ab</w:t></w:r></w:p><w:p>{second}</w:p>");
    let sym = "<w:r><w:sym w:font=\"Wingdings\" w:char=\"F04A\"/><w:t>cd</w:t></w:r>";
    let drawing = "<w:r><w:t>cd</w:t></w:r><w:r><w:drawing/></w:r>";
    // ランが丸ごと移るなら、中の記号・図も元の XML のまま残る
    for second in [sym, drawing] {
        let x = edit(&two(second), join(2, 0)).unwrap();
        assert!(x.contains(&format!("{second}</w:p>")), "{x}");
    }
    // ランの途中からなら、記号の行き先が無いので断る
    assert!(edit(&two(sym), join(2, 1)).is_err());
    let perm = "<w:permStart w:id=\"1\"/><w:r><w:t>cd</w:t></w:r>";
    let x = edit(&two(perm), join(2, 0)).unwrap();
    assert!(x.contains("<w:permStart w:id=\"1\"/><w:r><w:t>cd"), "{x}");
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

const SECT: &str = "<w:sectPr><w:pgSz w:w=\"100\" w:h=\"200\"/></w:sectPr>";

#[test]
fn joining_keeps_the_section_break_of_the_second_paragraph() {
    let last = "<w:sectPr/>";
    for (a, b, from) in [
        (
            "<w:p><w:r><w:t>ab</w:t></w:r></w:p>",
            "<w:r><w:t>cd</w:t></w:r>",
            2,
        ),
        (
            "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:t>ab</w:t></w:r></w:p>",
            "",
            2,
        ),
    ] {
        let body = format!("{a}<w:p><w:pPr>{SECT}</w:pPr>{b}</w:p>{last}");
        let x = edit(&body, join(from, 0)).unwrap();
        assert!(x.contains(&format!("{SECT}</w:pPr>")), "{x}");
        assert_eq!(x.matches("<w:p>").count(), 1, "{x}");
    }
    // つないだ後に同じ段落の文字を消しても、節の区切りは残る
    let body = format!("<w:p><w:r><w:t>ab</w:t></w:r></w:p><w:p><w:pPr>{SECT}</w:pPr></w:p>{last}");
    let pkg = open_package_bytes(mini_docx(&body, &[], "", ""), &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.apply(join(2, 0)).unwrap();
    e.apply(Edit::DeleteRange {
        from: p(1),
        to: p(2),
    })
    .unwrap();
    let x = part_text(&save_edited(&pkg, &e).unwrap(), "word/document.xml");
    assert!(x.contains(SECT), "{x}");
    // 区切りのある段落どうしをつなぐと、Word と同じく後ろの区切りだけが残る
    let other = "<w:sectPr><w:pgSz w:w=\"300\" w:h=\"400\"/></w:sectPr>";
    let body = format!(
        "<w:p><w:pPr>{other}</w:pPr><w:r><w:t>ab</w:t></w:r></w:p><w:p><w:pPr>{SECT}</w:pPr></w:p>{last}"
    );
    let x = edit(&body, join(2, 0)).unwrap();
    assert!(x.contains(SECT) && !x.contains(other), "{x}");
    // 区切りを持つ段落を、区切りの無い段落につなぐと区切りは消える
    let body = format!(
        "<w:p><w:pPr>{SECT}</w:pPr><w:r><w:t>ab</w:t></w:r></w:p><w:p><w:r><w:t>cd</w:t></w:r></w:p>{last}"
    );
    let x = edit(&body, join(2, 0)).unwrap();
    assert!(!x.contains(SECT), "{x}");
}

#[test]
fn joining_keeps_the_images_of_the_second_paragraph() {
    let img = "<w:r><w:drawing><wp:inline xmlns:wp=\"wp\"><wp:extent cx=\"1\" cy=\"1\"/></wp:inline></w:drawing></w:r>";
    let body =
        format!("<w:p><w:r><w:t>ab</w:t></w:r></w:p><w:p><w:r><w:t>cd</w:t></w:r>{img}</w:p>");
    let pkg = open_package_bytes(mini_docx(&body, &[], "", ""), &Limits::default()).unwrap();
    for (to, want) in [(0, 1), (2, 1)] {
        let mut e = Editor::new(load_package(&pkg).unwrap());
        e.apply(join(2, to)).unwrap();
        let Block::Paragraph(q) = &e.document().body[0] else {
            panic!()
        };
        assert_eq!(q.images.len(), want);
    }
}

#[test]
fn multi_paragraph_paste_keeps_the_formatting_of_the_tail() {
    let body = "<w:p><w:r><w:rPr><w:u w:val=\"single\"/></w:rPr><w:t>abcd</w:t></w:r></w:p>";
    let pkg = open_package_bytes(mini_docx(body, &[], "", ""), &Limits::default()).unwrap();
    for track in [false, true] {
        let mut e = Editor::new(load_package(&pkg).unwrap());
        if track {
            e.set_tracking("a", "2026-01-01T00:00:00Z");
        }
        e.paste_text(p(2), "X\nY").unwrap();
        let x = part_text(&save_edited(&pkg, &e).unwrap(), "word/document.xml");
        let tail = &x[x.rfind("<w:p>").unwrap()..];
        assert!(tail.contains("<w:u ") && tail.contains(">cd<"), "{x}");
    }
}

#[test]
fn text_typed_after_joining_empty_paragraphs_is_saved() {
    let pkg =
        open_package_bytes(mini_docx("<w:p/><w:p/>", &[], "", ""), &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.apply(join(0, 0)).unwrap();
    e.apply(insert_at(0)).unwrap();
    let x = part_text(&save_edited(&pkg, &e).unwrap(), "word/document.xml");
    assert!(x.contains(">Z<"), "{x}");
}

fn insert_at(offset: usize) -> Edit {
    Edit::InsertText {
        pos: p(offset),
        text: "Z".into(),
    }
}

/// 段落ごとの挿入画像の数。
fn new_images(e: &Editor) -> Vec<usize> {
    let count = |b: &Block| match b {
        Block::Paragraph(q) => q.runs.iter().filter(|r| r.new_image.is_some()).count(),
        _ => 0,
    };
    e.document().body.iter().map(count).collect()
}

fn image_at_end() -> Editor {
    let mut d = Document::new_blank();
    let para = |t: &str| {
        Block::Paragraph(Paragraph {
            runs: vec![Run {
                text: t.into(),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        })
    };
    d.body = vec![para("ab"), para("cd")];
    let mut e = Editor::new(d);
    e.insert_image(p(2), "png", vec![1], 1, 1).unwrap();
    e
}

fn at(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

#[test]
fn trailing_inserted_image_survives_split_delete_and_paste() {
    for (offset, want) in [(1, [0, 1, 0]), (2, [1, 0, 0])] {
        let mut e = image_at_end();
        e.apply(Edit::SplitParagraph { pos: p(offset) }).unwrap();
        assert_eq!(new_images(&e), want, "split {offset}");
    }
    for (from, to, len) in [
        (at(0, 0), at(0, 1), 2),
        (at(0, 1), at(0, 2), 2),
        (at(0, 2), at(1, 0), 1),
        (at(0, 2), at(0, 2), 2),
    ] {
        for track in [false, true] {
            let mut e = image_at_end();
            if track {
                e.set_tracking("a", "2026-01-01T00:00:00Z");
            }
            e.apply(Edit::DeleteRange { from, to }).unwrap();
            assert_eq!(new_images(&e).iter().sum::<usize>(), 1, "{from:?} {to:?}");
            if !track {
                assert_eq!(new_images(&e).len(), len);
            }
        }
    }
    for (offset, text, want) in [
        (2, "X", vec![1, 0]),
        (2, "X\nY", vec![1, 0, 0]),
        (1, "X\nY", vec![0, 1, 0]),
    ] {
        for track in [false, true] {
            let mut e = image_at_end();
            if track {
                e.set_tracking("a", "2026-01-01T00:00:00Z");
            }
            e.paste_text(p(offset), text).unwrap();
            assert_eq!(new_images(&e), want, "{offset} {text:?} {track}");
        }
    }
    // 段落をまたぐ切り取りは、消える画像を断片に持つ
    let mut e = image_at_end();
    let clip = e.cut(at(0, 1), at(1, 1)).unwrap();
    assert_eq!(new_images(&e), [0]);
    e.paste(p(1), &clip).unwrap();
    assert_eq!(new_images(&e), [1, 0]);
}

#[test]
fn split_and_paste_give_the_section_break_to_the_last_paragraph() {
    let body = format!(
        "<w:p><w:pPr>{SECT}</w:pPr><w:r><w:t>abcd</w:t></w:r></w:p><w:p><w:r><w:t>e</w:t></w:r></w:p>"
    );
    let pkg = open_package_bytes(mini_docx(&body, &[], "", ""), &Limits::default()).unwrap();
    let check = |e: &Editor, what: &str| {
        let out = save_edited(&pkg, e).unwrap();
        assert_wellformed_docx(&out);
        let x = part_text(&out, "word/document.xml");
        let paras: Vec<&str> = x.split("</w:p>").collect();
        assert!(!paras[0].contains(SECT), "{what}: {x}");
        assert!(paras[1].contains(SECT), "{what}: {x}");
        assert_eq!(x.matches(SECT).count(), 1, "{what}: {x}");
        for t in ["ab", "cd", "e"] {
            assert!(
                t == "e" || what.starts_with("split ") || x.contains(t),
                "{what}: {x}"
            );
        }
    };
    for offset in [0, 2, 4] {
        let mut e = Editor::new(load_package(&pkg).unwrap());
        e.apply(Edit::SplitParagraph { pos: p(offset) }).unwrap();
        check(&e, &format!("split {offset}"));
    }
    for track in [false, true] {
        let mut e = Editor::new(load_package(&pkg).unwrap());
        if track {
            e.set_tracking("a", "2026-01-01T00:00:00Z");
        }
        e.paste_text(p(2), "X\nY").unwrap();
        check(&e, "paste");
    }
}

#[test]
fn split_and_paste_do_not_duplicate_loaded_images() {
    let img = "<w:r><w:drawing><wp:inline xmlns:wp=\"wp\"><wp:extent cx=\"1\" cy=\"1\"/></wp:inline></w:drawing></w:r>";
    let body = format!("<w:p><w:r><w:t>ab</w:t></w:r>{img}<w:r><w:t>cd</w:t></w:r></w:p>");
    let pkg = open_package_bytes(mini_docx(&body, &[], "", ""), &Limits::default()).unwrap();
    let images = |e: &Editor| -> Vec<usize> {
        let count = |b: &Block| match b {
            Block::Paragraph(q) => Some(q.images.len()),
            _ => None,
        };
        e.document().body.iter().filter_map(count).collect()
    };
    for (offset, want) in [(1, [0, 1]), (2, [0, 1]), (3, [1, 0]), (4, [1, 0])] {
        let mut e = Editor::new(load_package(&pkg).unwrap());
        e.apply(Edit::SplitParagraph { pos: p(offset) }).unwrap();
        assert_eq!(images(&e), want, "split {offset}");
        let mut e = Editor::new(load_package(&pkg).unwrap());
        e.paste_text(p(offset), "X\nY").unwrap();
        assert_eq!(images(&e), want, "paste {offset}");
    }
    let mut e = Editor::new(load_package(&pkg).unwrap());
    let clip = e.copy(p(0), p(4)).unwrap();
    e.paste(p(4), &clip).unwrap();
    assert_eq!(images(&e), [1]);
    assert!(clip.paras[0].images.is_empty());
}

#[test]
fn typing_before_a_loaded_footnote_reference_does_not_copy_it() {
    let body = "<w:p><w:r><w:footnoteReference w:id=\"1\"/></w:r><w:r><w:t>ab</w:t></w:r></w:p>";
    let pkg = open_package_bytes(mini_docx(body, &[], "", ""), &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.apply(Edit::InsertText {
        pos: p(0),
        text: "XY".into(),
    })
    .unwrap();
    e.apply(Edit::SplitParagraph { pos: p(1) }).unwrap();
    let x = part_text(&save_edited(&pkg, &e).unwrap(), "word/document.xml");
    assert_eq!(x.matches("w:footnoteReference").count(), 1, "{x}");
}
