use ppew_wml::edit::{Edit, EditError, Editor, PASTE_MAX_CHARS, Pos};
use ppew_wml::model::*;

fn para(parts: &[(&str, bool)]) -> Block {
    Block::Paragraph(Paragraph {
        runs: parts
            .iter()
            .map(|(t, b)| Run {
                text: t.to_string(),
                bold: *b,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    })
}

fn ed() -> Editor {
    let mut d = Document::new_blank();
    d.body = vec![
        para(&[("あいう", false), ("えお", true)]),
        para(&[("かき", false)]),
    ];
    Editor::new(d)
}

fn lines(e: &Editor) -> Vec<String> {
    e.document()
        .body
        .iter()
        .map(|b| match b {
            Block::Paragraph(p) => p.runs.iter().map(|r| r.text.as_str()).collect(),
            _ => String::new(),
        })
        .collect()
}

fn p(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

#[test]
fn clipboard_copy_paste_keeps_format() {
    let mut e = ed();
    let c = e.copy(p(0, 2), p(1, 1)).unwrap();
    assert_eq!(c.plain_text(), "うえお\nか");
    e.paste(p(1, 2), &c).unwrap();
    assert_eq!(lines(&e), ["あいうえお", "かきうえお", "か"]);
    let Block::Paragraph(q) = &e.document().body[1] else {
        panic!()
    };
    assert!(q.runs.iter().any(|r| r.bold && r.text == "えお"));
    e.undo();
    assert!(!e.is_modified());
}

#[test]
fn clipboard_cut_removes_and_undo_restores() {
    let mut e = ed();
    let c = e.cut(p(0, 3), p(1, 1)).unwrap();
    assert_eq!(c.plain_text(), "えお\nか");
    assert_eq!(lines(&e), ["あいうき"]);
    e.undo();
    assert!(!e.is_modified());
}

#[test]
fn clipboard_paste_text_sanitizes_and_splits() {
    let mut e = ed();
    e.paste_text(p(0, 5), "A\r\nB\u{c}\u{0}C\tD").unwrap();
    assert_eq!(lines(&e), ["あいうえおA", "BC	D", "かき"]);
    let Block::Paragraph(q) = &e.document().body[0] else {
        panic!()
    };
    assert!(q.runs.last().is_some_and(|r| r.bold && r.text == "A"));
}

#[test]
fn clipboard_paste_text_limits_and_empty() {
    let mut e = ed();
    let big = "a".repeat(PASTE_MAX_CHARS + 1);
    assert_eq!(e.paste_text(p(0, 0), &big), Err(EditError::TooLarge));
    e.paste_text(p(0, 0), "").unwrap();
    assert_eq!(lines(&e)[0], "あいうえお");
    assert_eq!(e.copy(p(0, 0), p(0, 99)), Err(EditError::OutOfRange));
    let _ = Edit::SplitParagraph { pos: p(0, 0) };
}
