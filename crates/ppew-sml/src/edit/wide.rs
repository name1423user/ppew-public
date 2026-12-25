//! 範囲の書式（SH-M5-4c2）: 最終行・最終列に届かない広い範囲（`A1:Z100000` など）の書式を、セルを
//! 作らずに長方形と書式番号で持つ。前は範囲の全セル（260 万）を作り、RSS が +2.4GB になっていた。
//!
//! 決まり（「セルを作るやり方」と同じに見えるように）:
//! - 長方形はシートごとに重ならない。セルを持たない位置にだけ効き、順は セル > 範囲の書式 > 行の書式 >
//!   列の書式 > 既定。中身は「そこに `EmptyCell { s }` がある」のと同じ。
//! - 書式を当てた時にセルが無く、その後もセルが無い位置だけが長方形に頼る。セルを書き換え・消す操作は
//!   先に `materialize`（そこのセルを作って長方形から外す）か `pin`（セルを作るだけ。入力はセルを
//!   消さない）を通す。作ったセルは「無かった」として控えるので、元に戻すと長方形に頼る形に戻る。
//! - IronCalc は長方形を知らないので、IronCalc がセルの無い位置の書式を引く所（動的配列のこぼれ）が
//!   あるシートには長方形を作らない。後からこぼれたら、その操作をやり直す前にシートの長方形を全部
//!   セルにする（`run_wide`）。
use super::{CellRange, Done, LAST_COL, LAST_ROW, Pos, Slot, Structure, StyleLookup};
use crate::format::{Edges, FormatChange};
use crate::{Edit, Workbook};
use ironcalc::base::types::{Cell, Style};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// 範囲の書式で持つ、範囲のセルの数の下限（これより狭い範囲は今までどおりセルを作る）。
pub(crate) const WIDE_MIN_CELLS: i64 = 65_536;
/// シートごとの長方形の数の上限。超えるなら今までどおりセルを作る（読み出しが長方形をなめるため）。
pub(crate) const WIDE_MAX_RECTS: usize = 4_096;

/// 範囲の書式の長方形1つ。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Wide {
    pub(crate) range: CellRange,
    /// IronCalc の書式番号。
    pub(crate) s: i32,
    /// `s` の書式（IronCalc の `get_style_for_cell` と同じもの。読み出しに使う）。
    pub(crate) style: Style,
}

/// シート番号ごとの長方形。
pub(crate) type WideMap = BTreeMap<u32, Vec<Wide>>;

/// （元の書式番号, 端）ごとの、変えた書式（変わらなければ `None`）。
type Made = HashMap<(i32, [bool; 4]), Option<(i32, Style)>>;

