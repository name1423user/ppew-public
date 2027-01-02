//! 配置の計算（ppew_core::layout）のテスト。端末のフォントに左右されないよう同梱フォントだけを使う。
//! スナップショットは `tests/snapshots/` にある。作り直すときは `PPEW_UPDATE_SNAPSHOTS=1` を付けて実行する。
#![allow(clippy::disallowed_methods)]

mod common;
use common::{check_snapshot, summarize};
use std::sync::Arc;

use ppew_core::display_list::{Affine, DisplayItem, DisplayList, Paint, PathEl, Point, Size};
use ppew_core::layout::{FontSystem, layout_slide, mul};
use ppew_core::model::*;

const SLIDE: (Emu, Emu) = (Emu(12_192_000), Emu(6_858_000)); // 16:9（960×540pt）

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

fn geom(preset: &str, fill: Option<Fill>, text: Option<TextBody>) -> ShapeKind {
    ShapeKind::Geometry(Geometry {
        preset: Some(preset.into()),
        fill,
        line: Some(Line {
            dash: Default::default(),
            color: Color::BLACK,
            width: Emu(12_700),
        }),
        text,
        ..Geometry::default()
    })
}

fn props(size_pt: u32) -> RunProps {
    RunProps {
        latin_font: "Noto Sans JP".into(),
        east_asian_font: "Noto Sans JP".into(),
        size: size_pt * 100,
        ..RunProps::default()
    }
}

fn para(text: &str, size_pt: u32) -> Paragraph {
    Paragraph {
        line_spacing: 1.0,
        runs: vec![Run {
            text: text.into(),
            props: props(size_pt),
        }],
        end_props: props(size_pt),
        ..Paragraph::default()
    }
}

fn body(paras: Vec<Paragraph>) -> TextBody {
    TextBody {
        insets: [Emu(91_440), Emu(45_720), Emu(91_440), Emu(45_720)],
        wrap: true,
        paragraphs: paras,
        ..TextBody::default()
    }
}

fn text_box(w: f32, h: f32, b: TextBody) -> Slide {
    Slide {
        shapes: vec![shape(tf(0.0, 0.0, w, h), geom("rect", None, Some(b)))],
        ..Slide::default()
    }
}

fn run(slide: &Slide) -> DisplayList {
    let mut fonts = FontSystem::bundled_only();
    layout_slide(slide, SLIDE, &mut fonts)
}

fn apply(m: Affine, p: Point) -> Point {
    let [a, b, c, d, e, f] = m.0;
    Point {
        x: a * p.x + c * p.y + e,
        y: b * p.x + d * p.y + f,
    }
}

/// 塗りのパスの点を、スライドの座標に直して返す（変換の入れ子をたどる）。
fn fill_points(list: &DisplayList) -> Vec<Vec<Point>> {
    let mut stack = vec![Affine::IDENTITY];
    let mut out = Vec::new();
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
            DisplayItem::Fill { path, .. } => {
                let m = *stack.last().unwrap();
                out.push(
                    path.0
                        .iter()
                        .filter_map(|el| match el {
                            PathEl::MoveTo(p) | PathEl::LineTo(p) => Some(apply(m, *p)),
                            _ => None,
                        })
                        .collect(),
                );
            }
            _ => {}
        }
    }
    out
}

fn glyph_items(
    list: &DisplayList,
) -> Vec<(&f32, &Point, &String, &Vec<ppew_core::display_list::Glyph>)> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs {
                size,
                origin,
                text,
                glyphs,
                ..
            } => Some((size, origin, text, glyphs)),
            _ => None,
        })
        .collect()
}

/// 各行の基準線の y（スライド座標ではなく、文字の枠の中）。
fn line_ys(list: &DisplayList) -> Vec<i32> {
    let mut ys: Vec<i32> = glyph_items(list)
        .iter()
        .flat_map(|(_, o, _, g)| g.iter().map(move |g| ((o.y + g.y) * 10.0).round() as i32))
        .collect();
    ys.sort();
    ys.dedup();
    ys
}

fn first_x(list: &DisplayList) -> f32 {
    let (_, o, _, g) = glyph_items(list)[0];
    o.x + g[0].x
}

