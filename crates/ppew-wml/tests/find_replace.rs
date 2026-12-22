use ppew_wml::edit::{EditError, Editor, Pos};
use ppew_wml::find_replace::FindOptions;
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
        para(&[("Cat cat concat", false)]),
        Block::Table(Table::default()),
        para(&[("ねこ", false), ("ネコねこ", true)]),
    ];
    Editor::new(d)
}

fn text(e: &Editor, b: usize) -> String {
    match &e.document().body[b] {
        Block::Paragraph(p) => p.runs.iter().map(|r| r.text.as_str()).collect(),
        _ => String::new(),
    }
}

fn p(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

#[test]
fn find_replace_options() {
    let e = ed();
    let o = FindOptions::default();
    assert_eq!(e.find_all("cat", &o).unwrap().len(), 3);
    let cs = FindOptions {
        case_sensitive: true,
        ..o.clone()
    };
    assert_eq!(e.find_all("cat", &cs).unwrap().len(), 2);
    let w = FindOptions {
        whole_word: true,
        ..o.clone()
    };
    assert_eq!(e.find_all("cat", &w).unwrap().len(), 2);
    let b = FindOptions {
        bold: Some(true),
        ..o.clone()
    };
    assert_eq!(e.find_all("ねこ", &b).unwrap().len(), 1);
    assert_eq!(e.find_all("ねこ", &o).unwrap().len(), 2);
    assert_eq!(e.find_all("", &o), Err(EditError::OutOfRange));
}

#[test]
fn find_next_in_order_and_wraps() {
    let e = ed();
    let o = FindOptions::default();
    let m = e.find_next("cat", &o, p(0, 0)).unwrap().unwrap();
    assert_eq!(m.from, p(0, 0));
    let m = e.find_next("cat", &o, p(0, 1)).unwrap().unwrap();
    assert_eq!(m.from, p(0, 4));
    let m = e.find_next("cat", &o, p(0, 12)).unwrap().unwrap();
    assert_eq!(m.from, p(0, 0)); // 先頭へ戻る
    assert_eq!(e.find_next("zzz", &o, p(0, 0)).unwrap(), None);
}

#[test]
fn find_replace_all_is_one_undo_and_keeps_format() {
    let mut e = ed();
    let n = e
        .replace_all("ねこ", "犬", &FindOptions::default())
        .unwrap();
    assert_eq!(n, 2);
    assert_eq!(text(&e, 2), "犬ネコ犬");
    let Block::Paragraph(pp) = &e.document().body[2] else {
        panic!()
    };
    assert!(!pp.runs[0].bold && pp.runs.last().unwrap().bold);
    assert!(matches!(e.document().body[1], Block::Table(_)));
    assert!(e.undo());
    assert_eq!(text(&e, 2), "ねこネコねこ");
    assert!(!e.can_undo());
    assert_eq!(e.replace_all("zzz", "x", &FindOptions::default()), Ok(0));
    assert!(!e.can_undo());
}

#[test]
fn find_replace_one_and_delete_and_reject_newline() {
    let mut e = ed();
    let o = FindOptions {
        case_sensitive: true,
        ..Default::default()
    };
    let m = e.find_all("cat", &o).unwrap()[0];
    e.replace_match(m, "").unwrap();
    assert_eq!(text(&e, 0), "Cat  concat");
    assert_eq!(e.replace_all("Cat", "a\nb", &o), Err(EditError::OutOfRange));
    // 範囲外の該当は断る
    let bad = ppew_wml::find_replace::Match { to: p(0, 99), ..m };
    assert_eq!(e.replace_match(bad, "x"), Err(EditError::OutOfRange));
}
