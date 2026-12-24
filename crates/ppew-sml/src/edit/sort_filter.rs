//! 範囲の並べ替えとオートフィルター（PLAN sheets M3-T06、AC-015）。
//!
//! IronCalc 0.9.1 にはシートの並べ替え・オートフィルターの API が無い（SORT 関数とテーブルの
//! `<autoFilter>` の読み込みだけ）。並べ替えはセルの書き込みとして貼り付けと同じ `commit_plan` に
//! 渡し（1歩の元に戻す・再計算は最後に1回）、数式の参照のずらしは `moved_formula` を使う。
//! フィルターの状態は PPEW 側に持ち、フィルターで隠した行は手で隠した行（`ws.rows` の hidden）と
//! 分けて持つ（解除しても手の非表示は残る）。画面は `row_heights` で両方を 0 として受け取る。

use super::clipboard::{Shift, Write, intersects, merge_rect};
use super::{CellRange, Done, LAST_COL, LAST_ROW, PASTE_MAX_CELLS, Pos};
use crate::{Value, Workbook, in_grid};
use ironcalc::base::types::Cell;
use quick_xml::Reader;
use quick_xml::events::Event;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

const BAD_RANGE: &str = "範囲が正しくありません";
const MERGED: &str = "結合したセルを含む範囲は並べ替えできません";
const ARRAY: &str = "配列数式を含む範囲は並べ替えできません";
const NO_FILTER: &str = "このシートにはフィルターがありません";
/// 並べ替えのキーの数の上限（Excel と同じ）。
pub const SORT_MAX_KEYS: usize = 64;

/// 並べ替えのキー（列は 1 始まりの絶対の列番号。範囲の中の列）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortKey {
    pub col: i32,
    pub descending: bool,
}

/// 数値の条件。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NumberFilter {
    Eq(f64),
    Ne(f64),
    Gt(f64),
    Ge(f64),
    Lt(f64),
    Le(f64),
    /// 両端を含む（小さい方・大きい方の順でなくてもよい）。
    Between(f64, f64),
}

/// 文字の条件（大文字小文字を区別しない。表示の文字と比べる）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextFilter {
    Equals(String),
    Contains(String),
    BeginsWith(String),
    EndsWith(String),
}

/// 列の条件。
#[derive(Debug, Clone, PartialEq)]
pub enum FilterCond {
    /// 値の選択: 表示の文字が `values` のどれか（大文字小文字を区別しない）か、`blanks` なら空のセル。
    Values { values: Vec<String>, blanks: bool },
    /// 数値の条件。数値でないセルは「等しくない」だけ通る。
    Number(NumberFilter),
    /// 文字の条件。`not` なら否定（「含まない」など）。
    Text { filter: TextFilter, not: bool },
}

/// シートのオートフィルター（1シートに1つ）。
#[derive(Debug, Clone, PartialEq)]
pub struct AutoFilter {
    /// 見出し行（1行目）とデータの範囲。
    pub range: CellRange,
    /// 列（絶対の列番号）ごとの条件。
    pub columns: BTreeMap<i32, FilterCond>,
    /// フィルターで隠している行（手で隠した行は含まない）。
    pub hidden: BTreeSet<i32>,
}

/// 値の型の順（Excel の昇順: 数値 < 文字 < 真偽値 < エラー < 空）。
fn rank(v: &Value) -> u8 {
    match v {
        Value::Number(_) => 0,
        Value::Text(t) if t.is_empty() => 4,
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        Value::Error(_) => 3,
        Value::Empty => 4,
    }
}

/// 並べ替えの比べ方。空は昇順でも降順でも最後。文字は大文字小文字を区別しない。
// shortcut: 文字はコードポイント順（日本語の読みの順は Excel と違うことがある）。合わせるなら
// Excel の照合表を持つ。
fn compare(a: &Value, b: &Value, descending: bool) -> Ordering {
    let (ra, rb) = (rank(a), rank(b));
    if ra == 4 || rb == 4 {
        return ra.cmp(&rb);
    }
    let o = match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.total_cmp(y),
        (Value::Text(x), Value::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        _ => ra.cmp(&rb),
    };
    if descending { o.reverse() } else { o }
}

