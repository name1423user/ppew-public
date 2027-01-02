//! オートフィル（フィルハンドルのドラッグ。PLAN sheets M3-T05、AC-014）。
//!
//! IronCalc の `UserModel::auto_fill_rows` は使わない（D-043 で UserModel を使わない決め）。中の
//! 連続の判定（sequence_detector.rs、`pub(crate)`）も Excel と違う（数値は等差のときだけ、1セルの
//! 日付・「Item 1」は進まない、日本語の曜日・月が無い）ので、Excel の決まりでここに書く。
//! 書き込み・元に戻す・再計算は貼り付けと同じ `commit_plan`、数式の参照のずらしは `moved_formula`。

use super::clipboard::{ARRAY_COPY, Shift, Write, check_size, intersects, merge_rect};
use super::{CellRange, Done, Pos, StyleLookup};
use crate::{Value, Workbook, in_grid};
use ironcalc::base::formatter::dates;
use ironcalc::base::formatter::lexer::is_likely_date_number_format;
use ironcalc::base::types::{ArrayKind, Cell};
use std::collections::BTreeMap;

const BAD_RANGE: &str = "オートフィルの範囲が正しくありません";
const TOO_LONG: &str = "番号の桁が多すぎるため、オートフィルできません";
const MERGED: &str = "結合したセルを含む範囲には、オートフィルできません";

/// Excel の既定のユーザー設定リスト（日本語版・英語版）。英語は小文字で持ち、大文字小文字を区別せず
/// 比べる。「1月」は数字入りの文字より先にここで見る（12月の次は1月）。
const LISTS: &[&[&str]] = &[
    &["日", "月", "火", "水", "木", "金", "土"],
    &[
        "日曜日",
        "月曜日",
        "火曜日",
        "水曜日",
        "木曜日",
        "金曜日",
        "土曜日",
    ],
    &[
        "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
    ],
    &["sun", "mon", "tue", "wed", "thu", "fri", "sat"],
    &[
        "sunday",
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
    ],
    &[
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ],
    &[
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ],
];

/// 元のセル1つの種類。同じ種類が続くところを1つの連続として扱う。
#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// 数値（日付の書式なら `date`）。
    Num(f64, bool),
    /// 文字の中の最後の数字の並び（前, 数, 桁数, 後）。
    Tagged(String, i128, usize, String),
    /// 数字の並びが長すぎて正確に足せない（断る）。
    TooLong,
    /// ユーザー設定リストの何番目のリストの何番目か（大文字小文字の見本の文字も持つ）。
    Named(usize, usize, String),
    /// 写すだけ（数式・その他の文字・真偽値・エラー・空）。
    Copy,
}

impl Kind {
    /// 同じ連続に入れるか。
    fn joins(&self, other: &Kind) -> bool {
        match (self, other) {
            (Kind::Num(_, a), Kind::Num(_, b)) => a == b,
            (Kind::Tagged(p, _, _, s), Kind::Tagged(q, _, _, t)) => p == q && s == t,
            (Kind::Named(a, ..), Kind::Named(b, ..)) => a == b,
            _ => false,
        }
    }
}

fn classify_text(t: &str) -> Kind {
    let low = t.to_lowercase();
    for (i, list) in LISTS.iter().enumerate() {
        if let Some(j) = list.iter().position(|x| *x == low) {
            return Kind::Named(i, j, t.to_string());
        }
    }
    // 最後の数字の並び（「第1回」「Item 01」「1日」）
    let Some(end) = t.rfind(|c: char| c.is_ascii_digit()).map(|i| i + 1) else {
        return Kind::Copy;
    };
    let start = t[..end]
        .rfind(|c: char| !c.is_ascii_digit())
        .map_or(0, |i| i + t[i..].chars().next().map_or(1, char::len_utf8));
    // 18桁を超える番号も1つずつ正確に増えるように、整数のまま持つ
    match t[start..end].parse::<i128>() {
        Ok(n) => Kind::Tagged(t[..start].to_string(), n, end - start, t[end..].to_string()),
        Err(_) => Kind::TooLong,
    }
}

/// 見本の文字の大文字小文字に合わせる（MON・Mon・mon）。
fn case_like(word: &str, seed: &str) -> String {
    let letters: Vec<char> = seed.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() > 1 && letters.iter().all(|c| c.is_uppercase()) {
        word.to_uppercase()
    } else if letters.first().is_some_and(|c| c.is_uppercase()) {
        let mut cs = word.chars();
        cs.next()
            .map(|c| c.to_uppercase().chain(cs).collect())
            .unwrap_or_default()
    } else {
        word.to_string()
    }
}

