//! 本文（`document.xml`）の書き直し（WR-M5-1a）。変えた段落だけ書き、他の子要素は元のバイト列のまま。
//!
//! ランの並びが変わった段落は、ランを元の入れ物（リンク・変更履歴など）ごと書き直す（`source`）。
//! shortcut: 記号・図形など画面に出ない中身のあるランを割る・消す編集は断る。貼り付けで増えた段落は
//! 元のランの `rPr` を引けない。

use super::raw::{Raw, build_kids, esc, parse_raw, splice};
use super::source::{Index, source_of};
use super::table::table_xml;
use crate::edit::char_len;
use crate::model::*;
use crate::revisions::{Decisions, mark_key, para_mark_align, resolve_para, restore_format};
use ppew_ooxml::SaveError;
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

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
/// タブ位置（`w:tabs`）。線（leader）はモデルに無いので、読んだまま残すのは元の `pPr` を写すときだけ。
fn tabs_xml(pfx: &str, tabs: &[TabStop]) -> String {
    if tabs.is_empty() {
        return String::new();
    }
    let kids: String = tabs
        .iter()
        .map(|t| {
            let v = match t.align {
                TabAlign::Left => "left",
                TabAlign::Center => "center",
                TabAlign::Right => "right",
                TabAlign::Decimal => "decimal",
                TabAlign::Clear => "clear",
            };
            format!("<{pfx}tab {pfx}val=\"{v}\" {pfx}pos=\"{}\"/>", t.pos)
        })
        .collect();
    format!("<{pfx}tabs>{kids}</{pfx}tabs>")
}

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
            &["tabs"],
            old_p.tabs != new_p.tabs,
            tabs_xml(pfx, &new_p.tabs),
        ),
        (
            &["jc"],
            old_p.align != new_p.align,
            new_p.align.map_or(String::new(), |a| {
                let v = match a {
                    Align::Left => "left",
                    Align::Center => "center",
                    Align::Right => "right",
                    Align::Justify => "both",
                    Align::Distribute => "distribute",
                };
                format!("<{pfx}jc {pfx}val=\"{v}\"/>")
            }),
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
    let none = (None, None);
    let fx = Effects::default();
    rpr_inner_run(xml, pfx, old, (o, none, fx), (n, none, fx))
}

