//! 画面切り替え（`p:transition`）とアニメーションの順番（`p:timing`）を読む（M2-T04、AC-015）。
//!
//! 主シーケンス（`nodeType="mainSeq"`）の構造: クリック1回分の `p:par` → 同時に始まる組の `p:par`
//! （`cond delay` が手順の開始からの時間）→ 効果の `p:par`（`presetClass`・`presetID`・`nodeType`）。
//! 図形のクリックで始まる対話のシーケンス（`interactiveSeq`）は、主シーケンスの後ろに `trigger_shape` 付きの
//! 手順として読む。動画・音声の再生の指定と `p:cmd`（verb・call）は読まない・実行しない（D-029）。

use ppew_core::model::{
    AnimationStep, Direction, Effect, EffectClass, EffectKind, EffectPreset, EffectStart,
    EightDirection, InOut, Orient, Transition, TransitionKind,
};

use crate::xml::Element;

/// スライドの部品のルートから画面切り替えを読む。`mc:AlternateContent` の中（PowerPoint 2010 以降）も見る。
pub(crate) fn transition(slide: &Element) -> Option<Transition> {
    let mut candidates: Vec<&Element> = slide.children_named("p:transition").collect();
    for alt in slide.children_named("mc:AlternateContent") {
        for branch in alt.children.iter() {
            candidates.extend(branch.children_named("p:transition"));
        }
    }
    let first = candidates.first()?;
    let kind = candidates
        .iter()
        .find_map(|t| {
            let el = t.children.first()?;
            kind_of(el)
        })
        .unwrap_or_else(|| {
            let name = first.children.first().map_or("", |e| e.name.as_str());
            TransitionKind::Other(name.to_owned())
        });
    // PowerPoint 2010 以降はミリ秒（`p14:dur`）、それより前は速さの3段階（`spd`）。
    let ms = candidates.iter().find_map(|t| {
        t.attrs
            .iter()
            .find(|(k, _)| k.ends_with("}dur"))
            .and_then(|(_, v)| v.parse::<u32>().ok())
    });
    let duration_ms = ms.unwrap_or(match first.attr("spd") {
        Some("slow") => 1000,
        Some("med") => 750,
        _ => 500,
    });
    Some(Transition {
        kind,
        duration_ms: duration_ms.min(60_000),
    })
}

/// 種類の要素から `TransitionKind` を読む。属性が無ければ OOXML の既定値。8 方向・strips の `dir` が
/// 既知の値以外、p14・p15 と未知の要素は `None`（呼び出し側が `Other(要素名)` にして XML を残す）。
fn kind_of(el: &Element) -> Option<TransitionKind> {
    // shortcut: 属性の既定値は ECMA-376 の値（API-NOTES 3.4 では出典未確認）。確認できたらここだけ直す
    let dir4 = || direction(el.attr("dir")).unwrap_or(Direction::Left);
    let orient = || orient_of(el.attr("dir"));
    let in_out = |a| match el.attr(a) {
        Some("out") => InOut::Out,
        _ => InOut::In,
    };
    // 属性なしは None にせず既定値、あっても未知の値なら None
    let eight = |diag_only: bool, default: EightDirection| match el.attr("dir") {
        None => Some(default),
        Some(v) => eight_direction(v).filter(|d| {
            !diag_only
                || matches!(
                    d,
                    EightDirection::LeftUp
                        | EightDirection::RightUp
                        | EightDirection::LeftDown
                        | EightDirection::RightDown
                )
        }),
    };
    Some(match el.name.as_str() {
        "p:fade" => TransitionKind::Fade,
        "p:push" => TransitionKind::Push(dir4()),
        "p:wipe" => TransitionKind::Wipe(dir4()),
        "p:cover" => TransitionKind::Cover(eight(false, EightDirection::Left)?),
        "p:pull" => TransitionKind::Pull(eight(false, EightDirection::Left)?),
        "p:strips" => TransitionKind::Strips(eight(true, EightDirection::RightUp)?),
        "p:cut" => TransitionKind::Cut {
            thru_black: matches!(el.attr("thruBlk"), Some("1" | "true")),
        },
        "p:dissolve" => TransitionKind::Dissolve,
        "p:circle" => TransitionKind::Circle,
        "p:diamond" => TransitionKind::Diamond,
        "p:newsflash" => TransitionKind::Newsflash,
        "p:plus" => TransitionKind::Plus,
        "p:random" => TransitionKind::Random,
        "p:wedge" => TransitionKind::Wedge,
        "p:blinds" => TransitionKind::Blinds(orient()),
        "p:checker" => TransitionKind::Checker(orient()),
        "p:comb" => TransitionKind::Comb(orient()),
        "p:randomBar" => TransitionKind::RandomBar(orient()),
        "p:zoom" => TransitionKind::Zoom(in_out("dir")),
        "p:split" => TransitionKind::Split {
            orient: orient_of(el.attr("orient")),
            dir: in_out("dir"),
        },
        "p:wheel" => TransitionKind::Wheel {
            spokes: el.attr("spokes").and_then(|v| v.parse().ok()).unwrap_or(4),
        },
        _ => return None,
    })
}