fn sample_slide() -> Slide {
    let img = Image {
        part: "/ppt/media/image1.png".into(),
        data: Arc::from(&b"not-a-real-png"[..]),
    };
    let mut bullets = vec![
        para("見出しです", 28),
        para("項目その1", 18),
        para("項目その2", 18),
    ];
    bullets[0].align = Align::Center;
    bullets[0].runs[0].props.bold = true;
    for p in &mut bullets[1..] {
        p.bullet = Some(Bullet::Char("•".into()));
        p.margin_left = pt(20.0);
        p.indent = pt(-20.0);
        p.space_before = pt(6.0);
    }
    let mut rotated = tf(500.0, 50.0, 100.0, 50.0);
    rotated.rotation = 45 * 60_000;
    rotated.flip_h = true;
    let table = Table {
        style: None,
        band_row: false,
        first_row: false,
        column_widths: vec![pt(100.0), pt(100.0)],
        column_sources: vec![],
        rows: vec![
            TableRow {
                height: pt(30.0),
                source: None,
                cells: vec![
                    TableCell {
                        text: body(vec![para("A1", 12)]),
                        fill: Some(Fill::Solid(Color::rgb(220, 230, 240))),
                        // 左なし・上は太い赤・右と下は細い黒（辺ごとに引く）
                        borders: [
                            None,
                            Some(Line {
                                dash: Default::default(),
                                color: Color::rgb(200, 0, 0),
                                width: pt(3.0),
                            }),
                            Some(Line {
                                dash: Default::default(),
                                color: Color::BLACK,
                                width: pt(1.0),
                            }),
                            Some(Line {
                                dash: Default::default(),
                                color: Color::BLACK,
                                width: pt(1.0),
                            }),
                        ],
                        grid_span: 1,
                        row_span: 1,
                        merged: false,
                        ..TableCell::default()
                    },
                    TableCell {
                        text: body(vec![para("B1", 12)]),
                        ..TableCell::default()
                    },
                ],
            },
            TableRow {
                height: pt(30.0),
                source: None,
                cells: vec![
                    TableCell {
                        text: body(vec![para("結合", 12)]),
                        grid_span: 2,
                        ..TableCell::default()
                    },
                    TableCell {
                        merged: true,
                        ..TableCell::default()
                    },
                ],
            },
        ],
    };
    Slide {
        background: Some(Fill::Solid(Color::WHITE)),
        shapes: vec![
            shape(
                tf(40.0, 40.0, 400.0, 150.0),
                geom("rect", None, Some(body(bullets))),
            ),
            shape(
                tf(40.0, 220.0, 120.0, 80.0),
                geom(
                    "ellipse",
                    Some(Fill::LinearGradient {
                        stops: vec![(0, Color::rgb(255, 0, 0)), (100_000, Color::rgb(0, 0, 255))],
                        angle: 90 * 60_000,
                    }),
                    None,
                ),
            ),
            shape(
                rotated,
                geom("roundRect", Some(Fill::Solid(Color::rgb(0, 128, 0))), None),
            ),
            shape(
                tf(200.0, 220.0, 80.0, 60.0),
                geom("triangle", Some(Fill::Solid(Color::BLACK)), None),
            ),
            shape(
                tf(300.0, 220.0, 100.0, 0.0),
                geom("line", Some(Fill::Solid(Color::BLACK)), None),
            ),
            shape(
                tf(420.0, 220.0, 50.0, 50.0),
                geom("star5", Some(Fill::Solid(Color::BLACK)), None),
            ),
            shape(
                tf(600.0, 200.0, 100.0, 100.0),
                ShapeKind::Group {
                    child_rect: Rect {
                        x: Emu(0),
                        y: Emu(0),
                        width: pt(200.0),
                        height: pt(200.0),
                    },
                    children: vec![shape(
                        tf(100.0, 100.0, 100.0, 100.0),
                        geom("rect", Some(Fill::Solid(Color::BLACK)), None),
                    )],
                },
            ),
            shape(
                tf(40.0, 320.0, 100.0, 100.0),
                ShapeKind::Picture(Picture {
                    shown: None,
                    line: None,
                    descr: String::new(),
                    image: img.clone(),
                    crop: [10_000, 0, 10_000, 0],
                    shadow: Some(Shadow {
                        color: Color {
                            a: 100,
                            ..Color::BLACK
                        },
                        offset_x: pt(3.0),
                        offset_y: pt(4.0),
                        blur: pt(4.0),
                    }),
                    media: None,
                }),
            ),
            shape(tf(200.0, 320.0, 200.0, 60.0), ShapeKind::Table(table)),
            shape(
                tf(450.0, 320.0, 150.0, 100.0),
                ShapeKind::Chart(ChartRef {
                    part: "/ppt/charts/chart1.xml".into(),
                    chart: None,
                }),
            ),
            shape(
                tf(650.0, 320.0, 100.0, 100.0),
                ShapeKind::Unsupported {
                    fallback: Some(img),
                },
            ),
            shape(
                tf(800.0, 320.0, 100.0, 100.0),
                ShapeKind::Unsupported { fallback: None },
            ),
            shape(
                tf(40.0, 450.0, 200.0, 60.0),
                ShapeKind::Diagram {
                    children: vec![shape(
                        tf(10.0, 10.0, 80.0, 40.0),
                        geom("chevron", Some(Fill::Solid(Color::rgb(0, 0, 200))), None),
                    )],
                },
            ),
        ],
        ..Slide::default()
    }
}

#[test]
fn layout_snapshot_sample_slide() {
    let list = run(&sample_slide());
    // 同じ画像は1つにまとめる。フォントは同梱の1つだけ。
    assert_eq!(list.images.len(), 1);
    assert_eq!(list.fonts.len(), 1);
    check_snapshot("layout_sample_slide", &summarize(&list));
}

#[test]
fn layout_snapshot_is_deterministic() {
    let a = summarize(&run(&sample_slide()));
    let b = summarize(&run(&sample_slide()));
    assert_eq!(a, b);
}

// ---------- 性質のテスト ----------

#[test]
fn layout_rect_position_in_points() {
    let slide = Slide {
        shapes: vec![shape(
            tf(100.0, 50.0, 200.0, 80.0),
            geom("rect", Some(Fill::Solid(Color::BLACK)), None),
        )],
        ..Slide::default()
    };
    let list = run(&slide);
    assert_eq!(list.size.width, 960.0);
    assert_eq!(list.size.height, 540.0);
    let pts = &fill_points(&list)[0];
    let close = |p: Point, x: f32, y: f32| (p.x - x).abs() < 0.01 && (p.y - y).abs() < 0.01;
    assert!(close(pts[0], 100.0, 50.0), "{pts:?}");
    assert!(close(pts[2], 300.0, 130.0), "{pts:?}");
}

