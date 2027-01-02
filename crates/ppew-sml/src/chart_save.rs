//! グラフの保存（SH-M4-2a、AC-020・AC-021）。開いた時の控えと比べて、変えたグラフだけ書き換える。
//!
//! - 動かした・大きさを変えた: drawing のそのアンカーの `from`・`to`・`ext`・`pos` だけ書き換える。
//! - 中身を変えた: `c:chartSpace` の中の、変えた所（タイトル・凡例・系列の色・軸のタイトル）だけ
//!   書き換える。種類かデータ範囲を変えたときは `c:plotArea` の中のグラフの要素と軸を作り直す
//!   （`c:layout` など plotArea のほかの要素は残す）。
//! - 足した: chart の部品・drawing のアンカー・関係・内容の種類を足す（drawing が無いシートには drawing も）。
//! - 消した: アンカーと drawing の関係を外し、chart の部品とその関係を消す（空になった drawing は残す）。
//! - 写真も同じ。足した画像は xl/media（同じ中身は1つ）に入れ、どの関係からも指されなくなった画像は
//!   消す。置き方が元と違う写真（伸ばさない写真にした twoCell）はアンカーの要素ごと書き直す。

use crate::Workbook;
use crate::chart::{ChartAnchor, ChartContent, ChartSpec, SheetChart, StoredChart};
use crate::save::{SaveError, esc};
use ppew_core::model::{Chart, ChartKind, Color};
use ppew_core::package::{Package, resolve_target};
use ppew_ooxml::{PartChanges, SeriesRefs};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::sync::Arc;

const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
/// 作り直した軸の番号（plotArea の中の軸は作り直すときに全部入れ替えるので重ならない）。
const AX1: u32 = 500_000_001;
const AX2: u32 = 500_000_002;

/// XML の1つの要素の位置。木は添字でたどる（根からの名前の列を要素ごとに持たない。5s22）。
#[derive(Debug)]
pub(crate) struct El {
    /// 自分の添字（`elements` の戻り値の中）。
    pub(crate) idx: usize,
    /// 親の添字（根は `None`）。
    pub(crate) parent: Option<usize>,
    /// 深さ（根が 1）。
    pub(crate) depth: usize,
    /// 子孫は `idx + 1..end`（文書の順で続く）。
    pub(crate) end: usize,
    /// 局所名。
    local: String,
    /// 接頭辞つきの名前（`c:title`）。
    pub(crate) qname: String,
    /// 属性（局所名, 値）。
    pub(crate) attrs: Vec<(String, String)>,
    /// 開始タグの始まりから終了タグの終わりまで。
    pub(crate) span: Range<usize>,
    /// 中身（空要素は開始タグの終わりの空の範囲）。
    pub(crate) inner: Range<usize>,
}

impl El {
    pub(crate) fn name(&self) -> &str {
        &self.local
    }

    pub(crate) fn prefix(&self) -> &str {
        self.qname.rfind(':').map_or("", |i| &self.qname[..=i])
    }

    pub(crate) fn attr(&self, k: &str) -> Option<&str> {
        crate::print::get(&self.attrs, k)
    }

    pub(crate) fn contains(&self, o: &El) -> bool {
        o.span.start >= self.inner.start && o.span.end <= self.inner.end && o.span != self.span
    }

    /// 子孫（文書の順）。
    pub(crate) fn descendants<'a>(&self, els: &'a [El]) -> &'a [El] {
        els.get(self.idx + 1..self.end).unwrap_or(&[])
    }

    /// 親（根は `None`）。
    pub(crate) fn up<'a>(&self, els: &'a [El]) -> Option<&'a El> {
        self.parent.and_then(|i| els.get(i))
    }

    /// 祖先（親から根へ）。
    pub(crate) fn ancestors<'a>(&self, els: &'a [El]) -> impl Iterator<Item = &'a El> + use<'a> {
        std::iter::successors(self.up(els), move |e| e.up(els))
    }

    /// 根から自分までの名前が `tail` で終わるか（`[.., "sheets", "sheet"]`）。
    pub(crate) fn ends_with(&self, els: &[El], tail: &[&str]) -> bool {
        let mut at = Some(self);
        for n in tail.iter().rev() {
            match at {
                Some(e) if e.name() == *n => at = e.up(els),
                _ => return false,
            }
        }
        true
    }

    /// 根から自分までの名前。深さぶんかかるので、深さで絞ってから呼ぶ。
    pub(crate) fn path<'a>(&'a self, els: &'a [El]) -> Vec<&'a str> {
        let mut out: Vec<&str> = std::iter::once(self)
            .chain(self.ancestors(els))
            .map(El::name)
            .collect();
        out.reverse();
        out
    }
}

/// すべての要素の位置（文書の順）。壊れた XML は `None`。
pub(crate) fn elements(xml: &[u8]) -> Option<Vec<El>> {
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let (mut out, mut open) = (Vec::<El>::new(), Vec::<usize>::new());
    loop {
        let before = r.buffer_position() as usize;
        let ev = r.read_event_into(&mut buf).ok()?;
        let after = r.buffer_position() as usize;
        match ev {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let idx = out.len();
                let el = El {
                    idx,
                    parent: open.last().copied(),
                    depth: open.len() + 1,
                    end: idx + 1,
                    local: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(),
                    qname: String::from_utf8_lossy(e.name().as_ref()).into_owned(),
                    attrs: crate::print::attrs(e),
                    span: before..after,
                    inner: after..after,
                };
                if matches!(ev, Event::Start(_)) {
                    open.push(idx);
                }
                out.push(el);
            }
            Event::End(_) => {
                let end = out.len();
                let el = out.get_mut(open.pop()?)?;
                el.inner.end = before;
                el.span.end = after;
                el.end = end;
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    open.is_empty().then_some(out)
}

/// `parent` の直下の `name` の要素。
fn child<'a>(els: &'a [El], parent: &El, name: &str) -> Option<&'a El> {
    children(els, parent).find(|e| e.name() == name)
}

/// `parent` の直下の要素（孫は部分木ごと飛ばすので子の数だけかかる）。
pub(crate) fn children<'a>(els: &'a [El], parent: &El) -> impl Iterator<Item = &'a El> + use<'a> {
    let end = parent.end;
    std::iter::successors(els.get(parent.idx + 1), move |e| els.get(e.end))
        .take_while(move |e| e.idx < end)
}

/// 軸の位置が横（下・上）か。
fn horizontal(els: &[El], ax: &El) -> bool {
    child(els, ax, "axPos")
        .and_then(|p| p.attr("val"))
        .is_some_and(|v| v == "b" || v == "t")
}

const AXES: [&str; 4] = ["catAx", "valAx", "dateAx", "serAx"];

/// 軸の要素（plotArea の直下）。
fn axes<'a>(els: &'a [El], plot: &'a El) -> impl Iterator<Item = &'a El> {
    children(els, plot).filter(|e| AXES.contains(&e.name()))
}

/// 読み込みの途中の軸（axis_titles）。
#[derive(Default)]
struct AxisRead {
    /// 軸の要素の深さ。
    depth: usize,
    horizontal: bool,
    /// 最初の `axPos` を読んだか（2つ目からは見ない。child と同じ）。
    pos_done: bool,
    /// 最初の `title` の深さ（中を読んでいる間）。
    title_at: Option<usize>,
    /// 最初の `title` を読み終えたか（2つ目からは見ない）。
    title_done: bool,
    /// `a:p` ごとの文字。
    lines: Vec<String>,
    /// 開いている `a:p` の数（`a:t` は `a:p` の中だけ数える）。
    in_p: usize,
    /// 読んでいる `a:t` の中身の始まり。
    t_from: Option<usize>,
}

/// 読み込み時の横軸・縦軸のタイトル（グラフの部品の XML から）。開くたびに通るので、要素の表を
/// 作らずに1回流して読む（大きいグラフの部品でも線形・追加のメモリは深さぶん。5s22）。
/// 最初の `chart/plotArea` の直下の軸ごとに、最初の `title` の `a:p` の中の `a:t` を `a:p` ごとに改行で
/// つなぐ。`axPos` が `b`・`t` なら横軸。横・縦それぞれ空でない最初のもの。壊れた XML は両方 `None`。
pub(crate) fn axis_titles(xml: &[u8]) -> (Option<String>, Option<String>) {
    let Ok(s) = std::str::from_utf8(xml) else {
        return (None, None);
    };
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut out = (None, None);
    // 開いている要素の局所名（今の深さ = 長さ）
    let mut stack: Vec<Vec<u8>> = Vec::new();
    let (mut plot, mut plot_done): (Option<usize>, bool) = (None, false);
    let mut ax: Option<AxisRead> = None;
    loop {
        let before = r.buffer_position() as usize;
        let Ok(ev) = r.read_event_into(&mut buf) else {
            return (None, None);
        };
        let after = r.buffer_position() as usize;
        let (start, end) = match &ev {
            Event::Start(_) => (true, false),
            Event::Empty(_) => (true, true),
            Event::End(_) => (false, true),
            Event::Eof => break,
            _ => (false, false),
        };
        if let (true, Event::Start(e) | Event::Empty(e)) = (start, &ev) {
            let name = e.local_name().as_ref().to_vec();
            let depth = stack.len() + 1;
            if !plot_done && name == b"plotArea" && stack.last().is_some_and(|p| p == b"chart") {
                (plot, plot_done) = (Some(depth), true);
            } else if plot.is_some_and(|p| depth == p + 1)
                && AXES.iter().any(|a| a.as_bytes() == name)
            {
                ax = Some(AxisRead {
                    depth,
                    ..AxisRead::default()
                });
            } else if let Some(a) = ax.as_mut() {
                if depth == a.depth + 1 && name == b"axPos" && !a.pos_done {
                    let val = crate::print::attrs(e);
                    a.horizontal =
                        crate::print::get(&val, "val").is_some_and(|v| v == "b" || v == "t");
                    a.pos_done = true;
                } else if depth == a.depth + 1 && name == b"title" && !a.title_done {
                    (a.title_at, a.title_done) = (Some(depth), true);
                } else if a.title_at.is_some() && name == b"p" {
                    a.lines.push(String::new());
                    a.in_p += 1;
                } else if a.title_at.is_some() && name == b"t" && a.in_p > 0 {
                    a.t_from = Some(after);
                }
            }
            stack.push(name);
        }
        if end {
            let depth = stack.len();
            let name = stack.pop();
            // mutants: equivalent — 対の無い終了タグは quick_xml が Err にする（allow_unmatched_ends が既定で偽）ので、End で stack が空になることはない
            if !start && name.is_none() {
                return (None, None);
            }
            let closed_at = if start { after } else { before };
            if let Some(a) = ax.as_mut() {
                if let Some(from) = a.t_from.take_if(|_| name.as_deref() == Some(b"t")) {
                    let raw = s.get(from..closed_at.max(from)).unwrap_or("");
                    let t = quick_xml::escape::unescape(raw).unwrap_or(raw.into());
                    if let Some(l) = a.lines.last_mut() {
                        l.push_str(&t);
                    }
                }
                if a.title_at.is_some() && name.as_deref() == Some(b"p") {
                    a.in_p = a.in_p.saturating_sub(1);
                }
                if a.title_at == Some(depth) {
                    a.title_at = None;
                }
                if a.depth == depth
                    && let Some(a) = ax.take()
                {
                    let slot = if a.horizontal { &mut out.0 } else { &mut out.1 };
                    let t = a.lines.join("\n");
                    if slot.is_none() && !t.is_empty() {
                        *slot = Some(t);
                    }
                }
            }
            if plot == Some(depth) {
                plot = None;
            }
        }
        buf.clear();
    }
    if stack.is_empty() { out } else { (None, None) }
}

