//! 貼り付けで条件付き書式・入力規則を運ぶ（Excel と同じく「すべて」は両方、「書式」は条件付き書式だけ）。

use super::{CellRange, Done, PasteKind, Validation};
use crate::Workbook;
use crate::edit::cond::{parse_sqref, sqref_text};
use ironcalc::base::cf_types::{CfRule, ConditionalFormatting};
use ironcalc::base::expressions::types::CellReferenceIndex;

/// `a` から `b` を除いた残り（上下左右の最大4つ）。
fn subtract(a: CellRange, b: CellRange) -> Vec<CellRange> {
    if b.2 < a.0 || b.0 > a.2 || b.3 < a.1 || b.1 > a.3 {
        return vec![a];
    }
    let (r0, r1) = (a.0.max(b.0), a.2.min(b.2));
    let mut out = Vec::new();
    if a.0 < r0 {
        out.push((a.0, a.1, r0 - 1, a.3));
    }
    if r1 < a.2 {
        out.push((r1 + 1, a.1, a.2, a.3));
    }
    if a.1 < b.1 {
        out.push((r0, a.1, r1, b.1 - 1));
    }
    if b.3 < a.3 {
        out.push((r0, b.3 + 1, r1, a.3));
    }
    out
}

fn minus(list: &[CellRange], cut: &[CellRange]) -> Vec<CellRange> {
    cut.iter().fold(list.to_vec(), |acc, &b| {
        acc.into_iter().flat_map(|a| subtract(a, b)).collect()
    })
}

/// 数式の相対参照の基準（全範囲を囲む左上。IronCalc の条件付き書式と同じ）。
fn anchor(list: &[CellRange]) -> (i32, i32) {
    list.iter()
        .fold((i32::MAX, i32::MAX), |a, r| (a.0.min(r.0), a.1.min(r.1)))
}

/// 貼り付けの位置関係。
struct Move {
    from: CellRange,
    rect: CellRange,
    cut: bool,
    same_sheet: bool,
    /// 数式をずらすときのシート（貼り付け先）。
    sheet: u32,
}

impl Move {
    /// `r` のうち元の範囲に入る所を、貼り付け先の位置（繰り返しを含む）にする。
    fn carried(&self, r: CellRange) -> Vec<CellRange> {
        let f = self.from;
        let (a, b, c, d) = (r.0.max(f.0), r.1.max(f.1), r.2.min(f.2), r.3.min(f.3));
        if a > c || b > d {
            return Vec::new();
        }
        let span = |lo: i32, hi: i32, f0: i32, f1: i32, t0: i32, t1: i32| {
            // 元の幅いっぱいなら、繰り返しをつないで1つにする
            if (lo, hi) == (f0, f1) {
                return vec![(t0, t1)];
            }
            let n = (t1 - t0 + 1) / (f1 - f0 + 1);
            (0..n)
                .map(|i| {
                    let d = t0 - f0 + i * (f1 - f0 + 1);
                    (lo + d, hi + d)
                })
                .collect()
        };
        let cols = span(b, d, f.1, f.3, self.rect.1, self.rect.3);
        span(a, c, f.0, f.2, self.rect.0, self.rect.2)
            .into_iter()
            .flat_map(|(r0, r1)| cols.iter().map(move |&(c0, c1)| (r0, c0, r1, c1)))
            .collect()
    }
}

fn cf_formulas(r: &mut CfRule) -> Vec<&mut String> {
    match r {
        CfRule::CellIs {
            formula, formula2, ..
        } => std::iter::once(formula).chain(formula2).collect(),
        CfRule::Formula { formula, .. } => vec![formula],
        _ => Vec::new(),
    }
}

fn dv_formulas(v: &mut Validation) -> Vec<&mut String> {
    [&mut v.value1, &mut v.value2]
        .into_iter()
        .filter(|s| s.starts_with('='))
        .collect()
}

/// 規則1つと、その範囲。
type Ruled<T> = (Vec<CellRange>, T);
/// 運んだ後の規則（番号は元の一覧の何番目。新しい規則は `None`）。
type Carried<T> = Vec<(Option<usize>, Ruled<T>)>;

