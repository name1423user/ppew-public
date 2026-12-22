//! スライドの大きさを変えた資料の保存（ROADMAP UI-3c、D-164）。
//!
//! 資料モデルの差分として書くと、継承していた位置と文字の大きさが全部スライドに書かれ、スライド番号などの
//! フィールドも普通の文字になる。そこで、開いた時の資料モデルと元の XML の両方に同じ縮尺を掛けてから、
//! いつもの「違う所だけ書く」保存をする。縮尺を掛けるのは位置・大きさ・文字・字下げ・段落の間隔だけで、
//! ほかの要素と属性はそのまま残る。

use std::borrow::Cow;
use std::collections::HashSet;

use ppew_core::edit::{SlideFit, resize_slides};
use ppew_core::model::{Emu, Presentation, Rect};
use ppew_core::package::part_key;

use super::shape::PPR_ORDER;
use super::{Writer, ensure_ns};
use crate::SaveError;
use crate::raw::El;

const PRES_KIDS: &[&str] = &[
    "p:sldMasterIdLst",
    "p:notesMasterIdLst",
    "p:handoutMasterIdLst",
    "p:sldIdLst",
    "p:sldSz",
    "p:notesSz",
    "p:smartTags",
    "p:embeddedFontLst",
    "p:custShowLst",
    "p:photoAlbum",
    "p:custDataLst",
    "p:kinsoku",
    "p:defaultTextStyle",
    "p:modifyVerifier",
    "p:extLst",
];
const LEVELS: &[&str] = &[
    "a:defPPr",
    "a:lvl1pPr",
    "a:lvl2pPr",
    "a:lvl3pPr",
    "a:lvl4pPr",
    "a:lvl5pPr",
    "a:lvl6pPr",
    "a:lvl7pPr",
    "a:lvl8pPr",
    "a:lvl9pPr",
    "a:extLst",
];

/// 開いた時の資料モデルに、`pres` と同じ大きさの変更を順に掛けたもの。
pub(super) fn resized_base<'b>(
    base: &'b Presentation,
    pres: &Presentation,
) -> Cow<'b, Presentation> {
    let mut base = Cow::Borrowed(base);
    if !pres.prev_sizes.is_empty() {
        for size in pres.prev_sizes.iter().skip(1).chain([&pres.slide_size]) {
            resize_slides(base.to_mut(), *size);
        }
    }
    base
}

/// 部品の木に大きさの変更を掛ける。関わらない部品（ノートなど）は変えない。
pub(super) fn resize_part(root: &mut El, fits: &[SlideFit]) -> Result<(), SaveError> {
    match root.local() {
        "presentation" => return presentation(root, fits),
        "sld" | "sldLayout" | "sldMaster" => {
            for f in fits {
                if let Some(tree) = local_mut(root, "cSld").and_then(|c| local_mut(c, "spTree")) {
                    shapes(tree, f, true);
                }
                text(root, f);
            }
        }
        // SmartArt の描画済みの図形（`dsp:drawing`）。枠の左上が原点なので、ずれは足さない
        "drawing" => {
            for f in fits {
                if let Some(tree) = local_mut(root, "spTree") {
                    shapes(tree, f, false);
                }
                text(root, f);
            }
        }
        _ => {}
    }
    Ok(())
}

fn presentation(root: &mut El, fits: &[SlideFit]) -> Result<(), SaveError> {
    let Some(last) = fits.last() else {
        return Ok(());
    };
    ensure_ns(root)?;
    let size = root.ensure("p:sldSz", PRES_KIDS);
    size.set("cx", Some(last.size.0.0.to_string()));
    size.set("cy", Some(last.size.1.0.to_string()));
    // 前の大きさの名前（screen4x3 など）。省けば custom で、PowerPoint は cx・cy を使う
    size.set("type", None);
    // 大きさの指定がどこにも無い文字（既定の 18pt）も縮むように、既定の文字の大きさを書いておく
    let style = root.ensure("p:defaultTextStyle", PRES_KIDS);
    for level in LEVELS.iter().filter(|l| l.starts_with("a:lvl")) {
        let rpr = style.ensure(level, LEVELS).ensure("a:defRPr", PPR_ORDER);
        if rpr.attr("sz").is_none() {
            rpr.set("sz", Some("1800".to_owned()));
        }
    }
    for f in fits {
        text(style, f);
    }
    Ok(())
}

fn local_mut<'e>(e: &'e mut El, name: &str) -> Option<&'e mut El> {
    e.els_mut().find(|k| k.local() == name)
}

