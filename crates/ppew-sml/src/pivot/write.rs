//! ピボットの保存（SH-M5-1f-1、PLAN sheets M5-T01、AC-022）。開いた時の控えと比べて、定義を変えた・
//! 更新した表とそのキャッシュの部品だけ書き直す。変えていない表・キャッシュは元のバイトのまま。
//!
//! - 表（pivotTable）: `location`・`pivotFields`・`rowFields`・`colFields`・`pageFields`・`dataFields` を
//!   作り直し、ほかの要素（書式・スタイル・extLst）と根の属性は残す。`pivotField`・`dataField` は
//!   フィールドの名前で元の要素を引き、属性（showAll など）を残す。
//! - `rowItems`・`colItems`（表の行・列の並びの控え）は書き直した表から外し、キャッシュに
//!   `refreshOnLoad="1"` を付けて Excel に開くときに作り直させる（仮決め。Excel での確認は手動確認待ち）。
//! - キャッシュ（pivotCacheDefinition・Records）: 中身が変わったか、軸に置いたフィールドの共有項目が
//!   レコードの値を覆っていないときだけ、`cacheFields` とレコードを書き直す。計算フィールド
//!   （`databaseField="0"`）は元の要素のまま、レコードには書かない。共有項目は元の並びの後ろに
//!   新しい値を足す（隠した項目・並び・フィルターの番号を変えないため）。
//! - 新しく作った表（SH-M5-1f2）: 表・キャッシュ・レコードの部品と関係・内容の種類、workbook.xml の
//!   `<pivotCaches>` を足す。部品の番号は保存のときパッケージの部品から空いているものを取る
//!   （メモリの部品名は比べる鍵のまま）。骨組みを書いてから上と同じ書き直しで中身を入れる。
//! - 元データのシートの名前の変更は、キャッシュの `worksheetSource` の `sheet` だけ書き換える。
//! - 行・列の挿入削除と一緒の変更、グループ化したフィールドは断る（挿入削除だけなら struct_pivot.rs）。

use super::calc::{Key, ascending, key};
use super::{AxisField, CacheSource, CacheValue, PivotCache, PivotTable, Subtotal};
use crate::Workbook;
use crate::chart::rels;
use crate::chart_save::{
    El, REL, XML_DECL, add_override, children, elements, free_name, link, load, splice,
};
use crate::print::parse_range;
use crate::save::{SaveError, esc};
use crate::sheet_save::{open_tag, set_attr};
use ppew_core::package::Package;
use ppew_ooxml::PartChanges;
use std::collections::HashMap;

/// 変えたピボットの部品を `changes` に書く。`removed` は消すシートと一緒に消える部品
/// （シートを消して無くなった表はそちらで消える）。
pub(crate) fn pivot_changes(
    pkg: &Package,
    wb: &Workbook,
    changes: &mut PartChanges,
    removed: &[String],
    map: &crate::sheet_save::SheetMap,
) -> Result<(), SaveError> {
    if !wb.pivot_changed() {
        return Ok(());
    }
    let open = wb.pivots_open();
    let now: Vec<&PivotTable> = wb.pivots.iter().flatten().collect();
    for o in open {
        if !now.iter().any(|t| t.part == o.part) && !removed.contains(&o.part) {
            return Err(SaveError::Unsupported(
                "ピボットテーブルを消す変更はまだ保存できません",
            ));
        }
    }
    let mut done: Vec<&str> = Vec::new();
    let mut renamed: Vec<&PivotCache> = Vec::new();
    let mut added: Vec<(usize, &PivotTable)> = Vec::new();
    for (sheet, list) in wb.pivots.iter().enumerate() {
        for t in list {
            // 消したシートの表と同じ部品名の新しい表もある（番号はメモリの表から取るため）
            let o = open.iter().find(|o| o.part == t.part);
            let Some(o) = o.filter(|_| !removed.contains(&t.part)) else {
                refuse_moved(wb)?;
                added.push((sheet, t));
                continue;
            };
            if t.cache.source != o.cache.source && !renamed.iter().any(|c| c.part == t.cache.part) {
                renamed.push(&t.cache);
            }
            if same_table(t, o) {
                continue;
            }
            refuse_moved(wb)?;
            let items = shared_items(&t.cache, &now);
            if !done.contains(&t.cache.part.as_str()) {
                done.push(&t.cache.part);
                let rewrite = !same_cache(&t.cache, &o.cache)
                    || items
                        .iter()
                        .zip(&t.cache.fields)
                        .any(|(s, f)| s.as_ref().is_some_and(|s| s.values.len() > f.items.len()));
                write_cache(pkg, changes, &t.cache, &items, rewrite, None)?;
            }
            write_table(pkg, changes, t, o, &items)?;
        }
    }
    for c in renamed {
        rename_source(pkg, changes, c)?;
    }
    add_pivots(pkg, changes, map, &added, &now)
}

/// 作った・変えたピボットは、行・列の挿入削除と一緒には書かない。挿入削除だけなら struct_pivot.rs が
/// 元の XML の置き場所と範囲を動かし、表は「変更なし」のまま。
fn refuse_moved(wb: &Workbook) -> Result<(), SaveError> {
    if wb.structure_changed() {
        return Err(SaveError::Unsupported(
            "行・列の挿入・削除とピボットテーブルの変更は、まだ一緒に保存できません。どちらかを元に戻すと保存できます",
        ));
    }
    Ok(())
}

/// 元データの場所を除いて同じキャッシュか（シートの名前の変更だけなら書き直さない）。
fn same_cache(a: &PivotCache, b: &PivotCache) -> bool {
    a.part == b.part && a.fields == b.fields && a.records == b.records
}

/// キャッシュの元データの場所を除いて同じ表か。
fn same_table(t: &PivotTable, o: &PivotTable) -> bool {
    same_cache(&t.cache, &o.cache)
        && PivotTable {
            cache: o.cache.clone(),
            ..t.clone()
        } == *o
}

/// キャッシュの `worksheetSource` を今の元データの場所にする（シートの名前の変更）。
fn rename_source(
    pkg: &Package,
    changes: &mut PartChanges,
    c: &PivotCache,
) -> Result<(), SaveError> {
    let CacheSource::Range { sheet, .. } = &c.source else {
        return Ok(());
    };
    let xml = load(pkg, changes, &c.part)?.ok_or(broken("ピボットのキャッシュが無い"))?;
    let els = elements(xml.as_bytes()).ok_or(broken("ピボットのキャッシュを読めない"))?;
    let src = els
        .iter()
        .find(|e| e.name() == "worksheetSource")
        .ok_or(broken("ピボットのキャッシュに元データが無い"))?;
    let tag = set_attr(text(&xml, open_tag(src)), "sheet", &q(sheet));
    let out = splice(&xml, vec![(open_tag(src), tag)]);
    changes.insert(c.part.clone(), out.into_bytes());
    Ok(())
}

const WORKBOOK: &str = "/xl/workbook.xml";
const CT_TABLE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotTable+xml";
const CT_CACHE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheDefinition+xml";
const CT_RECORDS: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheRecords+xml";
const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