pub(crate) fn meet(a: CellRange, b: CellRange) -> Option<CellRange> {
    let m = (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
    (m.0 <= m.2 && m.1 <= m.3).then_some(m)
}

/// `a` から `b` を除いた残り（重ならない長方形 4 つまで）。
fn minus(a: CellRange, b: CellRange) -> Vec<CellRange> {
    let Some(m) = meet(a, b) else {
        return vec![a];
    };
    let mut out = Vec::new();
    if a.0 < m.0 {
        out.push((a.0, a.1, m.0 - 1, a.3));
    }
    if m.2 < a.2 {
        out.push((m.2 + 1, a.1, a.2, a.3));
    }
    if a.1 < m.1 {
        out.push((m.0, a.1, m.2, m.1 - 1));
    }
    if m.3 < a.3 {
        out.push((m.0, m.3 + 1, m.2, a.3));
    }
    out
}

fn has((r0, c0, r1, c1): CellRange, r: i32, c: i32) -> bool {
    (r0..=r1).contains(&r) && (c0..=c1).contains(&c)
}

fn area((r0, c0, r1, c1): CellRange) -> i64 {
    i64::from(r1 - r0 + 1) * i64::from(c1 - c0 + 1)
}

/// `[lo, hi]` を `cuts`（その位置から新しい区間が始まる）で切る。
fn spans(lo: i32, hi: i32, cuts: &BTreeSet<i32>) -> Vec<(i32, i32)> {
    // BTreeSet::range は始まりが終わりを越えると panic する
    if lo >= hi {
        return vec![(lo, hi)];
    }
    let mut out = Vec::new();
    let mut a = lo;
    for &c in cuts.range(lo + 1..=hi) {
        out.push((a, c - 1));
        a = c;
    }
    out.push((a, hi));
    out
}

/// 範囲 `range` の端（上下左右の線）で切る位置。
fn edge_cuts(range: CellRange) -> (BTreeSet<i32>, BTreeSet<i32>) {
    let (r0, c0, r1, c1) = range;
    (
        [r0, r0 + 1, r1, r1 + 1].into_iter().collect(),
        [c0, c0 + 1, c1, c1 + 1].into_iter().collect(),
    )
}

fn split(p: CellRange, rows: &BTreeSet<i32>, cols: &BTreeSet<i32>) -> Vec<CellRange> {
    let cs = spans(p.1, p.3, cols);
    spans(p.0, p.2, rows)
        .into_iter()
        .flat_map(|(a, b)| cs.iter().map(move |&(c, d)| (a, c, b, d)))
        .collect()
}

/// 端で切った後の1片の、範囲 `range` の端に当たるか（片は端の行・列を1本だけ含むか含まない）。
fn edges_of(p: CellRange, range: CellRange) -> Edges {
    Edges {
        top: p.0 == range.0,
        bottom: p.2 == range.2,
        left: p.1 == range.1,
        right: p.3 == range.3,
    }
}

fn edge_key(e: &Edges) -> [bool; 4] {
    [e.top, e.bottom, e.left, e.right]
}

/// 書式を当てた後の長方形の形（書式はまだ決めない）。
struct Plan {
    /// 前からある長方形の、範囲の外の残り（書式はそのまま）。
    keep: Vec<Wide>,
    /// 前からある長方形の、範囲の中の片（元の長方形, 端）。
    restyle: Vec<(CellRange, Wide, Edges)>,
    /// 長方形の無かった所の片（片, 元の書式番号, 端）。
    fresh: Vec<(CellRange, i32, Edges)>,
}

impl Plan {
    fn len(&self) -> usize {
        self.keep.len() + self.restyle.len() + self.fresh.len()
    }
}

impl Workbook {
    /// 長方形の下限を変える（試験用。0 以下で既定に戻す）。下限ちょうどの範囲は長方形で持つ。
    #[doc(hidden)]
    pub fn set_wide_min_cells(&mut self, n: i64) {
        self.history.wide_min = (n > 0).then_some(n);
    }

    fn wide_min(&self) -> i64 {
        self.history.wide_min.unwrap_or(WIDE_MIN_CELLS)
    }

    /// シートの長方形。
    pub(crate) fn wide_list(&self, sheet: u32) -> &[Wide] {
        self.history.wide.get(&sheet).map_or(&[], Vec::as_slice)
    }

    /// 位置を含む長方形（セルの有無は見ない）。
    pub(crate) fn wide_at(&self, sheet: u32, r: i32, c: i32) -> Option<&Wide> {
        self.history
            .wide
            .get(&sheet)?
            .iter()
            .find(|w| has(w.range, r, c))
    }

    /// セルの無い位置で効いている長方形。
    pub(crate) fn wide_shown(&self, sheet: u32, r: i32, c: i32) -> Option<&Wide> {
        let ws = self.model.workbook.worksheet(sheet).ok()?;
        if ws.cell(r, c).is_some() {
            return None;
        }
        self.wide_at(sheet, r, c)
    }

    /// 長方形を持つシート。
    pub(crate) fn wide_sheets(&self) -> Vec<u32> {
        self.history
            .wide
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(s, _)| *s)
            .collect()
    }

    /// 長方形が効いている（セルの無い）位置 `(行, 列, 書式番号)`（行・列順）。
    pub(crate) fn wide_cells(&self, sheet: u32) -> Vec<(i32, i32, i32)> {
        self.wide_cells_where(sheet, |_| true)
    }

    /// `wide_cells` の、`f` が真の長方形の分だけ。
    pub(crate) fn wide_cells_where(
        &self,
        sheet: u32,
        f: impl Fn(&Style) -> bool,
    ) -> Vec<(i32, i32, i32)> {
        let (Some(list), Ok(ws)) = (
            self.history.wide.get(&sheet),
            self.model.workbook.worksheet(sheet),
        ) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for w in list.iter().filter(|w| f(&w.style)) {
            let (r0, c0, r1, c1) = w.range;
            for r in r0..=r1 {
                for c in c0..=c1 {
                    if ws.cell(r, c).is_none() {
                        out.push((r, c, w.s));
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// 長方形が効いている位置のある行（保存の `dirty` の行と同じ扱い）を、重ならず隣り合わない
    /// 区間 `(最初の行, 最後の行)` の昇順で。行を1つずつなめず、セルのある行だけ数える（SH-M5-4c5）。
    pub(crate) fn wide_rows(&self, sheet: u32) -> Vec<(i32, i32)> {
        let (Some(list), Ok(ws)) = (
            self.history.wide.get(&sheet),
            self.model.workbook.worksheet(sheet),
        ) else {
            return Vec::new();
        };
        let data = ws.sheet_data.rows();
        let mut spans = Vec::new();
        for w in list {
            let (r0, c0, r1, c1) = w.range;
            let width = (c1 - c0 + 1) as usize;
            let mut a = r0;
            // セルの無い行は必ず入る。セルで全部埋まった行だけ外す
            let from = data.partition_point(|&r| r < r0);
            for &r in data.iter().skip(from).take_while(|&&r| r <= r1) {
                if ws.sheet_data.cells_in_row_between(r, c0, c1).count() >= width {
                    if a < r {
                        spans.push((a, r - 1));
                    }
                    a = r + 1;
                }
            }
            if a <= r1 {
                spans.push((a, r1));
            }
        }
        spans.sort_unstable();
        let mut out: Vec<(i32, i32)> = Vec::with_capacity(spans.len());
        for (a, b) in spans {
            match out.last_mut() {
                Some(last) if a <= last.1.saturating_add(1) => last.1 = last.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out
    }

    /// 前の `wide_rows`（行を1つずつなめる。試験で今の形と比べる）。
    #[cfg(test)]
    fn wide_rows_slow(&self, sheet: u32) -> BTreeSet<i32> {
        let (Some(list), Ok(ws)) = (
            self.history.wide.get(&sheet),
            self.model.workbook.worksheet(sheet),
        ) else {
            return BTreeSet::new();
        };
        let mut out = BTreeSet::new();
        for w in list {
            let (r0, c0, r1, c1) = w.range;
            for r in r0..=r1 {
                let real = ws.sheet_data.cells_in_row_between(r, c0, c1).count();
                if real < (c1 - c0 + 1) as usize {
                    out.insert(r);
                }
            }
        }
        out
    }

    /// 長方形の右下の端（使用範囲に入れる。セルを作るやり方では長方形のセルが使用範囲を広げた）。
    pub(crate) fn wide_extent(&self, sheet: u32) -> Option<(i32, i32)> {
        let list = self.history.wide.get(&sheet)?;
        let r = list.iter().map(|w| w.range.2).max()?;
        let c = list.iter().map(|w| w.range.3).max()?;
        Some((r, c))
    }

    /// 長方形が効いているセルの、開いた時の書式番号（セルを作るやり方で書式の操作が控えた値）。
    pub(crate) fn wide_origin(&self, pos: Pos) -> i32 {
        self.history.fmt_cells.get(&pos).copied().unwrap_or(0)
    }

    /// 保存で使う（書式番号, 開いた時の書式番号）の組。
    pub(crate) fn wide_uses(&self, sheet: u32) -> BTreeSet<(i32, i32)> {
        let mut out = BTreeSet::new();
        let (Some(list), Ok(ws)) = (
            self.history.wide.get(&sheet),
            self.model.workbook.worksheet(sheet),
        ) else {
            return out;
        };
        for w in list {
            let (r0, c0, r1, c1) = w.range;
            let mut real = 0i64;
            for r in r0..=r1 {
                real += ws.sheet_data.cells_in_row_between(r, c0, c1).count() as i64;
            }
            let mut marked = 0i64;
            let from = (sheet, r0, c0);
            let to = (sheet, r1, c1);
            for (&(_, r, c), &o) in self.history.fmt_cells.range(from..=to) {
                if has(w.range, r, c) && ws.cell(r, c).is_none() {
                    marked += 1;
                    out.insert((w.s, o));
                }
            }
            if area(w.range) - real > marked {
                out.insert((w.s, 0));
            }
        }
        out
    }

    /// 動的配列のこぼれ先のセルがあるか（IronCalc がセルの無い位置の書式を引いて作る）。
    pub(crate) fn has_spill(&self, sheet: u32) -> bool {
        self.model.workbook.worksheet(sheet).is_ok_and(|ws| {
            // こぼれは動的配列の数式から出て、数式は shared_formulas の番号を持つ（IronCalc は一覧を
            // 縮めない）。空なら全セルをなめない（長方形のあるシートでは操作のたびに呼ぶ。SH-M5-4c5）
            // shortcut: 数式のあるシートは操作のたびに全セルをなめる。困ったらこぼれのセルの位置を控える
            !ws.shared_formulas.is_empty()
                && ws
                    .sheet_data
                    .cells()
                    .any(|(_, _, c)| matches!(&*c, Cell::SpillCell { .. }))
        })
    }

    /// 書式番号の書式（IronCalc の `Styles::get_style` は pub(crate) なので、空いたセルに一時的に置いて引く）。
    fn style_at_index(&mut self, sheet: u32, idx: i32) -> Result<Style, String> {
        let ws = self.model.workbook.worksheet_mut(sheet)?;
        let prev = ws
            .sheet_data
            .set_cell(LAST_ROW, LAST_COL, Cell::EmptyCell { s: idx });
        let st = self.model.get_style_for_cell(sheet, LAST_ROW, LAST_COL);
        let ws = self.model.workbook.worksheet_mut(sheet)?;
        match prev {
            Some(p) => {
                ws.sheet_data.set_cell(LAST_ROW, LAST_COL, p);
            }
            None => {
                ws.sheet_data.remove_cell(LAST_ROW, LAST_COL);
            }
        }
        st
    }

    /// 書式の番号（無ければ作る。IronCalc の `get_style_index_or_create` と同じ）。
    fn style_index(&mut self, st: &Style) -> i32 {
        let styles = &mut self.model.workbook.styles;
        match styles.get_style_index(st) {
            Some(i) => i,
            None => styles.create_new_style(st),
        }
    }

    /// 長方形が効いている1セルを、その書式の空のセルにする（控えは「無かった」）。
    fn pin(
        &mut self,
        sheet: u32,
        r: i32,
        c: i32,
        out: &mut Vec<(Pos, Slot)>,
    ) -> Result<(), String> {
        let Some(s) = self.wide_shown(sheet, r, c).map(|w| w.s) else {
            return Ok(());
        };
        let pos = (sheet, r, c);
        let before = self.slot(pos)?;
        // セルを作るやり方で書式の操作が控えた「開いた時の書式」と同じにする
        self.history.fmt_cells.entry(pos).or_insert(0);
        self.model
            .workbook
            .worksheet_mut(sheet)?
            .sheet_data
            .set_cell(r, c, Cell::EmptyCell { s });
        self.touched(pos, &None);
        out.push((pos, before));
        Ok(())
    }

    /// 範囲の中の長方形をセルにして、長方形から範囲を外す。
    // shortcut: 外した残りは長方形が最大4つに増えるが `WIDE_MAX_RECTS` と比べない（貼り付けを何千回も
    // 重ねると読み出しが遅くなる）。困ったら超えた分をセルにする
    fn materialize(
        &mut self,
        sheet: u32,
        range: CellRange,
        out: &mut Vec<(Pos, Slot)>,
    ) -> Result<(), String> {
        let Some(list) = self.history.wide.get(&sheet) else {
            return Ok(());
        };
        let hits: Vec<CellRange> = list.iter().filter_map(|w| meet(w.range, range)).collect();
        if hits.is_empty() {
            return Ok(());
        }
        for (r0, c0, r1, c1) in hits {
            for r in r0..=r1 {
                for c in c0..=c1 {
                    self.pin(sheet, r, c, out)?;
                }
            }
        }
        if let Some(list) = self.history.wide.get_mut(&sheet) {
            *list = std::mem::take(list)
                .into_iter()
                .flat_map(|w| {
                    minus(w.range, range).into_iter().map(move |p| Wide {
                        range: p,
                        ..w.clone()
                    })
                })
                .collect();
            if list.is_empty() {
                self.history.wide.remove(&sheet);
            }
        }
        Ok(())
    }

    /// 操作の前に、操作が書き換える・読む所の長方形をセルにする。`force` のシートは全部セルにする。
    fn prepare(&mut self, edit: &Edit, force: &BTreeSet<u32>) -> Result<Vec<(Pos, Slot)>, String> {
        let mut out = Vec::new();
        let r = self.prepare_into(edit, force, &mut out);
        if let Err(e) = r {
            self.rollback(out)?;
            return Err(e);
        }
        Ok(out)
    }

    fn prepare_into(
        &mut self,
        edit: &Edit,
        force: &BTreeSet<u32>,
        out: &mut Vec<(Pos, Slot)>,
    ) -> Result<(), String> {
        const ALL: CellRange = (1, 1, LAST_ROW, LAST_COL);
        for &s in force {
            self.materialize(s, ALL, out)?;
        }
        match edit {
            Edit::SetInput {
                sheet, row, col, ..
            } => self.pin(*sheet, *row, *col, out)?,
            Edit::SetInputs { sheet, cells } => {
                for (r, c, _) in cells {
                    self.pin(*sheet, *r, *c, out)?;
                }
            }
            Edit::SetInputsInBook { cells } => {
                for (s, r, c, _) in cells {
                    self.pin(*s, *r, *c, out)?;
                }
            }
            Edit::SetFormat {
                sheet,
                range,
                change,
            } => {
                // シートが無い・範囲が正しくないときは run_format が断る
                if !self.wide_fits(*sheet, *range, change).unwrap_or(false) {
                    self.materialize(*sheet, *range, out)?;
                }
            }
            Edit::Merge { sheet, range } => self.materialize(*sheet, *range, out)?,
            Edit::Paste {
                from_sheet,
                from,
                sheet,
                to,
                ..
            } => {
                // 元（読む・切り取りで消す）と、貼り付け先（1セルなら元の大きさ）
                self.materialize(*from_sheet, *from, out)?;
                let (h, w) = (from.2 - from.0, from.3 - from.1);
                let dest = if to.0 == to.2 && to.1 == to.3 {
                    (
                        to.0,
                        to.1,
                        to.0.saturating_add(h).min(LAST_ROW),
                        to.1.saturating_add(w).min(LAST_COL),
                    )
                } else {
                    *to
                };
                self.materialize(*sheet, dest, out)?;
            }
            Edit::AutoFill { sheet, from, to } => {
                let all = (
                    from.0.min(to.0),
                    from.1.min(to.1),
                    from.2.max(to.2),
                    from.3.max(to.3),
                );
                self.materialize(*sheet, all, out)?;
            }
            Edit::Sort { sheet, range, .. } => self.materialize(*sheet, *range, out)?,
            // ピボットの出力は先に分からず、同じキャッシュの表が別のシートにもある
            Edit::RefreshPivot { .. }
            | Edit::SetPivotFields { .. }
            | Edit::SetPivotGrandTotals { .. }
            | Edit::AddPivot { .. } => {
                for s in self.wide_sheets() {
                    self.materialize(s, ALL, out)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// `run` を、長方形の前後の処理で包む。戻り値の `WideMap` は操作で長方形が変わったときの前の長方形。
    pub(super) fn run_wide(&mut self, edit: &Edit) -> Result<(Done, Option<WideMap>), String> {
        if self.history.wide.is_empty() && !self.may_go_wide(edit) {
            return self.run(edit).map(|d| (d, None));
        }
        let saved = self.history.wide.clone();
        let mut force = BTreeSet::new();
        loop {
            let pins = match self.prepare(edit, &force) {
                Ok(p) => p,
                Err(e) => {
                    self.history.wide = saved;
                    return Err(e);
                }
            };
            let prepared = self.history.wide.clone();
            let (before, sheet) = match self.run(edit) {
                Ok(d) => d,
                Err(e) => {
                    self.rollback(pins)?;
                    self.history.wide = saved;
                    return Err(e);
                }
            };
            // 何も変えない操作（並べ替えても同じ順など）は履歴に積まないので、セルにした分も戻す
            if before.is_empty() && sheet.is_none() && self.history.wide == prepared {
                self.rollback(pins)?;
                self.history.wide = saved;
                return Ok(((Vec::new(), None), None));
            }
            // IronCalc は動的配列のこぼれ先を、長方形を見ずに作る。こぼれたら長方形をセルにしてやり直す
            // shortcut: 見直すのはここ（セルの操作）だけ。行・列の挿入削除・シートの操作で式の結果が配列に
            // 変わってこぼれると、こぼれ先の書式が長方形にならない（こぼれは保存も断る）。起きたら run_whole にも足す
            let spilled: Vec<u32> = self
                .wide_sheets()
                .into_iter()
                .filter(|s| !force.contains(s) && self.has_spill(*s))
                .collect();
            if spilled.is_empty() {
                let changed = self.history.wide != saved;
                let mut all = pins;
                all.extend(before);
                return Ok(((all, sheet), changed.then_some(saved)));
            }
            self.revert(before, sheet)?;
            self.rollback(pins)?;
            self.history.wide = saved.clone();
            force.extend(spilled);
        }
    }

    /// 長方形を作りうる操作か（広い範囲の書式）。
    fn may_go_wide(&self, edit: &Edit) -> bool {
        // mutants: equivalent — `true` にしても、長方形が無ければ前後の処理は何もせず `run` と同じ結果を返す（分け目は速さだけ）
        matches!(edit, Edit::SetFormat { range, .. }
            if super::fmt_mode(*range) == super::Mode::Cells && area(*range) >= self.wide_min())
    }

    /// 書式の操作を長方形で当てられるか（だめなら範囲の長方形を先にセルにし、今までどおりセルを作る）。
    /// 列・行の書式では、範囲に掛かる長方形の書式を変えられるか。
    pub(super) fn wide_fits(
        &self,
        sheet: u32,
        range: CellRange,
        ch: &FormatChange,
    ) -> Result<bool, String> {
        let cells = super::fmt_mode(range) == super::Mode::Cells;
        if cells && area(range) < self.wide_min() {
            return Ok(false);
        }
        if cells && self.has_spill(sheet) {
            return Ok(false);
        }
        Ok(self.wide_plan(sheet, range, ch, cells)?.len() <= WIDE_MAX_RECTS)
    }

    fn wide_plan(
        &self,
        sheet: u32,
        range: CellRange,
        ch: &FormatChange,
        cover: bool,
    ) -> Result<Plan, String> {
        let ws = self.model.workbook.worksheet(sheet)?;
        let old = self.history.wide.get(&sheet).cloned().unwrap_or_default();
        // 端で書式が変わるのは罫線だけ（FormatChange::apply）。罫線を変えないなら端で切らない
        let (er, ec) = match ch.border {
            Some(_) => edge_cuts(range),
            None => (BTreeSet::new(), BTreeSet::new()),
        };
        let mut plan = Plan {
            keep: Vec::new(),
            restyle: Vec::new(),
            fresh: Vec::new(),
        };
        let mut free = vec![range];
        for w in old {
            let Some(m) = meet(w.range, range) else {
                plan.keep.push(w);
                continue;
            };
            free = free.into_iter().flat_map(|f| minus(f, w.range)).collect();
            for p in minus(w.range, range) {
                plan.keep.push(Wide {
                    range: p,
                    ..w.clone()
                });
            }
            for p in split(m, &er, &ec) {
                plan.restyle.push((p, w.clone(), edges_of(p, range)));
            }
        }
        if !cover {
            return Ok(plan);
        }
        // 元の書式（行の書式 > 列の書式 > 既定）が同じ片に切る
        let look = StyleLookup::new(ws);
        let (mut rc, mut cc) = (er, ec);
        for &r in look
            .rows
            .keys()
            .filter(|r| (range.0..=range.2).contains(*r))
        {
            rc.insert(r);
            rc.insert(r + 1);
        }
        for &(a, b, _) in &look.cols {
            // mutants: equivalent — `&&`→`||`: 範囲に重ならない列の書式の切れ目は範囲の外か端で、範囲の中の片を切らない
            if a <= range.3 && b >= range.1 {
                cc.insert(a);
                cc.insert(b.saturating_add(1));
            }
        }
        for f in free {
            for p in split(f, &rc, &cc) {
                let base = match look.rows.get(&p.0) {
                    Some(&s) => s,
                    None => look
                        .cols
                        .iter()
                        .find(|&&(a, b, _)| (a..=b).contains(&p.1))
                        .map_or(0, |x| x.2),
                };
                plan.fresh.push((p, base, edges_of(p, range)));
                if plan.len() > WIDE_MAX_RECTS {
                    return Ok(plan);
                }
            }
        }
        Ok(plan)
    }

    /// 範囲の書式を長方形に当てる（`cover` なら長方形の無い所にも長方形を作る。セルは触らない）。
    /// 先に `wide_fits` で確かめてあること。
    pub(super) fn wide_format(
        &mut self,
        sheet: u32,
        range: CellRange,
        ch: &FormatChange,
        cover: bool,
    ) -> Result<(), String> {
        if !cover && !self.history.wide.contains_key(&sheet) {
            return Ok(());
        }
        let plan = self.wide_plan(sheet, range, ch, cover)?;
        let mut list = plan.keep;
        let mut made: Made = HashMap::new();
        for (p, w, e) in plan.restyle {
            let key = (w.s, edge_key(&e));
            let new = match made.get(&key) {
                Some(n) => n.clone(),
                None => {
                    let st = ch.apply(&w.style, e);
                    let n = self.made_style(sheet, &w.style, st)?;
                    made.insert(key, n.clone());
                    n
                }
            };
            list.push(match new {
                Some((s, style)) => Wide { range: p, s, style },
                None => Wide { range: p, ..w },
            });
        }
        let mut bases: HashMap<i32, Style> = HashMap::new();
        for (p, base, e) in plan.fresh {
            let key = (base, edge_key(&e));
            let new = match made.get(&key) {
                Some(n) => n.clone(),
                None => {
                    let old = match bases.get(&base) {
                        Some(s) => s.clone(),
                        None => {
                            let s = self.style_at_index(sheet, base)?;
                            bases.insert(base, s.clone());
                            s
                        }
                    };
                    let st = ch.apply(&old, e);
                    let n = self.made_style(sheet, &old, st)?;
                    made.insert(key, n.clone());
                    n
                }
            };
            // 書式が変わらない所はセルを作るやり方でもセルができない
            if let Some((s, style)) = new {
                list.push(Wide { range: p, s, style });
            }
        }
        if list.is_empty() {
            self.history.wide.remove(&sheet);
        } else {
            self.history.wide.insert(sheet, list);
        }
        Ok(())
    }

    /// 変えた書式の番号と、IronCalc が引き直す形の書式。変わらなければ `None`。
    fn made_style(
        &mut self,
        sheet: u32,
        old: &Style,
        new: Style,
    ) -> Result<Option<(i32, Style)>, String> {
        if new == *old {
            return Ok(None);
        }
        let s = self.style_index(&new);
        Ok(Some((s, self.style_at_index(sheet, s)?)))
    }

    /// 行・列の挿入削除で長方形を動かす。挿入で上の行（左の列）に掛かる長方形は、引き継ぐ書式なら
    /// 挿入した所まで伸ばす（セルの `inherit_format` と同じ）。
    pub(super) fn shift_wide(&mut self, st: &Structure) {
        let Some(list) = self.history.wide.remove(&st.sheet) else {
            return;
        };
        let last = if st.cols { LAST_COL } else { LAST_ROW };
        let mut out = Vec::new();
        for w in list {
            let (a, b) = if st.cols {
                (w.range.1, w.range.3)
            } else {
                (w.range.0, w.range.2)
            };
            let skip = if st.insert { 0 } else { st.count };
            let grow = st.insert
                && (a..=b).contains(&(st.at - 1))
                && super::inherited(&self.fmt_of(&w.style));
            let pieces = if grow {
                // 切らずに、挿入した数だけ伸ばす
                [(Some(a), Some(b.max(st.at - 1) + st.count)), (None, None)]
            } else {
                let cut = |lo: i32, hi: i32| match lo <= hi {
                    true => (st.map(lo), st.map(hi)),
                    false => (None, None),
                };
                [cut(a, b.min(st.at - 1)), cut(a.max(st.at + skip), b)]
            };
            for piece in pieces {
                let (Some(lo), Some(hi)) = piece else {
                    continue;
                };
                if lo > last {
                    continue;
                }
                let hi = hi.min(last);
                let range = if st.cols {
                    (w.range.0, lo, w.range.2, hi)
                } else {
                    (lo, w.range.1, hi, w.range.3)
                };
                out.push(Wide { range, ..w.clone() });
            }
        }
        if !out.is_empty() {
            self.history.wide.insert(st.sheet, out);
        }
    }

    /// シートの並びが変わった後に、長方形のシート番号を付け直す（消えたシートのものは捨てる）。
    pub(super) fn renumber_wide(&mut self, m: impl Fn(u32) -> Option<u32>) {
        self.history.wide = std::mem::take(&mut self.history.wide)
            .into_iter()
            .filter_map(|(s, v)| m(s).map(|t| (t, v)))
            .collect();
    }

    /// 長方形をセルにしたモデルの写し（新しい .xlsx に書く IronCalc の書き出し用）。長方形が無ければ `None`。
    pub(crate) fn model_with_wide_cells(
        &self,
    ) -> Result<Option<ironcalc::base::Model<'static>>, String> {
        if self.history.wide.is_empty() {
            return Ok(None);
        }
        let mut m = ironcalc::base::Model::from_bytes(&self.model.to_bytes(), "en")?;
        for sheet in self.wide_sheets() {
            let cells = self.wide_cells(sheet);
            let ws = m.workbook.worksheet_mut(sheet)?;
            for (r, c, s) in cells {
                ws.sheet_data.set_cell(r, c, Cell::EmptyCell { s });
            }
        }
        Ok(Some(m))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_minus_leaves_disjoint_pieces() {
        let a = (1, 1, 10, 10);
        let b = (3, 4, 5, 20);
        let p = minus(a, b);
        assert_eq!(
            p,
            vec![(1, 1, 2, 10), (6, 1, 10, 10), (3, 1, 5, 3)],
            "右は b が越えるので無い"
        );
        let total: i64 = p.iter().map(|&x| area(x)).sum::<i64>() + area((3, 4, 5, 10));
        assert_eq!(total, area(a));
        assert_eq!(minus(a, (20, 20, 30, 30)), vec![a]);
        assert!(minus(a, (1, 1, 10, 10)).is_empty());
    }

    fn bold(wb: &mut Workbook, range: CellRange) {
        let change = FormatChange {
            bold: Some(true),
            ..Default::default()
        };
        wb.apply(Edit::SetFormat {
            sheet: 0,
            range,
            change,
        })
        .unwrap();
    }

    /// SH-M5-4c5: 区間で返す `wide_rows` は、前の行を1つずつなめる形と同じ行になる。
    #[test]
    fn wide_rows_spans_match_row_scan() {
        let mut wb = crate::new_workbook().unwrap();
        wb.set_wide_min_cells(1);
        // 行 5 は A〜D が全部埋まる、行 7 は一部、行 40 は C だけ
        for c in 1..=4 {
            wb.set_input(0, 5, c, "x").unwrap();
        }
        wb.set_input(0, 7, 2, "y").unwrap();
        wb.set_input(0, 40, 3, "z").unwrap();
        wb.set_input(0, LAST_ROW, 2, "w").unwrap();
        let cases: [CellRange; 6] = [
            (1, 1, 10, 4),                  // 行 5 が埋まって外れる
            (3, 6, 8, 9),                   // 同じ行で隣り合う長方形
            (12, 1, 12, 30),                // 1行
            (40, 3, 45, 3),                 // 1列で、行 40 は埋まる
            (LAST_ROW - 5, 1, LAST_ROW, 3), // 最後の行まで
            (LAST_ROW - 2, 2, LAST_ROW, 2), // 重なる長方形を切る（最後の行は B だけ埋まる）
        ];
        let mut seen = 0;
        for range in cases {
            bold(&mut wb, range);
            assert!(!wb.wide_list(0).is_empty());
            let spans = wb.wide_rows(0);
            for p in spans.windows(2) {
                assert!(p[0].1 + 1 < p[1].0, "重ならず隣り合わない {spans:?}");
            }
            let rows: BTreeSet<i32> = spans.iter().flat_map(|&(a, b)| a..=b).collect();
            assert_eq!(rows, wb.wide_rows_slow(0), "{range:?}");
            if seen == 0 {
                assert_eq!(spans, vec![(1, 4), (6, 10)], "埋まった行 5 は外れる");
            }
            seen += 1;
        }
        assert_eq!(seen, 6);
        // 最後の形をそのまま固定する
        assert_eq!(
            wb.wide_rows(0),
            vec![(1, 10), (12, 12), (41, 45), (LAST_ROW - 5, LAST_ROW)]
        );
        assert!(crate::new_workbook().unwrap().wide_rows(0).is_empty());
    }

    #[test]
    fn wide_split_and_edges() {
        let range = (2, 2, 5, 4);
        let (r, c) = edge_cuts(range);
        let parts = split(range, &r, &c);
        assert_eq!(parts.len(), 9);
        assert_eq!(parts[0], (2, 2, 2, 2));
        assert_eq!(parts[4], (3, 3, 4, 3));
        let e = edges_of(parts[0], range);
        assert!(e.top && e.left && !e.bottom && !e.right);
        let e = edges_of(parts[4], range);
        assert!(!e.top && !e.left && !e.bottom && !e.right);
        let e = edges_of(parts[8], range);
        assert!(e.bottom && e.right);
        // 1行の範囲は上下とも端
        let one = (7, 1, 7, 9);
        let (r, c) = edge_cuts(one);
        let e = edges_of(split(one, &r, &c)[1], one);
        assert!(e.top && e.bottom && !e.left && !e.right);
    }

    // ---- SH-M5-1m-g: mutants run 47263643359 の missed を値で捕まえる ----

    fn set(v: &[i32]) -> BTreeSet<i32> {
        v.iter().copied().collect()
    }

    fn wide(range: CellRange, s: i32) -> Wide {
        Wide {
            range,
            s,
            style: Style::default(),
        }
    }

    #[test]
    fn mut_1m_g_edge_cuts_values() {
        assert_eq!(
            edge_cuts((2, 2, 5, 10)),
            (set(&[2, 3, 5, 6]), set(&[2, 3, 10, 11]))
        );
    }

    #[test]
    fn mut_1m_g_plan_len_sums_all_parts() {
        let e = Edges {
            top: false,
            bottom: false,
            left: false,
            right: false,
        };
        let w = wide((1, 1, 1, 1), 1);
        let plan = Plan {
            keep: vec![w.clone(); 2],
            restyle: vec![((1, 1, 1, 1), w, e); 3],
            fresh: vec![((1, 1, 1, 1), 0, e); 1],
        };
        assert_eq!(plan.len(), 6);
    }

    #[test]
    fn mut_1m_g_wide_min_zero_means_default() {
        let mut wb = crate::new_workbook().unwrap();
        wb.set_wide_min_cells(1);
        assert_eq!(wb.wide_min(), 1);
        wb.set_wide_min_cells(0);
        assert_eq!(wb.wide_min(), WIDE_MIN_CELLS);
        wb.set_wide_min_cells(-1);
        assert_eq!(wb.wide_min(), WIDE_MIN_CELLS);
    }

    #[test]
    fn mut_1m_g_wide_origin_reads_mark() {
        let mut wb = crate::new_workbook().unwrap();
        wb.history.fmt_cells.insert((0, 1, 1), 7);
        assert_eq!(wb.wide_origin((0, 1, 1)), 7);
        assert_eq!(wb.wide_origin((0, 2, 2)), 0);
    }

    #[test]
    fn mut_1m_g_wide_uses_counts_unmarked_cells() {
        let mut wb = crate::new_workbook().unwrap();
        // 長方形 A1:B2 の A1・A2・B2 はセル、B1 だけが長方形に頼る
        for (r, c) in [(1, 1), (2, 1), (2, 2)] {
            wb.set_input(0, r, c, "x").unwrap();
        }
        wb.history.wide.insert(0, vec![wide((1, 1, 2, 2), 5)]);
        // A1 はセルがあり、E1 は長方形の外（並びでは範囲に入る）
        wb.history.fmt_cells.insert((0, 1, 1), 9);
        wb.history.fmt_cells.insert((0, 1, 2), 3);
        wb.history.fmt_cells.insert((0, 1, 5), 6);
        // 頼る位置 1 つ = 控えた 1 つ（ちょうど）なら (s, 0) は足さない
        assert_eq!(wb.wide_uses(0), BTreeSet::from([(5, 3)]));
        // 控えが無ければ 1 つ超え
        wb.history.fmt_cells.remove(&(0, 1, 2));
        assert_eq!(wb.wide_uses(0), BTreeSet::from([(5, 0)]));
    }

    fn bold_book(range: CellRange) -> Workbook {
        let mut wb = crate::new_workbook().unwrap();
        wb.set_wide_min_cells(1);
        bold(&mut wb, range);
        assert!(!wb.wide_list(0).is_empty());
        wb
    }

    fn is_bold(wb: &Workbook, r: i32, c: i32) -> bool {
        wb.cell_style(0, r as u32 - 1, c as u32 - 1).bold
    }

    fn has_cell(wb: &Workbook, r: i32, c: i32) -> bool {
        wb.model
            .workbook
            .worksheet(0)
            .is_ok_and(|ws| ws.cell(r, c).is_some())
    }

    #[test]
    fn mut_1m_g_inputs_in_book_keep_wide_format() {
        let mut wb = bold_book((1, 1, 10, 5));
        wb.apply(Edit::SetInputsInBook {
            cells: vec![(0, 3, 3, "v".into())],
        })
        .unwrap();
        assert_eq!(wb.cell_input(0, 3, 3), "v");
        assert!(is_bold(&wb, 3, 3));
    }

    fn paste_values(from: CellRange, to: CellRange) -> Edit {
        Edit::Paste {
            from_sheet: 0,
            from,
            sheet: 0,
            to,
            kind: crate::PasteKind::Values,
            cut: false,
        }
    }

    #[test]
    fn mut_1m_g_paste_to_one_cell_materializes_source_size() {
        let mut wb = bold_book((1, 1, 20, 20));
        for (r, c) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
            wb.set_input(0, r, c, "1").unwrap();
        }
        wb.apply(paste_values((1, 1, 2, 2), (4, 4, 4, 4))).unwrap();
        for (r, c) in [(4, 4), (4, 5), (5, 4), (5, 5)] {
            assert!(is_bold(&wb, r, c), "{r},{c}");
            assert_eq!(wb.cell_input(0, r, c), "1");
        }
        // 貼り付け先のすぐ外はセルにしない
        for (r, c) in [(6, 4), (6, 5), (4, 6), (5, 6), (6, 6)] {
            assert!(!has_cell(&wb, r, c), "{r},{c}");
            assert!(wb.wide_at(0, r, c).is_some());
        }
    }

    #[test]
    fn mut_1m_g_paste_to_one_row_range_materializes_the_range() {
        let mut wb = bold_book((1, 1, 20, 20));
        wb.set_input(0, 1, 1, "1").unwrap();
        wb.apply(paste_values((1, 1, 1, 1), (4, 4, 4, 5))).unwrap();
        for c in [4, 5] {
            assert!(is_bold(&wb, 4, c), "{c}");
            assert_eq!(wb.cell_input(0, 4, c), "1");
        }
        assert!(!has_cell(&wb, 5, 4));
    }

    #[test]
    fn mut_1m_g_autofill_materializes_range() {
        let mut wb = bold_book((1, 1, 10, 5));
        wb.set_input(0, 1, 1, "1").unwrap();
        wb.apply(Edit::AutoFill {
            sheet: 0,
            from: (1, 1, 1, 1),
            to: (1, 1, 3, 1),
        })
        .unwrap();
        for r in 1..=3 {
            assert!(wb.wide_at(0, r, 1).is_none(), "{r}");
            assert!(is_bold(&wb, r, 1), "{r}");
        }
        assert!(wb.wide_at(0, 4, 1).is_some());
    }

    #[test]
    fn mut_1m_g_sort_materializes_range() {
        let mut wb = bold_book((1, 1, 10, 5));
        wb.set_input(0, 1, 1, "2").unwrap();
        wb.set_input(0, 2, 1, "1").unwrap();
        wb.apply(Edit::Sort {
            sheet: 0,
            range: (1, 1, 2, 1),
            keys: vec![crate::SortKey {
                col: 1,
                descending: false,
            }],
            header: false,
        })
        .unwrap();
        assert_eq!(wb.cell_input(0, 1, 1), "1");
        assert!(wb.wide_at(0, 1, 1).is_none());
        assert!(wb.wide_at(0, 2, 1).is_none());
        assert!(wb.wide_at(0, 3, 1).is_some());
    }

    #[test]
    fn mut_1m_g_add_pivot_materializes_all_wide_sheets() {
        let mut wb = bold_book((20, 1, 30, 5));
        for (r, k, v) in [(1, "k", "v"), (2, "a", "1"), (3, "b", "2")] {
            wb.set_input(0, r, 1, k).unwrap();
            wb.set_input(0, r, 2, v).unwrap();
        }
        wb.apply(Edit::AddPivot {
            source_sheet: 0,
            source: (1, 1, 3, 2),
            // 新しいシートに置く形は run_whole を通るので、同じシートに置く
            dest: crate::PivotDest::Cell {
                sheet: 0,
                row: 40,
                col: 10,
            },
            rows: vec![],
            cols: vec![],
            pages: vec![],
            data: vec![crate::DataField {
                name: "合計 / v".into(),
                field: 1,
                subtotal: crate::Subtotal::Sum,
            }],
        })
        .unwrap();
        assert!(wb.wide_list(0).is_empty());
        assert!(is_bold(&wb, 25, 3));
        assert!(has_cell(&wb, 25, 3));
    }

    #[test]
    fn mut_1m_g_shift_wide_keeps_last_row_exact_and_drops_one_over() {
        let mut wb = crate::new_workbook().unwrap();
        let st = |count| Structure {
            sheet: 0,
            cols: false,
            insert: true,
            at: 1,
            count,
        };
        let w = wide((LAST_ROW - 1, 1, LAST_ROW, 1), 1);
        wb.history.wide.insert(0, vec![w.clone()]);
        wb.shift_wide(&st(1));
        let ranges: Vec<CellRange> = wb.wide_list(0).iter().map(|w| w.range).collect();
        assert_eq!(
            ranges,
            vec![(LAST_ROW, 1, LAST_ROW, 1)],
            "最後の行ちょうどは残す"
        );
        wb.history.wide.insert(0, vec![w]);
        wb.shift_wide(&st(2));
        assert!(wb.wide_list(0).is_empty(), "最後の行を1つ超えたら捨てる");
    }

    #[test]
    fn mut_1m_g_column_style_inside_range_splits_wide() {
        let mut wb = crate::new_workbook().unwrap();
        wb.set_wide_min_cells(1);
        wb.apply(Edit::SetFormat {
            sheet: 0,
            range: (1, 3, LAST_ROW, 3),
            change: FormatChange {
                italic: Some(true),
                ..Default::default()
            },
        })
        .unwrap();
        bold(&mut wb, (1, 1, 10, 5));
        assert!(!wb.wide_list(0).is_empty());
        let f = |c: i32| {
            let s = wb.cell_style(0, 4, c as u32 - 1);
            (s.bold, s.italic)
        };
        assert_eq!(f(2), (true, false));
        assert_eq!(f(3), (true, true), "列 C の書式（斜体）を残す");
        assert_eq!(f(4), (true, false));
    }

    /// 行・列の挿入で、範囲の書式（長方形）の本と、セルを作る本が同じ書式になる。
    #[test]
    fn insert_inherits_the_same_with_and_without_wide() {
        let run = |min: i64| {
            let mut wb = crate::new_workbook().unwrap();
            wb.set_wide_min_cells(min);
            let fmt = |wb: &mut Workbook, range, num: &str| {
                let change = FormatChange {
                    num_fmt: Some(num.into()),
                    ..Default::default()
                };
                wb.apply(Edit::SetFormat {
                    sheet: 0,
                    range,
                    change,
                })
                .unwrap();
            };
            fmt(&mut wb, (2, 2, 6, 6), "0%");
            // 範囲の中の1セルだけ引き継がない書式にする
            fmt(&mut wb, (3, 4, 3, 4), "general");
            bold(&mut wb, (3, 5, 3, 5));
            wb.apply(Edit::InsertRows {
                sheet: 0,
                at: 4,
                count: 2,
            })
            .unwrap();
            wb.apply(Edit::InsertColumns {
                sheet: 0,
                at: 5,
                count: 1,
            })
            .unwrap();
            (1..=10u32)
                .flat_map(|r| (1..=10u32).map(move |c| (r, c)))
                .map(|(r, c)| {
                    let s = wb.cell_style(0, r - 1, c - 1);
                    (r, c, s.num_fmt, s.bold)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(run(1), run(WIDE_MIN_CELLS));
    }
}