/// 下線・取り消し線・上付き/下付き・隠し文字。
type Effects = (bool, bool, Option<VertAlign>, bool, Option<&'static str>);

/// フォント名と文字色（`RRGGBB`）。
type FontColor<'a> = (Option<&'a str>, Option<&'a str>);
/// 太字・斜体・サイズ。
type BoldItalicSize = (Option<bool>, Option<bool>, Option<u32>);

/// `rpr_inner` に、フォント名・文字色・下線などを足したもの。
pub(super) fn rpr_inner_run(
    xml: &[u8],
    pfx: &str,
    old: Option<&Raw>,
    (o, of, oe): (BoldItalicSize, FontColor, Effects),
    (n, nf, ne): (BoldItalicSize, FontColor, Effects),
) -> Vec<u8> {
    // 外すときは、元に指定があった場合だけ「なし」を書く（無ければ何も足さない）
    let had = |name: &str| old.is_some_and(|p| p.kid(name).is_some());
    let groups: Vec<(&[&str], bool, String)> = vec![
        (
            &["rFonts"],
            of.0 != nf.0,
            nf.0.map_or(String::new(), |f| {
                let f = esc(f);
                format!(
                    "<{pfx}rFonts {pfx}ascii=\"{f}\" {pfx}hAnsi=\"{f}\" {pfx}eastAsia=\"{f}\" {pfx}cs=\"{f}\"/>"
                )
            }),
        ),
        (&["b"], o.0 != n.0, flag(pfx, "b", n.0)),
        (&["i"], o.1 != n.1, flag(pfx, "i", n.1)),
        (
            &["strike", "dstrike"],
            oe.1 != ne.1,
            flag(
                pfx,
                "strike",
                (ne.1 || had("strike") || had("dstrike")).then_some(ne.1),
            ),
        ),
        (
            &["u"],
            oe.0 != ne.0,
            (ne.0 || had("u")).then_some(ne.0).map_or(String::new(), |on| {
                let v = if on { "single" } else { "none" };
                format!("<{pfx}u {pfx}val=\"{v}\"/>")
            }),
        ),
        (
            &["vertAlign"],
            oe.2 != ne.2,
            ne.2.map_or(String::new(), |v| {
                let v = match v {
                    VertAlign::Superscript => "superscript",
                    VertAlign::Subscript => "subscript",
                };
                format!("<{pfx}vertAlign {pfx}val=\"{v}\"/>")
            }),
        ),
        (&["vanish"], oe.3 != ne.3, flag(pfx, "vanish", Some(ne.3))),
        (
            &["highlight"],
            oe.4 != ne.4,
            ne.4.map_or(String::new(), |c| {
                format!("<{pfx}highlight {pfx}val=\"{c}\"/>")
            }),
        ),
        (
            &["color"],
            of.1 != nf.1,
            nf.1.map_or(String::new(), |c| {
                format!("<{pfx}color {pfx}val=\"{}\"/>", esc(c))
            }),
        ),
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

pub(super) fn wrap(pfx: &str, name: &str, inner: Vec<u8>) -> Vec<u8> {
    if inner.is_empty() {
        return vec![];
    }
    let mut v = format!("<{pfx}{name}>").into_bytes();
    v.extend(inner);
    v.extend(format!("</{pfx}{name}>").into_bytes());
    v
}

/// `w:r` を探す。`document::collect_runs` と同じ順に辿る（`Run::source.index` と対応させるため）。
pub(super) fn raw_runs<'a>(n: &'a Raw, out: &mut Vec<&'a Raw>) {
    for c in n.kids.iter().filter(|c| c.name != "pPr") {
        if c.name == "r" {
            out.push(c)
        } else {
            raw_runs(c, out)
        }
    }
}

/// ランの `w:rPr`（中身が無ければ空）。
fn run_rpr(xml: &[u8], pfx: &str, r: &Run, orig: Option<(&Run, &Raw)>) -> Vec<u8> {
    let old_rpr = orig.and_then(|(_, raw)| raw.kid("rPr"));
    let flag_of = |name: &str, orig_v: bool| {
        old_rpr
            .and_then(|p| p.kid(name))
            // mutants: equivalent — 読み込みの太字・斜体は同じ val の判定なので、要素があれば orig_v と一致し `&&` と `||` は同じ
            .map(|k| orig_v && !matches!(k.attr("val"), Some("0" | "false" | "off")))
    };
    let (ob, oi) = orig.map_or((None, None), |(o, _)| {
        (flag_of("b", o.bold), flag_of("i", o.italic))
    });
    let want = |v: bool, old: Option<bool>| if v { Some(true) } else { old.map(|_| false) };
    let nb = want(r.bold, ob);
    let ni = want(r.italic, oi);
    let (osz, ofont, ocol) = orig.map_or((None, None, None), |(o, _)| {
        (o.size, o.font.as_deref(), o.color.as_deref())
    });
    let (nsz, nfont, ncol) = (r.size, r.font.as_deref(), r.color.as_deref());
    let oe = orig.map_or_else(Effects::default, |(o, _)| {
        (o.underline, o.strike, o.vert_align, o.hidden, o.highlight)
    });
    let ne = (r.underline, r.strike, r.vert_align, r.hidden, r.highlight);
    match old_rpr {
        Some(p) if (ob, oi, osz, ofont, ocol, oe) == (nb, ni, nsz, nfont, ncol, ne) => {
            xml[p.start..p.end].to_vec()
        }
        _ => wrap(
            pfx,
            "rPr",
            rpr_inner_run(
                xml,
                pfx,
                old_rpr,
                ((ob, oi, osz), (ofont, ocol), oe),
                ((nb, ni, nsz), (nfont, ncol), ne),
            ),
        ),
    }
}

/// ラン 1 つ。`orig` は元のラン（モデル・XML）。文字が同じなら元の `w:r` の `rPr` だけ差し替える。
fn run_xml(
    xml: &[u8],
    pfx: &str,
    r: &Run,
    orig: Option<(&Run, &Raw)>,
) -> Result<Vec<u8>, SaveError> {
    let old_rpr = orig.and_then(|(_, raw)| raw.kid("rPr"));
    let rpr = run_rpr(xml, pfx, r, orig);
    if let Some((o, raw)) = orig
        && o.text == r.text
        && o.note_ref == r.note_ref
        && r.new_image.is_none()
        && !raw.is_empty_el()
    {
        // 文字が同じ: 元のランの rPr（無ければ開始タグの直後）だけ差し替える
        let range = old_rpr.map_or(raw.open_end..raw.open_end, |p| p.start..p.end);
        let at = raw.start;
        let mut cuts = vec![(range.start - at..range.end - at, rpr)];
        if let Some(edit) = r.picture {
            picture_cuts(raw, edit, &mut cuts, at);
            cuts.sort_by_key(|(r, _)| r.start);
        }
        return Ok(splice(&xml[raw.start..raw.end], cuts));
    }
    if orig.is_none() && r.text.is_empty() && r.note_ref.is_none() && r.new_image.is_none() {
        return Ok(Vec::new());
    }
    if orig.is_some_and(|(_, raw)| !rewritable(raw)) {
        return Err(LOSES_CONTENT);
    }
    // .md のリンクの行き先は、関係の部品が要らないフィールドで残す
    let instr = match (r.new_field, &r.md_link) {
        (Some(f), _) => Some(f.instr().to_string()),
        (None, Some(l)) => {
            let url = l.url.replace('\\', "\\\\").replace('"', "\\\"");
            Some(format!("HYPERLINK \"{url}\""))
        }
        (None, None) => None,
    };
    let mut v = match &instr {
        Some(i) => format!("<{pfx}fldSimple {pfx}instr=\" {} \"><{pfx}r>", esc(i)),
        None => format!("<{pfx}r>"),
    }
    .into_bytes();
    // 新しい脚注の参照は上付きにする（元の書式があればそれを使う）
    if r.note_ref.is_some() && rpr.is_empty() {
        v.extend(
            format!("<{pfx}rPr><{pfx}vertAlign {pfx}val=\"superscript\"/></{pfx}rPr>").into_bytes(),
        );
    }
    v.extend(rpr);
    if let Some(nr) = r.note_ref {
        let tag = if nr.endnote {
            "endnoteReference"
        } else {
            "footnoteReference"
        };
        v.extend(format!("<{pfx}{tag} {pfx}id=\"{}\"/>", nr.id).into_bytes());
    }
    if let Some(img) = &r.new_image {
        v.extend(drawing_xml(pfx, img, r.picture.and_then(|e| e.offset)).into_bytes());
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
    if instr.is_some() {
        v.extend(format!("</{pfx}fldSimple>").into_bytes());
    }
    Ok(v)
}

/// 読み込んだ画像の大きさと位置の直しを、元の `w:drawing` の該当する属性と文字の差し替えにする。
/// shortcut: 代わりの表示（`mc:Fallback` の VML）は古いまま。
fn picture_cuts(
    n: &Raw,
    edit: PictureEdit,
    cuts: &mut Vec<(std::ops::Range<usize>, Vec<u8>)>,
    at: usize,
) {
    for k in &n.kids {
        match (n.name.as_str(), k.name.as_str(), edit.size, edit.offset) {
            ("inline" | "anchor", "extent", Some(size), _) | ("xfrm", "ext", Some(size), _) => {
                let mut tag = format!("<{}", k.qname);
                for (name, value) in &k.attrs {
                    let value = match name.as_str() {
                        "cx" => size.0.to_string(),
                        "cy" => size.1.to_string(),
                        _ => esc(value),
                    };
                    tag.push_str(&format!(" {name}=\"{value}\""));
                }
                tag.push_str(if k.is_empty_el() { "/>" } else { ">" });
                cuts.push((k.start - at..k.open_end - at, tag.into_bytes()));
            }
            ("positionH", "posOffset", _, Some(o)) => cuts.push((
                k.open_end - at..k.close_start - at,
                o.0.to_string().into_bytes(),
            )),
            ("positionV", "posOffset", _, Some(o)) => cuts.push((
                k.open_end - at..k.close_start - at,
                o.1.to_string().into_bytes(),
            )),
            _ => picture_cuts(k, edit, cuts, at),
        }
    }
}

/// 新しい画像の `w:drawing`。名前空間はこの要素の中で宣言する（どの部品に置いても自己完結）。
/// 行内でない画像は、画面と同じく段の左端・段落の上端に置く。
pub(super) fn drawing_xml(pfx: &str, img: &NewImage, offset: Option<(i64, i64)>) -> String {
    let (x, y) = offset.unwrap_or_default();
    let (id, cx, cy, rel) = (img.id, img.cx, img.cy, image_rel_id(img));
    let n = id.saturating_add(1);
    let wrap = match &img.wrap {
        None | Some(Wrap::Inline) => None,
        Some(Wrap::Square) => Some("<wp:wrapSquare wrapText=\"bothSides\"/>".to_string()),
        Some(w @ (Wrap::Tight | Wrap::Through)) => {
            let tag = if *w == Wrap::Tight {
                "wrapTight"
            } else {
                "wrapThrough"
            };
            Some(format!(
                "<wp:{tag} wrapText=\"bothSides\"><wp:wrapPolygon edited=\"0\"><wp:start x=\"0\" y=\"0\"/><wp:lineTo x=\"0\" y=\"21600\"/><wp:lineTo x=\"21600\" y=\"21600\"/><wp:lineTo x=\"21600\" y=\"0\"/><wp:lineTo x=\"0\" y=\"0\"/></wp:wrapPolygon></wp:{tag}>"
            ))
        }
        Some(Wrap::TopAndBottom) => Some("<wp:wrapTopAndBottom/>".into()),
        Some(Wrap::Behind | Wrap::InFront) => Some("<wp:wrapNone/>".into()),
    };
    let ns = "xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"";
    let extent = format!("<wp:extent cx=\"{cx}\" cy=\"{cy}\"/>");
    let (open, tag) = match wrap {
        None => (format!("<wp:inline {ns}>{extent}"), "inline"),
        Some(w) => {
            let behind = u8::from(img.wrap == Some(Wrap::Behind));
            (
                format!(
                    "<wp:anchor {ns} simplePos=\"0\" relativeHeight=\"{n}\" behindDoc=\"{behind}\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"column\"><wp:posOffset>{x}</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>{y}</wp:posOffset></wp:positionV>{extent}{w}"
                ),
                "anchor",
            )
        }
    };
    format!(
        "<{pfx}drawing>{open}<wp:docPr id=\"{n}\" name=\"Picture {id}\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"Picture {id}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:embed=\"{rel}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:{tag}></{pfx}drawing>"
    )
}

pub(super) fn image_rel_id(img: &NewImage) -> String {
    format!("rIdPpewImg{}", img.id)
}

const LOSES_CONTENT: SaveError = SaveError::Unsupported(
    "記号・図形・変更履歴・コメント・フィールド・リンクなどのある所の編集の保存は、まだできません",
);

/// ランを文字から作り直しても何も消えないか（`run_xml` が書ける子だけを持つ）。
pub(super) fn rewritable(run: &Raw) -> bool {
    run.kids.iter().all(|k| match k.name.as_str() {
        // lastRenderedPageBreak は Word が作り直すページ位置の控え
        "rPr"
        | "t"
        | "tab"
        | "cr"
        | "footnoteReference"
        | "endnoteReference"
        | "lastRenderedPageBreak" => true,
        "br" => {
            matches!(k.attr("type"), None | Some("textWrapping" | "page"))
                && k.attr("clear").is_none()
        }
        _ => false,
    })
}

/// 段落のまわり。別の段落から移ったランの元を引く（`orig`・`raw` は元の並び、`now` はいまの並び）。
#[derive(Clone, Copy)]
pub(super) struct Siblings<'a> {
    pub(super) decisions: &'a Decisions,
    /// 消えた節の区切りの段落。
    removed: &'a [(&'a str, usize)],
    orig: &'a [Block],
    raw: &'a [Raw],
    now: &'a [Block],
    index: Option<&'a OnceCell<Index<'a>>>,
    scan: Option<&'a OnceCell<Scan<'a>>>,
}

