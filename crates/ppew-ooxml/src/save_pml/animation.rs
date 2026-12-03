//! アニメーション（`p:timing`）の書き直し（SL-M9-9、D-029・D-030）。
//!
//! 手順の列（`Slide::animation`）から主シーケンス（`mainSeq`）と対話シーケンス（`interactiveSeq`）を作り直す。
//! `p:timing` の他の部分（`p:bldLst`・`p:prevCondLst`・拡張など）は元のまま残す。作った木は読み込みと同じ
//! 読み方で読み戻し、同じ手順の列にならなければ書かずに `Unsupported` を返す（黙って別の物を書かない）。
//! `ColorChange`・`Other` は動作の要素を作れないので、元の timing に同じ効果があればその XML を写す。

use ppew_core::model::{
    AnimationStep, Direction, Effect, EffectClass, EffectKind, EffectPreset, EffectStart,
};

use super::SLD_ORDER;
use crate::SaveError;
use crate::pml::timing;
use crate::raw::{Doc, El, Kid};

const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const UNSUPPORTED: SaveError = SaveError::Unsupported(
    "このアニメーションの効果は保存できません（色の変化・不明な効果は、元のスライドにあるものだけ書けます）",
);

struct Ids(u32);

impl Ids {
    fn next(&mut self) -> u32 {
        self.0 += 1;
        self.0
    }
}

/// スライドのルート `root` のアニメーションを `old`（写し元の値）から `now` に書き直す。
pub(super) fn write_timing(
    root: &mut El,
    old: &[AnimationStep],
    now: &[AnimationStep],
) -> Result<(), SaveError> {
    if old == now {
        return Ok(());
    }
    if now.is_empty() {
        root.put(&["p:timing"], None, SLD_ORDER);
        return Ok(());
    }
    let orig = root.child("p:timing").cloned();
    let mut max_id = 2;
    let mut originals = Vec::new();
    if let Some(t) = &orig {
        t.walk(&mut |e| {
            if e.name == "p:cTn" {
                max_id = max_id.max(e.attr("id").and_then(|v| v.parse().ok()).unwrap_or(0));
            }
            if e.name == "p:par"
                && e.child("p:cTn").is_some_and(|c| {
                    c.attr("presetClass").is_some()
                        || matches!(
                            c.attr("nodeType"),
                            Some("clickEffect" | "withEffect" | "afterEffect")
                        )
                })
            {
                originals.push(e.clone());
            }
        });
    }
    // 読み込みで上限を超えて読まなかった効果が消えるので、書き直さない（元の XML のまま）
    if originals.len() > timing::MAX_EFFECTS {
        return Err(UNSUPPORTED);
    }
    let mut ids = Ids(max_id);
    let main_id = orig.as_ref().and_then(main_seq_id).unwrap_or(2).to_string();
    let mut clicks = Vec::new();
    let mut inters = Vec::new();
    for step in now.iter() {
        let groups = groups(step, &originals, &mut ids)?;
        match step.trigger_shape {
            Some(t) => inters.push(interactive_seq(t, groups, &mut ids)),
            // 先頭以外の on_click=false の手順は、読み戻すと必ず「クリック」になり不一致で Err になる（書き方に依らない）
            None => clicks.push(click_par(step.on_click, &main_id, groups, &mut ids)),
        }
    }
    let mut timing = orig.unwrap_or_else(|| El::new("p:timing"));
    install(&mut timing, clicks, inters);
    // 読み戻して同じ手順の列になることを確かめる
    let mut sld = El::new("p:sld").with("xmlns:p", NS_P);
    sld.kids.push(Kid::El(timing.clone()));
    let back = crate::xml::parse(
        &Doc {
            prolog: Vec::new(),
            root: sld,
        }
        .to_bytes(),
    )
    .map_err(|_| SaveError::Broken)?;
    let mut got = timing::animation(&back);
    // preset は書き戻し用の控え。モデルに無かった効果に既定を付けた分は違いとしない
    for (g, n) in got
        .iter_mut()
        .flat_map(|s| s.effects.iter_mut())
        .zip(now.iter().flat_map(|s| s.effects.iter()))
    {
        if n.preset.is_none() {
            g.preset = None;
        }
    }
    if got != now {
        return Err(UNSUPPORTED);
    }
    root.put(&["p:timing"], Some(timing), SLD_ORDER);
    Ok(())
}

fn main_seq_id(timing: &El) -> Option<u32> {
    let mut id = None;
    timing.walk(&mut |e| {
        if e.name == "p:cTn" && e.attr("nodeType") == Some("mainSeq") {
            id = id.or(e.attr("id").and_then(|v| v.parse().ok()));
        }
    });
    id
}

