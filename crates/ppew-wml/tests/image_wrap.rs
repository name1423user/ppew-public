use ppew_wml::edit::{Edit, EditError, Editor, Pos};
use ppew_wml::model::*;

fn ed() -> Editor {
    let mut d = Document::new_blank();
    d.body = vec![Block::Paragraph(Paragraph {
        runs: vec![Run {
            text: "あいう".into(),
            ..Default::default()
        }]
        .into(),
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

/// 「ab」の `offset` に挿入画像。画像のあるランの位置は、その前の文字数。
fn with_image(offset: usize) -> Editor {
    let mut e = ed();
    e.insert_image(pos(offset), "png", vec![1], 1, 1).unwrap();
    e
}

fn pos(offset: usize) -> Pos {
    Pos { block: 0, offset }
}

/// ランごとの「文字」か、画像なら「*」。
fn shape(e: &Editor) -> String {
    let Block::Paragraph(p) = &e.document().body[0] else {
        panic!()
    };
    p.runs
        .iter()
        .map(|r| match &r.new_image {
            Some(_) => format!("*{}", r.text),
            None => r.text.clone(),
        })
        .collect()
}

#[test]
fn deleting_next_to_an_inserted_image_keeps_it() {
    for track in [false, true] {
        for (from, to, want) in [
            (1, 2, "あ*う"), // 画像の直後を Delete/Backspace
            (0, 1, "*いう"),
            (1, 3, "あ*"),
            (0, 2, "う"), // 範囲の内側なら消える
        ] {
            let mut e = with_image(1);
            if track {
                e.set_tracking("a", "2026-01-01T00:00:00Z");
            }
            e.apply(Edit::DeleteRange {
                from: pos(from),
                to: pos(to),
            })
            .unwrap();
            assert_eq!(shape(&e), want, "{from}..{to} {track}");
        }
    }
}

#[test]
fn typing_at_a_leading_image_does_not_go_into_its_run() {
    for track in [false, true] {
        let mut e = with_image(0);
        if track {
            e.set_tracking("a", "2026-01-01T00:00:00Z");
        }
        e.apply(Edit::InsertText {
            pos: pos(0),
            text: "XY".into(),
        })
        .unwrap();
        assert_eq!(shape(&e), "*XYあいう", "{track}");
        e.apply(Edit::SplitParagraph { pos: pos(1) }).unwrap();
        assert_eq!(shape(&e), "*X", "{track}");
    }
    // 画像だけの段落に打っても、画像のランは増えない
    let mut e = Editor::new(Document::new_blank());
    e.insert_image(pos(0), "png", vec![1], 1, 1).unwrap();
    e.apply(Edit::InsertText {
        pos: pos(0),
        text: "XY".into(),
    })
    .unwrap();
    assert_eq!(shape(&e), "*XY");
    let img = |r: &Run| r.new_image.is_some() && !r.text.is_empty();
    assert!(matches!(&e.document().body[0], Block::Paragraph(p) if !p.runs.iter().any(img)));
}

#[test]
fn replacing_around_an_inserted_image_keeps_it() {
    for (needle, want) in [("あい", "*Zう"), ("いう", "あ*Z"), ("う", "あ*いZ")] {
        let mut e = with_image(1);
        e.replace_all(needle, "Z", &Default::default()).unwrap();
        assert_eq!(shape(&e), want, "{needle}");
    }
    let mut e = with_image(3);
    e.replace_all("あ", "Z", &Default::default()).unwrap();
    assert_eq!(shape(&e), "Zいう*");
}

#[test]
fn cut_and_paste_does_not_copy_an_image_that_stays() {
    for (from, to) in [(1, 2), (0, 1), (0, 3), (0, 2)] {
        let mut e = with_image(1);
        let clip = e.cut(pos(from), pos(to)).unwrap();
        e.paste(pos(from), &clip).unwrap();
        assert_eq!(shape(&e).matches('*').count(), 1, "{from}..{to}");
    }
}
