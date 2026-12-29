//! スタイル（`styles.xml`）と番号（`numbering.xml`）の定義の書き直し（WR-M5-1b）。
//! 変えた定義だけ書き、他の要素は元のバイト列のまま。
//!
//! shortcut: スタイルは文字の太字・斜体・大きさと段落の書式だけ書き直せる。名前・継承元・種類の
//! 変更は `Unsupported`。番号は水準の開始・形式・文字と `num` の `abstractNumId` だけ。

use super::body::{ppr_inner, rpr_inner};
use super::parts::append_to_root;
use super::raw::{Raw, build_kids, esc, parse_raw, splice};
use crate::model::*;
use ppew_ooxml::SaveError;
use std::ops::Range;

type Rep = (Range<usize>, Vec<u8>);

fn wrap(pfx: &str, name: &str, inner: Vec<u8>) -> Vec<u8> {
    if inner.is_empty() {
        return vec![];
    }
    [
        format!("<{pfx}{name}>").into_bytes(),
        inner,
        format!("</{pfx}{name}>").into_bytes(),
    ]
    .concat()
}

fn rpr_vals(r: Option<&Raw>) -> (Option<bool>, Option<bool>, Option<u32>) {
    let f = |n: &str| {
        r.and_then(|r| r.kid(n))
            .map(|k| !matches!(k.attr("val"), Some("0" | "false" | "off")))
    };
    (
        f("b"),
        f("i"),
        r.and_then(|r| r.kid("sz")?.attr("val")?.trim().parse().ok()),
    )
}

fn style_open(pfx: &str, s: &Style) -> String {
    format!(
        "<{pfx}style {pfx}type=\"{}\" {pfx}styleId=\"{}\"{}>",
        if s.is_paragraph {
            "paragraph"
        } else {
            "character"
        },
        esc(&s.id),
        if s.is_default {
            format!(" {pfx}default=\"1\"")
        } else {
            String::new()
        }
    )
}

pub(super) fn new_style(xml: &[u8], pfx: &str, s: &Style) -> Vec<u8> {
    let mut v = style_open(pfx, s).into_bytes();
    v.extend(format!("<{pfx}name {pfx}val=\"{}\"/>", esc(&s.name)).into_bytes());
    if let Some(b) = &s.based_on {
        v.extend(format!("<{pfx}basedOn {pfx}val=\"{}\"/>", esc(b)).into_bytes());
    }
    let none = ParaProps::default();
    v.extend(wrap(
        pfx,
        "pPr",
        ppr_inner(xml, pfx, None, (&none, &s.para), (None, None), (None, None)),
    ));
    v.extend(wrap(
        pfx,
        "rPr",
        rpr_inner(
            xml,
            pfx,
            None,
            (None, None, None),
            (s.bold, s.italic, s.size),
        ),
    ));
    v.extend(format!("</{pfx}style>").into_bytes());
    v
}

fn rewrite_style(
    xml: &[u8],
    pfx: &str,
    raw: &Raw,
    o: &Style,
    s: &Style,
    reps: &mut Vec<Rep>,
) -> Result<(), SaveError> {
    if (&o.name, &o.based_on, o.is_paragraph, o.is_default)
        != (&s.name, &s.based_on, s.is_paragraph, s.is_default)
    {
        return Err(SaveError::Unsupported(
            "スタイルの名前・継承元・種類の変更の保存にはまだ対応していません",
        ));
    }
    let tail = ["rPr", "tblPr", "trPr", "tcPr", "tblStylePr"];
    let before_tail = raw
        .kids
        .iter()
        .find(|k| tail.contains(&k.name.as_str()))
        .map_or(raw.close_start, |k| k.start);
    if o.para != s.para {
        let old = raw.kid("pPr");
        let inner = ppr_inner(
            xml,
            pfx,
            old,
            (&o.para, &s.para),
            (None, None),
            (None, None),
        );
        let range = old.map_or(before_tail..before_tail, |k| k.start..k.end);
        reps.push((range, wrap(pfx, "pPr", inner)));
    }
    if (o.bold, o.italic, o.size) != (s.bold, s.italic, s.size) {
        let old = raw.kid("rPr");
        let inner = rpr_inner(xml, pfx, old, rpr_vals(old), (s.bold, s.italic, s.size));
        let range = match old {
            Some(k) => k.start..k.end,
            None => {
                let at = raw
                    .kids
                    .iter()
                    .find(|k| tail[1..].contains(&k.name.as_str()))
                    .map_or(raw.close_start, |k| k.start);
                at..at
            }
        };
        reps.push((range, wrap(pfx, "rPr", inner)));
    }
    Ok(())
}