impl NumberFilter {
    fn test(&self, v: &Value) -> bool {
        let Value::Number(n) = v else {
            return matches!(self, NumberFilter::Ne(_));
        };
        let n = *n;
        match *self {
            NumberFilter::Eq(x) => n == x,
            NumberFilter::Ne(x) => n != x,
            NumberFilter::Gt(x) => n > x,
            NumberFilter::Ge(x) => n >= x,
            NumberFilter::Lt(x) => n < x,
            NumberFilter::Le(x) => n <= x,
            NumberFilter::Between(a, b) => a.min(b) <= n && n <= a.max(b),
        }
    }
}

impl FilterCond {
    /// セルの値 `v` と表示の文字 `text` が条件に合うか。
    fn test(&self, v: &Value, text: &str) -> bool {
        let blank = rank(v) == 4;
        let low = text.to_lowercase();
        match self {
            FilterCond::Values { values, blanks } => {
                if blank {
                    *blanks
                } else {
                    values.iter().any(|x| x.to_lowercase() == low)
                }
            }
            FilterCond::Number(f) => f.test(v),
            FilterCond::Text { filter, not } => {
                let hit = match filter {
                    TextFilter::Equals(s) => low == s.to_lowercase(),
                    TextFilter::Contains(s) => low.contains(&s.to_lowercase()),
                    TextFilter::BeginsWith(s) => low.starts_with(&s.to_lowercase()),
                    TextFilter::EndsWith(s) => low.ends_with(&s.to_lowercase()),
                };
                hit != *not
            }
        }
    }

    fn check(&self) -> Result<(), String> {
        if let FilterCond::Number(f) = self {
            let ok = match *f {
                NumberFilter::Between(a, b) => a.is_finite() && b.is_finite(),
                NumberFilter::Eq(x)
                | NumberFilter::Ne(x)
                | NumberFilter::Gt(x)
                | NumberFilter::Ge(x)
                | NumberFilter::Lt(x)
                | NumberFilter::Le(x) => x.is_finite(),
            };
            if !ok {
                return Err("数値の条件に数値を入れてください".to_string());
            }
        }
        Ok(())
    }
}

fn valid(r: CellRange) -> bool {
    in_grid(r.0, r.1) && in_grid(r.2, r.3) && r.0 <= r.2 && r.1 <= r.3
}

impl Workbook {
    /// シートのオートフィルター（無ければ `None`）。
    pub fn auto_filter(&self, sheet: u32) -> Option<&AutoFilter> {
        self.history.filters.get(&sheet)
    }

    /// フィルターで隠している行か（1 始まり）。
    pub(crate) fn filter_hidden(&self, sheet: u32, row: i32) -> bool {
        self.history
            .filters
            .get(&sheet)
            .is_some_and(|f| f.hidden.contains(&row))
    }

    /// フィルターの値の選択の一覧: 列 `col` のデータ行の表示の文字（重複なし。大文字小文字を区別
    /// せず最初のもの）を並べ替えと同じ順で返し、空のセルがあるかも返す。他の列の条件で隠れる行は
    /// 数えない（Excel と同じ）。フィルターが無い・範囲の外の列なら空。
    pub fn filter_values(&self, sheet: u32, col: i32) -> (Vec<String>, bool) {
        let Some(f) = self.history.filters.get(&sheet) else {
            return (Vec::new(), false);
        };
        if !(f.range.1..=f.range.3).contains(&col) {
            return (Vec::new(), false);
        }
        let mut seen = BTreeSet::new();
        let mut list: Vec<(Value, String)> = Vec::new();
        let mut blanks = false;
        for r in self.data_rows(sheet, f.range) {
            let others = f
                .columns
                .iter()
                .filter(|(c, _)| **c != col)
                .all(|(c, cond)| self.passes(sheet, r, *c, cond));
            if !others {
                continue;
            }
            let v = self.typed_value(sheet, r, col);
            if rank(&v) == 4 {
                blanks = true;
                continue;
            }
            let t = self.cell_text(sheet, r, col);
            if seen.insert(t.to_lowercase()) {
                list.push((v, t));
            }
        }
        list.sort_by(|a, b| compare(&a.0, &b.0, false));
        (list.into_iter().map(|x| x.1).collect(), blanks)
    }

    fn passes(&self, sheet: u32, r: i32, c: i32, cond: &FilterCond) -> bool {
        cond.test(&self.typed_value(sheet, r, c), &self.cell_text(sheet, r, c))
    }