impl Workbook {
    /// 基準が `from` の数式を、基準 `to` の書き方にする。
    fn rebased<T: Clone>(
        &mut self,
        rule: &T,
        formulas: fn(&mut T) -> Vec<&mut String>,
        sheet: u32,
        from: (i32, i32),
        to: (i32, i32),
    ) -> Result<T, String> {
        let mut rule = rule.clone();
        if from == to {
            return Ok(rule);
        }
        let at = |(row, column)| CellReferenceIndex { sheet, row, column };
        for f in formulas(&mut rule) {
            let body = f.strip_prefix('=');
            let new = self.model.extend_copied_value(
                &format!("={}", body.unwrap_or(f)),
                &at(from),
                &at(to),
            )?;
            *f = match body {
                Some(_) => new,
                None => new.trim_start_matches('=').to_string(),
            };
        }
        Ok(rule)
    }

    /// 貼り付け先の規則 `dst` を、元の規則 `src` を運んだ後の形にする。戻り値の番号は `dst` の何番目
    /// （新しい規則は `None`）。運ぶ規則が無ければ `dst` のまま。
    // shortcut: 規則の無いセルを貼っても貼り先の規則は消さない（Excel は消すが、黙って消えるほうが困る）
    fn carry<T: Clone + PartialEq>(
        &mut self,
        src: &[Ruled<T>],
        dst: &[Ruled<T>],
        formulas: fn(&mut T) -> Vec<&mut String>,
        m: &Move,
    ) -> Result<Carried<T>, String> {
        let keep = || {
            dst.iter()
                .cloned()
                .enumerate()
                .map(|(i, r)| (Some(i), r))
                .collect()
        };
        let incoming: Vec<(usize, Vec<CellRange>)> = src
            .iter()
            .enumerate()
            .map(|(i, (ranges, _))| (i, ranges.iter().flat_map(|&r| m.carried(r)).collect()))
            .filter(|(_, p): &(usize, Vec<CellRange>)| !p.is_empty())
            .collect();
        if incoming.is_empty() {
            return Ok(keep());
        }
        let mut cleared = vec![m.rect];
        if m.cut && m.same_sheet {
            cleared.push(m.from);
        }
        let mut left: Vec<Vec<CellRange>> = dst.iter().map(|(r, _)| minus(r, &cleared)).collect();
        let mut added = Vec::new();
        for (i, parts) in incoming {
            let (ranges, rule) = &src[i];
            let a = anchor(ranges);
            // 切り取りは参照を変えずに動かす（基準も一緒に動くのと同じ）
            let virtual_a = if m.cut {
                (a.0 + m.rect.0 - m.from.0, a.1 + m.rect.1 - m.from.1)
            } else {
                a
            };
            if m.same_sheet && self.rebased(rule, formulas, m.sheet, virtual_a, a)? == *rule {
                left[i].extend(parts);
            } else {
                let new = self.rebased(rule, formulas, m.sheet, virtual_a, anchor(&parts))?;
                added.push((None, (parts, new)));
            }
        }
        let mut out = Vec::new();
        for (i, ((ranges, rule), now)) in dst.iter().zip(left).enumerate() {
            if minus(ranges, &now).is_empty() && minus(&now, ranges).is_empty() {
                out.push((Some(i), (ranges.clone(), rule.clone())));
            } else if !now.is_empty() {
                let new = self.rebased(rule, formulas, m.sheet, anchor(ranges), anchor(&now))?;
                out.push((Some(i), (now, new)));
            }
        }
        out.extend(added);
        Ok(out)
    }

    fn cf_of(&self, sheet: u32) -> Result<Vec<ConditionalFormatting>, String> {
        Ok(self
            .model
            .workbook
            .worksheet(sheet)?
            .conditional_formatting
            .clone())
    }

    /// `sheet` の範囲に条件付き書式か入力規則があるか。
    pub fn has_rules(&self, sheet: u32, range: CellRange) -> bool {
        let hit =
            |r: &CellRange| r.0 <= range.2 && range.0 <= r.2 && r.1 <= range.3 && range.1 <= r.3;
        self.cond_formats(sheet)
            .iter()
            .any(|c| c.ranges.iter().any(hit))
            || self
                .validations(sheet)
                .iter()
                .any(|v| v.ranges.iter().any(hit))
    }

