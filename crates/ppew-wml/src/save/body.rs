//! 本文（`document.xml`）の書き直し（WR-M5-1a）。変えた段落だけ書き、他の子要素は元のバイト列のまま。
//!
//! shortcut: 文字を変えた段落は、書式（`pPr`）と各ランの `rPr` は元を引き継ぐが、ラン以外の子
//! （ハイパーリンク・ブックマーク・フィールドの枠）は書かない。段落の分割・貼り付けで増えた段落は
//! 元のランの `rPr` を引けない。表の編集の保存は WR-M5-1c。

use super::raw::{Raw, build_kids, esc, parse_raw, splice};
use crate::model::*;
use ppew_ooxml::SaveError;

const PPR_ORDER: &[&str] = &[
    "pStyle",
    "keepNext",
    "keepLines",
    "pageBreakBefore",
    "framePr",
    "widowControl",
    "numPr",
    "suppressLineNumbers",
    "pBdr",
    "shd",
    "tabs",
    "suppressAutoHyphens",
    "kinsoku",
    "wordWrap",
    "overflowPunct",
    "topLinePunct",
    "autoSpaceDE",
    "autoSpaceDN",
    "bidi",
    "adjustRightInd",
    "snapToGrid",
    "spacing",
    "ind",
    "contextualSpacing",
    "mirrorIndents",
    "suppressOverlap",
    "jc",
    "textDirection",
    "textAlignment",
    "textboxTightWrap",
    "outlineLvl",
    "divId",
    "cnfStyle",
    "rPr",
    "sectPr",
    "pPrChange",
];

pub(super) const RPR_ORDER: &[&str] = &[
    "rStyle",
    "rFonts",
    "b",
    "bCs",
    "i",
    "iCs",
    "caps",
    "smallCaps",
    "strike",
    "dstrike",
    "outline",
    "shadow",
    "emboss",
    "imprint",
    "noProof",
    "snapToGrid",
    "vanish",
    "webHidden",
    "color",
    "spacing",
    "w",
    "kern",
    "position",
    "sz",
    "szCs",
    "highlight",
    "u",
    "effect",
    "bdr",
    "shd",
    "fitText",
    "vertAlign",
    "rtl",
    "cs",
    "em",
    "lang",
    "eastAsianLayout",
    "specVanish",
    "oMath",
];

fn flag(pfx: &str, name: &str, v: Option<bool>) -> String {
    match v {
        Some(true) => format!("<{pfx}{name}/>"),
        Some(false) => format!("<{pfx}{name} {pfx}val=\"0\"/>"),
        None => String::new(),
    }
}

fn attrs(pfx: &str, name: &str, kv: &[(&str, Option<String>)]) -> String {
    let a: String = kv
        .iter()
        .filter_map(|(k, v)| v.as_ref().map(|v| format!(" {pfx}{k}=\"{v}\"")))
        .collect();
    if a.is_empty() {
        String::new()
    } else {
        format!("<{pfx}{name}{a}/>")
    }
}

