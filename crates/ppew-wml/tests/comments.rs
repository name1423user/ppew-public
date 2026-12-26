//! WR-M4-3a（保存）: コメントの追加・返信・解決・削除を .docx に書く。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::comments::{anchor_text, threads};
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Editor, Pos};
use ppew_wml::save::save_edited;

fn p(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

fn open(bytes: Vec<u8>) -> (ppew_core::package::Package, Editor) {
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let e = Editor::new(load_package(&pkg).unwrap());
    (pkg, e)
}

const BODY: &str = "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>hello world</w:t></w:r></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p>";

#[test]
fn comments_add_reply_resolve_saved_and_reopened() {
    let (pkg, mut e) = open(mini_docx(BODY, &[], "", ""));
    let a = e
        .add_comment(p(0, 2), p(0, 5), "Ann", "2025-01-01T00:00:00Z", "check")
        .unwrap();
    let r = e
        .reply_comment(a, "Bob", "2025-01-02T00:00:00Z", "ok")
        .unwrap();
    e.set_comment_resolved(a, true).unwrap();
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    let back = load_docx_bytes(out.clone()).unwrap();
    let t = threads(&back);
    assert_eq!((t.len(), t[0].1.len()), (1, 1));
    assert_eq!(t[0].0.author, "Ann");
    assert_eq!(t[0].0.text(), "check");
    assert_eq!(t[0].1[0].text(), "ok");
    assert!(t[0].0.resolved && t[0].1[0].resolved);
    assert_eq!(anchor_text(&back, t[0].0.id).unwrap(), "llo");
    // 太字は切った両側に引き継がれる
    let x = part_text(&out, "word/document.xml");
    assert_eq!(x.matches("<w:b/>").count(), 3);
    assert!(part_text(&out, "[Content_Types].xml").contains("commentsExtended+xml"));
    let _ = r;
}

#[test]
fn comments_multi_paragraph_range_and_boundaries() {
    let (pkg, mut e) = open(mini_docx(BODY, &[], "", ""));
    e.add_comment(p(0, 0), p(1, 6), "A", "d", "all").unwrap();
    e.add_comment(p(1, 3), p(1, 3), "A", "d", "point").unwrap();
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    let back = load_docx_bytes(out).unwrap();
    assert_eq!(back.comments.len(), 2);
    assert_eq!(
        anchor_text(&back, back.comments[0].id).unwrap(),
        "hello world\nsecond"
    );
}

#[test]
fn comments_delete_loaded_comment_removes_marks() {
    let bytes = std::fs::read(format!(
        "{}/../../tests/fixtures/writer_poc.docx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let (pkg, mut e) = open(bytes);
    let id = e.document().comments[0].id;
    e.delete_comment(id).unwrap();
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    let x = part_text(&out, "word/document.xml");
    assert!(!x.contains("commentRange") && !x.contains("commentReference"));
    assert!(load_docx_bytes(out).unwrap().comments.is_empty());
}

#[test]
fn comments_reply_to_loaded_comment_with_para_id() {
    let comments = "<w:comments xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\"><w:comment w:id=\"0\" w:author=\"A\" w:date=\"d\" w:initials=\"A\"><w:p w14:paraId=\"0000AAAA\"><w:r><w:t>q</w:t></w:r></w:p></w:comment></w:comments>";
    let body = "<w:p><w:commentRangeStart w:id=\"0\"/><w:r><w:t>hello</w:t></w:r><w:commentRangeEnd w:id=\"0\"/><w:r><w:commentReference w:id=\"0\"/></w:r></w:p>";
    let (pkg, mut e) = open(mini_docx(
        body,
        &[("word/comments.xml", comments)],
        "<Relationship Id=\"rId9\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"comments.xml\"/>",
        "<Override PartName=\"/word/comments.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml\"/>",
    ));
    let root = e.document().comments[0].id;
    e.reply_comment(root, "B", "d", "answer").unwrap();
    e.set_comment_resolved(root, true).unwrap();
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    let back = load_docx_bytes(out).unwrap();
    let t = threads(&back);
    assert_eq!((t.len(), t[0].1.len()), (1, 1));
    assert!(t[0].0.resolved);
}

#[test]
fn comment_inside_a_run_with_a_tab_splits_around_it() {
    let (pkg, mut e) = open(mini_docx(
        "<w:p><w:r><w:t>ab</w:t><w:tab/><w:t>cd</w:t></w:r></w:p>",
        &[],
        "",
        "",
    ));
    e.add_comment(p(0, 1), p(0, 3), "A", "d", "x").unwrap();
    let out = save_edited(&pkg, &e).unwrap();
    let x = part_text(&out, "word/document.xml");
    let t = |s: &str| format!("<w:t xml:space=\"preserve\">{s}</w:t>");
    let want = format!(
        "<w:r>{}</w:r><w:commentRangeStart w:id=\"0\"/><w:r>{}<w:tab/></w:r><w:commentRangeEnd",
        t("a"),
        t("b")
    );
    assert!(x.contains(&want), "{x}");
    assert!(x.contains("<w:r><w:t>cd</w:t></w:r></w:p>"), "{x}");
    assert_eq!(
        load_docx_bytes(out).unwrap().comments[0].range,
        Some((p(0, 1), p(0, 3)))
    );
}

/// コメントを付けた後に本文を変えても、範囲は文字に付いて動き、保存できて、元に戻せる。
#[test]
fn comment_ranges_follow_the_text() {
    use ppew_wml::edit::Edit;
    let (pkg, mut e) = open(mini_docx(BODY, &[], "", ""));
    let id = e.add_comment(p(0, 6), p(0, 11), "A", "d", "w").unwrap();
    let range = |e: &Editor| e.document().comments[0].range.unwrap();
    let at = |e: &Editor| anchor_text(e.document(), id).unwrap();
    let insert = |pos, t: &str| Edit::InsertText {
        pos,
        text: t.into(),
    };
    e.apply(insert(p(0, 0), ">> ")).unwrap();
    assert_eq!(at(&e), "world");
    e.apply(insert(p(0, 9), "new ")).unwrap();
    e.apply(insert(p(0, 18), "!")).unwrap();
    assert_eq!(at(&e), "world");
    e.apply(Edit::SplitParagraph { pos: p(0, 6) }).unwrap();
    assert_eq!((range(&e).0.block, at(&e).as_str()), (1, "world"));
    e.apply(Edit::DeleteRange {
        from: p(1, 9),
        to: p(2, 6),
    })
    .unwrap();
    assert_eq!(at(&e), "wo");
    save_edited(&pkg, &e).unwrap();
    for _ in 0..5 {
        assert!(e.undo());
    }
    assert_eq!(range(&e), (p(0, 6), p(0, 11)));
    for _ in 0..5 {
        assert!(e.redo());
    }
    assert_eq!(at(&e), "wo");
    // 全部消しても保存できる（変更履歴の記録中も）
    e.set_tracking("A", "2026-01-01T00:00:00Z");
    e.apply(Edit::DeleteRange {
        from: p(0, 0),
        to: p(1, 9),
    })
    .unwrap();
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    assert_eq!(load_docx_bytes(out).unwrap().comments.len(), 1);
}

/// コメントの段落が無くなって表が同じ位置に来ても、近くの段落に印を置いて保存できる。
#[test]
fn comment_that_lands_on_a_table_is_still_saved() {
    use ppew_wml::edit::Edit;
    let body = "<w:p><w:r><w:t>first</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p><w:r><w:t>last</w:t></w:r></w:p>";
    let (pkg, mut e) = open(mini_docx(body, &[], "", ""));
    e.add_comment(p(0, 0), p(0, 5), "A", "d", "c").unwrap();
    e.apply(Edit::Replace {
        at: 0,
        remove: 1,
        with: vec![],
    })
    .unwrap();
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    assert_eq!(load_docx_bytes(out).unwrap().comments.len(), 1);
}
