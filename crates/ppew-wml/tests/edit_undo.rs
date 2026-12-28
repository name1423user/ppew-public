use ppew_wml::edit::{Edit, EditError, Editor, Pos, UNDO_LIMIT};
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
fn edit_undo_insert_delete_roundtrip() {
    let mut e = ed();
    e.apply(Edit::InsertText {
        pos: p(0, 3),
        text: "X".into(),
    })
    .unwrap();
    assert_eq!(text(&e, 0), "あいうXえお");
    e.apply(Edit::DeleteRange {
        from: p(0, 1),
        to: p(1, 1),
    })
    .unwrap();
    assert_eq!(text(&e, 0), "あき");
    assert_eq!(e.document().body.len(), 1);
    assert!(e.is_modified());
    assert!(e.undo() && e.undo());
    assert!(!e.is_modified());
    assert!(e.redo() && e.redo());
    assert_eq!(text(&e, 0), "あき");
}

#[test]
fn edit_undo_format_and_para_props() {
    let mut e = ed();
    e.apply(Edit::SetRunFormat {
        from: p(0, 1),
        to: p(1, 1),
        bold: Some(true),
        italic: None,
    })
    .unwrap();
    let Block::Paragraph(a) = &e.document().body[0] else {
        panic!()
    };
    assert_eq!(a.runs[0].text, "あ");
    assert!(!a.runs[0].bold && a.runs[1].bold && a.runs[1].text == "いう");
    assert_eq!(e.changed_blocks(), Some(vec![0, 1]));
    let props = ParaProps {
        before: Some(120),
        ..Default::default()
    };
    e.apply(Edit::SetParaProps {
        block: 1,
        props: props.clone(),
    })
    .unwrap();
    let Block::Paragraph(b) = &e.document().body[1] else {
        panic!()
    };
    assert_eq!(b.props, props);
    e.undo();
    e.undo();
    assert!(!e.is_modified());
}

#[test]
fn edit_undo_split_changes_structure() {
    let mut e = ed();
    e.apply(Edit::SplitParagraph { pos: p(0, 4) }).unwrap();
    assert_eq!((text(&e, 0), text(&e, 1)), ("あいうえ".into(), "お".into()));
    assert_eq!(e.changed_blocks(), None);
    e.undo();
    assert_eq!(e.changed_blocks(), Some(vec![]));
}

#[test]
fn edit_undo_limit_200_and_redo_cleared() {
    let mut e = ed();
    for _ in 0..UNDO_LIMIT + 5 {
        e.apply(Edit::InsertText {
            pos: p(1, 0),
            text: "a".into(),
        })
        .unwrap();
    }
    let mut n = 0;
    while e.undo() {
        n += 1;
    }
    assert_eq!(n, UNDO_LIMIT);
    assert_eq!(text(&e, 1), "aaaaa".to_string() + "かき");
    e.apply(Edit::InsertText {
        pos: p(0, 0),
        text: "z".into(),
    })
    .unwrap();
    assert!(!e.can_redo());
}

#[test]
fn edit_undo_errors_leave_document_untouched() {
    let mut e = ed();
    assert_eq!(
        e.apply(Edit::InsertText {
            pos: p(0, 99),
            text: "x".into()
        }),
        Err(EditError::OutOfRange)
    );
    assert_eq!(
        e.apply(Edit::InsertText {
            pos: p(9, 0),
            text: "x".into()
        }),
        Err(EditError::NoSuchBlock)
    );
    assert_eq!(
        e.apply(Edit::DeleteRange {
            from: p(1, 0),
            to: p(0, 0)
        }),
        Err(EditError::OutOfRange)
    );
    assert!(!e.is_modified() && !e.can_undo());
}

#[test]
fn edit_undo_save_fails_without_main_part() {
    use ppew_core::package::{Limits, open_package_bytes};
    use ppew_ooxml::SaveError;
    let mut z = Vec::new();
    {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut z));
        let o = zip::write::SimpleFileOptions::default();
        w.start_file("[Content_Types].xml", o).unwrap();
        w.write_all(
            b"<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>",
        )
        .unwrap();
        w.finish().unwrap();
    }
    let pkg = open_package_bytes(z, &Limits::default()).unwrap();
    let mut e = ed();
    // 本文の部品が無い zip は、編集の有無にかかわらず Broken（脚注などの部品を読むため本文が要る）
    assert!(ppew_wml::save::save_edited(&pkg, &e).is_err());
    e.apply(Edit::InsertText {
        pos: p(0, 0),
        text: "x".into(),
    })
    .unwrap();
    // 本文の部品が無い zip に編集は書けない（黙って捨てない）
    assert!(matches!(
        ppew_wml::save::save_edited(&pkg, &e),
        Err(SaveError::Broken)
    ));
    e.undo();
    assert!(ppew_wml::save::save_edited(&pkg, &e).is_err());
}

#[test]
fn edit_undo_deleting_an_empty_paragraph_keeps_the_next_ones_format() {
    let mut d = Document::new_blank();
    let mut heading = para(&[("見出し", false)]);
    if let Block::Paragraph(p) = &mut heading {
        p.style_id = Some("Heading1".into());
        p.numbering = Some(NumRef {
            num_id: 1,
            level: 0,
        });
    }
    d.body = vec![para(&[]), heading.clone()];
    let before = d.body.clone();
    let mut e = Editor::new(d);
    e.apply(Edit::DeleteRange {
        from: p(0, 0),
        to: p(1, 0),
    })
    .unwrap();
    assert_eq!(e.document().body, vec![heading]);
    assert!(e.undo());
    assert_eq!(e.document().body, before);
}