/// `w:pPr` の中身。`old`・`old_*` は読み込み時、`new_*` はいまの値。変わっていない項目は元のバイト列。
pub(super) fn ppr_inner(
    xml: &[u8],
    pfx: &str,
    old: Option<&Raw>,
    (old_p, new_p): (&ParaProps, &ParaProps),
    (old_s, new_s): (Option<&str>, Option<&str>),
    (old_n, new_n): (Option<&NumRef>, Option<&NumRef>),
) -> Vec<u8> {
    let n = |v: Option<i64>| v.map(|v| v.to_string());
    let rule = |r: LineRule| match r {
        LineRule::Auto => "auto",
        LineRule::Exact => "exact",
        LineRule::AtLeast => "atLeast",
    };
    let sp = |p: &ParaProps| (p.before, p.after, p.line);
    let ind = |p: &ParaProps| (p.left, p.right, p.first_line);
    let groups: Vec<(&[&str], bool, String)> = vec![
        (
            &["pStyle"],
            old_s != new_s,
            new_s.map_or(String::new(), |s| {
                format!("<{pfx}pStyle {pfx}val=\"{}\"/>", esc(s))
            }),
        ),
        (
            &["keepNext"],
            old_p.keep_next != new_p.keep_next,
            flag(pfx, "keepNext", new_p.keep_next),
        ),
        (
            &["keepLines"],
            old_p.keep_lines != new_p.keep_lines,
            flag(pfx, "keepLines", new_p.keep_lines),
        ),
        (
            &["pageBreakBefore"],
            old_p.page_break_before != new_p.page_break_before,
            flag(pfx, "pageBreakBefore", new_p.page_break_before),
        ),
        (
            &["widowControl"],
            old_p.widow_control != new_p.widow_control,
            flag(pfx, "widowControl", new_p.widow_control),
        ),
        (
            &["numPr"],
            old_n != new_n,
            new_n.map_or(String::new(), |r| {
                format!(
                    "<{pfx}numPr><{pfx}ilvl {pfx}val=\"{}\"/><{pfx}numId {pfx}val=\"{}\"/></{pfx}numPr>",
                    r.level, r.num_id
                )
            }),
        ),
        (
            &["spacing"],
            sp(old_p) != sp(new_p),
            attrs(
                pfx,
                "spacing",
                &[
                    ("before", n(new_p.before.map(i64::from))),
                    ("after", n(new_p.after.map(i64::from))),
                    ("line", n(new_p.line.map(|l| i64::from(l.0)))),
                    ("lineRule", new_p.line.map(|l| rule(l.1).to_string())),
                ],
            ),
        ),
        (
            &["ind"],
            ind(old_p) != ind(new_p),
            attrs(
                pfx,
                "ind",
                &[
                    ("left", n(new_p.left.map(i64::from))),
                    ("right", n(new_p.right.map(i64::from))),
                    ("firstLine", n(new_p.first_line.filter(|v| *v >= 0).map(i64::from))),
                    ("hanging", n(new_p.first_line.filter(|v| *v < 0).map(|v| -i64::from(v)))),
                ],
            ),
        ),
    ];
    build_kids(xml, old, PPR_ORDER, &groups)
}

/// `w:rPr` の中身。`old_*` の `Some` は元の XML にその指定があったこと。
pub(super) fn rpr_inner(
    xml: &[u8],
    pfx: &str,
    old: Option<&Raw>,
    o: (Option<bool>, Option<bool>, Option<u32>),
    n: (Option<bool>, Option<bool>, Option<u32>),
) -> Vec<u8> {
    let groups: Vec<(&[&str], bool, String)> = vec![
        (&["b"], o.0 != n.0, flag(pfx, "b", n.0)),
        (&["i"], o.1 != n.1, flag(pfx, "i", n.1)),
        (
            &["sz", "szCs"],
            o.2 != n.2,
            n.2.map_or(String::new(), |s| {
                format!("<{pfx}sz {pfx}val=\"{s}\"/><{pfx}szCs {pfx}val=\"{s}\"/>")
            }),
        ),
    ];
    build_kids(xml, old, RPR_ORDER, &groups)
}

fn wrap(pfx: &str, name: &str, inner: Vec<u8>) -> Vec<u8> {
    if inner.is_empty() {
        return vec![];
    }
    let mut v = format!("<{pfx}{name}>").into_bytes();
    v.extend(inner);
    v.extend(format!("</{pfx}{name}>").into_bytes());
    v
}

/// `w:r` を探す。`document::collect_runs` と同じ順に辿る（`Run::source.index` と対応させるため）。
fn raw_runs<'a>(n: &'a Raw, out: &mut Vec<&'a Raw>) {
    for c in n.kids.iter().filter(|c| c.name != "pPr") {
        if c.name == "r" {
            out.push(c)
        } else {
            raw_runs(c, out)
        }
    }
}