/// いまの並び（`now`）の引き当て表。段落ごとに全体を舐め直さないために1回だけ作る。
#[derive(Default, Clone)]
struct Scan<'a> {
    /// 移ってきたランの元の段落の位置 → そのランを持つ最初の段落（`now` の添字）。
    first: HashMap<usize, usize>,
    /// 移ってきたランの `(部品, 元の段落の位置)`。
    moved: HashSet<(&'a str, usize)>,
    /// いまある段落の元の `(部品, 位置)`。
    kept: HashSet<(&'a str, usize)>,
    /// 段落 → `now` の添字。
    at: HashMap<*const Paragraph, usize>,
}

impl<'a> Scan<'a> {
    fn new(now: &'a [Block]) -> Self {
        let mut x = Scan::default();
        for (n, b) in now.iter().enumerate() {
            let Block::Paragraph(p) = b else { continue };
            x.at.insert(std::ptr::from_ref(p), n);
            x.kept.insert((&p.source.part, p.source.index));
            for (part, j) in p.runs.iter().filter_map(moved_from) {
                x.first.entry(j).or_insert(n);
                x.moved.insert((part, j));
            }
        }
        x
    }
}

impl<'a> Siblings<'a> {
    fn scan(&self) -> Cow<'a, Scan<'a>> {
        match self.scan {
            Some(c) => Cow::Borrowed(c.get_or_init(|| Scan::new(self.now))),
            None => Cow::Owned(Scan::new(self.now)),
        }
    }
}

/// 承諾・却下なし（本文以外と新しい表）。
pub(super) static NO_DECISIONS: Decisions = Decisions::new();

impl Default for Siblings<'_> {
    fn default() -> Self {
        Siblings {
            decisions: &NO_DECISIONS,
            removed: &[],
            orig: &[],
            raw: &[],
            now: &[],
            index: None,
            scan: None,
        }
    }
}

/// 別の段落から移ったランの `(部品, 元の段落の位置)`（`edit::mark_moved` の印）。
pub(super) fn moved_from(r: &Run) -> Option<(&str, usize)> {
    let (part, i) = r.source.part.rsplit_once('#')?;
    Some((part, i.parse().ok()?))
}

/// ランが `o` 自身のものか。
fn is_own(r: &Run, o: &Paragraph) -> bool {
    r.source.part == o.source.part
        || moved_from(r) == Some((o.source.part.as_str(), o.source.index))
}

/// `pPr` に節の区切りを足す（`pPrChange` の前）。
fn with_sect(ppr: Vec<u8>, pfx: &str, sect: &[u8]) -> Vec<u8> {
    let s = String::from_utf8_lossy(&ppr);
    let at = s
        .find(&format!("<{pfx}pPrChange"))
        .or_else(|| s.rfind(&format!("</{pfx}pPr>")));
    match at {
        Some(i) => [&ppr[..i], sect, &ppr[i..]].concat(),
        None => wrap(pfx, "pPr", sect.to_vec()),
    }
}

/// つないだ段落の節の区切り。`None` はつないでいない（自分の `pPr` のまま）。
/// `Some` は後ろの段落の区切りに差し替える（Word と同じく、消した段落記号の区切りは消える）。
fn joined_sect(xml: &[u8], p: &Paragraph, sib: Siblings) -> Option<Option<Vec<u8>>> {
    let (part, j) = p.break_source();
    if (part, j) == (p.source.part.as_str(), p.source.index) {
        return None;
    }
    let (Some(Block::Paragraph(o)), Some(raw)) = (sib.orig.get(j), sib.raw.get(j)) else {
        return None;
    };
    if o.source.part != part {
        return None;
    }
    // 割って残っている段落の区切りは、その段落が持つ。
    if sib
        .scan()
        .kept
        .contains(&(o.source.part.as_str(), o.source.index))
    {
        return None;
    }
    let sect = raw.kid("pPr").and_then(|p| p.kid("sectPr"));
    Some(sect.map(|s| xml[s.start..s.end].to_vec()))
}

/// `pPr` から節の区切りを外す。
fn without_sect(ppr: Vec<u8>) -> Result<Vec<u8>, SaveError> {
    if ppr.is_empty() {
        return Ok(ppr);
    }
    let cut = parse_raw(&ppr)?.kid("sectPr").map(|s| s.start..s.end);
    Ok(match cut {
        Some(r) => [&ppr[..r.start], &ppr[r.end..]].concat(),
        None => ppr,
    })
}

/// 読み込んだ印を承諾・却下した XML。`done` はこの段落で解いた印（キーと承諾か）。
/// 解いた印の要素だけ変え、他は元のバイト列。`restored` は却下した削除の中（`delText` を `t` に戻す）。
fn resolved_xml(xml: &[u8], pfx: &str, n: &Raw, done: &Decisions, restored: bool) -> Vec<u8> {
    let decide = |k: u8, e: &Raw| {
        let id = e
            .attr("id")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        done.get(&(k, id)).copied()
    };
    let bytes = |k: &Raw| xml[k.start..k.end].to_vec();
    let inner = |k: &Raw, restored: bool| -> Vec<u8> {
        k.kids
            .iter()
            .flat_map(|c| resolved_xml(xml, pfx, c, done, restored))
            .collect()
    };
    match n.name.as_str() {
        "ins" | "del" => {
            let ins = n.name == "ins";
            if let Some(accept) = decide(u8::from(!ins), n) {
                return if accept == ins {
                    inner(n, restored || !ins)
                } else {
                    markers(xml, n)
                };
            }
        }
        "delText" | "delInstrText" if restored && !n.is_empty_el() => {
            let name = if n.name == "delText" {
                "t"
            } else {
                "instrText"
            };
            let mut v = format!("<{pfx}{name}").into_bytes();
            v.extend_from_slice(&xml[n.start + 1 + n.qname.len()..n.close_start]);
            v.extend(format!("</{pfx}{name}>").into_bytes());
            return v;
        }
        "rPr" => {
            if let Some(ch) = n.kid("rPrChange")
                && let Some(accept) = decide(2, ch)
            {
                return if accept {
                    let kept = n.kids.iter().filter(|k| k.name != "rPrChange");
                    wrap(pfx, "rPr", kept.flat_map(bytes).collect())
                } else {
                    ch.kid("rPr").map_or_else(Vec::new, bytes)
                };
            }
        }
        "pPr" => {
            if let Some(ch) = n.kid("pPrChange")
                && let Some(accept) = decide(3, ch)
            {
                let kids: Vec<u8> = if accept {
                    let kept = n.kids.iter().filter(|k| k.name != "pPrChange");
                    kept.flat_map(bytes).collect()
                } else {
                    let old = ch.kid("pPr").into_iter().flat_map(|p| &p.kids);
                    let own = n
                        .kids
                        .iter()
                        .filter(|k| matches!(k.name.as_str(), "rPr" | "sectPr"));
                    old.chain(own).flat_map(bytes).collect()
                };
                return wrap(pfx, "pPr", kids);
            }
        }
        _ => {}
    }
    let reps = n
        .kids
        .iter()
        .map(|k| {
            (
                k.start - n.start..k.end - n.start,
                resolved_xml(xml, pfx, k, done, restored),
            )
        })
        .collect();
    splice(&xml[n.start..n.end], reps)
}

