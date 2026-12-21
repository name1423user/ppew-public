use ppew_wml::edit::{EditError, Editor, Pos};
use ppew_wml::model::*;

fn ed() -> Editor {
    let mut d = Document::new_blank();
    d.body = vec![Block::Paragraph(Paragraph {
        runs: vec![Run {
            text: "あいう".into(),
            ..Default::default()
        }],
        ..Default::default()
    })];
    Editor::new(d)
}

fn img(e: &Editor, run: usize) -> NewImage {
    let Block::Paragraph(p) = &e.document().body[0] else {
        panic!()
    };
    p.runs[run].new_image.clone().unwrap()
}

#[test]
fn image_wrap_insert_resize_wrap_undo() {
    let mut e = ed();
    let at = Pos {
        block: 0,
        offset: 1,
    };
    e.insert_image(at, "PNG", vec![1, 2], 914400, 457200)
        .unwrap();
    e.insert_image(at, "png", vec![3], 100, 100).unwrap();
    let Block::Paragraph(p) = &e.document().body[0] else {
        panic!()
    };
    assert_eq!(p.runs.len(), 4); // あ・画像2・いう
    assert_eq!((img(&e, 1).id, img(&e, 2).id), (2, 1));
    e.resize_image(0, 1, 200, 300).unwrap();
    e.set_image_wrap(0, 1, Wrap::Square).unwrap();
    assert_eq!((img(&e, 1).cx, img(&e, 1).wrap), (200, Some(Wrap::Square)));
    e.set_image_wrap(0, 1, Wrap::Inline).unwrap();
    assert_eq!(img(&e, 1).wrap, None);
    assert!(e.undo() && e.undo() && e.undo());
    assert_eq!((img(&e, 1).cx, img(&e, 1).wrap), (100, None));
}

#[test]
fn image_wrap_rejects_bad_input() {
    let mut e = ed();
    let at = Pos {
        block: 0,
        offset: 0,
    };
    assert_eq!(
        e.insert_image(at, "tiff", vec![1], 1, 1),
        Err(EditError::OutOfRange)
    );
    assert_eq!(
        e.insert_image(at, "png", vec![], 1, 1),
        Err(EditError::TooLarge)
    );
    assert_eq!(
        e.insert_image(at, "png", vec![1], 0, 1),
        Err(EditError::OutOfRange)
    );
    assert_eq!(
        e.insert_image(
            Pos {
                block: 0,
                offset: 9
            },
            "png",
            vec![1],
            1,
            1
        ),
        Err(EditError::OutOfRange)
    );
    assert_eq!(e.resize_image(0, 0, 1, 1), Err(EditError::OutOfRange)); // 文字のラン
    assert!(!e.can_undo());
}
