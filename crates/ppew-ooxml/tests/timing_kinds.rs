//! SL-M9-8: 動作の要素から種類・開始・トリガーを読む（D-029・D-030）。見本は自作の3つ。
#![allow(clippy::disallowed_methods)]

mod common;

use ppew_core::model::EffectStart::{AfterPrevious, OnClick, WithPrevious};
use ppew_core::model::{Direction, EffectClass, EffectKind};
use ppew_core::package::{Limits, open_package};
use ppew_ooxml::load_presentation;

#[test]
fn timing_kinds_effects_fixture() {
    use EffectClass::{Emphasis as Em, Entrance as En, Exit as Ex, Path};
    let pkg = open_package(
        common::fixture("animation_effects.pptx"),
        &Limits::default(),
    )
    .unwrap();
    let p = load_presentation(&pkg).unwrap();
    let scale = EffectKind::Scale {
        by_x: 150000,
        by_y: 150000,
    };
    let spin = EffectKind::Spin { by: 5400000 };
    let appear = EffectKind::Appear;
    let blinds = EffectKind::Other(0); // filter="blinds(...)" は確認済みの値ではない
    let color = EffectKind::ColorChange;
    let want: [Vec<(u32, EffectClass, EffectKind)>; 4] = [
        vec![
            (2, En, appear),
            (3, En, blinds),
            (4, En, scale),
            (5, En, spin),
            (6, En, color),
        ],
        vec![
            (2, Ex, appear),
            (3, Ex, blinds),
            (4, Ex, scale),
            (5, Ex, spin),
            (6, Ex, color),
        ],
        vec![
            (2, Em, scale),
            (3, Em, spin),
            (4, Em, color),
            (5, Em, appear),
        ],
        vec![(2, Path, EffectKind::Motion)],
    ];
    assert_eq!(p.slides.len(), 4);
    for (slide, want) in p.slides.iter().zip(want) {
        assert!(
            slide
                .animation
                .iter()
                .all(|s| s.trigger_shape.is_none() && s.on_click)
        );
        let got: Vec<_> = slide
            .animation
            .iter()
            .flat_map(|s| s.effects.iter())
            .map(|e| {
                assert_eq!(e.start, OnClick);
                assert_eq!(e.preset, None);
                (e.shape_id, e.class, e.kind)
            })
            .collect();
        assert_eq!(got, want);
    }
    let e = &p.slides[3].animation[0].effects[0];
    assert_eq!(e.motion_path.as_deref(), Some("M 0 0 L 0.25 0 E"));
    assert_eq!(e.duration_ms, 500);
    assert!(p.slides[0].animation[0].effects[0].motion_path.is_none());
}

#[test]
fn timing_kinds_triggers_fixture() {
    let pkg = open_package(
        common::fixture("animation_triggers.pptx"),
        &Limits::default(),
    )
    .unwrap();
    let p = load_presentation(&pkg).unwrap();
    let steps = &p.slides[0].animation;
    assert_eq!(steps.len(), 2);
    let got: Vec<_> = steps[0]
        .effects
        .iter()
        .map(|e| (e.shape_id, e.start, e.delay_ms, e.kind))
        .collect();
    assert_eq!(
        got,
        vec![
            (2, OnClick, 0, EffectKind::Appear),
            (3, WithPrevious, 0, EffectKind::Appear),
            (4, AfterPrevious, 500, EffectKind::Appear),
        ]
    );
    assert_eq!(steps[0].trigger_shape, None);
    let trig = &steps[1];
    assert_eq!(trig.trigger_shape, Some(5));
    assert_eq!(trig.effects.len(), 1);
    let e = &trig.effects[0];
    assert_eq!((e.shape_id, e.class), (6, EffectClass::Emphasis));
    assert_eq!(
        e.kind,
        EffectKind::Scale {
            by_x: 150000,
            by_y: 150000
        }
    );
}

/// 既存の見本（presetID あり）: start・preset を読み、presetID 2 は FlyIn のまま。
#[test]
fn timing_kinds_preset_fixture() {
    let pkg = open_package(common::fixture("animation.pptx"), &Limits::default()).unwrap();
    let p = load_presentation(&pkg).unwrap();
    let e = &p.slides[0].animation[0].effects[1];
    assert_eq!(e.kind, EffectKind::FlyIn(Direction::Left));
    assert_eq!(e.start, WithPrevious);
    let pr = e.preset.unwrap();
    assert_eq!((pr.id, pr.subtype), (2, 8));
}
