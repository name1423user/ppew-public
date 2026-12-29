//! 変更履歴の位置の計算の境目（WR-M5-1m: mutants の漏れ直し）。

use super::*;
use RevisionKind::{Delete, Format, Insert};

fn run(t: &str) -> Run {
    Run {
        text: t.into(),
        ..Default::default()
    }
}

fn mark(kind: RevisionKind, start: usize, end: usize) -> RevisionMark {
    Rec {
        author: "A".into(),
        date: "d".into(),
        next: 1,
    }
    .mark(kind, start, end, String::new())
}

fn para(t: &str, marks: Vec<RevisionMark>) -> Paragraph {
    Paragraph {
        runs: vec![run(t)].into(),
        revisions: marks,
        ..Default::default()
    }
}

fn para_mark() -> RevisionMark {
    let mut m = mark(Format, 0, 0);
    m.text = para_code(None);
    m
}

fn spans(marks: &[RevisionMark]) -> Vec<(RevisionKind, usize, usize)> {
    marks.iter().map(|m| (m.kind, m.start, m.end)).collect()
}

fn rec() -> Rec {
    Rec {
        author: "A".into(),
        date: "d".into(),
        next: 9,
    }
}

#[test]
fn view_runs_split_on_any_format_difference() {
    let full = Run {
        bold: true,
        italic: true,
        underline: true,
        strike: true,
        vert_align: Some(VertAlign::Superscript),
        font: Some("F".into()),
        size: Some(20),
        color: Some("FF0000".into()),
        ..Default::default()
    };
    let with = |t: &str, r: &Run| Run {
        text: t.into(),
        ..r.clone()
    };
    let under = Run {
        underline: true,
        ..Default::default()
    };
    let bold = Run {
        bold: true,
        ..Default::default()
    };
    let p = Paragraph {
        runs: vec![
            with("a", &full),
            with("b", &full),
            run("c"),
            with("d", &under),
            with("e", &bold),
        ]
        .into(),
        ..Default::default()
    };
    let (runs, _) = view_runs(&p, RevisionView::Final);
    assert_eq!(
        runs,
        [
            with("ab", &full),
            run("c"),
            with("d", &under),
            with("e", &bold)
        ]
    );
}

#[test]
fn marks_move_with_plain_edits() {
    let mut p = para(
        "abcdefghij",
        vec![mark(Delete, 2, 2), mark(Insert, 4, 8), para_mark()],
    );
    let mut q = p.clone();
    marks_after_insert(&mut p, 2, 3);
    assert_eq!(
        spans(&p.revisions),
        [(Delete, 2, 2), (Insert, 7, 10), (Format, 0, 0)]
    );
    marks_after_insert(&mut q, 0, 3);
    assert_eq!(
        spans(&q.revisions),
        [(Delete, 5, 5), (Insert, 7, 10), (Format, 0, 0)]
    );
    let mut p = para("abcdefghij", vec![mark(Insert, 1, 4)]);
    p.runs = vec![run("abcdefghijklm")].into();
    marks_after_insert(&mut p, 2, 3);
    assert_eq!(spans(&p.revisions), [(Insert, 1, 7)]);
    let mut p = para("abc", vec![para_mark()]);
    marks_after_delete(&mut p, 0, 1);
    assert_eq!(p.revisions.len(), 1);
}

#[test]
fn tail_and_split_positions() {
    let marks = [
        mark(Insert, 1, 2),
        mark(Insert, 2, 3),
        mark(Delete, 3, 3),
        mark(Insert, 2, 5),
        mark(Insert, 4, 6),
    ];
    assert_eq!(
        spans(&tail_marks(&marks, 3, 10)),
        [(Delete, 10, 10), (Insert, 10, 12), (Insert, 11, 13)]
    );
    let marks = [
        mark(Delete, 3, 3),
        mark(Delete, 5, 5),
        mark(Insert, 1, 6),
        mark(Insert, 4, 6),
    ];
    let (l, r) = split_marks(&marks, 3, &mut 7);
    assert_eq!(spans(&l), [(Delete, 3, 3), (Insert, 1, 3)]);
    assert_eq!(spans(&r), [(Delete, 2, 2), (Insert, 0, 3), (Insert, 1, 3)]);
}

#[test]
fn tracked_typing_extends_or_adds_a_mark() {
    // 他人の挿入の中に打っても、新しい印は足さない
    let mut other = mark(Insert, 0, 4);
    other.author = "B".into();
    let mut p = para("abcd", vec![other]);
    t_insert(&mut p, 3, "xyz", &mut rec());
    assert_eq!(spans(&p.revisions), [(Insert, 0, 7)]);
    // 空の挿入の印は伸ばさない
    let mut p = para("abcd", vec![mark(Insert, 2, 2)]);
    t_insert(&mut p, 2, "x", &mut rec());
    assert_eq!(p.revisions.len(), 2);
}

