//! データの掃除（docs/UX-IDEAS.md UX-08、AC-036）。画面なしの中身。
//!
//! `clean_scan` は調べるだけで何も変えない。文字のセルは文字として読み、式として評価しない
//! （数式のセルは直さない）。`apply_clean` は選んだ候補だけを1歩の操作にして当てる。

use crate::edit::{Applied, CellRange, Edit, PASTE_MAX_CELLS};
use crate::{Value, Workbook, in_grid};
use ironcalc::base::types::Cell;
use std::collections::HashMap;

/// 候補の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanKind {
    /// 文字の日付を日付にする。
    Date,
    /// 全角の数字や「1冊」などを数にする（頭の0と16桁以上は文字のまま半角にする）。
    Number,
    /// 前後と連続の空白を除く。
    Space,
    /// 上の行と同じ行を削除する。
    DuplicateRow,
}

/// 直せる候補。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub kind: CleanKind,
    /// 行（1 始まり）。
    pub row: i32,
    /// 列（1 始まり）。同じ行の候補は 0。
    pub col: i32,
    /// 直す前の文字（同じ行の候補は空）。
    pub before: String,
    /// 直した後。2つなら読み方を決められないので聞く（`apply_clean` には1つにして渡す）。
    /// 同じ行の候補は空。
    pub after: Vec<String>,
    /// 同じ行の候補の、残る方の行。
    pub same_as: Option<i32>,
    /// 初めから選んでおくか（聞く日付と同じ行は false）。
    pub selected: bool,
}

const SPACES: [char; 4] = [' ', '\u{3000}', '\u{a0}', '\t'];
const UNITS: [&str; 18] = [
    "冊", "個", "本", "枚", "人", "件", "円", "台", "回", "点", "箱", "袋", "匹", "頭", "着", "足",
    "名", "部",
];

/// 全角の英数字・記号・空白を半角にする。
fn half(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            '\u{3000}' | '\u{a0}' => ' ',
            '\u{2212}' => '-',
            c => c,
        })
        .collect()
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// 数にできる文字なら (直した後, 数にするか)。`false` は半角にするだけで文字のまま。
fn number_form(s: &str) -> Option<(String, bool)> {
    let h = half(s);
    let h = h.trim();
    let body = UNITS
        .iter()
        .find_map(|u| h.strip_suffix(u))
        .map_or(h, str::trim_end);
    let abs = body.strip_prefix('-').unwrap_or(body);
    let (int, frac) = match abs.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (abs, None),
    };
    if frac.is_some_and(|f| !digits(f)) {
        return None;
    }
    let mut groups = int.split(',');
    let first = groups.next().unwrap_or("");
    let rest: Vec<&str> = groups.collect();
    if !digits(first)
        || (!rest.is_empty() && first.len() > 3)
        || rest.iter().any(|g| g.len() != 3 || !digits(g))
    {
        return None;
    }
    let len = int.bytes().filter(u8::is_ascii_digit).count() + frac.map_or(0, str::len);
    // 頭の0（0012）と、数にすると桁が落ちる長い番号は文字のまま
    if (first.len() > 1 && first.starts_with('0')) || len > 15 {
        return (h != s).then(|| (h.to_string(), false));
    }
    Some((body.to_string(), true))
}

/// 文字の日付の読み方（1つなら決まり、2つなら聞く）。日付でなければ空。
fn date_forms(s: &str) -> Vec<String> {
    let h = half(s);
    let h = h.trim();
    let ymd = |y: &str, m: &str, d: &str| -> Option<String> {
        let num = |v: &str, max: usize| {
            (digits(v) && v.len() <= max)
                .then(|| v.parse::<u32>().ok())
                .flatten()
        };
        let (y, m, d) = (num(y, 4)?, num(m, 2)?, num(d, 2)?);
        let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
        let last = match m {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => 28 + u32::from(leap),
            _ => return None,
        };
        ((1900..=9999).contains(&y) && (1..=last).contains(&d)).then(|| format!("{y}/{m}/{d}"))
    };
    if let Some((y, rest)) = h.split_once('年') {
        let md = rest.strip_suffix('日').and_then(|r| r.split_once('月'));
        return match md {
            Some((m, d)) if y.len() == 4 => ymd(y, m, d).into_iter().collect(),
            _ => Vec::new(),
        };
    }
    let Some(sep) = h.chars().find(|c| matches!(c, '/' | '-' | '.')) else {
        return Vec::new();
    };
    let p: Vec<&str> = h.split(sep).collect();
    let [a, b, c] = p[..] else {
        return Vec::new();
    };
    if a.len() == 4 {
        return ymd(a, b, c).into_iter().collect();
    }
    // 年が後ろ: 月/日 と 日/月 の両方を試す
    if c.len() != 4 {
        return Vec::new();
    }
    let mut out: Vec<String> = [ymd(c, a, b), ymd(c, b, a)].into_iter().flatten().collect();
    out.dedup();
    out
}

