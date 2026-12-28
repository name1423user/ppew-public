//! 入力欄（コンテンツコントロール `w:sdt`）の記入。本文ではキャレットが入らない段落を、欄の一覧から
//! 書き換える。保存は元の XML のその段落と「入力前の表示」の印だけを差し替える。
//!
//! shortcut: 直せるのは、欄の中の「文字とタブ・改行だけの段落」。目次、チェックボックス、選択肢、日付、
//! 画像、データと結び付いた欄、ロックされた欄は出さない（書き換えると中身か Word の扱いが壊れる）。
//! 段落の中に置かれた欄は、本文でそのまま打てるのでここには出さない。

use crate::edit::{EditError, Editor};
use crate::model::{Document, FormField, Run};
use crate::save::raw::{Raw, esc, parse_raw, splice};
use std::ops::Range;

/// 欄の中の、直せる段落1つ。
struct Found<'a> {
    block: usize,
    nth: usize,
    /// その `body` のブロックの中で何番目の段落か（直下の `sdt` のときだけ。表示の更新に使う）。
    shown: Option<usize>,
    sdt: &'a Raw,
    p: &'a Raw,
}

const SKIP_KINDS: [&str; 12] = [
    "docPartObj",
    "docPartList",
    "dataBinding",
    "checkbox",
    "dropDownList",
    "date",
    "picture",
    "group",
    "repeatingSection",
    "equation",
    "bibliography",
    "citation",
];

fn locked(sdt: &Raw) -> bool {
    sdt.kid("sdtPr").is_some_and(|pr| {
        pr.kids.iter().any(|k| {
            k.name == "docPartObj"
                || k.name == "lock"
                    && matches!(k.attr("val"), Some("contentLocked" | "sdtContentLocked"))
        })
    })
}

fn plain(p: &Raw) -> bool {
    p.kids.iter().all(|k| match k.name.as_str() {
        "pPr" | "proofErr" | "bookmarkStart" | "bookmarkEnd" => true,
        "r" => k.kids.iter().all(|c| match c.name.as_str() {
            "rPr" | "t" | "tab" | "cr" | "lastRenderedPageBreak" => true,
            "br" => c.attr("type").is_none(),
            _ => false,
        }),
        _ => false,
    })
}

fn find(root: &Raw) -> Vec<Found<'_>> {
    struct At<'a> {
        block: usize,
        top: bool,
        nth: usize,
        all: usize,
        out: Vec<Found<'a>>,
    }
    fn walk<'a>(n: &'a Raw, sdt: Option<&'a Raw>, closed: bool, at: &mut At<'a>) {
        for c in &n.kids {
            match c.name.as_str() {
                "p" => {
                    let shown = at.top.then_some(at.all);
                    at.all += 1;
                    let Some(sdt) = sdt else { continue };
                    let kind = sdt.kid("sdtPr").is_some_and(|pr| {
                        pr.kids
                            .iter()
                            .any(|k| SKIP_KINDS.contains(&k.name.as_str()))
                    });
                    if !closed && !kind && plain(c) {
                        at.out.push(Found {
                            block: at.block,
                            nth: at.nth,
                            shown,
                            sdt,
                            p: c,
                        });
                        at.nth += 1;
                    }
                }
                "sdtPr" | "sdtEndPr" | "tblPr" | "tblGrid" | "trPr" | "tcPr" => {}
                "sdt" => walk(c, Some(c), closed || locked(c), at),
                _ => walk(c, sdt, closed, at),
            }
        }
    }
    let mut at = At {
        block: 0,
        top: false,
        nth: 0,
        all: 0,
        out: vec![],
    };
    let Some(body) = root.kid("body") else {
        return at.out;
    };
    for (i, b) in body.kids.iter().enumerate() {
        (at.block, at.top, at.nth, at.all) = (i, b.name == "sdt", 0, 0);
        match b.name.as_str() {
            "sdt" => walk(b, Some(b), locked(b), &mut at),
            _ => walk(b, None, false, &mut at),
        }
    }
    at.out
}

fn text_of(xml: &[u8], p: &Raw) -> String {
    let mut out = String::new();
    for c in p
        .kids
        .iter()
        .filter(|k| k.name == "r")
        .flat_map(|r| &r.kids)
    {
        match c.name.as_str() {
            "t" => {
                let raw = String::from_utf8_lossy(&xml[c.open_end..c.close_start]);
                match quick_xml::escape::unescape(&raw) {
                    Ok(t) => out.push_str(&t),
                    Err(_) => out.push_str(&raw),
                }
            }
            "tab" => out.push('\t'),
            "br" | "cr" => out.push('\n'),
            _ => {}
        }
    }
    out
}