/// 有効15桁に丸める（Excel の数値の精度。0.1, 0.2 の次を 0.3 にする）。
fn round15(v: f64) -> f64 {
    format!("{v:.14e}").parse().unwrap_or(v)
}

/// 位置 0..n の値 `ys` の、位置 `x` の値。2つ以上は最小二乗の直線（Excel の線形の連続）、
/// 1つなら `step` ずつ。
fn trend(ys: &[f64], x: f64, step: f64) -> f64 {
    let n = ys.len() as f64;
    if ys.len() < 2 {
        return ys.first().copied().unwrap_or(0.0) + step * x;
    }
    let xm = (n - 1.0) / 2.0;
    let ym = ys.iter().sum::<f64>() / n;
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for (i, y) in ys.iter().enumerate() {
        let dx = i as f64 - xm;
        sxy += dx * (y - ym);
        sxx += dx * dx;
    }
    ym + sxy / sxx * (x - xm)
}

/// Excel の日付のシリアル値（1900/3/1 以降）と (年, 月, 日)。
pub(crate) fn serial_to_ymd(serial: i64) -> (i64, i64, i64) {
    // 1899/12/30 が 0（1900/2/29 の誤りは 3/1 以降には効かない）。Howard Hinnant の civil_from_days
    let z = serial - 25_569 + 719_468; // 1970/1/1 からの日数 + 0000/3/1 起点
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

pub(crate) fn ymd_to_serial(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468 + 25_569
}

fn days_in_month(y: i64, m: i64) -> i64 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    ymd_to_serial(ny, nm, 1) - ymd_to_serial(y, m, 1)
}

/// 日付の連続が「日が同じで月ずつ」なら (最初の年月日, 何か月ずつ)。
// shortcut: 月ずつの判定は「日が全部同じ」だけ（1/31, 2/28 のような月末どうしは日ずつの線形になる）。
// Excel の実物で確かめたら合わせる。
fn month_step(ys: &[f64]) -> Option<((i64, i64, i64), i64)> {
    if ys.len() < 2 || ys.iter().any(|v| v.fract() != 0.0 || *v < 61.0) {
        return None;
    }
    let offset = i64::from(dates::date_offset());
    let ds: Vec<(i64, i64, i64)> = ys
        .iter()
        .map(|v| serial_to_ymd(*v as i64 + offset))
        .collect();
    // mutants: equivalent — `- 1` を `+ 1`・`/ 1` にしても全部の月が同じだけずれ、使うのは差だけ
    let months: Vec<i64> = ds.iter().map(|(y, m, _)| y * 12 + m - 1).collect();
    let step = months[1] - months[0];
    let same_day = ds.iter().all(|d| d.2 == ds[0].2);
    let even = months.windows(2).all(|w| w[1] - w[0] == step);
    (same_day && even && step != 0).then_some((ds[0], step))
}

/// 1つの連続（同じ種類が続く元のセル）の、位置 `x`（0 始まり、元は 0..k）の値。
/// `dir` は元が1つのときの進む向き（下・右へ 1.0、上・左へ -1.0。2つ以上は差で決まる）。
fn series_value(group: &[Kind], x: i64, alone: bool, dir: f64) -> Value {
    let xf = x as f64;
    match group.first() {
        Some(Kind::Num(_, date)) => {
            let ys: Vec<f64> = group
                .iter()
                .filter_map(|k| match k {
                    Kind::Num(v, _) => Some(*v),
                    _ => None,
                })
                .collect();
            if *date && let Some(((y, m, d), step)) = month_step(&ys) {
                let total = y * 12 + (m - 1) + step * x;
                let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
                let nd = d.min(days_in_month(ny, nm));
                let offset = i64::from(dates::date_offset());
                return Value::Number((ymd_to_serial(ny, nm, nd) - offset) as f64);
            }
            // 1セルだけを広げるときの数値は写すだけ（日付は1日ずつ）
            let step = if alone && !date { 0.0 } else { dir };
            Value::Number(round15(trend(&ys, xf, step)))
        }
        Some(Kind::Tagged(pre, _, width, post)) => {
            let ns: Vec<i128> = group
                .iter()
                .filter_map(|k| match k {
                    Kind::Tagged(_, n, ..) => Some(*n),
                    _ => None,
                })
                .collect();
            // 浮動小数点にするのは先頭との差だけ（番号そのものは丸めない）
            let base = ns.first().copied().unwrap_or(0);
            let ys: Vec<f64> = ns.iter().map(|n| (n - base) as f64).collect();
            let step = trend(&ys, xf, dir).round() as i128;
            let n = base.saturating_add(step).unsigned_abs();
            Value::Text(format!("{pre}{n:0width$}{post}"))
        }
        Some(Kind::Named(list, _, seed)) => {
            let ys: Vec<f64> = group
                .iter()
                .filter_map(|k| match k {
                    Kind::Named(_, j, _) => Some(*j as f64),
                    _ => None,
                })
                .collect();
            let names = LISTS.get(*list).copied().unwrap_or(&[]);
            let len = names.len().max(1) as i64;
            let j = (trend(&ys, xf, dir).round() as i64).rem_euclid(len) as usize;
            Value::Text(case_like(names.get(j).copied().unwrap_or(""), seed))
        }
        Some(Kind::Copy | Kind::TooLong) | None => Value::Empty,
    }
}