/// 前後の空白を除き、連続する空白は最初の1つにする。
fn squeeze(s: &str) -> String {
    let mut out = String::new();
    let mut prev = false;
    for c in s.trim_matches(SPACES).chars() {
        let space = SPACES.contains(&c);
        if !(space && prev) {
            out.push(c);
        }
        prev = space;
    }
    out
}

/// 文字として入れる入力。IronCalc が数・日付・式・真偽・リンクと読む文字には `'` を付ける。
fn text_input(s: &str) -> String {
    let lower = s.to_lowercase();
    let risky = s.bytes().any(|b| b.is_ascii_digit())
        || s.starts_with(['=', '+', '-', '\'', '#', '@'])
        || matches!(lower.trim(), "true" | "false" | "inf" | "infinity" | "nan")
        || s.contains('@')
        || s.contains("://")
        || lower.contains("www.");
    if risky {
        format!("'{s}")
    } else {
        s.to_string()
    }
}

/// 1つの文字のセルの候補（日付、数、空白の順で最初に当たる1つ）。
fn check_text(s: &str) -> Option<(CleanKind, Vec<String>)> {
    let dates = date_forms(s);
    if !dates.is_empty() {
        return Some((CleanKind::Date, dates));
    }
    if let Some((after, _)) = number_form(s) {
        return Some((CleanKind::Number, vec![after]));
    }
    let after = squeeze(s);
    (after != s).then(|| (CleanKind::Space, vec![after]))
}

impl Workbook {
    /// `range` の中の直せる候補を返す（何も変えない）。範囲は使用範囲で切る。
    /// 同じ行は、シートの使っている列全部の値が同じ行（空の行は除く）。
    pub fn clean_scan(&self, sheet: u32, range: CellRange) -> Result<Vec<Candidate>, String> {
        let (r0, c0, r1, c1) = range;
        if !(in_grid(r0, c0) && in_grid(r1, c1) && r0 <= r1 && c0 <= c1) {
            return Err("範囲が正しくありません".to_string());
        }
        let ws = self.model.workbook.worksheet(sheet)?;
        let (last_row, last_col) = self.sheet_dims(sheet);
        let r1 = r1.min(last_row);
        let rows = u64::try_from(r1 - r0 + 1).unwrap_or(0);
        if rows.saturating_mul(u64::try_from(last_col).unwrap_or(0)) > PASTE_MAX_CELLS {
            return Err("調べる範囲が広すぎます".to_string());
        }
        let mut cells = Vec::new();
        let mut dups = Vec::new();
        let mut seen: HashMap<String, i32> = HashMap::new();
        for row in r0..=r1 {
            let values: Vec<Value> = (1..=last_col).map(|c| self.value(sheet, row, c)).collect();
            for col in c0..=c1.min(last_col) {
                let Some(Value::Text(s)) = values.get(col as usize - 1) else {
                    continue;
                };
                let constant = ws.cell(row, col).is_some_and(|c| {
                    c.get_formula().is_none() && !matches!(*c, Cell::SpillCell { .. })
                });
                if !constant {
                    continue;
                }
                if let Some((kind, after)) = check_text(s) {
                    cells.push(Candidate {
                        kind,
                        row,
                        col,
                        before: s.clone(),
                        selected: after.len() == 1,
                        after,
                        same_as: None,
                    });
                }
            }
            if values.iter().all(|v| *v == Value::Empty) {
                continue;
            }
            let first = *seen.entry(format!("{values:?}")).or_insert(row);
            if first != row {
                dups.push(Candidate {
                    kind: CleanKind::DuplicateRow,
                    row,
                    col: 0,
                    before: String::new(),
                    after: Vec::new(),
                    same_as: Some(first),
                    selected: false,
                });
            }
        }
        cells.append(&mut dups);
        Ok(cells)
    }