    /// 範囲の見出しの下の行（使用範囲の最後の行で切る）。
    fn data_rows(&self, sheet: u32, range: CellRange) -> std::ops::RangeInclusive<i32> {
        let last = range.2.min(self.sheet_dims(sheet).0);
        range.0 + 1..=last
    }

    /// 手で隠した行とフィルターで隠した行。
    fn hidden_rows(&self, sheet: u32) -> BTreeSet<i32> {
        let mut out: BTreeSet<i32> = self
            .model
            .workbook
            .worksheet(sheet)
            .map(|ws| ws.rows.iter().filter(|r| r.hidden).map(|r| r.r).collect())
            .unwrap_or_default();
        if let Some(f) = self.history.filters.get(&sheet) {
            out.extend(f.hidden.iter().copied());
        }
        out
    }

    /// 範囲の並べ替え（`Edit::Sort`）を当てる。隠れた行（手で・フィルターで）は動かさず、見えて
    /// いる行だけを並べ替えて見えている行の位置へ置く（Excel と同じ）。
    pub(super) fn run_sort(
        &mut self,
        sheet: u32,
        range: CellRange,
        keys: &[SortKey],
        header: bool,
    ) -> Result<Done, String> {
        if !valid(range) {
            return Err(BAD_RANGE.to_string());
        }
        if keys.is_empty() || keys.len() > SORT_MAX_KEYS {
            return Err(format!(
                "並べ替えのキーは 1〜{SORT_MAX_KEYS} 個にしてください"
            ));
        }
        if keys.iter().any(|k| !(range.1..=range.3).contains(&k.col)) {
            return Err("並べ替えのキーの列が範囲の外です".to_string());
        }
        let ws = self.model.workbook.worksheet(sheet)?;
        let top = if header { range.0 + 1 } else { range.0 };
        let (last_row, last_col) = self.sheet_dims(sheet);
        let bottom = range.2.min(last_row);
        // 行全体を選んでも使用範囲の右で切る
        let range = (
            range.0,
            range.1,
            range.2,
            range.3.min(last_col).max(range.1),
        );
        if top > bottom {
            return Ok((Vec::new(), None));
        }
        let body = (top, range.1, bottom, range.3);
        if ws
            .merged_cells
            .iter()
            .any(|m| intersects(merge_rect(m), body))
        {
            return Err(MERGED.to_string());
        }
        for (_, r, c) in self.cells_in(sheet, body)? {
            if matches!(
                ws.cell(r, c).as_deref(),
                Some(Cell::ArrayFormula { .. } | Cell::SpillCell { .. })
            ) {
                return Err(ARRAY.to_string());
            }
        }
        let hidden = self.hidden_rows(sheet);
        let rows: Vec<i32> = (top..=bottom).filter(|r| !hidden.contains(r)).collect();
        if (rows.len() as u64).saturating_mul((range.3 - range.1 + 1) as u64) > PASTE_MAX_CELLS {
            return Err("並べ替える範囲が広すぎます".to_string());
        }
        let vals: Vec<Vec<Value>> = rows
            .iter()
            .map(|r| {
                keys.iter()
                    .map(|k| self.typed_value(sheet, *r, k.col))
                    .collect()
            })
            .collect();
        let mut order: Vec<usize> = (0..rows.len()).collect();
        // sort_by は安定（同じ値は元の順のまま）
        order.sort_by(|&a, &b| {
            keys.iter()
                .enumerate()
                .map(|(i, k)| compare(&vals[a][i], &vals[b][i], k.descending))
                .find(|o| o.is_ne())
                .unwrap_or(Ordering::Equal)
        });
        let names: Vec<String> = self
            .model
            .workbook
            .worksheets
            .iter()
            .map(|w| w.get_name())
            .collect();
        let mut plan: BTreeMap<Pos, Write> = BTreeMap::new();
        for (i, &src) in order.iter().enumerate() {
            let (sr, dr) = (rows[src], rows[i]);
            if sr == dr {
                continue;
            }
            for c in range.1..=range.3 {
                let frozen = self.frozen.get(&(sheet, sr, c)).cloned();
                let write = match ws.cell(sr, c).map(std::borrow::Cow::into_owned) {
                    Some(Cell::CellFormula { f, s, .. }) => Write::Formula(
                        self.moved_formula(
                            sheet,
                            f,
                            (sheet, sr, c),
                            (sheet, dr, c),
                            Shift::Copy,
                            &names,
                        )?,
                        s,
                        frozen,
                    ),
                    Some(cell) => Write::Cell(cell, frozen),
                    // mutants: equivalent — 空の行き先を Remove しても空のままで、commit_plan が変わらないセルとして控えから外す
                    None if ws.cell(dr, c).is_none() => continue,
                    None => Write::Remove,
                };
                plan.insert((sheet, dr, c), write);
            }
        }
        self.commit_plan(plan, None)
    }