/// 新しく作った表（`(今のシートの番号, 表)`）の部品を足す。同じメモリのキャッシュを使う表どうしは
/// キャッシュを1つにまとめる。
fn add_pivots(
    pkg: &Package,
    changes: &mut PartChanges,
    map: &crate::sheet_save::SheetMap,
    added: &[(usize, &PivotTable)],
    now: &[&PivotTable],
) -> Result<(), SaveError> {
    // メモリのキャッシュの部品名 → (実の部品名, cacheId)
    let mut caches: Vec<(&str, String, u32)> = Vec::new();
    for &(sheet, t) in added {
        let (def, id) = match caches.iter().find(|c| c.0 == t.cache.part) {
            Some(c) => (c.1.clone(), c.2),
            None => {
                let (def, id) = add_cache(pkg, changes, &t.cache, now)?;
                caches.push((&t.cache.part, def.clone(), id));
                (def, id)
            }
        };
        let part = free_name(pkg, changes, "/xl/pivotTables/pivotTable");
        changes.insert(part.clone(), table_skeleton(t, id).into_bytes());
        add_override(pkg, changes, &part, CT_TABLE)?;
        let file = def.rsplit('/').next().unwrap_or("");
        link(
            pkg,
            changes,
            &part,
            "pivotCacheDefinition",
            &format!("../pivotCache/{file}"),
        )?;
        let ws = map
            .parts
            .get(sheet)
            .ok_or(broken("ピボットテーブルのシートが無い"))?;
        let file = part.rsplit('/').next().unwrap_or("");
        link(
            pkg,
            changes,
            ws,
            "pivotTable",
            &format!("../pivotTables/{file}"),
        )?;
        let real = PivotTable {
            part,
            ..(*t).clone()
        };
        let items = shared_items(&t.cache, now);
        write_table(pkg, changes, &real, &real, &items)?;
    }
    Ok(())
}

/// 新しいキャッシュの部品（定義・レコード・関係・内容の種類・workbook.xml の `<pivotCache>`）を足す。
/// 戻り値は (定義の部品名, cacheId)。
fn add_cache(
    pkg: &Package,
    changes: &mut PartChanges,
    c: &PivotCache,
    now: &[&PivotTable],
) -> Result<(String, u32), SaveError> {
    let source = match &c.source {
        CacheSource::Range { sheet, range } => {
            format!(
                "<worksheetSource ref=\"{}\" sheet=\"{}\"/>",
                q(range),
                q(sheet)
            )
        }
        CacheSource::Name(n) => format!("<worksheetSource name=\"{}\"/>", q(n)),
        CacheSource::Other(_) => {
            return Err(SaveError::Unsupported(
                "元のデータがセルの範囲でない新しいピボットテーブルはまだ保存できません",
            ));
        }
    };
    let def = free_name(pkg, changes, "/xl/pivotCache/pivotCacheDefinition");
    // 次の free_name が同じ番号を返さないよう、先に置いておく（下で中身を入れる）
    changes.insert(def.clone(), Vec::new());
    let rec = free_name(pkg, changes, "/xl/pivotCache/pivotCacheRecords");
    changes.insert(
        rec.clone(),
        format!("{XML_DECL}<pivotCacheRecords xmlns=\"{NS_MAIN}\" xmlns:r=\"{REL}\" count=\"0\"/>")
            .into_bytes(),
    );
    let file = rec.rsplit('/').next().unwrap_or("");
    let rid = link(pkg, changes, &def, "pivotCacheRecords", file)?;
    changes.insert(
        def.clone(),
        format!(
            "{XML_DECL}<pivotCacheDefinition xmlns=\"{NS_MAIN}\" xmlns:r=\"{REL}\" r:id=\"{rid}\" refreshOnLoad=\"1\" createdVersion=\"6\" refreshedVersion=\"6\" minRefreshableVersion=\"3\" recordCount=\"0\"><cacheSource type=\"worksheet\">{source}</cacheSource><cacheFields count=\"0\"/></pivotCacheDefinition>"
        )
        .into_bytes(),
    );
    add_override(pkg, changes, &def, CT_CACHE)?;
    add_override(pkg, changes, &rec, CT_RECORDS)?;
    let real = PivotCache {
        part: def.clone(),
        ..c.clone()
    };
    let items = shared_items(c, now);
    write_cache(pkg, changes, &real, &items, true, Some(&rec))?;

    let file = def.rsplit('/').next().unwrap_or("");
    let rid = link(
        pkg,
        changes,
        WORKBOOK,
        "pivotCacheDefinition",
        &format!("pivotCache/{file}"),
    )?;
    let xml = load(pkg, changes, WORKBOOK)?.ok_or(broken("workbook.xml が無い"))?;
    let (xml, id) = add_book_cache(&xml, &rid)?;
    changes.insert(WORKBOOK.to_string(), xml.into_bytes());
    Ok((def, id))
}

/// workbook.xml に `<pivotCache cacheId r:id>` を足す（`<pivotCaches>` が無ければ CT_Workbook の
/// 並びの位置に作る）。cacheId は今ある最大 +1。
fn add_book_cache(xml: &str, rid: &str) -> Result<(String, u32), SaveError> {
    const AFTER: [&str; 6] = [
        "smartTagPr",
        "smartTagTypes",
        "webPublishing",
        "fileRecoveryPr",
        "webPublishObjects",
        "extLst",
    ];
    let els = elements(xml.as_bytes()).ok_or(broken("workbook.xml を読めない"))?;
    let root = els.first().ok_or(broken("workbook.xml が空"))?;
    let p = root.prefix();
    let id = els
        .iter()
        .filter(|e| e.name() == "pivotCache")
        .filter_map(|e| e.attr("cacheId")?.parse::<u32>().ok())
        .max()
        .map_or(1, |m| m.saturating_add(1));
    let el = format!("<{p}pivotCache xmlns:r=\"{REL}\" cacheId=\"{id}\" r:id=\"{rid}\"/>");
    let edit = match children(&els, root).find(|e| e.name() == "pivotCaches") {
        Some(list) if list.inner.is_empty() => {
            let tag = text(xml, open_tag(list));
            (list.span.clone(), rebuild(&list.qname, tag, &el))
        }
        Some(list) => (list.inner.end..list.inner.end, el),
        None => {
            let el = format!("<{p}pivotCaches>{el}</{p}pivotCaches>");
            let at = children(&els, root)
                .find(|e| AFTER.contains(&e.name()))
                .map_or(root.inner.end, |e| e.span.start);
            (at..at, el)
        }
    };
    Ok((splice(xml, vec![edit]), id))
}

/// 新しい表の骨組み（根の属性・location・スタイル）。location から下は write_table が作る。
fn table_skeleton(t: &PivotTable, cache_id: u32) -> String {
    let l = &t.layout;
    let mut a = format!(" name=\"{}\" cacheId=\"{cache_id}\"", q(&t.name));
    let flags = [
        ("compact", l.compact, true),
        ("compactData", l.compact, true),
        ("outline", l.outline, false),
        ("outlineData", l.outline, false),
        ("rowGrandTotals", l.row_grand_totals, true),
        ("colGrandTotals", l.col_grand_totals, true),
    ];
    for (k, v, default) in flags {
        if v != default {
            a.push_str(&format!(" {k}=\"{}\"", u8::from(v)));
        }
    }
    if t.rows.contains(&AxisField::Values) {
        a.push_str(" dataOnRows=\"1\"");
    }
    let caps = [
        ("rowHeaderCaption", &l.row_header_caption),
        ("colHeaderCaption", &l.col_header_caption),
        ("grandTotalCaption", &l.grand_total_caption),
    ];
    for (k, v) in caps {
        if let Some(v) = v {
            a.push_str(&format!(" {k}=\"{}\"", q(v)));
        }
    }
    // dataCaption は必須（無ければ Excel の日本語版と同じ「値」）
    let dc = l.data_caption.as_deref().unwrap_or("値");
    format!(
        "{XML_DECL}<pivotTableDefinition xmlns=\"{NS_MAIN}\"{a} dataCaption=\"{}\" updatedVersion=\"6\" minRefreshableVersion=\"3\" createdVersion=\"6\" useAutoFormatting=\"1\" itemPrintTitles=\"1\" indent=\"0\"><location ref=\"A1\" firstHeaderRow=\"0\" firstDataRow=\"0\" firstDataCol=\"0\"/><pivotTableStyleInfo name=\"PivotStyleLight16\" showRowHeaders=\"1\" showColHeaders=\"1\" showRowStripes=\"0\" showColStripes=\"0\" showLastColumn=\"1\"/></pivotTableDefinition>",
        q(dc)
    )
}