/// `timing` の主シーケンスのクリックの列と対話シーケンスを入れ替える。無ければ最小の骨組みを作る。
fn install(timing: &mut El, clicks: Vec<El>, inters: Vec<El>) {
    let has_root = timing
        .path_mut(&["p:tnLst", "p:par", "p:cTn"])
        .is_some_and(|c| c.child("p:childTnLst").is_some() || c.kids.is_empty());
    if !has_root {
        let skeleton = El::new("p:tnLst").child_el(
            El::new("p:par").child_el(
                El::new("p:cTn")
                    .with("id", 1)
                    .with("dur", "indefinite")
                    .with("restart", "never")
                    .with("nodeType", "tmRoot"),
            ),
        );
        timing.put(
            &["p:tnLst"],
            Some(skeleton),
            &["p:tnLst", "p:bldLst", "p:extLst"],
        );
    }
    let Some(root_ctn) = timing.path_mut(&["p:tnLst", "p:par", "p:cTn"]) else {
        return;
    };
    let list = root_ctn.ensure("p:childTnLst", &["p:stCondLst", "p:childTnLst"]);
    // 対話シーケンスは作り直す
    list.kids.retain(|k| {
        !matches!(k, Kid::El(e) if e.name == "p:seq"
            && e.child("p:cTn").is_some_and(|c| c.attr("nodeType") == Some("interactiveSeq")))
    });
    let main = list.els_mut().find(|s| {
        s.name == "p:seq"
            && s.child("p:cTn")
                .is_some_and(|c| c.attr("nodeType") == Some("mainSeq"))
    });
    match main {
        Some(seq) => {
            if let Some(c) = seq.child_mut("p:cTn") {
                c.ensure("p:childTnLst", &["p:stCondLst", "p:childTnLst"])
                    .kids = clicks.into_iter().map(Kid::El).collect();
            }
        }
        None => list.kids.insert(0, Kid::El(new_main_seq(clicks))),
    }
    list.kids.extend(inters.into_iter().map(Kid::El));
}

fn new_main_seq(clicks: Vec<El>) -> El {
    let cond = |evt: &str| {
        El::new("p:cond")
            .with("evt", evt)
            .with("delay", 0)
            .child_el(El::new("p:tgtEl").child_el(El::new("p:sldTgt")))
    };
    let mut list = El::new("p:childTnLst");
    list.kids = clicks.into_iter().map(Kid::El).collect();
    El::new("p:seq")
        .with("concurrent", 1)
        .with("nextAc", "seek")
        .child_el(
            El::new("p:cTn")
                .with("id", 2)
                .with("dur", "indefinite")
                .with("nodeType", "mainSeq")
                .child_el(list),
        )
        .child_el(El::new("p:prevCondLst").child_el(cond("onPrev")))
        .child_el(El::new("p:nextCondLst").child_el(cond("onNext")))
}

fn cond_delay(delay: impl ToString) -> El {
    El::new("p:stCondLst").child_el(El::new("p:cond").with("delay", delay))
}

fn par(ctn: El) -> El {
    El::new("p:par").child_el(ctn)
}

fn with_kids(mut el: El, kids: Vec<El>) -> El {
    el.kids = kids.into_iter().map(Kid::El).collect();
    el
}

/// 手順の効果を、同時に始まる組（`p:par`）に分ける。「前の後」は新しい組。
fn groups(step: &AnimationStep, originals: &[El], ids: &mut Ids) -> Result<Vec<El>, SaveError> {
    let mut groups: Vec<(u32, Vec<(&Effect, u32)>)> = Vec::new();
    for e in &step.effects {
        match groups.last_mut() {
            Some((gd, v)) if e.start != EffectStart::AfterPrevious && e.delay_ms >= *gd => {
                v.push((e, e.delay_ms - *gd));
            }
            _ => groups.push((e.delay_ms, vec![(e, 0)])),
        }
    }
    let mut out = Vec::new();
    for (gd, effs) in groups {
        let mut kids = Vec::new();
        for (e, local) in effs {
            kids.push(effect_par(e, local, originals, ids)?);
        }
        let id = ids.next();
        out.push(par(with_kids(
            El::new("p:cTn").with("id", id).with("fill", "hold"),
            vec![cond_delay(gd), with_kids(El::new("p:childTnLst"), kids)],
        )));
    }
    Ok(out)
}

fn click_par(on_click: bool, main_id: &str, groups: Vec<El>, ids: &mut Ids) -> El {
    let mut st = El::new("p:stCondLst").child_el(El::new("p:cond").with("delay", "indefinite"));
    if !on_click {
        st = st.child_el(
            El::new("p:cond")
                .with("evt", "onBegin")
                .with("delay", 0)
                .child_el(El::new("p:tn").with("val", main_id)),
        );
    }
    par(with_kids(
        El::new("p:cTn").with("id", ids.next()).with("fill", "hold"),
        vec![st, with_kids(El::new("p:childTnLst"), groups)],
    ))
}