/// 変わっていなければ `None`。
pub(super) fn styles_xml(
    xml: &[u8],
    orig: &[Style],
    now: &[Style],
) -> Result<Option<Vec<u8>>, SaveError> {
    if orig == now {
        return Ok(None);
    }
    let root = parse_raw(xml)?;
    let pfx = root.prefix();
    let mut reps: Vec<Rep> = Vec::new();
    for o in orig {
        let raw = root.kids.get(o.source.index).ok_or(SaveError::Broken)?;
        match now.iter().find(|s| s.id == o.id) {
            None => reps.push((raw.start..raw.end, vec![])),
            // mutants: equivalent — 同じスタイルを書き直しても何も置き換えないので、条件を常に真にしても出力は同じ
            Some(s) if s != o => rewrite_style(xml, pfx, raw, o, s, &mut reps)?,
            Some(_) => {}
        }
    }
    let added: Vec<u8> = now
        .iter()
        .filter(|s| !orig.iter().any(|o| o.id == s.id))
        .flat_map(|s| new_style(xml, pfx, s))
        .collect();
    if !added.is_empty() {
        reps.push((root.close_start..root.close_start, added));
    }
    Ok(Some(splice(xml, reps)))
}

const LVL_ORDER: &[&str] = &[
    "start",
    "numFmt",
    "lvlRestart",
    "pStyle",
    "isLgl",
    "suff",
    "lvlText",
    "lvlPicBulletId",
    "legacy",
    "lvlJc",
    "pPr",
    "rPr",
];

fn lvl_groups(
    l: &NumLevel,
    pfx: &str,
    o: Option<&NumLevel>,
) -> Vec<(&'static [&'static str], bool, String)> {
    let val = |n: &str, v: &str| format!("<{pfx}{n} {pfx}val=\"{}\"/>", esc(v));
    vec![
        (
            &["start"],
            o.is_none_or(|o| o.start != l.start),
            val("start", &l.start.to_string()),
        ),
        (
            &["numFmt"],
            o.is_none_or(|o| o.fmt != l.fmt),
            val("numFmt", &l.fmt),
        ),
        (
            &["lvlText"],
            o.is_none_or(|o| o.text != l.text),
            val("lvlText", &l.text),
        ),
    ]
}

fn new_lvl(xml: &[u8], pfx: &str, l: &NumLevel) -> Vec<u8> {
    let mut v = format!("<{pfx}lvl {pfx}ilvl=\"{}\">", l.level).into_bytes();
    v.extend(build_kids(xml, None, LVL_ORDER, &lvl_groups(l, pfx, None)));
    // 字下げは画面の既定（page_display の段ごとに 36pt、ぶら下げ 18pt）と同じ値を書く。
    let left = 720 * (l.level.min(8) + 1);
    v.extend(
        format!("<{pfx}pPr><{pfx}ind {pfx}left=\"{left}\" {pfx}hanging=\"360\"/></{pfx}pPr>")
            .bytes(),
    );
    v.extend(format!("</{pfx}lvl>").into_bytes());
    v
}

fn id_of(n: &Raw, key: &str) -> Option<u32> {
    n.attr(key)?.trim().parse().ok()
}