impl Workbook {
    /// オートフィル（`Edit::AutoFill`）を当てる。
    pub(super) fn run_autofill(
        &mut self,
        sheet: u32,
        from: CellRange,
        to: CellRange,
    ) -> Result<Done, String> {
        let _date = self.model.date_scope();
        let ok = |r: CellRange| in_grid(r.0, r.1) && in_grid(r.2, r.3) && r.0 <= r.2 && r.1 <= r.3;
        if !ok(from) || !ok(to) {
            return Err(BAD_RANGE.to_string());
        }
        let ws = self.model.workbook.worksheet(sheet)?;
        if from == to {
            return Ok((Vec::new(), None));
        }
        let same_cols = (to.1, to.3) == (from.1, from.3);
        let same_rows = (to.0, to.2) == (from.0, from.2);
        // 向き: (縦か, 先へ（下・右）か)。縮めるときは消す範囲
        // mutants: equivalent — `to.2 > from.2` の `>=`（to == from は手前で返す）
        let (vertical, forward, clear) = if same_cols && to.0 == from.0 && to.2 > from.2 {
            (true, true, None)
        // mutants: equivalent — `to.0 < from.0` の `<=`（to == from は手前で返す）
        } else if same_cols && to.2 == from.2 && to.0 < from.0 {
            (true, false, None)
        // mutants: equivalent — `to.3 > from.3` の `>=`（to == from は手前で返す）
        } else if same_rows && to.1 == from.1 && to.3 > from.3 {
            (false, true, None)
        // mutants: equivalent — `to.1 < from.1` の `<=`（to == from は手前で返す）
        } else if same_rows && to.3 == from.3 && to.1 < from.1 {
            (false, false, None)
        // mutants: equivalent — `to.2 < from.2` の `<=`（to == from は手前で返す）
        } else if same_cols && to.0 == from.0 && to.2 < from.2 {
            (true, true, Some((to.2 + 1, from.1, from.2, from.3)))
        // mutants: equivalent — `to.3 < from.3` の `<=`（to == from は手前で返す）
        } else if same_rows && to.1 == from.1 && to.3 < from.3 {
            (false, true, Some((from.0, to.3 + 1, from.2, from.3)))
        } else {
            return Err(BAD_RANGE.to_string());
        };
        let all = (
            from.0.min(to.0),
            from.1.min(to.1),
            from.2.max(to.2),
            from.3.max(to.3),
        );
        // shortcut: 結合に掛かれば断る（Excel は同じ形の結合なら繰り返して埋める）。
        if ws
            .merged_cells
            .iter()
            .any(|m| intersects(merge_rect(m), all))
        {
            return Err(MERGED.to_string());
        }
        self.check_arrays(sheet, all)?;

        let mut plan: BTreeMap<Pos, Write> = BTreeMap::new();
        if let Some(rect) = clear {
            let area = i64::from(rect.2 - rect.0 + 1) * i64::from(rect.3 - rect.1 + 1);
            check_size(area as u64)?;
            for pos in self.cells_in(sheet, rect)? {
                plan.insert(pos, Write::Value(Value::Empty));
            }
            return self.commit_plan(plan, None);
        }
        let fill = if vertical {
            if forward {
                (from.2 + 1, from.1, to.2, to.3)
            } else {
                (to.0, from.1, from.0 - 1, to.3)
            }
        } else if forward {
            (from.0, from.3 + 1, to.2, to.3)
        } else {
            (from.0, to.1, to.2, from.1 - 1)
        };
        let area = i64::from(fill.2 - fill.0 + 1) * i64::from(fill.3 - fill.1 + 1);
        check_size(area as u64)?;

        let names: Vec<String> = self
            .model
            .workbook
            .worksheets
            .iter()
            .map(|w| w.get_name())
            .collect();
        let look = StyleLookup::new(ws);
        // 1本（縦なら列、横なら行）ずつ
        let (lines, len) = if vertical {
            (from.1..=from.3, from.2 - from.0 + 1)
        } else {
            (from.0..=from.2, from.3 - from.1 + 1)
        };
        let reach = if vertical {
            fill.2 - fill.0 + 1
        } else {
            fill.3 - fill.1 + 1
        };
        let n = len as usize;
        let dir = if forward { 1.0 } else { -1.0 };
        for line in lines {
            // 元のセルを、埋める向きの順に（上・左へは元の下端・右端から）
            let at = |i: i32| -> (i32, i32) {
                let k = if forward { i } else { len - 1 - i };
                if vertical {
                    (from.0 + k, line)
                } else {
                    (line, from.1 + k)
                }
            };
            let mut kinds = Vec::with_capacity(n);
            let mut cells = Vec::with_capacity(n);
            for i in 0..len {
                let (r, c) = at(i);
                let cell = ws.cell(r, c).map(std::borrow::Cow::into_owned);
                if matches!(
                    cell,
                    Some(Cell::ArrayFormula {
                        kind: ArrayKind::Cse,
                        ..
                    })
                ) {
                    return Err(ARRAY_COPY.to_string());
                }
                let kind = self.fill_kind(sheet, r, c, cell.as_ref());
                if kind == Kind::TooLong {
                    return Err(TOO_LONG.to_string());
                }
                kinds.push(kind);
                cells.push(cell);
            }
            // 連続の切れ目: 各位置の (連続の始め, 長さ)
            let mut group = vec![(0usize, 1usize); n];
            let mut s = 0;
            // mutants: equivalent — `<=` で増える s == n の回は take(n + 1).skip(n) が空で何も変えない
            while s < n {
                let mut e = s + 1;
                while e < n && kinds[s].joins(&kinds[e]) {
                    e += 1;
                }
                for g in group.iter_mut().take(e).skip(s) {
                    *g = (s, e - s);
                }
                s = e;
            }
            for t in 0..reach {
                let (r, c) = if vertical {
                    if forward {
                        (fill.0 + t, line)
                    } else {
                        (fill.2 - t, line)
                    }
                } else if forward {
                    (line, fill.1 + t)
                } else {
                    (line, fill.3 - t)
                };
                let j = (t % len) as usize;
                let tile = i64::from(t / len) + 1;
                let (sr, sc) = at(j as i32);
                let (g, k) = group[j];
                let write = match (&cells[j], &kinds[j]) {
                    (Some(cell), Kind::Copy) => match cell {
                        Cell::CellFormula { f, s, .. } | Cell::ArrayFormula { f, s, .. } => {
                            let text = self.moved_formula(
                                sheet,
                                *f,
                                (sheet, sr, sc),
                                (sheet, r, c),
                                Shift::Copy,
                                &names,
                            )?;
                            Write::Formula(text, *s, None)
                        }
                        Cell::SpillCell { s, .. } => Write::Cell(Cell::EmptyCell { s: *s }, None),
                        other => Write::Cell(other.clone(), None),
                    },
                    (Some(cell), _) => {
                        let x = tile * k as i64 + (j - g) as i64;
                        let v = series_value(&kinds[g..g + k], x, n == 1, dir);
                        Write::Styled(v, cell.get_style())
                    }
                    (None, _) => {
                        if ws.cell(r, c).is_none() {
                            continue;
                        }
                        Write::Cell(
                            Cell::EmptyCell {
                                s: look.index(ws, sr, sc),
                            },
                            None,
                        )
                    }
                };
                plan.insert((sheet, r, c), write);
            }
        }
        self.commit_plan(plan, None)
    }