    /// フィルターの操作（設定・解除・列の条件）を当てる。元に戻すはシートの控え（行の非表示と
    /// フィルター）で入れ替える。
    pub(super) fn run_filter(&mut self, edit: &super::Edit) -> Result<Done, String> {
        use super::Edit;
        let sheet = match edit {
            Edit::SetAutoFilter { sheet, .. }
            | Edit::ClearAutoFilter { sheet }
            | Edit::SetFilterColumn { sheet, .. } => *sheet,
            _ => return Err("この操作はここでは扱えません".to_string()),
        };
        self.model.workbook.worksheet(sheet)?;
        let snap = self.snap(sheet)?;
        let new = match edit {
            Edit::SetAutoFilter { range, .. } => {
                if !valid(*range) {
                    return Err(BAD_RANGE.to_string());
                }
                Some(AutoFilter {
                    range: *range,
                    columns: BTreeMap::new(),
                    hidden: BTreeSet::new(),
                })
            }
            // mutants: equivalent — 腕を消しても `_ => None` に落ち、フィルターが無ければ下の new == snap.filter で同じく何もせず返る
            Edit::ClearAutoFilter { .. } => {
                if snap.filter.is_none() {
                    return Ok((Vec::new(), None));
                }
                None
            }
            Edit::SetFilterColumn { col, cond, .. } => {
                let mut f = snap.filter.clone().ok_or_else(|| NO_FILTER.to_string())?;
                if !(f.range.1..=f.range.3).contains(col) {
                    return Err("フィルターの範囲の外の列です".to_string());
                }
                match cond {
                    Some(c) => {
                        c.check()?;
                        f.columns.insert(*col, c.clone());
                    }
                    None => {
                        f.columns.remove(col);
                    }
                }
                Some(f)
            }
            _ => None,
        };
        // 前のフィルターで隠した行を戻してから、条件に合わない行を隠し直す
        self.history.filters.remove(&sheet);
        let mut manual = self.hidden_rows(sheet);
        if let Some(old) = &snap.filter {
            manual.retain(|r| !old.hidden.contains(r));
        }
        let new = new.map(|mut f| {
            f.hidden = self
                .data_rows(sheet, f.range)
                .filter(|r| !manual.contains(r))
                .filter(|r| {
                    !f.columns
                        .iter()
                        .all(|(c, cond)| self.passes(sheet, *r, *c, cond))
                })
                .collect();
            f
        });
        if new.as_ref() == snap.filter.as_ref() {
            if let Some(f) = new {
                self.history.filters.insert(sheet, f);
            }
            return Ok((Vec::new(), None));
        }
        // 読み込んだファイルでフィルターが隠していた行は ws.rows でも隠れているので戻す
        if let Some(old) = &snap.filter {
            let ws = self.model.workbook.worksheet_mut(sheet)?;
            for r in ws.rows.iter_mut().filter(|r| old.hidden.contains(&r.r)) {
                r.hidden = false;
            }
        }
        if let Some(f) = new {
            self.history.filters.insert(sheet, f);
        }
        if self.recalculate().is_err() {
            self.swap_snap(sheet, snap)?;
            return Err(super::CALC_FAILED.to_string());
        }
        Ok((Vec::new(), Some((sheet, snap))))
    }

    /// フィルターが開いた時と違うシート（保存で `<autoFilter>` と隠した行を書く）。
    pub(crate) fn filter_changed_sheets(&self) -> Vec<u32> {
        let (now, open) = (&self.history.filters, &self.history.filters_open);
        let mut out: Vec<u32> = now.keys().chain(open.keys()).copied().collect();
        out.sort_unstable();
        out.dedup();
        out.retain(|sh| now.get(sh) != open.get(sh));
        out
    }