/// 書き出す共有項目（並べたフィールドだけ。`None` はレコードに値をそのまま書くフィールド）。
struct Shared {
    values: Vec<CacheValue>,
    index: HashMap<Key, u32>,
}

/// フィールドごとの書き出す共有項目。元から並べていた・どれかの表の軸やフィルターに置いた・
/// 隠した項目や並びのあるフィールドは、元の項目の後ろにレコードの新しい値を足して並べる。
/// ほかのフィールド（売上などの数値）はレコードに値をそのまま書く（Excel と同じ）。
fn shared_items(c: &PivotCache, now: &[&PivotTable]) -> Vec<Option<Shared>> {
    let users: Vec<&&PivotTable> = now.iter().filter(|t| t.cache.part == c.part).collect();
    let used = |f: usize| {
        let f32_ = f as u32;
        users.iter().any(|t| {
            t.rows
                .iter()
                .chain(&t.cols)
                .any(|a| *a == AxisField::Field(f32_))
                || t.pages.iter().any(|p| p.field == f32_)
                || t.hidden.get(f).is_some_and(|h| !h.is_empty())
                || t.order.get(f).is_some_and(|o| !o.is_empty())
        })
    };
    c.fields
        .iter()
        .enumerate()
        .map(|(f, field)| {
            if field.items.is_empty() && !used(f) {
                return None;
            }
            let mut s = Shared {
                values: Vec::with_capacity(field.items.len()),
                index: HashMap::new(),
            };
            let mut add = |v: &CacheValue| {
                let k = key(v);
                if !s.index.contains_key(&k) {
                    s.index.insert(k, s.values.len() as u32);
                    s.values.push(v.clone());
                }
            };
            for v in &field.items {
                add(v);
            }
            for r in &c.records {
                if let Some(v) = r.get(f) {
                    add(v);
                }
            }
            Some(s)
        })
        .collect()
}

/// 属性の値（`"` で囲む前提。改行・タブは文字参照にして読み直しで空白にならないように）。
fn q(s: &str) -> String {
    esc(s)
        .replace('"', "&quot;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
        .replace('\t', "&#9;")
}

fn num(n: f64) -> String {
    format!("{}", n + 0.0)
}

/// 共有項目・レコードの値の要素。
fn value_xml(p: &str, v: &CacheValue) -> String {
    match v {
        CacheValue::Missing => format!("<{p}m/>"),
        CacheValue::Number(n) => format!("<{p}n v=\"{}\"/>", num(*n)),
        CacheValue::Text(s) => format!("<{p}s v=\"{}\"/>", q(s)),
        CacheValue::Bool(b) => format!("<{p}b v=\"{}\"/>", u8::from(*b)),
        CacheValue::Error(e) => format!("<{p}e v=\"{}\"/>", q(e)),
        CacheValue::Date(d) => format!("<{p}d v=\"{}\"/>", q(d)),
    }
}

/// `sharedItems`（ECMA-376 Part 1 §18.10.1.90。属性は既定値と違うものだけ書く。Excel の出力と同じ形）。
/// `values` はフィールドのすべての値、`items` は並べる共有項目（`None` なら要素の中を空に）。
fn shared_xml<'a>(
    p: &str,
    values: impl Iterator<Item = &'a CacheValue>,
    items: Option<&[CacheValue]>,
) -> String {
    let (mut s, mut n, mut d, mut b, mut e, mut m) = (false, false, false, false, false, false);
    let (mut int, mut long) = (true, false);
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut dlo, mut dhi): (Option<&str>, Option<&str>) = (None, None);
    for v in values {
        match v {
            CacheValue::Text(t) => {
                s = true;
                long |= t.chars().count() > 255;
            }
            CacheValue::Number(x) => {
                n = true;
                int &= x.fract() == 0.0;
                lo = lo.min(*x);
                hi = hi.max(*x);
            }
            CacheValue::Date(t) => {
                d = true;
                dlo = Some(dlo.map_or(t.as_str(), |a| a.min(t.as_str())));
                dhi = Some(dhi.map_or(t.as_str(), |a| a.max(t.as_str())));
            }
            CacheValue::Bool(_) => b = true,
            CacheValue::Error(_) => e = true,
            CacheValue::Missing => m = true,
        }
    }
    let kinds = [s, n, d, b, e].iter().filter(|x| **x).count();
    let mut a = String::new();
    if !(s || m || b || e) {
        a.push_str(" containsSemiMixedTypes=\"0\"");
    }
    if d && !(s || n || b || e) {
        a.push_str(" containsNonDate=\"0\"");
    }
    if d {
        a.push_str(" containsDate=\"1\"");
    }
    if !s {
        a.push_str(" containsString=\"0\"");
    }
    if m {
        a.push_str(" containsBlank=\"1\"");
    }
    if kinds > 1 {
        a.push_str(" containsMixedTypes=\"1\"");
    }
    if n {
        a.push_str(" containsNumber=\"1\"");
        if int {
            a.push_str(" containsInteger=\"1\"");
        }
        a.push_str(&format!(
            " minValue=\"{}\" maxValue=\"{}\"",
            num(lo),
            num(hi)
        ));
    }
    if let (Some(x), Some(y)) = (dlo, dhi) {
        a.push_str(&format!(" minDate=\"{}\" maxDate=\"{}\"", q(x), q(y)));
    }
    if long {
        a.push_str(" longText=\"1\"");
    }
    match items {
        Some(items) => {
            let body: String = items.iter().map(|v| value_xml(p, v)).collect();
            format!(
                "<{p}sharedItems{a} count=\"{}\">{body}</{p}sharedItems>",
                items.len()
            )
        }
        None => format!("<{p}sharedItems{a}/>"),
    }
}

/// 開始タグ（`<a ...>`・`<a .../>`）から属性 `name` を外す（無ければそのまま）。
fn drop_attr(tag: &str, name: &str) -> String {
    for qc in ['"', '\''] {
        let k = format!("{name}={qc}");
        let mut from = 0;
        while let Some(i) = tag.get(from..).and_then(|t| t.find(&k)).map(|i| from + i) {
            // 前が空白のものだけ（`x:axis` などの別の名前に当てない）
            if tag[..i].ends_with(char::is_whitespace) {
                let a = i + k.len();
                if let Some(e) = tag[a..].find(qc) {
                    return format!("{}{}", tag[..i].trim_end(), &tag[a + e + 1..]);
                }
            }
            from = i + k.len();
        }
    }
    tag.to_string()
}

/// 元の要素の開始タグを `tag` に替え、子を `body` にした要素（`body` が空なら空要素）。
fn rebuild(qname: &str, tag: &str, body: &str) -> String {
    let open = tag.strip_suffix("/>").map_or(tag, str::trim_end);
    let open = open.strip_suffix('>').unwrap_or(open);
    if body.is_empty() {
        format!("{open}/>")
    } else {
        format!("{open}>{body}</{qname}>")
    }
}

