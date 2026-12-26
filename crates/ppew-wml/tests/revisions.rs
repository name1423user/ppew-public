//! WR-M4-2a: 変更履歴の記録・承諾・却下とその保存。
#![allow(clippy::disallowed_methods)]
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
        }]
        .into(),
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
fn revisions_save_loaded_marks_mixed_with_edits() {
    let bytes = mini_docx(
        "<w:p><w:r><w:t>a</w:t></w:r><w:ins w:id=\"1\" w:author=\"A\" w:date=\"d\"><w:r><w:t>b</w:t></w:r></w:ins></w:p>",
        &[],
        "",
        "",
    );
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.accept_all_revisions().unwrap();
    ins(&mut e, 0, "z");
    let out = save_edited(&pkg, &e).unwrap();
    let x = document_xml(out.clone());
    assert!(!x.contains("<w:ins "), "{x}");
    assert_eq!(view_text(&first_para(out), RevisionView::Final), "zab");
}

/// 読み込んだ印（挿入・削除・文字の書式・段落の揃え）と、隣の触っていない要素。
const LOADED: &str = "<w:p><w:pPr><w:jc w:val=\"center\"/><w:pPrChange w:id=\"4\" w:author=\"A\" w:date=\"d\"><w:pPr><w:jc w:val=\"right\"/></w:pPr></w:pPrChange></w:pPr><w:bookmarkStart w:id=\"9\" w:name=\"k\"/><w:r><w:t>a</w:t></w:r><w:ins w:id=\"1\" w:author=\"A\" w:date=\"d\"><w:r><w:t>b</w:t></w:r></w:ins><w:del w:id=\"2\" w:author=\"A\" w:date=\"d\"><w:r><w:delText>c</w:delText></w:r></w:del><w:r><w:rPr><w:b/><w:highlight w:val=\"red\"/><w:rPrChange w:id=\"3\" w:author=\"A\" w:date=\"d\"><w:rPr><w:u w:val=\"single\"/><w:highlight w:val=\"red\"/></w:rPr></w:rPrChange></w:rPr><w:t>d</w:t></w:r><w:bookmarkEnd w:id=\"9\"/></w:p><w:p><w:r><w:rPr><w:caps/></w:rPr><w:t>keep</w:t></w:r></w:p>";

fn document_xml(docx: Vec<u8>) -> String {
    let pkg = open_package_bytes(docx, &Limits::default()).unwrap();
    String::from_utf8(pkg.read_xml_part("/word/document.xml").unwrap().to_vec()).unwrap()
}

fn first_para(docx: Vec<u8>) -> Paragraph {
    let back = load_docx_bytes(docx).unwrap();
    let Block::Paragraph(x) = &back.body[0] else {
        panic!()
    };
    x.clone()
}

#[test]
fn revisions_save_accept_and_reject_loaded_marks() {
    let untouched = "<w:p><w:r><w:rPr><w:caps/></w:rPr><w:t>keep</w:t></w:r></w:p>";
    let out = saved(LOADED, |e| e.accept_all_revisions().unwrap());
    let x = document_xml(out.clone());
    for gone in ["w:ins ", "w:del ", "Change", "delText"] {
        assert!(!x.contains(gone), "{gone}: {x}");
    }
    assert!(x.contains(untouched) && x.contains("bookmarkStart") && x.contains("highlight"));
    let got = first_para(out);
    assert_eq!(view_text(&got, RevisionView::Final), "abd");
    assert_eq!(got.props.align, Some(Align::Center));
    assert!(got.runs.iter().any(|r| r.text == "d" && r.bold));

    let out = saved(LOADED, |e| e.reject_all_revisions().unwrap());
    let x = document_xml(out.clone());
    for gone in ["w:ins ", "w:del ", "Change", "delText"] {
        assert!(!x.contains(gone), "{gone}: {x}");
    }
    assert!(x.contains(untouched) && x.contains("highlight"));
    let got = first_para(out);
    assert_eq!(view_text(&got, RevisionView::Final), "acd");
    assert_eq!(got.props.align, Some(Align::Right));
    assert!(
        got.runs
            .iter()
            .any(|r| r.text == "d" && !r.bold && r.underline)
    );

    // 1件だけ: 挿入を却下し、ほかの印は残る
    let out = saved(LOADED, |e| e.reject_revision(1).unwrap());
    let got = first_para(out);
    assert_eq!(view_text(&got, RevisionView::Final), "ad");
    let ids: Vec<i32> = got.revisions.iter().map(|m| m.id).collect();
    assert_eq!(ids, [4, 2, 3]);
}

