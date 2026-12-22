use ppew_wml::edit::{EditError, Editor};
use ppew_wml::model::*;
use ppew_wml::numbering::labels;

fn doc(n: usize) -> Document {
    let mut d = Document::new_blank();
    d.styles.push(Style {
        id: "H".into(),
        name: "H".into(),
        is_paragraph: true,
        size: Some(30),
        ..Default::default()
    });
    d.body = (0..n)
        .map(|_| {
            Block::Paragraph(Paragraph {
                runs: vec![Run {
                    text: "x".into(),
                    ..Default::default()
                }],
                ..Default::default()
            })
        })
        .collect();
    d
}

fn l(e: &Editor) -> Vec<Option<String>> {
    labels(e.document())
}

#[test]
fn styles_apply_undo_and_definition_change() {
    let mut e = Editor::new(doc(3));
    assert_eq!(e.apply_style(0, 5, Some("H")), Err(EditError::OutOfRange));
    assert_eq!(e.apply_style(0, 1, Some("zz")), Err(EditError::NoSuchStyle));
    e.apply_style(0, 1, Some("H")).unwrap();
    let size = |e: &Editor, b: usize| match &e.document().body[b] {
        Block::Paragraph(p) => e
            .document()
            .resolve_style(p.style_id.as_deref())
            .and_then(|s| s.size),
        _ => None,
    };
    assert_eq!((size(&e, 0), size(&e, 1)), (Some(30), Some(30)));
    let mut s = e
        .document()
        .styles
        .iter()
        .find(|s| s.id == "H")
        .unwrap()
        .clone();
    s.size = Some(44);
    e.update_style(s).unwrap();
    assert_eq!((size(&e, 0), size(&e, 1)), (Some(44), Some(44)));
    assert_eq!(
        e.update_style(Style {
            id: "no".into(),
            ..Default::default()
        }),
        Err(EditError::NoSuchStyle)
    );
    assert!(e.undo());
    assert!(matches!(&e.document().body[0], Block::Paragraph(p) if p.style_id.is_none()));
}

#[test]
fn numbering_nested_and_renumber() {
    let mut e = Editor::new(doc(5));
    e.start_list(0, 3, true).unwrap();
    e.shift_list_level(1, 2, 1).unwrap();
    assert_eq!(
        l(&e),
        vec![
            Some("1.".into()),
            Some("a.".into()),
            Some("b.".into()),
            Some("2.".into()),
            None
        ]
    );
    e.shift_list_level(2, 2, -1).unwrap();
    assert_eq!(
        l(&e)[..4],
        [
            Some("1.".into()),
            Some("a.".into()),
            Some("2.".into()),
            Some("3.".into())
        ]
    );
    // 段落を外すと振り直される
    e.remove_list(0, 0).unwrap();
    assert_eq!(l(&e)[1], Some("a.".into()));
    // 新しい一覧は 1 から
    e.start_list(4, 4, true).unwrap();
    assert_eq!(l(&e)[4], Some("1.".into()));
    // 続きとして付ける
    let id = match &e.document().body[1] {
        Block::Paragraph(p) => p.numbering.as_ref().unwrap().num_id,
        _ => 0,
    };
    e.continue_list(4, 4, id).unwrap();
    assert_eq!(l(&e)[4], Some("3.".into()));
    assert_eq!(e.continue_list(4, 4, 999), Err(EditError::NoSuchNumbering));
}

#[test]
fn numbering_formats_and_bullets() {
    let mut e = Editor::new(doc(2));
    e.start_list(0, 1, false).unwrap();
    assert_eq!(l(&e)[..2], [Some("・".into()), Some("・".into())]);
    let mut n = e.document().numbering.clone();
    n.abstracts[0].levels[0] = NumLevel {
        level: 0,
        start: 4,
        fmt: "upperRoman".into(),
        text: "(%1)".into(),
    };
    e.set_numbering(n);
    assert_eq!(l(&e)[..2], [Some("(IV)".into()), Some("(V)".into())]);
}

/// ファイルの w:start が巨大でも、桁あふれせず、巨大な文字列を作らない。
#[test]
fn huge_start_is_bounded() {
    let one = |fmt: &str, start: u32| {
        let mut d = doc(2);
        d.numbering = Numbering {
            abstracts: vec![AbstractNum {
                id: 0,
                levels: vec![NumLevel {
                    level: 0,
                    start,
                    fmt: fmt.into(),
                    text: "%1".into(),
                }],
            }],
            nums: vec![Num {
                id: 1,
                abstract_id: 0,
            }],
            ..Default::default()
        };
        for b in &mut d.body {
            if let Block::Paragraph(p) = b {
                p.numbering = Some(NumRef {
                    num_id: 1,
                    level: 0,
                });
            }
        }
        labels(&d).into_iter().flatten().collect::<Vec<_>>()
    };
    // ちょうど 32767 は英字・ローマ数字、1つ超えると数字
    for fmt in ["lowerLetter", "upperLetter", "lowerRoman", "upperRoman"] {
        let v = one(fmt, 32767);
        assert!(v[0].chars().all(char::is_alphabetic), "{fmt}");
        assert_eq!(v[1], "32768", "{fmt}");
    }
    assert_eq!(one("lowerLetter", 32767)[0].len(), 1261);
    assert_eq!(one("decimal", u32::MAX), vec![u32::MAX.to_string(); 2]);
}