    /// 読み込み時に、各シートの XML の `<autoFilter>` を読む。読めない列の条件は無視する（保存は
    /// 元の XML のまま）。条件のあるフィルターの範囲で隠れている行は、フィルターで隠した行とする。
    pub(crate) fn read_auto_filters(&mut self, pkg: &ppew_core::package::Package) {
        let Ok(paths) = crate::save::sheet_paths(pkg) else {
            return;
        };
        for (i, p) in paths.iter().enumerate() {
            let Some((range, columns, any)) = pkg.read_xml_part(p).ok().and_then(|b| parse(&b))
            else {
                continue;
            };
            let sheet = i as u32;
            let mut f = AutoFilter {
                range,
                columns,
                hidden: BTreeSet::new(),
            };
            if any && let Ok(ws) = self.model.workbook.worksheet(sheet) {
                // ws.rows の hidden は残す（IronCalc の SUBTOTAL(109,…) が見るので、開いただけで
                // 計算結果が変わらないように）。解除・条件の変更のときに表示へ戻す
                f.hidden = ws
                    .rows
                    .iter()
                    .filter(|row| row.hidden && row.r > range.0 && row.r <= range.2)
                    .map(|row| row.r)
                    .collect();
            }
            self.history.filters.insert(sheet, f);
        }
        self.history.filters_open = self.history.filters.clone();
    }
}

/// シートの XML の、シート直下の `<autoFilter>`（範囲・読めた列の条件・条件の列があるか）。
pub(crate) fn parse(xml: &[u8]) -> Option<(CellRange, BTreeMap<i32, FilterCond>, bool)> {
    use crate::print::{attrs, get, mentions};
    if !mentions(xml, "autoFilter") {
        return None;
    }
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let mut range: Option<CellRange> = None;
    let mut columns = BTreeMap::new();
    let mut any = false;
    // 読んでいる列（列番号, 値の一覧, 空を含むか, カスタムの条件, かつ, 読めない形があるか）
    type Col = (
        i32,
        Vec<String>,
        bool,
        Vec<(String, String)>,
        bool,
        bool,
        bool,
    );
    let mut cur: Option<Col> = None;
    loop {
        let ev = match r.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(ev) => ev,
        };
        let (start, empty) = match &ev {
            Event::Start(e) => (Some(e.clone()), false),
            Event::Empty(e) => (Some(e.clone()), true),
            _ => (None, false),
        };
        if let Some(e) = start {
            let name = e.local_name();
            let name = name.as_ref();
            // 属性は autoFilter とその中でだけ読む
            let a = match range.is_some() || name == b"autoFilter" {
                true => attrs(&e),
                false => Vec::new(),
            };
            // シート直下（深さ1）の autoFilter とその中だけ見る（customSheetView の中は見ない）
            if depth == 1 && name == b"autoFilter" {
                // 外から来た数なので、シートの外・桁あふれは読まない
                let one = |x: u32| i32::try_from(x).ok()?.checked_add(1);
                range = get(&a, "ref")
                    .and_then(crate::print::parse_range)
                    .and_then(|(r0, c0, r1, c1)| Some((one(r0)?, one(c0)?, one(r1)?, one(c1)?)))
                    .filter(|r| valid(*r));
                if range.is_none() || empty {
                    break;
                }
            } else if let Some(rg) = range.filter(|_| depth >= 2) {
                match name {
                    b"filterColumn" if depth == 2 => {
                        any = true;
                        cur = get(&a, "colId")
                            .and_then(|v| v.parse::<i32>().ok())
                            .filter(|id| (0..=rg.3 - rg.1).contains(id))
                            .map(|id| {
                                (
                                    rg.1 + id,
                                    Vec::new(),
                                    false,
                                    Vec::new(),
                                    false,
                                    false,
                                    false,
                                )
                            });
                    }
                    b"filters" => {
                        if let Some(c) = cur.as_mut() {
                            c.2 = matches!(get(&a, "blank"), Some("1" | "true"));
                            c.6 = true;
                        }
                    }
                    b"filter" => {
                        if let (Some(c), Some(v)) = (cur.as_mut(), get(&a, "val")) {
                            c.1.push(v.to_string());
                        }
                    }
                    b"customFilters" => {
                        if let Some(c) = cur.as_mut() {
                            c.4 = matches!(get(&a, "and"), Some("1" | "true"));
                        }
                    }
                    b"customFilter" => {
                        if let Some(c) = cur.as_mut() {
                            let op = get(&a, "operator").unwrap_or("equal").to_string();
                            c.3.push((op, get(&a, "val").unwrap_or("").to_string()));
                        }
                    }
                    _ => {
                        if let Some(c) = cur.as_mut() {
                            c.5 = true;
                        }
                    }
                }
            }
            if !empty {
                depth += 1;
            }
        } else if let Event::End(e) = &ev {
            depth = depth.saturating_sub(1);
            if e.local_name().as_ref() == b"filterColumn"
                && let Some((col, vals, blanks, custom, and, bad, plain)) = cur.take()
                && !bad
            {
                let cond = if plain && custom.is_empty() {
                    Some(FilterCond::Values {
                        values: vals,
                        blanks,
                    })
                } else if !plain {
                    custom_cond(&custom, and)
                } else {
                    None
                };
                if let Some(c) = cond {
                    columns.insert(col, c);
                }
            }
            if depth == 1 && e.local_name().as_ref() == b"autoFilter" {
                break;
            }
        }
        buf.clear();
    }
    range.map(|rg| (rg, columns, any))
}