#[test]
fn layout_rotation_about_center() {
    let mut t = tf(100.0, 100.0, 100.0, 50.0);
    t.rotation = 90 * 60_000;
    let slide = Slide {
        shapes: vec![shape(
            t,
            geom("rect", Some(Fill::Solid(Color::BLACK)), None),
        )],
        ..Slide::default()
    };
    let pts = &fill_points(&run(&slide))[0];
    // 中心 (150,125) で時計回りに90度: 左上 (100,100) → (175,75)
    assert!(
        (pts[0].x - 175.0).abs() < 0.01 && (pts[0].y - 75.0).abs() < 0.01,
        "{pts:?}"
    );
}

#[test]
fn layout_flip_h_mirrors_shape_not_text() {
    let mut t = tf(0.0, 0.0, 100.0, 50.0);
    t.flip_h = true;
    let slide = Slide {
        shapes: vec![shape(
            t,
            geom(
                "triangle",
                Some(Fill::Solid(Color::BLACK)),
                Some(body(vec![para("A", 12)])),
            ),
        )],
        ..Slide::default()
    };
    let list = run(&slide);
    let pts = &fill_points(&list)[0];
    // 頂点（中央上）は反転しても中央、左下の点は右下へ。
    assert!((pts[1].x - 0.0).abs() < 0.01, "{pts:?}");
    // 文字側の変換は反転しない（a > 0）。
    let text_tf = list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::PushTransform(m) => Some(*m),
            _ => None,
        })
        .nth(1)
        .unwrap();
    assert!(text_tf.0[0] > 0.0);
}

#[test]
fn layout_group_maps_child_rect() {
    let slide = Slide {
        shapes: vec![shape(
            tf(100.0, 100.0, 100.0, 100.0),
            ShapeKind::Group {
                child_rect: Rect {
                    x: pt(1000.0),
                    y: pt(1000.0),
                    width: pt(200.0),
                    height: pt(200.0),
                },
                children: vec![shape(
                    tf(1100.0, 1100.0, 100.0, 100.0),
                    geom("rect", Some(Fill::Solid(Color::BLACK)), None),
                )],
            },
        )],
        ..Slide::default()
    };
    let pts = &fill_points(&run(&slide))[0];
    // 子の (1100,1100)-(1200,1200) は、グループの右下4分の1 (150,150)-(200,200) になる。
    assert!(
        (pts[0].x - 150.0).abs() < 0.01 && (pts[0].y - 150.0).abs() < 0.01,
        "{pts:?}"
    );
    assert!(
        (pts[2].x - 200.0).abs() < 0.01 && (pts[2].y - 200.0).abs() < 0.01,
        "{pts:?}"
    );
}

#[test]
fn layout_wrap_adds_lines() {
    let text = "The quick brown fox jumps over the lazy dog again and again";
    let wide = run(&text_box(900.0, 100.0, body(vec![para(text, 18)])));
    let narrow = run(&text_box(150.0, 100.0, body(vec![para(text, 18)])));
    assert_eq!(line_ys(&wide).len(), 1);
    assert!(line_ys(&narrow).len() > 2, "{:?}", line_ys(&narrow));
    let mut nowrap = body(vec![para(text, 18)]);
    nowrap.wrap = false;
    assert_eq!(line_ys(&run(&text_box(150.0, 100.0, nowrap))).len(), 1);
}

#[test]
fn layout_japanese_wraps_without_spaces() {
    let text = "日本語の文章は空白が無くても途中で折り返されなければならない。";
    let narrow = run(&text_box(150.0, 200.0, body(vec![para(text, 18)])));
    assert!(line_ys(&narrow).len() > 2);
    // 禁則: 行頭に句点が来ない。
    for (_, _, t, g) in glyph_items(&narrow) {
        let first = &t[g[0].text_range.clone()];
        assert_ne!(first, "。");
    }
}

#[test]
fn layout_center_alignment_shifts_x() {
    let left = run(&text_box(400.0, 100.0, body(vec![para("Hello", 18)])));
    let mut p = para("Hello", 18);
    p.align = Align::Center;
    let center = run(&text_box(400.0, 100.0, body(vec![p])));
    let mut p = para("Hello", 18);
    p.align = Align::Right;
    let right = run(&text_box(400.0, 100.0, body(vec![p])));
    assert!(first_x(&center) > first_x(&left) + 100.0);
    assert!(first_x(&right) > first_x(&center) + 100.0);
}

#[test]
fn layout_shrink_scales_font_size() {
    let normal = run(&text_box(400.0, 100.0, body(vec![para("Hello", 20)])));
    let mut b = body(vec![para("Hello", 20)]);
    b.autofit = AutoFit::Shrink {
        font_scale: 0.5,
        line_spacing_reduction: 0.2,
    };
    let shrunk = run(&text_box(400.0, 100.0, b));
    assert_eq!(*glyph_items(&normal)[0].0, 20.0);
    assert_eq!(*glyph_items(&shrunk)[0].0, 10.0);
}

#[test]
fn layout_vertical_anchor() {
    let y_of = |anchor| {
        let mut b = body(vec![para("Hello", 18)]);
        b.anchor = anchor;
        glyph_items(&run(&text_box(200.0, 300.0, b)))[0].1.y
    };
    let (top, mid, bottom) = (
        y_of(VerticalAnchor::Top),
        y_of(VerticalAnchor::Middle),
        y_of(VerticalAnchor::Bottom),
    );
    assert!(top < mid && mid < bottom, "{top} {mid} {bottom}");
    assert!(
        (top - 3.6).abs() < 0.01,
        "上の余白 45720 EMU = 3.6pt: {top}"
    );
}