    /// 元のセルの種類。数式・真偽値・エラーは写すだけ。
    fn fill_kind(&self, sheet: u32, r: i32, c: i32, cell: Option<&Cell>) -> Kind {
        match cell {
            Some(Cell::NumberCell { v, .. }) => {
                let date = self
                    .model
                    .get_style_for_cell(sheet, r, c)
                    .is_ok_and(|s| is_likely_date_number_format(&s.num_fmt));
                Kind::Num(*v, date)
            }
            Some(Cell::SharedString { .. }) => match self.value(sheet, r, c) {
                Value::Text(t) => classify_text(&t),
                _ => Kind::Copy,
            },
            _ => Kind::Copy,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autofill_dates_round_trip() {
        // 2026/1/1 = 46023、1900/3/1 = 61、2024/2/29 = 45351
        assert_eq!(serial_to_ymd(46023), (2026, 1, 1));
        assert_eq!(ymd_to_serial(2026, 1, 1), 46023);
        assert_eq!(serial_to_ymd(61), (1900, 3, 1));
        assert_eq!(serial_to_ymd(45351), (2024, 2, 29));
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2026, 12), 31);
    }

    #[test]
    fn autofill_text_kinds() {
        assert_eq!(
            classify_text("第1回"),
            Kind::Tagged("第".into(), 1, 1, "回".into())
        );
        assert_eq!(
            classify_text("Item 09"),
            Kind::Tagged("Item ".into(), 9, 2, String::new())
        );
        assert_eq!(classify_text("12月"), Kind::Named(2, 11, "12月".into()));
        assert_eq!(classify_text("MON"), Kind::Named(3, 1, "MON".into()));
        assert_eq!(classify_text("abc"), Kind::Copy);
        assert_eq!(case_like("tue", "MON"), "TUE");
        assert_eq!(case_like("tue", "Mon"), "Tue");
        assert_eq!(case_like("tue", "mon"), "tue");
        assert_eq!(round15(0.1 + 0.2), 0.3);
    }