/// `<customFilter>` の1〜2個を条件にする。読めない組み合わせは `None`。
fn custom_cond(custom: &[(String, String)], and: bool) -> Option<FilterCond> {
    let num = |v: &str| v.parse::<f64>().ok().filter(|x| x.is_finite());
    match custom {
        [(op, v)] => {
            if let Some(x) = num(v) {
                let f = match op.as_str() {
                    "equal" => NumberFilter::Eq(x),
                    "notEqual" => NumberFilter::Ne(x),
                    "greaterThan" => NumberFilter::Gt(x),
                    "greaterThanOrEqual" => NumberFilter::Ge(x),
                    "lessThan" => NumberFilter::Lt(x),
                    "lessThanOrEqual" => NumberFilter::Le(x),
                    _ => return None,
                };
                return Some(FilterCond::Number(f));
            }
            let not = match op.as_str() {
                "equal" => false,
                "notEqual" => true,
                _ => return None,
            };
            let inner = |s: &str| !s.contains(['*', '?']);
            let filter = if let Some(s) = v.strip_prefix('*').and_then(|s| s.strip_suffix('*')) {
                inner(s).then(|| TextFilter::Contains(s.to_string()))
            } else if let Some(s) = v.strip_suffix('*') {
                inner(s).then(|| TextFilter::BeginsWith(s.to_string()))
            } else if let Some(s) = v.strip_prefix('*') {
                inner(s).then(|| TextFilter::EndsWith(s.to_string()))
            } else {
                inner(v).then(|| TextFilter::Equals(v.to_string()))
            }?;
            Some(FilterCond::Text { filter, not })
        }
        [(o1, a), (o2, b)] if and && o1 == "greaterThanOrEqual" && o2 == "lessThanOrEqual" => {
            Some(FilterCond::Number(NumberFilter::Between(num(a)?, num(b)?)))
        }
        _ => None,
    }
}

/// 行・列の挿入削除で、範囲の端 `a..=b` の行き先（全部消えたら `None`）。
pub(crate) fn map_span(st: &super::Structure, a: i32, b: i32) -> Option<(i32, i32)> {
    let na = st.map(a).unwrap_or(st.at);
    let last = if st.cols { LAST_COL } else { LAST_ROW };
    // 最後の行・列で切ってから比べる（挿入で押し出されて全部はみ出した範囲は消える）
    let nb = st.map(b).unwrap_or(st.at - 1).min(last);
    (na <= nb).then_some((na, nb))
}