/// 値の軸（plotArea の直下の `valAx`）のどれかに目盛り線があるか。`axis_titles` と同じく流し読みする。
pub(crate) fn value_gridlines(xml: &[u8]) -> bool {
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut stack: Vec<Vec<u8>> = Vec::new();
    while let Ok(ev) = r.read_event_into(&mut buf) {
        let (e, open) = match &ev {
            Event::Start(e) => (e, true),
            Event::Empty(e) => (e, false),
            Event::End(_) => {
                stack.pop();
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        let name = e.local_name().as_ref().to_vec();
        if name == b"majorGridlines"
            && matches!(stack.as_slice(), [.., p, a] if p == b"plotArea" && a == b"valAx")
        {
            return true;
        }
        if open {
            stack.push(name);
        }
        buf.clear();
    }
    false
}

/// 書き換え（範囲 → 新しい中身。空の範囲は差し込み）を後ろから当てる。同じ位置の差し込みは足した順。
pub(crate) fn splice(xml: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.reverse();
    edits.sort_by_key(|a| std::cmp::Reverse(a.0.start));
    let mut out = xml.to_string();
    for (r, s) in edits {
        if out.is_char_boundary(r.start) && out.is_char_boundary(r.end) && r.start <= r.end {
            out.replace_range(r, &s);
        }
    }
    out
}

// ===== 保存の入口 =====

pub(crate) const CT_PART: &str = "/[Content_Types].xml";
const CT_CHART: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
const CT_DRAWING: &str = "application/vnd.openxmlformats-officedocument.drawing+xml";
pub(crate) const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
pub(crate) const XML_DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

/// 変えたグラフの drawing・chart の部品を `changes` に、消したグラフの部品を `removed` に足す。
/// 足したグラフは chart の部品・drawing のアンカー・関係・内容の種類を足す（drawing が無いシートには
/// drawing も足す）。消したグラフはアンカーと関係を外す（空になった drawing は残す）。
///
/// `map` は今のシートの番号 → 部品と開いた時の番号。開いた時の控えはその番号で引く（並べ替えの後に
/// 別のシートのグラフと比べないように）。消したシートのグラフは部品ごと消える（sheet_save）ので触らない。
pub(crate) fn chart_changes(
    pkg: &Package,
    wb: &Workbook,
    changes: &mut PartChanges,
    removed: &mut Vec<String>,
    map: &crate::sheet_save::SheetMap,
    relayout: &HashSet<u32>,
) -> Result<(), SaveError> {
    let open = wb.charts_open();
    let empty = Vec::new();
    // 足した画像（中身 → 部品名）と、外した関係が指していた画像
    let mut media: Vec<(Arc<[u8]>, String)> = Vec::new();
    let mut dropped: Vec<String> = Vec::new();
    for s in 0..wb.charts.len() {
        let now = wb.charts.get(s).unwrap_or(&empty);
        // 写した複製は、写した部品の中身と比べる
        let copy = map.copies.iter().find(|c| c.sheet == s);
        let copied = copy.map(|c| c.translate(wb.sheet_charts_open(c.sheet_id)));
        let was = copied.as_ref().unwrap_or_else(|| {
            let k = map.orig.get(s).copied().flatten();
            k.and_then(|k| open.get(k)).unwrap_or(&empty)
        });
        let translated = copy.map(|c| c.translate(now));
        let now = translated.as_ref().unwrap_or(now);
        let live = wb.charts(s as u32);
        // 開いた時の (drawing, 番号) で組む（作成・削除で並びの位置はずれる）
        // (drawing, 番号, 行き先, 動かしたか)
        let mut moves: Vec<(String, usize, ChartAnchor, bool)> = Vec::new();
        let mut gone: Vec<(String, usize)> = Vec::new();
        for (c, l) in now.iter().zip(&live) {
            let Some(origin) = &c.origin else { continue };
            let Some(o) = was.iter().find(|o| o.origin.as_ref() == Some(origin)) else {
                continue;
            };
            let moved = c.chart.anchor != o.chart.anchor;
            let restretch = c.chart.content.is_picture() && relayout.contains(&(s as u32));
            if moved || restretch {
                moves.push((origin.0.clone(), origin.1, c.chart.anchor, moved));
            }
            if let (Some(now), Some(was), ChartContent::Chart(chart)) =
                (&c.spec, &o.spec, &l.content)
                && now != was
            {
                let xml = load(pkg, changes, &c.chart.part)?
                    .ok_or(SaveError::Broken("グラフの部品を読めない"))?;
                let xml = patch_chart(&xml, was, now, chart, c)?;
                changes.insert(c.chart.part.clone(), xml.into_bytes());
            }
        }
        for o in was {
            let Some(origin) = &o.origin else { continue };
            if now.iter().any(|c| c.origin.as_ref() == Some(origin)) {
                continue;
            }
            gone.push(origin.clone());
            // 画像の部品はほかからも指せるので、最後に関係を見て消す
            if o.chart.content.is_picture() {
                continue;
            }
            // 壊れたグラフは部品名が空。無い部品を消すと入口が断るので、あるものだけ
            for p in [o.chart.part.clone(), rels_name(&o.chart.part)] {
                if !o.chart.part.is_empty() && pkg.contains(&p) && !removed.contains(&p) {
                    removed.push(p);
                }
            }
        }
        let mut drawings: Vec<&String> = moves.iter().map(|m| &m.0).collect();
        drawings.extend(gone.iter().map(|g| &g.0));
        drawings.sort();
        drawings.dedup();
        for d in drawings {
            let mut xml = load(pkg, changes, d)?.ok_or(SaveError::Broken("drawing を読めない"))?;
            // 先に動かす（開いた時の番号のまま数えられるように）、次に消す
            for (_, nth, to, moved) in moves.iter().filter(|m| &m.0 == d) {
                xml = move_anchor(&xml, *nth, to, *moved)?;
            }
            let nths: Vec<usize> = gone.iter().filter(|g| &g.0 == d).map(|g| g.1).collect();
            if !nths.is_empty() {
                let (out, ids) = drop_anchors(&xml, &nths)?;
                xml = out;
                let rp = rels_name(d);
                if let Some(mut rels) = load(pkg, changes, &rp)? {
                    for id in ids {
                        dropped.extend(image_target(&rels, d, &id));
                        rels = drop_rel(&rels, &id)?;
                    }
                    changes.insert(rp, rels.into_bytes());
                }
            }
            changes.insert(d.clone(), xml.into_bytes());
        }
        let added: Vec<(&StoredChart, &SheetChart)> = now
            .iter()
            .zip(&live)
            .filter(|(c, _)| c.origin.is_none())
            .collect();
        if !added.is_empty() {
            let sheet = map
                .parts
                .get(s)
                .ok_or(SaveError::Broken("グラフのシートが無い"))?;
            let drawing = copy.and_then(|c| c.drawing()).cloned();
            add_charts(pkg, changes, sheet, drawing, &added, &mut media)?;
        }
    }
    sweep_media(pkg, changes, removed, dropped)
}

/// 関係 `id` が指す画像の部品（画像でない関係は `None`）。
fn image_target(rels: &str, from: &str, id: &str) -> Option<String> {
    let els = elements(rels.as_bytes())?;
    let e = els.iter().find(|e| e.attr("Id") == Some(id))?;
    let ty = e.attr("Type")?;
    if !(ty.ends_with("/image") || ty.ends_with("/hdphoto"))
        || e.attr("TargetMode") == Some("External")
    {
        return None;
    }
    resolve_target(from, e.attr("Target")?).ok()
}

/// どの関係からも指されなくなった画像を消す。複製で共有している画像は、消したシートの側で
/// 消すと決まっていても残す。
fn sweep_media(
    pkg: &Package,
    changes: &PartChanges,
    removed: &mut Vec<String>,
    dropped: Vec<String>,
) -> Result<(), SaveError> {
    let media = |p: &str| p.to_ascii_lowercase().starts_with("/xl/media/");
    if dropped.is_empty() && !removed.iter().any(|p| media(p)) {
        return Ok(());
    }
    let gone: HashSet<String> = removed.iter().map(|p| p.to_ascii_lowercase()).collect();
    let rels: BTreeSet<&str> = pkg
        .part_names()
        .chain(changes.keys().map(String::as_str))
        .filter(|p| p.ends_with(".rels") && !gone.contains(&p.to_ascii_lowercase()))
        .collect();
    let mut used = HashSet::new();
    for rp in rels {
        let Some((dir, file)) = rp.rsplit_once("/_rels/") else {
            continue;
        };
        let from = format!("{dir}/{}", file.trim_end_matches(".rels"));
        let Some(xml) = load(pkg, changes, rp)? else {
            continue;
        };
        let els = elements(xml.as_bytes()).ok_or(SaveError::Broken("関係の部品を読めない"))?;
        for e in &els {
            if e.attr("TargetMode") != Some("External")
                && let Some(t) = e.attr("Target")
                && let Ok(t) = resolve_target(&from, t)
            {
                used.insert(t.to_ascii_lowercase());
            }
        }
    }
    removed.retain(|p| !media(p) || !used.contains(&p.to_ascii_lowercase()));
    for p in dropped {
        if media(&p)
            && pkg.contains(&p)
            && !used.contains(&p.to_ascii_lowercase())
            && !removed.iter().any(|r| r.eq_ignore_ascii_case(&p))
        {
            removed.push(p);
        }
    }
    Ok(())
}

fn read(pkg: &Package, part: &str) -> Result<String, SaveError> {
    let b = pkg
        .read_xml_part(part)
        .map_err(|_| SaveError::Broken("グラフの部品を読めない"))?;
    String::from_utf8(b).map_err(|_| SaveError::Broken("UTF-8 ではない"))
}

/// 今回書き直した中身があればそれ（セルの変更を消さないため）、無ければパッケージの部品。
pub(crate) fn load(
    pkg: &Package,
    changes: &PartChanges,
    part: &str,
) -> Result<Option<String>, SaveError> {
    if let Some(b) = changes.get(part) {
        return String::from_utf8(b.clone())
            .map(Some)
            .map_err(|_| SaveError::Broken("UTF-8 ではない"));
    }
    if !pkg.contains(part) {
        return Ok(None);
    }
    read(pkg, part).map(Some)
}

/// 部品の関係の部品名（`/xl/a/b.xml` → `/xl/a/_rels/b.xml.rels`）。
pub(crate) fn rels_name(part: &str) -> String {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    format!("{dir}/_rels/{file}.rels")
}

/// パッケージにも `taken` にも無い `{head}{n}.xml`（n は 1 から）。
pub(crate) fn free_name(pkg: &Package, taken: &PartChanges, head: &str) -> String {
    (1u32..)
        .map(|n| format!("{head}{n}.xml"))
        .find(|name| !pkg.contains(name) && !taken.contains_key(name))
        .unwrap_or_default()
}

/// `rels` に重ならない `rId{n}` の関係を足す（External の関係の Id とも重ねない）。
pub(crate) fn add_rel(rels: &str, ty: &str, target: &str) -> Result<(String, String), SaveError> {
    let els = elements(rels.as_bytes()).ok_or(SaveError::Broken("関係の部品を読めない"))?;
    let root = els.first().ok_or(SaveError::Broken("関係の部品が空"))?;
    let ids: Vec<&str> = els.iter().filter_map(|e| e.attr("Id")).collect();
    let id = (1u32..)
        .map(|n| format!("rId{n}"))
        .find(|i| !ids.contains(&i.as_str()))
        .unwrap_or_default();
    let p = root.prefix();
    let el = format!("<{p}Relationship Id=\"{id}\" Type=\"{REL}/{ty}\" Target=\"{target}\"/>");
    Ok((insert_end(rels, root, &el), id))
}

pub(crate) fn drop_rel(rels: &str, id: &str) -> Result<String, SaveError> {
    let els = elements(rels.as_bytes()).ok_or(SaveError::Broken("関係の部品を読めない"))?;
    let edits = els
        .iter()
        .filter(|e| e.name() == "Relationship" && e.attr("Id") == Some(id))
        .map(|e| (e.span.clone(), String::new()))
        .collect();
    Ok(splice(rels, edits))
}

/// 根の要素の終わりの前に差し込む（空要素 `<a/>` は開いて閉じる形にする）。
fn insert_end(xml: &str, root: &El, s: &str) -> String {
    let tag = xml.get(root.span.clone()).unwrap_or("");
    if root.inner.is_empty() && tag.ends_with("/>") {
        let open = tag.get(..tag.len() - 2).unwrap_or("").trim_end();
        return splice(
            xml,
            vec![(root.span.clone(), format!("{open}>{s}</{}>", root.qname))],
        );
    }
    splice(xml, vec![(root.inner.end..root.inner.end, s.to_string())])
}

/// 内容の種類の `Override` を足す。
pub(crate) fn add_override(
    pkg: &Package,
    changes: &mut PartChanges,
    part: &str,
    ty: &str,
) -> Result<(), SaveError> {
    let broken = SaveError::Broken("[Content_Types].xml を読めない");
    let ct = load(pkg, changes, CT_PART)?.ok_or(SaveError::Broken("[Content_Types].xml が無い"))?;
    let els = elements(ct.as_bytes()).ok_or(broken)?;
    let root = els
        .first()
        .ok_or(SaveError::Broken("[Content_Types].xml が空"))?;
    let p = root.prefix();
    let el = format!("<{p}Override PartName=\"{part}\" ContentType=\"{ty}\"/>");
    changes.insert(CT_PART.to_string(), insert_end(&ct, root, &el).into_bytes());
    Ok(())
}

/// シート `sheet` に新しいグラフを足す（drawing が無ければ drawing も作る）。
fn add_charts(
    pkg: &Package,
    changes: &mut PartChanges,
    sheet: &str,
    copied: Option<String>,
    added: &[(&StoredChart, &SheetChart)],
    media: &mut Vec<(Arc<[u8]>, String)>,
) -> Result<(), SaveError> {
    // 1シートに drawing は1つまで。画像だけの drawing もあるので、シートの関係から探す
    let existing = copied.or_else(|| {
        crate::chart::rels(pkg, sheet)
            .into_iter()
            .find(|(_, _, ty)| ty.ends_with("/drawing"))
            .map(|(_, t, _)| t)
    });
    let drawing = match existing {
        Some(d) => d,
        None => {
            let d = free_name(pkg, changes, "/xl/drawings/drawing");
            let xml = format!(
                "{XML_DECL}<xdr:wsDr xmlns:xdr=\"{NS_XDR}\" xmlns:a=\"{NS_A}\"></xdr:wsDr>"
            );
            changes.insert(d.clone(), xml.into_bytes());
            add_override(pkg, changes, &d, CT_DRAWING)?;
            let file = d.rsplit('/').next().unwrap_or("");
            let id = link(
                pkg,
                changes,
                sheet,
                "drawing",
                &format!("../drawings/{file}"),
            )?;
            let sx = load(pkg, changes, sheet)?.ok_or(SaveError::Broken("シートを読めない"))?;
            changes.insert(sheet.to_string(), add_drawing_tag(&sx, &id)?.into_bytes());
            d
        }
    };
    let mut xml = load(pkg, changes, &drawing)?.ok_or(SaveError::Broken("drawing を読めない"))?;
    for (c, l) in added {
        if let ChartContent::Picture(pic) = &l.content {
            let Some(ext) = pic.format else {
                continue;
            };
            let part = match media.iter().find(|m| m.0 == pic.data) {
                Some(m) => m.1.clone(),
                None => {
                    let part = (1u32..)
                        .map(|n| format!("/xl/media/image{n}.{ext}"))
                        .find(|p| !pkg.contains(p) && !changes.contains_key(p))
                        .unwrap_or_default();
                    changes.insert(part.clone(), pic.data.to_vec());
                    add_default(pkg, changes, ext)?;
                    media.push((pic.data.clone(), part.clone()));
                    part
                }
            };
            let file = part.rsplit('/').next().unwrap_or("");
            let target = format!("../media/{file}");
            let id = link(pkg, changes, &drawing, "image", &target)?;
            let anchor = &c.chart.anchor;
            xml = add_anchor(&xml, anchor, |p, n| picture_xml(p, n, anchor, &id))?;
            continue;
        }
        let (Some(spec), ChartContent::Chart(chart)) = (&c.spec, &l.content) else {
            continue;
        };
        let part = free_name(pkg, changes, "/xl/charts/chart");
        changes.insert(
            part.clone(),
            new_chart_xml(spec, chart, &c.refs).into_bytes(),
        );
        add_override(pkg, changes, &part, CT_CHART)?;
        let file = part.rsplit('/').next().unwrap_or("");
        let id = link(
            pkg,
            changes,
            &drawing,
            "chart",
            &format!("../charts/{file}"),
        )?;
        xml = add_anchor(&xml, &c.chart.anchor, |p, n| frame_xml(p, n, &id))?;
    }
    changes.insert(drawing, xml.into_bytes());
    Ok(())
}

/// `from` の関係の部品に関係を足し（無ければ作り）、その Id を返す。
pub(crate) fn link(
    pkg: &Package,
    changes: &mut PartChanges,
    from: &str,
    ty: &str,
    target: &str,
) -> Result<String, SaveError> {
    let rp = rels_name(from);
    let rels = load(pkg, changes, &rp)?.unwrap_or_else(|| {
        format!(
            "{XML_DECL}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>"
        )
    });
    let (rels, id) = add_rel(&rels, ty, target)?;
    changes.insert(rp, rels.into_bytes());
    Ok(id)
}

/// シートに `<drawing r:id>` を足す（CT_Worksheet の順で legacyDrawing などの前）。
fn add_drawing_tag(xml: &str, id: &str) -> Result<String, SaveError> {
    const AFTER: [&str; 9] = [
        "legacyDrawing",
        "legacyDrawingHF",
        "drawingHF",
        "picture",
        "oleObjects",
        "controls",
        "webPublishItems",
        "tableParts",
        "extLst",
    ];
    let els = elements(xml.as_bytes()).ok_or(SaveError::Broken("シートを読めない"))?;
    let root = els.first().ok_or(SaveError::Broken("シートが空"))?;
    let p = root.prefix();
    let el = format!("<{p}drawing xmlns:r=\"{REL}\" r:id=\"{id}\"/>");
    Ok(
        match children(&els, root).find(|e| AFTER.contains(&e.name())) {
            Some(e) => splice(xml, vec![(e.span.start..e.span.start, el)]),
            None => insert_end(xml, root, &el),
        },
    )
}

/// 内容の種類の `Default` を足す（その拡張子が無ければ）。
fn add_default(pkg: &Package, changes: &mut PartChanges, ext: &str) -> Result<(), SaveError> {
    let ct = load(pkg, changes, CT_PART)?.ok_or(SaveError::Broken("[Content_Types].xml が無い"))?;
    let els = elements(ct.as_bytes()).ok_or(SaveError::Broken("[Content_Types].xml を読めない"))?;
    let root = els
        .first()
        .ok_or(SaveError::Broken("[Content_Types].xml が空"))?;
    let has = els.iter().any(|e| {
        e.name() == "Default"
            && e.attr("Extension")
                .is_some_and(|x| x.eq_ignore_ascii_case(ext))
    });
    if !has {
        let p = root.prefix();
        let el = format!("<{p}Default Extension=\"{ext}\" ContentType=\"image/{ext}\"/>");
        changes.insert(CT_PART.to_string(), insert_end(&ct, root, &el).into_bytes());
    }
    Ok(())
}

/// drawing の終わりにアンカーを足す。`object` は中身の要素（接頭辞, `cNvPr` の id）。id は
/// drawing の中の最大 +1。
fn add_anchor(
    xml: &str,
    anchor: &ChartAnchor,
    object: impl FnOnce(&str, u32) -> String,
) -> Result<String, SaveError> {
    let els = elements(xml.as_bytes()).ok_or(SaveError::Broken("drawing を読めない"))?;
    let root = els.first().ok_or(SaveError::Broken("drawing が空"))?;
    let id = els
        .iter()
        .filter(|e| e.name() == "cNvPr")
        .filter_map(|e| e.attr("id")?.parse::<u32>().ok())
        .max()
        .unwrap_or(1)
        .saturating_add(1);
    let p = root.prefix();
    let (tag, place) = place_xml(p, anchor);
    let object = object(p, id);
    let el = format!("<{p}{tag}>{place}{object}<{p}clientData/></{p}{tag}>");
    Ok(insert_end(xml, root, &el))
}

/// アンカーの要素の名前と、位置の子要素。
fn place_xml(p: &str, anchor: &ChartAnchor) -> (&'static str, String) {
    match anchor {
        ChartAnchor::TwoCell { from, to } => (
            "twoCellAnchor",
            format!("{}{}", cell_xml(p, "from", from), cell_xml(p, "to", to)),
        ),
        ChartAnchor::OneCell { from, cx, cy } => (
            "oneCellAnchor",
            format!(
                "{}<{p}ext cx=\"{cx}\" cy=\"{cy}\"/>",
                cell_xml(p, "from", from)
            ),
        ),
        ChartAnchor::Absolute { x, y, cx, cy } => (
            "absoluteAnchor",
            format!("<{p}pos x=\"{x}\" y=\"{y}\"/><{p}ext cx=\"{cx}\" cy=\"{cy}\"/>"),
        ),
    }
}

fn frame_xml(p: &str, id: u32, rid: &str) -> String {
    format!(
        "<{p}graphicFrame macro=\"\"><{p}nvGraphicFramePr><{p}cNvPr id=\"{id}\" name=\"Chart {id}\"/><{p}cNvGraphicFramePr/></{p}nvGraphicFramePr><{p}xfrm><a:off xmlns:a=\"{NS_A}\" x=\"0\" y=\"0\"/><a:ext xmlns:a=\"{NS_A}\" cx=\"0\" cy=\"0\"/></{p}xfrm><a:graphic xmlns:a=\"{NS_A}\"><a:graphicData uri=\"{NS_C}\"><c:chart xmlns:c=\"{NS_C}\" xmlns:r=\"{REL}\" r:id=\"{rid}\"/></a:graphicData></a:graphic></{p}graphicFrame>"
    )
}

fn picture_xml(p: &str, id: u32, anchor: &ChartAnchor, rid: &str) -> String {
    let (cx, cy) = match anchor {
        ChartAnchor::OneCell { cx, cy, .. } | ChartAnchor::Absolute { cx, cy, .. } => (*cx, *cy),
        ChartAnchor::TwoCell { .. } => (0, 0),
    };
    format!(
        "<{p}pic xmlns:a=\"{NS_A}\" xmlns:r=\"{REL}\"><{p}nvPicPr><{p}cNvPr id=\"{id}\" name=\"Picture {id}\"/><{p}cNvPicPr><a:picLocks noChangeAspect=\"1\"/></{p}cNvPicPr></{p}nvPicPr><{p}blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></{p}blipFill><{p}spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></{p}spPr></{p}pic>"
    )
}

/// 新しいグラフの部品（D-057 の形。CT_Chart の順: title・autoTitleDeleted・plotArea・legend・…）。
fn new_chart_xml(spec: &ChartSpec, chart: &Chart, refs: &[SeriesRefs]) -> String {
    let p = "c:";
    let title = match &spec.title {
        Some(t) => format!("{}<c:autoTitleDeleted val=\"0\"/>", title_xml(p, t)),
        None => "<c:autoTitleDeleted val=\"1\"/>".to_string(),
    };
    let legend = if spec.legend {
        "<c:legend><c:legendPos val=\"r\"/><c:overlay val=\"0\"/></c:legend>"
    } else {
        ""
    };
    format!(
        "{XML_DECL}<c:chartSpace xmlns:c=\"{NS_C}\" xmlns:a=\"{NS_A}\" xmlns:r=\"{REL}\"><c:roundedCorners val=\"0\"/><c:chart>{title}<c:plotArea><c:layout/>{}{}</c:plotArea>{legend}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart></c:chartSpace>",
        group_xml(p, spec, chart, refs),
        axes_xml(p, spec)
    )
}

// ===== drawing のアンカー =====

/// drawing の中のグラフ・写真のアンカー（chart.rs の `anchors` と同じ数え方）。
fn chart_anchors(els: &[El]) -> Vec<&El> {
    // 外側にアンカーの無いアンカー（mc:AlternateContent で包んだものも数える。anchors と同じ）。
    // アンカーの中は飛ばし、Fallback の中のアンカーは数えない（1回の走査で済ませる）
    let named = |p: &str| matches!(p, "twoCellAnchor" | "oneCellAnchor" | "absoluteAnchor");
    let (mut out, mut i, mut fallback_end) = (Vec::new(), 0, 0);
    while let Some(e) = els.get(i) {
        if named(e.name()) {
            let object = chart_rid(els, e).is_some() || picture_rid(els, e).is_some();
            if i >= fallback_end && object {
                out.push(e);
            }
            i = e.end;
            continue;
        }
        if e.name() == "Fallback" && i >= fallback_end {
            fallback_end = e.end;
        }
        i += 1;
    }
    out
}

/// アンカーの中のグラフの r:id（Fallback の中は見ない。アンカー自身が Fallback の中に無いことは
/// chart_anchors が確かめる）。
fn chart_rid<'a>(els: &'a [El], a: &El) -> Option<&'a str> {
    // mutants: equivalent — `a.idx * 1` でもアンカー自身から見るだけで、アンカーの名前は chart・Fallback でない
    let mut i = a.idx + 1;
    while let Some(e) = els.get(i).filter(|_| i < a.end) {
        if e.name() == "Fallback" {
            i = e.end;
            continue;
        }
        if e.name() == "chart"
            && let Some(id) = e.attr("id")
        {
            return Some(id);
        }
        i += 1;
    }
    None
}

