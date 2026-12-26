//! 検索の当たりの強調（ppew_core::layout::highlight_hits、M6-T02）のテスト。同梱フォントだけを使う。
//! スナップショットは `tests/snapshots/layout_highlight.txt`。作り直すときは `PPEW_UPDATE_SNAPSHOTS=1`。
#![allow(clippy::disallowed_methods)]

mod common;
use common::{check_snapshot, summarize};

use ppew_core::display_list::{Affine, DisplayItem, DisplayList, Size};
use ppew_core::edit::{ShapeAddr, TextTarget};
use ppew_core::layout::{
    FontSystem, HIGHLIGHT_CURRENT, HIGHLIGHT_OTHER, highlight_hits, layout_slide, mul,
};
use ppew_core::model::*;
use ppew_core::search::{ChartLabel, Hit, Place, find};

const SLIDE: (Emu, Emu) = (Emu(12_192_000), Emu(6_858_000));

fn pt(v: f32) -> Emu {
    Emu((v * Emu::PER_POINT as f32) as i64)
}

fn tf(x: f32, y: f32, w: f32, h: f32) -> Transform {
    Transform {
        rect: Rect {
            x: pt(x),
            y: pt(y),
            width: pt(w),
            height: pt(h),
        },
        ..Transform::default()
    }
}

fn shape(transform: Transform, kind: ShapeKind) -> Shape {
    Shape {
        id: 1,
        name: String::new(),
        transform,
        kind,
        source: SourceRef::default(),
        inherited: false,
        hyperlink: None,
        placeholder: None,
    }
}

fn body(text: &str) -> TextBody {
    let props = RunProps {
        latin_font: "Noto Sans JP".into(),
        east_asian_font: "Noto Sans JP".into(),
        size: 1800,
        ..RunProps::default()
    };
    TextBody {
        insets: [Emu(91_440), Emu(45_720), Emu(91_440), Emu(45_720)],
        wrap: true,
        paragraphs: vec![Paragraph {
            line_spacing: 1.0,
            runs: vec![Run {
                text: text.into(),
                props: props.clone(),
            }],
            end_props: props,
            ..Paragraph::default()
        }],
        ..TextBody::default()
    }
}

fn text_shape(t: Transform, text: &str) -> Shape {
    shape(
        t,
        ShapeKind::Geometry(Geometry {
            preset: Some("rect".into()),
            text: Some(body(text)),
            ..Geometry::default()
        }),
    )
}

fn cell(text: &str) -> TableCell {
    TableCell {
        text: body(text),
        grid_span: 1,
        row_span: 1,
        ..TableCell::default()
    }
}

/// 0 普通の枠に当たり2つ / 1 幅 90pt の枠（1行4文字）で折り返しをまたぐ当たり / 2 90度回転 /
/// 3 2分の1に縮めるグループの中 / 4 表の2行目のセル。
fn slide() -> Slide {
    let mut rotated = tf(500.0, 50.0, 200.0, 60.0);
    rotated.rotation = 90 * 60_000;
    Slide {
        shapes: vec![
            text_shape(tf(20.0, 20.0, 400.0, 60.0), "検索の当たり。もう一度検索。"),
            text_shape(tf(20.0, 100.0, 90.0, 200.0), "あいうえおかきくけこ"),
            text_shape(rotated, "回転した検索"),
            shape(
                tf(100.0, 320.0, 200.0, 100.0),
                ShapeKind::Group {
                    child_rect: Rect {
                        x: pt(0.0),
                        y: pt(0.0),
                        width: pt(400.0),
                        height: pt(200.0),
                    },
                    children: vec![text_shape(tf(0.0, 0.0, 400.0, 100.0), "グループの検索")],
                },
            ),
            shape(
                tf(500.0, 300.0, 300.0, 120.0),
                ShapeKind::Table(Table {
                    style: None,
                    band_row: false,
                    first_row: false,
                    column_widths: vec![pt(300.0)],
                    column_sources: vec![],
                    rows: vec![
                        TableRow {
                            height: pt(60.0),
                            source: None,
                            cells: vec![cell("見出し")],
                        },
                        TableRow {
                            height: pt(60.0),
                            source: None,
                            cells: vec![cell("表の検索")],
                        },
                    ],
                }),
            ),
        ],
        ..Slide::default()
    }
}