    /// 貼り付けの後に、規則を運んだ形にする。
    fn carry_rules(&mut self, m: &Move, from_sheet: u32, kind: PasteKind) -> Result<bool, String> {
        let read = |list: Vec<ConditionalFormatting>| -> Vec<Ruled<CfRule>> {
            list.into_iter()
                .map(|c| {
                    let ranges = parse_sqref(&c.range);
                    // 読めない範囲のある規則は触らない
                    let whole = ranges.len() == c.range.split_whitespace().count();
                    (if whole { ranges } else { Vec::new() }, c.cf_rule)
                })
                .collect()
        };
        let dst_cf = self.cf_of(m.sheet)?;
        // 優先順位の順（番号の小さい順）に並べて、足す規則の上下を保つ
        let sorted = |mut l: Vec<ConditionalFormatting>| {
            l.sort_by_key(|c| c.priority);
            l
        };
        let src = read(sorted(self.cf_of(from_sheet)?));
        let base = sorted(dst_cf.clone());
        let out = self.carry(&src, &read(base.clone()), cf_formulas, m)?;
        let mut top = base.iter().map(|c| c.priority).max().unwrap_or(0);
        let new_cf: Vec<ConditionalFormatting> = out
            .into_iter()
            .map(|(i, (ranges, cf_rule))| match i {
                Some(i) => {
                    let old = &base[i];
                    let same = ranges.is_empty() || ranges == parse_sqref(&old.range);
                    ConditionalFormatting {
                        range: if same {
                            old.range.clone()
                        } else {
                            sqref_text(&ranges)
                        },
                        cf_rule,
                        priority: old.priority,
                    }
                }
                None => {
                    top += 1;
                    ConditionalFormatting {
                        range: sqref_text(&ranges),
                        cf_rule,
                        priority: top,
                    }
                }
            })
            .collect();
        let same_cf = new_cf.len() == dst_cf.len() && new_cf.iter().all(|c| dst_cf.contains(c));
        if !same_cf {
            self.model
                .workbook
                .worksheet_mut(m.sheet)?
                .conditional_formatting = new_cf;
            self.model.evaluate_conditional_formatting();
        }
        let mut changed = !same_cf;
        if kind == PasteKind::All {
            let list = |wb: &Workbook, s| -> Vec<Ruled<Validation>> {
                wb.validations(s)
                    .iter()
                    .map(|v| (v.ranges.clone(), v.clone()))
                    .collect()
            };
            let (src, dst) = (list(self, from_sheet), list(self, m.sheet));
            let new: Vec<Validation> = self
                .carry(&src, &dst, dv_formulas, m)?
                .into_iter()
                .map(|(_, (ranges, mut v))| {
                    v.ranges = ranges;
                    v
                })
                .collect();
            if new != self.validations(m.sheet) {
                self.history.validations.insert(m.sheet, new);
                changed = true;
            }
        }
        Ok(changed)
    }