fn orient_of(v: Option<&str>) -> Orient {
    match v {
        Some("vert") => Orient::Vertical,
        _ => Orient::Horizontal,
    }
}

fn eight_direction(v: &str) -> Option<EightDirection> {
    Some(match v {
        "l" => EightDirection::Left,
        "r" => EightDirection::Right,
        "u" => EightDirection::Up,
        "d" => EightDirection::Down,
        "lu" => EightDirection::LeftUp,
        "ru" => EightDirection::RightUp,
        "ld" => EightDirection::LeftDown,
        "rd" => EightDirection::RightDown,
        _ => return None,
    })
}

fn direction(v: Option<&str>) -> Option<Direction> {
    Some(match v? {
        "l" => Direction::Left,
        "r" => Direction::Right,
        "u" => Direction::Up,
        "d" => Direction::Down,
        _ => return None,
    })
}

/// 1スライドで読む効果の個数の上限。超えた分は読まない（保存側は `MAX_EFFECTS` 超の timing を書き直さない）。
pub(crate) const MAX_EFFECTS: usize = 5000;

/// 効果を読める残りの個数。使い切った後に効果が来たら `over`。
struct Budget {
    left: usize,
    over: bool,
}

/// スライドの部品のルートから、主シーケンスのアニメーションをクリックの順に読む。
pub(crate) fn animation(slide: &Element) -> Vec<AnimationStep> {
    animation_limited(slide, MAX_EFFECTS).0
}

/// 効果を `max` 個まで読む。戻り値の2つ目は、上限を超えて読まなかった効果があるか。
pub(crate) fn animation_limited(slide: &Element, max: usize) -> (Vec<AnimationStep>, bool) {
    let mut budget = Budget {
        left: max,
        over: false,
    };
    let Some(root) = slide.path(&["p:timing", "p:tnLst", "p:par", "p:cTn"]) else {
        return (Vec::new(), false);
    };
    let seqs = || {
        root.path(&["p:childTnLst"])
            .into_iter()
            .flat_map(|l| l.children_named("p:seq"))
            .filter_map(|s| s.child("p:cTn"))
    };
    let mut steps = Vec::new();
    if let Some(main) = seqs().find(|c| c.attr("nodeType") == Some("mainSeq")) {
        main_steps(main, &mut steps, &mut budget);
    }
    for seq in seqs().filter(|c| c.attr("nodeType") == Some("interactiveSeq")) {
        interactive_steps(seq, &mut steps, &mut budget);
    }
    (steps, budget.over)
}

/// 図形のクリックで始まる対話シーケンス: トリガー図形（`onClick` の `p:spTgt`）を持つ手順として足す。
/// 層の深さは主シーケンスと違うことがあるので、効果（`presetClass`・`nodeType` が効果のもの）まで降りる。
fn interactive_steps(seq: &Element, steps: &mut Vec<AnimationStep>, budget: &mut Budget) {
    let trigger = seq
        .child("p:stCondLst")
        .into_iter()
        .flat_map(|l| l.children_named("p:cond"))
        .filter(|c| c.attr("evt") == Some("onClick"))
        .find_map(|c| find(c, "p:spTgt")?.attr("spid")?.parse::<u32>().ok());
    let Some(trigger) = trigger else {
        return; // shortcut: トリガー図形の無い対話シーケンス（ブックマーク等）は読まない
    };
    let (effects, _) = collect_effects(seq, budget);
    if !effects.is_empty() {
        steps.push(AnimationStep {
            on_click: true,
            trigger_shape: Some(trigger),
            effects,
        });
    }
}

