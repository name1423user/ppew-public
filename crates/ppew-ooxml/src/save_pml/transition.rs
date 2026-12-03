//! 画面切り替え（`p:transition`）の書き直し（M6-T05・AC-037）。
//!
//! 変わった項目（種類・長さ）だけを元の要素に書き、知らない属性（`advClick` など）と子（`p:sndAc` など）は残す。
//! `mc:AlternateContent` の形（PowerPoint 2010 以降）なら2つの分岐を同じ種類にし、長さは `mc:Choice` 側の
//! `p14:dur` と両方の `spd` に書く。`spd` の3段階で表せない長さを素の `p:transition` に書くときは
//! `mc:AlternateContent` の形にする。「なし」は要素ごと消す。

use ppew_core::model::{Direction, EightDirection, InOut, Orient, Transition, TransitionKind};

use super::SLD_ORDER;
use crate::SaveError;
use crate::raw::{El, Kid};

const NS_MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const NS_P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";

/// スライドのルート `root` の画面切り替えを `old`（写し元の値）から `now` に書き直す。
pub(super) fn write_transition(
    root: &mut El,
    old: Option<&Transition>,
    now: Option<&Transition>,
) -> Result<(), SaveError> {
    if old == now {
        return Ok(());
    }
    let Some(now) = now else {
        root.kids
            .retain(|k| !matches!(k, Kid::El(e) if is_transition(e)));
        return Ok(());
    };
    let edit = Edit {
        kind: if old.map(|o| &o.kind) != Some(&now.kind) {
            kind_el(&now.kind)?
        } else {
            None
        },
        dur: (old.map(|o| o.duration_ms) != Some(now.duration_ms)).then_some(now.duration_ms),
    };
    let root_p14 = root.attr("xmlns:p14") == Some(NS_P14);
    let found = root
        .kids
        .iter()
        .position(|k| matches!(k, Kid::El(e) if is_transition(e)));
    let (at, el) = match found.map(|i| (i, root.kids.remove(i))) {
        Some((i, Kid::El(e))) => (i, e),
        // 無ければ `SLD_ORDER` の位置（`p:timing`・`p:extLst` より前）に足す
        _ => {
            let rank = |n: &str| SLD_ORDER.iter().position(|o| *o == n);
            let mine = rank("p:transition");
            let at = root
                .kids
                .iter()
                .position(|k| matches!(k, Kid::El(e) if rank(&e.name) > mine))
                .unwrap_or(root.kids.len());
            (at, El::new("p:transition"))
        }
    };
    let el = if el.local() == "AlternateContent" {
        let mut ac = el;
        let ac_p14 = root_p14 || ac.attr("xmlns:p14") == Some(NS_P14);
        for branch in ac.els_mut() {
            let choice = branch.local() == "Choice";
            let p14 = ac_p14 || branch.attr("xmlns:p14") == Some(NS_P14);
            for t in branch.els_mut().filter(|t| t.name == "p:transition") {
                edit.patch(t, choice, p14);
            }
        }
        ac
    } else {
        let mut t = el;
        let wrap =
            edit.dur.is_some_and(|d| !matches!(d, 500 | 750 | 1000)) && dur_key(&t).is_none();
        if wrap {
            let mut choice = t.clone();
            edit.patch(&mut choice, true, true);
            edit.patch(&mut t, false, false);
            El::new("mc:AlternateContent")
                .with("xmlns:mc", NS_MC)
                .with("xmlns:p14", NS_P14)
                .child_el(
                    El::new("mc:Choice")
                        .with("Requires", "p14")
                        .child_el(choice),
                )
                .child_el(El::new("mc:Fallback").child_el(t))
        } else {
            edit.patch(&mut t, false, false);
            t
        }
    };
    root.kids.insert(at.min(root.kids.len()), Kid::El(el));
    Ok(())
}

/// 画面切り替えの要素か、それを分岐に持つ `mc:AlternateContent` か。
fn is_transition(e: &El) -> bool {
    e.name == "p:transition"
        || (e.local() == "AlternateContent" && e.els().any(|b| b.child("p:transition").is_some()))
}

