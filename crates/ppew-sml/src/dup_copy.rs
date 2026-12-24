//! シートの複製で、グラフ（図形・画像を含む drawing ごと）とコメントを写す。
//!
//! 画面の上のグラフは複製した時に写し、保存では元のシートの XML から drawing・chart・コメント・VML の
//! 部品を丸ごと写して（画像は共有）、図形の番号・スレッドのコメントの ID を付け直す（グラフの参照の
//! シート名は rename_chart_refs）。写した後の変更は、開いた時と同じ扱いの控え（`History::sheet_open`）と
//! 比べて chart_save が当て、写しのシートの行・列の挿入削除は写した部品も同じく動かす。
//!
//! 写さないもの（`duplicate_losses` で知らせる）: スライサー・ピボットグラフ・埋め込みオブジェクト・
//! コントロールのあるシート、行・列の挿入削除を当てた後のシート（元の XML の位置がずれているため）。

use crate::Workbook;
use crate::chart::{StoredChart, rels};
use crate::chart_save::{CT_PART, add_override, elements, load, rels_name, splice};
use crate::edit::Structure;
use crate::save::{SaveError, esc};
use crate::sheet_save::{open_tag, set_attr};
use ppew_core::package::Package;
use ppew_ooxml::PartChanges;
use std::collections::BTreeMap;

const BROKEN: SaveError = SaveError::Broken("複製するシートの部品を読めない");
/// 1回の複製で写す部品の数の上限。
const MAX_PARTS: usize = 2000;

/// 写したシート1枚分。
#[derive(Debug, Default)]
pub(crate) struct Copied {
    /// 今のシートの番号と sheetId。
    pub(crate) sheet: usize,
    pub(crate) sheet_id: u32,
    /// 写した元の、開いた時のシートの番号と部品名。
    pub(crate) from: usize,
    pub(crate) source: String,
    /// 元の部品名 → 写した部品名。
    pub(crate) parts: BTreeMap<String, String>,
    /// グラフの参照に当てる改名（開いた時の名前, 今の名前）。
    pub(crate) renames: Vec<(String, String)>,
}

impl Copied {
    /// 写した drawing の部品名。
    pub(crate) fn drawing(&self) -> Option<&String> {
        let p = self.parts.iter();
        p.filter(|(k, _)| k.starts_with("/xl/drawings/") && k.ends_with(".xml"))
            .map(|(_, v)| v)
            .next()
    }

    /// このシートに当てたままの行・列の挿入削除を、写した元のシートの番号で（写した部品の参照は、
    /// 改名するまで元のシートを指している）。写した部品は元の XML の位置なので、保存で同じく動かす。
    pub(crate) fn own_ops(&self, wb: &Workbook) -> Vec<Structure> {
        let own = wb.structures().iter();
        own.filter(|st| st.sheet as usize == self.sheet)
            .map(|st| Structure {
                sheet: self.from as u32,
                ..*st
            })
            .collect()
    }

    /// グラフの部品名と drawing の部品名を写しのものにする。
    pub(crate) fn translate(&self, list: &[StoredChart]) -> Vec<StoredChart> {
        let mut out = list.to_vec();
        for c in &mut out {
            if let Some(p) = self.parts.get(&c.chart.part) {
                c.chart.part = p.clone();
            }
            if let Some((d, _)) = &mut c.origin
                && let Some(p) = self.parts.get(d)
            {
                *d = p.clone();
            }
        }
        out
    }
}

impl Workbook {
    /// シート `sheet` を複製するとグラフ・コメントも写るか。
    pub(crate) fn copies_objects(&self, sheet: u32) -> bool {
        let Some(ws) = self.model.workbook.worksheets.get(sheet as usize) else {
            return false;
        };
        if self.structures().iter().any(|st| st.sheet == sheet) {
            return false;
        }
        if self.duplicated_from(ws.sheet_id).is_some() {
            self.history.dup_objects.contains(&ws.sheet_id)
        } else {
            !self.history.no_copy.contains(&ws.sheet_id)
        }
    }