/// ラン 1 つ。`orig` は元のラン（モデル・XML）。文字が同じなら元の `w:r` の `rPr` だけ差し替える。
fn run_xml(xml: &[u8], pfx: &str, r: &Run, orig: Option<(&Run, &Raw)>) -> Vec<u8> {
    let old_rpr = orig.and_then(|(_, raw)| raw.kid("rPr"));
    let flag_of = |name: &str, orig_v: bool| {
        old_rpr
            .and_then(|p| p.kid(name))
            .map(|k| orig_v && !matches!(k.attr("val"), Some("0" | "false" | "off")))
    };
    let (ob, oi) = orig.map_or((None, None), |(o, _)| {
        (flag_of("b", o.bold), flag_of("i", o.italic))
    });
    let want = |v: bool, old: Option<bool>| if v { Some(true) } else { old.map(|_| false) };
    let nb = want(r.bold, ob);
    let ni = want(r.italic, oi);
    let sz = old_rpr
        .and_then(|p| p.kid("sz"))
        .and_then(|k| k.attr("val")?.trim().parse().ok());
    let rpr = match old_rpr {
        Some(p) if (ob, oi) == (nb, ni) => xml[p.start..p.end].to_vec(),
        _ => wrap(
            pfx,
            "rPr",
            rpr_inner(xml, pfx, old_rpr, (ob, oi, sz), (nb, ni, sz)),
        ),
    };
    if let Some((o, raw)) = orig
        && o.text == r.text
        && o.note_ref == r.note_ref
        && !raw.is_empty_el()
    {
        // 文字が同じ: 元のランの rPr（無ければ開始タグの直後）だけ差し替える
        let range = old_rpr.map_or(raw.open_end..raw.open_end, |p| p.start..p.end);
        let at = raw.start;
        return splice(
            &xml[raw.start..raw.end],
            vec![(range.start - at..range.end - at, rpr)],
        );
    }
    let mut v = format!("<{pfx}r>").into_bytes();
    v.extend(rpr);
    if let Some(nr) = r.note_ref {
        let tag = if nr.endnote {
            "endnoteReference"
        } else {
            "footnoteReference"
        };
        v.extend(format!("<{pfx}{tag} {pfx}id=\"{}\"/>", nr.id).into_bytes());
    }
    let mut seg = String::new();
    let flush = |seg: &mut String, v: &mut Vec<u8>| {
        if !seg.is_empty() {
            v.extend(format!("<{pfx}t xml:space=\"preserve\">{}</{pfx}t>", esc(seg)).into_bytes());
            seg.clear();
        }
    };
    for c in r.text.chars() {
        match c {
            '\t' | '\n' | '\u{c}' => {
                flush(&mut seg, &mut v);
                v.extend(
                    match c {
                        '\t' => format!("<{pfx}tab/>"),
                        '\n' => format!("<{pfx}br/>"),
                        _ => format!("<{pfx}br {pfx}type=\"page\"/>"),
                    }
                    .into_bytes(),
                );
            }
            _ => seg.push(c),
        }
    }
    flush(&mut seg, &mut v);
    v.extend(format!("</{pfx}r>").into_bytes());
    v
}

fn rpr_raw_of<'a>(runs: &[&'a Raw], r: &Run, orig: Option<&Paragraph>) -> Option<(&'a Raw, Run)> {
    let o = orig?.runs.get(r.source.index)?;
    Some((*runs.get(r.source.index)?, o.clone()))
}