fn map(e: &mut El, name: &str, f: impl Fn(i64) -> i64) {
    if let Some(v) = e.attr(name).and_then(|v| v.parse::<i64>().ok()) {
        e.set(name, Some(f(v).to_string()));
    }
}

/// 文字の大きさ・字下げ・段落の間隔・表の行と列。`root` の子孫すべて。
fn text(root: &mut El, f: &SlideFit) {
    root.walk_mut(&mut |e| match e.local() {
        "rPr" | "endParaRPr" | "defRPr" => map(e, "sz", |v| f.font(v)),
        "spcPts" | "buSzPts" => map(e, "val", |v| f.len(v)),
        "tab" => map(e, "pos", |v| f.len(v)),
        "gridCol" => map(e, "w", |v| f.len(v)),
        "tr" => map(e, "h", |v| f.len(v)),
        n if n == "pPr" || n == "defPPr" || (n.starts_with("lvl") && n.ends_with("pPr")) => {
            for name in ["marL", "marR", "indent"] {
                map(e, name, |v| f.len(v));
            }
        }
        _ => {}
    });
}

/// 図形の並びの位置と大きさ。`top` はスライド直下（中央に寄せるずれを足す）。
fn shapes(tree: &mut El, f: &SlideFit, top: bool) {
    let place = |x: Option<&mut El>| {
        if let Some(x) = x {
            frame(
                x,
                "off",
                "ext",
                |r| if top { f.frame(r) } else { f.rect(r) },
            );
        }
    };
    for e in tree.els_mut() {
        match e.local() {
            "graphicFrame" | "contentPart" => place(local_mut(e, "xfrm")),
            "sp" | "pic" | "cxnSp" => {
                place(local_mut(e, "spPr").and_then(|p| local_mut(p, "xfrm")));
                // SmartArt の描画の文字の枠
                place(local_mut(e, "txXfrm"));
            }
            "grpSp" => {
                if let Some(x) = local_mut(e, "grpSpPr").and_then(|p| local_mut(p, "xfrm")) {
                    frame(x, "chOff", "chExt", |r| f.rect(r));
                    place(Some(x));
                }
                shapes(e, f, false);
            }
            "AlternateContent" | "Choice" | "Fallback" => shapes(e, f, top),
            _ => {}
        }
    }
}

/// `a:xfrm` の位置 `off` と大きさ `ext` を `to` で変える。
fn frame(x: &mut El, off: &str, ext: &str, to: impl Fn(Rect) -> Rect) {
    let mut get = |e: &str, a: &str| {
        let v = local_mut(x, e).and_then(|e| e.attr(a)?.parse().ok());
        Emu(v.unwrap_or(0))
    };
    let r = to(Rect {
        x: get(off, "x"),
        y: get(off, "y"),
        width: get(ext, "cx"),
        height: get(ext, "cy"),
    });
    for (e, a, v) in [
        (off, "x", r.x),
        (off, "y", r.y),
        (ext, "cx", r.width),
        (ext, "cy", r.height),
    ] {
        if let Some(e) = local_mut(x, e) {
            map(e, a, |_| v.0);
        }
    }
}

impl Writer<'_> {
    /// ほかの編集が無い部品 `part` を、大きさの変更だけ掛けて書く。
    pub(super) fn write_resized(&mut self, part: &str) -> Result<(), SaveError> {
        if let Some(d) = self.doc_or_none(part)? {
            self.out.insert(part.to_owned(), d.to_bytes());
        }
        Ok(())
    }

    /// `presentation.xml`・マスター・レイアウトと、スライド `slides` を含む各部品の SmartArt の描画を書く。
    pub(super) fn write_resized_shared(&mut self, slides: &[String]) -> Result<(), SaveError> {
        let done: HashSet<String> = self.out.keys().map(|k| part_key(k)).collect();
        let main = self.main_part()?;
        if !done.contains(&part_key(&main)) {
            self.write_resized(&main)?;
        }
        let mut queue = slides.to_vec();
        for (ty, master) in self.rel_targets(&main)? {
            if ty.ends_with("/slideMaster") {
                queue.push(master);
            }
        }
        let mut seen: HashSet<String> = queue.iter().map(|p| part_key(p)).collect();
        while let Some(part) = queue.pop() {
            for (ty, t) in self.rel_targets(&part)? {
                let layout = ty.ends_with("/slideLayout");
                if (layout || ty.ends_with("/diagramDrawing")) && seen.insert(part_key(&t)) {
                    queue.push(t);
                }
            }
            if !done.contains(&part_key(&part)) {
                self.write_resized(&part)?;
            }
            self.release();
        }
        Ok(())
    }
}