    /// `picks`（`clean_scan` の候補のうち選んだもの。`selected` は見ない）だけを当てる。1回の元に戻すで
    /// 全部戻る。調べた後に表が変わった候補や、読み方を選んでいない日付があれば、何も変えない。
    pub fn apply_clean(
        &mut self,
        sheet: u32,
        range: CellRange,
        picks: &[Candidate],
    ) -> Result<Applied, String> {
        let now = self.clean_scan(sheet, range)?;
        let now: HashMap<(i32, i32), &Candidate> =
            now.iter().map(|c| ((c.row, c.col), c)).collect();
        let mut cells = Vec::new();
        let mut delete_rows = Vec::new();
        for p in picks {
            let stale = || "表が変わっているため、もう一度調べてください".to_string();
            let c = now.get(&(p.row, p.col)).ok_or_else(stale)?;
            if (c.kind, &c.before, c.same_as) != (p.kind, &p.before, p.same_as)
                || !p.after.iter().all(|a| c.after.contains(a))
            {
                return Err(stale());
            }
            if p.kind == CleanKind::DuplicateRow {
                delete_rows.push(p.row);
                continue;
            }
            let [after] = &p.after[..] else {
                return Err("日付の読み方を選んでください".to_string());
            };
            let input = match p.kind {
                CleanKind::Date => after.clone(),
                CleanKind::Number if number_form(after) == Some((after.clone(), true)) => {
                    after.clone()
                }
                _ => text_input(after),
            };
            cells.push((p.row, p.col, input));
        }
        if delete_rows.is_empty() {
            self.apply(Edit::SetInputs { sheet, cells })
        } else {
            delete_rows.sort_unstable();
            delete_rows.dedup();
            self.apply(Edit::Clean {
                sheet,
                cells,
                delete_rows,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: CellRange = (1, 1, 1_048_576, 16_384);

    fn book(rows: &[&[&str]]) -> Workbook {
        let mut wb = crate::new_workbook().unwrap();
        for (r, row) in rows.iter().enumerate() {
            for (c, t) in row.iter().enumerate() {
                // `'` で文字のまま入れる（CSV を開いた状態と同じ）
                let t = if t.is_empty() || t.starts_with('=') {
                    t.to_string()
                } else {
                    format!("'{t}")
                };
                wb.set_input(0, r as i32 + 1, c as i32 + 1, &t).unwrap();
            }
        }
        wb
    }

    fn column(wb: &Workbook, col: i32, rows: i32) -> Vec<Value> {
        (1..=rows).map(|r| wb.value(0, r, col)).collect()
    }

    fn text(s: &str) -> Value {
        Value::Text(s.to_string())
    }

    #[test]
    fn clean_reads_numbers_dates_and_spaces() {
        let one = |s| check_text(s);
        let num = |a: &str| Some((CleanKind::Number, vec![a.to_string()]));
        assert_eq!(one("１，２３４"), num("1,234"));
        assert_eq!(one("1冊"), num("1"));
        assert_eq!(one("−１．５"), num("-1.5"));
        assert_eq!(one("００１２"), num("0012"));
        assert_eq!(number_form("００１２"), Some(("0012".to_string(), false)));
        assert_eq!(
            number_form("123456789012345"),
            Some(("123456789012345".to_string(), true))
        );
        assert_eq!(one("1234567890123456"), None);
        for keep in [
            "0012",
            "1,23",
            "冊",
            "090-1234-5678",
            "1冊目",
            "12月1日",
            "りんご",
        ] {
            assert_eq!(one(keep), None, "{keep}");
        }
        let date = |a: &[&str]| Some((CleanKind::Date, a.iter().map(|s| s.to_string()).collect()));
        assert_eq!(one("２０２７年１２月１日"), date(&["2027/12/1"]));
        assert_eq!(one("2027-12-01"), date(&["2027/12/1"]));
        assert_eq!(one("13/1/2027"), date(&["2027/1/13"]));
        assert_eq!(one("1/13/2027"), date(&["2027/1/13"]));
        assert_eq!(one("5/5/2027"), date(&["2027/5/5"]));
        assert_eq!(one("12/1/2027"), date(&["2027/12/1", "2027/1/12"]));
        assert_eq!(one("2028/2/29"), date(&["2028/2/29"]));
        assert_eq!(one("2027/2/29"), None);
        let space = |a: &str| Some((CleanKind::Space, vec![a.to_string()]));
        assert_eq!(
            one("\u{3000}山田\u{3000}\u{3000}太郎 "),
            space("山田\u{3000}太郎")
        );
        assert_eq!(one("山田\u{3000}太郎"), None);
        assert_eq!(one(" 0012 "), num("0012"));
    }

    #[test]
    fn clean_scan_changes_nothing_and_skips_formulas() {
        let mut wb = book(&[&["１２", "=\"1冊\""], &["１２", "=\"1冊\""]]);
        let undo_before = wb.history_len();
        let found = wb.clean_scan(0, ALL).unwrap();
        let got: Vec<_> = found
            .iter()
            .map(|c| (c.kind, c.row, c.col, c.same_as, c.selected))
            .collect();
        assert_eq!(
            got,
            [
                (CleanKind::Number, 1, 1, None, true),
                (CleanKind::Number, 2, 1, None, true),
                (CleanKind::DuplicateRow, 2, 0, Some(1), false),
            ]
        );
        assert_eq!(wb.history_len(), undo_before);
        assert_eq!(wb.value(0, 1, 1), text("１２"));
        wb.apply_clean(0, ALL, &[]).unwrap();
        assert_eq!(wb.history_len(), undo_before);
    }

    #[test]
    fn clean_applies_only_picks_and_undoes_in_one_step() {
        let mut wb = book(&[
            &["1冊"],
            &["００１２"],
            &["12/1/2027"],
            &[" =1+1 "],
            &["２"],
        ]);
        let before = column(&wb, 1, 5);
        let mut found = wb.clean_scan(0, ALL).unwrap();
        found.retain(|c| c.row != 5);
        // 読み方を選んでいない日付があれば何も変えない
        assert!(wb.apply_clean(0, ALL, &found).is_err());
        assert_eq!(column(&wb, 1, 5), before);
        found[2].after.truncate(1);
        wb.apply_clean(0, ALL, &found).unwrap();
        assert_eq!(wb.value(0, 1, 1), Value::Number(1.0));
        assert_eq!(wb.value(0, 2, 1), text("0012"));
        // 2027-12-01 のシリアル値
        assert_eq!(wb.value(0, 3, 1), Value::Number(46722.0));
        assert_eq!(wb.value(0, 4, 1), text("=1+1"));
        assert_eq!(wb.value(0, 5, 1), text("２"));
        wb.undo().unwrap().unwrap();
        assert_eq!(column(&wb, 1, 5), before);
    }

    #[test]
    fn clean_deletes_picked_rows_with_fixes_in_one_step() {
        let mut wb = book(&[
            &["a", "１"],
            &["a", "１"],
            &["b", "2"],
            &["a", "１"],
            &["c", "３"],
        ]);
        let before = (column(&wb, 1, 5), column(&wb, 2, 5));
        let found = wb.clean_scan(0, ALL).unwrap();
        let picks: Vec<_> = found
            .iter()
            .filter(|c| c.kind == CleanKind::DuplicateRow || c.row == 5)
            .cloned()
            .collect();
        let applied = wb.apply_clean(0, ALL, &picks).unwrap();
        assert_eq!(applied.structure, Some(0));
        assert_eq!(column(&wb, 1, 3), [text("a"), text("b"), text("c")]);
        assert_eq!(wb.value(0, 1, 2), text("１"));
        assert_eq!(wb.value(0, 3, 2), Value::Number(3.0));
        assert_eq!(wb.sheet_dims(0).0, 3);
        wb.undo().unwrap().unwrap();
        assert_eq!((column(&wb, 1, 5), column(&wb, 2, 5)), before);
        wb.redo().unwrap().unwrap();
        assert_eq!(column(&wb, 1, 3), [text("a"), text("b"), text("c")]);
    }

    #[test]
    fn clean_refuses_stale_picks_and_too_wide_ranges() {
        let mut wb = book(&[&["１"]]);
        let found = wb.clean_scan(0, ALL).unwrap();
        wb.set_input(0, 1, 1, "'２").unwrap();
        assert!(wb.apply_clean(0, ALL, &found).is_err());
        assert_eq!(wb.value(0, 1, 1), text("２"));
        assert!(wb.clean_scan(0, (2, 1, 1, 1)).is_err());
        let max = PASTE_MAX_CELLS as i32;
        wb.set_input(0, max / 2, 2, "x").unwrap();
        assert!(wb.clean_scan(0, ALL).is_ok());
        wb.set_input(0, max / 2 + 1, 2, "x").unwrap();
        assert!(wb.clean_scan(0, ALL).is_err());
    }
}