/// 段落 1 つ。`orig` は元の段落（モデルと XML）、無ければ新しい段落。
pub(super) fn paragraph_xml(
    xml: &[u8],
    pfx: &str,
    p: &Paragraph,
    orig: Option<(&Paragraph, &Raw)>,
) -> Vec<u8> {
    let mut runs_raw = Vec::new();
    if let Some((_, raw)) = orig {
        raw_runs(raw, &mut runs_raw);
    }
    let old_ppr = orig.and_then(|(_, r)| r.kid("pPr"));
    let dflt = ParaProps::default();
    let (op, on) = orig.map_or((&dflt, None), |(o, _)| (&o.props, o.numbering.as_ref()));
    let os = orig.and_then(|(o, _)| o.style_id.as_deref());
    let ppr_changed = (op, on, os) != (&p.props, p.numbering.as_ref(), p.style_id.as_deref());
    let ppr = match old_ppr {
        Some(r) if !ppr_changed => xml[r.start..r.end].to_vec(),
        _ => wrap(
            pfx,
            "pPr",
            ppr_inner(
                xml,
                pfx,
                old_ppr,
                (op, &p.props),
                (os, p.style_id.as_deref()),
                (on, p.numbering.as_ref()),
            ),
        ),
    };
    let Some((o, raw)) = orig else {
        let mut v = format!("<{pfx}p>").into_bytes();
        v.extend(ppr);
        for r in &p.runs {
            v.extend(run_xml(xml, pfx, r, None));
        }
        v.extend(format!("</{pfx}p>").into_bytes());
        return v;
    };
    // 書式だけ変えた: pPr の所だけ差し替え、中身は元のまま
    if p.runs == o.runs && p.fields == o.fields && !raw.is_empty_el() {
        let range = old_ppr.map_or(raw.open_end..raw.open_end, |k| k.start..k.end);
        return splice(
            &xml[raw.start..raw.end],
            vec![(range.start - raw.start..range.end - raw.start, ppr)],
        );
    }
    let mut v = if raw.is_empty_el() {
        let t = &xml[raw.start..raw.end - 2];
        let mut t = t.to_vec();
        while t.last().is_some_and(u8::is_ascii_whitespace) {
            t.pop();
        }
        t.push(b'>');
        t
    } else {
        xml[raw.start..raw.open_end].to_vec()
    };
    v.extend(ppr);
    for r in &p.runs {
        let orig_run = rpr_raw_of(&runs_raw, r, Some(o));
        v.extend(run_xml(
            xml,
            pfx,
            r,
            orig_run.as_ref().map(|(raw, run)| (run, *raw)),
        ));
    }
    v.extend(format!("</{}>", raw.qname).into_bytes());
    v
}

/// `document.xml` の本文を、いまのブロックの並びで書き直す。変えていないブロックは元のバイト列。
pub(super) fn body_xml(
    xml: &[u8],
    main: &str,
    orig: &[Block],
    now: &[Block],
) -> Result<Vec<u8>, SaveError> {
    let root = parse_raw(xml)?;
    let body = root.kid("body").ok_or(SaveError::Broken)?;
    if body.kids.len() != orig.len() || body.kids.is_empty() {
        return Err(SaveError::Broken);
    }
    let pfx = body.prefix();
    let mut out = xml[..body.kids[0].start].to_vec();
    for b in now {
        let (src, own) = match b {
            Block::Paragraph(p) => (&p.source, b),
            Block::Table(t) => (&t.source, b),
            Block::Other(s) => (s, b),
        };
        let at = (src.part == main)
            .then_some(src.index)
            .filter(|i| *i < orig.len());
        match (at, own) {
            (Some(i), _) if orig[i] == *own => {
                out.extend_from_slice(&xml[body.kids[i].start..body.kids[i].end])
            }
            (Some(i), Block::Paragraph(p)) => {
                let Block::Paragraph(o) = &orig[i] else {
                    return Err(SaveError::Broken);
                };
                out.extend(paragraph_xml(xml, pfx, p, Some((o, &body.kids[i]))))
            }
            (None, Block::Paragraph(p)) => out.extend(paragraph_xml(xml, pfx, p, None)),
            _ => {
                return Err(SaveError::Unsupported(
                    "表などの編集の保存にはまだ対応していません",
                ));
            }
        }
    }
    out.extend_from_slice(&xml[body.kids[body.kids.len() - 1].end..]);
    Ok(out)
}