#[test]
fn layout_line_spacing_and_space_before() {
    let two = |spacing: f32, before: f32| {
        let mut a = para("A", 18);
        let mut b = para("B", 18);
        a.line_spacing = spacing;
        b.line_spacing = spacing;
        b.space_before = pt(before);
        let ys = line_ys(&run(&text_box(200.0, 300.0, body(vec![a, b]))));
        (ys[1] - ys[0]) as f32 / 10.0
    };
    let single = two(1.0, 0.0);
    assert!(two(2.0, 0.0) > single * 1.5);
    assert!((two(1.0, 12.0) - single - 12.0).abs() < 0.2);
}

#[test]
fn layout_bullet_hangs_left_of_text() {
    let mut p = para("項目", 18);
    p.bullet = Some(Bullet::Char("•".into()));
    p.margin_left = pt(30.0);
    p.indent = pt(-30.0);
    let list = run(&text_box(300.0, 100.0, body(vec![p])));
    let items = glyph_items(&list);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].2, "•");
    assert_eq!(items[1].2, "項目");
    assert!((items[0].1.x - 7.2).abs() < 0.01); // 左の余白だけ
    assert!((items[1].1.x - 37.2).abs() < 0.01); // 余白 + marL
    // 記号と本文は同じ基準線。
    assert!((items[0].1.y + items[0].3[0].y - items[1].1.y - items[1].3[0].y).abs() < 0.01);
}

/// 文字の無い段落は記号を描かず番号も進めないが、高さと後ろの段落の位置は変わらない。
#[test]
fn layout_empty_paragraph_draws_no_bullet() {
    let mk = |t: &str| {
        let mut p = para(t, 18);
        p.bullet = Some(Bullet::AutoNumber {
            scheme: "arabicPeriod".into(),
            start_at: 1,
        });
        p
    };
    let draw = |paras| {
        let list = run(&text_box(300.0, 200.0, body(paras)));
        let items = glyph_items(&list);
        items
            .into_iter()
            .map(|i| (i.2.clone(), i.1.y))
            .collect::<Vec<_>>()
    };
    let gap = draw(vec![mk("a"), mk(""), mk("c")]);
    let texts: Vec<_> = gap.iter().map(|i| i.0.clone()).collect();
    assert_eq!(texts, ["1.", "a", "2.", "c"]);
    let full = draw(vec![mk("a"), mk("b"), mk("c")]);
    assert_eq!(gap[3].1, full[5].1);
    assert!(draw(vec![mk("")]).is_empty());
}

#[test]
fn layout_auto_number_bullets() {
    let mk = |t| {
        let mut p = para(t, 18);
        p.bullet = Some(Bullet::AutoNumber {
            scheme: "arabicPeriod".into(),
            start_at: 1,
        });
        p
    };
    let list = run(&text_box(
        300.0,
        200.0,
        body(vec![mk("a"), mk("b"), mk("c")]),
    ));
    let texts: Vec<_> = glyph_items(&list).iter().map(|i| i.2.clone()).collect();
    assert_eq!(texts, ["1.", "a", "2.", "b", "3.", "c"]);
}

#[test]
fn layout_japanese_glyphs_have_text_ranges() {
    let text = "日本語とEnglishの混在";
    let list = run(&text_box(400.0, 100.0, body(vec![para(text, 18)])));
    let items = glyph_items(&list);
    let joined: String = items.iter().map(|i| i.2.as_str()).collect();
    assert_eq!(joined, text);
    for (_, _, t, glyphs) in items {
        assert!(!glyphs.is_empty());
        for g in glyphs {
            assert_ne!(g.id, 0, "notdef が出ている");
            assert!(g.text_range.end <= t.len());
            assert!(t.is_char_boundary(g.text_range.start) && t.is_char_boundary(g.text_range.end));
            assert!(!g.text_range.is_empty());
        }
    }
}

#[test]
fn layout_style_bold_color_underline() {
    let mut p = para("Bold", 18);
    p.runs[0].props.bold = true;
    p.runs[0].props.underline = true;
    p.runs[0].props.color = Color::rgb(200, 0, 0);
    let list = run(&text_box(300.0, 100.0, body(vec![p])));
    let color = list.items.iter().find_map(|i| match i {
        DisplayItem::Glyphs { color, .. } => Some(*color),
        _ => None,
    });
    assert_eq!(color, Some(Color::rgb(200, 0, 0)));
    // 下線は文字の後に同じ色の塗りとして出る。
    let pos = list
        .items
        .iter()
        .position(|i| matches!(i, DisplayItem::Glyphs { .. }))
        .unwrap();
    assert!(matches!(
        &list.items[pos + 1],
        DisplayItem::Fill { paint: Paint::Solid(c), .. } if *c == Color::rgb(200, 0, 0)
    ));
}

