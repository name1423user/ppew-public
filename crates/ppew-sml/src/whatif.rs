//! 試し書き（docs/UX-IDEAS.md UX-09、SPEC AC-041〜）。数のセルを仮の値にした結果を調べる。
//!
//! 仮の値は本の写しに入れて計算する。元の本（値・元に戻す履歴・変更の印・保存）には触らない。

use std::collections::HashSet;

use ironcalc::base::cell::CellValue;
use ironcalc::base::types::Cell;

use crate::{CellRange, Workbook, on_calc_stack};

/// 一度に動かせるセルの数。
pub const TRIAL_INPUT_MAX: usize = 8;
/// 返す結果の数の上限。
const OUTCOMES_MAX: usize = 40;
/// 依存をたどるセルの数の上限。
const DEPENDENTS_MAX: usize = 200;

type Pos = (u32, i32, i32);

/// 動かす数のセル。
#[derive(Debug, Clone, PartialEq)]
pub struct TrialCell {
    pub at: Pos,
    /// 本に入っている数。
    pub base: f64,
    /// 本の画面の文字。
    pub text: String,
    /// 百分率の表示形式（打つ値と見せる値を % にする）。
    pub percent: bool,
}

/// 依存する数式セル1つの「今 → 試し」。
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub at: Pos,
    pub now: String,
    pub tried: String,
    /// 符号つきの差。数でない・変わらないときは `None`。
    pub diff: Option<String>,
    pub changed: bool,
}

/// 試しの結果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trial {
    /// 動かすセルの画面の文字（`inputs` の順）。
    pub inputs: Vec<String>,
    pub outcomes: Vec<Outcome>,
    /// `outcomes` に入りきらなかった数。
    pub more: usize,
}

/// 試し書きの作業場（本の写し）。
pub struct WhatIf {
    /// `Drop` で取り出すまで必ず `Some`。
    scratch: Option<Workbook>,
    inputs: Vec<TrialCell>,
    /// 式で依存するセル（近い順）。
    dependents: Vec<Pos>,
    /// すべての数式セル（依存を追えない式の変化も拾う）と、試す前の写しでの値・本の画面の文字。
    formulas: Vec<(Pos, CellValue, String)>,
}

impl Drop for WhatIf {
    /// 数式の木の解放も再帰するので、大きなスタックで捨てる（D-083）。
    fn drop(&mut self) {
        if let Some(wb) = self.scratch.take() {
            let _ = on_calc_stack(move || drop(wb));
        }
    }
}

const MSG: &str = "試しの計算に失敗しました";

impl Workbook {
    fn raw_value(&self, (s, r, c): Pos) -> CellValue {
        self.model
            .get_cell_value_by_index(s, r, c)
            .unwrap_or(CellValue::None)
    }

    fn num_fmt(&self, (s, r, c): Pos) -> String {
        self.model
            .get_style_for_cell(s, r, c)
            .map(|x| x.num_fmt)
            .unwrap_or_default()
    }

    /// 範囲の中の、数が打ち込まれたセル（数式でない）。上・左から `TRIAL_INPUT_MAX` 個まで。
    pub fn trial_cells(&self, sheet: u32, (r0, c0, r1, c1): CellRange) -> Vec<(i32, i32)> {
        let Ok(ws) = self.model.workbook.worksheet(sheet) else {
            return Vec::new();
        };
        let mut out: Vec<(i32, i32)> = ws
            .sheet_data
            .cells()
            .filter(|(r, c, cell)| {
                (r0..=r1).contains(r)
                    && (c0..=c1).contains(c)
                    && matches!(&**cell, Cell::NumberCell { .. })
            })
            .map(|(r, c, _)| (r, c))
            .collect();
        out.sort_unstable();
        out.truncate(TRIAL_INPUT_MAX);
        out
    }