/// 消える範囲の中の、ブックマークとコメントの範囲の印（残す）。
fn markers(xml: &[u8], n: &Raw) -> Vec<u8> {
    let marker = matches!(
        n.name.as_str(),
        "bookmarkStart" | "bookmarkEnd" | "commentRangeStart" | "commentRangeEnd"
    );
    if marker {
        return xml[n.start..n.end].to_vec();
    }
    n.kids.iter().flat_map(|k| markers(xml, k)).collect()
}

/// 文字とその書式の並び（ランの分け方によらず比べる）。
fn formatted_chars(p: &Paragraph) -> Vec<(char, Run)> {
    p.runs
        .iter()
        .flat_map(|r| {
            let f = Run {
                text: String::new(),
                source: Default::default(),
                new_image: None,
                ..r.clone()
            };
            // mutants: equivalent — 比べる2つの段落は同じ承諾・却下で作り空のランの並びが一致するので、`||` でも同じ結果
            let note = (r.text.is_empty() && r.note_ref.is_some()).then_some('\0');
            r.text.chars().chain(note).map(move |c| (c, f.clone()))
        })
        .collect()
}

/// 読み込んだ印の承諾・却下だけをした段落。ほかの編集も混ざっていれば断る。
fn resolved_paragraph(
    xml: &[u8],
    pfx: &str,
    p: &Paragraph,
    (o, raw): (&Paragraph, &Raw),
    dec: &Decisions,
) -> Result<Vec<u8>, SaveError> {
    const MIXED: SaveError = SaveError::Unsupported(
        "変更履歴のある段落の編集と、承諾・却下をまとめた保存は、まだできません",
    );
    let kept: Vec<_> = p.revisions.iter().map(mark_key).collect();
    let done: Decisions = o
        .revisions
        .iter()
        .map(mark_key)
        .filter(|k| !kept.contains(k))
        .filter_map(|k| Some((k, *dec.get(&k)?)))
        .collect();
    let mut want = o.clone();
    resolve_para(&mut want, &|m| done.get(&mark_key(m)).copied(), &mut 0).map_err(|_| MIXED)?;
    let same = formatted_chars(&want) == formatted_chars(p)
        && (&want.props, &want.style_id, &want.numbering) == (&p.props, &p.style_id, &p.numbering)
        && want.revisions.iter().map(mark_key).collect::<Vec<_>>() == kept;
    if !same {
        return Err(MIXED);
    }
    Ok(resolved_xml(xml, pfx, raw, &done, false))
}

/// 記録した段落の書式の変更（`w:pPrChange`）を `pPr` の終わりに足す。`old` は変更前の `pPr` の中身。
fn inject_ppr_change(ppr: Vec<u8>, pfx: &str, m: &RevisionMark, old: Vec<u8>) -> Vec<u8> {
    let mut change = format!("<{pfx}pPrChange {}><{pfx}pPr>", rev_attrs(pfx, m)).into_bytes();
    change.extend(old);
    change.extend(format!("</{pfx}pPr></{pfx}pPrChange>").into_bytes());
    let close = format!("</{pfx}pPr>");
    if ppr.ends_with(close.as_bytes()) {
        let at = ppr.len() - close.len();
        [&ppr[..at], &change, &ppr[at..]].concat()
    } else {
        // 空か `<w:pPr/>`
        wrap(pfx, "pPr", change)
    }
}

/// 段落の開始タグ（空要素なら開いた形にする）。
pub(super) fn open_tag_bytes(xml: &[u8], raw: &Raw) -> Vec<u8> {
    if raw.is_empty_el() {
        let mut t = xml[raw.start..raw.end - 2].to_vec();
        while t.last().is_some_and(u8::is_ascii_whitespace) {
            t.pop();
        }
        t.push(b'>');
        t
    } else {
        xml[raw.start..raw.open_end].to_vec()
    }
}

/// 書式の変更の印（`w:rPrChange`）をランの XML の `rPr` の終わりに足す。
fn inject_rpr_change(run: Vec<u8>, pfx: &str, change: &str) -> Vec<u8> {
    let s = String::from_utf8_lossy(&run).into_owned();
    let close = format!("</{pfx}rPr>");
    let empty = format!("<{pfx}rPr/>");
    let out = if let Some(i) = s.find(&close) {
        format!("{}{change}{}", &s[..i], &s[i..])
    } else if let Some(i) = s.find(&empty) {
        format!(
            "{}<{pfx}rPr>{change}</{pfx}rPr>{}",
            &s[..i],
            &s[i + empty.len()..]
        )
    } else if let Some(i) = s
        .find(&format!("<{pfx}r>"))
        .map(|r| r + pfx.len() + 2)
        .or_else(|| s.find('>'))
    {
        format!("{}<{pfx}rPr>{change}</{pfx}rPr>{}", &s[..=i], &s[i + 1..])
    } else {
        s
    };
    out.into_bytes()
}

fn rev_attrs(pfx: &str, m: &RevisionMark) -> String {
    format!(
        "{pfx}id=\"{}\" {pfx}author=\"{}\" {pfx}date=\"{}\"",
        m.id,
        esc(&m.author),
        esc(&m.date)
    )
}

const BAD_MARKS: SaveError =
    SaveError::Unsupported("変更履歴の範囲が本文とずれているので保存できません");

/// 元のラン。`xml` は `raw` の指すバイト列（承諾・却下した分は作り直している）。
struct Found<'a> {
    run: Run,
    xml: Cow<'a, [u8]>,
    raw: Raw,
}