fn pres() -> Presentation {
    Presentation {
        slide_size: SLIDE,
        slides: vec![slide()],
        ..Presentation::default()
    }
}

/// 「検索」の当たり（5件）と、折り返しをまたぐ「うえおか」（1件）。
fn hits(p: &Presentation) -> Vec<Hit> {
    let mut h = find(p, "検索");
    h.extend(find(p, "うえおか"));
    h
}

fn run(p: &Presentation, hits: &[Hit], current: Option<usize>) -> Vec<DisplayItem> {
    let mut fonts = FontSystem::bundled_only();
    highlight_hits(&p.slides[0], 0, hits, current, &mut fonts)
}

fn rects(items: &[DisplayItem]) -> Vec<(f32, f32, f32, f32, Color)> {
    items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Highlight {
                origin,
                size,
                color,
            } => Some((origin.x, origin.y, size.width, size.height, *color)),
            _ => None,
        })
        .collect()
}

fn count(items: &[DisplayItem], c: Color) -> usize {
    rects(items).iter().filter(|r| r.4 == c).count()
}

#[test]
fn layout_highlight_snapshot() {
    let p = pres();
    let h = hits(&p);
    assert_eq!(h.len(), 6);
    let list = DisplayList {
        size: Size {
            width: 960.0,
            height: 540.0,
        },
        items: run(&p, &h, Some(1)),
        ..DisplayList::default()
    };
    check_snapshot("layout_highlight", &summarize(&list));
}

/// 折り返しをまたぐ当たりは行ごとに2つの矩形になり、2つ目は次の行の頭（左の余白 7.2pt）から始まる。
#[test]
fn layout_highlight_splits_wrapped_match_per_line() {
    let p = pres();
    let h = find(&p, "うえおか");
    let r = rects(&run(&p, &h, None));
    assert_eq!(r.len(), 2, "{r:?}");
    assert!(r[1].1 > r[0].1 + 10.0, "{r:?}");
    assert!((r[1].0 - 7.2).abs() < 0.01, "{r:?}");
    assert!(r.iter().all(|r| r.2 > 0.0 && r.3 > 0.0));
}

/// 今の当たりの番号: 最後の当たりちょうどなら1件だけ今の色、1つ超えなら今の色なし（矩形の数は同じ）。
#[test]
fn layout_highlight_current_index_bounds() {
    let p = pres();
    let h = hits(&p);
    let last = h.len() - 1;
    let at_last = run(&p, &h, Some(last));
    let over = run(&p, &h, Some(h.len()));
    let none = run(&p, &h, None);
    assert_eq!(count(&at_last, HIGHLIGHT_CURRENT), 2); // 最後は折り返しで2行
    assert_eq!(count(&over, HIGHLIGHT_CURRENT), 0);
    assert_eq!(rects(&over).len(), rects(&at_last).len());
    assert_eq!(rects(&over), rects(&none));
    assert_eq!(count(&none, HIGHLIGHT_OTHER), rects(&none).len());
    assert_ne!(HIGHLIGHT_CURRENT, HIGHLIGHT_OTHER);
}

fn text_hit(path: Vec<usize>, cell: Option<(usize, usize)>, range: std::ops::Range<usize>) -> Hit {
    Hit {
        slide: 0,
        place: Place::Text {
            target: TextTarget {
                shape: ShapeAddr { slide: 0, path },
                cell,
            },
            paragraph: 0,
        },
        range,
        editable: true,
    }
}