    /// `cells`（`trial_cells` の結果）を動かす作業場を作る。本は変えない。
    pub fn what_if(&self, sheet: u32, cells: &[(i32, i32)]) -> Result<WhatIf, String> {
        let mut inputs = Vec::new();
        for &(r, c) in cells.iter().take(TRIAL_INPUT_MAX) {
            let at = (sheet, r, c);
            if let CellValue::Number(base) = self.raw_value(at)
                && self.formula_text(sheet, r, c, false).is_none()
            {
                inputs.push(TrialCell {
                    at,
                    base,
                    text: self.cell_text(sheet, r, c),
                    percent: self.num_fmt(at).contains('%'),
                });
            }
        }
        if inputs.is_empty() {
            return Err("動かせる数のセルがありません".into());
        }
        let mut scratch = self.save_copy().map_err(|_| MSG.to_string())?;
        let from: Vec<Pos> = inputs.iter().map(|x| x.at).collect();
        let (dependents, formulas) = on_calc_stack(|| {
            scratch.recalculate().map_err(|_| MSG.to_string())?;
            let dependents = scratch.dependents(&from, DEPENDENTS_MAX);
            let mut formulas = Vec::new();
            for (i, ws) in scratch.model.workbook.worksheets.iter().enumerate() {
                for (r, c, cell) in ws.sheet_data.cells() {
                    if cell.get_formula().is_some() || matches!(&*cell, Cell::SpillCell { .. }) {
                        let at = (i as u32, r, c);
                        formulas.push((at, scratch.raw_value(at), self.cell_text(at.0, r, c)));
                    }
                }
            }
            Ok::<_, String>((dependents, formulas))
        })
        .map_err(|_| MSG.to_string())??;
        Ok(WhatIf {
            scratch: Some(scratch),
            inputs,
            dependents,
            formulas,
        })
    }
}

/// 差を、そのセルの表示に合わせて符号つきで（百分率は %、桁区切りつき、小数は2桁まで）。
fn diff_text(d: f64, percent: bool) -> Option<String> {
    let shown = if percent { d * 100.0 } else { d };
    let cents = (shown.abs() * 100.0).round();
    if !cents.is_finite() {
        return None;
    }
    let sign = if d < 0.0 { "-" } else { "+" };
    if cents == 0.0 {
        return Some(format!("{sign}0.01 未満"));
    }
    let whole = format!("{:.0}", (cents / 100.0).trunc());
    let mut out = String::from(sign);
    for (i, ch) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    let frac = cents % 100.0;
    if frac > 0.0 {
        let f = format!("{frac:02.0}");
        out.push('.');
        out.push_str(f.trim_end_matches('0'));
    }
    if percent {
        out.push('%');
    }
    Some(out)
}

impl WhatIf {
    pub fn inputs(&self) -> &[TrialCell] {
        &self.inputs
    }