/// アンカー直下の `pic` の r:embed。
fn picture_rid<'a>(els: &'a [El], a: &El) -> Option<&'a str> {
    children(els, a)
        .filter(|e| e.name() == "pic")
        .flat_map(|pic| children(els, pic).filter(|e| e.name() == "blipFill"))
        .flat_map(|fill| children(els, fill).filter(|e| e.name() == "blip"))
        .find_map(|blip| blip.attr("embed"))
}

/// 関係を指す属性の値。
fn ref_ids(els: &[El]) -> impl Iterator<Item = &str> {
    els.iter().flat_map(|e| {
        ["embed", "link", "id"]
            .into_iter()
            .filter_map(|k| e.attr(k))
    })
}

/// 開いた時の番号 `nths` のアンカーを外す。包んだアンカーは外側の mc:AlternateContent ごと。
/// 戻り値は、外した中にしか無い関係の Id（ほかのアンカーが使う関係は残す）。
fn drop_anchors(xml: &str, nths: &[usize]) -> Result<(String, Vec<String>), SaveError> {
    let els = elements(xml.as_bytes()).ok_or(SaveError::Broken("drawing を読めない"))?;
    let list = chart_anchors(&els);
    let (mut edits, mut ids) = (Vec::new(), Vec::new());
    for &n in nths {
        let a = list
            .get(n)
            .ok_or(SaveError::Broken("グラフのアンカーが無い"))?;
        let outer = els
            .iter()
            .find(|e| e.name() == "AlternateContent" && e.contains(a))
            .unwrap_or(a);
        edits.push((outer.span.clone(), String::new()));
        ids.extend(ref_ids(outer.descendants(&els)).map(str::to_string));
    }
    let out = splice(xml, edits);
    let left = elements(out.as_bytes()).ok_or(SaveError::Broken("drawing を読めない"))?;
    let used: HashSet<&str> = ref_ids(&left).collect();
    ids.sort();
    ids.dedup();
    ids.retain(|i| !used.contains(i.as_str()));
    Ok((out, ids))
}