fn interactive_seq(trigger: u32, groups: Vec<El>, ids: &mut Ids) -> El {
    let click = par(with_kids(
        El::new("p:cTn").with("id", ids.next()).with("fill", "hold"),
        vec![cond_delay(0), with_kids(El::new("p:childTnLst"), groups)],
    ));
    let ctn = El::new("p:cTn")
        .with("id", ids.next())
        .with("restart", "whenNotActive")
        .with("fill", "hold")
        .with("evtFilter", "cancelBubble")
        .with("nodeType", "interactiveSeq")
        .child_el(
            El::new("p:stCondLst").child_el(
                El::new("p:cond")
                    .with("evt", "onClick")
                    .with("delay", 0)
                    .child_el(target(trigger)),
            ),
        )
        .child_el(
            El::new("p:endSync")
                .with("evt", "end")
                .with("delay", 0)
                .child_el(El::new("p:rtn").with("val", "all")),
        )
        .child_el(El::new("p:childTnLst").child_el(click));
    El::new("p:seq")
        .with("concurrent", 1)
        .with("nextAc", "seek")
        .child_el(ctn)
}

fn target(spid: u32) -> El {
    El::new("p:tgtEl").child_el(El::new("p:spTgt").with("spid", spid))
}

fn class_str(c: EffectClass) -> Option<&'static str> {
    Some(match c {
        EffectClass::Entrance => "entr",
        EffectClass::Exit => "exit",
        EffectClass::Emphasis => "emph",
        EffectClass::Path => "path",
        _ => return None,
    })
}

fn node_type(s: EffectStart) -> &'static str {
    match s {
        EffectStart::WithPrevious => "withEffect",
        EffectStart::AfterPrevious => "afterEffect",
        _ => "clickEffect",
    }
}

fn default_preset(kind: &EffectKind) -> Option<EffectPreset> {
    let (id, subtype) = match kind {
        EffectKind::Appear => (1, 0),
        EffectKind::Fade => (10, 0),
        EffectKind::FlyIn(d) => (
            2,
            match d {
                Direction::Up => 1,
                Direction::Right => 2,
                Direction::Down => 4,
                Direction::Left => 8,
            },
        ),
        EffectKind::Zoom => (53, 16),
        EffectKind::Spin { .. } => (8, 0),
        EffectKind::Scale { .. } => (6, 0),
        EffectKind::Motion => (0, 0),
        _ => return None,
    };
    Some(EffectPreset {
        id,
        subtype,
        group: Some(0),
    })
}

/// 効果1つの `p:par`。与えられた `preset` で読み戻せなければ種類の既定の `preset` で作り直す。
fn effect_par(
    e: &Effect,
    local_delay: u32,
    originals: &[El],
    ids: &mut Ids,
) -> Result<El, SaveError> {
    if matches!(e.kind, EffectKind::ColorChange | EffectKind::Other(_)) {
        return copy_original(e, local_delay, originals, ids);
    }
    // preset が無い効果は preset 無しで書く。読み戻せない種類（スライドインなど）だけ既定の preset を付ける
    let tries = [e.preset, default_preset(&e.kind)];
    for preset in tries {
        let el = build(e, local_delay, preset, ids);
        if reads_back(&el, e, local_delay) {
            return Ok(el);
        }
    }
    Err(UNSUPPORTED)
}

fn reads_back(el: &El, e: &Effect, local_delay: u32) -> bool {
    let mut wrap = el.clone();
    wrap.set("xmlns:p", Some(NS_P.to_owned()));
    let mut bytes = Vec::new();
    wrap.write(&mut bytes);
    let Ok(parsed) = crate::xml::parse(&bytes) else {
        return false;
    };
    let Some(got) = parsed.child("p:cTn").and_then(|c| timing::effect(c, 0)) else {
        return false;
    };
    got.shape_id == e.shape_id
        && got.class == e.class
        && got.kind == e.kind
        && got.start == e.start
        && got.duration_ms == e.duration_ms
        && got.motion_path == e.motion_path
        && got.delay_ms == local_delay
}

fn behavior(ids: &mut Ids, dur: u32, spid: u32, attrs: &[&str], set_cond: bool) -> El {
    let mut ctn = El::new("p:cTn")
        .with("id", ids.next())
        .with("dur", dur)
        .with("fill", "hold");
    if set_cond {
        ctn = ctn.child_el(cond_delay(0));
    }
    let mut b = El::new("p:cBhvr").child_el(ctn).child_el(target(spid));
    if !attrs.is_empty() {
        let mut l = El::new("p:attrNameLst");
        for a in attrs {
            l = l.child_el(El::new("p:attrName").text(a));
        }
        b = b.child_el(l);
    }
    b
}