#[test]
fn layout_font_substitution_is_reported() {
    let mut fonts = FontSystem::bundled_only();
    let mut p = para("abc", 18);
    p.runs[0].props.latin_font = "Calibri".into();
    p.runs[0].props.east_asian_font = "游ゴシック".into();
    let slide = text_box(300.0, 100.0, body(vec![p]));
    let list = layout_slide(&slide, SLIDE, &mut fonts);
    assert!(!glyph_items(&list).is_empty());
    let subs = fonts.substitutions();
    // Calibri は同梱の Carlito（同じ字幅）になる（D-194）。
    assert_eq!(subs.get("Calibri").map(String::as_str), Some("Carlito"));
    assert_eq!(
        subs.get("游ゴシック").map(String::as_str),
        Some("Noto Sans JP")
    );
    assert!(!subs.contains_key("Noto Sans JP"));
    // 元のモデルのフォント名は変えない（AC-019: 保存は元の名前のまま）。
    if let ShapeKind::Geometry(g) = &slide.shapes[0].kind {
        assert_eq!(
            g.text.as_ref().unwrap().paragraphs[0].runs[0]
                .props
                .latin_font,
            "Calibri"
        );
    }
}

#[test]
fn layout_empty_paragraph_takes_height() {
    let mut empty = para("", 18);
    empty.runs.clear();
    let ys_with = line_ys(&run(&text_box(
        200.0,
        300.0,
        body(vec![para("A", 18), empty, para("B", 18)]),
    )));
    let ys_without = line_ys(&run(&text_box(
        200.0,
        300.0,
        body(vec![para("A", 18), para("B", 18)]),
    )));
    assert!(ys_with[1] - ys_with[0] > ys_without[1] - ys_without[0] + 150);
}

#[test]
fn layout_bold_selects_variable_weight() {
    let mut p = para("太字", 20);
    p.runs[0].props.bold = true;
    let list = run(&text_box(200.0, 60.0, body(vec![p])));
    let weight = list.items.iter().find_map(|i| match i {
        DisplayItem::Glyphs { variations, .. } => variations
            .iter()
            .find(|(tag, _)| tag == b"wght")
            .map(|(_, v)| *v),
        _ => None,
    });
    assert_eq!(weight, Some(700.0), "可変フォントの wght 軸で太字を選ぶ");
}

#[test]
fn layout_snapshot_presets_and_connectors() {
    let black = || Some(Fill::Solid(Color::BLACK));
    let mut down = shape(tf(100.0, 0.0, 40.0, 80.0), geom("downArrow", black(), None));
    down.id = 2;
    let slide = Slide {
        shapes: vec![
            shape(tf(0.0, 0.0, 80.0, 40.0), geom("rightArrow", black(), None)),
            down,
            // コネクタは塗らない（線だけ）
            shape(
                tf(200.0, 0.0, 100.0, 50.0),
                geom("bentConnector3", black(), None),
            ),
        ],
        ..Slide::default()
    };
    let list = run(&slide);
    let pts = fill_points(&list);
    assert_eq!(pts.len(), 2, "コネクタが塗られています");
    // 右矢印の先は右端の中央、下矢印の先は下端の中央
    assert!(
        pts[0]
            .iter()
            .any(|p| (p.x - 80.0).abs() < 0.01 && (p.y - 20.0).abs() < 0.01)
    );
    assert!(
        pts[1]
            .iter()
            .any(|p| (p.x - 120.0).abs() < 0.01 && (p.y - 80.0).abs() < 0.01)
    );
    check_snapshot("layout_presets", &summarize(&list));
}

/// 字下げ・ぶら下げ・記号の基準線・番号（英字）・下線・行間・縮小・下寄せをまとめて固定する。
#[test]
fn layout_snapshot_text_details() {
    let mut paras = Vec::new();
    // 記号は marL+indent=20pt。小さい字の後に大きい字があり、記号は本文の基準線へ下がる。
    let mut p = para("小", 10);
    p.runs.push(Run {
        text: "大".into(),
        props: props(30),
    });
    p.bullet = Some(Bullet::Char("•".into()));
    p.margin_left = pt(30.0);
    p.indent = pt(-10.0);
    p.space_before = pt(6.0);
    p.space_after = pt(9.0);
    paras.push(p);
    // 正の字下げ: 本文は記号の幅だけ右から始まる。
    let mut p = para("字下げ", 18);
    p.bullet = Some(Bullet::Char("-".into()));
    p.indent = pt(10.0);
    paras.push(p);
    let num = |t: &str, scheme: &str, start_at: u32, level: u8| {
        let mut p = para(t, 12);
        p.bullet = Some(Bullet::AutoNumber {
            scheme: scheme.into(),
            start_at,
        });
        p.level = level;
        p
    };
    paras.push(num("z", "alphaLcParenR", 26, 0));
    paras.push(num("aa", "alphaLcParenR", 26, 0));
    paras.push(num("A", "alphaUcPeriod", 1, 0)); // 種類が変わると数え直す
    paras.push(num("A2", "alphaUcPeriod", 1, 1)); // レベルが変わると数え直す
    let mut p = para("番号なし", 12);
    p.level = 1; // レベル 1 の番号なしの段落は数えるのを止めない
    paras.push(p);
    paras.push(num("B2", "alphaUcPeriod", 1, 1));
    // 下線は行の途中のラン（行頭からずれた位置）に付ける。
    let mut p = para("Over", 18);
    p.runs.push(Run {
        text: "Under".into(),
        props: RunProps {
            underline: true,
            ..props(18)
        },
    });
    p.margin_left = pt(20.0);
    paras.push(p);
    let mut p = para("行間0", 12);
    p.line_spacing = 0.0; // 指定なし → 1.0
    paras.push(p);
    let mut p = para("折り返しのある長い段落の文章です。", 18);
    p.margin_left = pt(100.0);
    paras.push(p);
    let mut b = body(paras);
    b.anchor = VerticalAnchor::Bottom;
    b.autofit = AutoFit::Shrink {
        font_scale: 0.0, // 0 は縮小なし
        line_spacing_reduction: 0.1,
    };
    let list = run(&text_box(300.0, 600.0, b));
    check_snapshot("layout_text_details", &summarize(&list));
}