pub(super) fn numbering_xml(
    xml: &[u8],
    orig: &Numbering,
    now: &Numbering,
) -> Result<Option<Vec<u8>>, SaveError> {
    if orig == now {
        return Ok(None);
    }
    let root = parse_raw(xml)?;
    let pfx = root.prefix();
    let mut reps: Vec<Rep> = Vec::new();
    let mut new_abs = Vec::new();
    for a in &now.abstracts {
        let raw = root
            .kids
            .iter()
            .find(|k| k.name == "abstractNum" && id_of(k, "abstractNumId") == Some(a.id));
        let Some(raw) = raw else {
            new_abs.extend(
                [
                    format!("<{pfx}abstractNum {pfx}abstractNumId=\"{}\">", a.id).into_bytes(),
                    a.levels.iter().flat_map(|l| new_lvl(xml, pfx, l)).collect(),
                    format!("</{pfx}abstractNum>").into_bytes(),
                ]
                .concat(),
            );
            continue;
        };
        let Some(oa) = orig.abstracts.iter().find(|o| o.id == a.id) else {
            continue;
        };
        for lv in raw.kids.iter().filter(|k| k.name == "lvl") {
            let il = id_of(lv, "ilvl").unwrap_or(0);
            match (
                a.levels.iter().find(|l| l.level == il),
                oa.levels.iter().find(|l| l.level == il),
            ) {
                (None, _) => reps.push((lv.start..lv.end, vec![])),
                (Some(l), Some(o)) if l != o => {
                    let inner = build_kids(xml, Some(lv), LVL_ORDER, &lvl_groups(l, pfx, Some(o)));
                    reps.push((lv.open_end..lv.close_start, inner));
                }
                _ => {}
            }
        }
        let extra: Vec<u8> = a
            .levels
            .iter()
            .filter(|l| !oa.levels.iter().any(|o| o.level == l.level))
            .flat_map(|l| new_lvl(xml, pfx, l))
            .collect();
        if !extra.is_empty() {
            reps.push((raw.close_start..raw.close_start, extra));
        }
    }
    for raw in root.kids.iter().filter(|k| k.name == "abstractNum") {
        if !now
            .abstracts
            .iter()
            .any(|a| Some(a.id) == id_of(raw, "abstractNumId"))
        {
            reps.push((raw.start..raw.end, vec![]));
        }
    }
    // 根の末尾（`numIdMacAtCleanup` があればその前）
    let end = root
        .kids
        .iter()
        .find(|k| k.name == "numIdMacAtCleanup")
        .map_or(root.close_start, |k| k.start);
    let mut new_nums = Vec::new();
    for n in &now.nums {
        let raw = root
            .kids
            .iter()
            .find(|k| k.name == "num" && id_of(k, "numId") == Some(n.id));
        match (raw, orig.nums.iter().find(|o| o.id == n.id)) {
            (Some(raw), Some(o)) if o != n => {
                let inner = build_kids(
                    xml,
                    Some(raw),
                    &["abstractNumId", "lvlOverride"],
                    &[(
                        &["abstractNumId"],
                        true,
                        format!("<{pfx}abstractNumId {pfx}val=\"{}\"/>", n.abstract_id),
                    )],
                );
                reps.push((raw.open_end..raw.close_start, inner));
            }
            (None, _) => new_nums.extend(
                format!(
                    "<{pfx}num {pfx}numId=\"{}\"><{pfx}abstractNumId {pfx}val=\"{}\"/></{pfx}num>",
                    n.id, n.abstract_id
                )
                .into_bytes(),
            ),
            _ => {}
        }
    }
    for raw in root.kids.iter().filter(|k| k.name == "num") {
        if !now.nums.iter().any(|n| Some(n.id) == id_of(raw, "numId")) {
            reps.push((raw.start..raw.end, vec![]));
        }
    }
    if root.is_empty_el() {
        let add = [new_abs, new_nums].concat();
        return append_to_root(xml, &String::from_utf8_lossy(&add)).map(Some);
    }
    if !new_abs.is_empty() {
        let at = root
            .kids
            .iter()
            .find(|k| k.name == "num")
            .map_or(end, |k| k.start);
        reps.push((at..at, new_abs));
    }
    if !new_nums.is_empty() {
        reps.push((end..end, new_nums));
    }
    Ok(Some(splice(xml, reps)))
}