    /// 画面の上のグラフを複製したシート（`to`）へ写す。参照は元の名前から `to` の名前へ。
    /// 開いた時の控え（`sheet_open`）も同じに写し、利用者が変えていないグラフは「変更なし」のまま。
    pub(crate) fn copy_charts(&mut self, sheet: u32, to: u32) {
        let names = self.sheet_names();
        let (Some(from), Some(name)) = (names.get(sheet as usize), names.get(to as usize)) else {
            return;
        };
        let id = |i: u32| {
            let ws = &self.model.workbook.worksheets;
            ws.get(i as usize).map(|w| w.sheet_id)
        };
        let (Some(source), Some(new)) = (id(sheet), id(to)) else {
            return;
        };
        let data = |list: &mut Vec<StoredChart>| {
            for spec in list.iter_mut().filter_map(|c| c.spec.as_mut()) {
                if let Some((s, _)) = &mut spec.data
                    && *s == sheet
                {
                    *s = to;
                }
            }
        };
        let mut list = self.charts.get(sheet as usize).cloned().unwrap_or_default();
        for r in list.iter_mut().flat_map(|c| &mut c.refs) {
            for f in [&mut r.name, &mut r.cat, &mut r.val, &mut r.x]
                .into_iter()
                .flatten()
            {
                if let Some(n) = crate::sheet_save::rename_in_ref(f, from, name) {
                    *f = n;
                }
            }
        }
        data(&mut list);
        if let Some(slot) = self.charts.get_mut(to as usize) {
            *slot = list;
        }
        let mut open = self
            .history
            .sheet_open
            .get(&source)
            .cloned()
            .unwrap_or_default();
        data(&mut open);
        self.history.sheet_open.insert(new, open);
    }

    /// 複製したシート `sheet_id` がグラフ・コメントを写したか。
    pub(crate) fn copies_made(&self, sheet_id: u32) -> bool {
        self.history.dup_objects.contains(&sheet_id)
    }

    /// 開いた時にシート（sheetId）にあったグラフ。
    pub(crate) fn sheet_charts_open(&self, sheet_id: u32) -> &[StoredChart] {
        let c = self.history.sheet_open.get(&sheet_id);
        c.map_or(&[], Vec::as_slice)
    }
}

/// 元のシート `source` の drawing・コメントの部品を、新しいシート `sheet`（中身は `xml`）へ写す。
/// グラフの参照の改名は rename_chart_refs が当てる。戻り値は（元→写しの部品名, タグを足したシートの XML）。
pub(crate) fn copy_objects(
    pkg: &Package,
    changes: &mut PartChanges,
    source: &str,
    (sheet, sheet_id): (&str, u32),
    xml: String,
) -> Result<(BTreeMap<String, String>, String), SaveError> {
    let src = pkg.read_xml_part(source).map_err(|_| BROKEN)?;
    let els = elements(&src).ok_or(BROKEN)?;
    let tag_id = |name: &str| {
        let e = els.iter().find(|e| e.depth == 2 && e.name() == name)?;
        e.attr("id").map(str::to_string)
    };
    let (drawing, legacy) = (tag_id("drawing"), tag_id("legacyDrawing"));
    let mut parts = BTreeMap::new();
    let mut tags = [None, None];
    let mut kept = String::new();
    let from = load(pkg, changes, &rels_name(source))?.unwrap_or_default();
    let from_els = elements(from.as_bytes()).ok_or(BROKEN)?;
    for (id, target, ty) in rels(pkg, source) {
        let slot = if Some(&id) == drawing.as_ref() {
            Some(0)
        } else if Some(&id) == legacy.as_ref() {
            Some(1)
        } else if ty.ends_with("/comments") || ty.ends_with("/threadedComment") {
            None
        } else {
            continue;
        };
        if !pkg.contains(&target) {
            continue;
        }
        let new = copy_part(pkg, changes, &target, &mut parts)?;
        // 関係は元の要素のまま、行き先のファイル名だけ写しにする（Id はシートのタグが使う）
        let e = from_els.iter().find(|e| e.attr("Id") == Some(&id));
        let e = e.ok_or(BROKEN)?;
        kept.push_str(&retarget(from.get(e.span.clone()).ok_or(BROKEN)?, &new)?);
        if let Some(i) = slot {
            tags[i] = Some(id);
        }
    }
    let sheet_rels = (!kept.is_empty()).then(|| {
        format!(
            "{}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{kept}</Relationships>",
            crate::chart_save::XML_DECL
        )
    });
    let Some(sheet_rels) = sheet_rels else {
        return Ok((parts, xml));
    };
    changes.insert(rels_name(sheet), sheet_rels.into_bytes());
    fix_comments(pkg, changes, &parts, sheet_id)?;
    fix_vml(pkg, changes, &parts)?;
    let mut xml = xml;
    let els = elements(xml.as_bytes()).ok_or(BROKEN)?;
    let root = els.first().ok_or(BROKEN)?;
    let p = root.prefix().to_string();
    let add: String = ["drawing", "legacyDrawing"]
        .iter()
        .zip(tags)
        .filter_map(|(name, id)| {
            Some(format!(
                "<{p}{name} xmlns:r=\"{}\" r:id=\"{}\"/>",
                crate::chart_save::REL,
                id?
            ))
        })
        .collect();
    xml.insert_str(root.inner.end, &add);
    Ok((parts, xml))
}