/// 合字の続きのクラスターも文字に含め、色違いの塊はそれぞれの文字だけを持つ。
#[test]
fn layout_glyph_text_covers_ligatures_and_color_runs() {
    let mut p = para("office ffi", 20);
    p.runs.push(Run {
        text: "ab".into(),
        props: RunProps {
            color: Color::rgb(200, 0, 0),
            ..props(20)
        },
    });
    let list = run(&text_box(400.0, 100.0, body(vec![p])));
    let texts: Vec<_> = glyph_items(&list).iter().map(|i| i.2.clone()).collect();
    assert_eq!(texts, ["office ffi", "ab"]);
}

/// アニメーションの途中の状態（入場 FlyIn・拡大 Zoom・軌跡）を、図形の位置・大きさに当てて固定する。
#[test]
fn animation_snapshot_midway() {
    use ppew_core::layout::animation::anim_state;
    let base = Rect {
        x: pt(100.0),
        y: pt(100.0),
        width: pt(200.0),
        height: pt(100.0),
    };
    let eff = |class, kind, path: Option<&str>| Effect {
        shape_id: 1,
        class,
        kind,
        start: EffectStart::OnClick,
        delay_ms: 0,
        duration_ms: 1000,
        motion_path: path.map(Into::into),
        preset: None,
    };
    let cases = [
        eff(
            EffectClass::Entrance,
            EffectKind::FlyIn(Direction::Left),
            None,
        ),
        eff(EffectClass::Entrance, EffectKind::Zoom, None),
        eff(
            EffectClass::Path,
            EffectKind::Motion,
            Some("M 0 0 L 0.25 0 L 0.25 0.25 E"),
        ),
    ];
    let mut shapes = Vec::new();
    for e in &cases {
        let s = anim_state(e, base, SLIDE, 500);
        // 中心を保って拡大縮小し、ずれを足す。
        let (w, h) = (
            (base.width.0 as f32 * s.scale_x) as i64,
            (base.height.0 as f32 * s.scale_y) as i64,
        );
        let r = Rect {
            x: Emu(base.x.0 + s.dx + (base.width.0 - w) / 2),
            y: Emu(base.y.0 + s.dy + (base.height.0 - h) / 2),
            width: Emu(w),
            height: Emu(h),
        };
        shapes.push(shape(
            Transform {
                rect: r,
                ..Transform::default()
            },
            geom("rect", Some(Fill::Solid(Color::rgb(0, 0, 200))), None),
        ));
    }
    let list = run(&Slide {
        shapes,
        ..Slide::default()
    });
    check_snapshot("layout_animation_midway", &summarize(&list));
}

#[test]
fn layout_picture_crop_origin_and_size() {
    let img = Image {
        part: "/ppt/media/image1.png".into(),
        data: Arc::from(&b"x"[..]),
    };
    let slide = Slide {
        shapes: vec![shape(
            tf(0.0, 0.0, 100.0, 50.0),
            ShapeKind::Picture(Picture {
                shown: None,
                line: None,
                descr: String::new(),
                image: img,
                crop: [20_000, 10_000, 30_000, 40_000],
                shadow: None,
                media: None,
            }),
        )],
        ..Slide::default()
    };
    let list = run(&slide);
    let (origin, size) = list
        .items
        .iter()
        .find_map(|i| match i {
            DisplayItem::Image { origin, size, .. } => Some((*origin, *size)),
            _ => None,
        })
        .expect("image item");
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert!(
        near(size.width, 100.0 / 0.5) && near(size.height, 50.0 / 0.5),
        "{size:?}"
    );
    assert!(
        near(origin.x, -0.2 * 200.0) && near(origin.y, -0.1 * 100.0),
        "{origin:?}"
    );
}

/// 破線は線の太さに比例した長さの `DashedStroke` になり、PDF にも書ける。
#[test]
fn dashed_line_becomes_dashed_stroke() {
    let shape = Shape {
        id: 1,
        name: String::new(),
        transform: Transform {
            rect: Rect {
                x: Emu(0),
                y: Emu(0),
                width: Emu(1_270_000),
                height: Emu(1_270_000),
            },
            ..Transform::default()
        },
        kind: ShapeKind::Geometry(Geometry {
            preset: Some("rect".into()),
            line: Some(Line {
                color: Color::BLACK,
                width: Emu(2 * Emu::PER_POINT),
                dash: Dash::Dash,
            }),
            ..Geometry::default()
        }),
        source: Default::default(),
        inherited: false,
        hyperlink: None,
        placeholder: None,
    };
    let list = run(&Slide {
        shapes: vec![shape],
        ..Slide::default()
    });
    assert!(list.items.iter().any(|i| matches!(
        i,
        DisplayItem::DashedStroke { dash, .. } if *dash == [8.0, 6.0]
    )));
    let pdf = ppew_core::pdf::render_pdf(std::slice::from_ref(&list));
    assert!(pdf.is_ok_and(|b| b.starts_with(b"%PDF")));
}