fn text(xml: &str, r: std::ops::Range<usize>) -> &str {
    xml.get(r).unwrap_or("")
}

fn broken(why: &'static str) -> SaveError {
    SaveError::Broken(why)
}

/// 名前（大文字小文字を区別しない）で引く。
fn by_name<'a>(els: &[&'a El], name: &str) -> Option<&'a El> {
    let lower = name.to_lowercase();
    els.iter()
        .find(|e| e.attr("name").is_some_and(|n| n.to_lowercase() == lower))
        .copied()
}

fn write_cache(
    pkg: &Package,
    changes: &mut PartChanges,
    c: &PivotCache,
    items: &[Option<Shared>],
    rewrite: bool,
    records: Option<&str>,
) -> Result<(), SaveError> {
    let xml = load(pkg, changes, &c.part)?.ok_or(broken("ピボットのキャッシュが無い"))?;
    let els = elements(xml.as_bytes()).ok_or(broken("ピボットのキャッシュを読めない"))?;
    let root = els.first().ok_or(broken("ピボットのキャッシュが空"))?;
    // shortcut: グループ（日付の月ごとなど）・OLAP は表の <item x> が groupItems などを指し、読み込みの
    // 並び・隠した項目と番号が合わないので、表だけの変更でも書き直さない
    if els
        .iter()
        .any(|e| matches!(e.name(), "fieldGroup" | "cacheHierarchies"))
    {
        return Err(SaveError::Unsupported(
            "グループ化したフィールドのあるピボットテーブルの変更はまだ保存できません",
        ));
    }
    let tag = text(&xml, open_tag(root));
    let mut new_tag = set_attr(tag, "refreshOnLoad", "1");
    if !rewrite {
        if root
            .attr("refreshOnLoad")
            .is_some_and(|v| v == "1" || v == "true")
        {
            return Ok(());
        }
        let out = splice(&xml, vec![(open_tag(root), new_tag)]);
        changes.insert(c.part.clone(), out.into_bytes());
        return Ok(());
    }
    let p = root.prefix();
    let list = children(&els, root)
        .find(|e| e.name() == "cacheFields")
        .ok_or(broken("ピボットのキャッシュにフィールドが無い"))?;
    let orig: Vec<&El> = children(&els, list)
        .filter(|e| e.name() == "cacheField")
        .collect();
    let mut body = String::new();
    // レコードに書くフィールド（計算フィールドは書かない）
    let mut db = Vec::with_capacity(c.fields.len());
    for (f, field) in c.fields.iter().enumerate() {
        let o = by_name(&orig, &field.name);
        if let Some(o) = o.filter(|o| o.attr("databaseField") == Some("0")) {
            body.push_str(text(&xml, o.span.clone()));
            db.push(false);
            continue;
        }
        db.push(true);
        let sh = items.get(f).and_then(Option::as_ref);
        let shared = match sh {
            Some(s) => shared_xml(p, s.values.iter(), Some(&s.values)),
            None => shared_xml(p, c.records.iter().filter_map(|r| r.get(f)), None),
        };
        match o {
            Some(o) => {
                let rest: String = children(&els, o)
                    .filter(|e| e.name() != "sharedItems")
                    .map(|e| text(&xml, e.span.clone()))
                    .collect();
                body.push_str(&rebuild(
                    &o.qname,
                    text(&xml, open_tag(o)),
                    &format!("{shared}{rest}"),
                ));
            }
            None => body.push_str(&format!(
                "<{p}cacheField name=\"{}\" numFmtId=\"0\">{shared}</{p}cacheField>",
                q(&field.name)
            )),
        }
    }
    // 元の範囲から無くなった列のフィールドは Excel の更新で消える。残したまま書くと列と合わない
    if let CacheSource::Range { range, .. } = &c.source
        && let Some((_, c0, _, c1)) = parse_range(range)
        && db.iter().filter(|x| **x).count() != (c1 - c0 + 1) as usize
    {
        return Err(SaveError::Unsupported(
            "元のデータから列が無くなったピボットテーブルの更新はまだ保存できません",
        ));
    }
    let n = c.fields.len();
    let fields = format!("<{p}cacheFields count=\"{n}\">{body}</{p}cacheFields>");
    new_tag = set_attr(&new_tag, "recordCount", &c.records.len().to_string());
    let out = splice(
        &xml,
        vec![(open_tag(root), new_tag), (list.span.clone(), fields)],
    );
    changes.insert(c.part.clone(), out.into_bytes());

    // saveData="0" などでレコードの部品が無ければ書かない。新しいキャッシュの関係はまだ
    // パッケージに無いので、呼ぶ側が部品名を渡す
    let found = rels(pkg, &c.part)
        .into_iter()
        .find(|(_, _, ty)| ty.ends_with("/pivotCacheRecords"))
        .map(|(_, rp, _)| rp);
    let Some(rp) = records.map(str::to_string).or(found) else {
        return Ok(());
    };
    let rx = load(pkg, changes, &rp)?.ok_or(broken("ピボットのレコードが無い"))?;
    let rels_ = elements(rx.as_bytes()).ok_or(broken("ピボットのレコードを読めない"))?;
    let rroot = rels_.first().ok_or(broken("ピボットのレコードが空"))?;
    let rp_ = rroot.prefix();
    let mut recs = String::new();
    for r in &c.records {
        recs.push_str(&format!("<{rp_}r>"));
        for (f, v) in r.iter().enumerate() {
            if !db.get(f).copied().unwrap_or(false) {
                continue;
            }
            match items.get(f).and_then(Option::as_ref) {
                Some(s) => {
                    let x = s
                        .index
                        .get(&key(v))
                        .ok_or(broken("ピボットの共有項目に無い値"))?;
                    recs.push_str(&format!("<{rp_}x v=\"{x}\"/>"));
                }
                None => recs.push_str(&value_xml(rp_, v)),
            }
        }
        recs.push_str(&format!("</{rp_}r>"));
    }
    let tag = set_attr(
        text(&rx, open_tag(rroot)),
        "count",
        &c.records.len().to_string(),
    );
    let out = rebuild(&rroot.qname, &tag, &recs);
    let head = text(&rx, 0..rroot.span.start);
    changes.insert(rp, format!("{head}{out}").into_bytes());
    Ok(())
}

/// 表の要素のうち作り直すもの（CT_pivotTableDefinition の並びで location から dataFields まで）。
const REBUILT: [&str; 8] = [
    "location",
    "pivotFields",
    "rowFields",
    "rowItems",
    "colFields",
    "colItems",
    "pageFields",
    "dataFields",
];

fn subtotal_name(s: &Subtotal) -> &str {
    match s {
        Subtotal::Sum => "sum",
        Subtotal::Count => "count",
        Subtotal::Average => "average",
        Subtotal::Max => "max",
        Subtotal::Min => "min",
        Subtotal::Other(o) => o,
    }
}

