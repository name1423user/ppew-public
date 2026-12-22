//! 版どうしの違い（UX-01「前の版をのぞく」、SPEC AC-046〜）。単位はセルで、値と式を比べる（書式は見ない）。
//!
//! シートは名前で対応させる。shortcut: 行・列の挿入削除はずれとして全部違いに出る（並びを追う比較は
//! 第4段階の「変更の比較」で要るなら足す）。数式の木をたどるので [`crate::on_calc_stack`] の上で呼ぶ。

use std::collections::BTreeSet;

use crate::{Value, Workbook};

/// 1セルの中身。
#[derive(Debug, Clone, PartialEq)]
pub struct CellState {
    pub formula: Option<String>,
    pub value: Value,
    /// 画面に出す文字（値の表示）。
    pub text: String,
}

impl CellState {
    /// このセルと同じ中身にするための入力。値が文字なら、式・数・真偽と読まれないようにする。
    pub fn input(&self) -> String {
        if let Some(f) = &self.formula {
            return f.clone();
        }
        match &self.value {
            Value::Empty => String::new(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string().to_uppercase(),
            Value::Error(e) => e.clone(),
            Value::Text(t) => {
                let looks = t.starts_with(|c: char| {
                    c.is_ascii_digit() || "=+-@'$€¥.(#".contains(c) || c == ' '
                }) || t.eq_ignore_ascii_case("true")
                    || t.eq_ignore_ascii_case("false");
                if looks { format!("'{t}") } else { t.clone() }
            }
        }
    }
}

/// 違うセル1つ。行・列は 1 始まり。
#[derive(Debug, Clone, PartialEq)]
pub struct CellDiff {
    pub sheet: String,
    pub row: i32,
    pub col: i32,
    pub then: CellState,
    pub now: CellState,
}

impl CellDiff {
    /// 入力（式か定数）が違う。偽なら、式は同じで計算の結果だけが違う（戻しても変わらない）。
    pub fn restorable(&self) -> bool {
        match (&self.then.formula, &self.now.formula) {
            (None, None) => self.then.value != self.now.value,
            (a, b) => a != b,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct VersionDiff {
    /// この版のシートの順、行、列の順。
    pub cells: Vec<CellDiff>,
    /// いまだけにあるシート。
    pub only_now: Vec<String>,
    /// この版だけにあるシート。
    pub only_then: Vec<String>,
    /// 上限で打ち切った。
    pub truncated: bool,
}

impl Workbook {
    fn state_at(&self, sheet: Option<u32>, row: i32, col: i32) -> CellState {
        let Some(s) = sheet else {
            return CellState {
                formula: None,
                value: Value::Empty,
                text: String::new(),
            };
        };
        CellState {
            formula: self.formula_text(s, row, col, false),
            value: self.value(s, row, col),
            text: self.cell_text(s, row, col),
        }
    }

    fn filled(&self, sheet: Option<u32>) -> BTreeSet<(i32, i32)> {
        sheet
            .and_then(|s| self.model.workbook.worksheet(s).ok())
            .map(|ws| ws.sheet_data.cells().map(|(r, c, _)| (r, c)).collect())
            .unwrap_or_default()
    }

    /// いま（`self`）と `then` の違うセル。`max` 個で打ち切る。
    pub fn diff_from(&self, then: &Workbook, max: usize) -> VersionDiff {
        let (now_names, then_names) = (self.sheet_names(), then.sheet_names());
        let missing = |a: &[String], b: &[String]| -> Vec<String> {
            a.iter().filter(|n| !b.contains(n)).cloned().collect()
        };
        let mut out = VersionDiff {
            only_now: missing(&now_names, &then_names),
            only_then: missing(&then_names, &now_names),
            ..Default::default()
        };
        for (t, name) in then_names.iter().enumerate() {
            let t = Some(t as u32);
            let n = now_names.iter().position(|x| x == name).map(|i| i as u32);
            let mut at = then.filled(t);
            at.extend(self.filled(n));
            for (row, col) in at {
                let (a, b) = (then.state_at(t, row, col), self.state_at(n, row, col));
                if a.formula == b.formula && a.value == b.value {
                    continue;
                }
                if out.cells.len() >= max {
                    out.truncated = true;
                    return out;
                }
                out.cells.push(CellDiff {
                    sheet: name.clone(),
                    row,
                    col,
                    then: a,
                    now: b,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edit, new_workbook};

    fn book(cells: &[(i32, i32, &str)]) -> Workbook {
        let mut wb = new_workbook().unwrap();
        for &(row, col, text) in cells {
            wb.apply(Edit::SetInput {
                sheet: 0,
                row,
                col,
                text: text.into(),
            })
            .unwrap();
        }
        wb
    }

    #[test]
    fn version_diff_finds_values_and_formulas_and_restores_them() {
        let then = book(&[
            (1, 1, "5"),
            (1, 2, "=A1*2"),
            (2, 1, "'=1+1"),
            (3, 1, "abc"),
            (4, 1, "'007"),
        ]);
        let mut now = book(&[(1, 1, "7"), (1, 2, "=A1*2"), (3, 1, "abc"), (5, 1, "new")]);
        let d = now.diff_from(&then, 100);
        let at: Vec<_> = d
            .cells
            .iter()
            .map(|c| (c.row, c.col, c.restorable()))
            .collect();
        // B1 は式が同じで結果だけ違う。
        assert_eq!(
            at,
            [
                (1, 1, true),
                (1, 2, false),
                (2, 1, true),
                (4, 1, true),
                (5, 1, true)
            ]
        );
        assert!(!d.truncated);
        let cells = d
            .cells
            .iter()
            .filter(|c| c.restorable())
            .map(|c| (c.row, c.col, c.then.input()))
            .collect();
        now.apply(Edit::SetInputs { sheet: 0, cells }).unwrap();
        assert_eq!(now.diff_from(&then, 100).cells, []);
        let cut = book(&[]).diff_from(&then, 1);
        assert!(cut.truncated && cut.cells.len() == 1);
    }
}
