//! WR-M4-2a: 変更履歴の記録・承諾・却下とその保存。
mod common;
use common::*;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::revisions::{RevisionView, list, view_text};
use ppew_wml::save::save_edited;

fn doc(text: &str) -> Document {
    let mut d = Document::new_blank();
    d.body = vec![Block::Paragraph(Paragraph {
        runs: vec![Run {
            text: text.into(),
            ..Default::default()
        }],
        ..Default::default()
    })];
    d
}

fn p(offset: usize) -> Pos {
    Pos { block: 0, offset }
}

fn para(e: &Editor) -> &Paragraph {
    let Block::Paragraph(p) = &e.document().body[0] else {
        panic!()
    };
    p
}

fn ins(e: &mut Editor, at: usize, t: &str) {
    e.apply(Edit::InsertText {
        pos: p(at),
        text: t.into(),
    })
    .unwrap();
}

fn del(e: &mut Editor, a: usize, b: usize) {
    e.apply(Edit::DeleteRange {
        from: p(a),
        to: p(b),
    })
    .unwrap();
}

#[test]
fn revisions_record_insert_delete_and_views() {
    let mut e = Editor::new(doc("hello world"));
    e.set_tracking("", "2025-01-01T00:00:00Z");
    ins(&mut e, 5, "XY");
    del(&mut e, 0, 2);
    let x = para(&e);
    assert_eq!(view_text(x, RevisionView::Final), "lloXY world");
    assert_eq!(view_text(x, RevisionView::Original), "hello world");
    let marks = list(e.document());
    assert_eq!(marks.len(), 2);
    assert!(marks.iter().all(|m| m.mark.author == "るりあ"));
    // 自分の挿入の中を消すと、削除の印にはならず文字ごと消える
    del(&mut e, 3, 5);
    assert_eq!(list(e.document()).len(), 1);
    assert_eq!(view_text(para(&e), RevisionView::Original), "hello world");
    // 1歩ずつ元に戻せる
    assert!(e.undo() && e.undo() && e.undo());
    assert!(!e.is_modified());
}

#[test]
fn revisions_adjacent_typing_extends_one_mark() {
    let mut e = Editor::new(doc("ab"));
    e.set_tracking("A", "d");
    ins(&mut e, 1, "x");
    ins(&mut e, 2, "y");
    let m = &para(&e).revisions;
    assert_eq!(
        (m.len(), m[0].start, m[0].end, m[0].text.as_str()),
        (1, 1, 3, "xy")
    );
}

#[test]
fn revisions_accept_and_reject() {
    let mut e = Editor::new(doc("hello world"));
    e.set_tracking("A", "d");
    ins(&mut e, 5, "XY");
    del(&mut e, 0, 2);
    let ids: Vec<i32> = list(e.document()).iter().map(|m| m.mark.id).collect();
    assert_eq!(ids.len(), 2);
    let mut r = e.clone();
    r.reject_all_revisions().unwrap();
    assert_eq!(view_text(para(&r), RevisionView::Final), "hello world");
    assert!(para(&r).revisions.is_empty());
    let mut a = e.clone();
    a.accept_all_revisions().unwrap();
    assert_eq!(view_text(para(&a), RevisionView::Final), "lloXY world");
    assert!(para(&a).revisions.is_empty());
    // 1件ずつ: 削除だけ却下
    let del_id = list(e.document())
        .iter()
        .find(|m| m.mark.kind == RevisionKind::Delete)
        .unwrap()
        .mark
        .id;
    e.reject_revision(del_id).unwrap();
    assert_eq!(view_text(para(&e), RevisionView::Final), "helloXY world");
    assert_eq!(list(e.document()).len(), 1);
    assert!(e.reject_revision(999).is_err());
    assert!(e.undo());
    assert_eq!(list(e.document()).len(), 2);
}

#[test]
fn revisions_format_change_and_reject() {
    let mut e = Editor::new(doc("abcdef"));
    e.set_tracking("A", "d");
    e.apply(Edit::SetRunFormat {
        from: p(1),
        to: p(3),
        bold: Some(true),
        italic: None,
    })
    .unwrap();
    let x = para(&e);
    assert_eq!(x.revisions.len(), 1);
    assert_eq!((x.revisions[0].start, x.revisions[0].end), (1, 3));
    assert!(x.runs.iter().any(|r| r.bold && r.text == "bc"));
    e.reject_all_revisions().unwrap();
    assert!(para(&e).runs.iter().all(|r| !r.bold));
}

#[test]
fn revisions_replace_is_recorded_as_delete_plus_insert() {
    use ppew_wml::find_replace::FindOptions;
    let mut e = Editor::new(doc("cat and cat"));
    e.set_tracking("A", "d");
    let n = e
        .replace_all("cat", "dog", &FindOptions::default())
        .unwrap();
    assert_eq!(n, 2);
    let x = para(&e);
    assert_eq!(view_text(x, RevisionView::Final), "dog and dog");
    assert_eq!(view_text(x, RevisionView::Original), "cat and cat");
    assert_eq!(x.revisions.len(), 4);
    assert!(e.undo());
    assert!(!e.is_modified());
}

