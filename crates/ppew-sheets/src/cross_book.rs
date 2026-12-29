//! 別の窓・別の本への貼り付け（174）。`Edit::Paste` は同じ本の中だけなので、コピーしたときに
//! 入力・値・書式・結合を手元（同じアプリの中）に控え、クリップボードの文字が同じならそれを貼る。
//! 数式の相対参照はここでずらす。書式は `SetFormat` を重ねるので、元に戻すのは複数歩になる。
//!
//! shortcut: 罫線以外も含めて `FORMAT_STEPS` 回まで。行・列全体を指す参照（`A:A`）はずらさない。
//! 1 歩で戻す・写し切るには ppew-sml に「別の本のセルを貼る」操作が要る。

use std::cell::RefCell;
use std::rc::Rc;

use ppew_sml::{
    BorderChange, BorderSide, BorderTarget, CellFmt, CellRange, FormatChange, LineStyle, Value,
    Workbook,
};

use crate::chart_render::{SHEET_MAX_COLS, SHEET_MAX_ROWS};
use crate::formula_input::{self, CellRef};
use crate::render_format::Merge;

/// 1回の貼り付けで当てる書式の操作の上限（元に戻せる歩数を使い切らない）。
pub(crate) const FORMAT_STEPS: usize = 50;

struct Cell {
    /// 貼る範囲の中の場所。
    at: (usize, usize),
    /// 元の場所（数式の参照をずらす元）。
    from: (usize, usize),
    input: String,
    /// 「値だけ」で入れる文字。
    value: String,
    fmt: CellFmt,
}

pub(crate) struct Carried {
    /// クリップボードに書いた文字。
    text: String,
    cells: Vec<Cell>,
    merges: Vec<(usize, usize, usize, usize)>,
    /// 条件付き書式か入力規則があったか（別の本へは運ばないので知らせる）。
    pub(crate) rules: bool,
    /// 元の本の既定の書式（フォント名・大きさ）。
    base: CellFmt,
}

thread_local! {
    // 画面は1本のスレッドで動くので、窓をまたいで届く。
    static LAST: RefCell<Option<Rc<Carried>>> = const { RefCell::new(None) };
}

pub(crate) fn remember(c: Carried) {
    LAST.with(|l| *l.borrow_mut() = Some(Rc::new(c)));
}

/// クリップボードの文字が、控えたコピーのものならそれ。
pub(crate) fn matching(same: impl Fn(&str) -> bool) -> Option<Rc<Carried>> {
    LAST.with(|l| l.borrow().clone()).filter(|c| same(&c.text))
}

/// `rows`（昇順。絞り込みで隠れた行は抜いてある）× `cols`（両端を含む）を控える。
pub(crate) fn read(
    wb: &Workbook,
    sheet: u32,
    rows: &[usize],
    cols: (usize, usize),
    merges: &[Merge],
    text: String,
) -> Carried {
    let row = |r: usize| rows.binary_search(&r).ok();
    let mut keys: Vec<(usize, usize)> = wb
        .non_empty_cells(sheet)
        .chain(wb.styled_cells(sheet))
        .map(|(r, c)| (r as usize, c as usize))
        .filter(|&(r, c)| (cols.0..=cols.1).contains(&c) && row(r).is_some())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let cells = keys
        .into_iter()
        .filter_map(|(r, c)| {
            let (r1, c1) = (r as i32 + 1, c as i32 + 1);
            let input = wb.cell_input(sheet, r1, c1);
            let value = match wb.value(sheet, r1, c1) {
                Value::Number(n) if input.starts_with('=') => n.to_string(),
                Value::Text(t) if input.starts_with('=') => format!("'{t}"),
                Value::Bool(b) if input.starts_with('=') => b.to_string().to_uppercase(),
                Value::Error(e) if input.starts_with('=') && e == "#CIRC!" => "0".into(),
                Value::Error(e) if input.starts_with('=') => e,
                Value::Empty if input.starts_with('=') => String::new(),
                // 数・日付・式に読めそうな文字（"001"・"1/2" など）は文字のまま入れる。
                Value::Text(t) if looks_typed(&t) => format!("'{t}"),
                _ => input.clone(),
            };
            let input = if input.starts_with('=') {
                input
            } else {
                value.clone()
            };
            Some(Cell {
                at: (row(r)?, c - cols.0),
                from: (r, c),
                input,
                value,
                fmt: wb.cell_style(sheet, r as u32, c as u32),
            })
        })
        .collect();
    let merges = merges
        .iter()
        .filter(|m| m.c0 >= cols.0 && m.c1 <= cols.1)
        .filter_map(|m| {
            let (a, z) = (row(m.r0)?, row(m.r1)?);
            Some((a, m.c0 - cols.0, z, m.c1 - cols.0))
        })
        .collect();
    let at = |r: Option<&usize>, c: usize| (r.map_or(1, |&r| r as i32 + 1), c as i32 + 1);
    let ((r0, c0), (r1, c1)) = (at(rows.first(), cols.0), at(rows.last(), cols.1));
    Carried {
        rules: wb.has_rules(sheet, (r0, c0, r1, c1)),
        text,
        cells,
        merges,
        base: wb.cell_style(sheet, SHEET_MAX_ROWS as u32 - 1, SHEET_MAX_COLS as u32 - 1),
    }
}

