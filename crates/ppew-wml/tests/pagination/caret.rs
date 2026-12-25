//! キャレット・クリック位置・選択範囲（WR-M3-11b-2a）。
//! A4・余白 30mm（85.05pt）、10pt の全角は幅 10pt。
use ppew_core::display_list::DisplayItem;
use ppew_core::layout::TextRect;
use ppew_wml::edit::Pos;
use ppew_wml::model::{Block, Document, Paragraph, RevisionKind, RevisionMark, Run, Table};
use ppew_wml::page_display::{BodyLayout, layout_body_view, page_display, paginate_body};
use ppew_wml::pagination::{CaretMap, LaidPage};
use ppew_wml::revisions::RevisionView;

fn para(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        runs: vec![Run {
            text: text.into(),
            size: Some(20),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

fn lay(body: Vec<Block>) -> (Document, BodyLayout, Vec<LaidPage>) {
    let mut d = Document::new_blank();
    d.body = body;
    let b = layout_body_view(&d, false, RevisionView::AllMarkup);
    let l = paginate_body(&b);
    (d, b, l)
}

fn pos(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 0.01, "{a} != {b}");
}

fn check(r: TextRect, x: f32, y: f32, w: f32, h: f32) {
    close(r.x, x);
    close(r.y, y);
    close(r.width, w);
    close(r.height, h);
}

/// 1段落目の行の高さと、本文の左上。
fn metrics(b: &BodyLayout) -> (f32, f32, f32) {
    let h = b.glyphs[0].as_ref().expect("段落").para.heights[0];
    (b.geo.margins[3], b.geo.margins[0], h)
}

#[test]
fn caret_and_hit_match_drawn_glyphs() {
    let (d, b, l) = lay(vec![para("あいう"), para(""), para("えお")]);
    let m = CaretMap::new(&d, &b, &l, RevisionView::AllMarkup);
    let (x, y, h) = metrics(&b);
    // 描いた文字の原点と同じ左端。
    let origin = page_display(&b, &l[0])
        .items
        .iter()
        .find_map(|i| match i {
            DisplayItem::Glyphs { origin, .. } => Some(origin.x),
            _ => None,
        })
        .expect("文字");
    close(origin, x);
    let (page, r) = m.caret(pos(0, 2)).expect("位置");
    assert_eq!(page, 0);
    check(r, x + 20.0, y, 0.0, h);
    check(m.caret(pos(0, 3)).expect("末尾").1, x + 30.0, y, 0.0, h);
    // 空段落は行の頭。
    check(m.caret(pos(1, 0)).expect("空").1, x, y + h, 0.0, h);
    assert_eq!(m.hit(0, x + 14.0, y + 1.0), Some(pos(0, 1)));
    assert_eq!(m.hit(0, x + 16.0, y + 1.0), Some(pos(0, 2)));
    assert_eq!(m.hit(0, 500.0, y + 1.0), Some(pos(0, 3)));
    assert_eq!(m.hit(0, 200.0, y + h * 1.5), Some(pos(1, 0)));
    // 本文より下・左の余白は一番近い行。
    assert_eq!(m.hit(0, 0.0, 800.0), Some(pos(2, 0)));
    assert_eq!(m.hit(1, x, y), None);
}

#[test]
fn soft_wrap_and_line_break() {
    // 本文の幅 425.2pt → 1行 42 文字。
    let long = "あ".repeat(50);
    let (d, b, l) = lay(vec![para(&long), para("かき\nくけ\n")]);
    let m = CaretMap::new(&d, &b, &l, RevisionView::AllMarkup);
    let (x, y, h) = metrics(&b);
    check(m.caret(pos(0, 42)).expect("折返し").1, x, y + h, 0.0, h);
    assert_eq!(m.hit(0, x + 21.0, y + h * 1.5), Some(pos(0, 44)));
    // 改行の手前は1行目の末尾、後ろは2行目の頭。
    check(
        m.caret(pos(1, 2)).expect("改行前").1,
        x + 20.0,
        y + h * 2.0,
        0.0,
        h,
    );
    check(
        m.caret(pos(1, 3)).expect("改行後").1,
        x,
        y + h * 3.0,
        0.0,
        h,
    );
    check(
        m.caret(pos(1, 6)).expect("末尾の改行後").1,
        x,
        y + h * 4.0,
        0.0,
        h,
    );
    assert_eq!(m.hit(0, 500.0, y + h * 2.5), Some(pos(1, 2)));
    assert_eq!(m.hit(0, 500.0, y + h * 3.5), Some(pos(1, 5)));
    assert_eq!(m.hit(0, 500.0, y + h * 4.5), Some(pos(1, 6)));
}

#[test]
fn selection_across_paragraphs_and_pages() {
    let (d, b, l) = lay((0..80).map(|_| para("あいう")).collect());
    let m = CaretMap::new(&d, &b, &l, RevisionView::AllMarkup);
    let (x, y, h) = metrics(&b);
    assert!(l.len() >= 2);
    let first = (0..80)
        .find(|&i| m.caret(pos(i, 0)).expect("位置").0 == 1)
        .expect("2ページ目");
    check(m.caret(pos(first, 1)).expect("位置").1, x + 10.0, y, 0.0, h);
    assert_eq!(m.hit(1, x + 9.0, y + 1.0), Some(pos(first, 1)));
    // 逆順で渡しても同じ。
    let r = m.selection_rects(pos(first, 2), pos(first - 1, 1));
    assert_eq!(r, m.selection_rects(pos(first - 1, 1), pos(first, 2)));
    assert_eq!(r.len(), 3);
    assert_eq!((r[0].0, r[1].0, r[2].0), (0, 0, 1));
    let prev_y = y + h * (first - 1) as f32;
    check(r[0].1, x + 10.0, prev_y, 20.0, h);
    check(r[1].1, x + 30.0, prev_y, h * 0.25, h);
    check(r[2].1, x, y, 20.0, h);
    assert!(m.selection_rects(pos(0, 1), pos(0, 1)).is_empty());
}

#[test]
fn table_is_skipped_and_deleted_text_keeps_offsets() {
    let mut p = para("あい");
    if let Block::Paragraph(p) = &mut p {
        p.revisions = vec![RevisionMark {
            id: 1,
            kind: RevisionKind::Delete,
            author: "a".into(),
            date: String::new(),
            start: 1,
            end: 1,
            text: "xy".into(),
            old_format: None,
            old_style: None,
        }];
    }
    let (d, b, l) = lay(vec![Block::Table(Table::default()), p]);
    let m = CaretMap::new(&d, &b, &l, RevisionView::AllMarkup);
    assert!(m.caret(pos(0, 0)).is_none());
    // 表示は「あxyい」。位置 1 は消された文字の後ろ（「い」の手前）。
    let end = m.caret(pos(1, 2)).expect("末尾").1.x;
    let before_i = m.caret(pos(1, 1)).expect("い の手前").1;
    close(end - before_i.x, 10.0);
    assert!(before_i.x - b.geo.margins[3] > 11.0);
    assert_eq!(m.hit(0, before_i.x, before_i.y + 1.0), Some(pos(1, 1)));
}
