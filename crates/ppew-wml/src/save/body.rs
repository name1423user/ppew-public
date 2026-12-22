//! 本文（`document.xml`）の書き直し（WR-M5-1a）。変えた段落だけ書き、他の子要素は元のバイト列のまま。
//!
//! shortcut: 文字を変えた段落は、書式（`pPr`）と各ランの `rPr` は元を引き継ぐが、ラン以外の子
//! （リンク・コメントの範囲など）は元の所に残す。図や記号のランを消す・割る編集、リンクのある段落を
//! つないだり割ったりする編集は断る。貼り付けで増えた段落は元のランの `rPr` を引けない。

use super::raw::{Raw, build_kids, esc, parse_raw, splice};
use crate::edit::char_len;
use crate::model::*;
use crate::revisions::{Decisions, mark_key, para_mark_align, resolve_para, restore_format};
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

/// 下線・取り消し線・上付き/下付き。
type Effects = (bool, bool, Option<VertAlign>);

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
        (o.underline, o.strike, o.vert_align)
    });
    let ne = (r.underline, r.strike, r.vert_align);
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
        return Ok(splice(
            &xml[raw.start..raw.end],
            vec![(range.start - at..range.end - at, rpr)],
        ));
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
        v.extend(drawing_xml(pfx, img).into_bytes());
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

/// 新しい画像の `w:drawing`。名前空間はこの要素の中で宣言する（どの部品に置いても自己完結）。
/// 行内でない画像は、画面と同じく段の左端・段落の上端に置く。
pub(super) fn drawing_xml(pfx: &str, img: &NewImage) -> String {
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
                    "<wp:anchor {ns} simplePos=\"0\" relativeHeight=\"{n}\" behindDoc=\"{behind}\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"column\"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV>{extent}{w}"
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

const TWO_SECTIONS: SaveError =
    SaveError::Unsupported("節の区切りのある段落どうしをつないだ編集の保存は、まだできません");

/// ランを文字から作り直しても何も消えないか（`run_xml` が書ける子だけを持つ）。
fn rewritable(run: &Raw) -> bool {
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

/// 段落を作り直すときに残すブックマーク（前に置く始まり、後ろに置く終わり）。位置は段落全体に広がる。
/// 書けない子・ランがあれば断る。`keeps(i)` は、`i` 番目のランが文字を変えずに残ること（元の XML のまま書ける）。
fn kept_marks(
    xml: &[u8],
    raw: &Raw,
    keeps: impl Fn(usize) -> bool,
) -> Result<(Vec<u8>, Vec<u8>), SaveError> {
    let (mut head, mut tail) = (Vec::new(), Vec::new());
    let mut run = 0;
    for k in &raw.kids {
        match k.name.as_str() {
            "pPr" | "proofErr" => {}
            "r" if rewritable(k) || keeps(run) => run += 1,
            "bookmarkStart" => head.extend_from_slice(&xml[k.start..k.end]),
            "bookmarkEnd" => tail.extend_from_slice(&xml[k.start..k.end]),
            _ => return Err(LOSES_CONTENT),
        }
    }
    Ok((head, tail))
}

/// 段落のまわり。別の段落から移ったランの元を引く（`orig`・`raw` は元の並び、`now` はいまの並び）。
#[derive(Clone, Copy)]
pub(super) struct Siblings<'a> {
    pub(super) decisions: &'a Decisions,
    orig: &'a [Block],
    raw: &'a [Raw],
    now: &'a [Block],
}

/// 承諾・却下なし（本文以外と新しい表）。
pub(super) static NO_DECISIONS: Decisions = Decisions::new();

impl Default for Siblings<'_> {
    fn default() -> Self {
        Siblings {
            decisions: &NO_DECISIONS,
            orig: &[],
            raw: &[],
            now: &[],
        }
    }
}

/// 別の段落から移ったランの `(部品, 元の段落の位置)`（`edit::mark_moved` の印）。
fn moved_from(r: &Run) -> Option<(&str, usize)> {
    let (part, i) = r.source.part.rsplit_once('#')?;
    Some((part, i.parse().ok()?))
}

/// ランが `o` 自身のものか。
fn is_own(r: &Run, o: &Paragraph) -> bool {
    r.source.part == o.source.part
        || moved_from(r) == Some((o.source.part.as_str(), o.source.index))
}