/// ランを順に書く。新しい変更履歴の印（`w:ins`・`w:del`・`w:rPrChange`）の境目でランを分ける。
struct RunWriter<'a> {
    xml: &'a [u8],
    pfx: &'a str,
    /// 新しく書く印と、書き終えたか（削除だけ）。
    marks: Vec<(&'a RevisionMark, bool)>,
    cuts: Vec<usize>,
    /// 書いた文字数。
    at: usize,
    /// 開いている `w:ins`。
    open: Option<i32>,
    /// 開いている元の入れ物（外側から。要素と開きタグ）。
    wraps: Vec<(&'a Raw, Vec<u8>)>,
    out: Vec<u8>,
}

impl<'a> RunWriter<'a> {
    /// `loaded(m)` は、元の XML が持っている印（書き足さない）。
    fn new(
        xml: &'a [u8],
        pfx: &'a str,
        p: &'a Paragraph,
        loaded: &dyn Fn(&RevisionMark) -> bool,
    ) -> Result<Self, SaveError> {
        let len = char_len(&p.runs);
        let marks: Vec<_> = p
            .revisions
            .iter()
            .filter(|m| para_mark_align(m).is_none() && !loaded(m))
            .map(|m| (m, false))
            .collect();
        for (m, _) in &marks {
            let ok = match m.kind {
                RevisionKind::Delete => m.start == m.end && m.start <= len,
                RevisionKind::Insert => m.start < m.end && m.end <= len,
                RevisionKind::Format => m.start < m.end && m.end <= len && m.old_format.is_some(),
            };
            if !ok {
                return Err(BAD_MARKS);
            }
        }
        let mut cuts: Vec<usize> = marks.iter().flat_map(|(m, _)| [m.start, m.end]).collect();
        cuts.sort_unstable();
        cuts.dedup();
        Ok(RunWriter {
            xml,
            pfx,
            marks,
            cuts,
            at: 0,
            open: None,
            wraps: vec![],
            out: vec![],
        })
    }

    fn close(&mut self) {
        if self.open.take().is_some() {
            self.out.extend(format!("</{}ins>", self.pfx).into_bytes());
        }
    }

    /// 開いている入れ物を `chain` に合わせる（`(要素, 開きタグ)`）。
    fn enter(&mut self, chain: Vec<(&'a Raw, Vec<u8>)>) {
        let same = self
            .wraps
            .iter()
            .zip(&chain)
            .take_while(|(a, b)| a.0.start == b.0.start && a.1 == b.1)
            .count();
        if same < self.wraps.len() || same < chain.len() {
            self.close();
        }
        while self.wraps.len() > same {
            let Some((n, _)) = self.wraps.pop() else {
                break;
            };
            if n.name == "sdt" {
                let p = n.prefix();
                self.out.extend(format!("</{p}sdtContent>").into_bytes());
            }
            self.out.extend(format!("</{}>", n.qname).into_bytes());
        }
        for (n, open) in chain.into_iter().skip(same) {
            self.out.extend_from_slice(&open);
            self.wraps.push((n, open));
        }
    }

    fn deletes(&mut self, at: usize, like: Option<&Run>) -> Result<(), SaveError> {
        let (xml, pfx) = (self.xml, self.pfx);
        for k in 0..self.marks.len() {
            let (m, done) = self.marks[k];
            if m.kind != RevisionKind::Delete || m.start != at || done {
                continue;
            }
            self.marks[k].1 = true;
            let r = Run {
                text: m.text.clone(),
                bold: like.is_some_and(|r| r.bold),
                italic: like.is_some_and(|r| r.italic),
                ..Default::default()
            };
            let run = String::from_utf8_lossy(&run_xml(xml, pfx, &r, None)?).into_owned();
            let run = run
                .replace(&format!("<{pfx}t "), &format!("<{pfx}delText "))
                .replace(&format!("</{pfx}t>"), &format!("</{pfx}delText>"));
            self.out
                .extend(format!("<{pfx}del {}>{run}</{pfx}del>", rev_attrs(pfx, m)).into_bytes());
        }
        Ok(())
    }

    fn run(&mut self, r: &Run, found: Option<&Found>) -> Result<(), SaveError> {
        let (xml, pfx, at) = (self.xml, self.pfx, self.at);
        let orig = found.map(|f| (&f.run, &f.raw));
        let src = found.map_or(xml, |f| &f.xml);
        let end = at + r.text.chars().count();
        let mut s = at;
        let inside = self.cuts.iter().copied().filter(|&c| c > at && c < end);
        let ends: Vec<usize> = inside.chain([end]).collect();
        for b in ends {
            let a = std::mem::replace(&mut s, b);
            // 挿入の印は、この断片を含む印を閉じる・開く
            let covers = |k: RevisionKind| {
                self.marks
                    .iter()
                    .map(|(m, _)| *m)
                    .find(|m| m.kind == k && m.start <= a && b <= m.end && b > a)
            };
            let (ins, format) = (covers(RevisionKind::Insert), covers(RevisionKind::Format));
            if self.open != ins.map(|m| m.id) {
                self.close();
            }
            self.deletes(a, Some(r))?;
            if let Some(m) = ins
                && self.open.is_none()
            {
                self.out
                    .extend(format!("<{pfx}ins {}>", rev_attrs(pfx, m)).into_bytes());
                self.open = Some(m.id);
            }
            let piece = Run {
                text: r.text.chars().skip(a - at).take(b - a).collect(),
                ..r.clone()
            };
            let mut x = run_xml(src, pfx, &piece, orig)?;
            if let Some(m) = format {
                // 元に `rPrChange` のあるランを分けて書くと二重になる
                if orig.is_some_and(|(_, raw)| {
                    raw.kid("rPr").and_then(|r| r.kid("rPrChange")).is_some()
                }) {
                    return Err(BAD_MARKS);
                }
                let mut old = piece.clone();
                restore_format(&mut old, m).map_err(|_| BAD_MARKS)?;
                let mut rpr = run_rpr(src, pfx, &old, orig);
                if rpr.is_empty() {
                    rpr = format!("<{pfx}rPr/>").into_bytes();
                }
                let change = format!(
                    "<{pfx}rPrChange {}>{}</{pfx}rPrChange>",
                    rev_attrs(pfx, m),
                    String::from_utf8_lossy(&rpr)
                );
                x = inject_rpr_change(x, pfx, &change);
            }
            self.out.extend(x);
        }
        self.at = end;
        Ok(())
    }

    /// 残った削除を書いて終わる。
    fn finish(mut self, last: Option<&Run>) -> Result<Vec<u8>, SaveError> {
        self.enter(vec![]);
        self.close();
        self.deletes(self.at, last)?;
        for pos in self.cuts.clone() {
            self.deletes(pos, None)?;
        }
        Ok(self.out)
    }
}

/// 要素の開きタグの `id` を `id` に替える。
fn with_id(tag: Vec<u8>, node: &Raw, pfx: &str, id: i32) -> Vec<u8> {
    let Some(old) = node.attr("id") else {
        return tag;
    };
    String::from_utf8_lossy(&tag)
        .replacen(
            &format!("{pfx}id=\"{old}\""),
            &format!("{pfx}id=\"{id}\""),
            1,
        )
        .into_bytes()
}

fn mark_id(n: &Raw) -> i32 {
    n.attr("id")
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

/// 元の入れ物の開きタグ。承諾・却下した `ins` は外し、分けた挿入の後ろ側は印の id に替える。
fn open_wraps<'a>(
    xml: &[u8],
    pfx: &str,
    chain: &[&'a Raw],
    ins: Option<i32>,
    done: &Decisions,
) -> Vec<(&'a Raw, Vec<u8>)> {
    chain
        .iter()
        .filter(|n| !(n.name == "ins" && done.contains_key(&(0, mark_id(n)))))
        .map(|&n| {
            let mut tag = open_tag_bytes(xml, n);
            if n.name == "sdt" {
                let kids = n.kids.iter().take_while(|k| k.name != "sdtContent");
                tag.extend(kids.flat_map(|k| xml[k.start..k.end].to_vec()));
                if let Some(c) = n.kid("sdtContent") {
                    tag.extend(open_tag_bytes(xml, c));
                }
            }
            if n.name == "ins"
                && let Some(id) = ins
            {
                tag = with_id(tag, n, pfx, id);
            }
            (n, tag)
        })
        .collect()
}

/// 分数・添字などの組み立てのある数式を持つか。
fn has_math_parts(n: &Raw) -> bool {
    fn parts(n: &Raw) -> bool {
        let name = n.name.as_str();
        crate::docx::MATH_PARTS.contains(&name) || n.kids.iter().any(parts)
    }
    n.kids.iter().any(|k| match k.name.as_str() {
        "oMath" => parts(k),
        _ => has_math_parts(k),
    })
}

/// リンクの包みの要素か。
fn is_link(n: &Raw) -> bool {
    n.name == "hyperlink"
        || n.name == "fldSimple"
            && n.attr("instr")
                .is_some_and(|i| i.trim_start().starts_with("HYPERLINK"))
}

/// ランの並びが変わった段落・新しい段落の中身。ランは元の入れ物ごと、ランでない子は `Index` の決めた場所に書く。
fn contents_xml<'a>(
    xml: &'a [u8],
    pfx: &'a str,
    p: &'a Paragraph,
    sib: Siblings<'a>,
    ix: Option<&'a Index<'a>>,
) -> Result<Vec<u8>, SaveError> {
    let Some(ix) = ix else {
        let mut w = RunWriter::new(xml, pfx, p, &|_| false)?;
        p.runs.iter().try_for_each(|r| w.run(r, None))?;
        return w.finish(p.runs.last());
    };
    let n = sib.scan().at.get(&std::ptr::from_ref(p)).copied();
    let source = |r: &Run| {
        let (j, i) = source_of(p, r)?;
        let (node, chain) = ix.flat.get(&j)?.runs.get(i)?;
        let Some(Block::Paragraph(o)) = sib.orig.get(j) else {
            return None;
        };
        Some((*node, chain, o.runs.get(i)?))
    };
    // 元の XML にもう印がある挿入・書式の変更（分けた後ろ側は id が新しい）は、元の要素の id を替えて残す
    let raw_id = |kind: RevisionKind, at: usize| {
        p.revisions
            .iter()
            .find(|m| m.kind == kind && para_mark_align(m).is_none() && m.start <= at && at < m.end)
            .map(|m| m.id)
    };
    let loaded = |m: &RevisionMark| {
        let mut acc = 0;
        let at_start = p.runs.iter().find(|r| {
            acc += r.text.chars().count();
            m.start < acc
        });
        ix.loaded.contains(&mark_key(m))
            || at_start
                .and_then(source)
                .is_some_and(|(node, chain, _)| match m.kind {
                    RevisionKind::Insert => chain.iter().any(|c| c.name == "ins"),
                    RevisionKind::Format => {
                        node.kid("rPr").and_then(|r| r.kid("rPrChange")).is_some()
                    }
                    RevisionKind::Delete => false,
                })
    };
    let mut w = RunWriter::new(xml, pfx, p, &loaded)?;
    // 解除したリンクの包み（元の要素の始まりの位置）。中の印もこの外へ出す
    let unlinked: Vec<usize> = p
        .runs
        .iter()
        .filter(|r| r.link.is_none())
        .filter_map(source)
        .filter(|(_, _, o)| o.link.is_some())
        .flat_map(|(_, chain, _)| chain.iter().filter(|n| is_link(n)).map(|n| n.start))
        .collect();
    let kept = |chain: &[&'a Raw]| -> Vec<&'a Raw> {
        let linked = chain.iter().copied();
        linked.filter(|n| !unlinked.contains(&n.start)).collect()
    };
    let marker = |w: &mut RunWriter<'a>, &(j, m): &(usize, usize)| {
        let Some(mk) = ix.flat.get(&j).and_then(|f| f.markers.get(m)) else {
            return;
        };
        let gone = |c: &&Raw| c.name == "del" && ix.done.contains_key(&(1, mark_id(c)));
        if mk.chain.iter().any(gone) {
            return;
        }
        let ins = raw_id(RevisionKind::Insert, w.at);
        w.enter(open_wraps(xml, pfx, &kept(&mk.chain), ins, &ix.done));
        w.close();
        w.out.extend_from_slice(&xml[mk.node.start..mk.node.end]);
    };
    for (k, r) in p.runs.iter().enumerate() {
        let around = |after| n.and_then(|n| ix.around.get(&((n, k), after)));
        around(false)
            .into_iter()
            .flatten()
            .for_each(|m| marker(&mut w, m));
        // 移し印の空のランと、`markers` が書くランは書かない
        let marked =
            source_of(p, r).is_some_and(|(j, i)| ix.flat.get(&j).is_some_and(|f| f.is_marker(i)));
        if !marked && (r.source.index != usize::MAX || !r.text.is_empty()) {
            match source(r) {
                Some((node, chain, o)) => {
                    let ins = raw_id(RevisionKind::Insert, w.at);
                    w.enter(open_wraps(xml, pfx, &kept(chain), ins, &ix.done));
                    let mut run = o.clone();
                    let mut bytes = Cow::Borrowed(xml);
                    let mut node = node.clone();
                    let change = node.kid("rPr").and_then(|r| r.kid("rPrChange"));
                    if let Some(ch) = change {
                        let id = mark_id(ch);
                        if let Some(accept) = ix.done.get(&(2, id)) {
                            if !accept
                                && let Some(Block::Paragraph(op)) =
                                    source_of(p, r).and_then(|(j, _)| sib.orig.get(j))
                                && let Some(m) =
                                    op.revisions.iter().find(|m| mark_key(m) == (2, id))
                            {
                                restore_format(&mut run, m).map_err(|_| BAD_MARKS)?;
                            }
                            let new = resolved_xml(xml, pfx, &node, &ix.done, false);
                            node = parse_raw(&new)?;
                            bytes = new.into();
                        } else if let Some(new_id) = raw_id(RevisionKind::Format, w.at)
                            && new_id != id
                        {
                            let one = xml[node.start..node.end].to_vec();
                            let raw = parse_raw(&one)?;
                            if let Some(ch) = raw.kid("rPr").and_then(|r| r.kid("rPrChange")) {
                                let tag = with_id(open_tag_bytes(&one, ch), ch, pfx, new_id);
                                let new = splice(&one, vec![(ch.start..ch.open_end, tag)]);
                                node = parse_raw(&new)?;
                                bytes = new.into();
                            }
                        }
                    }
                    if r.link.is_none()
                        && let Some(style) = o.link.as_ref().and_then(|l| l.style.as_deref())
                    {
                        let one = bytes[node.start..node.end].to_vec();
                        let raw = parse_raw(&one)?;
                        let found = raw.kid("rPr").and_then(|p| p.kid("rStyle"));
                        if let Some(s) = found.filter(|s| s.attr("val") == Some(style)) {
                            let new = splice(&one, vec![(s.start..s.end, Vec::new())]);
                            node = parse_raw(&new)?;
                            bytes = new.into();
                        }
                    }
                    run.link.clone_from(&r.link);
                    let found = Found {
                        run,
                        xml: bytes,
                        raw: node,
                    };
                    w.run(r, Some(&found))?;
                }
                None => {
                    w.enter(vec![]);
                    w.run(r, None)?;
                }
            }
        }
        around(true)
            .into_iter()
            .flatten()
            .for_each(|m| marker(&mut w, m));
    }
    n.and_then(|n| ix.tail.get(&n))
        .into_iter()
        .flatten()
        .for_each(|m| marker(&mut w, m));
    w.finish(p.runs.last())
}

/// 段落 1 つ。`orig` は元の段落（モデルと XML）、無ければ新しい段落。
pub(super) fn paragraph_xml<'a>(
    xml: &'a [u8],
    pfx: &'a str,
    p: &'a Paragraph,
    orig: Option<(&Paragraph, &Raw)>,
    sib: Siblings<'a>,
) -> Result<Vec<u8>, SaveError> {
    let index = || {
        sib.index
            .map(|c| c.get_or_init(|| Index::new(sib.orig, sib.raw, sib.now, sib.decisions)))
    };
    let keys = |q: &Paragraph| q.revisions.iter().map(mark_key).collect::<Vec<_>>();
    // ランの印を足したか、読み込んだ印を承諾・却下したか（段落の書式の印を足しただけならふつうの道）
    let (mut new_run_mark, mut removed) = (false, false);
    if let Some((o, _)) = orig {
        let (was, now) = (keys(o), keys(p));
        new_run_mark = now.iter().any(|k| k.0 != 3 && !was.contains(k));
        removed = was
            .iter()
            .any(|k| !now.contains(k) && sib.decisions.contains_key(k));
    }
    if let Some((o, raw)) = orig
        && removed
        && p.fields == o.fields
    {
        // 承諾・却下だけなら元の XML を解くだけ。ほかの編集もあれば下で作り直す
        if let Ok(x) = resolved_paragraph(xml, pfx, p, (o, raw), sib.decisions) {
            return Ok(x);
        }
    }
    // 数式は画面用の記号を足した文字で持つので、文字を直した段落は書けない。
    let math_moved = p.runs.iter().any(|r| {
        moved_from(r)
            .and_then(|(_, j)| sib.raw.get(j))
            .is_some_and(has_math_parts)
    });
    if math_moved || orig.is_some_and(|(o, raw)| o.runs != p.runs && has_math_parts(raw)) {
        return Err(SaveError::Unsupported(
            "数式のある段落の文字は、まだ直せません",
        ));
    }
    let own = orig.map(|(o, _)| o);
    // 割った・つないだ後の段落は、元の段落のどれかのフィールドを持つ。表示値の書き換えは保存できない
    let own_fields = own.is_some_and(|o| o.fields == p.fields);
    if !own_fields
        && !p.fields.is_empty()
        && !index().is_some_and(|ix| p.fields.iter().all(|f| ix.fields.contains(&f)))
    {
        return Err(SaveError::Unsupported(
            "フィールドの更新結果の保存はまだできません",
        ));
    }
    let sect = match sib.removed.contains(&p.break_source()) {
        true => Some(None),
        false => joined_sect(xml, p, sib),
    };
    // 移し印の指す段落にランでない子（ブックマークなど）があれば、作り直して引き継ぐ
    let carries = p.runs.iter().any(|r| {
        r.source.index == usize::MAX
            && moved_from(r)
                .and_then(|(_, j)| sib.raw.get(j))
                .is_some_and(|raw| {
                    raw.kids
                        .iter()
                        .any(|k| !matches!(k.name.as_str(), "pPr" | "proofErr" | "r"))
                })
    });
    // 移し印が指す物が無ければ、空の移し印は落として元のバイト列を使う道に乗せる
    let unused = |r: &Run| r.source.index == usize::MAX && r.text.is_empty();
    let plain: Vec<&Run> = p.runs.iter().filter(|r| !unused(r)).collect();
    let dflt = ParaProps::default();
    // 割ってできた段落は、元の段落の `pPr` を引き継ぐ（モデルに無い設定も残る）
    let from = match orig {
        Some((o, raw)) => Some((o, raw)),
        None => p.runs.iter().find_map(|r| {
            let j = moved_from(r)?.1;
            match (sib.orig.get(j)?, sib.raw.get(j)?) {
                (Block::Paragraph(o), raw) => Some((o, raw)),
                _ => None,
            }
        }),
    };
    let mut old_ppr = from.and_then(|(_, r)| r.kid("pPr"));
    let mut op = from.map_or(&dflt, |(o, _)| &o.props).clone();
    let on = from.and_then(|(o, _)| o.numbering.as_ref());
    let os = from.and_then(|(o, _)| o.style_id.as_deref());
    // 承諾・却下した段落の書式の印を解き、新しい段落には節の区切りと書式の変更の記録を持ち込まない
    let mut ppr_buf = Cow::Borrowed(xml);
    let resolved_raw;
    if let Some(r) = old_ppr {
        let change = r.kid("pPrChange").map(mark_id);
        let done = change.and_then(|id| Some((id, *sib.decisions.get(&(3, id))?)));
        let done = done.filter(|(id, _)| !keys(p).contains(&(3, *id)));
        let split = orig.is_none() && (change.is_some() || r.kid("sectPr").is_some());
        if done.is_some() || split {
            let mut new = xml[r.start..r.end].to_vec();
            if let Some((id, accept)) = done {
                new = resolved_xml(xml, pfx, r, sib.decisions, false);
                if !accept
                    && let Some((o, _)) = from
                    && let Some(m) = o.revisions.iter().find(|m| mark_key(m) == (3, id))
                    && let Some(align) = para_mark_align(m)
                {
                    op.align = align;
                }
            }
            if split && !new.is_empty() {
                let root = parse_raw(&new)?;
                let kids = root
                    .kids
                    .iter()
                    .filter(|k| !matches!(k.name.as_str(), "sectPr" | "pPrChange"));
                let inner = kids.flat_map(|k| new[k.start..k.end].to_vec()).collect();
                new = wrap(pfx, "pPr", inner);
            }
            if new.is_empty() {
                old_ppr = None;
            } else {
                resolved_raw = parse_raw(&new)?;
                ppr_buf = new.into();
                old_ppr = Some(&resolved_raw);
            }
        }
    }
    let ppr_xml: &[u8] = &ppr_buf;
    let rewritten = matches!(ppr_buf, Cow::Owned(_));
    let ppr_changed = (&op, on, os) != (&p.props, p.numbering.as_ref(), p.style_id.as_deref());
    let ppr = match old_ppr {
        Some(r) if !ppr_changed => ppr_xml[r.start..r.end].to_vec(),
        _ => wrap(
            pfx,
            "pPr",
            ppr_inner(
                ppr_xml,
                pfx,
                old_ppr,
                (&op, &p.props),
                (os, p.style_id.as_deref()),
                (on, p.numbering.as_ref()),
            ),
        ),
    };
    let ppr = match sect {
        Some(Some(s)) => with_sect(without_sect(ppr)?, pfx, &s),
        Some(None) => without_sect(ppr)?,
        None => ppr,
    };
    // 記録した段落の書式の変更（読み込んだ `pPrChange` は元の `pPr` にある）
    let recorded = p.revisions.iter().find(|m| {
        para_mark_align(m).is_some()
            && !own.is_some_and(|o| o.revisions.iter().any(|x| mark_key(x) == mark_key(m)))
    });
    let ppr = match recorded {
        Some(m) => {
            let before = ParaProps {
                align: para_mark_align(m).flatten(),
                ..p.props.clone()
            };
            let inner = ppr_inner(
                ppr_xml,
                pfx,
                old_ppr,
                (&op, &before),
                (os, p.style_id.as_deref()),
                (on, p.numbering.as_ref()),
            );
            // `pPrChange` の中の `pPr` に書けない子を除く
            let full = wrap(pfx, "pPr", inner);
            let mut old = Vec::new();
            if !full.is_empty() {
                for k in &parse_raw(&full)?.kids {
                    if !matches!(k.name.as_str(), "rPr" | "sectPr" | "pPrChange") {
                        old.extend_from_slice(&full[k.start..k.end]);
                    }
                }
            }
            inject_ppr_change(ppr, pfx, m, old)
        }
        None => ppr,
    };
    if let Some((o, raw)) = orig
        && !removed
        && !rewritten
        && !raw.is_empty_el()
        && !new_run_mark
        && !carries
        // リンクの解除は包みの要素を外すので、全体を書き直す
        && !p.runs.iter().any(|r| {
            r.link.is_none()
                && is_own(r, o)
                && o.runs.get(r.source.index).is_some_and(|x| x.link.is_some())
        })
        // ランが別の段落へ移っていれば、ランでない子の置き場所を全体で決め直す
        && !sib
            .scan()
            .moved
            .contains(&(o.source.part.as_str(), o.source.index))
    {
        let at = raw.start;
        // 書式だけ変えた: pPr の所だけ差し替え、中身は元のまま
        if plain.len() == o.runs.len() && plain.iter().zip(&o.runs).all(|(a, b)| *a == b) {
            let range = old_ppr.map_or(raw.open_end..raw.open_end, |k| k.start..k.end);
            return Ok(splice(
                &xml[raw.start..raw.end],
                vec![(range.start - at..range.end - at, ppr)],
            ));
        }
        // ランの数と並びが同じ: 変えたランの `w:r` だけ差し替える（ins・hyperlink・コメントの範囲などはそのまま残る）
        let mut runs_raw = Vec::new();
        raw_runs(raw, &mut runs_raw);
        let same_shape = p.runs.len() == o.runs.len()
            && runs_raw.len() == o.runs.len()
            && p.runs
                .iter()
                .enumerate()
                .all(|(i, r)| r.source.index == i && is_own(r, o));
        if same_shape {
            let mut reps = vec![(
                old_ppr.map_or(raw.open_end..raw.open_end, |k| k.start..k.end),
                ppr,
            )];
            for (i, r) in p.runs.iter().enumerate() {
                if *r != o.runs[i] {
                    let rr = runs_raw[i];
                    reps.push((
                        rr.start..rr.end,
                        run_xml(xml, pfx, r, Some((&o.runs[i], rr)))?,
                    ));
                }
            }
            let reps = reps
                .into_iter()
                .map(|(r, b)| (r.start - at..r.end - at, b))
                .collect();
            return Ok(splice(&xml[raw.start..raw.end], reps));
        }
    }
    let ix = index();
    if ix.is_some_and(|ix| ix.loses) {
        return Err(LOSES_CONTENT);
    }
    let mut v = match orig {
        Some((_, raw)) => open_tag_bytes(xml, raw),
        None => format!("<{pfx}p>").into_bytes(),
    };
    v.extend(ppr);
    v.extend(contents_xml(xml, pfx, p, sib, ix)?);
    let close = orig.map_or_else(|| format!("{pfx}p"), |(_, raw)| raw.qname.clone());
    v.extend(format!("</{close}>").into_bytes());
    Ok(v)
}

/// ブロックの並び（本文・表のセル・ヘッダー・脚注で共通）を書く。`raw_kids` は元の親の子（`Source.index` の引き先）。
/// 変えていないブロックは元のバイト列。
#[allow(clippy::too_many_arguments)]
pub(super) fn blocks_xml<'a>(
    xml: &'a [u8],
    pfx: &'a str,
    part: &str,
    raw_kids: &'a [Raw],
    orig: &'a [Block],
    now: &'a [Block],
    decisions: &'a Decisions,
    removed: &'a [(&'a str, usize)],
) -> Result<Vec<u8>, SaveError> {
    let mut out = Vec::new();
    let index = OnceCell::new();
    let scan = OnceCell::new();
    let sib = Siblings {
        decisions,
        removed,
        orig,
        raw: raw_kids,
        now,
        index: Some(&index),
        scan: Some(&scan),
    };
    for b in now {
        block_xml(&mut out, xml, pfx, part, sib, b)?;
    }
    Ok(out)
}