/// 長さの属性（`p14:dur` など、接頭辞つきの `dur`）の名前。
fn dur_key(t: &El) -> Option<String> {
    t.attrs
        .iter()
        .find(|(k, _)| {
            k.split_once(':')
                .is_some_and(|(p, l)| l == "dur" && p != "xmlns")
        })
        .map(|(k, _)| k.clone())
}

fn kind_el(kind: &TransitionKind) -> Result<Option<El>, SaveError> {
    use TransitionKind as K;
    let dir = |d: &Direction| match d {
        Direction::Left => "l",
        Direction::Right => "r",
        Direction::Up => "u",
        Direction::Down => "d",
    };
    let eight = |d: &EightDirection| match d {
        EightDirection::Left => "l",
        EightDirection::Right => "r",
        EightDirection::Up => "u",
        EightDirection::Down => "d",
        EightDirection::LeftUp => "lu",
        EightDirection::RightUp => "ru",
        EightDirection::LeftDown => "ld",
        EightDirection::RightDown => "rd",
    };
    let orient = |o: &Orient| match o {
        Orient::Horizontal => "horz",
        Orient::Vertical => "vert",
    };
    let in_out = |d: &InOut| match d {
        InOut::In => "in",
        InOut::Out => "out",
    };
    let p = |n: &str| El::new(&format!("p:{n}"));
    Ok(Some(match kind {
        K::Fade => p("fade"),
        K::Push(d) => p("push").with("dir", dir(d)),
        K::Wipe(d) => p("wipe").with("dir", dir(d)),
        K::Cover(d) => p("cover").with("dir", eight(d)),
        K::Pull(d) => p("pull").with("dir", eight(d)),
        K::Strips(d) if eight(d).len() == 2 => p("strips").with("dir", eight(d)),
        K::Cut { thru_black } => p("cut").with("thruBlk", if *thru_black { "1" } else { "0" }),
        K::Dissolve => p("dissolve"),
        K::Circle => p("circle"),
        K::Diamond => p("diamond"),
        K::Newsflash => p("newsflash"),
        K::Plus => p("plus"),
        K::Random => p("random"),
        K::Wedge => p("wedge"),
        K::Blinds(o) => p("blinds").with("dir", orient(o)),
        K::Checker(o) => p("checker").with("dir", orient(o)),
        K::Comb(o) => p("comb").with("dir", orient(o)),
        K::RandomBar(o) => p("randomBar").with("dir", orient(o)),
        K::Zoom(d) => p("zoom").with("dir", in_out(d)),
        K::Split { orient: o, dir } => p("split")
            .with("orient", orient(o))
            .with("dir", in_out(dir)),
        K::Wheel { spokes } => p("wheel").with("spokes", spokes.to_string()),
        // 要素名しか持たない `Other` は作れないので元の子をそのまま残す
        K::Other(_) => return Ok(None),
        // strips の直角の向きなど、出典に無い組み合わせ・今後足す種類は書かない
        _ => {
            return Err(SaveError::Unsupported(
                "この画面切り替えの種類は保存できません",
            ));
        }
    }))
}

/// 変える項目（`None` は元のまま）。
struct Edit {
    kind: Option<El>,
    dur: Option<u32>,
}