fn write_table(
    pkg: &Package,
    changes: &mut PartChanges,
    t: &PivotTable,
    o: &PivotTable,
    items: &[Option<Shared>],
) -> Result<(), SaveError> {
    let xml = load(pkg, changes, &t.part)?.ok_or(broken("ピボットテーブルが無い"))?;
    let els = elements(xml.as_bytes()).ok_or(broken("ピボットテーブルを読めない"))?;
    let root = els.first().ok_or(broken("ピボットテーブルが空"))?;
    let p = root.prefix();
    let top: Vec<&El> = children(&els, root).collect();
    let find = |name: &str| top.iter().find(|e| e.name() == name).copied();
    let location = find("location").ok_or(broken("ピボットテーブルに location が無い"))?;
    let n = t.cache.fields.len();
    // 今のフィールド → 開いた時のフィールドの番号（名前で引く。更新で列の並びが変わる）
    let was: Vec<Option<usize>> = t
        .cache
        .fields
        .iter()
        .map(|f| {
            let lower = f.name.to_lowercase();
            o.cache
                .fields
                .iter()
                .position(|g| g.name.to_lowercase() == lower)
        })
        .collect();
    let moved = n != o.cache.fields.len() || was.iter().enumerate().any(|(i, w)| *w != Some(i));
    // 書式・グラフの書式・ラベルの絞り込みはフィールドと項目の番号で指す
    let on_axis = |x: u32| {
        t.rows
            .iter()
            .chain(&t.cols)
            .any(|a| *a == AxisField::Field(x))
    };
    let filters_ok = find("filters").is_none_or(|fl| {
        !moved
            && els
                .iter()
                .filter(|e| e.name() == "filter" && fl.contains(e))
                .all(|e| {
                    e.attr("fld")
                        .and_then(|x| x.parse().ok())
                        .is_some_and(on_axis)
                })
    });
    let formats = ["formats", "conditionalFormats", "chartFormats"]
        .iter()
        .any(|k| find(k).is_some());
    if !filters_ok || (moved && formats) {
        return Err(SaveError::Unsupported(
            "書式・ラベルの絞り込みのあるピボットテーブルの、列の並びが変わる更新・フィールドの変更はまだ保存できません",
        ));
    }

    // location
    let (r0, c0, r1, c1) = t.location;
    let mut loc = format!(
        "<{p}location ref=\"{}{r0}:{}{r1}\" firstHeaderRow=\"{}\" firstDataRow=\"{}\" firstDataCol=\"{}\"",
        crate::save::col_name(c0),
        crate::save::col_name(c1),
        t.first_header_row,
        t.first_data_row,
        t.first_data_col
    );
    if !t.pages.is_empty() {
        loc.push_str(&format!(
            " rowPageCount=\"{}\" colPageCount=\"1\"",
            t.pages.len()
        ));
    }
    loc.push_str("/>");

    // pivotFields
    let orig_pf: Vec<&El> = find("pivotFields")
        .map(|pf| {
            children(&els, pf)
                .filter(|e| e.name() == "pivotField")
                .collect()
        })
        .unwrap_or_default();
    // 今のフィールド f の元の pivotField の <item> の並び
    let orig_items = |f: usize| {
        let e = was.get(f).copied().flatten().and_then(|j| orig_pf.get(j));
        let list = e.and_then(|e| children(&els, e).find(|c| c.name() == "items"));
        list.into_iter()
            .flat_map(|l| children(&els, l).filter(|c| c.name() == "item"))
    };
    let mut pf = String::new();
    // フィールドごとの <items> の並び（フィルターの item はこの並びの位置）
    let mut lists: Vec<Vec<u32>> = Vec::with_capacity(n);
    for f in 0..n {
        let x = f as u32;
        let axis = if t.rows.contains(&AxisField::Field(x)) {
            Some("axisRow")
        } else if t.cols.contains(&AxisField::Field(x)) {
            Some("axisCol")
        } else if t.pages.iter().any(|pg| pg.field == x) {
            Some("axisPage")
        } else {
            None
        };
        let order = t.order.get(f).map_or(&[][..], Vec::as_slice);
        let hidden = t.hidden.get(f).map_or(&[][..], Vec::as_slice);
        let sh = items.get(f).and_then(Option::as_ref);
        let mut list: Vec<u32> = Vec::new();
        let mut body = String::new();
        if let Some(s) = sh.filter(|_| axis.is_some() || !order.is_empty() || !hidden.is_empty()) {
            let len = s.values.len() as u32;
            for &i in order {
                if i < len && !list.contains(&i) {
                    list.push(i);
                }
            }
            let mut rest: Vec<u32> = (0..len).filter(|i| !list.contains(i)).collect();
            rest.sort_by(|a, b| {
                let v = |i: &u32| s.values.get(*i as usize).unwrap_or(&CacheValue::Missing);
                ascending(v(a), v(b))
            });
            list.extend(rest);
            let sub = t.subtotals.get(f).copied().unwrap_or(true);
            // 小計の関数の行（sumSubtotal などの `<item t="sum"/>`）は元のまま残す
            // shortcut: 項目の sd（折りたたみ）・n（名前の付け直し）は付け直さない（並びが変わりうるため）
            let funcs: Vec<&str> = orig_items(f)
                .filter(|e| e.attr("t").is_some_and(|t| t != "default"))
                .map(|e| text(&xml, e.span.clone()))
                .collect();
            let count = list.len() + funcs.len() + usize::from(sub);
            body.push_str(&format!("<{p}items count=\"{count}\">"));
            for i in &list {
                let h = if hidden.contains(i) { " h=\"1\"" } else { "" };
                body.push_str(&format!("<{p}item x=\"{i}\"{h}/>"));
            }
            body.extend(funcs);
            if sub {
                body.push_str(&format!("<{p}item t=\"default\"/>"));
            }
            body.push_str(&format!("</{p}items>"));
        } else if axis.is_some() {
            // 軸に置いたフィールドは共有項目が要る（shared_items が必ず並べる）
            return Err(broken("ピボットの軸のフィールドに共有項目が無い"));
        }
        let is_data = t.data.iter().any(|d| d.field == x);
        let orig = was.get(f).copied().flatten().and_then(|j| orig_pf.get(j));
        let mut tag = match orig {
            Some(e) => drop_attr(&drop_attr(text(&xml, open_tag(e)), "axis"), "dataField"),
            None => format!("<{p}pivotField showAll=\"0\"/>"),
        };
        if let Some(a) = axis {
            tag = set_attr(&tag, "axis", a);
        }
        if is_data {
            tag = set_attr(&tag, "dataField", "1");
        }
        if let Some(e) = orig {
            let rest: String = children(&els, e)
                .filter(|c| c.name() != "items")
                .map(|c| text(&xml, c.span.clone()))
                .collect();
            body.push_str(&rest);
        }
        let qname = orig.map_or_else(|| format!("{p}pivotField"), |e| e.qname.clone());
        pf.push_str(&rebuild(&qname, &tag, &body));
        lists.push(list);
    }
    let mut block = format!("{loc}<{p}pivotFields count=\"{n}\">{pf}</{p}pivotFields>");

    let axis_xml = |name: &str, a: &[AxisField]| {
        if a.is_empty() {
            return String::new();
        }
        let body: String = a
            .iter()
            .map(|f| match f {
                AxisField::Field(x) => format!("<{p}field x=\"{x}\"/>"),
                AxisField::Values => format!("<{p}field x=\"-2\"/>"),
            })
            .collect();
        format!("<{p}{name} count=\"{}\">{body}</{p}{name}>", a.len())
    };
    block.push_str(&axis_xml("rowFields", &t.rows));
    block.push_str(&axis_xml("colFields", &t.cols));

    if !t.pages.is_empty() {
        block.push_str(&format!("<{p}pageFields count=\"{}\">", t.pages.len()));
        for pg in &t.pages {
            let item = match pg.item {
                Some(x) => {
                    let list = lists.get(pg.field as usize).map_or(&[][..], Vec::as_slice);
                    let at = list
                        .iter()
                        .position(|&i| i == x)
                        .ok_or(broken("ピボットのフィルターの項目が無い"))?;
                    format!(" item=\"{at}\"")
                }
                None => String::new(),
            };
            block.push_str(&format!(
                "<{p}pageField fld=\"{}\"{item} hier=\"-1\"/>",
                pg.field
            ));
        }
        block.push_str(&format!("</{p}pageFields>"));
    }

    if !t.data.is_empty() {
        let orig_df: Vec<&El> = find("dataFields")
            .map(|d| {
                children(&els, d)
                    .filter(|e| e.name() == "dataField")
                    .collect()
            })
            .unwrap_or_default();
        let mut taken = vec![false; orig_df.len()];
        block.push_str(&format!("<{p}dataFields count=\"{}\">", t.data.len()));
        for d in &t.data {
            let hit = orig_df
                .iter()
                .enumerate()
                .position(|(i, e)| !taken[i] && e.attr("name") == Some(d.name.as_str()));
            let sub = subtotal_name(&d.subtotal);
            match hit.and_then(|i| orig_df.get(i).map(|e| (i, e))) {
                Some((i, e)) => {
                    if let Some(s) = taken.get_mut(i) {
                        *s = true;
                    }
                    let tag = set_attr(text(&xml, open_tag(e)), "fld", &d.field.to_string());
                    let tag = set_attr(&tag, "subtotal", sub);
                    block.push_str(&tag);
                    block.push_str(text(&xml, e.inner.start..e.span.end));
                }
                None => block.push_str(&format!(
                    "<{p}dataField name=\"{}\" fld=\"{}\" subtotal=\"{sub}\" baseField=\"0\" baseItem=\"0\"/>",
                    q(&d.name),
                    d.field
                )),
            }
        }
        block.push_str(&format!("</{p}dataFields>"));
    }

    let mut edits = vec![(location.span.clone(), block)];
    for e in &top {
        if e.name() != "location" && REBUILT.contains(&e.name()) {
            edits.push((e.span.clone(), String::new()));
        }
    }
    // 根の属性は変えたものだけ書き換える
    let before = text(&xml, open_tag(root));
    let mut tag = before.to_string();
    // 「Σ 値」の位置（あれば今の列の並びの位置に。値が1つ以下なら外す）
    if root.attr("dataPosition").is_some() {
        tag = match t.cols.iter().position(|a| *a == AxisField::Values) {
            Some(i) => set_attr(&tag, "dataPosition", &i.to_string()),
            None => drop_attr(&tag, "dataPosition"),
        };
    }
    for (k, v, was) in [
        (
            "rowGrandTotals",
            t.layout.row_grand_totals,
            o.layout.row_grand_totals,
        ),
        (
            "colGrandTotals",
            t.layout.col_grand_totals,
            o.layout.col_grand_totals,
        ),
    ] {
        if v != was {
            tag = set_attr(&tag, k, if v { "1" } else { "0" });
        }
    }
    if tag != before {
        edits.push((open_tag(root), tag));
    }
    changes.insert(t.part.clone(), splice(&xml, edits).into_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pivot_book_cache_goes_into_the_schema_order() {
        let r = format!("xmlns:r=\"{REL}\" ");
        let add = |xml: &str| add_book_cache(xml, "rId9").map(|(x, id)| (x.replace(&r, ""), id));
        // 無ければ extLst の前に作る。cacheId は 1 から
        assert_eq!(
            add("<x:workbook><x:sheets/><x:extLst/></x:workbook>").ok(),
            Some((
                r#"<x:workbook><x:sheets/><x:pivotCaches><x:pivotCache cacheId="1" r:id="rId9"/></x:pivotCaches><x:extLst/></x:workbook>"#.into(),
                1
            ))
        );
        // 後ろに置く要素が無ければ根の終わりに
        assert_eq!(
            add("<workbook><sheets/></workbook>").ok(),
            Some((
                r#"<workbook><sheets/><pivotCaches><pivotCache cacheId="1" r:id="rId9"/></pivotCaches></workbook>"#.into(),
                1
            ))
        );
        // あれば最大 +1 を最後に足す（番号の並びに穴があっても重ねない）
        assert_eq!(
            add(r#"<workbook><pivotCaches><pivotCache cacheId="7" r:id="a"/><pivotCache cacheId="3" r:id="b"/></pivotCaches></workbook>"#).ok(),
            Some((
                r#"<workbook><pivotCaches><pivotCache cacheId="7" r:id="a"/><pivotCache cacheId="3" r:id="b"/><pivotCache cacheId="8" r:id="rId9"/></pivotCaches></workbook>"#.into(),
                8
            ))
        );
        // 空要素の <pivotCaches/> は開いて中に
        assert_eq!(
            add("<workbook><pivotCaches/></workbook>").ok(),
            Some((
                r#"<workbook><pivotCaches><pivotCache cacheId="1" r:id="rId9"/></pivotCaches></workbook>"#.into(),
                1
            ))
        );
    }

    #[test]
    fn pivot_new_table_skeleton_writes_only_non_default_layout() {
        let c = std::sync::Arc::new(PivotCache {
            part: String::new(),
            source: CacheSource::Other(String::new()),
            fields: Vec::new(),
            records: Vec::new(),
        });
        let mut t = PivotTable {
            part: String::new(),
            name: "P&1".into(),
            location: (1, 1, 1, 1),
            first_header_row: 0,
            first_data_row: 0,
            first_data_col: 0,
            rows: vec![AxisField::Values],
            cols: Vec::new(),
            pages: Vec::new(),
            data: Vec::new(),
            hidden: Vec::new(),
            order: Vec::new(),
            subtotals: Vec::new(),
            layout: Default::default(),
            cache: c,
        };
        let head = |t: &PivotTable| {
            let x = table_skeleton(t, 4);
            let a = x.find(" name=").unwrap_or(0);
            let b = x.find(" updatedVersion").unwrap_or(0);
            x[a..b].to_string()
        };
        assert_eq!(
            head(&t),
            r#" name="P&amp;1" cacheId="4" dataOnRows="1" dataCaption="値""#
        );
        t.rows.clear();
        t.layout.compact = false;
        t.layout.outline = true;
        t.layout.col_grand_totals = false;
        t.layout.data_caption = Some("Values".into());
        assert_eq!(
            head(&t),
            r#" name="P&amp;1" cacheId="4" compact="0" compactData="0" outline="1" outlineData="1" colGrandTotals="0" dataCaption="Values""#
        );
    }

    #[test]
    fn pivot_drop_attr_only_whole_names() {
        assert_eq!(drop_attr(r#"<a x="1" y="2"/>"#, "x"), r#"<a y="2"/>"#);
        assert_eq!(drop_attr(r#"<a x="1" y='2'>"#, "y"), r#"<a x="1">"#);
        // 前が空白でない名前（dataField に対する x:dataField）には当てない
        assert_eq!(
            drop_attr(r#"<a x:axis="1" b="2"/>"#, "axis"),
            r#"<a x:axis="1" b="2"/>"#
        );
        assert_eq!(drop_attr(r#"<a b="2"/>"#, "axis"), r#"<a b="2"/>"#);
    }

    #[test]
    fn pivot_shared_items_attributes_follow_the_values() {
        let t = |s: &str| CacheValue::Text(s.into());
        let n = CacheValue::Number;
        let x = |v: &[CacheValue]| shared_xml("", v.iter(), None);
        assert_eq!(x(&[t("a"), t("b")]), "<sharedItems/>");
        assert_eq!(
            x(&[n(1.0), n(5.0)]),
            r#"<sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" containsInteger="1" minValue="1" maxValue="5"/>"#
        );
        assert_eq!(
            x(&[n(-0.5), CacheValue::Missing]),
            r#"<sharedItems containsString="0" containsBlank="1" containsNumber="1" minValue="-0.5" maxValue="-0.5"/>"#
        );
        assert_eq!(
            x(&[t("a"), n(2.0)]),
            r#"<sharedItems containsMixedTypes="1" containsNumber="1" containsInteger="1" minValue="2" maxValue="2"/>"#
        );
        let d = |s: &str| CacheValue::Date(s.into());
        assert_eq!(
            x(&[d("2024-02-01T00:00:00"), d("2024-01-01T00:00:00")]),
            r#"<sharedItems containsSemiMixedTypes="0" containsNonDate="0" containsDate="1" containsString="0" minDate="2024-01-01T00:00:00" maxDate="2024-02-01T00:00:00"/>"#
        );
        // 255 字ちょうどは長い文字でない、256 字は長い文字
        assert_eq!(x(&[t(&"a".repeat(255))]), "<sharedItems/>");
        assert_eq!(x(&[t(&"a".repeat(256))]), r#"<sharedItems longText="1"/>"#);
        let items = [
            t("x\"<&\n"),
            CacheValue::Bool(true),
            CacheValue::Error("#N/A".into()),
        ];
        assert_eq!(
            shared_xml("x:", items.iter(), Some(&items)),
            r##"<x:sharedItems containsMixedTypes="1" count="3"><x:s v="x&quot;&lt;&amp;&#10;"/><x:b v="1"/><x:e v="#N/A"/></x:sharedItems>"##
        );
    }

    // ---- SH-M5-1m-i: mutants の missed を値で捕まえる ----

    use crate::pivot::{DataField, PageField};
    use crate::{Edit, PivotDest};
    use ppew_core::package::{Limits, open_package_bytes};
    use std::sync::Arc;

    const CACHE: &str = "/xl/pivotCache/pivotCacheDefinition1.xml";
    const CACHE2: &str = "/xl/pivotCache/pivotCacheDefinition2.xml";
    const T2: &str = "/xl/pivotTables/pivotTable2.xml";

    fn fixture() -> Vec<u8> {
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/pivot_basic.xlsx"
        ))
        .unwrap()
    }

    fn part(bytes: &[u8], name: &str) -> String {
        let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).unwrap();
        String::from_utf8(pkg.read_part(name).unwrap()).unwrap()
    }

    /// 部品 `name` の `from` を `to` に替えた .xlsx。
    fn edited(bytes: &[u8], name: &str, from: &str, to: &str) -> Vec<u8> {
        let xml = part(bytes, name);
        assert!(xml.contains(from), "{from}");
        let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).unwrap();
        let mut ch = PartChanges::new();
        ch.insert(name.to_string(), xml.replacen(from, to, 1).into_bytes());
        ppew_ooxml::save_with_changes_to_vec(&pkg, &ch).unwrap()
    }

    fn data(name: &str, field: u32, subtotal: Subtotal) -> DataField {
        DataField {
            name: name.into(),
            field,
            subtotal,
        }
    }

    /// Data の `c0` 列目から D6 までの表（行=最初の列・値=Sales の合計）を Data!F3 に作る。
    fn add_pivot(c0: i32) -> Edit {
        Edit::AddPivot {
            source_sheet: 0,
            source: (1, c0, 6, 4),
            dest: PivotDest::Cell {
                sheet: 0,
                row: 3,
                col: 6,
            },
            rows: vec![AxisField::Field(0)],
            cols: vec![],
            pages: vec![],
            data: vec![data("S", (3 - c0) as u32, Subtotal::Sum)],
        }
    }

    /// 見本の表2の XML を `edits` で替え、表を `change` で変えて write_table で書いた XML。
    fn table2(
        edits: &[(&str, &str)],
        change: impl FnOnce(&mut PivotTable),
    ) -> Result<String, SaveError> {
        let mut bytes = fixture();
        for (from, to) in edits {
            bytes = edited(&bytes, T2, from, to);
        }
        let wb = crate::open_xlsx_bytes(&bytes).unwrap();
        let o = wb.pivots(1)[1].clone();
        let mut t = o.clone();
        change(&mut t);
        let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
        let mut ch = PartChanges::new();
        let items = shared_items(&t.cache, &[&t]);
        write_table(&pkg, &mut ch, &t, &o, &items)?;
        Ok(String::from_utf8(ch.get(T2).cloned().unwrap_or_default()).unwrap())
    }

    fn unsupported(r: Result<String, SaveError>) -> &'static str {
        match r {
            Err(SaveError::Unsupported(m)) => m,
            other => panic!("断るはず: {other:?}"),
        }
    }

    #[test]
    fn pivot_drop_attr_skips_a_prefixed_name_and_finds_the_next() {
        assert_eq!(
            drop_attr(r#"<a x:axis="1" axis="2"/>"#, "axis"),
            r#"<a x:axis="1"/>"#
        );
    }

    #[test]
    fn pivot_shared_items_date_or_blank_with_other_kinds() {
        let x = |v: &[CacheValue]| shared_xml("", v.iter(), None);
        let d = CacheValue::Date("2024-01-01T00:00:00".into());
        let dd = r#"minDate="2024-01-01T00:00:00" maxDate="2024-01-01T00:00:00""#;
        assert_eq!(
            x(&[CacheValue::Error("#N/A".into())]),
            r#"<sharedItems containsString="0"/>"#
        );
        assert_eq!(
            x(&[CacheValue::Missing]),
            r#"<sharedItems containsString="0" containsBlank="1"/>"#
        );
        assert_eq!(
            x(&[d.clone(), CacheValue::Number(3.0)]),
            format!(
                r#"<sharedItems containsSemiMixedTypes="0" containsDate="1" containsString="0" containsMixedTypes="1" containsNumber="1" containsInteger="1" minValue="3" maxValue="3" {dd}/>"#
            )
        );
        for other in [CacheValue::Bool(true), CacheValue::Error("#N/A".into())] {
            assert_eq!(
                x(&[d.clone(), other]),
                format!(
                    r#"<sharedItems containsDate="1" containsString="0" containsMixedTypes="1" {dd}/>"#
                )
            );
        }
    }

    /// 共有項目の無い数値のフィールド（売上）でも、フィルター・隠した項目・並びのどれか1つで並べる。
    #[test]
    fn pivot_shared_items_for_a_field_used_only_by_page_hidden_or_order() {
        let wb = crate::open_xlsx_bytes(&fixture()).unwrap();
        let o = wb.pivots(1)[1].clone();
        let sales = |t: &PivotTable| {
            shared_items(&t.cache, &[t])
                .get(2)
                .and_then(Option::as_ref)
                .map(|s| s.values.clone())
        };
        assert_eq!(sales(&o), None);
        let all: Vec<CacheValue> = [10.0, 20.0, 30.0, 40.0, 50.0]
            .into_iter()
            .map(CacheValue::Number)
            .collect();
        let mut t = o.clone();
        t.pages = vec![PageField {
            field: 2,
            item: None,
        }];
        assert_eq!(sales(&t), Some(all.clone()), "フィルター");
        let mut t = o.clone();
        t.hidden = vec![vec![], vec![], vec![0]];
        assert_eq!(sales(&t), Some(all.clone()), "隠した項目");
        let mut t = o.clone();
        t.order = vec![vec![], vec![], vec![1, 0]];
        assert_eq!(sales(&t), Some(all), "並び");
    }

    /// 表だけの変更ではキャッシュのバイトを変えない（`refreshOnLoad` が `'1'`・`"true"` でも、
    /// 元データの `sheet` が `'…'` でも）。
    #[test]
    fn pivot_table_only_change_keeps_the_cache_bytes() {
        let cases: [&[(&str, &str)]; 2] = [
            &[
                (r#"refreshOnLoad="1""#, "refreshOnLoad='1'"),
                (r#"sheet="Data""#, "sheet='Data'"),
            ],
            &[(r#"refreshOnLoad="1""#, r#"refreshOnLoad="true""#)],
        ];
        for edits in cases {
            let mut orig = fixture();
            for (from, to) in edits {
                orig = edited(&orig, CACHE, from, to);
            }
            let mut wb = crate::open_xlsx_bytes(&orig).unwrap();
            let d = wb.pivots(1)[1].data.clone();
            wb.apply(Edit::SetPivotFields {
                sheet: 1,
                index: 1,
                rows: vec![AxisField::Field(0)],
                cols: vec![],
                pages: vec![],
                data: d,
            })
            .unwrap();
            let out = crate::save_xlsx_preserving(&orig, &wb).unwrap();
            assert_eq!(part(&out, CACHE), part(&orig, CACHE), "{edits:?}");
            assert_ne!(part(&out, T2), part(&orig, T2), "{edits:?}");
        }
    }

    /// 総計の切り替えは根の属性に書かれ、開き直しても残る。消して出し直せる。
    #[test]
    fn pivot_grand_totals_toggle_saves_and_reopens() {
        let first = fixture();
        let mut wb = crate::open_xlsx_bytes(&first).unwrap();
        wb.apply(add_pivot(1)).unwrap();
        let orig = crate::save_xlsx_preserving(&first, &wb).unwrap();
        let toggle = |bytes: &[u8], show| {
            let mut wb = crate::open_xlsx_bytes(bytes).unwrap();
            wb.apply(Edit::SetPivotGrandTotals {
                sheet: 1,
                index: 1,
                show,
            })
            .unwrap();
            crate::save_xlsx_preserving(bytes, &wb).unwrap()
        };
        let flags = |bytes: &[u8]| {
            let wb = crate::open_xlsx_bytes(bytes).unwrap();
            let l = &wb.pivots(1)[1].layout;
            (l.row_grand_totals, l.col_grand_totals)
        };
        let off = toggle(&orig, false);
        assert_eq!(flags(&off), (false, false));
        assert!(part(&off, T2).contains(r#"rowGrandTotals="0""#));
        assert!(part(&off, T2).contains(r#"colGrandTotals="0""#));
        assert_eq!(part(&off, CACHE), part(&orig, CACHE));
        assert_eq!(flags(&toggle(&off, true)), (true, true));
    }

    /// 元データのシートの名前を変えると、そのシートを指すキャッシュは全部書き換える。
    #[test]
    fn pivot_rename_follows_every_cache_of_the_sheet() {
        let first = fixture();
        let mut wb = crate::open_xlsx_bytes(&first).unwrap();
        wb.apply(add_pivot(1)).unwrap();
        let orig = crate::save_xlsx_preserving(&first, &wb).unwrap();
        let mut wb = crate::open_xlsx_bytes(&orig).unwrap();
        wb.apply(Edit::RenameSheet {
            sheet: 0,
            name: "Src".into(),
        })
        .unwrap();
        let out = crate::save_xlsx_preserving(&orig, &wb).unwrap();
        for c in [CACHE, CACHE2] {
            let x = part(&out, c);
            assert!(x.contains(r#"sheet="Src""#), "{c}: {x}");
        }
    }

    /// 元データが B 列からでも、列の数（3）とレコードに書くフィールドの数が合えば保存できる。
    #[test]
    fn pivot_source_not_from_column_a_is_saved() {
        let orig = fixture();
        let mut wb = crate::open_xlsx_bytes(&orig).unwrap();
        wb.apply(add_pivot(2)).unwrap();
        let out = crate::save_xlsx_preserving(&orig, &wb).unwrap();
        let x = part(&out, CACHE2);
        assert!(x.contains(r#"<cacheFields count="3">"#), "{x}");
    }

    /// 開いた時の表を1つ消した変更は断る（ほかに表が2つ残っていても）。
    #[test]
    fn pivot_removed_table_is_refused_with_two_left() {
        let orig = fixture();
        let mut wb = crate::open_xlsx_bytes(&orig).unwrap();
        wb.apply(add_pivot(1)).unwrap();
        wb.pivots[1].truncate(1);
        match crate::save_xlsx_preserving(&orig, &wb) {
            Err(SaveError::Unsupported(m)) => assert!(m.contains("消す"), "{m}"),
            other => panic!("断るはず: {:?}", other.map(|_| ())),
        }
    }

    const FORMATS: (&str, &str) = (
        "</dataFields>",
        r#"</dataFields><formats count="1"><format><pivotArea type="all"/></format></formats>"#,
    );

    fn filter_on(fld: u32) -> String {
        format!(
            r#"</dataFields><filters count="1"><filter fld="{fld}" type="count" id="1"><autoFilter ref="A1"/></filter></filters>"#
        )
    }

    /// 書式のある表: 列の並びが同じなら書ける、並びが変わる（数は同じ）なら断る。
    #[test]
    fn pivot_formats_refuse_only_a_moved_field_order() {
        assert!(table2(&[FORMATS], |_| {}).is_ok());
        let r = table2(&[FORMATS], |t| {
            let mut c = (*t.cache).clone();
            c.fields.swap(0, 1);
            for r in &mut c.records {
                r.swap(0, 1);
            }
            t.cache = Arc::new(c);
        });
        assert!(unsupported(r).contains("書式"));
    }

    /// ラベルの絞り込み: 軸に置いたフィールド（中に子の要素あり）なら書ける、軸に無いフィールドなら断る。
    #[test]
    fn pivot_label_filter_must_be_on_an_axis() {
        let on_rows = filter_on(1);
        assert!(table2(&[("</dataFields>", on_rows.as_str())], |_| {}).is_ok());
        let off = filter_on(0);
        let r = table2(&[("</dataFields>", off.as_str())], |_| {});
        assert!(unsupported(r).contains("絞り込み"));
    }

    /// 並びの番号は範囲内・重複なしだけを使う（範囲の端ちょうど 2 は外す）。
    #[test]
    fn pivot_order_skips_out_of_range_and_repeated_items() {
        let xml = table2(&[], |t| t.order = vec![vec![], vec![1, 1, 2]]).unwrap();
        assert!(
            xml.contains(r#"<pivotField showAll="0" axis="axisRow"><items count="3"><item x="1"/><item x="0"/><item t="default"/></items></pivotField>"#),
            "{xml}"
        );
    }

    /// 元に無い名前の値は新しい dataField にする（元の要素を名前違いで使わない）。
    #[test]
    fn pivot_new_data_field_name_is_a_new_element() {
        let xml = table2(&[], |t| {
            t.data = vec![data("Max of Sales", 2, Subtotal::Max)];
        })
        .unwrap();
        assert!(
            xml.contains(r#"<dataFields count="1"><dataField name="Max of Sales" fld="2" subtotal="max" baseField="0" baseItem="0"/></dataFields>"#),
            "{xml}"
        );
    }

    /// 「Σ 値」の位置は列の並びでの位置。
    #[test]
    fn pivot_data_position_is_the_values_position_in_cols() {
        let xml = table2(
            &[(
                r#"name="PivotTable2""#,
                r#"name="PivotTable2" dataPosition="0""#,
            )],
            |t| {
                t.cols = vec![AxisField::Field(0), AxisField::Values];
                t.data.push(data("Max of Sales", 2, Subtotal::Max));
            },
        )
        .unwrap();
        assert!(xml.contains(r#"dataPosition="1""#), "{xml}");
    }
}