/// drawing の中の `nth` 番目のグラフのアンカー（chart.rs の `anchors` と同じ数え方）の位置を書き換える。
/// 置き方の種類が元の要素と違えば要素ごと書き直し、同じなら動かしたときだけ位置を書き換える。
fn move_anchor(xml: &str, nth: usize, to: &ChartAnchor, moved: bool) -> Result<String, SaveError> {
    let broken = SaveError::Broken("drawing を読めない");
    let els = elements(xml.as_bytes()).ok_or(broken)?;
    let anchor = *chart_anchors(&els)
        .get(nth)
        .ok_or(SaveError::Broken("グラフのアンカーが無い"))?;
    let (kind, place) = place_xml(anchor.prefix(), to);
    if anchor.name() != kind {
        let (_, mut attrs, _) = crate::layout_save::read_tag(xml, anchor.span.start)?;
        attrs.retain(|a| a.0 != "editAs");
        let qname = format!("{}{kind}", anchor.prefix());
        let mut new = crate::layout_save::tag(&qname, &attrs, false);
        new.push_str(&place);
        for e in children(&els, anchor) {
            if !matches!(e.name(), "from" | "to" | "pos" | "ext") {
                new.push_str(xml.get(e.span.clone()).unwrap_or(""));
            }
        }
        new.push_str(&format!("</{qname}>"));
        return Ok(splice(xml, vec![(anchor.span.clone(), new)]));
    }
    if !moved {
        return Ok(xml.to_string());
    }
    let mut edits = Vec::new();
    let mut put = |name: &str, f: &dyn Fn(&str) -> String| {
        if let Some(e) = child(&els, anchor, name) {
            edits.push((e.span.clone(), f(e.prefix())));
        }
    };
    match to {
        ChartAnchor::TwoCell { from, to } => {
            put("from", &|p| cell_xml(p, "from", from));
            put("to", &|p| cell_xml(p, "to", to));
        }
        ChartAnchor::OneCell { from, cx, cy } => {
            put("from", &|p| cell_xml(p, "from", from));
            put("ext", &|p| format!("<{p}ext cx=\"{cx}\" cy=\"{cy}\"/>"));
        }
        ChartAnchor::Absolute { x, y, cx, cy } => {
            put("pos", &|p| format!("<{p}pos x=\"{x}\" y=\"{y}\"/>"));
            put("ext", &|p| format!("<{p}ext cx=\"{cx}\" cy=\"{cy}\"/>"));
        }
    }
    Ok(splice(xml, edits))
}