/// 範囲の終わり: 段落の長さちょうどと1バイト超えは同じ矩形（超えた分は切り詰め、落ちない）。
#[test]
fn layout_highlight_range_end_bounds() {
    let p = pres();
    let len = "回転した検索".len();
    let exact = rects(&run(&p, &[text_hit(vec![2], None, 0..len)], None));
    let over = rects(&run(&p, &[text_hit(vec![2], None, 0..len + 1)], None));
    assert_eq!(exact.len(), 1);
    assert_eq!(exact, over);
}

/// 描けない当たりは飛ばす: 別のスライド・グラフのラベル・無い図形・無いセル・セルの無い図形にセル指定。
#[test]
fn layout_highlight_skips_unplaceable_hits() {
    let p = pres();
    let mut other_slide = text_hit(vec![0], None, 0..3);
    other_slide.slide = 1;
    let chart = Hit {
        slide: 0,
        place: Place::ChartLabel {
            shape: ShapeAddr::top(0, 0),
            label: ChartLabel::Title,
        },
        range: 0..3,
        editable: false,
    };
    let bad = [
        other_slide,
        chart,
        text_hit(vec![9], None, 0..3),
        text_hit(vec![4], Some((2, 0)), 0..3),
        text_hit(vec![0], Some((0, 0)), 0..3),
        text_hit(vec![0, 0], None, 0..3),
    ];
    assert!(run(&p, &bad, Some(0)).is_empty());
    // 間に描けない当たりがあっても、描ける当たりは描き、今の当たりの番号は `hits` の通し番号のまま。
    let mixed = [bad[2].clone(), text_hit(vec![0], None, 0..3)];
    let items = run(&p, &mixed, Some(1));
    assert_eq!(count(&items, HIGHLIGHT_CURRENT), 1);
}

/// SmartArt（Diagram）の中の文字にも強調を描く（`find` が中に降りるのと同じ）。
#[test]
fn layout_highlight_inside_diagram() {
    let p = Presentation {
        slide_size: SLIDE,
        slides: vec![Slide {
            shapes: vec![shape(
                tf(100.0, 100.0, 300.0, 100.0),
                ShapeKind::Diagram {
                    children: vec![text_shape(tf(0.0, 0.0, 300.0, 100.0), "図の検索")],
                },
            )],
            ..Slide::default()
        }],
        ..Presentation::default()
    };
    let h = find(&p, "検索");
    assert_eq!(h.len(), 1);
    assert_eq!(rects(&run(&p, &h, Some(0))).len(), 1);
}

/// 各図形の文字の変換（グループ・回転・セル）が、描画の文字の変換と一致する。
#[test]
fn layout_highlight_transforms_match_text_layout() {
    let p = pres();
    let mut fonts = FontSystem::bundled_only();
    let list = layout_slide(&p.slides[0], SLIDE, &mut fonts);
    let mut stack = vec![Affine::IDENTITY];
    let mut glyph_tf = Vec::new();
    for item in &list.items {
        match item {
            DisplayItem::PushTransform(m) => {
                let top = *stack.last().unwrap();
                stack.push(mul(top, *m));
            }
            DisplayItem::PushClip(_) => stack.push(*stack.last().unwrap()),
            DisplayItem::Pop => {
                stack.pop();
            }
            DisplayItem::Glyphs { .. } => glyph_tf.push(*stack.last().unwrap()),
            _ => {}
        }
    }
    let h = hits(&p);
    let pushes: Vec<Affine> = run(&p, &h, None)
        .iter()
        .filter_map(|i| match i {
            DisplayItem::PushTransform(m) => Some(*m),
            _ => None,
        })
        .collect();
    assert_eq!(pushes.len(), 5); // 枠ごとに1回（同じ枠の当たり2つはまとめる）
    for m in pushes {
        assert!(
            glyph_tf
                .iter()
                .any(|g| g.0.iter().zip(m.0).all(|(a, b)| (a - b).abs() < 0.01)),
            "{m:?} not in {glyph_tf:?}"
        );
    }
}