/// `ctn` の下の効果を XML の順に集める。主シーケンス（クリック → 組 → 効果の3層）も、層が足りない
/// 作りも読めるよう、効果（`presetClass` か効果の `nodeType`）まで降りる。組の `delay` は足していく。
/// 戻り値の2つ目は最初の効果の `nodeType`。
fn collect_effects<'a>(
    ctn: &'a Element,
    budget: &mut Budget,
) -> (Vec<Effect>, Option<Option<&'a str>>) {
    fn go<'a>(
        ctn: &'a Element,
        offset: u32,
        out: &mut Vec<Effect>,
        first: &mut Option<Option<&'a str>>,
        depth: u32,
        budget: &mut Budget,
    ) {
        for c in pars(ctn) {
            let is_effect = c.attr("presetClass").is_some()
                || matches!(
                    c.attr("nodeType"),
                    Some("clickEffect" | "withEffect" | "afterEffect")
                );
            if is_effect {
                if budget.left == 0 {
                    budget.over = true;
                    continue;
                }
                budget.left -= 1;
                first.get_or_insert(c.attr("nodeType"));
                out.extend(effect(c, offset));
            } else if depth < 4 {
                go(
                    c,
                    offset.saturating_add(delay(c)),
                    out,
                    first,
                    depth + 1,
                    budget,
                );
            }
        }
    }
    let (mut out, mut first) = (Vec::new(), None);
    go(ctn, 0, &mut out, &mut first, 0, budget);
    (out, first)
}

fn main_steps(main: &Element, steps: &mut Vec<AnimationStep>, budget: &mut Budget) {
    for click in pars(main) {
        let (effects, first_node) = collect_effects(click, budget);
        if effects.is_empty() {
            continue;
        }
        // 「前と同時」「前の後」で始まる手順は先頭にしか来ない（それ以外は前の手順に含まれる）。
        let on_click = !steps.is_empty() || first_node.flatten() == Some("clickEffect");
        steps.push(AnimationStep {
            on_click,
            trigger_shape: None,
            effects,
        });
    }
}

/// `p:cTn` の子の `p:par` の `p:cTn`。
fn pars(ctn: &Element) -> impl Iterator<Item = &Element> {
    ctn.child("p:childTnLst")
        .into_iter()
        .flat_map(|l| l.children_named("p:par"))
        .filter_map(|p| p.child("p:cTn"))
}

/// `p:cTn` の開始の遅れ（ミリ秒）。`indefinite`（クリック待ち）や無指定は 0。
fn delay(ctn: &Element) -> u32 {
    ctn.path(&["p:stCondLst", "p:cond"])
        .and_then(|c| c.attr("delay"))
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0)
}

pub(crate) fn effect(ctn: &Element, offset: u32) -> Option<Effect> {
    let shape_id = find(ctn, "p:spTgt")?.attr("spid")?.parse().ok()?;
    let preset = ctn
        .attr("presetID")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    let class = match ctn.attr("presetClass") {
        Some("entr") => EffectClass::Entrance,
        Some("exit") => EffectClass::Exit,
        Some("emph") => EffectClass::Emphasis,
        Some("path") => EffectClass::Path,
        _ => EffectClass::Other, // verb・mediacall・不明: 何も実行しない（D-029）
    };
    let mut motion_path = None;
    // 種類は動作の要素から決める。優先順: 軌跡 > 拡大縮小 > 回転 > 色 > animEffect > set（set は他の動作に
    // 付き添って現れるので最後）。入場の presetID 10・2・23/53 は既存の読み（Fade・FlyIn・Zoom）を保つ。
    let kind = if matches!(class, EffectClass::Other) {
        EffectKind::Other(preset)
    } else if let (EffectClass::Entrance, 10) = (class, preset) {
        EffectKind::Fade
    } else if let (EffectClass::Entrance, 2) = (class, preset) {
        EffectKind::FlyIn(fly_from(ctn.attr("presetSubtype")))
    } else if let (EffectClass::Entrance, 23 | 53) = (class, preset) {
        EffectKind::Zoom
    } else if let Some(m) = find(ctn, "p:animMotion") {
        motion_path = m.attr("path").map(str::to_owned);
        EffectKind::Motion
    } else if let Some(sc) = find(ctn, "p:animScale") {
        let by = |a| {
            sc.child("p:by")
                .and_then(|b| b.attr(a))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0)
        };
        EffectKind::Scale {
            by_x: by("x"),
            by_y: by("y"),
        }
    } else if let Some(r) = find(ctn, "p:animRot") {
        EffectKind::Spin {
            by: r.attr("by").and_then(|v| v.parse().ok()).unwrap_or(0),
        }
    } else if find(ctn, "p:animClr").is_some() {
        EffectKind::ColorChange
    } else if let Some(a) = find(ctn, "p:animEffect") {
        // filter の値の一覧は出典に無い（API-NOTES 2.2）。確かめた fade だけ読み、他は presetID のまま。
        match a.attr("filter") {
            Some("fade") => EffectKind::Fade,
            _ => EffectKind::Other(preset),
        }
    } else if find(ctn, "p:anim").is_none() && find(ctn, "p:set").is_some() {
        EffectKind::Appear
    } else {
        EffectKind::Other(preset)
    };
    let start = match ctn.attr("nodeType") {
        Some("withEffect") => EffectStart::WithPrevious,
        Some("afterEffect") => EffectStart::AfterPrevious,
        _ => EffectStart::OnClick,
    };
    let preset_info = ctn
        .attr("presetID")
        .and_then(|v| v.parse().ok())
        .map(|id| EffectPreset {
            id,
            subtype: ctn
                .attr("presetSubtype")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            group: ctn.attr("grpId").and_then(|v| v.parse().ok()),
        });
    // 効果の長さ = 中の動き（`p:cBhvr` の `p:cTn`）の終わりの最大。
    let mut duration: u32 = 0;
    visit(ctn, &mut |e| {
        if e.name == "p:cBhvr"
            && let Some(c) = e.child("p:cTn")
        {
            let dur = c
                .attr("dur")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0);
            duration = duration.max(delay(c).saturating_add(dur));
        }
    });
    Some(Effect {
        shape_id,
        class,
        kind,
        // 丸めない。丸めると、別の動きを直して書き直したときに長さが変わる（323）
        delay_ms: offset.saturating_add(delay(ctn)),
        duration_ms: duration,
        start,
        motion_path,
        preset: preset_info,
    })
}

