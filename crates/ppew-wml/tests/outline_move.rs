use ppew_wml::edit::{EditError, Editor};
use ppew_wml::model::*;

fn para(text: &str, style: Option<&str>) -> Block {
    Block::Paragraph(Paragraph {
        style_id: style.map(Into::into),
        runs: vec![Run {
            text: text.into(),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

// A(H1) a1  B(H1) B1(H2) b1  C(H1) c1
fn ed() -> Editor {
    let mut d = Document::new_blank();
    d.body = vec![
        para("A", Some("Heading1")),
        para("a1", None),
        para("B", Some("Heading1")),
        para("B1", Some("Heading2")),
        para("b1", None),
        para("C", Some("Heading1")),
        para("c1", None),
    ];
    Editor::new(d)
}

fn order(e: &Editor) -> String {
    e.document()
        .body
        .iter()
        .map(|b| match b {
            Block::Paragraph(p) => p.runs[0].text.clone(),
            _ => "?".into(),
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[test]
fn outline_move_ranges() {
    let e = ed();
    assert_eq!(e.section_range(0), Ok((0, 2)));
    assert_eq!(e.section_range(2), Ok((2, 5))); // 下の段 H2 は節に含む
    assert_eq!(e.section_range(3), Ok((3, 5)));
    assert_eq!(e.section_range(5), Ok((5, 7)));
    assert_eq!(e.section_range(1), Err(EditError::OutOfRange));
    assert_eq!(e.section_range(9), Err(EditError::NoSuchBlock));
}

#[test]
fn outline_move_down_up_and_undo() {
    let mut e = ed();
    e.move_section(0, 5).unwrap();
    assert_eq!(order(&e), "B,B1,b1,A,a1,C,c1");
    e.move_section(5, 0).unwrap();
    assert_eq!(order(&e), "C,c1,B,B1,b1,A,a1");
    e.move_section(2, 7).unwrap();
    assert_eq!(order(&e), "C,c1,A,a1,B,B1,b1");
    for _ in 0..3 {
        assert!(e.undo());
    }
    assert_eq!(order(&e), "A,a1,B,B1,b1,C,c1");
    assert!(!e.is_modified());
}

#[test]
fn outline_move_rejects_noop_and_inside() {
    let mut e = ed();
    for to in [0, 1, 2] {
        assert_eq!(e.move_section(0, to), Err(EditError::OutOfRange));
    }
    assert_eq!(e.move_section(2, 4), Err(EditError::OutOfRange));
    assert_eq!(e.move_section(0, 8), Err(EditError::OutOfRange));
    assert!(!e.can_undo());
}

// 先頭でない位置へ上に動かす。後ろの節（C,c1）が残ること。
#[test]
fn outline_move_up_to_middle() {
    let mut e = ed();
    e.move_section(3, 1).unwrap();
    assert_eq!(order(&e), "A,B1,b1,a1,B,C,c1");
}