fn looks_typed(t: &str) -> bool {
    t.starts_with(['=', '\''])
        || t.chars().any(|c| c.is_ascii_digit())
        || t.eq_ignore_ascii_case("true")
        || t.eq_ignore_ascii_case("false")
}

/// 数式の相対参照を `(dr, dc)` ずらす。他のシートを指すものは None（値を入れる）。
fn shift(formula: &str, dr: isize, dc: isize) -> Option<String> {
    let mut out = formula.to_string();
    for r in formula_input::refs(formula).into_iter().rev() {
        if r.sheet.is_some() {
            return None;
        }
        let moved = |c: CellRef| {
            let row = c.row.checked_add_signed(if c.row_abs { 0 } else { dr })?;
            let col = c.col.checked_add_signed(if c.col_abs { 0 } else { dc })?;
            (row < SHEET_MAX_ROWS && col < SHEET_MAX_COLS).then(|| CellRef { row, col, ..c }.text())
        };
        let text = match (moved(r.a), r.b.map(moved)) {
            (Some(a), None) => a,
            (Some(a), Some(Some(b))) => format!("{a}:{b}"),
            _ => "#REF!".to_string(),
        };
        out.replace_range(r.span, &text);
    }
    Some(out)
}

impl Carried {
    /// 貼る先の左上が `to` のとき、範囲の中の `at` に入れる文字。
    pub(crate) fn input(&self, at: (usize, usize), to: (usize, usize), values: bool) -> String {
        let Ok(i) = self.cells.binary_search_by_key(&at, |c| c.at) else {
            return String::new();
        };
        let c = &self.cells[i];
        if values || !c.input.starts_with('=') {
            return c.value.clone();
        }
        let d = |to: usize, from: usize| to as isize - from as isize;
        shift(&c.input, d(to.0 + at.0, c.from.0), d(to.1 + at.1, c.from.1))
            .unwrap_or_else(|| c.value.clone())
    }