/// ランの元（XML とモデル）。自分の段落のものでも移ってきたものでもなければ `None`。
fn rpr_raw_of<'a>(
    own_raw: &[&'a Raw],
    r: &Run,
    own: Option<&Paragraph>,
    sib: Siblings<'a>,
) -> Option<(&'a Raw, Run)> {
    let i = r.source.index;
    if let Some(o) = own
        && is_own(r, o)
    {
        return Some((*own_raw.get(i)?, o.runs.get(i)?.clone()));
    }
    let (_, j) = moved_from(r)?;
    let Block::Paragraph(o) = sib.orig.get(j)? else {
        return None;
    };
    let mut runs = Vec::new();
    raw_runs(sib.raw.get(j)?, &mut runs);
    Some((*runs.get(i)?, o.runs.get(i)?.clone()))
}

/// つないでなくなった段落から引き継ぐもの（ブックマークと節の区切り）。
#[derive(Default)]
struct Joined {
    head: Vec<u8>,
    tail: Vec<u8>,
    sect: Option<Vec<u8>>,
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

/// つないでなくなった段落のブックマークと節の区切り。書けない中身があれば断る。同じ段落を引くものが複数あれば先頭だけが引き受ける。
fn joined_marks(
    xml: &[u8],
    p: &Paragraph,
    own: Option<&Paragraph>,
    sib: Siblings,
) -> Result<Joined, SaveError> {
    let mut joined = Joined::default();
    let mut from: Vec<usize> = p
        .runs
        .iter()
        .filter(|r| !own.is_some_and(|o| is_own(r, o)))
        .filter_map(|r| moved_from(r).map(|(_, j)| j))
        .collect();
    from.dedup();
    for j in from {
        let (Some(Block::Paragraph(o)), Some(raw)) = (sib.orig.get(j), sib.raw.get(j)) else {
            continue;
        };
        let kept = |b: &Block| matches!(b, Block::Paragraph(q) if q.source == o.source);
        let first = sib.now.iter().find_map(|b| match b {
            Block::Paragraph(q)
                if q.runs
                    .iter()
                    .any(|r| moved_from(r).is_some_and(|m| m.1 == j)) =>
            {
                Some(q)
            }
            _ => None,
        });
        if sib.now.iter().any(kept) || !first.is_some_and(|q| std::ptr::eq(q, p)) {
            continue;
        }
        let same = |r: &Run, i: usize| {
            r.source.index == i && o.runs.get(i).is_some_and(|x| x.text == r.text)
        };
        let (h, t) = kept_marks(xml, raw, |i| {
            p.runs
                .iter()
                .any(|r| moved_from(r).is_some_and(|m| m.1 == j) && same(r, i))
        })?;
        joined.head.extend(h);
        joined.tail.extend(t);
        if let Some(s) = raw.kid("pPr").and_then(|p| p.kid("sectPr"))
            && joined.sect.replace(xml[s.start..s.end].to_vec()).is_some()
        {
            return Err(TWO_SECTIONS);
        }
    }
    Ok(joined)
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

type Lookup<'a> = dyn Fn(&Run) -> Option<(Run, &'a Raw)> + 'a;

/// ランを順に書く。新しい変更履歴の印（`w:ins`・`w:del`・`w:rPrChange`）の境目でランを分ける。
/// `orig` が引けるランは元の `rPr` を引き継ぐ。
struct RunWriter<'a> {
    xml: &'a [u8],
    pfx: &'a str,
    /// 新しく書く印と、書き終えたか（削除だけ）。
    marks: Vec<(&'a RevisionMark, bool)>,
    cuts: Vec<usize>,
    orig: &'a Lookup<'a>,
    /// 書いた文字数。
    at: usize,
    /// 開いている `w:ins`。
    open: Option<i32>,
    out: Vec<u8>,
}

impl<'a> RunWriter<'a> {
    fn new(
        xml: &'a [u8],
        pfx: &'a str,
        p: &'a Paragraph,
        own: Option<&Paragraph>,
        orig: &'a Lookup<'a>,
    ) -> Result<Self, SaveError> {
        let len = char_len(&p.runs);
        let loaded: Vec<_> = own
            .iter()
            .flat_map(|o| o.revisions.iter().map(mark_key))
            .collect();
        let marks: Vec<_> = p
            .revisions
            .iter()
            .filter(|m| para_mark_align(m).is_none() && !loaded.contains(&mark_key(m)))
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
            orig,
            at: 0,
            open: None,
            out: vec![],
        })
    }

    fn close(&mut self) {
        if self.open.take().is_some() {
            self.out.extend(format!("</{}ins>", self.pfx).into_bytes());
        }
    }

    /// 元の XML をそのまま書く（`chars` はその中の文字数）。
    fn raw(&mut self, range: std::ops::Range<usize>, chars: usize) {
        self.close();
        self.out.extend_from_slice(&self.xml[range]);
        self.at += chars;
    }

    /// いまの位置から `chars` 文字の中に印があるか。
    fn marked(&self, chars: usize) -> bool {
        let (a, b) = (self.at, self.at + chars);
        self.marks.iter().any(|(m, _)| match m.kind {
            RevisionKind::Delete => a < m.start && m.start < b,
            _ => m.start < b && a < m.end,
        })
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

    fn run(&mut self, r: &Run) -> Result<(), SaveError> {
        let (xml, pfx, at) = (self.xml, self.pfx, self.at);
        let found = (self.orig)(r);
        let found = found.as_ref().map(|(o, raw)| (o, *raw));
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
            let mut x = run_xml(xml, pfx, &piece, found)?;
            if let Some(m) = format {
                // 元に `rPrChange` のあるランを分けて書くと二重になる
                if found.is_some_and(|(_, raw)| {
                    raw.kid("rPr").and_then(|r| r.kid("rPrChange")).is_some()
                }) {
                    return Err(BAD_MARKS);
                }
                let mut old = piece.clone();
                restore_format(&mut old, m).map_err(|_| BAD_MARKS)?;
                let mut rpr = run_rpr(xml, pfx, &old, found);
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
        self.close();
        self.deletes(self.at, last)?;
        for pos in self.cuts.clone() {
            self.deletes(pos, None)?;
        }
        Ok(self.out)
    }
}

/// 消したランだけを包む、消してよい要素。
fn deletable(k: &Raw) -> bool {
    let mut runs = vec![];
    raw_runs(k, &mut runs);
    matches!(
        k.name.as_str(),
        "hyperlink" | "smartTag" | "fldSimple" | "ins"
    ) && runs.iter().all(|r| rewritable(r))
}

/// `runs` を元の並び `kids`（最初のランの番号は `first`）の中に置く。リンク・コメントの範囲・
/// フィールドなど、ラン以外の子は元の所に残る。`moved(i)` は `i` 番目のランが別の段落へ移ったか。
fn place_runs(
    w: &mut RunWriter,
    kids: &[Raw],
    first: usize,
    runs: &[Run],
    own: &Paragraph,
    moved: &dyn Fn(usize) -> bool,
) -> Result<(), SaveError> {
    let mut i = first;
    let mut rest = runs;
    // 元の並びより前に来たランは、注の参照だけ書ける（移しても失う物が無い）
    let ahead = |w: &mut RunWriter, r: &Run| match is_own(r, own) && r.note_ref.is_none() {
        true => Err(LOSES_CONTENT),
        false => w.run(r),
    };
    for k in kids.iter().filter(|k| k.name != "pPr") {
        let mut inner = vec![];
        match k.name.as_str() {
            "r" => inner.push(k),
            _ => raw_runs(k, &mut inner),
        }
        let range = i..i + inner.len();
        i = range.end;
        if inner.is_empty() {
            if k.name != "proofErr" {
                w.raw(k.start..k.end, 0);
            }
            continue;
        }
        let mine = |r: &Run| is_own(r, own) && range.contains(&r.source.index);
        let (Some(a), Some(b)) = (rest.iter().position(mine), rest.iter().rposition(mine)) else {
            // 消えたか、別の段落へ移った。代わりに入れた文字はここに置く
            let new = rest.iter().take_while(|r| !is_own(r, own)).count();
            for r in &rest[..new] {
                w.run(r)?;
            }
            rest = &rest[new..];
            let mark = |r: &Raw| {
                r.kid("commentReference").is_some()
                    && r.kids
                        .iter()
                        .all(|c| matches!(c.name.as_str(), "rPr" | "commentReference"))
            };
            let gone = range.clone().any(moved);
            match k.name == "r" {
                true if gone || rewritable(k) => {}
                true if mark(k) => w.raw(k.start..k.end, 0),
                false if !gone && deletable(k) => {
                    w.close();
                    w.out.extend(markers(w.xml, k));
                }
                _ => return Err(LOSES_CONTENT),
            }
            continue;
        };
        for r in &rest[..a] {
            ahead(w, r)?;
        }
        let here = &rest[a..=b];
        rest = &rest[b + 1..];
        if k.name == "r" {
            here.iter().try_for_each(|r| w.run(r))?;
            continue;
        }
        let chars = char_len(here);
        if own.runs.get(range.clone()) == Some(here) && !w.marked(chars) {
            w.deletes(w.at, here.first())?;
            w.raw(k.start..k.end, chars);
        } else {
            w.raw(k.start..k.open_end, 0);
            place_runs(w, &k.kids, range.start, here, own, moved)?;
            w.raw(k.close_start..k.end, 0);
        }
    }
    rest.iter().try_for_each(|r| ahead(w, r))
}

/// 段落 1 つ。`orig` は元の段落（モデルと XML）、無ければ新しい段落。
pub(super) fn paragraph_xml(
    xml: &[u8],
    pfx: &str,
    p: &Paragraph,
    orig: Option<(&Paragraph, &Raw)>,
    sib: Siblings,
) -> Result<Vec<u8>, SaveError> {
    let keys = |q: &Paragraph| q.revisions.iter().map(mark_key).collect::<Vec<_>>();
    // ランの印を足したか、読み込んだ印を承諾・却下したか（段落の書式の印を足しただけならふつうの道）
    let (mut new_run_mark, mut removed) = (false, false);
    if let Some((o, _)) = orig {
        let (was, now) = (keys(o), keys(p));
        new_run_mark = now.iter().any(|k| k.0 != 3 && !was.contains(k));
        removed = was.iter().any(|k| !now.contains(k));
    }
    if let Some((o, raw)) = orig
        && removed
    {
        if p.fields != o.fields {
            return Err(SaveError::Unsupported(
                "フィールドの更新結果の保存はまだできません",
            ));
        }
        return resolved_paragraph(xml, pfx, p, (o, raw), sib.decisions);
    }
    let own = orig.map(|(o, _)| o);
    let Joined {
        head: joined_head,
        tail: joined_tail,
        sect,
    } = joined_marks(xml, p, own, sib)?;
    // 引き継ぐものが無ければ、空の移し印は落として元のバイト列を使う道に乗せる
    let mut p = std::borrow::Cow::Borrowed(p);
    let unused = |r: &Run| r.source.index == usize::MAX && r.text.is_empty();
    if joined_head.is_empty() && p.runs.iter().any(unused) {
        p.to_mut().runs.retain(|r| !unused(r));
    }
    let p = p.as_ref();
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
    let ppr = match sect {
        Some(_) if old_ppr.is_some_and(|k| k.kid("sectPr").is_some()) => return Err(TWO_SECTIONS),
        Some(s) => with_sect(ppr, pfx, &s),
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
                xml,
                pfx,
                old_ppr,
                (op, &before),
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
    let Some((o, raw)) = orig else {
        let mut v = format!("<{pfx}p>").into_bytes();
        v.extend(ppr);
        v.extend(joined_head);
        let lookup = |r: &Run| rpr_raw_of(&[], r, None, sib).map(|(raw, run)| (run, raw));
        let mut w = RunWriter::new(xml, pfx, p, None, &lookup)?;
        p.runs.iter().try_for_each(|r| w.run(r))?;
        v.extend(w.finish(p.runs.last())?);
        v.extend(joined_tail);
        v.extend(format!("</{pfx}p>").into_bytes());
        return Ok(v);
    };
    if p.fields != o.fields {
        return Err(SaveError::Unsupported(
            "フィールドの更新結果の保存はまだできません",
        ));
    }
    // 書式だけ変えた: pPr の所だけ差し替え、中身は元のまま
    if p.runs == o.runs && !new_run_mark && !raw.is_empty_el() {
        let range = old_ppr.map_or(raw.open_end..raw.open_end, |k| k.start..k.end);
        return Ok(splice(
            &xml[raw.start..raw.end],
            vec![(range.start - raw.start..range.end - raw.start, ppr)],
        ));
    }
    // ランの数と並びが同じ: 変えたランの `w:r` だけ差し替える（ins・hyperlink・コメントの範囲などはそのまま残る）
    let same_shape = !raw.is_empty_el()
        && !new_run_mark
        && p.runs.len() == o.runs.len()
        && runs_raw.len() == o.runs.len()
        && p.runs
            .iter()
            .enumerate()
            .all(|(i, r)| r.source.index == i && is_own(r, o));
    if same_shape {
        let at = raw.start;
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
    // 別の段落へ移ったラン（文字が同じなら、元の XML のまま移っている）
    let moved = |i: usize| {
        let to = |r: &Run| {
            moved_from(r) == Some((o.source.part.as_str(), o.source.index))
                && r.source.index == i
                && o.runs.get(i).is_some_and(|x| x.text == r.text)
        };
        sib.now.iter().any(|b| match b {
            Block::Paragraph(q) => q.source != o.source && q.runs.iter().any(to),
            _ => false,
        })
    };
    let mut v = open_tag_bytes(xml, raw);
    v.extend(ppr);
    v.extend(joined_head);
    let lookup = |r: &Run| rpr_raw_of(&runs_raw, r, own, sib).map(|(raw, run)| (run, raw));
    let mut w = RunWriter::new(xml, pfx, p, own, &lookup)?;
    place_runs(&mut w, &raw.kids, 0, &p.runs, o, &moved)?;
    v.extend(w.finish(p.runs.last())?);
    v.extend(joined_tail);
    v.extend(format!("</{}>", raw.qname).into_bytes());
    Ok(v)
}

/// ブロックの並び（本文・表のセル・ヘッダー・脚注で共通）を書く。`raw_kids` は元の親の子（`Source.index` の引き先）。
/// 変えていないブロックは元のバイト列。
pub(super) fn blocks_xml(
    xml: &[u8],
    pfx: &str,
    part: &str,
    raw_kids: &[Raw],
    orig: &[Block],
    now: &[Block],
    decisions: &Decisions,
) -> Result<Vec<u8>, SaveError> {
    let mut out = Vec::new();
    let sib = Siblings {
        decisions,
        orig,
        raw: raw_kids,
        now,
    };
    for b in now {
        let src = match b {
            Block::Paragraph(p) => &p.source,
            Block::Table(t) => &t.source,
            Block::Other(s) => s,
        };
        let at = (src.part == part)
            .then_some(src.index)
            .filter(|i| *i < orig.len() && *i < raw_kids.len());
        match (at, b) {
            (Some(i), _) if orig[i] == *b => {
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
    }
    Ok(out)
}

/// 表。元と行・セルの並びが同じなら、表・行・セルの開始タグと `tblPr`・`tblGrid`・`trPr`・`tcPr` は元のまま
/// セルの中身だけ書く。並びが変わった表と新しい表は新しく書く。
///
/// shortcut: 並びが変わった表は `tblPr` などの書式を持ち越さず（罫線だけの素の表）、`Other`（セルの
/// プロパティ以外の理解しない要素）を落とす。行の挿入・削除の操作ができる WR-M3 の表の編集で見直す。
/// 行の見出し・分割禁止の変更は元の `trPr` のままでは書き換わらない。
pub(super) fn table_xml(
    xml: &[u8],
    pfx: &str,
    part: &str,
    t: &Table,
    orig: Option<(&Table, &Raw)>,
    decisions: &Decisions,
) -> Result<Vec<u8>, SaveError> {
    if t.layout != orig.map(|(o, _)| o.layout.clone()).unwrap_or_default() {
        return Err(SaveError::Unsupported(
            "表の幅・結合・罫線・塗りは、まだ保存できません",
        ));
    }
    if let Some((o, raw)) = orig {
        let trs: Vec<&Raw> = raw.kids.iter().filter(|k| k.name == "tr").collect();
        let same = !raw.is_empty_el()
            && t.same_shape(o)
            && trs.len() == o.rows.len()
            && o.rows
                .iter()
                .zip(&trs)
                .all(|(r, tr)| tr.kids.iter().filter(|k| k.name == "tc").count() == r.cells.len());
        if same {
            let mut reps = vec![];
            for ((nr, or), tr) in t.rows.iter().zip(&o.rows).zip(&trs) {
                let tcs = tr.kids.iter().filter(|k| k.name == "tc");
                for ((now, was), c) in nr.cells.iter().zip(&or.cells).zip(tcs) {
                    if now == was {
                        continue;
                    }
                    if c.is_empty_el() {
                        return Err(SaveError::Broken);
                    }
                    let cell = blocks_xml(xml, pfx, part, &c.kids, was, now, decisions)?;
                    reps.push((c.open_end - raw.start..c.close_start - raw.start, cell));
                }
            }
            return Ok(splice(&xml[raw.start..raw.end], reps));
        }
    }
    let cols = t
        .rows
        .iter()
        .map(|r| r.cells.len())
        .max()
        .unwrap_or(1)
        .max(1);
    let w = 9000 / cols;
    let mut v = format!(
        "<{pfx}tbl><{pfx}tblPr><{pfx}tblW {pfx}w=\"0\" {pfx}type=\"auto\"/><{pfx}tblBorders>"
    )
    .into_bytes();
    for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        v.extend(format!("<{pfx}{side} {pfx}val=\"single\" {pfx}sz=\"4\" {pfx}space=\"0\" {pfx}color=\"auto\"/>").into_bytes());
    }
    v.extend(format!("</{pfx}tblBorders></{pfx}tblPr><{pfx}tblGrid>").into_bytes());
    for _ in 0..cols {
        v.extend(format!("<{pfx}gridCol {pfx}w=\"{w}\"/>").into_bytes());
    }
    v.extend(format!("</{pfx}tblGrid>").into_bytes());
    for r in &t.rows {
        v.extend(format!("<{pfx}tr>").into_bytes());
        if r.is_header || r.cant_split {
            v.extend(format!("<{pfx}trPr>").into_bytes());
            if r.cant_split {
                v.extend(format!("<{pfx}cantSplit/>").into_bytes());
            }
            if r.is_header {
                v.extend(format!("<{pfx}tblHeader/>").into_bytes());
            }
            v.extend(format!("</{pfx}trPr>").into_bytes());
        }
        for cell in &r.cells {
            v.extend(
                format!(
                    "<{pfx}tc><{pfx}tcPr><{pfx}tcW {pfx}w=\"{w}\" {pfx}type=\"dxa\"/></{pfx}tcPr>"
                )
                .into_bytes(),
            );
            let blocks: Vec<&Block> = cell
                .iter()
                .filter(|b| !matches!(b, Block::Other(_)))
                .collect();
            for b in &blocks {
                match b {
                    Block::Paragraph(p) => {
                        v.extend(paragraph_xml(xml, pfx, p, None, Siblings::default())?)
                    }
                    Block::Table(n) => v.extend(table_xml(xml, pfx, part, n, None, decisions)?),
                    Block::Other(_) => {}
                }
            }
            // セルは段落で終わらないと Word が開けない
            if !matches!(blocks.last(), Some(Block::Paragraph(_))) {
                v.extend(format!("<{pfx}p/>").into_bytes());
            }
            v.extend(format!("</{pfx}tc>").into_bytes());
        }
        v.extend(format!("</{pfx}tr>").into_bytes());
    }
    v.extend(format!("</{pfx}tbl>").into_bytes());
    Ok(v)
}

/// `document.xml` の本文を、いまのブロックの並びで書き直す。変えていないブロックは元のバイト列。
pub(super) fn body_xml(
    xml: &[u8],
    main: &str,
    orig: &[Block],
    now: &[Block],
    decisions: &Decisions,
) -> Result<Vec<u8>, SaveError> {
    let root = parse_raw(xml)?;
    let body = root.kid("body").ok_or(SaveError::Broken)?;
    if body.kids.len() != orig.len() || body.kids.is_empty() {
        return Err(SaveError::Broken);
    }
    let mut out = xml[..body.kids[0].start].to_vec();
    out.extend(blocks_xml(
        xml,
        body.prefix(),
        main,
        &body.kids,
        orig,
        now,
        decisions,
    )?);
    out.extend_from_slice(&xml[body.kids[body.kids.len() - 1].end..]);
    Ok(out)
}

#[cfg(test)]
#[path = "body_tests.rs"]
mod tests;
