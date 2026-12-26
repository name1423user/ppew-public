//! M2-T04: 画面切り替えとアニメーションの順番（AC-015）、動画のポスター画像と保存での保持（AC-016）。
//! 見本は `scripts/make_fixtures.py` の `animation()` が作る。
#![allow(clippy::disallowed_methods)]

mod common;

use ppew_core::model::{Direction, EffectClass, EffectKind, ShapeKind, Transition, TransitionKind};
use ppew_core::package::{Limits, open_package, open_package_bytes};
use ppew_ooxml::{PartChanges, load_presentation, save_unchanged_to_vec, save_with_changes_to_vec};

#[test]
fn timing_order_fixture() {
    let pkg = open_package(common::fixture("animation.pptx"), &Limits::default()).unwrap();
    let p = load_presentation(&pkg).unwrap();
    let kinds: Vec<_> = p
        .slides
        .iter()
        .map(|s| s.transition.clone().map(|t| t.kind))
        .collect();
    assert_eq!(
        kinds,
        vec![
            Some(TransitionKind::Fade),
            Some(TransitionKind::Push(Direction::Up)),
            Some(TransitionKind::Wipe(Direction::Right)),
        ]
    );
    assert_eq!(
        p.slides[0].transition,
        Some(Transition {
            kind: TransitionKind::Fade,
            duration_ms: 1000
        })
    );

    // 図形の id は並び順に 2（フェード）, 3（スライドイン）, 4（ズーム）, 5（ホイール）。
    let steps = &p.slides[0].animation;
    let got: Vec<Vec<(u32, EffectKind, u32)>> = steps
        .iter()
        .map(|s| {
            s.effects
                .iter()
                .map(|e| (e.shape_id, e.kind, e.delay_ms))
                .collect()
        })
        .collect();
    assert_eq!(
        got,
        vec![
            vec![
                (2, EffectKind::Fade, 0),
                (3, EffectKind::FlyIn(Direction::Left), 0),
                (4, EffectKind::Zoom, 500),
            ],
            vec![(5, EffectKind::Fade, 0)],
            vec![(2, EffectKind::Fade, 0)],
        ]
    );
    assert!(steps.iter().all(|s| s.on_click));
    assert_eq!(steps[2].effects[0].class, EffectClass::Emphasis);
    assert!(steps[0].effects.iter().all(|e| e.duration_ms == 500));

    // 動画だけの p:timing（主シーケンスなし）はアニメーションにならない。
    assert!(p.slides[2].animation.is_empty());
}

/// AC-016: 動画と音声はポスター画像で読め、何も変えない保存とスライドを編集した保存の両方で
/// メディア部品・ポスター画像・関係がバイト単位で残る。
#[test]
fn video_shows_poster_and_survives_save() {
    let pkg = open_package(common::fixture("animation.pptx"), &Limits::default()).unwrap();
    let p = load_presentation(&pkg).unwrap();
    let posters: Vec<_> = p.slides[2]
        .shapes
        .iter()
        .filter_map(|s| match &s.kind {
            ShapeKind::Picture(pic) => Some((pic.image.part.clone(), pic.image.data.clone())),
            _ => None,
        })
        .collect();
    let names: Vec<_> = posters.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["/ppt/media/image1.png", "/ppt/media/image2.png"]);
    for (part, data) in &posters {
        assert!(
            data.starts_with(b"\x89PNG"),
            "{part}: ポスター画像が読めません"
        );
        assert_eq!(&data[..], pkg.read_part(part).unwrap());
    }

    let slide = "/ppt/slides/slide3.xml";
    let xml = String::from_utf8(pkg.read_part(slide).unwrap()).unwrap();
    assert!(xml.contains("<a:videoFile") && xml.contains("<a:audioFile"));
    let edited = xml.replace("ワイプで入る・動画", "ワイプで入る・動画（編集）");
    assert_ne!(edited, xml);
    let changes = PartChanges::from([(slide.to_owned(), edited.into_bytes())]);
    let kept = [
        "/ppt/media/media1.mp4",
        "/ppt/media/media2.mp3",
        "/ppt/media/image1.png",
        "/ppt/media/image2.png",
        "/ppt/slides/_rels/slide3.xml.rels",
        "/[Content_Types].xml",
    ];
    for (label, bytes) in [
        ("何も変えない保存", save_unchanged_to_vec(&pkg).unwrap()),
        (
            "編集付き保存",
            save_with_changes_to_vec(&pkg, &changes).unwrap(),
        ),
    ] {
        let saved = open_package_bytes(bytes, &Limits::default()).unwrap();
        for part in kept {
            assert_eq!(
                saved.read_part(part).unwrap(),
                pkg.read_part(part).unwrap(),
                "{label}: {part} が変わりました"
            );
        }
        let again = load_presentation(&saved).unwrap();
        let count = again.slides[2]
            .shapes
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Picture(_)))
            .count();
        assert_eq!(count, 2, "{label}: ポスター画像が読めません");
    }
}