fn cell_xml(p: &str, name: &str, c: &crate::CellAnchor) -> String {
    format!(
        "<{p}{name}><{p}col>{}</{p}col><{p}colOff>{}</{p}colOff><{p}row>{}</{p}row><{p}rowOff>{}</{p}rowOff></{p}{name}>",
        c.col - 1,
        c.col_off,
        c.row - 1,
        c.row_off
    )
}

// ===== c:chartSpace =====

/// 変えた所だけ書き換えたグラフの部品。`chart` は今のセルの値を重ねたもの（キャッシュに書く）。
fn patch_chart(
    xml: &str,
    was: &ChartSpec,
    now: &ChartSpec,
    chart: &Chart,
    c: &StoredChart,
) -> Result<String, SaveError> {
    let els = elements(xml.as_bytes()).ok_or(SaveError::Broken("グラフの XML を読めない"))?;
    let missing = SaveError::Broken("グラフの要素が無い");
    let root = els.first().ok_or(SaveError::Broken("グラフの要素が無い"))?;
    let ch = child(&els, root, "chart").ok_or(missing)?;
    let p = ch.prefix().to_string();
    let plot = child(&els, ch, "plotArea").ok_or(SaveError::Broken("plotArea が無い"))?;
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    if was.title != now.title {
        let title = child(&els, ch, "title");
        let auto = child(&els, ch, "autoTitleDeleted");
        let new_title = now
            .title
            .as_deref()
            .map(|t| title_xml(&p, t))
            .unwrap_or_default();
        let flag = u8::from(now.title.is_none());
        let new_auto = format!("<{p}autoTitleDeleted val=\"{flag}\"/>");
        match title {
            Some(t) => edits.push((t.span.clone(), new_title)),
            None => edits.push((ch.inner.start..ch.inner.start, new_title)),
        }
        match auto {
            Some(a) => edits.push((a.span.clone(), new_auto)),
            None => {
                let at = title.map_or(ch.inner.start, |t| t.span.end);
                edits.push((at..at, new_auto));
            }
        }
    }
    if was.legend != now.legend {
        match child(&els, ch, "legend") {
            // mutants: equivalent — was は同じ XML から読んだ控えで was.legend は c:legend の有無（show_legend）。was != now なので凡例がある ⇔ now.legend が偽
            Some(l) if !now.legend => edits.push((l.span.clone(), String::new())),
            // mutants: equivalent — 上と同じ理由で、凡例が無い ⇔ now.legend が真（偽にする変異はテストで殺す）
            None if now.legend => {
                let l = format!(
                    "<{p}legend><{p}legendPos val=\"r\"/><{p}overlay val=\"0\"/></{p}legend>"
                );
                edits.push((plot.span.end..plot.span.end, l));
            }
            _ => {}
        }
    }
    let group = children(&els, plot)
        .find(|e| e.name().ends_with("Chart"))
        .ok_or(SaveError::Broken("グラフの種類の要素が無い"))?;
    if was.kind != now.kind || was.data != now.data {
        // 種類・データ範囲を変えた: グラフの要素と軸を作り直す
        let body = format!(
            "{}{}",
            group_xml(&p, now, chart, &c.refs),
            axes_xml(&p, now)
        );
        edits.push((group.span.clone(), body));
        for ax in axes(&els, plot) {
            edits.push((ax.span.clone(), String::new()));
        }
        return Ok(splice(xml, edits));
    }
    let sers: Vec<&El> = children(&els, group)
        .filter(|e| e.name() == "ser")
        .collect();
    for (i, ser) in sers.iter().enumerate() {
        let (a, b) = (
            was.colors.get(i).copied().flatten(),
            now.colors.get(i).copied().flatten(),
        );
        if a == b {
            continue;
        }
        let new = b.map(|col| sp_pr(&p, &now.kind, col)).unwrap_or_default();
        match child(&els, ser, "spPr") {
            Some(sp) => edits.push((sp.span.clone(), new)),
            None => {
                let after = ["tx", "order", "idx"]
                    .iter()
                    .find_map(|n| child(&els, ser, n))
                    .map_or(ser.inner.start, |e| e.span.end);
                edits.push((after..after, new));
            }
        }
    }
    let scatter = now.kind == ChartKind::Scatter;
    for ax in axes(&els, plot) {
        let h = horizontal(&els, ax);
        // 目盛り線はタイトルより先に足す（同じ位置の差し込みは足した順。CT_ValAx の並び）
        if was.gridlines != now.gridlines && ax.name() == "valAx" {
            match child(&els, ax, "majorGridlines") {
                Some(g) if !now.gridlines => edits.push((g.span.clone(), String::new())),
                // 散布図は両方の軸が valAx なので、足すのは縦の軸だけ
                None if now.gridlines && !(scatter && h) => {
                    let at = child(&els, ax, "axPos").map_or(ax.inner.start, |e| e.span.end);
                    edits.push((at..at, format!("<{p}majorGridlines/>")));
                }
                _ => {}
            }
        }
        let (a, b) = if h {
            (&was.x_title, &now.x_title)
        } else {
            (&was.y_title, &now.y_title)
        };
        if a == b {
            continue;
        }
        let new = b.as_deref().map(|t| title_xml(&p, t)).unwrap_or_default();
        match child(&els, ax, "title") {
            Some(t) => edits.push((t.span.clone(), new)),
            None => {
                let after = ["minorGridlines", "majorGridlines", "axPos"]
                    .iter()
                    .find_map(|n| child(&els, ax, n))
                    .map_or(ax.inner.start, |e| e.span.end);
                edits.push((after..after, new));
            }
        }
    }
    Ok(splice(xml, edits))
}

fn title_xml(p: &str, text: &str) -> String {
    let paras: String = text
        .split('\n')
        .map(|l| format!("<a:p><a:r><a:t>{}</a:t></a:r></a:p>", esc(l)))
        .collect();
    format!(
        "<{p}title><{p}tx><{p}rich xmlns:a=\"{NS_A}\"><a:bodyPr/>{paras}</{p}rich></{p}tx><{p}overlay val=\"0\"/></{p}title>"
    )
}

fn hex(c: Color) -> String {
    format!(
        "<a:solidFill><a:srgbClr val=\"{:02X}{:02X}{:02X}\"/></a:solidFill>",
        c.r, c.g, c.b
    )
}

/// 系列の `spPr`（色）。折れ線は線にも、散布図は点だけ（線なし）。
fn sp_pr(p: &str, kind: &ChartKind, c: Color) -> String {
    let fill = hex(c);
    let ln = match kind {
        ChartKind::Line => format!("<a:ln w=\"28575\" cap=\"rnd\">{fill}<a:round/></a:ln>"),
        ChartKind::Scatter => "<a:ln w=\"19050\"><a:noFill/></a:ln>".to_string(),
        _ => String::new(),
    };
    format!("<{p}spPr xmlns:a=\"{NS_A}\">{fill}{ln}</{p}spPr>")
}

fn num_cache(p: &str, tag: &str, values: &[Option<f64>]) -> String {
    let pts: String = values
        .iter()
        .enumerate()
        .filter_map(|(i, v)| v.map(|v| format!("<{p}pt idx=\"{i}\"><{p}v>{v}</{p}v></{p}pt>")))
        .collect();
    format!(
        "<{p}{tag}><{p}formatCode>General</{p}formatCode><{p}ptCount val=\"{}\"/>{pts}</{p}{tag}>",
        values.len()
    )
}

fn str_cache(p: &str, tag: &str, items: &[String]) -> String {
    let pts: String = items
        .iter()
        .enumerate()
        .map(|(i, v)| format!("<{p}pt idx=\"{i}\"><{p}v>{}</{p}v></{p}pt>", esc(v)))
        .collect();
    format!(
        "<{p}{tag}><{p}ptCount val=\"{}\"/>{pts}</{p}{tag}>",
        items.len()
    )
}

/// 参照があれば `c:numRef`（今の値のキャッシュつき）、無ければ `c:numLit`。
fn num_data(p: &str, f: Option<&str>, values: &[Option<f64>]) -> String {
    match f {
        Some(f) => format!(
            "<{p}numRef><{p}f>{}</{p}f>{}</{p}numRef>",
            esc(f),
            num_cache(p, "numCache", values)
        ),
        None => num_cache(p, "numLit", values),
    }
}

fn str_data(p: &str, f: Option<&str>, items: &[String]) -> String {
    match f {
        Some(f) => format!(
            "<{p}strRef><{p}f>{}</{p}f>{}</{p}strRef>",
            esc(f),
            str_cache(p, "strCache", items)
        ),
        None => str_cache(p, "strLit", items),
    }
}

fn ser_xml(p: &str, spec: &ChartSpec, i: usize, r: &SeriesRefs, chart: &Chart) -> String {
    let s = chart.series.get(i).cloned().unwrap_or_default();
    let tx = match (&r.name, s.name.is_empty()) {
        (Some(f), _) => format!(
            "<{p}tx>{}</{p}tx>",
            str_data(p, Some(f), std::slice::from_ref(&s.name))
        ),
        (None, false) => format!("<{p}tx><{p}v>{}</{p}v></{p}tx>", esc(&s.name)),
        (None, true) => String::new(),
    };
    let color = spec.colors.get(i).copied().flatten();
    let kind = &spec.kind;
    let sp = match (color, kind) {
        (Some(c), _) => sp_pr(p, kind, c),
        (None, ChartKind::Scatter) => {
            format!("<{p}spPr xmlns:a=\"{NS_A}\"><a:ln w=\"19050\"><a:noFill/></a:ln></{p}spPr>")
        }
        (None, _) => String::new(),
    };
    let head = format!("<{p}ser><{p}idx val=\"{i}\"/><{p}order val=\"{i}\"/>{tx}{sp}");
    let cat = || -> String {
        if r.cat.is_none() && chart.categories.is_empty() {
            return String::new();
        }
        format!(
            "<{p}cat>{}</{p}cat>",
            str_data(p, r.cat.as_deref(), &chart.categories)
        )
    };
    let val = |tag: &str| {
        format!(
            "<{p}{tag}>{}</{p}{tag}>",
            num_data(p, r.val.as_deref(), &s.values)
        )
    };
    match kind {
        ChartKind::Bar | ChartKind::BarHorizontal | ChartKind::BarStacked => format!(
            "{head}<{p}invertIfNegative val=\"0\"/>{}{}</{p}ser>",
            cat(),
            val("val")
        ),
        ChartKind::Line => format!(
            "{head}<{p}marker><{p}symbol val=\"none\"/></{p}marker>{}{}<{p}smooth val=\"0\"/></{p}ser>",
            cat(),
            val("val")
        ),
        ChartKind::Scatter => {
            let marker_fill = color
                .map(|c| format!("<{p}spPr xmlns:a=\"{NS_A}\">{}</{p}spPr>", hex(c)))
                .unwrap_or_default();
            let numeric = s.x_values.iter().any(Option::is_some);
            let x = match (&r.x, numeric) {
                (f, true) => num_data(p, f.as_deref(), &s.x_values),
                (Some(f), false) => str_data(p, Some(f), &chart.categories),
                (None, false) => String::new(),
            };
            let x = if x.is_empty() {
                x
            } else {
                format!("<{p}xVal>{x}</{p}xVal>")
            };
            format!(
                "{head}<{p}marker><{p}symbol val=\"circle\"/><{p}size val=\"5\"/>{marker_fill}</{p}marker>{x}{}<{p}smooth val=\"0\"/></{p}ser>",
                val("yVal")
            )
        }
        // 面・円（要素の並びは同じ）
        _ => format!("{head}{}{}</{p}ser>", cat(), val("val")),
    }
}