/// ブロック1つを `out` に書く。
fn block_xml<'a>(
    out: &mut Vec<u8>,
    xml: &'a [u8],
    pfx: &'a str,
    part: &str,
    sib: Siblings<'a>,
    b: &'a Block,
) -> Result<(), SaveError> {
    let (orig, raw_kids, decisions) = (sib.orig, sib.raw, sib.decisions);
    let src = match b {
        Block::Paragraph(p) => &p.source,
        Block::Table(t) => &t.source,
        Block::Other(s) => s,
    };
    let at = (src.part == part)
        .then_some(src.index)
        .filter(|i| *i < orig.len() && *i < raw_kids.len());
    match (at, b) {
        // 節の区切りが消えた段落は、中身が同じでも書き直す
        (Some(i), _)
            if orig[i] == *b
                && !matches!(b, Block::Paragraph(p) if sib.removed.contains(&p.break_source())) =>
        {
            out.extend_from_slice(&xml[raw_kids[i].start..raw_kids[i].end])
        }
        (Some(i), Block::Paragraph(p)) => {
            let Block::Paragraph(o) = &orig[i] else {
                return Err(SaveError::Broken);
            };
            out.extend(paragraph_xml(xml, pfx, p, Some((o, &raw_kids[i])), sib)?)
        }
        (Some(i), Block::Table(t)) => {
            let Block::Table(o) = &orig[i] else {
                return Err(SaveError::Broken);
            };
            out.extend(table_xml(
                xml,
                pfx,
                part,
                t,
                Some((o, &raw_kids[i])),
                decisions,
            )?)
        }
        (None, Block::Paragraph(p)) => out.extend(paragraph_xml(xml, pfx, p, None, sib)?),
        (None, Block::Table(t)) => out.extend(table_xml(xml, pfx, part, t, None, decisions)?),
        _ => {
            return Err(SaveError::Unsupported(
                "元の場所を引けない要素は、まだ保存できません",
            ));
        }
    }
    Ok(())
}

