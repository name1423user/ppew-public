//! 段落を分けるときの元と画像の割り振り（WR-M5-1m: mutants の漏れ直し）。

use super::*;
use crate::model::{Image, ImagePlacement, Section, Wrap};

fn src(part: &str, index: usize) -> Source {
    Source {
        part: part.into(),
        index,
    }
}

fn run(part: &str, index: usize) -> Run {
    Run {
        source: src(part, index),
        ..Default::default()
    }
}

fn para(source: Source, runs: Vec<Run>) -> Paragraph {
    Paragraph {
        source,
        runs: runs.into(),
        ..Default::default()
    }
}

/// 2番目の段落にランの番号 2 の画像がある文書。
fn editor() -> Editor {
    let mut d = Document::new_blank();
    let mut second = para(src("d", 1), vec![]);
    second.images = vec![0];
    d.body = vec![
        Block::Paragraph(para(src("d", 0), vec![])),
        Block::Paragraph(second),
    ];
    d.images = vec![Image {
        crop: [0; 4],
        rel_id: None,
        wrap: Wrap::Inline,
        size: None,
        offset: None,
        part: None,
        placement: ImagePlacement::Inline,
        source: src("d", 2),
    }];
    Editor::new(d)
}

/// 画像が後ろの段落へ行ったか。
fn goes_last(last: Paragraph) -> bool {
    let mut first = para(src("d", 1), vec![]);
    first.images = vec![0];
    let mut last = last;
    editor().divide_images(&mut first, &mut last);
    assert_eq!(first.images.len() + last.images.len(), 1);
    !last.images.is_empty()
}

#[test]
fn images_follow_their_run() {
    // 移した印のあるラン
    assert!(goes_last(para(Source::default(), vec![run("d#1", 2)])));
    // 元の段落のままのラン
    assert!(goes_last(para(src("d", 1), vec![run("d", 2)])));
    // 元の段落でない所の、同じ番号のラン
    assert!(!goes_last(para(Source::default(), vec![run("d", 2)])));
}

#[test]
fn split_keeps_the_source_unless_it_ends_a_section() {
    let mut e = editor();
    e.doc.sections = vec![Section {
        source: src("d", 9),
        ..Default::default()
    }];
    let mut first = para(src("d", 0), vec![run("d", 0)]);
    let mut last = first.clone();
    e.divide_source(&mut first, &mut last);
    assert_eq!(first.source, src("d", 0));
    assert_eq!(last.source, Source::default());
}

#[test]
fn joined_markers_are_kept_once() {
    let marker = run("d#1", usize::MAX);
    let mut dst = vec![run("d", 0)];
    keep_joined(&mut dst, &[run("d", 1), marker.clone()]);
    keep_joined(&mut dst, std::slice::from_ref(&marker));
    assert_eq!(dst, [run("d", 0), marker]);
}

#[test]
fn select_all_takes_a_picture_only_last_paragraph() {
    let mut d = Document::new_blank();
    let text = Run {
        text: "あ".into(),
        ..Default::default()
    };
    let picture = Run {
        image: Some(0),
        ..Default::default()
    };
    d.body = vec![
        Block::Paragraph(para(Source::default(), vec![text])),
        Block::Paragraph(para(Source::default(), vec![picture])),
    ];
    let mut ed = Editor::new(d);
    let (from, to) = (
        Pos {
            block: 0,
            offset: 0,
        },
        Pos {
            block: 1,
            offset: 0,
        },
    );
    ed.apply(Edit::DeleteRange { from, to }).expect("delete");
    let [Block::Paragraph(p)] = &ed.document().body[..] else {
        panic!()
    };
    assert!(
        p.runs
            .iter()
            .all(|r| r.image.is_none() && r.text.is_empty())
    );
}
