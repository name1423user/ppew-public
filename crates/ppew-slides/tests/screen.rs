//! 新しい画面が使う中身の確かめ（文字の太さ、段落のそろえの保存）。
#![allow(clippy::disallowed_methods)]

use std::path::Path;

use ppew_core::display_list::DisplayItem;
use ppew_core::edit::{History, ShapeAddr, TextTarget, text_body};
use ppew_core::layout::{FontSystem, layout_slide};
use ppew_core::model::{
    Align, Emu, Geometry, Paragraph, Rect, Run, RunProps, Shape, ShapeKind, Slide, SourceRef,
    TextBody, Transform,
};

/// 同梱の Noto（可変フォント、既定が 100）で、ふつうの文字は 400、太字は 700 の軸を画面に渡す。
#[test]
fn slide_text_passes_variable_weight() {
    let run = |bold| Run {
        text: "文字".into(),
        props: RunProps {
            east_asian_font: "Noto Sans JP".into(),
            latin_font: "Noto Sans JP".into(),
            size: 2000,
            bold,
            ..RunProps::default()
        },
    };
    let emu = |pt: i64| Emu(pt * 12_700);
    let slide = Slide {
        shapes: vec![Shape {
            id: 1,
            name: String::new(),
            transform: Transform {
                rect: Rect {
                    x: emu(0),
                    y: emu(0),
                    width: emu(400),
                    height: emu(200),
                },
                ..Transform::default()
            },
            kind: ShapeKind::Geometry(Geometry {
                text: Some(TextBody {
                    paragraphs: [false, true]
                        .map(|bold| Paragraph {
                            runs: vec![run(bold)],
                            ..Paragraph::default()
                        })
                        .into(),
                    ..TextBody::default()
                }),
                ..Geometry::default()
            }),
            source: SourceRef::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }],
        ..Slide::default()
    };
    let list = layout_slide(&slide, (emu(960), emu(540)), &mut FontSystem::new());
    let weights: Vec<f32> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { variations, .. } => variations
                .iter()
                .find(|(tag, _)| tag == b"wght")
                .map(|(_, v)| *v),
            _ => None,
        })
        .collect();
    assert_eq!(weights, [400.0, 700.0]);
}

/// 段落のそろえは保存して開き直しても残る。
#[test]
fn text_align_survives_save() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/basic.pptx");
    let (base, pkg, _) = ppew_slides::open::load_presentation(&src).unwrap();
    let pkg = pkg.unwrap();
    let target = base
        .slides
        .iter()
        .enumerate()
        .flat_map(|(s, slide)| {
            (0..slide.shapes.len()).map(move |i| TextTarget {
                shape: ShapeAddr::top(s, i),
                cell: None,
            })
        })
        .find(|t| text_body(&base, t).is_some_and(|b| !b.paragraphs.is_empty()))
        .unwrap();
    let mut pres = base.clone();
    let ops = ppew_slides::text_editing::align_ops(&pres, &target, 0..usize::MAX, Align::Right);
    assert!(!ops.is_empty());
    History::new().apply_group(&mut pres, ops).unwrap();
    assert!(
        ppew_slides::text_editing::align_ops(&pres, &target, 0..usize::MAX, Align::Right)
            .is_empty()
    );
    let out = std::env::temp_dir().join(format!("ppew-align-{}.pptx", std::process::id()));
    ppew_ooxml::save_presentation(&pkg, &base, &pres, &out, ppew_ui::files::Existing::Own).unwrap();
    let (again, _, _) = ppew_slides::open::load_presentation(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let body = text_body(&again, &target).unwrap();
    assert!(body.paragraphs.iter().all(|p| p.align == Align::Right));
}

/// 「新しい資料を作る」の中身は、保存して開ける。
#[test]
fn blank_deck_saves_and_opens() {
    let out = std::env::temp_dir().join(format!("ppew-blank-{}.pptx", std::process::id()));
    let omitted = ppew_ooxml::save_presentation_new(
        &ppew_slides::slide_ops::blank_deck(),
        &out,
        ppew_ui::files::Existing::Own,
    )
    .unwrap();
    assert_eq!(omitted, 0);
    let (again, pkg, legacy) = ppew_slides::open::load_presentation(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    assert!(pkg.is_some() && !legacy);
    assert_eq!(again.slides.len(), 1);
    // 最初の枠（破線で出る）と、後から足すスライドのレイアウトの両方がある。
    assert_eq!(
        ppew_slides::selection_transform::empty_placeholders(&again.slides[0]).len(),
        2
    );
    assert!(again.layouts.len() > 1);
}