/// 本文の `at` 番目のブロックだけを組み立ててみる（打つたびの確認用）。
#[allow(clippy::too_many_arguments)]
pub(super) fn check_block(
    xml: &[u8],
    root: &Raw,
    main: &str,
    orig: &[Block],
    now: &[Block],
    at: usize,
    decisions: &Decisions,
    removed: &[(&str, usize)],
) -> Result<(), SaveError> {
    let body = root.kid("body").ok_or(SaveError::Broken)?;
    if body.kids.len() != orig.len() {
        return Err(SaveError::Broken);
    }
    let Some(b) = now.get(at) else {
        return Err(SaveError::Broken);
    };
    let (index, scan) = (OnceCell::new(), OnceCell::new());
    let sib = Siblings {
        decisions,
        removed,
        orig,
        raw: &body.kids,
        now,
        index: Some(&index),
        scan: Some(&scan),
    };
    block_xml(&mut Vec::new(), xml, body.prefix(), main, sib, b)
}

/// `document.xml` の本文を、いまのブロックの並びで書き直す。変えていないブロックは元のバイト列。
#[allow(clippy::too_many_arguments)]
pub(super) fn body_xml(
    xml: &[u8],
    main: &str,
    orig: &[Block],
    now: &[Block],
    decisions: &Decisions,
    removed: &[(&str, usize)],
) -> Result<Vec<u8>, SaveError> {
    body_xml_at(xml, &parse_raw(xml)?, main, orig, now, decisions, removed)
}

/// `body_xml` の、読み終えた木（`root`）を使い回す形。
#[allow(clippy::too_many_arguments)]
pub(super) fn body_xml_at(
    xml: &[u8],
    root: &Raw,
    main: &str,
    orig: &[Block],
    now: &[Block],
    decisions: &Decisions,
    removed: &[(&str, usize)],
) -> Result<Vec<u8>, SaveError> {
    let body = root.kid("body").ok_or(SaveError::Broken)?;
    if body.kids.len() != orig.len() || (body.kids.is_empty() && body.is_empty_el()) {
        return Err(SaveError::Broken);
    }
    let from = body.kids.first().map_or(body.open_end, |k| k.start);
    let to = body.kids.last().map_or(body.open_end, |k| k.end);
    let mut out = xml[..from].to_vec();
    out.extend(blocks_xml(
        xml,
        body.prefix(),
        main,
        &body.kids,
        orig,
        now,
        decisions,
        removed,
    )?);
    out.extend_from_slice(&xml[to..]);
    Ok(out)
}

#[cfg(test)]
#[path = "body_tests.rs"]
mod tests;