/// `c:plotArea` の中のグラフの要素（ECMA-376 の子要素の順）。
fn group_xml(p: &str, spec: &ChartSpec, chart: &Chart, refs: &[SeriesRefs]) -> String {
    let sers: String = refs
        .iter()
        .enumerate()
        .map(|(i, r)| ser_xml(p, spec, i, r, chart))
        .collect();
    let ax = format!("<{p}axId val=\"{AX1}\"/><{p}axId val=\"{AX2}\"/>");
    let vary = |v: u8| format!("<{p}varyColors val=\"{v}\"/>");
    match spec.kind {
        ChartKind::Bar | ChartKind::BarHorizontal | ChartKind::BarStacked => {
            let dir = if spec.kind == ChartKind::BarHorizontal {
                "bar"
            } else {
                "col"
            };
            let stacked = spec.kind == ChartKind::BarStacked;
            let (grouping, overlap) = if stacked {
                ("stacked", format!("<{p}overlap val=\"100\"/>"))
            } else {
                ("clustered", String::new())
            };
            format!(
                "<{p}barChart><{p}barDir val=\"{dir}\"/><{p}grouping val=\"{grouping}\"/>{}{sers}<{p}gapWidth val=\"150\"/>{overlap}{ax}</{p}barChart>",
                vary(0)
            )
        }
        ChartKind::Line => format!(
            "<{p}lineChart><{p}grouping val=\"standard\"/>{}{sers}<{p}marker val=\"1\"/>{ax}</{p}lineChart>",
            vary(0)
        ),
        ChartKind::Area => format!(
            "<{p}areaChart><{p}grouping val=\"standard\"/>{}{sers}{ax}</{p}areaChart>",
            vary(0)
        ),
        ChartKind::Pie => format!(
            "<{p}pieChart>{}{sers}<{p}firstSliceAng val=\"0\"/></{p}pieChart>",
            vary(1)
        ),
        ChartKind::Scatter => format!(
            "<{p}scatterChart><{p}scatterStyle val=\"lineMarker\"/>{}{sers}{ax}</{p}scatterChart>",
            vary(0)
        ),
        // normalize で断っているので来ない
        ChartKind::Unsupported(_) => String::new(),
    }
}