/// 設定の並びで `mirrorMargins` より前に置くもの。
const BEFORE_MIRROR: [&str; 14] = [
    "writeProtection",
    "view",
    "zoom",
    "removePersonalInformation",
    "removeDateAndTime",
    "doNotDisplayPageBoundaries",
    "displayBackgroundShape",
    "printPostScriptOverText",
    "printFractionalCharacterWidth",
    "printFormsData",
    "embedTrueTypeFonts",
    "embedSystemFonts",
    "saveSubsetFonts",
    "saveFormsData",
];

/// `mirrorMargins` から `trackRevisions` の手前まで。
const BEFORE_TRACK: [&str; 16] = [
    "mirrorMargins",
    "alignBordersAndEdges",
    "bordersDoNotSurroundHeader",
    "bordersDoNotSurroundFooter",
    "gutterAtTop",
    "hideSpellingErrors",
    "hideGrammaticalErrors",
    "activeWritingStyle",
    "proofState",
    "formsDesign",
    "attachedTemplate",
    "linkStyles",
    "stylePaneFormatFilter",
    "stylePaneSortMethod",
    "documentType",
    "mailMerge",
];

/// `settings.xml` の `mirrorMargins` を足すか消す。ほかの設定は元のまま。
pub(super) fn mirror_xml(xml: &[u8], on: bool) -> Result<Option<Vec<u8>>, SaveError> {
    setting_xml(xml, "mirrorMargins", on, &[&BEFORE_MIRROR])
}

/// `settings.xml` の `trackRevisions` を足すか消す。
pub(super) fn track_xml(xml: &[u8], on: bool) -> Result<Option<Vec<u8>>, SaveError> {
    let before: [&[&str]; 3] = [&BEFORE_MIRROR, &BEFORE_TRACK, &["revisionView"]];
    setting_xml(xml, "trackRevisions", on, &before)
}