/// スライドインの `presetSubtype`（1 上・2 右・4 下・8 左。斜めは左右を優先）。既定は下から。
fn fly_from(subtype: Option<&str>) -> Direction {
    match subtype.and_then(|v| v.parse::<u32>().ok()).unwrap_or(4) {
        s if s & 8 != 0 => Direction::Left,
        s if s & 2 != 0 => Direction::Right,
        s if s & 1 != 0 => Direction::Up,
        _ => Direction::Down,
    }
}

fn find<'a>(el: &'a Element, name: &str) -> Option<&'a Element> {
    el.children.iter().find_map(|c| {
        if c.name == name {
            Some(c)
        } else {
            find(c, name)
        }
    })
}

fn visit(el: &Element, f: &mut impl FnMut(&Element)) {
    f(el);
    for c in &el.children {
        visit(c, f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    const NS: &str = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main""#;

    fn eff(id: u32, preset: u32, class: &str, sub: u32, node: &str, spid: u32, dur: u32) -> String {
        format!(
            r#"<p:par><p:cTn id="{id}" presetID="{preset}" presetClass="{class}" presetSubtype="{sub}" nodeType="{node}"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst>
<p:set><p:cBhvr><p:cTn id="{id}1" dur="1"><p:stCondLst><p:cond delay="0"/></p:stCondLst></p:cTn><p:tgtEl><p:spTgt spid="{spid}"/></p:tgtEl></p:cBhvr></p:set>
<p:animEffect><p:cBhvr><p:cTn id="{id}2" dur="{dur}"/><p:tgtEl><p:spTgt spid="{spid}"/></p:tgtEl></p:cBhvr></p:animEffect>
</p:childTnLst></p:cTn></p:par>"#
        )
    }

    fn group(delay: u32, effects: &str) -> String {
        format!(
            r#"<p:par><p:cTn><p:stCondLst><p:cond delay="{delay}"/></p:stCondLst><p:childTnLst>{effects}</p:childTnLst></p:cTn></p:par>"#
        )
    }

    fn click(groups: &str) -> String {
        format!(
            r#"<p:par><p:cTn fill="hold"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst><p:childTnLst>{groups}</p:childTnLst></p:cTn></p:par>"#
        )
    }

    fn slide(clicks: &str) -> Element {
        let xml = format!(
            r#"<p:sld {NS}><p:timing><p:tnLst><p:par><p:cTn id="1" nodeType="tmRoot"><p:childTnLst>
<p:seq concurrent="1"><p:cTn id="2" nodeType="mainSeq"><p:childTnLst>{clicks}</p:childTnLst></p:cTn></p:seq>
</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing></p:sld>"#
        );
        parse(xml.as_bytes()).unwrap() // allow-compliance
    }

    #[test]
    fn timing_order_follows_clicks_and_groups() {
        // 図形の並び（4, 2, 3, 5）と違う順番で並べ、XML の順に読むことを確かめる。
        let s = slide(
            &[
                click(
                    &[
                        group(0, &(eff(3, 22, "entr", 0, "afterEffect", 4, 400))),
                        group(400, &eff(4, 10, "entr", 0, "afterEffect", 2, 500)),
                    ]
                    .concat(),
                ),
                click(&group(
                    0,
                    &[
                        eff(5, 2, "entr", 8, "clickEffect", 3, 500),
                        eff(6, 53, "entr", 16, "withEffect", 5, 700),
                    ]
                    .concat(),
                )),
                click(&group(0, &eff(7, 8, "emph", 0, "clickEffect", 3, 2000))),
                click(&group(0, &eff(8, 10, "exit", 0, "clickEffect", 2, 500))),
            ]
            .concat(),
        );
        let steps = animation(&s);
        assert_eq!(steps.len(), 4);
        // 先頭の手順は「前の後」で始まるのでクリックを待たない。
        assert!(!steps[0].on_click);
        assert!(steps[1..].iter().all(|s| s.on_click));
        let order: Vec<(u32, EffectKind, u32)> = steps
            .iter()
            .flat_map(|s| s.effects.iter().map(|e| (e.shape_id, e.kind, e.delay_ms)))
            .collect();
        assert_eq!(
            order,
            vec![
                (4, EffectKind::Other(22), 0),
                (2, EffectKind::Fade, 400),
                (3, EffectKind::FlyIn(Direction::Left), 0),
                (5, EffectKind::Zoom, 0),
                (3, EffectKind::Other(8), 0),
                (2, EffectKind::Other(10), 0),
            ]
        );
        assert_eq!(steps[1].effects[1].duration_ms, 700);
        assert_eq!(steps[2].effects[0].class, EffectClass::Emphasis);
        assert_eq!(steps[3].effects[0].class, EffectClass::Exit);
    }

    #[test]
    fn timing_order_empty_without_main_sequence() {
        let s = parse(format!(r#"<p:sld {NS}/>"#).as_bytes()).unwrap(); // allow-compliance
        assert!(animation(&s).is_empty());
        assert_eq!(transition(&s), None);
        // 対象の無い効果は飛ばし、効果の無いクリックは手順にしない。
        let s = slide(&click(&group(
            0,
            r#"<p:par><p:cTn presetClass="entr"/></p:par>"#,
        )));
        assert!(animation(&s).is_empty());
    }

    #[test]
    fn reads_transitions() {
        let t = |inner: &str| {
            transition(&parse(format!(r#"<p:sld {NS}>{inner}</p:sld>"#).as_bytes()).unwrap()) // allow-compliance
        };
        assert_eq!(
            t(r#"<p:transition spd="med"><p:push dir="u"/></p:transition>"#),
            Some(Transition {
                kind: TransitionKind::Push(Direction::Up),
                duration_ms: 750
            })
        );
        assert_eq!(
            t(
                r#"<mc:AlternateContent><mc:Choice Requires="p14"><p:transition spd="slow" p14:dur="1250"><p14:vortex/></p:transition></mc:Choice><mc:Fallback><p:transition spd="slow"><p:fade/></p:transition></mc:Fallback></mc:AlternateContent>"#
            ),
            Some(Transition {
                kind: TransitionKind::Fade,
                duration_ms: 1250
            })
        );
        assert_eq!(
            t(r#"<p:transition><p:wipe/></p:transition>"#).map(|t| t.kind),
            Some(TransitionKind::Wipe(Direction::Left))
        );
        assert_eq!(
            t(r#"<p:transition><p:cut/></p:transition>"#).map(|t| t.kind),
            Some(TransitionKind::Cut { thru_black: false })
        );
    }

    #[test]
    fn maps_speed_direction_and_fly_subtype() {
        let t = |inner: &str| {
            transition(&parse(format!(r#"<p:sld {NS}>{inner}</p:sld>"#).as_bytes()).unwrap()) // allow-compliance
        };
        for (spd, ms) in [("slow", 1000), ("med", 750), ("fast", 500)] {
            let got = t(&format!(
                r#"<p:transition spd="{spd}"><p:fade/></p:transition>"#
            ));
            assert_eq!(got.map(|t| t.duration_ms), Some(ms), "{spd}");
        }
        for (v, d) in [
            ("l", Some(Direction::Left)),
            ("r", Some(Direction::Right)),
            ("u", Some(Direction::Up)),
            ("d", Some(Direction::Down)),
            ("x", None),
        ] {
            assert_eq!(direction(Some(v)), d, "{v}");
        }
        assert_eq!(direction(None), None);
        // 1 上・2 右・4 下・8 左。斜めは左右を優先。
        for (s, d) in [
            ("0", Direction::Down),
            ("1", Direction::Up),
            ("2", Direction::Right),
            ("3", Direction::Right),
            ("4", Direction::Down),
            ("8", Direction::Left),
            ("9", Direction::Left),
            ("12", Direction::Left),
        ] {
            assert_eq!(fly_from(Some(s)), d, "{s}");
        }
        assert_eq!(fly_from(None), Direction::Down);
    }

    fn tgt_set(spid: u32) -> String {
        format!(
            r#"<p:set><p:cBhvr><p:cTn id="90" dur="1"/><p:tgtEl><p:spTgt spid="{spid}"/></p:tgtEl></p:cBhvr></p:set>"#
        )
    }

    fn par_of(ctn_attrs: &str, inner: &str) -> String {
        format!(r#"<p:par><p:cTn {ctn_attrs}><p:childTnLst>{inner}</p:childTnLst></p:cTn></p:par>"#)
    }

    #[test]
    fn effect_needs_only_class_or_node_type() {
        // presetClass だけ・nodeType だけでも効果として読む（どちらかがあればよい）
        let only_class = par_of(r#"presetClass="entr""#, &tgt_set(3));
        let only_node = par_of(r#"nodeType="clickEffect""#, &tgt_set(4));
        let a = animation(&slide(&par_of("fill=\"hold\"", &only_class)));
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].effects[0].shape_id, 3);
        let b = animation(&slide(&par_of("fill=\"hold\"", &only_node)));
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].effects[0].shape_id, 4);
        // どちらも無い par は効果ではない
        assert!(
            animation(&slide(&par_of(
                r#"fill="hold""#,
                &par_of(r#"id="5""#, &tgt_set(3))
            )))
            .is_empty()
        );
    }

    #[test]
    fn long_delay_and_duration_are_not_rounded() {
        let e = eff(3, 10, "entr", 0, "clickEffect", 4, 90_000);
        let got = &animation(&slide(&click(&group(700_000, &e))))[0].effects[0];
        assert_eq!((got.delay_ms, got.duration_ms), (700_000, 90_000));
    }

    #[test]
    fn effect_count_is_limited() {
        let e = |n: u32| {
            (0..n)
                .map(|i| eff(i + 3, 10, "entr", 0, "clickEffect", 4, 500))
                .collect::<String>()
        };
        let s = slide(&click(&group(0, &e(3))));
        let (steps, over) = animation_limited(&s, 3);
        assert_eq!((steps[0].effects.len(), over), (3, false)); // ちょうど上限
        let (steps, over) = animation_limited(&s, 2);
        assert_eq!((steps[0].effects.len(), over), (2, true)); // 1つ超え
    }

    #[test]
    fn effect_search_depth_is_limited() {
        let effect = par_of(r#"presetClass="entr" nodeType="clickEffect""#, &tgt_set(3));
        let nest =
            |k: usize| (0..k).fold(effect.clone(), |inner, _| par_of(r#"fill="hold""#, &inner));
        // click(1つ目の par) を含め 5 重までは降りて読み、6 重は読まない
        assert_eq!(animation(&slide(&nest(5))).len(), 1);
        assert!(animation(&slide(&nest(6))).is_empty());
    }

    #[test]
    fn unknown_effect_without_set_stays_other() {
        let kind = |inner: &str| {
            let p = par_of(
                r#"presetClass="emph" presetID="99" nodeType="clickEffect""#,
                inner,
            );
            animation(&slide(&par_of(r#"fill="hold""#, &p)))[0].effects[0].kind
        };
        let tgt = r#"<p:tgtEl><p:spTgt spid="3"/></p:tgtEl>"#;
        // 動作が何も無い（対象だけ）
        let bare = format!(r#"<p:cBhvr><p:cTn id="9" dur="1"/>{tgt}</p:cBhvr>"#);
        assert_eq!(kind(&bare), EffectKind::Other(99));
        // set だけなら Appear
        assert_eq!(kind(&tgt_set(3)), EffectKind::Appear);
        // anim と set が両方ある（set は付き添い）なら Appear にしない
        let both = format!(r#"{}<p:anim>{bare}</p:anim>"#, tgt_set(3));
        assert_eq!(kind(&both), EffectKind::Other(99));
    }
}