#[test]
fn tracked_delete_records_only_text_that_was_not_inserted() {
    let deleted = |p: &Paragraph| {
        p.revisions
            .iter()
            .filter(|m| m.kind == Delete)
            .map(|m| m.text.clone())
            .collect::<Vec<_>>()
    };
    let mut p = para("abcdef", vec![mark(Insert, 2, 4)]);
    t_delete(&mut p, 1, 5, &mut rec());
    assert_eq!(deleted(&p), ["b", "e"]);
    let mut p = para("abcd", vec![mark(Format, 0, 4)]);
    t_delete(&mut p, 1, 2, &mut rec());
    assert_eq!(deleted(&p), ["b"]);
    let mut p = para("abcd", vec![mark(Insert, 2, 2)]);
    t_delete(&mut p, 1, 3, &mut rec());
    assert_eq!(deleted(&p), ["bc"]);
}

#[test]
fn tracked_format_marks_only_changed_text() {
    let mut p = para("", vec![]);
    p.runs = vec![run("ab"), run(""), run("cd")].into();
    let bold = |r: &mut Run| r.bold = true;
    t_format(&mut p, 0, 4, &bold, &mut rec());
    assert_eq!(spans(&p.revisions), [(Format, 0, 2), (Format, 2, 4)]);
    // 文字の無いランには付けない
    let mut p = para("", vec![]);
    p.runs = vec![run(""), run("ab")].into();
    t_format(&mut p, 0, 2, &bold, &mut rec());
    assert_eq!(spans(&p.revisions), [(Format, 0, 2)]);
    // 前の印の外へ出る範囲は新しい印
    let mut p = para("", vec![mark(Format, 0, 3)]);
    p.runs = vec![run("a"), run("bcd")].into();
    t_format(&mut p, 1, 4, &bold, &mut rec());
    assert_eq!(p.revisions.len(), 2);
    assert_eq!(
        effects_code(&Run {
            underline: true,
            strike: true,
            vert_align: Some(VertAlign::Superscript),
            ..Default::default()
        }),
        "us^"
    );
    let mut p = para("ab", vec![]);
    p.runs[0].bold = true;
    t_format(&mut p, 0, 2, &bold, &mut rec());
    assert!(p.revisions.is_empty());
}

fn pasted(text: &str, marks: Vec<RevisionMark>, at: usize, clip: &[&str]) -> Vec<Paragraph> {
    let mut d = Document::new_blank();
    d.body = vec![Block::Paragraph(para(text, marks))];
    let mut e = Editor::new(d);
    e.set_tracking("A", "d");
    let clip = Clip {
        paras: clip.iter().map(|t| para(t, vec![])).collect(),
        ..Default::default()
    };
    let pos = Pos {
        block: 0,
        offset: at,
    };
    e.paste(pos, &clip).unwrap();
    e.document()
        .body
        .iter()
        .map(|b| match b {
            Block::Paragraph(p) => p.clone(),
            _ => panic!(),
        })
        .collect()
}

#[test]
fn tracked_paste_of_one_paragraph() {
    let one = |marks, at, clip: &str| spans(&pasted("abcdefgh", marks, at, &[clip])[0].revisions);
    assert_eq!(one(vec![mark(Insert, 0, 4)], 3, "xyz"), [(Insert, 0, 7)]);
    assert_eq!(
        one(vec![mark(Format, 0, 8)], 3, "xyz"),
        [(Format, 0, 11), (Insert, 3, 6)]
    );
    assert_eq!(
        one(vec![mark(Insert, 5, 8)], 1, "x"),
        [(Insert, 6, 9), (Insert, 1, 2)]
    );
    assert_eq!(
        one(vec![mark(Insert, 0, 2)], 5, "xyz"),
        [(Insert, 0, 2), (Insert, 5, 8)]
    );
    assert!(one(vec![], 2, "").is_empty());
}

#[test]
fn tracked_paste_of_several_paragraphs() {
    let got = pasted("abcdefgh", vec![mark(Format, 4, 6)], 2, &["", "XYZ"]);
    assert!(got[0].revisions.is_empty());
    assert_eq!(spans(&got[1].revisions), [(Format, 5, 7), (Insert, 0, 3)]);
    let got = pasted("ab", vec![], 1, &["X", ""]);
    assert!(got[1].revisions.is_empty());
}

#[test]
fn tracking_switch_and_single_accept() {
    let mut d = Document::new_blank();
    d.body = vec![Block::Paragraph(para("ab", vec![mark(Insert, 0, 1)]))];
    let mut e = Editor::new(d);
    assert!(!e.is_tracking());
    e.set_tracking("A", "d");
    assert!(e.is_tracking());
    e.stop_tracking();
    assert!(!e.is_tracking());
    e.accept_revision(1).unwrap();
    assert!(list(e.document()).is_empty());
}