fn build(e: &Effect, local_delay: u32, preset: Option<EffectPreset>, ids: &mut Ids) -> El {
    let spid = e.shape_id;
    let dur = e.duration_ms;
    let show = if e.class == EffectClass::Exit {
        "hidden"
    } else {
        "visible"
    };
    let set = |ids: &mut Ids, d: u32| {
        El::new("p:set")
            .child_el(behavior(ids, d, spid, &["style.visibility"], true))
            .child_el(El::new("p:to").child_el(El::new("p:strVal").with("val", show)))
    };
    let fade = |ids: &mut Ids| {
        El::new("p:animEffect")
            .with(
                "transition",
                if e.class == EffectClass::Exit {
                    "out"
                } else {
                    "in"
                },
            )
            .with("filter", "fade")
            .child_el(behavior(ids, dur, spid, &[], false))
    };
    let anim = |ids: &mut Ids, attr: &str, from: &str, to: &str| {
        let val = |tm: &str, v: &str| {
            El::new("p:tav")
                .with("tm", tm)
                .child_el(El::new("p:val").child_el(El::new("p:strVal").with("val", v)))
        };
        El::new("p:anim")
            .with("calcmode", "lin")
            .with("valueType", "num")
            .child_el(behavior(ids, dur, spid, &[attr], false))
            .child_el(
                El::new("p:tavLst")
                    .child_el(val("0", from))
                    .child_el(val("100000", to)),
            )
    };
    let acts: Vec<El> = match e.kind {
        EffectKind::Appear => vec![set(ids, dur)],
        EffectKind::Fade => vec![set(ids, dur.min(1)), fade(ids)],
        EffectKind::FlyIn(d) => {
            let (attr, from) = match d {
                Direction::Left => ("ppt_x", "0-#ppt_w/2"),
                Direction::Right => ("ppt_x", "1+#ppt_w/2"),
                Direction::Up => ("ppt_y", "0-#ppt_h/2"),
                Direction::Down => ("ppt_y", "1+#ppt_h/2"),
            };
            let to = format!("#{attr}");
            vec![set(ids, dur.min(1)), anim(ids, attr, from, &to)]
        }
        EffectKind::Zoom => vec![
            set(ids, dur.min(1)),
            anim(ids, "ppt_w", "0", "#ppt_w"),
            anim(ids, "ppt_h", "0", "#ppt_h"),
            fade(ids),
        ],
        EffectKind::Spin { by } => vec![El::new("p:animRot").with("by", by).child_el(behavior(
            ids,
            dur,
            spid,
            &["r"],
            false,
        ))],
        EffectKind::Scale { by_x, by_y } => vec![
            El::new("p:animScale")
                .child_el(behavior(ids, dur, spid, &[], false))
                .child_el(El::new("p:by").with("x", by_x).with("y", by_y)),
        ],
        EffectKind::Motion => {
            let mut m = El::new("p:animMotion").with("origin", "layout");
            if let Some(p) = &e.motion_path {
                m = m.with("path", p).with("pathEditMode", "relative");
            }
            vec![
                m.child_el(behavior(ids, dur, spid, &["ppt_x", "ppt_y"], false))
                    .child_el(El::new("p:rCtr").with("x", 0).with("y", 0)),
            ]
        }
        _ => Vec::new(),
    };
    let mut ctn = El::new("p:cTn").with("id", ids.next());
    if let Some(p) = preset {
        ctn.set("presetID", Some(p.id.to_string()));
    }
    ctn.set("presetClass", class_str(e.class).map(str::to_owned));
    if let Some(p) = preset {
        ctn.set("presetSubtype", Some(p.subtype.to_string()));
    }
    ctn.set("fill", Some("hold".to_owned()));
    if let Some(g) = preset.and_then(|p| p.group) {
        ctn.set("grpId", Some(g.to_string()));
    }
    ctn.set("nodeType", Some(node_type(e.start).to_owned()));
    par(with_kids(
        ctn,
        vec![
            cond_delay(local_delay),
            with_kids(El::new("p:childTnLst"), acts),
        ],
    ))
}