impl Edit {
    /// `choice` は `mc:Choice` の中（`p14:dur` を書いてよい）、`p14` は接頭辞 `p14` が宣言済みか。
    fn patch(&self, t: &mut El, choice: bool, p14: bool) {
        if let Some(k) = &self.kind {
            // 種類は最初の子（`p:sndAc`・`p:extLst` より前）
            let pos = t.kids.iter().position(
                |k| matches!(k, Kid::El(e) if e.name != "p:sndAc" && e.name != "p:extLst"),
            );
            match pos {
                Some(i) => {
                    if let Some(slot) = t.kids.get_mut(i) {
                        *slot = Kid::El(k.clone());
                    }
                }
                None => t.kids.insert(0, Kid::El(k.clone())),
            }
        }
        if let Some(d) = self.dur {
            let spd = match d {
                0..625 => "fast",
                625..875 => "med",
                _ => "slow",
            };
            t.set("spd", Some(spd.to_owned()));
            match dur_key(t) {
                Some(k) => t.set(&k, Some(d.to_string())),
                None if choice => {
                    if !p14 {
                        t.set("xmlns:p14", Some(NS_P14.to_owned()));
                    }
                    t.set("p14:dur", Some(d.to_string()));
                }
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raw::Doc;

    const NS: &str = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

    fn run(inner: &str, old: Option<Transition>, now: Option<Transition>) -> String {
        let src = format!(r#"<p:sld {NS}><p:cSld/>{inner}</p:sld>"#);
        let mut root = Doc::parse(src.as_bytes()).unwrap().root; // allow-compliance
        write_transition(&mut root, old.as_ref(), now.as_ref()).unwrap(); // allow-compliance
        let mut out = Vec::new();
        root.write(&mut out);
        let s = String::from_utf8(out).unwrap(); // allow-compliance
        s.trim_start_matches(&format!(r#"<p:sld {NS}><p:cSld/>"#))
            .trim_end_matches("</p:sld>")
            .to_owned()
    }

    fn tr(kind: TransitionKind, duration_ms: u32) -> Option<Transition> {
        Some(Transition { kind, duration_ms })
    }

    #[test]
    fn new_transition_goes_before_timing() {
        assert_eq!(
            run(
                "<p:timing/><p:extLst/>",
                None,
                tr(TransitionKind::Push(Direction::Up), 750)
            ),
            r#"<p:transition spd="med"><p:push dir="u"/></p:transition><p:timing/><p:extLst/>"#
        );
        // spd で表せない長さは AlternateContent の形
        assert_eq!(
            run("", None, tr(TransitionKind::Fade, 2000)),
            concat!(
                r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main">"#,
                r#"<mc:Choice Requires="p14"><p:transition spd="slow" p14:dur="2000"><p:fade/></p:transition></mc:Choice>"#,
                r#"<mc:Fallback><p:transition spd="slow"><p:fade/></p:transition></mc:Fallback></mc:AlternateContent>"#
            )
        );
    }

    #[test]
    fn keeps_unknown_attrs_and_children() {
        let src = r#"<p:transition spd="fast" advClick="0" advTm="3000"><p:wipe/><p:sndAc><p:stSnd/></p:sndAc></p:transition><p:timing/>"#;
        assert_eq!(
            run(
                src,
                tr(TransitionKind::Wipe(Direction::Left), 500),
                tr(TransitionKind::Fade, 500)
            ),
            r#"<p:transition spd="fast" advClick="0" advTm="3000"><p:fade/><p:sndAc><p:stSnd/></p:sndAc></p:transition><p:timing/>"#
        );
        // 種類だけ同じなら子は触らない（読めない属性の付いた種類の要素も残る）
        let src = r#"<p:transition><p:wipe x="1"/></p:transition>"#;
        assert_eq!(
            run(
                src,
                tr(TransitionKind::Wipe(Direction::Left), 500),
                tr(TransitionKind::Wipe(Direction::Left), 1000)
            ),
            r#"<p:transition spd="slow"><p:wipe x="1"/></p:transition>"#
        );
        // 未対応の種類は長さだけ変えても種類の要素を残す
        let src = r#"<p:transition><p:cut thruBlk="1"/></p:transition>"#;
        assert_eq!(
            run(
                src,
                tr(TransitionKind::Other("p:cut".into()), 500),
                tr(TransitionKind::Other("p:cut".into()), 750)
            ),
            r#"<p:transition spd="med"><p:cut thruBlk="1"/></p:transition>"#
        );
    }

    #[test]
    fn alternate_content_branches_match() {
        let src = concat!(
            r#"<mc:AlternateContent xmlns:mc="m" xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main">"#,
            r#"<mc:Choice Requires="p14"><p:transition spd="slow" p14:dur="1250"><p14:vortex dir="r"/></p:transition></mc:Choice>"#,
            r#"<mc:Fallback><p:transition spd="slow"><p:fade/></p:transition></mc:Fallback></mc:AlternateContent><p:timing/>"#
        );
        assert_eq!(
            run(
                src,
                tr(TransitionKind::Fade, 1250),
                tr(TransitionKind::Push(Direction::Down), 600)
            ),
            concat!(
                r#"<mc:AlternateContent xmlns:mc="m" xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main">"#,
                r#"<mc:Choice Requires="p14"><p:transition spd="fast" p14:dur="600"><p:push dir="d"/></p:transition></mc:Choice>"#,
                r#"<mc:Fallback><p:transition spd="fast"><p:push dir="d"/></p:transition></mc:Fallback></mc:AlternateContent><p:timing/>"#
            )
        );
        // 「なし」は分岐ごと消す。ほかの要素は残る
        assert_eq!(
            run(src, tr(TransitionKind::Fade, 1250), None),
            "<p:timing/>"
        );
        // 長さが dur を持たない Choice: 宣言を足して書く
        let src = r#"<mc:AlternateContent xmlns:mc="m"><mc:Choice Requires="p14"><p:transition><p:fade/></p:transition></mc:Choice><mc:Fallback><p:transition><p:fade/></p:transition></mc:Fallback></mc:AlternateContent>"#;
        let out = run(
            src,
            tr(TransitionKind::Fade, 500),
            tr(TransitionKind::Fade, 1500),
        );
        assert!(
            out.contains(r#"<p:transition spd="slow" xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main" p14:dur="1500">"#),
            "{out}"
        );
    }

    #[test]
    fn existing_dur_attr_is_rewritten_in_place() {
        // 接頭辞つきの dur だけを長さとみなす（`a:x`・`xmlns:*` は違う）。dur があれば包まない
        let src = r#"<p:transition xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main" xmlns:a="a" a:x="1" p14:dur="1250" spd="slow"><p:fade/></p:transition>"#;
        assert_eq!(
            run(
                src,
                tr(TransitionKind::Fade, 1250),
                tr(TransitionKind::Fade, 2000)
            ),
            r#"<p:transition xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main" xmlns:a="a" a:x="1" p14:dur="2000" spd="slow"><p:fade/></p:transition>"#
        );
    }

    #[test]
    fn p14_declared_on_ac_or_choice_is_not_repeated() {
        let p14 = r#"xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main""#;
        let want = r#"<p:transition spd="slow" p14:dur="1500">"#;
        for src in [
            format!(
                r#"<mc:AlternateContent xmlns:mc="m" {p14}><mc:Choice Requires="p14"><p:transition><p:fade/></p:transition></mc:Choice><mc:Fallback><p:transition><p:fade/></p:transition></mc:Fallback></mc:AlternateContent>"#
            ),
            format!(
                r#"<mc:AlternateContent xmlns:mc="m"><mc:Choice Requires="p14" {p14}><p:transition><p:fade/></p:transition></mc:Choice><mc:Fallback><p:transition><p:fade/></p:transition></mc:Fallback></mc:AlternateContent>"#
            ),
        ] {
            let out = run(
                &src,
                tr(TransitionKind::Fade, 500),
                tr(TransitionKind::Fade, 1500),
            );
            assert!(out.contains(want), "{out}");
        }
    }

    #[test]
    fn unrelated_alternate_content_is_kept() {
        let other = r#"<mc:AlternateContent xmlns:mc="m"><mc:Choice Requires="p14"><p:foo/></mc:Choice></mc:AlternateContent>"#;
        let src = format!(r#"<p:transition><p:fade/></p:transition>{other}"#);
        assert_eq!(run(&src, tr(TransitionKind::Fade, 500), None), other);
    }

    /// 種類ごとに「書いて読み戻すと同じ」（transition_edit_roundtrip）。
    #[test]
    fn transition_edit_roundtrip_every_kind() {
        use TransitionKind as K;
        use ppew_core::model::{InOut as I, Orient as O};
        let mut kinds = vec![
            K::Fade,
            K::Push(Direction::Down),
            K::Wipe(Direction::Right),
            K::Cut { thru_black: true },
            K::Cut { thru_black: false },
            K::Dissolve,
            K::Circle,
            K::Diamond,
            K::Newsflash,
            K::Plus,
            K::Random,
            K::Wedge,
            K::Zoom(I::Out),
            K::Zoom(I::In),
            K::Wheel { spokes: 8 },
        ];
        for o in [O::Horizontal, O::Vertical] {
            kinds.extend([K::Blinds(o), K::Checker(o), K::Comb(o), K::RandomBar(o)]);
            for d in [I::In, I::Out] {
                kinds.push(K::Split { orient: o, dir: d });
            }
        }
        for d in [
            EightDirection::Left,
            EightDirection::Right,
            EightDirection::Up,
            EightDirection::Down,
            EightDirection::LeftUp,
            EightDirection::RightUp,
            EightDirection::LeftDown,
            EightDirection::RightDown,
        ] {
            kinds.extend([K::Cover(d), K::Pull(d)]);
        }
        kinds.extend([
            K::Strips(EightDirection::LeftUp),
            K::Strips(EightDirection::RightDown),
        ]);
        for kind in kinds {
            let want = Transition {
                kind,
                duration_ms: 750,
            };
            let xml = run("", None, Some(want.clone()));
            let doc =
                crate::xml::parse(format!(r#"<p:sld {NS}>{xml}</p:sld>"#).as_bytes()).unwrap(); // allow-compliance
            assert_eq!(crate::pml::timing::transition(&doc), Some(want), "{xml}");
        }
        // 書けない種類は Unsupported
        let mut root = Doc::parse(format!(r#"<p:sld {NS}/>"#).as_bytes())
            .unwrap()
            .root; // allow-compliance
        let bad = tr(TransitionKind::Strips(EightDirection::Left), 500);
        assert!(write_transition(&mut root, None, bad.as_ref()).is_err());
    }

    #[test]
    fn unknown_dir_stays_other() {
        let doc =
            |x: &str| crate::xml::parse(format!(r#"<p:sld {NS}>{x}</p:sld>"#).as_bytes()).unwrap(); // allow-compliance
        let k = |x: &str| crate::pml::timing::transition(&doc(x)).map(|t| t.kind);
        assert_eq!(
            k(r#"<p:transition><p:cover dir="zz"/></p:transition>"#),
            Some(TransitionKind::Other("p:cover".into()))
        );
        assert_eq!(
            k(r#"<p:transition><p:strips dir="l"/></p:transition>"#),
            Some(TransitionKind::Other("p:strips".into()))
        );
        // Other のままなら長さだけ変えても元の子が残る
        let src = r#"<p:transition><p:cover dir="zz"/></p:transition>"#;
        let o = || TransitionKind::Other("p:cover".into());
        assert_eq!(
            run(src, tr(o(), 500), tr(o(), 750)),
            r#"<p:transition spd="med"><p:cover dir="zz"/></p:transition>"#
        );
    }

    #[test]
    fn changing_to_other_keeps_the_existing_kind_element() {
        // 要素名しか持たない Other へ変えても書き込みは失敗せず、元の子はそのまま
        let src = r#"<p:transition spd="med"><p:cut thruBlk="1"/></p:transition>"#;
        assert_eq!(
            run(
                src,
                tr(TransitionKind::Fade, 750),
                tr(TransitionKind::Other("p:cut".into()), 750)
            ),
            src
        );
    }

    #[test]
    fn same_transition_is_untouched() {
        let src = r#"<p:transition spd="med"><p:push dir="u"/></p:transition>"#;
        let t = tr(TransitionKind::Push(Direction::Up), 750);
        assert_eq!(run(src, t.clone(), t), src);
    }
}