/// 行・列の挿入削除に合わせてフィルターを動かす（範囲が全部消えたら `None`）。
pub(super) fn shift_filter(f: AutoFilter, st: &super::Structure) -> Option<AutoFilter> {
    let (r0, c0, r1, c1) = f.range;
    if st.cols {
        let (a, b) = map_span(st, c0, c1)?;
        Some(AutoFilter {
            range: (r0, a, r1, b),
            columns: f
                .columns
                .into_iter()
                .filter_map(|(c, v)| st.map(c).map(|n| (n, v)))
                .collect(),
            hidden: f.hidden,
        })
    } else {
        let (a, b) = map_span(st, r0, r1)?;
        Some(AutoFilter {
            range: (a, c0, b, c1),
            columns: f.columns,
            hidden: f.hidden.into_iter().filter_map(|r| st.map(r)).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_filter_compare_order_and_blanks_last() {
        let n = |x| Value::Number(x);
        let t = |s: &str| Value::Text(s.into());
        let mut v = vec![
            Value::Empty,
            Value::Error("#N/A".into()),
            Value::Bool(true),
            t("b"),
            Value::Bool(false),
            t("A"),
            n(2.0),
            n(-1.0),
            t(""),
        ];
        v.sort_by(|a, b| compare(a, b, false));
        assert_eq!(
            v[..7],
            [
                n(-1.0),
                n(2.0),
                t("A"),
                t("b"),
                Value::Bool(false),
                Value::Bool(true),
                Value::Error("#N/A".into())
            ]
        );
        assert_eq!(rank(&v[7]), 4);
        assert_eq!(rank(&v[8]), 4);
        v.sort_by(|a, b| compare(a, b, true));
        assert_eq!(v[0], Value::Error("#N/A".into()));
        assert_eq!(v[6], n(-1.0));
        assert_eq!(rank(&v[8]), 4);
    }

    #[test]
    fn sort_filter_parse_auto_filter_xml() {
        let xml = br#"<worksheet><sheetData/><autoFilter ref="B2:D9"><filterColumn colId="0"><filters blank="1"><filter val="a"/><filter val="B"/></filters></filterColumn><filterColumn colId="1"><customFilters and="1"><customFilter operator="greaterThanOrEqual" val="2"/><customFilter operator="lessThanOrEqual" val="5"/></customFilters></filterColumn><filterColumn colId="2"><top10 val="3"/></filterColumn></autoFilter><customSheetViews><customSheetView><autoFilter ref="A1:A2"/></customSheetView></customSheetViews></worksheet>"#;
        let (rg, cols, any) = parse(xml).unwrap();
        assert_eq!(rg, (2, 2, 9, 4));
        assert!(any);
        assert_eq!(
            cols.get(&2),
            Some(&FilterCond::Values {
                values: vec!["a".into(), "B".into()],
                blanks: true
            })
        );
        assert_eq!(
            cols.get(&3),
            Some(&FilterCond::Number(NumberFilter::Between(2.0, 5.0)))
        );
        assert_eq!(cols.get(&4), None);
        // シート直下に無ければ読まない
        let only_view = br#"<worksheet><customSheetViews><customSheetView><autoFilter ref="A1:A2"/></customSheetView></customSheetViews></worksheet>"#;
        assert!(parse(only_view).is_none());
        let bare = br#"<worksheet><autoFilter ref="A1:C3"/></worksheet>"#;
        assert_eq!(parse(bare), Some(((1, 1, 3, 3), BTreeMap::new(), false)));
    }

    #[test]
    fn sort_filter_parse_ignores_out_of_grid_and_bad_col_ids() {
        for r in ["A1:XFE3", "A1:B2147483648", "A1:B4294967296", "A0:B3"] {
            let xml = format!(r#"<worksheet><autoFilter ref="{r}"/></worksheet>"#);
            assert!(parse(xml.as_bytes()).is_none(), "{r}");
        }
        let xml = br#"<worksheet><autoFilter ref="A1:XFD1048576"/></worksheet>"#;
        assert_eq!(parse(xml).map(|x| x.0), Some((1, 1, 1_048_576, 16_384)));
        for id in ["-1", "2", "2147483647", "99999999999"] {
            let xml = format!(
                r#"<worksheet><autoFilter ref="A1:B3"><filterColumn colId="{id}"><filters><filter val="a"/></filters></filterColumn></autoFilter></worksheet>"#
            );
            let (rg, cols, _) = parse(xml.as_bytes()).unwrap();
            assert_eq!(rg, (1, 1, 3, 2));
            assert!(cols.is_empty(), "{id}");
        }
        let ok = br#"<worksheet><autoFilter ref="A1:B3"><filterColumn colId="1"><filters><filter val="a"/></filters></filterColumn></autoFilter></worksheet>"#;
        assert!(parse(ok).unwrap().1.contains_key(&2));
    }

    #[test]
    fn sort_filter_custom_text_wildcards() {
        let one = |op: &str, v: &str| custom_cond(&[(op.into(), v.into())], false);
        let text = |f, not| Some(FilterCond::Text { filter: f, not });
        assert_eq!(
            one("equal", "*ab*"),
            text(TextFilter::Contains("ab".into()), false)
        );
        assert_eq!(
            one("notEqual", "ab*"),
            text(TextFilter::BeginsWith("ab".into()), true)
        );
        assert_eq!(
            one("equal", "*ab"),
            text(TextFilter::EndsWith("ab".into()), false)
        );
        assert_eq!(
            one("equal", "ab"),
            text(TextFilter::Equals("ab".into()), false)
        );
        assert_eq!(one("equal", "a?b"), None);
        assert_eq!(one("greaterThan", "abc"), None);
        assert_eq!(
            one("lessThan", "3"),
            Some(FilterCond::Number(NumberFilter::Lt(3.0)))
        );
    }

    #[test]
    fn sort_filter_number_conditions_on_non_numbers() {
        let t = Value::Text("x".into());
        assert!(NumberFilter::Ne(1.0).test(&t));
        assert!(NumberFilter::Ne(1.0).test(&Value::Empty));
        assert!(!NumberFilter::Gt(1.0).test(&t));
        assert!(!NumberFilter::Eq(1.0).test(&Value::Empty));
        assert!(NumberFilter::Between(5.0, 2.0).test(&Value::Number(2.0)));
        assert!(NumberFilter::Between(5.0, 2.0).test(&Value::Number(5.0)));
        assert!(!NumberFilter::Between(5.0, 2.0).test(&Value::Number(5.5)));
    }

    #[test]
    fn sort_filter_between_check_needs_both_ends_finite() {
        let check = |a, b| FilterCond::Number(NumberFilter::Between(a, b)).check();
        assert!(check(1.0, 2.0).is_ok());
        assert!(check(f64::NAN, 2.0).is_err());
        assert!(check(1.0, f64::INFINITY).is_err());
    }

    #[test]
    fn sort_filter_custom_number_ops_and_between_needs_and() {
        let one = |op: &str| custom_cond(&[(op.into(), "3".into())], false);
        let num = |f| Some(FilterCond::Number(f));
        assert_eq!(one("equal"), num(NumberFilter::Eq(3.0)));
        assert_eq!(one("lessThanOrEqual"), num(NumberFilter::Le(3.0)));
        let two = |o1: &str, o2: &str, and| {
            custom_cond(&[(o1.into(), "2".into()), (o2.into(), "5".into())], and)
        };
        assert_eq!(
            two("greaterThanOrEqual", "lessThanOrEqual", true),
            num(NumberFilter::Between(2.0, 5.0))
        );
        // 「または」・ほかの演算子の組は読まない
        assert_eq!(two("greaterThanOrEqual", "lessThanOrEqual", false), None);
        assert_eq!(two("greaterThan", "lessThanOrEqual", true), None);
    }

    #[test]
    fn sort_filter_parse_reads_only_direct_columns_of_its_own_auto_filter() {
        let col = r#"<filterColumn colId="0"><filters><filter val="a"/></filters></filterColumn>"#;
        let none = Some(((1, 1, 3, 3), BTreeMap::new(), false));
        // 空の autoFilter・閉じた autoFilter の後ろの列は読まない
        for af in [
            r#"<autoFilter ref="A1:C3"/>"#,
            r#"<autoFilter ref="A1:C3"></autoFilter>"#,
        ] {
            let xml = format!("<worksheet>{af}<x>{col}</x></worksheet>");
            assert_eq!(parse(xml.as_bytes()), none, "{af}");
        }
        // autoFilter の孫の filterColumn は列ではない
        let xml =
            format!(r#"<worksheet><autoFilter ref="A1:C3"><x>{col}</x></autoFilter></worksheet>"#);
        assert_eq!(parse(xml.as_bytes()), none);
        // 読めない要素のある列・filters も customFilter も無い列は条件にしない
        let xml = br#"<worksheet><autoFilter ref="A1:C3"><filterColumn colId="0"><filters><filter val="a"/></filters><extLst/></filterColumn><filterColumn colId="1"><customFilters/></filterColumn></autoFilter></worksheet>"#;
        assert_eq!(parse(xml), Some(((1, 1, 3, 3), BTreeMap::new(), true)));
    }
}
