//! 文字の枠のカーソル・当たり判定・選択範囲・行移動（ppew_core::layout::TextBoxLayout、M3-T03）。
//! 同梱フォントだけを使い、座標はスナップショット（`tests/snapshots/text_edit_*.txt`）で固定する。
#![allow(clippy::disallowed_methods)]

#[allow(dead_code)] // 描画命令の要約は使わない
mod common;
use common::check_snapshot;
use std::fmt::Write as _;

use ppew_core::display_list::{Affine, DisplayItem, Point, Size};
use ppew_core::edit::TextPos;
use ppew_core::layout::{
    FontSystem, TextBoxLayout, TextRect, invert, layout_slide, layout_text_box, shape_affine,
    transform_point,
};
use ppew_core::model::*;

fn props(size_pt: u32) -> RunProps {
    RunProps {
        latin_font: "Noto Sans JP".into(),
        east_asian_font: "Noto Sans JP".into(),
        size: size_pt * 100,
        ..RunProps::default()
    }
}

fn para(text: &str) -> Paragraph {
    Paragraph {
        line_spacing: 1.0,
        runs: if text.is_empty() {
            vec![]
        } else {
            vec![Run {
                text: text.into(),
                props: props(20),
            }]
        },
        end_props: props(20),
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

const PARA3: &str = "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。";

/// 箇条書きの段落・空の段落・段落内の改行・折り返す日本語の4段落。
fn sample() -> TextBody {
    let mut bulleted = para("箇条書き");
    bulleted.bullet = Some(Bullet::Char("•".into()));
    bulleted.margin_left = Emu(285_750);
    bulleted.indent = Emu(-285_750);
    body(vec![
        bulleted,
        para(""),
        para("一行目\n二行目"),
        para(PARA3),
    ])
}

const SIZE: Size = Size {
    width: 200.0,
    height: 300.0,
};

fn lay(b: &TextBody) -> TextBoxLayout {
    let mut fonts = FontSystem::bundled_only();
    layout_text_box(&mut fonts, b, SIZE)
}

fn r(v: f32) -> String {
    let v = (v * 100.0).round() / 100.0;
    if v == 0.0 { "0".into() } else { format!("{v}") }
}

fn rect(t: &TextRect) -> String {
    format!("[{} {} {}x{}]", r(t.x), r(t.y), r(t.width), r(t.height))
}

fn pos(p: TextPos) -> String {
    format!("{}:{}", p.paragraph, p.offset)
}

/// 全段落の文字の境目。
fn boundaries(b: &TextBody) -> Vec<TextPos> {
    let mut out = Vec::new();
    for (i, p) in b.paragraphs.iter().enumerate() {
        let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
        for (k, _) in text.char_indices().chain([(text.len(), ' ')]) {
            out.push(TextPos {
                paragraph: i,
                offset: k,
            });
        }
    }
    out
}

#[test]
fn text_edit_caret_hit_test_snapshot() {
    let b = sample();
    let l = lay(&b);
    let mut s = String::new();
    for p in boundaries(&b) {
        let c = l.caret(p);
        let _ = writeln!(s, "{} {}", pos(p), rect(&c));
    }
    check_snapshot("text_edit_caret", &s);
}

#[test]
fn text_edit_hit_test_round_trips_every_caret() {
    let b = sample();
    let l = lay(&b);
    for p in boundaries(&b) {
        let c = l.caret(p);
        // 改行の直前は次の行の頭と同じ高さに出ないので、カーソルの少し右を突く。
        let hit = l.hit_test(Point {
            x: c.x + 0.5,
            y: c.y + c.height / 2.0,
        });
        // 折り返しの境目は「前の行の末尾」と「次の行の頭」が同じ位置（Downstream で次の行の頭）。
        assert_eq!(hit, p, "caret {c:?}");
    }
}

#[test]
fn text_edit_hit_test_outside_snaps_to_nearest() {
    let b = sample();
    let l = lay(&b);
    // 上の外は先頭の段落、下の外は最後の段落の末尾。
    assert_eq!(
        l.hit_test(Point { x: 0.0, y: -50.0 }),
        TextPos {
            paragraph: 0,
            offset: 0
        }
    );
    let last = b.paragraphs.len() - 1;
    let end = l.hit_test(Point {
        x: 1000.0,
        y: 1000.0,
    });
    assert_eq!(end.paragraph, last);
    assert_eq!(end.offset, l.paragraph_len(last));
    // 空の段落は位置 0。
    let c = l.caret(TextPos {
        paragraph: 1,
        offset: 0,
    });
    assert_eq!(
        l.hit_test(Point {
            x: 150.0,
            y: c.y + 1.0
        }),
        TextPos {
            paragraph: 1,
            offset: 0
        }
    );
}

#[test]
fn text_edit_selection_and_line_moves_snapshot() {
    let b = sample();
    let l = lay(&b);
    let mut s = String::new();
    let sel = |a: (usize, usize), z: (usize, usize)| {
        l.selection_rects(
            TextPos {
                paragraph: a.0,
                offset: a.1,
            },
            TextPos {
                paragraph: z.0,
                offset: z.1,
            },
        )
    };
    for (a, z) in [
        ((0, 3), (0, 9)),   // 1段落の中
        ((0, 6), (3, 12)),  // 段落をまたぐ（空の段落・改行を含む）
        ((3, 12), (0, 6)),  // 逆向きでも同じ
        ((2, 0), (2, 0)),   // 空の選択
        ((3, 0), (3, 999)), // 範囲外は末尾まで
    ] {
        let rects: Vec<String> = sel(a, z).iter().map(rect).collect();
        let _ = writeln!(s, "sel {a:?}-{z:?}: {}", rects.join(" "));
    }
    // 下へ順に動かし、横位置を保つ。
    let mut p = TextPos {
        paragraph: 0,
        offset: 6,
    };
    let mut x = None;
    for _ in 0..9 {
        let (np, nx) = l.move_lines(p, 1, x);
        let _ = writeln!(s, "down {} -> {} x={}", pos(p), pos(np), r(nx));
        p = np;
        x = Some(nx);
    }
    for _ in 0..9 {
        let (np, nx) = l.move_lines(p, -1, x);
        let _ = writeln!(s, "up {} -> {} x={}", pos(p), pos(np), r(nx));
        p = np;
        x = Some(nx);
    }
    check_snapshot("text_edit_selection", &s);
}

#[test]
fn text_edit_selection_equals_rects_across_order() {
    let l = lay(&sample());
    let a = TextPos {
        paragraph: 0,
        offset: 6,
    };
    let z = TextPos {
        paragraph: 3,
        offset: 12,
    };
    assert_eq!(l.selection_rects(a, z), l.selection_rects(z, a));
    assert!(l.selection_rects(a, a).is_empty());
}

#[test]
fn text_edit_autofit_shrinks_caret_advance() {
    let mut b = body(vec![para("あいう")]);
    let full = lay(&b);
    b.autofit = AutoFit::Shrink {
        font_scale: 0.5,
        line_spacing_reduction: 0.0,
    };
    let half = lay(&b);
    let at = |l: &TextBoxLayout, k| {
        l.caret(TextPos {
            paragraph: 0,
            offset: k,
        })
    };
    let w_full = at(&full, 9).x - at(&full, 0).x;
    let w_half = at(&half, 9).x - at(&half, 0).x;
    assert!(
        (w_full - 60.0).abs() < 0.5,
        "20pt の全角3文字 = 60pt: {w_full}"
    );
    assert!((w_half - w_full / 2.0).abs() < 0.5, "{w_half} vs {w_full}");
    assert!((at(&half, 0).height - at(&full, 0).height / 2.0).abs() < 0.5);
}

/// カーソルの横位置は、描いたグリフの位置（layout_slide の結果）と一致する。
#[test]
fn text_edit_caret_matches_drawn_glyphs() {
    let b = sample();
    let l = lay(&b);
    let slide = Slide {
        shapes: vec![Shape {
            id: 1,
            name: String::new(),
            transform: Transform {
                rect: Rect {
                    x: Emu(0),
                    y: Emu(0),
                    width: Emu((SIZE.width * 12_700.0) as i64),
                    height: Emu((SIZE.height * 12_700.0) as i64),
                },
                ..Transform::default()
            },
            kind: ShapeKind::Geometry(Geometry {
                preset: Some("rect".into()),
                text: Some(b.clone()),
                ..Geometry::default()
            }),
            source: SourceRef::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }],
        ..Slide::default()
    };
    let mut fonts = FontSystem::bundled_only();
    let list = layout_slide(&slide, (Emu(12_192_000), Emu(6_858_000)), &mut fonts);
    // 最後の段落（折り返す日本語）の各グリフの左端 = その文字の前のカーソル。
    let glyphs = list.items.iter().filter_map(|it| match it {
        DisplayItem::Glyphs {
            origin,
            text,
            glyphs,
            ..
        } if PARA3.contains(text.as_str()) && !text.is_empty() => {
            Some((*origin, text.clone(), glyphs.clone()))
        }
        _ => None,
    });
    let mut checked = 0;
    let glyphs: Vec<_> = glyphs.collect();
    assert!(
        glyphs.len() >= 4,
        "{:?}",
        glyphs.iter().map(|g| &g.1).collect::<Vec<_>>()
    );
    for (origin, text, gs) in glyphs {
        let base = PARA3.find(&text).unwrap_or(0);
        for g in gs.iter().skip(1) {
            let c = l.caret(TextPos {
                paragraph: 3,
                offset: base + g.text_range.start,
            });
            assert!((c.x - (origin.x + g.x)).abs() < 0.01, "{c:?} vs {}", g.x);
            checked += 1;
        }
    }
    assert!(checked > 10);
}

/// 回転した図形の上の点を、逆変換で文字の枠の座標に戻せる。
#[test]
fn text_edit_invert_shape_transform() {
    let t = Transform {
        rect: Rect {
            x: Emu(1_270_000),
            y: Emu(635_000),
            width: Emu(2_540_000),
            height: Emu(1_270_000),
        },
        rotation: 30 * 60_000,
        flip_h: false,
        flip_v: true,
    };
    let a = shape_affine(&t, false);
    let inv = invert(a).unwrap();
    let p = Point { x: 12.5, y: 40.0 };
    let back = transform_point(inv, transform_point(a, p));
    assert!((back.x - p.x).abs() < 1e-3 && (back.y - p.y).abs() < 1e-3);
    assert!(invert(Affine([0.0; 6])).is_none());
}

/// 拡大・傾きのある変換（行列式が ±1 でない）も逆にでき、行列式がちょうど EPSILON ならまだ逆にする。
#[test]
fn text_edit_invert_general_affine() {
    let a = Affine([2.0, 0.5, 0.3, 4.0, 10.0, 20.0]);
    let inv = invert(a).unwrap();
    for p in [Point { x: 12.5, y: 40.0 }, Point { x: -3.0, y: 7.0 }] {
        let back = transform_point(inv, transform_point(a, p));
        assert!((back.x - p.x).abs() < 1e-3 && (back.y - p.y).abs() < 1e-3);
    }
    assert!(invert(Affine([f32::EPSILON, 0.0, 0.0, 1.0, 0.0, 0.0])).is_some());
}

/// 段落の数と、段落の境目（段落後の間隔を含む）での当たり判定。
#[test]
fn text_edit_hit_test_paragraph_boundaries() {
    assert_eq!(lay(&sample()).paragraph_count(), 4);
    let mut first = para("あ");
    first.space_after = Emu(127_000); // 10pt
    let l = lay(&body(vec![first, para(""), para("い")]));
    let c0 = l.caret(TextPos::default());
    let at = |y| l.hit_test(Point { x: 0.0, y }).paragraph;
    // 段落後の間隔の中は前の段落。
    assert_eq!(at(c0.y + c0.height + 5.0), 0);
    // 空の段落の下端ちょうどは次の段落。
    let c1 = l.caret(TextPos {
        paragraph: 1,
        offset: 0,
    });
    assert_eq!(at(c1.y + c1.height), 2);
    assert_eq!(at(c1.y + c1.height - 0.01), 1);
}

/// 範囲外の段落は最後の段落に寄せ、段落が無い枠は左上の高さ 0。
#[test]
fn text_edit_caret_clamps_paragraph() {
    let b = sample();
    let l = lay(&b);
    let last = TextPos {
        paragraph: 3,
        offset: 6,
    };
    assert_eq!(
        l.caret(TextPos {
            paragraph: 99,
            offset: 6
        }),
        l.caret(last)
    );
    let empty = lay(&body(vec![]));
    assert_eq!(empty.paragraph_count(), 0);
    assert_eq!(
        empty.caret(TextPos::default()),
        TextRect {
            x: 7.2,
            y: 0.0,
            width: 0.0,
            height: 0.0
        }
    );
}
