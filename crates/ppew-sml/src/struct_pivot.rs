//! 行・列の挿入削除とピボットテーブル。表の置き場所（`location`）と元の範囲（`worksheetSource`）を
//! ずらせるときだけずらし、Excel で壊れる形は `Unsupported` で断る。
//!
//! 通す: 表の外の挿入削除（表ごと動く）、元の範囲の外の挿入削除、元の範囲の行の挿入・データ行の削除。
//! 断る: 表（フィルターの欄を含む）の中を切る・消す、元の範囲の列の挿入・削除（フィールドが合わなくなる）、
//! 見出し行・全データ行の削除、統合（consolidation）の元データ、場所の分からない名前の元データ。
//! 表の書式の `pivotArea` は表の左上からの位置なので動かさない。
//! ピボットを変えた・作った本の挿入削除は pivot/write.rs が断る。

use crate::Workbook;
use crate::chart_save::{elements, load, splice};
use crate::edit::{Structure, map_span};
use crate::pivot::{CacheSource, PivotCache};
use crate::print::parse_range;
use crate::save::SaveError;
use crate::sheet_save::{open_tag, set_attr};
use crate::struct_save::fmt_range;
use ppew_core::package::Package;
use ppew_ooxml::PartChanges;
use std::collections::HashMap;
use std::sync::Arc;

/// 1 始まりの（上の行, 左の列, 下の行, 右の列）。
type Rect = (i32, i32, i32, i32);

const CUT_TABLE: &str = "ピボットテーブルの中を切る行・列の挿入・削除はできません";
const CUT_SOURCE: &str = "ピボットテーブルの元データの列、見出し行、全部のデータ行を変える挿入・削除はまだ保存できません";
const UNKNOWN: &str =
    "ピボットテーブルの置き場所か元データが分からないので、行・列の挿入・削除をまだ保存できません";

fn no(why: &'static str) -> SaveError {
    SaveError::Unsupported(why)
}

/// `ref`（`A1:C5`）を 1 始まりの範囲に。
fn rect(r: &str) -> Option<Rect> {
    let (r0, c0, r1, c1) = parse_range(r)?;
    let i = |v: u32| i32::try_from(v).ok()?.checked_add(1);
    Some((i(r0)?, i(c0)?, i(r1)?, i(c1)?))
}

fn shift((r0, c0, r1, c1): Rect, st: &Structure) -> Option<Rect> {
    if st.cols {
        map_span(st, c0, c1).map(|(a, b)| (r0, a, r1, b))
    } else {
        map_span(st, r0, r1).map(|(a, b)| (a, c0, b, c1))
    }
}

/// 挿入が `a..=b` の内側（`a` の位置は全体が動くだけ）か、削除が少しでも掛かる。
fn cuts(st: &Structure, a: i32, b: i32) -> bool {
    if st.insert {
        a < st.at && st.at <= b
    } else {
        st.at <= b && a < st.at.saturating_add(st.count)
    }
}

/// 表の置き場所を動かす。`pages` はフィルターの欄の数（表の上に1行空けて並び、幅は2列）。
fn shift_table((r0, c0, r1, c1): Rect, pages: i32, st: &Structure) -> Option<Rect> {
    let (top, right) = if pages > 0 {
        ((r0 - 1 - pages).max(1), c1.max(c0 + 1))
    } else {
        (r0, c1)
    };
    let (a, b) = if st.cols { (c0, right) } else { (top, r1) };
    if cuts(st, a, b) {
        return None;
    }
    // 挿入で欄が最後の行・列からはみ出すのも切るのと同じ
    st.map_in_grid(b)?;
    shift((r0, c0, r1, c1), st)
}

/// 元の範囲を動かす。
fn shift_source((r0, c0, r1, c1): Rect, st: &Structure) -> Option<Rect> {
    let ok = if st.cols {
        !cuts(st, c0, c1)
    } else if st.insert {
        true
    } else {
        let end = st.at.saturating_add(st.count) - 1;
        let header = st.at <= r0 && r0 <= end;
        let all_data = st.at <= r0 + 1 && end >= r1;
        !header && !all_data
    };
    ok.then(|| shift((r0, c0, r1, c1), st)).flatten()
}