#[test]
fn revisions_marks_follow_plain_edits_and_split() {
    let mut e = Editor::new(doc("hello world"));
    e.set_tracking("A", "d");
    ins(&mut e, 5, "XY");
    e.stop_tracking();
    ins(&mut e, 0, "__");
    assert_eq!(
        (para(&e).revisions[0].start, para(&e).revisions[0].end),
        (7, 9)
    );
    e.apply(Edit::SplitParagraph { pos: p(8) }).unwrap();
    let Block::Paragraph(r) = &e.document().body[1] else {
        panic!()
    };
    let Block::Paragraph(l) = &e.document().body[0] else {
        panic!()
    };
    assert_eq!((l.revisions[0].start, l.revisions[0].end), (7, 8));
    assert_eq!((r.revisions[0].start, r.revisions[0].end), (0, 1));
    assert_ne!(l.revisions[0].id, r.revisions[0].id);
}

fn text_at(e: &Editor, b: usize, v: RevisionView) -> String {
    let Block::Paragraph(p) = &e.document().body[b] else {
        panic!()
    };
    view_text(p, v)
}

#[test]
fn revisions_cross_paragraph_delete_is_recorded_per_paragraph() {
    let mut d = doc("one");
    d.body.push(d.body[0].clone());
    let mut e = Editor::new(d);
    e.set_tracking("A", "d");
    e.apply(Edit::DeleteRange {
        from: p(1),
        to: Pos {
            block: 1,
            offset: 2,
        },
    })
    .unwrap();
    // 段落はつながらず、各段落の範囲が取り消し線になる
    assert_eq!(e.document().body.len(), 2);
    assert_eq!(text_at(&e, 0, RevisionView::Final), "o");
    assert_eq!(text_at(&e, 1, RevisionView::Final), "e");
    assert_eq!(text_at(&e, 0, RevisionView::Original), "one");
    assert_eq!(text_at(&e, 1, RevisionView::Original), "one");
    assert!(e.undo());
    assert_eq!(text_at(&e, 0, RevisionView::Final), "one");
}

#[test]
fn revisions_paste_is_marked_as_inserted() {
    let mut e = Editor::new(doc("abcd"));
    e.set_tracking("A", "d");
    e.paste_text(p(2), "XY").unwrap();
    assert_eq!(text_at(&e, 0, RevisionView::Final), "abXYcd");
    assert_eq!(text_at(&e, 0, RevisionView::Original), "abcd");
    // 複数段落: 貼った文字だけが挿入、後ろの文字は元のまま
    e.paste_text(p(5), "1\n22\n3").unwrap();
    assert_eq!(e.document().body.len(), 3);
    assert_eq!(text_at(&e, 0, RevisionView::Original), "abc");
    assert_eq!(text_at(&e, 1, RevisionView::Original), "");
    assert_eq!(text_at(&e, 2, RevisionView::Original), "d");
    assert_eq!(text_at(&e, 2, RevisionView::Final), "3d");
    assert!(e.undo());
    assert_eq!(e.document().body.len(), 1);
}

fn saved(body: &str, f: impl FnOnce(&mut Editor)) -> Vec<u8> {
    let bytes = mini_docx(body, &[], "", "");
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    f(&mut e);
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    out
}

#[test]
fn revisions_save_roundtrip_insert_delete_format() {
    let out = saved("<w:p><w:r><w:t>hello world</w:t></w:r></w:p>", |e| {
        e.set_tracking("Bob", "2025-02-03T04:05:06Z");
        ins(e, 5, "XY");
        del(e, 0, 2);
        e.apply(Edit::SetRunFormat {
            from: p(8),
            to: p(10),
            bold: Some(true),
            italic: None,
        })
        .unwrap();
    });
    let back = load_docx_bytes(out).unwrap();
    let Block::Paragraph(x) = &back.body[0] else {
        panic!()
    };
    assert_eq!(view_text(x, RevisionView::Final), "lloXY world");
    assert_eq!(view_text(x, RevisionView::Original), "hello world");
    let kinds: Vec<_> = x
        .revisions
        .iter()
        .map(|m| (m.kind, m.author.as_str()))
        .collect();
    assert!(kinds.contains(&(RevisionKind::Insert, "Bob")));
    assert!(kinds.contains(&(RevisionKind::Delete, "Bob")));
    assert!(kinds.contains(&(RevisionKind::Format, "Bob")));
}

#[test]
fn revisions_save_refuses_loaded_marks_instead_of_dropping() {
    let bytes = mini_docx(
        "<w:p><w:r><w:t>a</w:t></w:r><w:ins w:id=\"1\" w:author=\"A\" w:date=\"d\"><w:r><w:t>b</w:t></w:r></w:ins></w:p>",
        &[],
        "",
        "",
    );
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.accept_all_revisions().unwrap();
    assert!(save_edited(&pkg, &e).is_err());
}
