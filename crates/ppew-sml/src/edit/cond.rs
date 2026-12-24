//! 条件付き書式の追加・変更・削除・優先順位の入れ替え（PLAN sheets M3-T07、AC-017）。
//!
//! 規則は IronCalc の `Worksheet::conditional_formatting` に持つ（読み込み・評価・行列の挿入削除での
//! 追従は IronCalc）。追加・変更は IronCalc の `add_`・`update_conditional_formatting`（数式の英語化と
//! dxf の作成）を使う。IronCalc の中の優先順位の番号は Excel と逆向き（大きいほど後から重ねて勝つ。
//! 読み込みで `max+1-priority` に裏返す。import/conditional_formatting.rs:727）。PPEW の一覧は Excel の
//! 向き（1 が一番先）に直して返す。足した規則は IronCalc が max+1 にするので Excel と同じく一番先になる。
//! 元に戻すはシートの控え（`SheetSnap::cf`）で入れ替える。

use super::{CellRange, Done, Edit};
use crate::save::{col_index, col_name};
use crate::{Workbook, in_grid};
use ironcalc::base::cf_types::{
    CfRule, CfRuleInput, Cfvo, ColorScaleThreshold, ConditionalFormatting, ValueOperator,
};
use ironcalc::base::types::{Color, Dxf, DxfFont, Fill};
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

const BAD_RANGE: &str = "範囲が正しくありません";
const NO_RULE: &str = "その条件付き書式はありません";
/// 上位・下位の数の上限（Excel と同じ。% のときは 100）。
pub const CF_RANK_MAX: u32 = 1000;

/// 当たったセルに重ねる見た目（`None` の欄は変えない）。色は 0xRRGGBB。
/// IronCalc は文字の色が黒（#000000）だと重ねない（styles.rs の `apply_to`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CfStyle {
    pub fill: Option<u32>,
    pub text_color: Option<u32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
}

/// セルの値の比べ方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CfOp {
    Equal,
    NotEqual,
    GreaterThan,
    GreaterOrEqual,
    LessThan,
    LessOrEqual,
    Between,
    NotBetween,
}

/// 作る・変える規則。値（`value`・`value2`）は数値・`=` 始まりの数式・文字（Excel のダイアログと
/// 同じく `"` で囲んで比べる）。数式は規則の範囲の左上のセルから見た相対参照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CfRuleSpec {
    /// セルの値（`Between`・`NotBetween` は `value2` が要る）。
    CellValue {
        op: CfOp,
        value: String,
        value2: Option<String>,
        style: CfStyle,
    },
    /// 上位・下位（`rank` 個、`percent` なら上位 `rank`%）。
    TopBottom {
        bottom: bool,
        rank: u32,
        percent: bool,
        style: CfStyle,
    },
    /// データバー（足すときの最小〜最大は自動）。`show_value` が偽ならセルの値を出さない。
    /// 変えるときは、ここに無い指定（負の色・グラデーションなど）は元の規則から引き継ぐ。
    DataBar { color: u32, show_value: bool },
    /// カラースケール。2色（最小・最大）か3色（最小・50 百分位・最大）。
    ColorScale { colors: Vec<u32> },
    /// 数式（真か 0 でない数なら当たる）。
    Formula { formula: String, style: CfStyle },
}

/// シートの条件付き書式の1つ（`Workbook::cond_formats`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CfRuleInfo {
    /// 変更・削除・入れ替えで渡す番号。操作のたびに変わるので、操作の後は一覧を取り直す。
    pub index: usize,
    /// 範囲（ファイルの sqref と同じ形。例 `A1:A10 C1:C10`）と、それを分けたもの。
    pub sqref: String,
    pub ranges: Vec<CellRange>,
    /// 優先順位（Excel と同じ。1 が一番先で、重なると先の規則が勝つ）。一覧の並びと同じ。
    pub priority: u32,
    /// 種類の名前（日本語。一覧に出す）。
    pub kind: &'static str,
    /// 右パネルで編集できる形。それ以外の種類（文字列・日付・重複・アイコンなど）は `None`
    /// （削除・入れ替えはできる。中身はファイルのまま残る）。
    pub rule: Option<CfRuleSpec>,
}