    /// 貼る先の左上が `to` のときの書式の操作（範囲, 差分）。罫線は後。
    pub(crate) fn formats(&self, to: (usize, usize)) -> Vec<(CellRange, FormatChange)> {
        type Group = (FormatChange, Vec<(usize, usize)>);
        fn put(groups: &mut Vec<Group>, change: FormatChange, at: (usize, usize)) {
            match groups.iter_mut().find(|g| g.0 == change) {
                Some(g) => g.1.push(at),
                None => groups.push((change, vec![at])),
            }
        }
        let (mut plain, mut lines) = (Vec::new(), Vec::new());
        for c in &self.cells {
            let change = diff(&c.fmt, &self.base);
            if change != FormatChange::default() {
                put(&mut plain, change, c.at);
            }
            let line = |s: Option<BorderSide>| s.map(|s| (s.style, s.color));
            let f = &c.fmt;
            let sides = [f.top, f.bottom, f.left, f.right].map(line);
            if sides[0].is_some() && sides.iter().all(|s| *s == sides[0]) {
                put(&mut lines, border(BorderTarget::All, sides[0]), c.at);
                continue;
            }
            use BorderTarget::{Bottom, Left, Right, Top};
            for (target, side) in [Top, Bottom, Left, Right].into_iter().zip(sides) {
                if side.is_some() {
                    put(&mut lines, border(target, side), c.at);
                }
            }
        }
        let range = |(r0, c0, r1, c1): (usize, usize, usize, usize)| {
            (
                (to.0 + r0) as i32 + 1,
                (to.1 + c0) as i32 + 1,
                (to.0 + r1) as i32 + 1,
                (to.1 + c1) as i32 + 1,
            )
        };
        let mut out = Vec::new();
        for (change, cells) in plain.into_iter().chain(lines) {
            let target = change.border.map(|b| b.target);
            for (r0, c0, r1, c1) in rects(&cells) {
                // 上下の辺は範囲の端だけに付くので1行ずつ、左右の辺は1列ずつ。
                match target {
                    Some(BorderTarget::Top | BorderTarget::Bottom) => {
                        out.extend((r0..=r1).map(|r| (range((r, c0, r, c1)), change.clone())))
                    }
                    Some(BorderTarget::Left | BorderTarget::Right) => {
                        out.extend((c0..=c1).map(|c| (range((r0, c, r1, c)), change.clone())))
                    }
                    _ => out.push((range((r0, c0, r1, c1)), change.clone())),
                }
            }
        }
        out
    }

    /// 貼る先の左上が `to` のときの結合の範囲。
    pub(crate) fn merges(&self, to: (usize, usize)) -> impl Iterator<Item = CellRange> + '_ {
        self.merges.iter().map(move |&(r0, c0, r1, c1)| {
            (
                (to.0 + r0) as i32 + 1,
                (to.1 + c0) as i32 + 1,
                (to.0 + r1) as i32 + 1,
                (to.1 + c1) as i32 + 1,
            )
        })
    }
}

fn border(target: BorderTarget, line: Option<(LineStyle, u32)>) -> FormatChange {
    FormatChange {
        border: Some(BorderChange { target, line }),
        ..FormatChange::default()
    }
}

/// 既定と違う書式だけ（罫線を除く）。
fn diff(f: &CellFmt, base: &CellFmt) -> FormatChange {
    FormatChange {
        num_fmt: (!f.num_fmt.eq_ignore_ascii_case("general")).then(|| f.num_fmt.clone()),
        font_name: f
            .font_name
            .clone()
            .filter(|_| f.font_name != base.font_name),
        size: (f.size != base.size).then(|| f.size.round() as i32),
        bold: f.bold.then_some(true),
        italic: f.italic.then_some(true),
        underline: f.underline.then_some(true),
        text_color: f
            .text_color
            .filter(|_| f.text_color != base.text_color)
            .map(Some),
        fill: f.fill.map(Some),
        h_align: (f.h_align != base.h_align).then_some(f.h_align),
        v_align: (f.v_align != base.v_align).then_some(f.v_align),
        wrap: f.wrap.then_some(true),
        border: None,
    }
}

/// マスの集まり（行・列の昇順）を長方形にまとめる: 行の中の続きを、同じ幅で続く行とつなぐ。
fn rects(cells: &[(usize, usize)]) -> Vec<(usize, usize, usize, usize)> {
    let mut runs: Vec<(usize, usize, usize)> = Vec::new();
    for &(r, c) in cells {
        match runs.last_mut() {
            Some(x) if x.0 == r && x.2 + 1 == c => x.2 = c,
            _ => runs.push((r, c, c)),
        }
    }
    let mut out: Vec<(usize, usize, usize, usize)> = Vec::new();
    for (r, c0, c1) in runs {
        let above = out
            .iter_mut()
            .rev()
            .find(|x| x.2 + 1 == r && x.1 == c0 && x.3 == c1);
        match above {
            Some(x) => x.2 = r,
            None => out.push((r, c0, r, c1)),
        }
    }
    out
}