    /// 貼り付け（値・書式・数式・結合）と、条件付き書式・入力規則の持ち運び。
    // shortcut: 別のシートへの切り取りでは、元のシートの規則は空のセルに残る（元に戻す控えが1シート分のため）
    #[allow(clippy::too_many_arguments)]
    pub(super) fn run_paste_with_rules(
        &mut self,
        from_sheet: u32,
        from: CellRange,
        sheet: u32,
        to: CellRange,
        kind: PasteKind,
        cut: bool,
    ) -> Result<Done, String> {
        let snap = self.snap(sheet)?;
        let (before, merged) = self.run_paste(from_sheet, from, sheet, to, kind, cut)?;
        // 値だけ・切り取りを同じ位置へ貼った（何も動かさない）
        if kind == PasteKind::Values
            || (cut && from_sheet == sheet && (from.0, from.1) == (to.0, to.1))
        {
            return Ok((before, merged));
        }
        let (h, w) = (from.2 - from.0 + 1, from.3 - from.1 + 1);
        let single = (to.0, to.1) == (to.2, to.3);
        let m = Move {
            from,
            rect: if single {
                (to.0, to.1, to.0 + h - 1, to.1 + w - 1)
            } else {
                to
            },
            cut,
            same_sheet: from_sheet == sheet,
            sheet,
        };
        match self.carry_rules(&m, from_sheet, kind) {
            Ok(false) => Ok((before, merged)),
            Ok(true) => Ok((before, Some((sheet, snap)))),
            Err(e) => {
                self.revert(before, Some((sheet, snap)))?;
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CfRuleSpec, CfStyle, Edit, ValidationKind};

    #[test]
    fn paste_carries_conditional_formats_and_validations() {
        let mut wb = crate::new_workbook().unwrap();
        wb.apply(Edit::AddCondFormat {
            sheet: 0,
            ranges: vec![(1, 1, 2, 1)],
            rule: CfRuleSpec::Formula {
                formula: "=B1>0".into(),
                style: CfStyle {
                    fill: Some(0xFF0000),
                    ..Default::default()
                },
            },
        })
        .unwrap();
        let mut dv = Validation::new(vec![(1, 1, 1, 1)], ValidationKind::Custom);
        dv.value1 = "=B1>0".into();
        wb.apply(Edit::AddValidation { sheet: 0, rule: dv })
            .unwrap();
        let paste = |to, kind, cut| Edit::Paste {
            from_sheet: 0,
            from: (1, 1, 1, 1),
            sheet: 0,
            to,
            kind,
            cut,
        };
        let cf = |wb: &Workbook| {
            wb.cond_formats(0)
                .into_iter()
                .map(|c| c.sqref)
                .collect::<Vec<_>>()
        };
        // 同じシートのコピー: 同じ規則の範囲が伸びる（相対参照は位置に合わせてずれる）
        wb.apply(paste((5, 3, 5, 3), PasteKind::All, false))
            .unwrap();
        assert_eq!(cf(&wb), ["A1:A2 C5"]);
        assert_eq!(
            wb.validation_at(0, 5, 3).unwrap().1.ranges,
            [(1, 1, 1, 1), (5, 3, 5, 3)]
        );
        wb.undo().unwrap();
        assert_eq!(cf(&wb), ["A1:A2"]);
        assert!(wb.validation_at(0, 5, 3).is_none());
        // 範囲の中のコピーは何も書き換えない
        wb.apply(paste((2, 1, 2, 1), PasteKind::Formats, false))
            .unwrap();
        assert_eq!(cf(&wb), ["A1:A2"]);
        // 切り取り: 元からは消え、参照は変わらない
        wb.apply(paste((5, 3, 5, 3), PasteKind::All, true)).unwrap();
        assert_eq!(cf(&wb), ["C5", "A2"]);
        assert!(wb.validation_at(0, 1, 1).is_none());
        assert_eq!(wb.validation_at(0, 5, 3).unwrap().1.value1, "=B1>0");
        let CfRuleSpec::Formula { formula, .. } = wb.cond_formats(0)[0].rule.clone().unwrap()
        else {
            panic!();
        };
        assert_eq!(formula, "=B1>0");
        // 保存して開き直しても残る
        let back = crate::open_bytes(&crate::save_xlsx_new(&wb).unwrap()).unwrap();
        assert_eq!(cf(&back), ["C5", "A2"]);
        assert!(back.validation_at(0, 5, 3).is_some());
        // 値だけは運ばない
        wb.apply(paste((9, 9, 9, 9), PasteKind::Values, false))
            .unwrap();
        assert!(wb.validation_at(0, 9, 9).is_none());
    }

    #[test]
    fn subtract_leaves_the_rest() {
        assert_eq!(
            subtract((1, 1, 3, 3), (2, 2, 2, 2)),
            [(1, 1, 1, 3), (3, 1, 3, 3), (2, 1, 2, 1), (2, 3, 2, 3)]
        );
        assert_eq!(subtract((1, 1, 1, 1), (2, 2, 2, 2)), [(1, 1, 1, 1)]);
        assert!(subtract((2, 2, 2, 2), (1, 1, 3, 3)).is_empty());
    }
}
