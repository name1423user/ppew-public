//! WR-M5-1f: 元の zip が無い文書から新しい .docx を書く。
use ppew_wml::docx::load_docx_bytes;
use ppew_wml::model::*;
use ppew_wml::save::save_new;

fn para(t: &str, bold: bool) -> Block {
    Block::Paragraph(Paragraph {
        runs: vec![Run {
            text: t.into(),
            bold,
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

#[test]
fn save_new_blank_document_reopens() {
    let mut d = Document::new_blank();
    d.body = vec![para("見出し", false), para("本文\t&タブ\n改行", true)];
    let Block::Paragraph(p) = &mut d.body[0] else {
        panic!()
    };
    p.style_id = Some("Heading1".into());
    let back = load_docx_bytes(save_new(&d).unwrap()).unwrap();
    assert_eq!(back.body.len(), 3); // 段落2つ + 末尾の sectPr
    let Block::Paragraph(p1) = &back.body[1] else {
        panic!()
    };
    assert_eq!(p1.runs[0].text, "本文\t&タブ\n改行");
    assert!(p1.runs[0].bold);
    let Block::Paragraph(p0) = &back.body[0] else {
        panic!()
    };
    assert_eq!(p0.style_id.as_deref(), Some("Heading1"));
    assert_eq!(back.sections[0].page_size, Some((11906, 16838)));
    assert_eq!(back.sections[0].margins, Some([1985, 1701, 1701, 1701]));
    let ids: Vec<_> = back.styles.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["Normal", "Heading1", "Heading2", "Heading3"]);
    let h = back.styles.iter().find(|s| s.id == "Heading1").unwrap();
    assert_eq!(
        (h.size, h.bold, h.para.before, h.para.keep_next),
        (Some(32), Some(true), Some(240), Some(true))
    );
    assert_eq!(back.default_size, Some(21));
}

#[test]
fn save_new_numbering_and_page_break() {
    let mut d = Document::new_blank();
    d.numbering = Numbering {
        abstracts: vec![AbstractNum {
            id: 0,
            levels: vec![NumLevel {
                level: 0,
                start: 3,
                fmt: "decimal".into(),
                text: "%1.".into(),
            }],
        }],
        nums: vec![Num {
            id: 1,
            abstract_id: 0,
        }],
        part: None,
        start_overrides: vec![],
    };
    d.body = vec![para("a\u{c}b", false)];
    let Block::Paragraph(p) = &mut d.body[0] else {
        panic!()
    };
    p.numbering = Some(NumRef {
        num_id: 1,
        level: 0,
    });
    let back = load_docx_bytes(save_new(&d).unwrap()).unwrap();
    assert_eq!(back.numbering.level(1, 0).map(|l| l.start), Some(3));
    let Block::Paragraph(p) = &back.body[0] else {
        panic!()
    };
    assert_eq!(
        p.runs.iter().map(|r| r.text.as_str()).collect::<String>(),
        "a\u{c}b"
    );
    assert_eq!(
        p.numbering,
        Some(NumRef {
            num_id: 1,
            level: 0
        })
    );
}

#[test]
fn save_new_refuses_what_it_cannot_write() {
    let mut d = Document::new_blank();
    d.body.push(Block::Other(Source::default()));
    assert!(save_new(&d).is_err());
}

#[test]
fn save_new_with_table_and_image() {
    let mut d = Document::new_blank();
    d.body = vec![
        Block::Table(Table {
            rows: vec![TableRow {
                cells: vec![vec![para("a", false)], vec![para("b", true)]],
                ..Default::default()
            }],
            ..Default::default()
        }),
        Block::Paragraph(Paragraph {
            runs: vec![Run {
                new_image: Some(NewImage {
                    id: 1,
                    ext: "jpeg".into(),
                    bytes: vec![1, 2, 3],
                    cx: 100,
                    cy: 200,
                    ..Default::default()
                }),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        }),
    ];
    let back = load_docx_bytes(save_new(&d).unwrap()).unwrap();
    let Block::Table(t) = &back.body[0] else {
        panic!()
    };
    assert_eq!(t.rows[0].cells.len(), 2);
    assert_eq!(back.images.len(), 1);
    assert_eq!(
        back.images[0].part.as_deref(),
        Some("/word/media/ppew_image1.jpeg")
    );
}