    /// SH-M5-1m-h: 連続の切れ目・大文字小文字・直線・日付の計算を値で確かめる。
    #[test]
    fn autofill_helpers_values() {
        // 前が同じでも後ろが違う番号付きの文字は別の連続
        let t = |p: &str, n, s: &str| Kind::Tagged(p.into(), n, 1, s.into());
        assert!(t("a", 1, "x").joins(&t("a", 2, "x")));
        assert!(!t("a", 1, "x").joins(&t("a", 2, "y")));
        assert!(!t("a", 1, "x").joins(&t("b", 2, "x")));
        // 英字1文字の大文字の見本は先頭だけ大文字（全部大文字にするのは2文字から）
        assert_eq!(case_like("monday", "M"), "Monday");
        assert_eq!(case_like("monday", "MO"), "MONDAY");
        // 最小二乗の直線: 1, 3 の次は 5。大きな値でも平均を引いてから掛ける
        // （1e16 + {0, 2, 6} の位置 3 は 1e16 + 8.67 に一番近い 1e16 + 8）
        assert_eq!(trend(&[1.0, 3.0], 2.0, 0.0), 5.0);
        assert_eq!(trend(&[1e16, 1e16 + 2.0, 1e16 + 6.0], 3.0, 0.0), 1e16 + 8.0);
        // 400 年の区切りの最後の日（2000/2/29 = 36585）と、世紀の年の 1999/3/1 = 36220
        assert_eq!(serial_to_ymd(36_585), (2000, 2, 29));
        assert_eq!(ymd_to_serial(2000, 2, 29), 36_585);
        assert_eq!(ymd_to_serial(1999, 3, 1), 36_220);
    }

    /// SH-M5-1m-h: 月ずつの判定（小数・61 の境目・2か月ずつ）。
    #[test]
    fn autofill_month_step_values() {
        // 2024/1/15 = 45306、2024/2/15 = 45337、2024/3/15 = 45366。小数のある日付は月ずつにしない
        assert_eq!(month_step(&[45_306.5, 45_337.5]), None);
        assert_eq!(month_step(&[45_306.0, 45_337.0]), Some(((2024, 1, 15), 1)));
        assert_eq!(month_step(&[45_306.0, 45_366.0]), Some(((2024, 1, 15), 2)));
        // 61（1900/3/1）ちょうどから月ずつ、60 は外す
        assert_eq!(month_step(&[61.0, 92.0]), Some(((1900, 3, 1), 1)));
        assert_eq!(month_step(&[60.0, 92.0]), None);
    }
}