    /// `values`（`inputs` の順）を入れて計算し、結果を返す。
    pub fn run(&mut self, values: &[f64]) -> Result<Trial, String> {
        let Some(wb) = self.scratch.as_mut() else {
            return Err(MSG.into());
        };
        let inputs = &self.inputs;
        let (dependents, formulas) = (&self.dependents, &self.formulas);
        on_calc_stack(|| {
            for (cell, &v) in inputs.iter().zip(values) {
                let (s, r, c) = cell.at;
                if !v.is_finite() {
                    return Err("数を入れてください".to_string());
                }
                wb.model.update_cell_with_number(s, r, c, v)?;
            }
            wb.recalculate().map_err(|_| MSG.to_string())?;
            let now: std::collections::HashMap<Pos, (&CellValue, &String)> =
                formulas.iter().map(|(p, v, t)| (*p, (v, t))).collect();
            let listed: HashSet<Pos> = dependents.iter().copied().collect();
            let changed_elsewhere = formulas
                .iter()
                .filter(|(p, v, _)| !listed.contains(p) && wb.raw_value(*p) != *v)
                .map(|(p, _, _)| *p);
            let mut all: Vec<Pos> = dependents.clone();
            all.extend(changed_elsewhere);
            let more = all.len().saturating_sub(OUTCOMES_MAX);
            let outcomes = all
                .into_iter()
                .filter_map(|at| {
                    let &(before, text) = now.get(&at)?;
                    let after = wb.raw_value(at);
                    let changed = after != *before;
                    let diff = match (before, &after) {
                        (CellValue::Number(a), CellValue::Number(b)) if changed => {
                            diff_text(b - a, wb.num_fmt(at).contains('%'))
                        }
                        _ => None,
                    };
                    Some(Outcome {
                        at,
                        now: text.clone(),
                        tried: if changed {
                            wb.cell_text(at.0, at.1, at.2)
                        } else {
                            text.clone()
                        },
                        diff,
                        changed,
                    })
                })
                .take(OUTCOMES_MAX)
                .collect();
            Ok(Trial {
                inputs: inputs
                    .iter()
                    .map(|x| wb.cell_text(x.at.0, x.at.1, x.at.2))
                    .collect(),
                outcomes,
                more,
            })
        })
        .map_err(|_| MSG.to_string())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{new_workbook, open_xlsx_bytes, save_xlsx_new};

    /// A1=10（冊）, B1=500（単価）, C1=A1*B1, D1=10000-C1, E1 は無関係, F1 は OFFSET。
    fn book() -> Workbook {
        let mut wb = new_workbook().expect("new");
        for (c, v) in [
            "10",
            "500",
            "=A1*B1",
            "=10000-C1",
            "=1+1",
            "=OFFSET(B1,0,-1)",
        ]
        .into_iter()
        .enumerate()
        {
            wb.set_input(0, 1, c as i32 + 1, v).expect("input");
        }
        let bytes = save_xlsx_new(&wb).expect("save");
        open_xlsx_bytes(&bytes).expect("open")
    }

    fn row(t: &Trial) -> Vec<(i32, &str, &str, Option<&str>)> {
        t.outcomes
            .iter()
            .map(|o| (o.at.2, o.now.as_str(), o.tried.as_str(), o.diff.as_deref()))
            .collect()
    }

    #[test]
    fn whatif_picks_typed_numbers_only() {
        let wb = book();
        assert_eq!(wb.trial_cells(0, (1, 1, 9, 9)), [(1, 1), (1, 2)]);
        assert_eq!(wb.trial_cells(0, (1, 3, 1, 6)), []);
        assert_eq!(wb.trial_cells(9, (1, 1, 9, 9)), []);
        assert!(wb.what_if(0, &[(1, 3)]).is_err());
    }

    /// 保存した中身。docProps/core.xml は更新時刻（秒）が入るので比べない。
    fn parts(wb: &Workbook) -> Vec<(String, Vec<u8>)> {
        let bytes = save_xlsx_new(wb).expect("save");
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
        (0..zip.len())
            .filter_map(|i| {
                let mut f = zip.by_index(i).expect("part");
                let mut data = Vec::new();
                std::io::Read::read_to_end(&mut f, &mut data).expect("read");
                let name = f.name().expect("name").into_owned();
                (name != "docProps/core.xml").then_some((name, data))
            })
            .collect()
    }

    #[test]
    fn whatif_follows_dependents_and_leaves_the_book_alone() {
        let wb = book();
        let before = parts(&wb);
        let mut sim = wb.what_if(0, &[(1, 1)]).expect("sim");
        assert_eq!(sim.inputs()[0].base, 10.0);
        let same = sim.run(&[10.0]).expect("run");
        assert!(same.outcomes.iter().all(|o| !o.changed && o.now == o.tried));
        let t = sim.run(&[20.0]).expect("run");
        assert_eq!(t.inputs, ["20"]);
        // C1（直接）→ D1（その先）の順。OFFSET は式で追えないが値が変わるので入る。E1 は出ない。
        assert_eq!(
            row(&t),
            [
                (3, "5000", "10000", Some("+5,000")),
                (4, "5000", "0", Some("-5,000")),
                (6, "10", "20", Some("+10")),
            ]
        );
        // 戻せば同じになる
        assert!(
            sim.run(&[10.0])
                .expect("run")
                .outcomes
                .iter()
                .all(|o| !o.changed)
        );
        assert!(sim.run(&[f64::NAN]).is_err());
        drop(sim);
        assert_eq!(wb.value(0, 1, 1), crate::Value::Number(10.0));
        assert_eq!(wb.value(0, 1, 3), crate::Value::Number(5000.0));
        assert!(!wb.can_undo() && !wb.can_redo());
        assert!(wb.edited_rows().is_empty());
        assert_eq!(parts(&wb), before);
    }

    #[test]
    fn whatif_diff_text() {
        for (d, pct, want) in [
            (1234567.0, false, "+1,234,567"),
            (-0.5, false, "-0.5"),
            (2.25, false, "+2.25"),
            (0.05, true, "+5%"),
            (0.001, false, "+0.01 未満"),
        ] {
            assert_eq!(diff_text(d, pct).as_deref(), Some(want));
        }
        assert_eq!(diff_text(f64::INFINITY, false), None);
    }
}