/// 軸（円は無し）。横棒は分類の軸が左、値の軸が下。散布図は両方とも値の軸。
fn axes_xml(p: &str, spec: &ChartSpec) -> String {
    let title = |t: &Option<String>| t.as_deref().map(|t| title_xml(p, t)).unwrap_or_default();
    let (xt, yt) = (title(&spec.x_title), title(&spec.y_title));
    let lines = spec.gridlines;
    let head = |id: u32, pos: &str| {
        format!(
            "<{p}axId val=\"{id}\"/><{p}scaling><{p}orientation val=\"minMax\"/></{p}scaling><{p}delete val=\"0\"/><{p}axPos val=\"{pos}\"/>"
        )
    };
    let ticks = |cross: u32| {
        format!(
            "<{p}numFmt formatCode=\"General\" sourceLinked=\"1\"/><{p}majorTickMark val=\"out\"/><{p}minorTickMark val=\"none\"/><{p}tickLblPos val=\"nextTo\"/><{p}crossAx val=\"{cross}\"/><{p}crosses val=\"autoZero\"/>"
        )
    };
    let cat = |id, pos: &str, cross, t: &str| {
        format!(
            "<{p}catAx>{}{t}{}<{p}auto val=\"1\"/><{p}lblAlgn val=\"ctr\"/><{p}lblOffset val=\"100\"/><{p}noMultiLvlLbl val=\"0\"/></{p}catAx>",
            head(id, pos),
            ticks(cross)
        )
    };
    let val = |id, pos: &str, cross, t: &str, grid: bool, between: &str| {
        let g = if grid {
            format!("<{p}majorGridlines/>")
        } else {
            String::new()
        };
        format!(
            "<{p}valAx>{}{g}{t}{}<{p}crossBetween val=\"{between}\"/></{p}valAx>",
            head(id, pos),
            ticks(cross)
        )
    };
    match spec.kind {
        ChartKind::Pie | ChartKind::Unsupported(_) => String::new(),
        ChartKind::Scatter => format!(
            "{}{}",
            val(AX1, "b", AX2, &xt, false, "midCat"),
            val(AX2, "l", AX1, &yt, lines, "midCat")
        ),
        ChartKind::BarHorizontal => format!(
            "{}{}",
            cat(AX1, "l", AX2, &yt),
            val(AX2, "b", AX1, &xt, lines, "between")
        ),
        _ => format!(
            "{}{}",
            cat(AX1, "b", AX2, &xt),
            val(AX2, "l", AX1, &yt, lines, "between")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_edit_elements_spans() {
        let x = r#"<a:r x="1"><a:b/><a:c>t</a:c></a:r>"#;
        let els = elements(x.as_bytes()).unwrap();
        let got: Vec<_> = els
            .iter()
            .map(|e| (e.qname.as_str(), &x[e.span.clone()], &x[e.inner.clone()]))
            .collect();
        assert_eq!(
            got,
            vec![
                ("a:r", x, r#"<a:b/><a:c>t</a:c>"#),
                ("a:b", "<a:b/>", ""),
                ("a:c", "<a:c>t</a:c>", "t"),
            ]
        );
        assert!(elements(b"<a><b></a>").is_none());
        assert!(elements(b"<a><b>").is_none());
    }

    #[test]
    fn chart_edit_elements_tree_by_index() {
        let x = r#"<r><a><b/><c><d/></c></a><e/></r>"#;
        let els = elements(x.as_bytes()).unwrap();
        // (名前, 添字, 親, 深さ, 部分木の終わり)
        let got: Vec<_> = els
            .iter()
            .map(|e| (e.name(), e.idx, e.parent, e.depth, e.end))
            .collect();
        assert_eq!(
            got,
            vec![
                ("r", 0, None, 1, 6),
                ("a", 1, Some(0), 2, 5),
                ("b", 2, Some(1), 3, 3),
                ("c", 3, Some(1), 3, 5),
                ("d", 4, Some(3), 4, 5),
                ("e", 5, Some(0), 2, 6),
            ]
        );
        fn names(v: Vec<&El>) -> Vec<&str> {
            v.into_iter().map(El::name).collect()
        }
        assert_eq!(names(children(&els, &els[0]).collect()), vec!["a", "e"]);
        assert_eq!(names(children(&els, &els[1]).collect()), vec!["b", "c"]);
        assert!(children(&els, &els[2]).next().is_none());
        assert!(children(&els, &els[5]).next().is_none());
        assert_eq!(
            names(els[1].descendants(&els).iter().collect()),
            vec!["b", "c", "d"]
        );
        assert!(els[5].descendants(&els).is_empty());
        assert_eq!(els[4].path(&els), vec!["r", "a", "c", "d"]);
        assert_eq!(names(els[4].ancestors(&els).collect()), vec!["c", "a", "r"]);
        assert!(els[4].ends_with(&els, &["a", "c", "d"]));
        assert!(els[4].ends_with(&els, &["r", "a", "c", "d"]));
        assert!(!els[4].ends_with(&els, &["x", "r", "a", "c", "d"]));
        assert!(!els[4].ends_with(&els, &["b", "d"]));
        assert!(els[4].ends_with(&els, &[]));
    }

    #[test]
    fn chart_edit_axis_titles_stream_matches_tree_rules() {
        let wrap = |inner: &str| {
            format!(
                r#"<c:chartSpace xmlns:c="c" xmlns:a="a"><c:chart>{inner}</c:chart></c:chartSpace>"#
            )
        };
        let t = |v: &str| {
            format!(
                r#"<c:title><c:tx><c:rich><a:p><a:r><a:t>{v}</a:t></a:r></a:p></c:rich></c:tx></c:title>"#
            )
        };
        // axPos が題の後でも横軸。2つ目の題・孫の題・p の外の t は見ない
        let x = wrap(&format!(
            r#"<c:plotArea><c:catAx>{}{}<c:axPos val="t"/><c:axPos val="l"/></c:catAx><c:valAx><c:x>{}</c:x><c:title><c:tx><c:rich><a:t>外</a:t><a:p><a:r><a:t>中</a:t></a:r></a:p><a:t>外</a:t><a:p/></c:rich></c:tx></c:title></c:valAx></c:plotArea>"#,
            t("一"),
            t("二"),
            t("孫")
        ));
        assert_eq!(
            axis_titles(x.as_bytes()),
            (Some("一".into()), Some("中\n".into()))
        );
        // 2つ目の plotArea と、chart の直下でない plotArea は見ない
        let x = wrap(&format!(
            r#"<c:x><c:plotArea><c:valAx>{}</c:valAx></c:plotArea></c:x><c:plotArea><c:valAx>{}</c:valAx></c:plotArea><c:plotArea><c:catAx>{}</c:catAx></c:plotArea>"#,
            t("違う"),
            t("縦"),
            t("後")
        ));
        assert_eq!(axis_titles(x.as_bytes()), (None, Some("縦".into())));
        // 軸の直下でない軸の名前（plotArea の孫）は軸として読まない
        let x = wrap(&format!(
            r#"<c:plotArea><c:x><c:valAx>{}</c:valAx></c:x></c:plotArea>"#,
            t("孫")
        ));
        assert_eq!(axis_titles(x.as_bytes()), (None, None));
        // 閉じていない・余分な終了タグ・UTF-8 でないものは両方なし
        let ok = wrap(&format!(
            r#"<c:plotArea><c:valAx>{}</c:valAx></c:plotArea>"#,
            t("縦")
        ));
        assert_eq!(axis_titles(ok.as_bytes()), (None, Some("縦".into())));
        assert_eq!(
            axis_titles(ok.trim_end_matches("</c:chartSpace>").as_bytes()),
            (None, None)
        );
        assert_eq!(axis_titles(format!("{ok}</x>").as_bytes()), (None, None));
        assert_eq!(axis_titles(b"<a>\xff</a>"), (None, None));
    }

    #[test]
    fn chart_edit_anchors_skip_fallback_and_nested() {
        // Fallback の中のアンカー・アンカーの中のアンカーは数えない。アンカーの中の Fallback の chart も見ない
        let x = concat!(
            r#"<xdr:wsDr><mc:AlternateContent><mc:Fallback><xdr:absoluteAnchor><c:chart r:id="rF"/></xdr:absoluteAnchor></mc:Fallback></mc:AlternateContent>"#,
            r#"<xdr:oneCellAnchor><mc:Fallback><c:chart r:id="rX"/></mc:Fallback><xdr:twoCellAnchor><c:chart/><c:chart r:id="r1"/></xdr:twoCellAnchor></xdr:oneCellAnchor>"#,
            r#"<xdr:absoluteAnchor><xdr:sp/></xdr:absoluteAnchor><xdr:absoluteAnchor><c:chart r:id="r2"/></xdr:absoluteAnchor></xdr:wsDr>"#
        );
        let els = elements(x.as_bytes()).unwrap();
        let got: Vec<_> = chart_anchors(&els)
            .into_iter()
            .map(|a| (a.name(), chart_rid(&els, a)))
            .collect();
        assert_eq!(
            got,
            vec![
                ("oneCellAnchor", Some("r1")),
                ("absoluteAnchor", Some("r2"))
            ]
        );
    }

    /// `f(n)` と `f(4n)` の時間の比（3回の最小どうし）。線形なら 4 前後、2乗なら 16 前後。
    fn growth(f: impl Fn(usize), n: usize) -> f64 {
        // n と 4n を交互に5回測ってそれぞれの最小（ほかの試験の負荷の波で比が膨らまないように）
        let time = |n: usize| {
            let t = std::time::Instant::now();
            f(n);
            t.elapsed().as_secs_f64()
        };
        let (mut small, mut big) = (f64::MAX, f64::MAX);
        for _ in 0..5 {
            small = small.min(time(n));
            big = big.min(time(4 * n));
        }
        big / small.max(1e-9)
    }

    #[test]
    fn chart_edit_axis_titles_linear_in_size() {
        // 題の中の a:p・a:t が多い・plotArea の直下の兄弟が多い・深い入れ子（要素およそ 10 万〜40 万）
        let big = |n: usize| {
            let ps = "<a:p><a:r><a:t>x</a:t></a:r></a:p>".repeat(n / 3);
            let sibs = "<c:ser/>".repeat(n);
            let deep = format!("{}{}", "<c:d>".repeat(n / 4), "</c:d>".repeat(n / 4));
            format!(
                r#"<c:chartSpace xmlns:c="c" xmlns:a="a"><c:chart><c:plotArea>{sibs}<c:valAx>{deep}<c:title><c:tx><c:rich>{ps}</c:rich></c:tx></c:title></c:valAx></c:plotArea></c:chart></c:chartSpace>"#
            )
        };
        let x = big(100_000);
        let (_, v) = axis_titles(x.as_bytes());
        assert_eq!(v.map(|t| t.len()), Some(100_000 / 3 * 2 - 1));
        let ratio = growth(
            |n| {
                std::hint::black_box(axis_titles(big(n).as_bytes()));
            },
            25_000,
        );
        assert!(
            ratio < 8.0,
            "axis_titles の時間が 2 乗に近い（比 {ratio:.1}）"
        );
    }

    #[test]
    fn chart_edit_elements_and_children_linear_in_size() {
        // 兄弟が多い・深い入れ子の木を作って、全要素の子と子孫を1回ずつたどる
        let big = |n: usize| {
            format!(
                "<r>{}{}{}</r>",
                "<a><b/></a>".repeat(n / 2),
                "<d>".repeat(n / 4),
                "</d>".repeat(n / 4)
            )
        };
        let walk = |n: usize| {
            let x = big(n);
            let els = elements(x.as_bytes()).unwrap();
            let kids: usize = els.iter().map(|e| children(&els, e).count()).sum();
            let deep = els
                .iter()
                .filter(|e| e.ends_with(&els, &["r", "a", "b"]))
                .count();
            std::hint::black_box((kids, deep, els[0].descendants(&els).len()));
            els.len()
        };
        assert_eq!(walk(100_000), 1 + 100_000 + 25_000);
        let ratio = growth(
            |n| {
                walk(n);
            },
            25_000,
        );
        assert!(ratio < 8.0, "要素の表の時間が 2 乗に近い（比 {ratio:.1}）");
    }

    #[test]
    fn chart_edit_splice_keeps_insert_order_at_same_point() {
        let out = splice(
            "abcd",
            vec![(1..1, "X".into()), (1..1, "Y".into()), (2..3, "Z".into())],
        );
        assert_eq!(out, "aXYbZd");
    }

    #[test]
    fn chart_edit_axis_titles_by_position() {
        let x = concat!(
            r#"<c:chartSpace xmlns:c="c" xmlns:a="a"><c:chart><c:plotArea>"#,
            r#"<c:catAx><c:axPos val="l"/><c:title><c:tx><c:rich><a:p><a:r><a:t>縦</a:t></a:r><a:r><a:t> &amp; 軸</a:t></a:r></a:p><a:p><a:r><a:t>2</a:t></a:r></a:p></c:rich></c:tx></c:title></c:catAx>"#,
            r#"<c:valAx><c:axPos val="b"/><c:title><c:tx><c:rich><a:p><a:r><a:t>横</a:t></a:r></a:p></c:rich></c:tx></c:title></c:valAx>"#,
            r#"</c:plotArea></c:chart></c:chartSpace>"#
        );
        assert_eq!(
            axis_titles(x.as_bytes()),
            (Some("横".into()), Some("縦 & 軸\n2".into()))
        );
        assert_eq!(axis_titles(b"<broken>"), (None, None));
    }

    #[test]
    fn chart_edit_move_anchor_rewrites_only_position() {
        let x = concat!(
            r#"<xdr:wsDr xmlns:xdr="x"><xdr:twoCellAnchor editAs="oneCell"><xdr:from><xdr:col>0</xdr:col></xdr:from><xdr:to/><xdr:pic/><xdr:clientData/></xdr:twoCellAnchor>"#,
            r#"<xdr:absoluteAnchor><xdr:pos x="1" y="2"/><xdr:ext cx="3" cy="4"/><xdr:graphicFrame><c:chart r:id="rId1"/></xdr:graphicFrame></xdr:absoluteAnchor></xdr:wsDr>"#
        );
        // 画像のアンカーは数えない: 0 番目のグラフは absoluteAnchor
        let to = ChartAnchor::Absolute {
            x: 10,
            y: 20,
            cx: 30,
            cy: 40,
        };
        let out = move_anchor(x, 0, &to, true).unwrap();
        assert_eq!(
            out,
            x.replace(
                r#"<xdr:pos x="1" y="2"/><xdr:ext cx="3" cy="4"/>"#,
                r#"<xdr:pos x="10" y="20"/><xdr:ext cx="30" cy="40"/>"#
            )
        );
        assert!(move_anchor(x, 1, &to, true).is_err());
    }

    #[test]
    fn chart_edit_move_anchor_counts_wrapped_anchor_like_load() {
        // mc:AlternateContent で包んだアンカー（Choice は chartex、Fallback は図形）の次の普通のグラフ
        let wrapped = concat!(
            r#"<mc:AlternateContent><mc:Choice Requires="cx1"><xdr:absoluteAnchor><xdr:pos x="1" y="1"/><xdr:ext cx="1" cy="1"/><cx:chart r:id="rId1"/></xdr:absoluteAnchor></mc:Choice>"#,
            r#"<mc:Fallback><xdr:absoluteAnchor><xdr:pos x="1" y="1"/><xdr:ext cx="1" cy="1"/><xdr:sp/></xdr:absoluteAnchor></mc:Fallback></mc:AlternateContent>"#
        );
        let plain = r#"<xdr:absoluteAnchor><xdr:pos x="2" y="2"/><xdr:ext cx="2" cy="2"/><c:chart r:id="rId2"/></xdr:absoluteAnchor>"#;
        let x = format!("<xdr:wsDr>{wrapped}{plain}</xdr:wsDr>");
        let loaded: Vec<String> = crate::chart::tests_anchor_ids(x.as_bytes());
        assert_eq!(loaded, vec!["rId1".to_string(), "rId2".to_string()]);
        let to = ChartAnchor::Absolute {
            x: 9,
            y: 9,
            cx: 9,
            cy: 9,
        };
        let out = move_anchor(&x, 1, &to, true).unwrap();
        let moved = plain.replace(
            r#"<xdr:pos x="2" y="2"/><xdr:ext cx="2" cy="2"/>"#,
            r#"<xdr:pos x="9" y="9"/><xdr:ext cx="9" cy="9"/>"#,
        );
        assert_eq!(out, format!("<xdr:wsDr>{wrapped}{moved}</xdr:wsDr>"));
    }

    #[test]
    fn chart_edit_axis_titles_empty_and_first_wins() {
        let wrap = |axes: &str| {
            format!(
                r#"<c:chartSpace xmlns:c="c" xmlns:a="a"><c:chart><c:plotArea>{axes}</c:plotArea></c:chart></c:chartSpace>"#
            )
        };
        let t = |v: &str| {
            format!(
                r#"<c:title><c:tx><c:rich><a:p><a:r><a:t>{v}</a:t></a:r></a:p></c:rich></c:tx></c:title>"#
            )
        };
        // 空の題だけの軸は題なし
        let x = wrap(r#"<c:catAx><c:axPos val="b"/><c:title/></c:catAx>"#);
        assert_eq!(axis_titles(x.as_bytes()), (None, None));
        // 同じ向きの軸が2本なら先の題
        let x = wrap(&format!(
            r#"<c:catAx><c:axPos val="b"/>{}</c:catAx><c:valAx><c:axPos val="t"/>{}</c:valAx>"#,
            t("先"),
            t("後")
        ));
        assert_eq!(axis_titles(x.as_bytes()), (Some("先".into()), None));
    }

    #[test]
    fn chart_edit_splice_skips_bad_ranges() {
        // 文字の境目でない範囲（start だけ・end だけ）と start > end は当てない
        assert_eq!(splice("あい", vec![(1..3, "X".into())]), "あい");
        assert_eq!(splice("あい", vec![(0..1, "X".into())]), "あい");
        #[allow(clippy::reversed_empty_ranges)]
        let r = 3..1;
        assert_eq!(splice("abcd", vec![(r, "X".into())]), "abcd");
        assert_eq!(splice("abcd", vec![(1..3, "X".into())]), "aXd");
    }

    #[test]
    fn chart_edit_add_rel_to_empty_root() {
        let (out, id) = add_rel(
            r#"<Relationships xmlns="R" />"#,
            "chart",
            "../charts/chart1.xml",
        )
        .unwrap();
        assert_eq!(id, "rId1");
        assert_eq!(
            out,
            format!(
                r#"<Relationships xmlns="R"><Relationship Id="rId1" Type="{REL}/chart" Target="../charts/chart1.xml"/></Relationships>"#
            )
        );
    }

    const BASE: &str = concat!(
        r#"<c:chartSpace xmlns:c="c"><c:chart><c:plotArea><c:layout/>"#,
        r#"<c:barChart><c:barDir val="col"/><c:ser><c:idx val="0"/><c:order val="0"/></c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart>"#,
        r#"<c:catAx><c:axId val="1"/><c:axPos val="b"/></c:catAx><c:valAx><c:axId val="2"/><c:axPos val="l"/></c:valAx>"#,
        r#"</c:plotArea></c:chart></c:chartSpace>"#
    );

    fn spec(kind: ChartKind) -> ChartSpec {
        ChartSpec {
            kind,
            title: None,
            legend: false,
            gridlines: false,
            x_title: None,
            y_title: None,
            colors: Vec::new(),
            data: Some((0, (1, 1, 3, 2))),
        }
    }

    fn stored() -> StoredChart {
        StoredChart {
            chart: SheetChart {
                anchor: ChartAnchor::Absolute {
                    x: 0,
                    y: 0,
                    cx: 1,
                    cy: 1,
                },
                part: String::new(),
                content: ChartContent::Broken,
                gridlines: false,
                axis_titles: Default::default(),
            },
            refs: vec![SeriesRefs {
                val: Some("Sheet1!$B$2:$B$3".into()),
                ..Default::default()
            }],
            spec: None,
            origin: None,
        }
    }

    fn one_series() -> Chart {
        Chart {
            series: vec![ppew_core::model::ChartSeries {
                values: vec![Some(1.0), Some(2.0)],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn chart_edit_patch_legend_on_adds_after_plot_area() {
        let was = spec(ChartKind::Bar);
        let now = ChartSpec {
            legend: true,
            ..was.clone()
        };
        let out = patch_chart(BASE, &was, &now, &one_series(), &stored()).unwrap();
        assert_eq!(
            out,
            BASE.replace(
                "</c:plotArea>",
                r#"</c:plotArea><c:legend><c:legendPos val="r"/><c:overlay val="0"/></c:legend>"#
            )
        );
    }

    #[test]
    fn chart_edit_patch_rebuilds_on_kind_or_data_alone() {
        let was = spec(ChartKind::Bar);
        let chart = one_series();
        let c = stored();
        let rebuilt = |now: &ChartSpec| {
            let start = BASE.find("<c:barChart>").unwrap();
            let end = BASE.find("</c:plotArea>").unwrap();
            format!(
                "{}{}{}{}",
                &BASE[..start],
                group_xml("c:", now, &chart, &c.refs),
                axes_xml("c:", now),
                &BASE[end..]
            )
        };
        // 種類だけ
        let now = ChartSpec {
            kind: ChartKind::Line,
            ..was.clone()
        };
        let out = patch_chart(BASE, &was, &now, &chart, &c).unwrap();
        assert!(out.contains("<c:lineChart>"));
        assert_eq!(out, rebuilt(&now));
        // データ範囲だけ
        let now = ChartSpec {
            data: Some((0, (1, 1, 4, 2))),
            ..was.clone()
        };
        let out = patch_chart(BASE, &was, &now, &chart, &c).unwrap();
        assert!(out.contains(r#"<c:axId val="500000001"/>"#));
        assert_eq!(out, rebuilt(&now));
    }

    const RED: Color = Color::rgb(0xFF, 0x00, 0x10);
    const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

    #[test]
    fn chart_edit_sp_pr_line_and_scatter() {
        let fill = r#"<a:solidFill><a:srgbClr val="FF0010"/></a:solidFill>"#;
        assert_eq!(
            sp_pr("c:", &ChartKind::Line, RED),
            format!(
                r#"<c:spPr xmlns:a="{A}">{fill}<a:ln w="28575" cap="rnd">{fill}<a:round/></a:ln></c:spPr>"#
            )
        );
        assert_eq!(
            sp_pr("c:", &ChartKind::Scatter, RED),
            format!(r#"<c:spPr xmlns:a="{A}">{fill}<a:ln w="19050"><a:noFill/></a:ln></c:spPr>"#)
        );
        assert_eq!(
            sp_pr("c:", &ChartKind::Bar, RED),
            format!(r#"<c:spPr xmlns:a="{A}">{fill}</c:spPr>"#)
        );
    }

    #[test]
    fn chart_edit_caches_points_and_count() {
        assert_eq!(
            num_cache("c:", "numCache", &[Some(1.5), None, Some(-2.0)]),
            r#"<c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="3"/><c:pt idx="0"><c:v>1.5</c:v></c:pt><c:pt idx="2"><c:v>-2</c:v></c:pt></c:numCache>"#
        );
        assert_eq!(
            str_cache("c:", "strCache", &["a&b".into(), "c".into()]),
            r#"<c:strCache><c:ptCount val="2"/><c:pt idx="0"><c:v>a&amp;b</c:v></c:pt><c:pt idx="1"><c:v>c</c:v></c:pt></c:strCache>"#
        );
    }

    #[test]
    fn chart_edit_ser_xml_bar_line_and_literal_categories() {
        let chart = Chart {
            categories: vec!["x".into()],
            series: vec![ppew_core::model::ChartSeries {
                values: vec![Some(3.0)],
                ..Default::default()
            }],
            ..Default::default()
        };
        let r = SeriesRefs::default();
        let head = r#"<c:ser><c:idx val="0"/><c:order val="0"/>"#;
        let cat = r#"<c:cat><c:strLit><c:ptCount val="1"/><c:pt idx="0"><c:v>x</c:v></c:pt></c:strLit></c:cat>"#;
        let val = r#"<c:val><c:numLit><c:formatCode>General</c:formatCode><c:ptCount val="1"/><c:pt idx="0"><c:v>3</c:v></c:pt></c:numLit></c:val>"#;
        assert_eq!(
            ser_xml("c:", &spec(ChartKind::BarHorizontal), 0, &r, &chart),
            format!(r#"{head}<c:invertIfNegative val="0"/>{cat}{val}</c:ser>"#)
        );
        assert_eq!(
            ser_xml("c:", &spec(ChartKind::Line), 0, &r, &chart),
            format!(
                r#"{head}<c:marker><c:symbol val="none"/></c:marker>{cat}{val}<c:smooth val="0"/></c:ser>"#
            )
        );
        // 分類の参照も値も無ければ c:cat を書かない
        let bare = Chart {
            categories: Vec::new(),
            ..chart
        };
        assert_eq!(
            ser_xml("c:", &spec(ChartKind::Area), 0, &r, &bare),
            format!("{head}{val}</c:ser>")
        );
    }

    #[test]
    fn chart_edit_axes_bar_horizontal_category_on_left() {
        let out = axes_xml("c:", &spec(ChartKind::BarHorizontal));
        assert!(out.starts_with(
            r#"<c:catAx><c:axId val="500000001"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/>"#
        ));
        assert!(out.contains(r#"<c:valAx><c:axId val="500000002"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/>"#));
    }

    #[test]
    fn chart_edit_el_contains_only_strict_descendants() {
        let x = "<r><a><b/></a><c/></r>";
        let els = elements(x.as_bytes()).unwrap();
        let (r, a, b, c) = (&els[0], &els[1], &els[2], &els[3]);
        // 最初の子・最後の子（中身の端ちょうど）は含む
        assert!(r.contains(a));
        assert!(a.contains(b));
        assert!(r.contains(c));
        assert!(!a.contains(c));
        assert!(!b.contains(a));
        assert!(!a.contains(a));
    }

    #[test]
    fn chart_edit_axis_titles_ignore_other_plot_areas() {
        let wrap = |inner: &str| {
            format!(
                r#"<c:chartSpace xmlns:c="c" xmlns:a="a"><c:chart>{inner}</c:chart></c:chartSpace>"#
            )
        };
        let t = |v: &str| {
            format!(
                r#"<c:title><c:tx><c:rich><a:p><a:r><a:t>{v}</a:t></a:r></a:p></c:rich></c:tx></c:title>"#
            )
        };
        // 2つ目の plotArea の横軸は見ない
        let x = wrap(&format!(
            r#"<c:plotArea><c:valAx>{}</c:valAx></c:plotArea><c:plotArea><c:catAx><c:axPos val="b"/>{}</c:catAx></c:plotArea>"#,
            t("縦"),
            t("後")
        ));
        assert_eq!(axis_titles(x.as_bytes()), (None, Some("縦".into())));
        // plotArea の直下でも軸でない要素の題は見ない
        let x = wrap(&format!(
            r#"<c:plotArea><c:x>{}</c:x><c:valAx>{}</c:valAx></c:plotArea>"#,
            t("違う"),
            t("縦")
        ));
        assert_eq!(axis_titles(x.as_bytes()), (None, Some("縦".into())));
        // chart の外の深い plotArea は見ない
        let x = format!(
            r#"<c:chartSpace xmlns:c="c" xmlns:a="a"><x><y><c:plotArea><c:valAx>{}</c:valAx></c:plotArea></y></x><c:chart><c:plotArea><c:valAx>{}</c:valAx></c:plotArea></c:chart></c:chartSpace>"#,
            t("偽"),
            t("縦")
        );
        assert_eq!(axis_titles(x.as_bytes()), (None, Some("縦".into())));
    }

    #[test]
    fn chart_edit_anchor_without_chart_does_not_take_next_sibling() {
        let x = r#"<xdr:wsDr><xdr:absoluteAnchor><xdr:sp/></xdr:absoluteAnchor><c:chart r:id="rZ"/></xdr:wsDr>"#;
        let els = elements(x.as_bytes()).unwrap();
        assert!(chart_anchors(&els).is_empty());
        assert_eq!(chart_rid(&els, &els[1]), None);
    }
}