/// pivotTable の部品の `location` を動かす。
pub(crate) fn shift_pivot_table(xml: &str, st: &Structure) -> Result<String, SaveError> {
    let els = elements(xml.as_bytes()).ok_or(no(UNKNOWN))?;
    let loc = els.iter().find(|e| e.name() == "location");
    let loc = loc.ok_or(no(UNKNOWN))?;
    let old = loc.attr("ref").and_then(rect).ok_or(no(UNKNOWN))?;
    let pages = els.iter().filter(|e| e.name() == "pageField").count();
    let new = shift_table(old, pages as i32, st).ok_or(no(CUT_TABLE))?;
    if new == old {
        return Ok(xml.to_string());
    }
    let r = open_tag(loc);
    let tag = set_attr(xml.get(r.clone()).unwrap_or(""), "ref", &fmt_range(new));
    Ok(splice(xml, vec![(r, tag)]))
}

/// 名前の定義の式 `'シート'!$A$1:$C$5` → （シート名, 範囲）。
fn name_range(formula: &str) -> Option<(String, Rect)> {
    let (sheet, range) = formula.trim_start_matches('=').rsplit_once('!')?;
    let sheet = match sheet.strip_prefix('\'') {
        Some(s) => s.strip_suffix('\'')?.replace("''", "'"),
        None => sheet.to_string(),
    };
    Some((sheet, rect(&range.replace('$', ""))?))
}

/// 全部のピボットのキャッシュの元の範囲を動かす。`orig` は開いた時のブック、`ops` はその番号の操作。
pub(crate) fn patch_sources(
    pkg: &Package,
    orig: &Workbook,
    changes: &mut PartChanges,
    ops: &[Structure],
) -> Result<(), SaveError> {
    if ops.is_empty() {
        return Ok(());
    }
    let names = orig.sheet_names();
    let index = |sheet: &str| {
        let lower = sheet.to_lowercase();
        names.iter().position(|n| n.to_lowercase() == lower)
    };
    // 範囲を、そのシートの操作の順に動かす
    let apply = |sheet: &str, mut r: Rect| -> Result<Rect, SaveError> {
        if let Some(s) = index(sheet) {
            for st in ops.iter().filter(|st| st.sheet as usize == s) {
                r = shift_source(r, st).ok_or(no(CUT_SOURCE))?;
            }
        }
        Ok(r)
    };
    for (_, part, ty) in crate::chart::rels(pkg, "/xl/workbook.xml") {
        if !ty.ends_with("/pivotCacheDefinition") {
            continue;
        }
        let Some(xml) = load(pkg, changes, &part)? else {
            continue;
        };
        let els = elements(xml.as_bytes()).ok_or(no(UNKNOWN))?;
        let kind = els.iter().find(|e| e.name() == "cacheSource");
        let kind = kind.and_then(|e| e.attr("type")).unwrap_or("");
        if kind == "consolidation" {
            return Err(no(UNKNOWN));
        }
        let Some(src) = els.iter().find(|e| e.name() == "worksheetSource") else {
            continue;
        };
        // 別のブックを指す
        if src.attr("id").is_some() {
            continue;
        }
        if let (Some(sheet), Some(old)) = (src.attr("sheet"), src.attr("ref")) {
            let old = rect(old).ok_or(no(UNKNOWN))?;
            let new = apply(sheet, old)?;
            if new != old {
                let r = open_tag(src);
                let tag = set_attr(xml.get(r.clone()).unwrap_or(""), "ref", &fmt_range(new));
                changes.insert(part, splice(&xml, vec![(r, tag)]).into_bytes());
            }
            continue;
        }
        // 名前の定義は patch_names が式を直すので、切らないかだけ見る。テーブル名はテーブルの決まりに任せる
        let name = src.attr("name").ok_or(no(UNKNOWN))?;
        let book = &orig.model.workbook;
        let table = book.tables.keys().any(|t| t.eq_ignore_ascii_case(name));
        let ranges: Vec<_> = book
            .defined_names
            .iter()
            .filter(|d| d.name.eq_ignore_ascii_case(name))
            .map(|d| name_range(&d.formula))
            .collect();
        if ranges.is_empty() && !table {
            return Err(no(UNKNOWN));
        }
        for r in ranges {
            let (sheet, r) = r.ok_or(no(UNKNOWN))?;
            apply(&sheet, r)?;
        }
    }
    Ok(())
}