/// 本文の部品の、直せる欄。読めなければ空（本文の読み込みは別に済んでいる）。
pub(crate) fn read(xml: &[u8]) -> Vec<FormField> {
    if !xml.windows(4).any(|w| w == b"sdt>") {
        return vec![];
    }
    let Ok(root) = parse_raw(xml) else {
        return vec![];
    };
    find(&root)
        .into_iter()
        .map(|f| {
            let pr = f.sdt.kid("sdtPr");
            let name = |n: &str| {
                pr.and_then(|p| p.kid(n)?.attr("val"))
                    .filter(|v| !v.is_empty())
            };
            FormField {
                block: f.block,
                nth: f.nth,
                shown: f.shown,
                label: name("alias").or(name("tag")).unwrap_or_default().into(),
                text: text_of(xml, f.p),
            }
        })
        .collect()
}

/// 段落を `text` の1つのランにする。書式は最初のランのもの（「入力前の表示」のスタイルは外す）。
fn paragraph(xml: &[u8], p: &Raw, text: &str) -> Vec<u8> {
    let w = p.prefix();
    let bytes = |n: &Raw| &xml[n.start..n.end];
    let mut out = if p.is_empty_el() {
        format!("<{w}p>").into_bytes()
    } else {
        xml[p.start..p.open_end].to_vec()
    };
    for k in p.kids.iter().filter(|k| k.name != "r") {
        out.extend_from_slice(bytes(k));
    }
    if !text.is_empty() {
        out.extend(format!("<{w}r>").into_bytes());
        let rpr = p
            .kids
            .iter()
            .find_map(|k| (k.name == "r").then(|| k.kid("rPr"))?);
        if let Some(rpr) = rpr.filter(|r| !r.is_empty_el()) {
            out.extend_from_slice(&xml[rpr.start..rpr.open_end]);
            for k in &rpr.kids {
                if !(k.name == "rStyle" && k.attr("val") == Some("PlaceholderText")) {
                    out.extend_from_slice(bytes(k));
                }
            }
            out.extend_from_slice(&xml[rpr.close_start..rpr.end]);
        }
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                out.extend(format!("<{w}br/>").into_bytes());
            }
            for (j, part) in line.split('\t').enumerate() {
                if j > 0 {
                    out.extend(format!("<{w}tab/>").into_bytes());
                }
                if !part.is_empty() {
                    out.extend(
                        format!("<{w}t xml:space=\"preserve\">{}</{w}t>", esc(part)).into_bytes(),
                    );
                }
            }
        }
        out.extend(format!("</{w}r>").into_bytes());
    }
    out.extend(format!("</{w}p>").into_bytes());
    out
}

/// `now` のうち `before` と違う欄を書いた本文の部品。元の欄が見つからなければ `None`（黙って落とさない）。
pub(crate) fn write(xml: &[u8], before: &[FormField], now: &[FormField]) -> Option<Vec<u8>> {
    let root = parse_raw(xml).ok()?;
    let found = find(&root);
    let mut reps: Vec<(Range<usize>, Vec<u8>)> = vec![];
    for (old, new) in before.iter().zip(now).filter(|(a, b)| a.text != b.text) {
        let f = found
            .iter()
            .find(|f| (f.block, f.nth) == (new.block, new.nth))
            .filter(|f| text_of(xml, f.p) == old.text)?;
        reps.push((f.p.start..f.p.end, paragraph(xml, f.p, &new.text)));
        // この印が残ると、Word は中の文字を「入力前の表示」とみなす。
        if let Some(mark) = f.sdt.kid("sdtPr").and_then(|p| p.kid("showingPlcHdr"))
            && !reps.iter().any(|(r, _)| r.start == mark.start)
        {
            reps.push((mark.start..mark.end, vec![]));
        }
    }
    Some(splice(xml, reps))
}

/// 欄の文章を置き換える。表示だけの段落（`body_wrapped`）も合わせる。
pub(crate) fn set_text(doc: &mut Document, i: usize, text: String) -> Result<String, EditError> {
    let f = doc.form_fields.get_mut(i).ok_or(EditError::NoSuchField)?;
    let old = std::mem::replace(&mut f.text, text.clone());
    let (block, shown) = (f.block, f.shown);
    if let Some(n) = shown
        && let Some((_, p)) = doc.body_wrapped.iter_mut().filter(|w| w.0 == block).nth(n)
    {
        let mut run = p.runs.iter().next().cloned().unwrap_or_else(Run::default);
        run.text = text;
        p.runs = vec![run].into();
    }
    Ok(old)
}

impl Editor {
    /// 直せる入力欄の一覧。
    pub fn form_fields(&self) -> &[FormField] {
        &self.document().form_fields
    }
}