/// 動作の要素を作れない効果は、元の timing の同じ効果の XML を写す（種類・対象・プリセットで探す）。
fn copy_original(
    e: &Effect,
    local_delay: u32,
    originals: &[El],
    ids: &mut Ids,
) -> Result<El, SaveError> {
    let found = originals.iter().find(|p| {
        let Some(c) = p.child("p:cTn") else {
            return false;
        };
        let (mut spid, mut clr) = (None, false);
        p.walk(&mut |x| {
            if x.name == "p:spTgt" {
                spid = spid.take().or(x.attr("spid").map(str::to_owned));
            }
            clr |= x.name == "p:animClr";
        });
        let want_preset = match e.kind {
            EffectKind::Other(id) => Some(id),
            _ => e.preset.map(|p| p.id),
        };
        spid.as_deref() == Some(e.shape_id.to_string().as_str())
            && c.attr("presetClass") == class_str(e.class)
            && want_preset
                .is_none_or(|w| c.attr("presetID").and_then(|v| v.parse().ok()).unwrap_or(0) == w)
            && (clr == matches!(e.kind, EffectKind::ColorChange))
    });
    let mut el = found.cloned().ok_or(UNSUPPORTED)?;
    el.walk_mut(&mut |x| {
        if x.name == "p:cTn" && x.attr("id").is_some() {
            x.set("id", Some(ids.next().to_string()));
        }
    });
    if let Some(c) = el.child_mut("p:cTn") {
        c.set("nodeType", Some(node_type(e.start).to_owned()));
        if let Some(cond) = c.path_mut(&["p:stCondLst", "p:cond"]) {
            cond.set("delay", Some(local_delay.to_string()));
        }
    }
    Ok(el)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raw::Doc;

    const NS: &str = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

    fn ef(shape_id: u32, class: EffectClass, kind: EffectKind) -> Effect {
        Effect {
            shape_id,
            class,
            kind,
            start: EffectStart::OnClick,
            delay_ms: 0,
            duration_ms: 500,
            motion_path: None,
            preset: None,
        }
    }

    fn step(on_click: bool, effects: Vec<Effect>) -> AnimationStep {
        AnimationStep {
            on_click,
            trigger_shape: None,
            effects,
        }
    }

    /// `orig`（`p:cSld` の後ろに置く XML）を `old` から `now` に書き直し、出来た `p:timing` の XML を返す。
    fn run(
        orig: &str,
        old: &[AnimationStep],
        now: &[AnimationStep],
    ) -> Result<Option<String>, SaveError> {
        let src = format!(r#"<p:sld {NS}><p:cSld/>{orig}</p:sld>"#);
        let mut root = Doc::parse(src.as_bytes()).unwrap().root; // allow-compliance
        write_timing(&mut root, old, now)?;
        Ok(root.child("p:timing").map(|t| {
            let mut out = Vec::new();
            t.write(&mut out);
            String::from_utf8(out).unwrap() // allow-compliance
        }))
    }

    fn ok(orig: &str, old: &[AnimationStep], now: &[AnimationStep]) -> String {
        run(orig, old, now).unwrap().unwrap() // allow-compliance
    }

    fn effect_xml(e: &Effect, ids: u32) -> String {
        let mut out = Vec::new();
        effect_par(e, 0, &[], &mut Ids(ids))
            .unwrap() // allow-compliance
            .write(&mut out);
        String::from_utf8(out).unwrap() // allow-compliance
    }

    fn appear_step(on_click: bool) -> [AnimationStep; 1] {
        let start = if on_click {
            EffectStart::OnClick
        } else {
            EffectStart::AfterPrevious
        };
        let e = Effect {
            start,
            ..ef(4, EffectClass::Entrance, EffectKind::Appear)
        };
        [step(on_click, vec![e])]
    }

    #[test]
    fn effect_count_limit_boundary() {
        let orig = |n: usize| {
            format!(
                "<p:timing><p:x>{}</p:x></p:timing>",
                r#"<p:par><p:cTn presetClass="entr"/></p:par>"#.repeat(n)
            )
        };
        let now = appear_step(true);
        // ちょうど上限なら書き直せる・1つ超えると書き直さない
        assert!(run(&orig(timing::MAX_EFFECTS), &[], &now).is_ok());
        assert!(matches!(
            run(&orig(timing::MAX_EFFECTS + 1), &[], &now),
            Err(SaveError::Unsupported(_))
        ));
    }

    #[test]
    fn new_timing_is_exact() {
        let want = concat!(
            r#"<p:timing><p:tnLst><p:par><p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"><p:childTnLst>"#,
            r#"<p:seq concurrent="1" nextAc="seek"><p:cTn id="2" dur="indefinite" nodeType="mainSeq"><p:childTnLst>"#,
            // 採番順: 動作の cTn → 効果 → 組 → クリック
            r#"<p:par><p:cTn id="6" fill="hold"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst><p:childTnLst>"#,
            r#"<p:par><p:cTn id="5" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst>"#,
            r#"<p:par><p:cTn id="4" presetClass="entr" fill="hold" nodeType="clickEffect"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst>"#,
            r#"<p:set><p:cBhvr><p:cTn id="3" dur="500" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst></p:cTn>"#,
            r#"<p:tgtEl><p:spTgt spid="4"/></p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr>"#,
            r#"<p:to><p:strVal val="visible"/></p:to></p:set>"#,
            r#"</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>"#,
            r#"</p:childTnLst></p:cTn>"#,
            r#"<p:prevCondLst><p:cond evt="onPrev" delay="0"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>"#,
            r#"<p:nextCondLst><p:cond evt="onNext" delay="0"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>"#,
            r#"</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"#,
        );
        assert_eq!(ok("", &[], &appear_step(true)), want);
    }

    #[test]
    fn ids_continue_after_the_largest_existing_id() {
        let orig = r#"<p:timing><p:tnLst><p:par><p:cTn id="1" nodeType="tmRoot"><p:childTnLst><p:seq><p:cTn id="2" nodeType="mainSeq"><p:childTnLst/></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst><p:bldLst><p:x/><p:cTn id="30"/></p:bldLst></p:timing>"#;
        let now = [step(
            true,
            vec![
                ef(4, EffectClass::Entrance, EffectKind::Fade),
                ef(5, EffectClass::Entrance, EffectKind::Appear),
            ],
        )];
        let got = ok(orig, &[], &now);
        let ids: Vec<&str> = got
            .split("<p:cTn id=\"")
            .skip(1)
            .filter_map(|s| s.split('"').next())
            .collect();
        // 元の id（1・2）は残り、新しい id は最大の 30 の次から重ならずに増える
        assert_eq!(ids[..2], ["1", "2"]);
        assert_eq!(ids.last(), Some(&"30"));
        let mut new: Vec<u32> = ids[2..ids.len() - 1]
            .iter()
            .filter_map(|s| s.parse().ok())
            .collect();
        new.sort_unstable();
        // 動作: Fade=2（set・animEffect）+ Appear=1、効果2、組1、クリック1
        assert_eq!(new, (31..38).collect::<Vec<u32>>());
        // bldLst など他の部分は残る
        assert!(got.contains(r#"<p:bldLst><p:x/><p:cTn id="30"/></p:bldLst>"#));
    }

    #[test]
    fn unchanged_or_emptied_animation() {
        let orig = "<p:timing><p:keep/></p:timing>";
        let s = appear_step(true);
        // 同じなら触らない
        assert_eq!(ok(orig, &s, &s), orig);
        // 空にすると p:timing を消す
        assert_eq!(run(orig, &s, &[]).unwrap(), None); // allow-compliance
    }

    #[test]
    fn main_seq_id_is_the_main_sequence_cond_target() {
        let orig = |id: u32| {
            format!(
                r#"<p:timing><p:tnLst><p:par><p:cTn id="1" nodeType="tmRoot"><p:childTnLst><p:seq><p:cTn id="{id}" nodeType="mainSeq"><p:childTnLst/></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"#
            )
        };
        let now = appear_step(false);
        assert!(ok(&orig(7), &[], &now).contains(r#"<p:tn val="7"/>"#));
        // mainSeq が無い元・timing が無いときは 2
        assert!(ok("", &[], &now).contains(r#"<p:tn val="2"/>"#));
        let no_main = r#"<p:timing><p:tnLst><p:par><p:cTn id="1" nodeType="tmRoot"><p:childTnLst/></p:cTn></p:par></p:tnLst></p:timing>"#;
        assert!(ok(no_main, &[], &now).contains(r#"<p:tn val="2"/>"#));
        // クリックで始まる手順には onBegin の条件を付けない
        assert!(!ok("", &[], &appear_step(true)).contains("onBegin"));
        assert_eq!(ok("", &[], &now).matches("onBegin").count(), 1);
    }

    #[test]
    fn install_keeps_the_existing_skeleton() {
        let now = appear_step(true);
        // 根の cTn が空でも、そのまま使う
        let empty =
            r#"<p:timing><p:tnLst><p:par><p:cTn id="1" keep="r"/></p:par></p:tnLst></p:timing>"#;
        assert!(ok(empty, &[], &now).contains(r#"<p:cTn id="1" keep="r">"#));
        let rich = concat!(
            r#"<p:timing><p:tnLst><p:par><p:cTn id="1" keep="r"><p:childTnLst>"#,
            r#"<p:seq><p:cTn id="9" nodeType="other"><p:childTnLst><p:old/></p:childTnLst></p:cTn></p:seq>"#,
            r#"<p:seq><p:cTn id="2" nodeType="mainSeq"><p:childTnLst><p:oldclick/></p:childTnLst></p:cTn></p:seq>"#,
            r#"<p:seq><p:cTn id="8" nodeType="interactiveSeq"><p:childTnLst><p:oldinter/></p:childTnLst></p:cTn></p:seq>"#,
            r#"</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"#
        );
        let got = ok(rich, &[], &now);
        assert!(got.contains(r#"<p:cTn id="1" keep="r">"#), "{got}");
        assert!(got.contains("<p:old/>"), "別の seq は残す: {got}");
        assert!(!got.contains("oldclick"), "主シーケンスは入れ替える: {got}");
        assert!(!got.contains("oldinter"), "対話シーケンスは作り直す: {got}");
        assert!(got.contains(r#"spid="4""#));
        // 主シーケンスが無ければ先頭に足す
        let only_old = r#"<p:timing><p:tnLst><p:par><p:cTn id="1"><p:childTnLst><p:seq><p:cTn id="9" nodeType="other"><p:childTnLst><p:old/></p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"#;
        let got = ok(only_old, &[], &now);
        assert!(
            got.find(r#"nodeType="mainSeq""#) < got.find("<p:old/>"),
            "{got}"
        );
    }

    #[test]
    fn groups_split_by_start_and_delay() {
        let at = |start, delay_ms| Effect {
            start,
            delay_ms,
            ..ef(4, EffectClass::Entrance, EffectKind::Appear)
        };
        // 組の cTn（fill="hold" だけ）の遅れを順に取り出す
        let group_delays = |effs: Vec<Effect>| -> Vec<String> {
            let got = ok("", &[], &[step(true, effs)]);
            let tag = r#"" fill="hold"><p:stCondLst><p:cond delay=""#;
            got.split(r#"<p:cTn id=""#)
                .filter_map(|c| c.split_once(tag))
                .filter(|(id, _)| id.chars().all(|c| c.is_ascii_digit()))
                .filter_map(|(_, rest)| rest.split('"').next())
                .filter(|d| *d != "indefinite")
                .map(str::to_owned)
                .collect()
        };
        // 組の遅れは先頭の効果の遅れ、効果の中の遅れは差分
        let mixed = vec![
            at(EffectStart::OnClick, 100),
            at(EffectStart::WithPrevious, 400),
        ];
        assert_eq!(group_delays(mixed.clone()), ["100"]);
        let got = ok("", &[], &[step(true, mixed)]);
        assert!(got.contains(r#"nodeType="withEffect"><p:stCondLst><p:cond delay="300"/>"#));
        // 遅れが前より小さい同時の効果は新しい組
        assert_eq!(
            group_delays(vec![
                at(EffectStart::OnClick, 500),
                at(EffectStart::WithPrevious, 100)
            ]),
            ["500", "100"]
        );
        // 前の後は遅れが大きくても新しい組
        assert_eq!(
            group_delays(vec![
                at(EffectStart::OnClick, 0),
                at(EffectStart::AfterPrevious, 800)
            ]),
            ["0", "800"]
        );
    }

    #[test]
    fn exit_and_fade_attributes() {
        let appear_out = effect_xml(&ef(4, EffectClass::Exit, EffectKind::Appear), 10);
        assert!(
            appear_out.contains(r#"<p:strVal val="hidden"/>"#),
            "{appear_out}"
        );
        assert!(appear_out.contains(r#"presetClass="exit""#));
        let appear_in = effect_xml(&ef(4, EffectClass::Entrance, EffectKind::Appear), 10);
        assert!(appear_in.contains(r#"<p:strVal val="visible"/>"#));
        let fade_out = effect_xml(&ef(4, EffectClass::Exit, EffectKind::Fade), 10);
        assert!(
            fade_out.contains(r#"transition="out" filter="fade""#),
            "{fade_out}"
        );
        let fade_in = effect_xml(&ef(4, EffectClass::Entrance, EffectKind::Fade), 10);
        assert!(fade_in.contains(r#"transition="in" filter="fade""#));
        // 属性名の一覧は set の1つだけ（fade の動作には付けない）
        assert_eq!(fade_in.matches("<p:attrNameLst>").count(), 1);
        let spin = effect_xml(
            &ef(4, EffectClass::Emphasis, EffectKind::Spin { by: 90 }),
            10,
        );
        assert!(spin.contains("<p:attrName>r</p:attrName>"), "{spin}");
        let scale = effect_xml(
            &ef(
                4,
                EffectClass::Emphasis,
                EffectKind::Scale { by_x: 1, by_y: 2 },
            ),
            10,
        );
        assert!(!scale.contains("attrNameLst"), "{scale}");
    }

    #[test]
    fn default_preset_per_kind() {
        // 与えた preset（Fade の id 10）で読み戻せない種類は、種類の既定の preset で作り直す
        let wrong = Some(EffectPreset {
            id: 10,
            subtype: 0,
            group: None,
        });
        let cases = [
            (EffectKind::Appear, 1),
            (EffectKind::Spin { by: 90 }, 8),
            (EffectKind::Scale { by_x: 10, by_y: 10 }, 6),
            (EffectKind::Motion, 0),
        ];
        for (kind, id) in cases {
            let e = Effect {
                preset: wrong,
                ..ef(4, EffectClass::Entrance, kind)
            };
            let xml = effect_xml(&e, 10);
            let want = format!(
                r#"presetID="{id}" presetClass="entr" presetSubtype="0" fill="hold" grpId="0""#
            );
            assert!(xml.contains(&want), "{kind:?}: {xml}");
        }
        let e = Effect {
            preset: Some(EffectPreset {
                id: 2,
                subtype: 8,
                group: None,
            }),
            ..ef(4, EffectClass::Entrance, EffectKind::Fade)
        };
        let want = r#"presetID="10" presetClass="entr" presetSubtype="0""#;
        assert!(effect_xml(&e, 10).contains(want));
    }

    fn color_change_orig() -> String {
        let one = |id: u32, preset: u32, ctn: &str| {
            format!(
                r#"<p:par><p:cTn id="{id}" presetID="{preset}" presetClass="emph" nodeType="clickEffect"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst><p:animClr><p:cBhvr><p:cTn{ctn} dur="500"/><p:tgtEl><p:spTgt spid="4"/></p:tgtEl></p:cBhvr><p:foo id="keep"/></p:animClr></p:childTnLst></p:cTn></p:par>"#
            )
        };
        let click = format!(
            r#"<p:par><p:cTn id="50" fill="hold"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst><p:childTnLst>{}{}</p:childTnLst></p:cTn></p:par>"#,
            one(51, 5, r#" id="61""#),
            one(52, 15, ""),
        );
        format!(
            r#"<p:timing><p:tnLst><p:par><p:cTn id="1" nodeType="tmRoot"><p:childTnLst><p:seq><p:cTn id="2" nodeType="mainSeq"><p:childTnLst>{click}</p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"#
        )
    }

    #[test]
    fn copies_original_effects_it_cannot_build() {
        let orig = color_change_orig();
        let cc = |preset: u32| Effect {
            preset: Some(EffectPreset {
                id: preset,
                subtype: 0,
                group: None,
            }),
            ..ef(4, EffectClass::Emphasis, EffectKind::ColorChange)
        };
        let old = [step(true, vec![cc(5), cc(15)])];
        let now = [step(true, vec![cc(5)])];
        let got = ok(&orig, &old, &now);
        assert!(
            got.contains(r#"presetID="5""#) && !got.contains(r#"presetID="15""#),
            "{got}"
        );
        // 写した中の cTn は採番し直す（元の 61 は残らない）。cTn 以外の id は触らない
        assert!(!got.contains(r#"id="61""#), "{got}");
        assert!(got.contains(r#"<p:foo id="keep"/>"#));
        // id の無い cTn に id を足さない
        let got = ok(&orig, &old, &[step(true, vec![cc(15)])]);
        assert!(got.contains(r#"<p:cTn dur="500"/>"#), "{got}");
        // 写した効果の nodeType は今の値にする
        let mut with = cc(15);
        with.start = EffectStart::WithPrevious;
        let got = ok(&orig, &old, &[step(true, vec![cc(5), with])]);
        assert!(
            got.contains(r#"presetID="15" presetClass="emph" nodeType="withEffect""#),
            "{got}"
        );
        // 元に無い効果は書けない
        let none = [step(true, vec![cc(77)])];
        assert!(matches!(
            run(&orig, &old, &none),
            Err(SaveError::Unsupported(_))
        ));
    }

    #[test]
    fn copy_matches_other_by_preset_id() {
        // 不明な効果（Other）は presetID で探す。presetClass だけ・nodeType だけの par も写し元にできる
        let x = r#"<p:childTnLst><p:x><p:tgtEl><p:spTgt spid="4"/></p:tgtEl></p:x></p:childTnLst></p:cTn></p:par>"#;
        let orig = format!(
            concat!(
                r#"<p:timing><p:tnLst><p:par><p:cTn id="1" nodeType="tmRoot"><p:childTnLst><p:seq><p:cTn id="2" nodeType="mainSeq"><p:childTnLst>"#,
                r#"<p:par><p:cTn id="3" fill="hold"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst><p:childTnLst>"#,
                r#"<p:par><p:cTn id="4" presetID="5" presetClass="entr">{x}"#,
                r#"<p:par><p:cTn id="5" presetID="22" presetClass="entr">{x}"#,
                r#"<p:par><p:cTn id="6" presetID="33" nodeType="withEffect">{x}"#,
                r#"</p:childTnLst></p:cTn></p:par>"#,
                r#"</p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"#
            ),
            x = x
        );
        let other = |class, id| Effect {
            duration_ms: 0,
            ..ef(4, class, EffectKind::Other(id))
        };
        let wr = |e: Effect| run(&orig, &[], &[step(true, vec![e])]);
        let got = ok(
            &orig,
            &[],
            &[step(true, vec![other(EffectClass::Entrance, 22)])],
        );
        assert!(
            got.contains(r#"presetID="22""#) && !got.contains(r#"presetID="5""#),
            "{got}"
        );
        // presetClass だけの par
        assert!(wr(other(EffectClass::Entrance, 5)).is_ok());
        // nodeType だけの par（class が Other のもの）
        let got = ok(
            &orig,
            &[],
            &[step(true, vec![other(EffectClass::Other, 33)])],
        );
        assert!(got.contains(r#"presetID="33""#), "{got}");
        // 効果でない par（クリックの par）は写し元にならない
        assert!(matches!(
            wr(other(EffectClass::Other, 0)),
            Err(SaveError::Unsupported(_))
        ));
    }
}