/// 範囲の一覧を sqref の文字にする。
pub(crate) fn sqref_text(ranges: &[CellRange]) -> String {
    let a1 = |r: i32, c: i32| format!("{}{r}", col_name(c));
    ranges
        .iter()
        .map(|&(r0, c0, r1, c1)| {
            if (r0, c0) == (r1, c1) {
                a1(r0, c0)
            } else {
                format!("{}:{}", a1(r0, c0), a1(r1, c1))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// sqref（空白区切りの `A1` か `A1:B2`。`$` は無視）を範囲に分ける。読めない部分は飛ばす。
pub(crate) fn parse_sqref(s: &str) -> Vec<CellRange> {
    let cell = |t: &str| -> Option<(i32, i32)> {
        let t = t.replace('$', "");
        let c = col_index(&t);
        let digits = t.trim_start_matches(|ch: char| ch.is_ascii_alphabetic());
        let r: i32 = digits.parse().ok()?;
        in_grid(r, c).then_some((r, c))
    };
    s.split_whitespace()
        .filter_map(|part| {
            let (a, b) = part.split_once(':').unwrap_or((part, part));
            let ((r0, c0), (r1, c1)) = (cell(a)?, cell(b)?);
            Some((r0.min(r1), c0.min(c1), r0.max(r1), c0.max(c1)))
        })
        .collect()
}

fn check_ranges(ranges: &[CellRange]) -> Result<String, String> {
    let ok =
        |&(r0, c0, r1, c1): &CellRange| in_grid(r0, c0) && in_grid(r1, c1) && r0 <= r1 && c0 <= c1;
    if ranges.is_empty() || !ranges.iter().all(ok) {
        return Err(BAD_RANGE.to_string());
    }
    Ok(sqref_text(ranges))
}

fn color(c: u32) -> Color {
    Color::Rgb(format!("#{:06X}", c & 0xFF_FFFF))
}

fn dxf_of(s: &CfStyle) -> Dxf {
    let font =
        (s.text_color.is_some() || s.bold.is_some() || s.italic.is_some() || s.underline.is_some())
            .then(|| DxfFont {
                b: s.bold,
                i: s.italic,
                u: s.underline,
                color: s.text_color.map_or(Color::None, color),
                ..Default::default()
            });
    Dxf {
        font,
        fill: s.fill.map(|c| Fill { color: color(c) }),
        ..Default::default()
    }
}

/// Excel のダイアログと同じく、数値でも `=` 始まりでもない値は文字として `"` で囲む。
fn value_formula(v: &str) -> String {
    let t = v.trim();
    if let Some(f) = t.strip_prefix('=') {
        f.to_string()
    } else if t.parse::<f64>().is_ok() {
        t.to_string()
    } else {
        format!("\"{}\"", t.replace('"', "\"\""))
    }
}

/// `value_formula` の逆（一覧に出す形）。
fn value_text(f: &str) -> String {
    let t = f.trim().trim_start_matches('=');
    if t.parse::<f64>().is_ok() {
        t.to_string()
    } else {
        format!("={t}")
    }
}

fn op_ic(op: CfOp) -> ValueOperator {
    match op {
        CfOp::Equal => ValueOperator::Equal,
        CfOp::NotEqual => ValueOperator::NotEqual,
        CfOp::GreaterThan => ValueOperator::GreaterThan,
        CfOp::GreaterOrEqual => ValueOperator::GreaterThanOrEqual,
        CfOp::LessThan => ValueOperator::LessThan,
        CfOp::LessOrEqual => ValueOperator::LessThanOrEqual,
        CfOp::Between => ValueOperator::Between,
        CfOp::NotBetween => ValueOperator::NotBetween,
    }
}

fn op_ppew(op: &ValueOperator) -> CfOp {
    match op {
        ValueOperator::Equal => CfOp::Equal,
        ValueOperator::NotEqual => CfOp::NotEqual,
        ValueOperator::GreaterThan => CfOp::GreaterThan,
        ValueOperator::GreaterThanOrEqual => CfOp::GreaterOrEqual,
        ValueOperator::LessThan => CfOp::LessThan,
        ValueOperator::LessThanOrEqual => CfOp::LessOrEqual,
        ValueOperator::Between => CfOp::Between,
        ValueOperator::NotBetween => CfOp::NotBetween,
    }
}

impl CfRuleSpec {
    /// IronCalc に渡す形。`stop` は「条件を満たす場合は停止」（変更では元の規則の値を引き継ぐ）。
    fn to_input(&self, stop: bool) -> Result<CfRuleInput, String> {
        let texts: Vec<&str> = match self {
            CfRuleSpec::CellValue { value, value2, .. } => std::iter::once(value.as_str())
                .chain(value2.as_deref())
                .collect(),
            CfRuleSpec::Formula { formula, .. } => vec![formula],
            _ => Vec::new(),
        };
        if texts.into_iter().any(super::validation::too_complex) {
            return Err("数式が長すぎるか、入れ子が深すぎます".to_string());
        }
        Ok(match self {
            CfRuleSpec::CellValue {
                op,
                value,
                value2,
                style,
            } => {
                let two = matches!(op, CfOp::Between | CfOp::NotBetween);
                let formula2 = match (two, value2) {
                    (true, Some(v)) => Some(value_formula(v)),
                    (true, None) => return Err("2つ目の値を入れてください".to_string()),
                    (false, _) => None,
                };
                if value.trim().is_empty() || formula2.as_deref() == Some("\"\"") {
                    return Err("値を入れてください".to_string());
                }
                CfRuleInput::CellIs {
                    operator: op_ic(*op),
                    formula: value_formula(value),
                    formula2,
                    format: dxf_of(style),
                    stop_if_true: stop,
                }
            }
            CfRuleSpec::TopBottom {
                bottom,
                rank,
                percent,
                style,
            } => {
                let max = if *percent { 100 } else { CF_RANK_MAX };
                if !(1..=max).contains(rank) {
                    return Err(format!("順位は 1〜{max} にしてください"));
                }
                let (rank, percent, format) = (*rank, *percent, dxf_of(style));
                if *bottom {
                    CfRuleInput::Bottom10 {
                        rank,
                        percent,
                        format,
                        stop_if_true: stop,
                    }
                } else {
                    CfRuleInput::Top10 {
                        rank,
                        percent,
                        format,
                        stop_if_true: stop,
                    }
                }
            }
            CfRuleSpec::DataBar {
                color: c,
                show_value,
            } => CfRuleInput::DataBar {
                min: None,
                max: None,
                positive_color: color(*c),
                negative_color: color(0xFF0000),
                is_gradient: true,
                show_value: *show_value,
            },
            CfRuleSpec::ColorScale { colors } => {
                let cfvos = match colors.len() {
                    2 => vec![Cfvo::Min, Cfvo::Max],
                    3 => vec![Cfvo::Min, Cfvo::Percentile(50.0), Cfvo::Max],
                    _ => return Err("カラースケールの色は2つか3つにしてください".to_string()),
                };
                CfRuleInput::ColorScale {
                    thresholds: cfvos
                        .into_iter()
                        .zip(colors)
                        .map(|(cfvo, c)| ColorScaleThreshold {
                            cfvo,
                            color: color(*c),
                        })
                        .collect(),
                }
            }
            CfRuleSpec::Formula { formula, style } => {
                let f = formula.trim().trim_start_matches('=');
                if f.is_empty() {
                    return Err("数式を入れてください".to_string());
                }
                CfRuleInput::Formula {
                    formula: f.to_string(),
                    format: dxf_of(style),
                    stop_if_true: stop,
                }
            }
        })
    }
}

fn stop_of(rule: &CfRule) -> bool {
    match rule {
        CfRule::CellIs { stop_if_true, .. }
        | CfRule::Formula { stop_if_true, .. }
        | CfRule::Text { stop_if_true, .. }
        | CfRule::TimePeriod { stop_if_true, .. }
        | CfRule::DuplicateValues { stop_if_true, .. }
        | CfRule::UniqueValues { stop_if_true, .. }
        | CfRule::Blanks { stop_if_true, .. }
        | CfRule::NotBlanks { stop_if_true, .. }
        | CfRule::Errors { stop_if_true, .. }
        | CfRule::NoErrors { stop_if_true, .. }
        | CfRule::AboveAverage { stop_if_true, .. }
        | CfRule::BelowAverage { stop_if_true, .. }
        | CfRule::Top10 { stop_if_true, .. }
        | CfRule::Bottom10 { stop_if_true, .. } => *stop_if_true,
        _ => false,
    }
}

fn kind_of(rule: &CfRule) -> &'static str {
    match rule {
        CfRule::CellIs { .. } => "セルの値",
        CfRule::Top10 { .. } => "上位",
        CfRule::Bottom10 { .. } => "下位",
        CfRule::DataBar { .. } => "データバー",
        CfRule::ColorScale { .. } => "カラースケール",
        CfRule::Formula { .. } => "数式",
        CfRule::Text { .. } => "文字列",
        CfRule::TimePeriod { .. } => "日付",
        CfRule::DuplicateValues { .. } => "重複する値",
        CfRule::UniqueValues { .. } => "一意の値",
        CfRule::Blanks { .. } => "空白",
        CfRule::NotBlanks { .. } => "空白以外",
        CfRule::Errors { .. } => "エラー",
        CfRule::NoErrors { .. } => "エラー以外",
        CfRule::AboveAverage { .. } => "平均より上",
        CfRule::BelowAverage { .. } => "平均より下",
        CfRule::IconSet { .. } | CfRule::IconRating { .. } => "アイコン",
    }
}

/// 規則の中の式。
pub(super) fn formulas_mut(rule: &mut CfRule) -> Vec<&mut String> {
    fn of(c: &mut Cfvo) -> Option<&mut String> {
        match c {
            Cfvo::Formula(f) => Some(f),
            _ => None,
        }
    }
    match rule {
        CfRule::CellIs {
            formula, formula2, ..
        } => std::iter::once(formula).chain(formula2).collect(),
        CfRule::Formula { formula, .. } => vec![formula],
        CfRule::ColorScale { thresholds } => {
            let c = thresholds.iter_mut().map(|t| &mut t.cfvo);
            c.filter_map(of).collect()
        }
        CfRule::DataBar { min, max, .. } => min.iter_mut().chain(max).filter_map(of).collect(),
        CfRule::IconSet { thresholds, .. } => {
            let c = thresholds.iter_mut().map(|t| &mut t.cfvo);
            c.filter_map(of).collect()
        }
        CfRule::IconRating { thresholds, .. } => {
            thresholds.iter_mut().filter_map(|t| of(&mut t.0)).collect()
        }
        _ => Vec::new(),
    }
}

impl Workbook {
    /// シートの条件付き書式（優先順位の順。先のものほど勝つ）。無いシートは空。
    pub fn cond_formats(&self, sheet: u32) -> Vec<CfRuleInfo> {
        // IronCalc の一覧は中の番号の大きい順（= Excel の優先順位の順）
        let Ok(list) = self.model.get_conditional_formatting_list(sheet) else {
            return Vec::new();
        };
        list.into_iter()
            .enumerate()
            .map(|(n, v)| CfRuleInfo {
                rule: self.spec_of(sheet, v.index, &v.cf_rule),
                kind: kind_of(&v.cf_rule),
                ranges: parse_sqref(&v.range),
                sqref: v.range,
                index: v.index,
                priority: n as u32 + 1,
            })
            .collect()
    }

    fn cf_style(&self, sheet: u32, index: usize) -> CfStyle {
        let Ok(Some(d)) = self.model.get_dxf_for_conditional_formatting(sheet, index) else {
            return CfStyle::default();
        };
        let font = d.font.unwrap_or_default();
        CfStyle {
            fill: d.fill.and_then(|f| self.rgb(&f.color)),
            text_color: self.rgb(&font.color),
            bold: font.b,
            italic: font.i,
            underline: font.u,
        }
    }

    fn spec_of(&self, sheet: u32, index: usize, rule: &CfRule) -> Option<CfRuleSpec> {
        let style = || self.cf_style(sheet, index);
        Some(match rule {
            CfRule::CellIs {
                operator,
                formula,
                formula2,
                ..
            } => CfRuleSpec::CellValue {
                op: op_ppew(operator),
                value: value_text(formula),
                value2: formula2.as_deref().map(value_text),
                style: style(),
            },
            CfRule::Top10 { rank, percent, .. } | CfRule::Bottom10 { rank, percent, .. } => {
                CfRuleSpec::TopBottom {
                    bottom: matches!(rule, CfRule::Bottom10 { .. }),
                    rank: *rank,
                    percent: *percent,
                    style: style(),
                }
            }
            CfRule::DataBar {
                min,
                max,
                positive_color,
                show_value,
                ..
            } if matches!(min, None | Some(Cfvo::Min)) && matches!(max, None | Some(Cfvo::Max)) => {
                CfRuleSpec::DataBar {
                    color: self.rgb(positive_color)?,
                    show_value: *show_value,
                }
            }
            CfRule::ColorScale { thresholds } => {
                let kinds: Vec<&Cfvo> = thresholds.iter().map(|t| &t.cfvo).collect();
                let standard = matches!(kinds.as_slice(), [Cfvo::Min, Cfvo::Max])
                    || matches!(kinds.as_slice(), [Cfvo::Min, Cfvo::Percentile(p), Cfvo::Max] if *p == 50.0);
                if !standard {
                    return None;
                }
                let colors: Option<Vec<u32>> =
                    thresholds.iter().map(|t| self.rgb(&t.color)).collect();
                CfRuleSpec::ColorScale { colors: colors? }
            }
            CfRule::Formula { formula, .. } => CfRuleSpec::Formula {
                formula: format!("={}", formula.trim().trim_start_matches('=')),
                style: style(),
            },
            _ => return None,
        })
    }

    /// 条件付き書式の操作を当てる。元に戻すはシートの控えで入れ替える。
    pub(super) fn run_cond(&mut self, edit: &Edit) -> Result<Done, String> {
        let sheet = match edit {
            Edit::AddCondFormat { sheet, .. }
            | Edit::UpdateCondFormat { sheet, .. }
            | Edit::DeleteCondFormat { sheet, .. }
            | Edit::MoveCondFormat { sheet, .. } => *sheet,
            _ => return Err("この操作はここでは扱えません".to_string()),
        };
        let snap = self.snap(sheet)?;
        let r = catch_unwind(AssertUnwindSafe(|| self.apply_cond(sheet, edit)));
        match r {
            Ok(Ok(true)) => {}
            Ok(Ok(false)) => return Ok((Vec::new(), None)),
            Ok(Err(e)) => {
                self.swap_snap(sheet, snap)?;
                return Err(e);
            }
            Err(_) => {
                self.revert(Vec::new(), Some((sheet, snap)))?;
                return Err(super::CALC_FAILED.to_string());
            }
        }
        // 表示（`conditional_format`）は IronCalc の評価の控えを読むので作り直す
        let model = &mut self.model;
        if catch_unwind(AssertUnwindSafe(|| model.evaluate_conditional_formatting())).is_err() {
            self.revert(Vec::new(), Some((sheet, snap)))?;
            return Err(super::CALC_FAILED.to_string());
        }
        Ok((Vec::new(), Some((sheet, snap))))
    }

    /// 本体。変えたら `true`、何もしない入れ替え（端の規則）なら `false`。
    fn apply_cond(&mut self, sheet: u32, edit: &Edit) -> Result<bool, String> {
        self.model.workbook.worksheet(sheet)?;
        match edit {
            Edit::AddCondFormat { ranges, rule, .. } => {
                let sqref = check_ranges(ranges)?;
                let input = rule.to_input(false)?;
                self.model
                    .add_conditional_formatting(sheet, &sqref, input)
                    .map_err(|_| "条件付き書式の数式が正しくありません".to_string())?;
            }
            Edit::UpdateCondFormat {
                index,
                ranges,
                rule,
                ..
            } => {
                let sqref = check_ranges(ranges)?;
                let old = self.cf_at(sheet, *index)?;
                let mut input = rule.to_input(stop_of(&old.cf_rule))?;
                self.keep_bar(&old.cf_rule, &mut input);
                self.model
                    .update_conditional_formatting(sheet, *index, &sqref, input)
                    .map_err(|_| "条件付き書式の数式が正しくありません".to_string())?;
            }
            Edit::DeleteCondFormat { index, .. } => {
                self.cf_at(sheet, *index)?;
                self.model
                    .delete_conditional_formatting(sheet, *index)
                    .map_err(|_| NO_RULE.to_string())?;
            }
            Edit::MoveCondFormat { index, up, .. } => {
                let cur = self.cf_at(sheet, *index)?.priority;
                // 中の番号が大きいほど先なので、上げる = IronCalc の raise
                if *up {
                    self.model
                        .raise_conditional_formatting_priority(sheet, *index)?;
                } else {
                    self.model
                        .lower_conditional_formatting_priority(sheet, *index)?;
                }
                if self.cf_at(sheet, *index)?.priority == cur {
                    return Ok(false);
                }
            }
            _ => return Err("この操作はここでは扱えません".to_string()),
        }
        Ok(true)
    }

    /// データバーを変えるとき、右パネルに無い指定は元の規則のまま（色は同じ見た目ならテーマ色の指定も残す）。
    fn keep_bar(&self, old: &CfRule, new: &mut CfRuleInput) {
        let CfRule::DataBar {
            min: old_min,
            max: old_max,
            positive_color: old_color,
            negative_color: old_negative,
            is_gradient: old_gradient,
            ..
        } = old
        else {
            return;
        };
        if let CfRuleInput::DataBar {
            min,
            max,
            positive_color,
            negative_color,
            is_gradient,
            ..
        } = new
        {
            min.clone_from(old_min);
            max.clone_from(old_max);
            negative_color.clone_from(old_negative);
            *is_gradient = *old_gradient;
            if self.rgb(old_color) == self.rgb(positive_color) {
                positive_color.clone_from(old_color);
            }
        }
    }

    fn cf_at(&self, sheet: u32, index: usize) -> Result<ConditionalFormatting, String> {
        let ws = self.model.workbook.worksheet(sheet)?;
        ws.conditional_formatting
            .get(index)
            .cloned()
            .ok_or_else(|| NO_RULE.to_string())
    }

    /// 条件付き書式が開いた時と違うシート（保存で `<conditionalFormatting>` を書き直す。SH-M5-1e3）。
    /// 変更して元と同じ中身に戻しても、dxf の番号が変わるので「違う」になる（元に戻すなら同じ）。
    pub(crate) fn cond_changed_sheets(&self) -> BTreeSet<u32> {
        let ws = &self.model.workbook.worksheets;
        (0..ws.len() as u32)
            .filter(|&s| {
                self.model.workbook.worksheet(s).is_ok_and(|w| {
                    self.history
                        .cf_open
                        .get(&w.sheet_id)
                        .map_or(!w.conditional_formatting.is_empty(), |o| {
                            *o != w.conditional_formatting
                        })
                })
            })
            .collect()
    }

    /// シートの開いた時の条件付き書式（足したシートは空）。
    pub(crate) fn cond_open(&self, sheet: u32) -> Vec<ConditionalFormatting> {
        self.model
            .workbook
            .worksheet(sheet)
            .ok()
            .and_then(|w| self.history.cf_open.get(&w.sheet_id).cloned())
            .unwrap_or_default()
    }

    /// 開いた時の条件付き書式を控える（シートの番号は並べ替えで変わるので sheet_id で持つ）。
    pub(crate) fn keep_open_cond(&mut self) {
        self.history.cf_open = self
            .model
            .workbook
            .worksheets
            .iter()
            .map(|ws| (ws.sheet_id, ws.conditional_formatting.clone()))
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::blank;

    // ---- SH-M5-1m-g: mutants run 47263643359 の missed を値で捕まえる ----

    fn add(wb: &mut Workbook, rule: CfRuleSpec) -> Result<(), String> {
        wb.apply(Edit::AddCondFormat {
            sheet: 0,
            ranges: vec![(1, 1, 3, 1)],
            rule,
        })
        .map(|_| ())
    }

    fn cell_value(op: CfOp, value: &str, value2: Option<&str>, style: CfStyle) -> CfRuleSpec {
        CfRuleSpec::CellValue {
            op,
            value: value.into(),
            value2: value2.map(Into::into),
            style,
        }
    }

    #[test]
    fn mut_1m_g_underline_is_kept() {
        let mut wb = blank();
        let style = CfStyle {
            underline: Some(true),
            ..Default::default()
        };
        add(&mut wb, cell_value(CfOp::Equal, "1", None, style)).unwrap();
        let Some(CfRuleSpec::CellValue { style: got, .. }) = wb.cond_formats(0)[0].rule.clone()
        else {
            panic!("セルの値の規則にならない");
        };
        assert_eq!(got.underline, Some(true));
    }

    #[test]
    fn mut_1m_g_cell_value_checks_formula_size_and_empty_values() {
        let mut wb = blank();
        let long = format!("={}1", "1+".repeat(5000));
        let e = add(
            &mut wb,
            cell_value(CfOp::Equal, &long, None, CfStyle::default()),
        );
        assert_eq!(e, Err("数式が長すぎるか、入れ子が深すぎます".to_string()));
        let e = add(
            &mut wb,
            cell_value(CfOp::Equal, "  ", None, CfStyle::default()),
        );
        assert_eq!(e, Err("値を入れてください".to_string()));
        let e = add(
            &mut wb,
            cell_value(CfOp::Between, "1", Some(""), CfStyle::default()),
        );
        assert_eq!(e, Err("値を入れてください".to_string()));
        assert!(wb.cond_formats(0).is_empty());
    }

    #[test]
    fn mut_1m_g_two_color_scale_reads_back() {
        let mut wb = blank();
        let rule = CfRuleSpec::ColorScale {
            colors: vec![0xFF0000, 0x00FF00],
        };
        add(&mut wb, rule.clone()).unwrap();
        assert_eq!(wb.cond_formats(0)[0].rule, Some(rule));
    }

    #[test]
    fn mut_1m_g_top_bottom_reads_back() {
        let mut wb = blank();
        let rule = CfRuleSpec::TopBottom {
            bottom: true,
            rank: 3,
            percent: false,
            style: CfStyle {
                bold: Some(true),
                ..Default::default()
            },
        };
        add(&mut wb, rule).unwrap();
        assert!(matches!(
            wb.cond_formats(0)[0].rule,
            Some(CfRuleSpec::TopBottom {
                bottom: true,
                rank: 3,
                percent: false,
                ..
            })
        ));
    }

    fn stop_at(wb: &Workbook, index: usize) -> bool {
        wb.cf_at(0, index).map(|c| stop_of(&c.cf_rule)).unwrap()
    }

    #[test]
    fn data_bar_update_keeps_what_the_panel_does_not_change() {
        let mut wb = blank();
        wb.model
            .add_conditional_formatting(
                0,
                "A1:A3",
                CfRuleInput::DataBar {
                    min: Some(Cfvo::Min),
                    max: Some(Cfvo::Max),
                    positive_color: color(0x638EC6),
                    negative_color: color(0x00B050),
                    is_gradient: false,
                    show_value: false,
                },
            )
            .unwrap();
        let before = wb.cf_at(0, 0).unwrap().cf_rule;
        let rule = wb.cond_formats(0)[0].rule.clone().unwrap();
        wb.apply(Edit::UpdateCondFormat {
            sheet: 0,
            index: 0,
            ranges: vec![(1, 1, 5, 1)],
            rule,
        })
        .unwrap();
        assert_eq!(wb.cf_at(0, 0).unwrap().cf_rule, before);
    }

    #[test]
    fn mut_1m_g_update_keeps_stop_if_true() {
        let mut wb = blank();
        for stop in [true, false] {
            wb.model
                .add_conditional_formatting(
                    0,
                    "A1:A3",
                    CfRuleInput::Formula {
                        formula: "A1>0".into(),
                        format: Dxf::default(),
                        stop_if_true: stop,
                    },
                )
                .unwrap();
        }
        let list = wb.cond_formats(0);
        assert_eq!(list.len(), 2);
        let mut seen = Vec::new();
        for info in list {
            let before = stop_at(&wb, info.index);
            seen.push(before);
            wb.apply(Edit::UpdateCondFormat {
                sheet: 0,
                index: info.index,
                ranges: vec![(1, 1, 5, 1)],
                rule: CfRuleSpec::Formula {
                    formula: "=A1>1".into(),
                    style: CfStyle::default(),
                },
            })
            .unwrap();
            assert_eq!(stop_at(&wb, info.index), before);
        }
        seen.sort_unstable();
        assert_eq!(seen, vec![false, true]);
    }

    #[test]
    fn mut_1m_g_data_bar_with_set_bounds_is_not_editable() {
        let mut wb = blank();
        let bar = |min, max| CfRuleInput::DataBar {
            min,
            max,
            positive_color: color(0x638EC6),
            negative_color: color(0xFF0000),
            is_gradient: true,
            show_value: true,
        };
        for (min, max) in [
            (None, Some(Cfvo::Number(10.0))),
            (Some(Cfvo::Number(1.0)), None),
            (Some(Cfvo::Min), Some(Cfvo::Max)),
        ] {
            wb.model
                .add_conditional_formatting(0, "A1:A3", bar(min, max))
                .unwrap();
        }
        // 一覧は後から足したものが先
        let rules: Vec<_> = wb.cond_formats(0).into_iter().map(|i| i.rule).collect();
        assert_eq!(
            rules,
            vec![
                Some(CfRuleSpec::DataBar {
                    color: 0x638EC6,
                    show_value: true
                }),
                None,
                None
            ]
        );
    }
}