#[test]
fn geometry_shadow_is_offset_from_the_shape_not_transformed_twice() {
    let mut s = shape(
        tf(100.0, 200.0, 50.0, 40.0),
        geom("rect", Some(Fill::Solid(Color::BLACK)), None),
    );
    if let ShapeKind::Geometry(g) = &mut s.kind {
        g.shadow = Some(Shadow {
            color: Color::BLACK,
            offset_x: pt(3.0),
            offset_y: pt(4.0),
            blur: Emu(0),
        });
    }
    let list = run(&Slide {
        shapes: vec![s],
        ..Slide::default()
    });
    let mut stack = Vec::new();
    let mut origins = Vec::new();
    for item in &list.items {
        match item {
            DisplayItem::PushTransform(a) => stack.push(*a),
            DisplayItem::Pop => {
                stack.pop();
            }
            DisplayItem::Fill { .. } if !stack.is_empty() => {
                let [.., x, y] = stack
                    .iter()
                    .fold(Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), |m, a| mul(m, *a))
                    .0;
                origins.push((x, y));
            }
            _ => {}
        }
    }
    assert_eq!(origins, [(103.0, 204.0), (100.0, 200.0)]);
}

fn fills(list: &DisplayList) -> Vec<Vec<PathEl>> {
    list.items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Fill { path, .. } => Some(path.0.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn connector_tail_arrow_is_a_triangle_ending_at_the_line_end() {
    let g = ShapeKind::Geometry(Geometry {
        preset: Some("straightConnector1".into()),
        line: Some(Line {
            color: Color::BLACK,
            width: pt(2.0),
            dash: Dash::Solid,
        }),
        arrows: [
            None,
            Some(ArrowEnd {
                kind: ArrowKind::Triangle,
                width: 3,
                length: 3,
            }),
        ],
        ..Geometry::default()
    });
    let list = run(&Slide {
        shapes: vec![shape(tf(0.0, 0.0, 100.0, 0.0), g)],
        ..Slide::default()
    });
    let p = |x, y| Point { x, y };
    assert_eq!(
        fills(&list),
        [vec![
            PathEl::MoveTo(p(94.0, 3.0)),
            PathEl::LineTo(p(100.0, 0.0)),
            PathEl::LineTo(p(94.0, -3.0)),
            PathEl::Close,
        ]]
    );
}

#[test]
fn text_of_a_diamond_is_laid_out_in_its_inner_rectangle() {
    let ShapeKind::Geometry(g) = geom("diamond", None, None) else {
        unreachable!()
    };
    let (at, size) = ppew_core::layout::text_rect(
        &g,
        Size {
            width: 200.0,
            height: 100.0,
        },
    );
    assert_eq!(
        (at.x, at.y, size.width, size.height),
        (50.0, 25.0, 100.0, 50.0)
    );
}

#[test]
fn styled_table_header_is_filled_and_white_bold() {
    let cell = |text: &str| TableCell {
        text: TextBody {
            paragraphs: vec![Paragraph {
                line_spacing: 1.0,
                runs: vec![Run {
                    text: text.into(),
                    props: RunProps::default(),
                }],
                ..Paragraph::default()
            }],
            ..TextBody::default()
        },
        grid_span: 1,
        row_span: 1,
        ..TableCell::default()
    };
    let row = |text| TableRow {
        height: pt(20.0),
        cells: vec![cell(text)],
        source: None,
    };
    let accent = Color::rgb(10, 20, 30);
    let table = Table {
        column_widths: vec![pt(100.0)],
        rows: vec![row("見出し"), row("本文")],
        first_row: true,
        band_row: true,
        style: Some(TableStyle {
            accent,
            band: Color::rgb(1, 1, 1),
            base: Color::rgb(2, 2, 2),
            first_col: false,
            last_row: false,
        }),
        ..Table::default()
    };
    let head = ppew_core::layout::table_text(&table, 0, 0).unwrap();
    assert!(head.paragraphs[0].runs[0].props.bold);
    assert_eq!(
        head.paragraphs[0].runs[0].props.color,
        Color::rgb(255, 255, 255)
    );
    let body = ppew_core::layout::table_text(&table, 1, 0).unwrap();
    assert!(!body.paragraphs[0].runs[0].props.bold);
    let list = run(&Slide {
        shapes: vec![shape(tf(0.0, 0.0, 100.0, 40.0), ShapeKind::Table(table))],
        ..Slide::default()
    });
    let fills: Vec<Color> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Fill {
                paint: Paint::Solid(c),
                ..
            } => Some(*c),
            _ => None,
        })
        .collect();
    assert_eq!(fills, [accent, Color::rgb(1, 1, 1)]);
}

/// グループの拡大は線の太さと影に掛けない（PowerPoint と同じ）。
#[test]
fn group_scale_does_not_thicken_lines() {
    let slide = Slide {
        shapes: vec![shape(
            tf(0.0, 0.0, 100.0, 100.0),
            ShapeKind::Group {
                child_rect: Rect {
                    x: Emu(0),
                    y: Emu(0),
                    width: pt(10.0),
                    height: pt(10.0),
                },
                children: vec![shape(tf(0.0, 0.0, 10.0, 10.0), geom("rect", None, None))],
            },
        )],
        ..Slide::default()
    };
    let width = run(&slide).items.iter().find_map(|i| match i {
        DisplayItem::Stroke { width, .. } => Some(*width),
        _ => None,
    });
    assert!((width.unwrap() - 0.1).abs() < 1e-4, "{width:?}");
}