fn setting_xml(
    xml: &[u8],
    name: &str,
    on: bool,
    before: &[&[&str]],
) -> Result<Option<Vec<u8>>, SaveError> {
    let root = parse_raw(xml)?;
    let p = root.prefix().to_string();
    let el = if on {
        format!("<{p}{name}/>")
    } else {
        String::new()
    };
    let at = match root.kid(name) {
        Some(k) => k.start..k.end,
        None if !on => return Ok(None),
        None if root.is_empty_el() => {
            return super::parts::append_to_root(xml, &el).map(Some);
        }
        None => {
            let next = root
                .kids
                .iter()
                .find(|k| !before.iter().any(|b| b.contains(&&*k.name)));
            let i = next.map_or(root.close_start, |k| k.start);
            i..i
        }
    };
    Ok(Some(splice(xml, vec![(at, el.into_bytes())])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(v: Option<Vec<u8>>) -> String {
        String::from_utf8(v.unwrap_or_default()).unwrap_or_default()
    }

    /// 変えた属性のほかは、元の要素を1バイトも変えない。
    #[test]
    fn style_change_keeps_untouched_run_properties() {
        let (b, i, sz) = (
            "<w:b w:val=\"true\"/>",
            "<w:i w:val=\"false\"/>",
            "<w:sz w:val=\"24\"/><w:szCs w:val=\"20\"/>",
        );
        let xml = format!(
            "<w:styles><w:style w:styleId=\"S\"><w:name w:val=\"S\"/><w:rPr>{b}{i}{sz}</w:rPr></w:style></w:styles>"
        );
        let orig = Style {
            id: "S".into(),
            name: "S".into(),
            bold: Some(true),
            italic: Some(false),
            size: Some(24),
            ..Default::default()
        };
        let run = |change: fn(&mut Style)| {
            let mut s = orig.clone();
            change(&mut s);
            text(styles_xml(xml.as_bytes(), std::slice::from_ref(&orig), &[s]).unwrap_or_default())
        };
        let out = run(|s| s.size = Some(30));
        assert!(out.contains(b) && out.contains(i), "{out}");
        assert!(out.contains("w:val=\"30\""), "{out}");
        let out = run(|s| s.bold = Some(false));
        assert!(
            out.contains(i) && out.contains(sz) && !out.contains(b),
            "{out}"
        );
        let out = run(|s| s.italic = Some(true));
        assert!(
            out.contains(b) && out.contains(sz) && !out.contains(i),
            "{out}"
        );
    }

    fn lvl(level: u32, text: &str) -> NumLevel {
        NumLevel {
            level,
            start: 1,
            fmt: "decimal".into(),
            text: text.into(),
        }
    }

    fn lvl_xml(level: u32, text: &str) -> String {
        format!(
            "<w:lvl w:ilvl=\"{level}\"> <w:start w:val=\"1\"/> <w:numFmt w:val=\"decimal\"/> <w:lvlText w:val=\"{text}\"/> </w:lvl>"
        )
    }

    fn abs_xml(id: u32, levels: &str) -> String {
        format!("<w:abstractNum w:abstractNumId=\"{id}\">{levels}</w:abstractNum>")
    }

    fn num_xml(id: u32, abs: u32) -> String {
        format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{abs}\"/></w:num>")
    }

    fn numbering(abstracts: Vec<(u32, Vec<NumLevel>)>, nums: &[(u32, u32)]) -> Numbering {
        Numbering {
            abstracts: abstracts
                .into_iter()
                .map(|(id, levels)| AbstractNum { id, levels })
                .collect(),
            nums: nums
                .iter()
                .map(|&(id, abstract_id)| Num { id, abstract_id })
                .collect(),
            ..Default::default()
        }
    }

    const CLEANUP: &str = "<w:numIdMacAtCleanup w:val=\"9\"/>";

    #[test]
    fn numbering_rewrites_only_what_changed() {
        let five = abs_xml(5, &[lvl_xml(0, "a"), lvl_xml(1, "b")].concat());
        let seven = |second: &str| {
            format!(
                "<w:abstractNum w:abstractNumId=\"7\">{}{second}</w:abstractNum>",
                lvl_xml(0, "c")
            )
        };
        // 変えていない `num` は空白もそのまま
        let spaced = "<w:num w:numId=\"3\"> <w:abstractNumId w:val=\"5\"/> </w:num>";
        let xml = format!(
            "<w:numbering>{}{five}{}{}{}{}{CLEANUP}</w:numbering>",
            abs_xml(2, &lvl_xml(0, "z")),
            seven(&lvl_xml(1, "d")),
            spaced,
            num_xml(4, 7),
            num_xml(6, 2),
        );
        let orig = numbering(
            vec![
                (2, vec![lvl(0, "z")]),
                (5, vec![lvl(0, "a"), lvl(1, "b")]),
                (7, vec![lvl(0, "c"), lvl(1, "d")]),
            ],
            &[(3, 5), (4, 7), (6, 2)],
        );
        let now = numbering(
            vec![
                (5, vec![lvl(0, "a")]),
                (7, vec![lvl(0, "c"), lvl(1, "D")]),
                (9, vec![lvl(0, "n")]),
            ],
            &[(3, 5), (4, 5), (8, 9)],
        );
        let changed = "<w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"D\"/></w:lvl>";
        let added = "<w:abstractNum w:abstractNumId=\"9\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"n\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>";
        let want = format!(
            "<w:numbering>{}{}{added}{}{}{}{CLEANUP}</w:numbering>",
            abs_xml(5, &lvl_xml(0, "a")),
            seven(changed),
            spaced,
            num_xml(4, 5),
            num_xml(8, 9),
        );
        assert_eq!(
            text(numbering_xml(xml.as_bytes(), &orig, &now).unwrap_or_default()),
            want
        );
    }

    #[test]
    fn first_list_in_an_empty_numbering_part() {
        let now = numbering(vec![(0, vec![])], &[(1, 0)]);
        let inner = format!("{}{}", abs_xml(0, ""), num_xml(1, 0));
        for (xml, want) in [
            (
                "<w:numbering />",
                format!("<w:numbering>{inner}</w:numbering>"),
            ),
            (
                "<w:numbering><w:numIdMacAtCleanup w:val=\"9\"/></w:numbering>",
                format!("<w:numbering>{inner}{CLEANUP}</w:numbering>"),
            ),
        ] {
            let out = numbering_xml(xml.as_bytes(), &Numbering::default(), &now);
            assert_eq!(text(out.unwrap_or_default()), want);
        }
    }
}
