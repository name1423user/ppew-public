use ppew_wml::docx::load_docx_bytes;
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::save::save_new;

fn at(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

fn run(text: &str) -> Run {
    Run {
        text: text.into(),
        ..Default::default()
    }
}

/// 別の文書へ貼っても、見出し・脚注・コメント・リンク・番号の定義が付いて来る。
#[test]
fn styles_notes_comments_links_and_lists_follow_to_another_document() {
    let mut doc = Document::new_blank();
    doc.styles.push(Style {
        id: "Mine".into(),
        name: "mine".into(),
        is_paragraph: true,
        color: Some("FF0000".into()),
        ..Default::default()
    });
    doc.body = vec![Block::Paragraph(Paragraph {
        style_id: Some("Mine".into()),
        runs: vec![Run {
            link: Some(Hyperlink {
                url: Some("https://example.com/".into()),
                ..Default::default()
            }),
            ..run("abcd")
        }]
        .into(),
        ..Default::default()
    })];
    let mut a = Editor::new(doc);
    a.start_list(0, 0, true).unwrap();
    a.add_note(at(0, 2), false, "note").unwrap();
    a.add_comment(at(0, 1), at(0, 3), "A", "d", "check")
        .unwrap();
    let clip = a.copy(at(0, 0), at(0, 4)).unwrap();

    let mut b = Editor::new(Document::new_blank());
    b.apply(Edit::InsertText {
        pos: at(0, 0),
        text: "xy".into(),
    })
    .unwrap();
    b.paste(at(0, 0), &clip).unwrap();
    let c = &b.document().comments[0];
    assert_eq!(c.range, Some((at(0, 1), at(0, 3))));
    assert_eq!(b.document().footnotes.len(), 1);
    let back = load_docx_bytes(save_new(b.document()).unwrap()).unwrap();
    assert_eq!(back.comments.len(), 1);
    assert_eq!(back.footnotes.len(), 1);
    assert!(b.undo());
    assert!(b.document().comments.is_empty() && b.document().footnotes.is_empty());

    // 空の文書へ2段落: 無いスタイルと番号を足す。
    let two = a.copy(at(0, 0), at(0, 4)).unwrap();
    let mut two = two;
    two.paras.push(two.paras[0].clone());
    let mut e = Editor::new(Document::new_blank());
    e.paste(at(0, 0), &two).unwrap();
    let Block::Paragraph(p) = &e.document().body[0] else {
        panic!()
    };
    let d = e.document();
    assert!(d.styles.iter().any(|s| Some(&s.id) == p.style_id.as_ref()));
    assert_eq!(p.runs[0].color.as_deref(), Some("FF0000"));
    assert!(p.runs[0].md_link.is_some());
    assert!(
        d.numbering_of(p)
            .is_some_and(|r| d.numbering.level(r.num_id, r.level).is_some())
    );
}

/// 切り取って貼ると、コメントは一緒に動く（元の場所に残らない）。
#[test]
fn cut_takes_the_comment_along() {
    let mut doc = Document::new_blank();
    doc.body = vec![Block::Paragraph(Paragraph {
        runs: vec![run("abcdef")].into(),
        ..Default::default()
    })];
    let mut e = Editor::new(doc);
    e.add_comment(at(0, 1), at(0, 3), "A", "d", "check")
        .unwrap();
    let clip = e.cut(at(0, 0), at(0, 4)).unwrap();
    assert!(e.document().comments.is_empty());
    e.paste(at(0, 2), &clip).unwrap();
    assert_eq!(e.document().comments[0].range, Some((at(0, 3), at(0, 5))));
    assert!(e.undo() && e.undo());
    assert_eq!(e.document().comments[0].range, Some((at(0, 1), at(0, 3))));
}

/// 読み込んだ図表番号の行を写しても、番号は振り直せるまま。
#[test]
fn a_loaded_caption_number_stays_a_field_when_copied() {
    let mut e = Editor::new(Document::new_blank());
    e.insert_caption(0, PageField::SeqFigure).unwrap();
    let back = load_docx_bytes(save_new(e.document()).unwrap()).unwrap();
    let mut e = Editor::new(back);
    let Block::Paragraph(p) = &e.document().body[1] else {
        panic!()
    };
    assert!(!p.fields.is_empty());
    let len = p.runs.iter().map(|r| r.text.chars().count()).sum();
    let clip = e.copy(at(1, 0), at(1, len)).unwrap();
    e.paste(at(0, 0), &clip).unwrap();
    assert_eq!(e.renumber_captions().unwrap(), 1);
}