/// 中央・右揃えでは、箇条書きの記号が本文と一緒に動く。
#[test]
fn bullet_follows_aligned_text() {
    let gap = |align| {
        let mut p = para("項目", 18);
        p.bullet = Some(Bullet::Char("•".into()));
        p.margin_left = pt(30.0);
        p.indent = pt(-30.0);
        p.align = align;
        let list = run(&text_box(300.0, 100.0, body(vec![p])));
        let items = glyph_items(&list);
        (items[1].1.x + items[1].3[0].x) - items[0].1.x
    };
    for align in [Align::Center, Align::Right] {
        assert!((gap(align) - gap(Align::Left)).abs() < 0.01, "{align:?}");
    }
}

#[test]
fn flowchart_extract_is_a_triangle() {
    let slide = Slide {
        shapes: vec![shape(
            tf(0.0, 0.0, 10.0, 10.0),
            geom("flowChartExtract", Some(Fill::Solid(Color::BLACK)), None),
        )],
        ..Slide::default()
    };
    assert_eq!(fill_points(&run(&slide))[0].len(), 3);
}

#[test]
fn clipped_layout_clips_text_shapes_and_honors_fixed_line_height() {
    use ppew_core::display_list::{DisplayItem, PathEl, Point};
    use ppew_core::layout::{FontSystem, layout_slide_clipped};
    use ppew_core::model::*;

    let body = TextBody {
        anchor: VerticalAnchor::Top,
        wrap: false,
        paragraphs: vec![Paragraph {
            line_spacing_points: Some(Emu(Emu::PER_POINT * 20)),
            runs: vec![Run {
                text: "a\na".into(),
                props: RunProps {
                    size: 1000,
                    ..RunProps::default()
                },
            }],
            ..Paragraph::default()
        }],
        ..TextBody::default()
    };
    let at = |v: i64| Emu(Emu::PER_POINT * v);
    let slide = Slide {
        shapes: vec![Shape {
            id: 0,
            name: String::new(),
            transform: Transform {
                rect: Rect {
                    x: at(10),
                    y: at(20),
                    width: at(30),
                    height: at(40),
                },
                ..Transform::default()
            },
            kind: ShapeKind::Geometry(Geometry {
                preset: Some("rect".into()),
                text: Some(body),
                ..Geometry::default()
            }),
            source: Default::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }],
        ..Slide::default()
    };
    let list = layout_slide_clipped(&slide, (at(100), at(100)), &mut FontSystem::new());
    let DisplayItem::PushClip(path) = &list.items[0] else {
        panic!("{:?}", list.items)
    };
    assert_eq!(path.0[0], PathEl::MoveTo(Point { x: 10.0, y: 20.0 }));
    assert_eq!(path.0[2], PathEl::LineTo(Point { x: 40.0, y: 60.0 }));
    assert_eq!(list.items.last(), Some(&DisplayItem::Pop));
    let baselines: Vec<f32> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { origin, glyphs, .. } => Some(origin.y + glyphs[0].y),
            _ => None,
        })
        .collect();
    assert!(
        (baselines[1] - baselines[0] - 20.0).abs() < 0.01,
        "{baselines:?}"
    );
}

/// 212: 上付きは小さく上に、取り消し線は線が引かれる。
#[test]
fn superscript_and_strikethrough_are_drawn() {
    let span = |text: &str, props: RunProps| Run {
        text: text.into(),
        props,
    };
    let base = props(2000);
    let body = TextBody {
        paragraphs: vec![Paragraph {
            runs: vec![
                span("x", base.clone()),
                span(
                    "2",
                    RunProps {
                        baseline: 30_000,
                        ..base.clone()
                    },
                ),
                span(
                    "z",
                    RunProps {
                        strike: true,
                        ..base.clone()
                    },
                ),
            ],
            end_props: base,
            ..Paragraph::default()
        }],
        ..TextBody::default()
    };
    let list = run(&text_box(400.0, 100.0, body));
    let glyphs: Vec<(f32, f32)> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs {
                size,
                origin,
                glyphs,
                ..
            } => Some((*size, origin.y + glyphs[0].y)),
            _ => None,
        })
        .collect();
    assert!(glyphs[1].0 < glyphs[0].0, "{glyphs:?}");
    assert!(glyphs[1].1 < glyphs[0].1 - 5.0, "{glyphs:?}");
    let lines = list
        .items
        .iter()
        .filter(|i| matches!(i, DisplayItem::Fill { .. }))
        .count();
    assert_eq!(lines, 1);
}

#[test]
fn layout_shadow_fades_with_the_fill() {
    let faint = Color {
        a: 51,
        ..Color::rgb(255, 0, 0)
    };
    let mut kind = geom("rect", Some(Fill::Solid(faint)), None);
    if let ShapeKind::Geometry(g) = &mut kind {
        g.shadow = Some(Shadow {
            color: Color {
                a: 100,
                ..Color::BLACK
            },
            offset_x: pt(3.0),
            offset_y: pt(3.0),
            blur: Emu(0),
        });
    }
    let list = run(&Slide {
        shapes: vec![shape(tf(10.0, 10.0, 50.0, 50.0), kind)],
        ..Slide::default()
    });
    let alphas: Vec<u8> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Fill {
                paint: Paint::Solid(c),
                ..
            } => Some(c.a),
            _ => None,
        })
        .collect();
    assert!(alphas.contains(&20) && !alphas.contains(&100), "{alphas:?}");
}