#[test]
fn revisions_save_records_all_run_formats_and_align() {
    use ppew_wml::edit::Edit::*;
    let body = "<w:p><w:r><w:rPr><w:i/><w:lang w:val=\"ja\"/></w:rPr><w:t>abcdef</w:t></w:r></w:p>";
    let apply = |e: &mut Editor| {
        e.set_tracking("Bob", "d");
        let (from, to) = (p(1), p(3));
        e.apply(SetRunEffects {
            from,
            to,
            underline: Some(true),
            strike: Some(true),
            vert_align: Some(Some(VertAlign::Superscript)),
        })
        .unwrap();
        e.apply(SetRunStyle {
            from,
            to,
            font: Some(Some("Arial".into())),
            size: Some(Some(40)),
            color: Some(Some("FF0000".into())),
        })
        .unwrap();
        e.apply(SetAlign {
            from,
            to,
            align: Some(Align::Center),
        })
        .unwrap();
    };
    let out = saved(body, apply);
    let x = document_xml(out.clone());
    assert!(
        x.contains("<w:pPrChange ") && x.contains("<w:rPrChange "),
        "{x}"
    );
    let got = first_para(out.clone());
    let changed = got.runs.iter().find(|r| r.text == "bc").unwrap();
    assert!(changed.underline && changed.strike && changed.size == Some(40));

    // 保存した印を却下して保存すると、記録の前に戻る
    let pkg = open_package_bytes(out, &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.reject_all_revisions().unwrap();
    let back = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&back);
    let got = first_para(back.clone());
    assert_eq!(got.props.align, None);
    assert!(got.runs.iter().all(|r| {
        r.italic && !r.underline && !r.strike && r.vert_align.is_none() && r.size.is_none()
    }));
    assert!(
        got.runs
            .iter()
            .all(|r| r.font.is_none() && r.color.is_none())
    );
    assert!(document_xml(back).contains("<w:lang "));

    // 画面の上の却下も、続けて重ねた書式の最初の状態に戻る
    let mut e = Editor::new(doc("abcdef"));
    apply(&mut e);
    e.reject_all_revisions().unwrap();
    assert!(
        para(&e)
            .runs
            .iter()
            .all(|r| { !r.underline && r.size.is_none() && r.color.is_none() })
    );
    assert_eq!(para(&e).props.align, None);
}

#[test]
fn revisions_save_records_align_beside_loaded_marks() {
    let out = saved(
        "<w:p><w:ins w:id=\"1\" w:author=\"A\" w:date=\"d\"><w:r><w:t>b</w:t></w:r></w:ins></w:p>",
        |e| {
            e.set_tracking("Bob", "d");
            e.apply(Edit::SetAlign {
                from: p(0),
                to: p(0),
                align: Some(Align::Right),
            })
            .unwrap();
        },
    );
    let got = first_para(out);
    let ids: Vec<i32> = got.revisions.iter().map(|m| m.id).collect();
    assert_eq!(ids, [2, 1]);
    assert_eq!(got.props.align, Some(Align::Right));
}

/// 他の作成者の挿入の直後への入力は、その印の内側ではないので自分の印を作る。
#[test]
fn insert_right_after_another_authors_insert_gets_its_own_mark() {
    use ppew_wml::edit::{Edit, Editor, Pos};
    use ppew_wml::model::*;
    let mut e = Editor::new(Document::new_blank());
    for (author, offset) in [("A", 0), ("B", 2)] {
        e.set_tracking(author, "d");
        e.apply(Edit::InsertText {
            pos: Pos { block: 0, offset },
            text: "xx".into(),
        })
        .unwrap();
    }
    let Block::Paragraph(p) = &e.document().body[0] else {
        panic!()
    };
    let marks: Vec<_> = p
        .revisions
        .iter()
        .map(|m| (m.author.as_str(), m.start, m.end))
        .collect();
    assert_eq!(marks, [("A", 0, 2), ("B", 2, 4)]);
}

/// 続けて Backspace しても、消した文字は元の順で残る（保存して開き直しても同じ）。
#[test]
fn tracked_deletions_keep_the_text_order() {
    use ppew_wml::model::{Block, Document};
    use ppew_wml::revisions::{RevisionView, view_chars};
    let at = |offset| ppew_wml::edit::Pos { block: 0, offset };
    let mut e = ppew_wml::edit::Editor::new(Document::new_blank());
    e.apply(ppew_wml::edit::Edit::InsertText {
        pos: at(0),
        text: "abcdef".into(),
    })
    .unwrap();
    e.set_tracking("A", "2026-01-01T00:00:00Z");
    let del = |e: &mut ppew_wml::edit::Editor, a, b| {
        e.apply(ppew_wml::edit::Edit::DeleteRange {
            from: at(a),
            to: at(b),
        })
        .unwrap()
    };
    del(&mut e, 4, 5); // e
    del(&mut e, 3, 4); // d（Backspace の順）
    del(&mut e, 1, 2); // b
    del(&mut e, 0, 3); // a c f（前に消した所をまたぐ）
    let all = |d: &Document| {
        let Block::Paragraph(p) = &d.body[0] else {
            panic!()
        };
        let v = view_chars(p, RevisionView::AllMarkup);
        v.iter().map(|c| c.0).collect::<String>()
    };
    assert_eq!(all(e.document()), "abcdef");
    let out = ppew_wml::save::save_new(e.document()).unwrap();
    let back = ppew_wml::docx::load_docx_bytes(out).unwrap();
    assert_eq!(all(&back), "abcdef");
    // 全部戻しても、開き直してから戻しても、元の文になる。
    let text = |e: &ppew_wml::edit::Editor| {
        let Block::Paragraph(p) = &e.document().body[0] else {
            panic!()
        };
        p.runs.iter().map(|r| r.text.as_str()).collect::<String>()
    };
    let mut reopened = ppew_wml::edit::Editor::new(back);
    for e in [&mut e, &mut reopened] {
        e.reject_all_revisions().unwrap();
        assert_eq!(text(e), "abcdef");
    }
}