/// `<Relationship>` の `Target` のファイル名を `new` のものにする（相対・絶対の書き方は元のまま）。
fn retarget(el: &str, new: &str) -> Result<String, SaveError> {
    let els = elements(el.as_bytes()).ok_or(BROKEN)?;
    let e = els.first().ok_or(BROKEN)?;
    let old = e.attr("Target").ok_or(BROKEN)?;
    let dir = old.rfind('/').map_or("", |i| &old[..=i]);
    let file = new.rsplit('/').next().unwrap_or("");
    let r = open_tag(e);
    let tag = set_attr(
        el.get(r.clone()).unwrap_or(""),
        "Target",
        &esc(&format!("{dir}{file}")),
    );
    Ok(splice(el, vec![(r, tag)]))
}

/// `{見出し}{番号}.{拡張子}` の、空いている番号の名前。
fn new_name(pkg: &Package, changes: &PartChanges, old: &str) -> String {
    let (stem, ext) = old.rsplit_once('.').unwrap_or((old, "xml"));
    let head = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    (1u32..)
        .map(|n| format!("{head}{n}.{ext}"))
        .find(|n| !pkg.contains(n) && !changes.contains_key(n))
        .unwrap_or_default()
}

/// 部品 `old` と、そこから辿れる部品（画像は共有）を写す。関係の行き先は写しに向ける。
fn copy_part(
    pkg: &Package,
    changes: &mut PartChanges,
    old: &str,
    parts: &mut BTreeMap<String, String>,
) -> Result<String, SaveError> {
    if let Some(new) = parts.get(old) {
        return Ok(new.clone());
    }
    if parts.len() >= MAX_PARTS {
        return Err(SaveError::Unsupported("複製するシートの部品が多すぎます"));
    }
    let bytes = pkg.read_part(old).map_err(|_| BROKEN)?;
    let new = new_name(pkg, changes, old);
    changes.insert(new.clone(), bytes);
    parts.insert(old.to_string(), new.clone());
    let types = load(pkg, changes, CT_PART)?.ok_or(BROKEN)?;
    let els = elements(types.as_bytes()).ok_or(BROKEN)?;
    let ty = els
        .iter()
        .find(|e| e.name() == "Override" && e.attr("PartName") == Some(old));
    if let Some(ty) = ty.and_then(|e| e.attr("ContentType")) {
        add_override(pkg, changes, &new, ty)?;
    }
    let Some(mut xml) = load(pkg, changes, &rels_name(old))? else {
        return Ok(new);
    };
    for (id, target, _) in rels(pkg, old) {
        if target.starts_with("/xl/media/") || !pkg.contains(&target) {
            continue;
        }
        let to = copy_part(pkg, changes, &target, parts)?;
        let els = elements(xml.as_bytes()).ok_or(BROKEN)?;
        let e = els
            .iter()
            .find(|e| e.attr("Id") == Some(&id))
            .ok_or(BROKEN)?;
        let new_el = retarget(xml.get(e.span.clone()).ok_or(BROKEN)?, &to)?;
        xml = splice(&xml, vec![(e.span.clone(), new_el)]);
    }
    changes.insert(rels_name(&new), xml.into_bytes());
    Ok(new)
}

/// スレッドのコメントの ID（`{GUID}`）はブックで重ねられないので、後ろの 12 桁を付け直す。
/// 古い形のコメントの側も同じ ID を指す。
fn fix_comments(
    pkg: &Package,
    changes: &mut PartChanges,
    parts: &BTreeMap<String, String>,
    sheet_id: u32,
) -> Result<(), SaveError> {
    let mut ids = Vec::new();
    for new in parts.values() {
        let Some(xml) = load(pkg, changes, new).ok().flatten() else {
            continue;
        };
        let Some(els) = elements(xml.as_bytes()) else {
            continue;
        };
        for e in els.iter().filter(|e| e.name() == "threadedComment") {
            if let Some(id) = e.attr("id")
                && id.len() == 38
                && id.is_ascii()
            {
                let to = format!("{}{:04X}{:08X}}}", &id[..25], sheet_id & 0xFFFF, ids.len());
                ids.push((id.to_string(), to));
            }
        }
    }
    if ids.is_empty() {
        return Ok(());
    }
    for new in parts.values().filter(|p| p.ends_with(".xml")) {
        let Some(mut xml) = load(pkg, changes, new)? else {
            continue;
        };
        let before = xml.clone();
        for (old, to) in &ids {
            xml = xml.replace(old, to);
        }
        if xml != before {
            changes.insert(new.clone(), xml.into_bytes());
        }
    }
    Ok(())
}

