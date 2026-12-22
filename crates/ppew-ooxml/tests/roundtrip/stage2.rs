//! M6-T04・M6-T05: 第2段階の編集の保存（AC-034・037・043）。置換と画面切り替え。
//! `PPEW_FIXTURES=~/ppew-fixtures cargo test -p ppew-ooxml --test roundtrip stage2`

use ppew_core::edit::{History, Op};
use ppew_core::model::{Direction, Transition, TransitionKind};
use ppew_core::package::{Limits, open_package, open_package_bytes};
use ppew_core::search::replace_all_ops;
use ppew_ooxml::{load_presentation, save_presentation_to_vec};

use super::insert::check_with_python;
use super::{assert_same_model, changed_parts, open, part_text, save_reload, set};
use crate::common;

/// 置換（AC-034・043）: 書き直すのは当たりのあるスライドだけ。置き換えた段落は元の `a:rPr` を残す。
#[test]
fn find_replace_roundtrip() {
    let (pkg, base) = open("basic.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    for (q, with) in [("赤", "青 & <緑>"), ("English", "英語")] {
        let ops = replace_all_ops(&pres, q, with).unwrap();
        assert_eq!(ops.len(), 1, "{q}");
        h.apply_group(&mut pres, ops).unwrap();
    }
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    assert_eq!(
        changed_parts(&pkg, &after),
        set(&["/ppt/slides/slide2.xml"])
    );
    let xml = part_text(&after, "/ppt/slides/slide2.xml");
    assert!(
        xml.contains(r#"<a:rPr b="1" sz="2400"><a:solidFill><a:srgbClr val="C00000"/></a:solidFill></a:rPr><a:t>太字・青 &amp; &lt;緑&gt;・24pt</a:t>"#),
        "{xml}"
    );
    assert!(xml.contains("日本語と 英語 の混在"), "{xml}");
    assert!(
        xml.contains(r#"<a:bodyPr wrap="square"><a:spAutoFit/></a:bodyPr>"#),
        "{xml}"
    );
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    // 元に戻すと、保存しても全部品が元のまま
    h.undo(&mut pres).unwrap();
    h.undo(&mut pres).unwrap();
    let back = open_package_bytes(
        save_presentation_to_vec(&pkg, &base, &pres).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    assert!(changed_parts(&pkg, &back).is_empty());
    check_with_python(
        "find_replace_roundtrip",
        &bytes,
        r#"
import sys, pptx
p = pptx.Presentation(sys.argv[1])
t = [sh.text_frame.text for sh in p.slides[1].shapes if sh.has_text_frame]
assert "日本語と 英語 の混在した段落。長い文は折り返される。\n太字・青 & <緑>・24pt" in t, t
r = [r for sh in p.slides[1].shapes if sh.has_text_frame for para in sh.text_frame.paragraphs for r in para.runs if "緑" in r.text][0]
assert r.font.bold and r.font.size.pt == 24 and str(r.font.color.rgb) == "C00000", r
"#,
        &[],
    );
}

/// 見本（`PPEW_FIXTURES`）で、最初の文字の当たりを置換して保存（AC-043）。書き直すのはスライドとノートの部品だけ（PowerPoint のすべて置換もノートを対象にする）。
#[test]
fn find_replace_external_fixtures() {
    for path in common::external_fixtures("find_replace_external_fixtures") {
        let pkg = open_package(&path, &Limits::default()).unwrap();
        let base = load_presentation(&pkg).unwrap();
        let mut pres = base.clone();
        let mut ops = replace_all_ops(&pres, "の", "Ｘ").unwrap();
        if ops.is_empty() {
            ops = replace_all_ops(&pres, "e", "Ｘ").unwrap();
        }
        if ops.is_empty() {
            continue;
        }
        History::new().apply_group(&mut pres, ops).unwrap();
        let (after, reloaded) = save_reload(&pkg, &base, &pres);
        assert_same_model(&pres, &reloaded);
        for p in changed_parts(&pkg, &after) {
            assert!(
                (p.starts_with("/ppt/slides/slide")
                    || p.starts_with("/ppt/notesSlides/notesSlide"))
                    && p.ends_with(".xml"),
                "{}: {p}",
                path.display()
            );
        }
    }
}

/// AC-043: 切り替え・アニメーション・コメントを1つずつ足して保存。変わるのはその編集の部品だけ
/// （置換とノートは `find_replace_external_fixtures`・`notes_roundtrip_external_fixtures`）。
/// 自作の見本と `PPEW_FIXTURES` の見本の両方で回す。
#[test]
fn stage2_edits_keep_other_parts() {
    use ppew_core::model::{AnimationStep, Effect, EffectClass, EffectKind, EffectStart};
    let external = common::external_fixtures("stage2_edits_keep_other_parts");
    for path in common::own_fixtures().into_iter().chain(external) {
        let pkg = open_package(&path, &Limits::default()).unwrap();
        let base = load_presentation(&pkg).unwrap();
        let Some(first) = base.slides.first() else {
            continue;
        };
        let transition = match &first.transition {
            Some(t) if t.kind == TransitionKind::Fade => TransitionKind::Push(Direction::Left),
            _ => TransitionKind::Fade,
        };
        let mut edits = vec![(
            "切り替え",
            Op::SetTransition {
                slide: 0,
                transition: tr(transition, 700),
            },
        )];
        let mut steps = first.animation.clone();
        if steps.pop().is_none()
            && let Some(shape) = first.shapes.iter().find(|s| !s.inherited)
        {
            steps.push(AnimationStep {
                on_click: true,
                trigger_shape: None,
                effects: vec![Effect {
                    shape_id: shape.id,
                    class: EffectClass::Entrance,
                    kind: EffectKind::Fade,
                    start: EffectStart::OnClick,
                    delay_ms: 0,
                    duration_ms: 500,
                    motion_path: None,
                    preset: None,
                }],
            });
        }
        if steps != first.animation {
            edits.push(("アニメーション", Op::SetAnimation { slide: 0, steps }));
        }
        edits.push((
            "コメント",
            super::comments::add(0, first.comments.len(), "新 太郎"),
        ));
        for (name, op) in edits {
            let label = format!("{}: {name}", path.display());
            let comment = matches!(op, Op::InsertComment { .. });
            let mut pres = base.clone();
            History::new().apply(&mut pres, op).unwrap();
            let (after, reloaded) = save_reload(&pkg, &base, &pres);
            if comment {
                // 新しいコメントは部品の番号などが読み直しで付くので、件数と他の中身で比べる
                assert_eq!(
                    reloaded.slides[0].comments.len(),
                    pres.slides[0].comments.len(),
                    "{label}"
                );
            } else {
                assert_same_model(&pres, &reloaded);
            }
            let changed = changed_parts(&pkg, &after);
            assert!(!changed.is_empty(), "{label}");
            for p in &changed {
                let slide = p.starts_with("/ppt/slides/slide") && p.ends_with(".xml");
                let ok = slide
                    || (comment
                        && (p.starts_with("/ppt/slides/_rels/")
                            || p.starts_with("/ppt/comments/")
                            || p == "/ppt/authors.xml"
                            || p == "/ppt/_rels/presentation.xml.rels"
                            || p == "/[Content_Types].xml"));
                assert!(ok, "{label}: {p} が変わりました");
            }
        }
    }
}

fn tr(kind: TransitionKind, duration_ms: u32) -> Option<Transition> {
    Some(Transition { kind, duration_ms })
}

/// SL-M9-9: 手順の列を書き、読み戻すと同じになる。書き直すのはそのスライドの部品だけ。
#[test]
fn animation_edit_roundtrip() {
    use ppew_core::model::{AnimationStep, Effect, EffectClass, EffectKind, EffectStart};
    for name in [
        "animation.pptx",
        "animation_effects.pptx",
        "animation_triggers.pptx",
    ] {
        let (pkg, base) = open(name);
        // 既存の手順を少し変える（長さ +100、最後の手順を落とす）: 写せる効果は元の XML から写される
        let mut pres = base.clone();
        let mut changed = Vec::new();
        for (i, s) in base.slides.iter().enumerate() {
            if s.animation.len() < 2 {
                continue;
            }
            let mut steps = s.animation.clone();
            steps.pop();
            for e in steps.iter_mut().flat_map(|s| s.effects.iter_mut()) {
                // 写した XML の長さは変えられない（読み戻しが合わず断る）ので、写す種類は変えない
                if !matches!(e.kind, EffectKind::ColorChange | EffectKind::Other(_)) {
                    e.duration_ms += 100;
                }
            }
            History::new()
                .apply(&mut pres, Op::SetAnimation { slide: i, steps })
                .unwrap();
            changed.push(i);
        }
        if changed.is_empty() {
            continue;
        }
        let (after, reloaded) = save_reload(&pkg, &base, &pres);
        for &i in &changed {
            assert_eq!(
                reloaded.slides[i].animation, pres.slides[i].animation,
                "{name} {i}"
            );
        }
        assert_same_model(&pres, &reloaded);
        let parts = changed_parts(&pkg, &after);
        assert!(parts.len() <= changed.len(), "{name}: {parts:?}");
    }
    // 種類ごとの書き出し → 読み戻し（新しい手順。元に無い XML は作る）
    let (pkg, base) = open("animation.pptx");
    let slide = base
        .slides
        .iter()
        .position(|s| !s.animation.is_empty())
        .unwrap();
    let id = base.slides[slide].animation[0].effects[0].shape_id;
    let eff = |class, kind, start, delay_ms| Effect {
        shape_id: id,
        class,
        kind,
        start,
        delay_ms,
        duration_ms: 500,
        motion_path: None,
        preset: None,
    };
    let on = EffectStart::OnClick;
    let mut motion = eff(EffectClass::Path, EffectKind::Motion, on, 0);
    motion.motion_path = Some("M 0 0 L 0.25 0.1 E".into());
    let steps = vec![
        AnimationStep {
            on_click: true,
            trigger_shape: None,
            effects: vec![
                eff(EffectClass::Entrance, EffectKind::Appear, on, 0),
                eff(
                    EffectClass::Entrance,
                    EffectKind::Fade,
                    EffectStart::WithPrevious,
                    0,
                ),
                eff(
                    EffectClass::Entrance,
                    EffectKind::FlyIn(Direction::Left),
                    EffectStart::AfterPrevious,
                    500,
                ),
                eff(
                    EffectClass::Entrance,
                    EffectKind::Zoom,
                    EffectStart::WithPrevious,
                    700,
                ),
            ],
        },
        AnimationStep {
            on_click: true,
            trigger_shape: None,
            effects: vec![
                eff(
                    EffectClass::Emphasis,
                    EffectKind::Spin { by: 21_600_000 },
                    on,
                    0,
                ),
                eff(
                    EffectClass::Emphasis,
                    EffectKind::Scale {
                        by_x: 150_000,
                        by_y: 120_000,
                    },
                    EffectStart::WithPrevious,
                    0,
                ),
                eff(
                    EffectClass::Exit,
                    EffectKind::Fade,
                    EffectStart::AfterPrevious,
                    500,
                ),
                motion,
            ],
        },
        AnimationStep {
            on_click: true,
            trigger_shape: Some(id),
            effects: vec![eff(EffectClass::Exit, EffectKind::Appear, on, 0)],
        },
    ];
    let mut pres = base.clone();
    History::new()
        .apply(
            &mut pres,
            Op::SetAnimation {
                slide,
                steps: steps.clone(),
            },
        )
        .unwrap();
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    // スライドイン・ズームは読み戻せるよう既定の presetID が付く（それ以外は同じ）
    let mut got = reloaded.slides[slide].animation.clone();
    for e in got.iter_mut().flat_map(|s| s.effects.iter_mut()) {
        e.preset = None;
    }
    assert_eq!(got, steps);
    assert_eq!(
        changed_parts(&pkg, &after),
        set(&[format!("/ppt/slides/slide{}.xml", slide + 1).as_str()])
    );
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    check_with_python(
        "animation_edit_roundtrip",
        &bytes,
        "import sys, pptx\np = pptx.Presentation(sys.argv[1])\nassert len(p.slides) > 0\n",
        &[],
    );
    // 元に戻す（空にする）と p:timing が消える
    let mut cleared = pres.clone();
    History::new()
        .apply(
            &mut cleared,
            Op::SetAnimation {
                slide,
                steps: Vec::new(),
            },
        )
        .unwrap();
    let (_, back) = save_reload(&pkg, &base, &cleared);
    assert!(back.slides[slide].animation.is_empty());
}

/// 書けない効果（元に同じ XML が無い色の変化・不明な効果）は黙って落とさず `Unsupported`。
#[test]
fn animation_unsupported_unwritable_effect_is_refused() {
    use ppew_core::model::{AnimationStep, Effect, EffectClass, EffectKind, EffectStart};
    use ppew_ooxml::SaveError;
    let (pkg, base) = open("animation.pptx");
    let slide = base
        .slides
        .iter()
        .position(|s| !s.animation.is_empty())
        .unwrap();
    let id = base.slides[slide].animation[0].effects[0].shape_id;
    for kind in [EffectKind::ColorChange, EffectKind::Other(999)] {
        let mut pres = base.clone();
        let steps = vec![AnimationStep {
            on_click: true,
            trigger_shape: None,
            effects: vec![Effect {
                shape_id: id,
                class: EffectClass::Emphasis,
                kind,
                start: EffectStart::OnClick,
                delay_ms: 0,
                duration_ms: 500,
                motion_path: None,
                preset: None,
            }],
        }];
        History::new()
            .apply(&mut pres, Op::SetAnimation { slide, steps })
            .unwrap();
        match save_presentation_to_vec(&pkg, &base, &pres) {
            Err(e @ SaveError::Unsupported(_)) => assert!(e.to_string().contains("アニメーション")),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn animation_other_edits_keep_animation() {
    let (pkg, base) = open("animation.pptx");
    let mut pres = base.clone();
    let op = Op::SetTransition {
        slide: 0,
        transition: tr(TransitionKind::Fade, 2000),
    };
    History::new().apply(&mut pres, op).unwrap();
    let (_, reloaded) = save_reload(&pkg, &base, &pres);
    assert_eq!(reloaded.slides[0].animation, base.slides[0].animation);
}

/// 画面切り替えの編集（AC-037・043）: 変えたスライドの部品だけ書き直し、`mc:AlternateContent` の2つの分岐は
/// 同じ種類になる。「なし」は要素を消す。元に戻すと全部品が元のまま。
#[test]
fn transition_edit_roundtrip() {
    let (pkg, base) = open("animation.pptx");
    let mut pres = base.clone();
    let mut h = History::new();
    let edits = [
        // AlternateContent の形（フェード 1000ms）
        tr(TransitionKind::Push(Direction::Right), 1500),
        // 素の形 → なし
        None,
        // 素の形に spd で表せない長さ → AlternateContent の形になる
        tr(TransitionKind::Fade, 2000),
    ];
    for (slide, transition) in edits.iter().cloned().enumerate() {
        h.apply(&mut pres, Op::SetTransition { slide, transition })
            .unwrap();
    }
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    for (s, want) in reloaded.slides.iter().zip(&edits) {
        assert_eq!(&s.transition, want);
    }
    assert_eq!(
        changed_parts(&pkg, &after),
        set(&[
            "/ppt/slides/slide1.xml",
            "/ppt/slides/slide2.xml",
            "/ppt/slides/slide3.xml"
        ])
    );
    let x1 = part_text(&after, "/ppt/slides/slide1.xml");
    assert!(
        x1.contains(r#"<mc:Choice Requires="p14"><p:transition spd="slow" p14:dur="1500"><p:push dir="r"/></p:transition></mc:Choice>"#)
            && x1.contains(r#"<mc:Fallback><p:transition spd="slow"><p:push dir="r"/></p:transition></mc:Fallback>"#),
        "{x1}"
    );
    let x2 = part_text(&after, "/ppt/slides/slide2.xml");
    assert!(!x2.contains("transition"), "{x2}");
    let x3 = part_text(&after, "/ppt/slides/slide3.xml");
    assert!(
        x3.contains(r#"<p:transition spd="slow"><p:fade/></p:transition></mc:Fallback></mc:AlternateContent><p:timing>"#),
        "{x3}"
    );
    // 切り替えの無いスライドに足す
    let (pkg2, base2) = open("basic.pptx");
    let mut p2 = base2.clone();
    History::new()
        .apply(
            &mut p2,
            Op::SetTransition {
                slide: 0,
                transition: tr(TransitionKind::Wipe(Direction::Down), 500),
            },
        )
        .unwrap();
    let (after2, reloaded2) = save_reload(&pkg2, &base2, &p2);
    assert_same_model(&p2, &reloaded2);
    assert_eq!(
        changed_parts(&pkg2, &after2),
        set(&["/ppt/slides/slide1.xml"])
    );
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    // 元に戻すと全部品が元のまま
    for _ in 0..edits.len() {
        h.undo(&mut pres).unwrap();
    }
    let back = open_package_bytes(
        save_presentation_to_vec(&pkg, &base, &pres).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    assert!(changed_parts(&pkg, &back).is_empty());
    check_with_python(
        "transition_edit_roundtrip",
        &bytes,
        r#"
import sys, pptx
p = pptx.Presentation(sys.argv[1])
assert len(p.slides) == 3
x = [s._element.xml for s in p.slides]
assert "p:push" in x[0] and "p:transition" not in x[1] and "p:fade" in x[2], x
"#,
        &[],
    );
}

/// 見本（`PPEW_FIXTURES`）で、最初のスライドの切り替えを変えて保存（AC-043）。書き直すのはその部品だけ。
#[test]
fn transition_edit_external_fixtures() {
    for path in common::external_fixtures("transition_edit_external_fixtures") {
        let pkg = open_package(&path, &Limits::default()).unwrap();
        let base = load_presentation(&pkg).unwrap();
        let Some(first) = base.slides.first() else {
            continue;
        };
        let transition = match first.transition {
            Some(_) => None,
            None => tr(TransitionKind::Fade, 1250),
        };
        let mut pres = base.clone();
        History::new()
            .apply(
                &mut pres,
                Op::SetTransition {
                    slide: 0,
                    transition,
                },
            )
            .unwrap();
        let (after, reloaded) = save_reload(&pkg, &base, &pres);
        assert_same_model(&pres, &reloaded);
        assert_eq!(
            changed_parts(&pkg, &after),
            set(&[first.source.part.as_str()]),
            "{}",
            path.display()
        );
    }
}