impl Workbook {
    /// 画面の上のピボット（置き場所・元の範囲）を、開いた時の控えと一緒に動かす（変えていない表は
    /// 「変更なし」のまま）。動かせない形はそのまま残す（保存が断るので、操作は始まらない）。
    pub(crate) fn shift_pivots(&mut self, st: &Structure) {
        let Some(name) = self.sheet_names().get(st.sheet as usize).cloned() else {
            return;
        };
        let lower = name.to_lowercase();
        let here: Vec<String> = self
            .pivots(st.sheet)
            .iter()
            .map(|p| p.part.clone())
            .collect();
        // 同じキャッシュを使う表どうしは、動かした後も同じ Arc
        let mut done: HashMap<*const PivotCache, (Arc<PivotCache>, Arc<PivotCache>)> =
            HashMap::new();
        let now = self.pivots.iter_mut().flatten();
        for t in now.chain(self.history.pivots_open.iter_mut()) {
            if here.contains(&t.part) {
                let pages = t.pages.len() as i32;
                t.location = shift_table(t.location, pages, st).unwrap_or(t.location);
            }
            let CacheSource::Range { sheet, range } = &t.cache.source else {
                continue;
            };
            if sheet.to_lowercase() != lower {
                continue;
            }
            let Some(new) = rect(range).and_then(|r| shift_source(r, st)) else {
                continue;
            };
            let (new, old) = (fmt_range(new), t.cache.clone());
            if new == *range {
                continue;
            }
            let (_, c) = done.entry(Arc::as_ptr(&old)).or_insert_with(|| {
                let mut c = (*old).clone();
                if let CacheSource::Range { range, .. } = &mut c.source {
                    *range = new;
                }
                (old.clone(), Arc::new(c))
            });
            t.cache = c.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(cols: bool, insert: bool, at: i32, count: i32) -> Structure {
        Structure {
            sheet: 0,
            cols,
            insert,
            at,
            count,
        }
    }

    #[test]
    fn struct_pivot_table_cut_edges() {
        // A3:F6 にフィルター1つ（1行目。2行目は空き）
        let t = (3, 1, 6, 6);
        let rows = |insert, at, n| shift_table(t, 1, &st(false, insert, at, n));
        assert_eq!(rows(true, 1, 1), Some((4, 1, 7, 6)));
        assert_eq!(rows(true, 2, 1), None);
        assert_eq!(rows(true, 6, 1), None);
        assert_eq!(rows(true, 7, 1), Some(t));
        assert_eq!(rows(false, 1, 1), None);
        assert_eq!(rows(false, 7, 2), Some(t));
        let cols = |insert, at| shift_table(t, 1, &st(true, insert, at, 1));
        assert_eq!(cols(true, 1), Some((3, 2, 6, 7)));
        assert_eq!(cols(true, 6), None);
        assert_eq!(cols(true, 7), Some(t));
        assert_eq!(cols(false, 6), None);
        assert_eq!(cols(false, 7), Some(t));
    }

    #[test]
    fn struct_pivot_source_cut_edges() {
        let s = (2, 2, 5, 4);
        let rows = |insert, at, n| shift_source(s, &st(false, insert, at, n));
        assert_eq!(rows(true, 3, 2), Some((2, 2, 7, 4)));
        assert_eq!(rows(false, 1, 1), Some((1, 2, 4, 4)));
        assert_eq!(rows(false, 2, 1), None);
        assert_eq!(rows(false, 3, 2), Some((2, 2, 3, 4)));
        assert_eq!(rows(false, 3, 3), None);
        let cols = |insert, at| shift_source(s, &st(true, insert, at, 1));
        assert_eq!(cols(true, 2), Some((2, 3, 5, 5)));
        assert_eq!(cols(true, 3), None);
        assert_eq!(cols(true, 5), Some(s));
        assert_eq!(cols(false, 1), Some((2, 1, 5, 3)));
        assert_eq!(cols(false, 4), None);
    }
}