/// VML の図形の番号（`_x0000_s1025` と `<o:idmap data="1">`）はブックで重ねられないので、空いている
/// 番号の区画へ移す。
fn fix_vml(
    pkg: &Package,
    changes: &mut PartChanges,
    parts: &BTreeMap<String, String>,
) -> Result<(), SaveError> {
    let copies: Vec<&String> = parts.values().filter(|p| p.ends_with(".vml")).collect();
    if copies.is_empty() {
        return Ok(());
    }
    let mut all: Vec<String> = pkg.part_names().map(str::to_string).collect();
    all.extend(changes.keys().cloned());
    let mut top = 0u32;
    for p in all.iter().filter(|p| p.ends_with(".vml")) {
        let xml = match changes.get(p) {
            Some(b) => b.clone(),
            None => pkg.read_part(p).map_err(|_| BROKEN)?,
        };
        let xml = String::from_utf8_lossy(&xml);
        if let Some((_, data)) = idmap(&xml) {
            let n = data.split(',').filter_map(|n| n.trim().parse::<u32>().ok());
            top = n.fold(top, u32::max);
        }
    }
    for new in copies {
        let Some(Ok(xml)) = changes.get(new).map(|b| std::str::from_utf8(b)) else {
            continue;
        };
        let (out, next) = renumber_vml(xml, top);
        top = next;
        changes.insert(new.clone(), out.into_bytes());
    }
    Ok(())
}

/// 図形の番号を `top` より後の区画（1024 個ずつ）へ移す。戻り値は（VML, 使った最後の区画）。
fn renumber_vml(xml: &str, top: u32) -> (String, u32) {
    let mut blocks: Vec<u32> = Vec::new();
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(i) = rest.find("_x0000_s") {
        let (head, tail) = rest.split_at(i + "_x0000_s".len());
        out.push_str(head);
        let n = tail.bytes().take_while(u8::is_ascii_digit).count();
        match tail[..n].parse::<u32>() {
            Ok(id) => {
                let block = id / 1024;
                let k = blocks.iter().position(|b| *b == block).unwrap_or_else(|| {
                    blocks.push(block);
                    blocks.len() - 1
                });
                let to = (top + 1 + k as u32).saturating_mul(1024) + id % 1024;
                out.push_str(&to.to_string());
            }
            Err(_) => out.push_str(&tail[..n]),
        }
        rest = &tail[n..];
    }
    out.push_str(rest);
    let count = blocks.len().max(1) as u32;
    if let Some((r, _)) = idmap(&out) {
        let list: Vec<String> = (1..=count).map(|k| (top + k).to_string()).collect();
        out.replace_range(r, &list.join(","));
    }
    (out, top + count)
}

/// VML の `<o:idmap ... data="1,2"/>` の値の位置と中身（VML は XML として読めないことがある）。
fn idmap(xml: &str) -> Option<(std::ops::Range<usize>, &str)> {
    let at = xml.find("<o:idmap")?;
    let end = at + xml[at..].find('>')?;
    let a = at + xml[at..end].find("data=\"")? + "data=\"".len();
    let b = a + xml[a..end].find('"')?;
    Some((a..b, &xml[a..b]))
}

#[cfg(test)]
mod tests {
    use super::renumber_vml;

    #[test]
    fn duplicate_vml_shape_ids_move_to_free_blocks() {
        let vml = r##"<o:idmap v:ext="edit" data="1"/><v:shape id="_x0000_s1025"/><v:shape id="_x0000_s2050" o:spid="_x0000_s1025"/><v:shape type="#_x0000_t202"/>"##;
        let (out, top) = renumber_vml(vml, 3);
        assert_eq!(
            out,
            r##"<o:idmap v:ext="edit" data="4,5"/><v:shape id="_x0000_s4097"/><v:shape id="_x0000_s5122" o:spid="_x0000_s4097"/><v:shape type="#_x0000_t202"/>"##
        );
        assert_eq!(top, 5);
    }
}
