//! 精度の設定「正確に見せる」。計算エンジンと保存する数字には触らず、表示するセルだけ分数で
//! 計算し直す。設定は `docProps/custom.xml` の `PPEW.Precision`。

use crate::{FrozenKind, SaveError, Workbook};
use ironcalc::base::Model;
use ironcalc::base::cell::CellValue;
use ironcalc::base::expressions::parser::Node;
use ironcalc::base::expressions::parser::stringify::to_english_string;
use ironcalc::base::expressions::token::{OpProduct, OpSum, OpUnary};
use ironcalc::base::expressions::types::CellReferenceRC;
use ironcalc::base::types::{Cell, FormulaValue};
use ppew_core::package::Package;
use ppew_ooxml::PartChanges;
use quick_xml::events::Event;
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, PoisonError};

/// 表示の精度（ファイルごと）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precision {
    /// Excel と同じ（最初の値）。
    Excel,
    /// 正確に見せる（表示するセルだけ分数で計算し直す）。
    ExactView,
}

impl Precision {
    fn as_str(self) -> &'static str {
        match self {
            Precision::Excel => "excel",
            Precision::ExactView => "exact-view",
        }
    }
}

/// 正確な値の表示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactText {
    /// セルに出す文字。循環節は U+0307 の点、長ければ末尾が `…`。
    pub short: String,
    /// 選んだときに出す分数と続き（`1/3 = 0.3̇`。整数は数だけ）。
    pub full: String,
}

/// 丸めを含む数式で、正確な答えと今の値が違う。
#[derive(Debug, Clone, PartialEq)]
pub struct Mismatch {
    pub exact: ExactText,
    pub current: f64,
    /// 丸めの中身を `ROUND(x, n)` で包んだ式。エンジンで計算して真の値になるときだけ。
    pub fixed_formula: Option<String>,
}

const SHORT_DIGITS: usize = 16;
const FULL_DIGITS: usize = 200;
/// shortcut: これより深い数式の木は普通の表示（画面のスレッドのスタックを守る）。
const MAX_DEPTH: usize = 512;
/// shortcut: 直した式を確かめるのは、この深さまで（IronCalc の再帰は1段が重い）。
const FIX_DEPTH: usize = 64;
/// shortcut: これより大きい範囲の SUM は普通の表示。
const RANGE_MAX: i64 = 100_000;
const NAME: &str = "PPEW.Precision";
const PART: &str = "/docProps/custom.xml";
const REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties";
const CONTENT_TYPE: &str = "application/vnd.openxmlformats-officedocument.custom-properties+xml";
const CT_PART: &str = "/[Content_Types].xml";
const RELS_PART: &str = "/_rels/.rels";

type Pos = (u32, i32, i32);

#[derive(Debug, Default)]
struct Cache {
    /// 数式セルの正確な値と、丸めの関数を通ったか。
    values: HashMap<Pos, Option<(Ratio, bool)>>,
    dims: HashMap<u32, (i32, i32)>,
    mismatch: HashMap<Pos, Option<Mismatch>>,
}

#[derive(Debug, Default)]
pub(crate) struct State {
    /// ファイルにあった値（知らない値もそのまま）。
    file: Option<String>,
    /// 開いた後に選んだ値。
    chosen: Option<Precision>,
    cache: Mutex<Cache>,
}

impl State {
    pub(crate) fn copy(&self) -> State {
        State {
            file: self.file.clone(),
            chosen: self.chosen,
            cache: Default::default(),
        }
    }

    /// 本を変える操作の前に呼ぶ。
    pub(crate) fn forget(&mut self) {
        *self.cache.get_mut().unwrap_or_else(PoisonError::into_inner) = Cache::default();
    }

    /// 保存でファイルに書く値（書かなくてよければ `None`）。
    fn to_write(&self) -> Option<&'static str> {
        let p = self.chosen?;
        let v = p.as_str();
        match &self.file {
            None if p == Precision::Excel => None,
            Some(f) if f == v => None,
            _ => Some(v),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ratio {
    num: i128,
    /// 常に正で、`num` と既約。
    den: i128,
}

impl Ratio {
    const ZERO: Ratio = Ratio { num: 0, den: 1 };

    fn new(num: i128, den: i128) -> Option<Ratio> {
        if den == 0 {
            return None;
        }
        let (mut a, mut b) = (num.unsigned_abs(), den.unsigned_abs());
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let g = i128::try_from(a).ok()?;
        let (mut num, mut den) = (num / g, den / g);
        if den < 0 {
            (num, den) = (num.checked_neg()?, den.checked_neg()?);
        }
        Some(Ratio { num, den })
    }

    /// f64 の最短の10進表記を分数にする。
    fn from_f64(v: f64) -> Option<Ratio> {
        if !v.is_finite() {
            return None;
        }
        let s = v.to_string();
        let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
        let num = format!("{int}{frac}").parse::<i128>().ok()?;
        let den = 10i128.checked_pow(u32::try_from(frac.len()).ok()?)?;
        Ratio::new(num, den)
    }

    fn add(self, o: Ratio) -> Option<Ratio> {
        let a = self.num.checked_mul(o.den)?;
        let b = o.num.checked_mul(self.den)?;
        Ratio::new(a.checked_add(b)?, self.den.checked_mul(o.den)?)
    }

    fn neg(self) -> Option<Ratio> {
        Some(Ratio {
            num: self.num.checked_neg()?,
            den: self.den,
        })
    }

    fn mul(self, o: Ratio) -> Option<Ratio> {
        Ratio::new(self.num.checked_mul(o.num)?, self.den.checked_mul(o.den)?)
    }

    fn div(self, o: Ratio) -> Option<Ratio> {
        Ratio::new(self.num.checked_mul(o.den)?, self.den.checked_mul(o.num)?)
    }

    /// 整数のべき乗。`0^0` と 0 の負のべきは Excel がエラーにするので `None`。
    fn pow(self, e: Ratio) -> Option<Ratio> {
        if e.den != 1 || (self.num == 0 && e.num <= 0) {
            return None;
        }
        let n = u32::try_from(e.num.unsigned_abs()).ok()?;
        let r = Ratio::new(self.num.checked_pow(n)?, self.den.checked_pow(n)?)?;
        if e.num < 0 {
            Ratio::new(r.den, r.num)
        } else {
            Some(r)
        }
    }

    /// 小数 `digits` 桁（負なら十の位など）にそろえる。
    fn round(self, digits: Ratio, mode: Round) -> Option<Ratio> {
        let digits = i32::try_from(digits.num / digits.den).ok()?;
        let s = 10i128.checked_pow(digits.unsigned_abs())?;
        let (a, b) = if digits >= 0 {
            (self.num.checked_mul(s)?, self.den)
        } else {
            (self.num, self.den.checked_mul(s)?)
        };
        let (mut q, r) = (a / b, a % b);
        let up = match mode {
            Round::Nearest => r.unsigned_abs() >= b.unsigned_abs() - r.unsigned_abs(),
            Round::Up => r != 0,
            Round::Down => false,
            Round::Floor => r < 0,
        };
        if up {
            q += a.signum();
        }
        if digits >= 0 {
            Ratio::new(q, s)
        } else {
            Ratio::new(q.checked_mul(s)?, 1)
        }
    }

    fn to_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    fn text(self) -> Option<ExactText> {
        let den = self.den.unsigned_abs();
        let abs = self.num.unsigned_abs();
        let sign = if self.num < 0 { "-" } else { "" };
        let int = abs / den;
        let mut rem = abs % den;
        let mut digits = String::new();
        let mut seen = HashMap::new();
        let mut repeat = None;
        while rem != 0 {
            if let Some(&at) = seen.get(&rem) {
                repeat = Some(at);
                break;
            }
            if digits.len() == FULL_DIGITS {
                break;
            }
            seen.insert(rem, digits.len());
            rem = rem.checked_mul(10)?;
            digits.push(char::from(b'0' + u8::try_from(rem / den).ok()?));
            rem %= den;
        }
        let whole = rem == 0 || repeat.is_some();
        let decimal = |max: usize| {
            let cut = !whole || digits.len() > max;
            let mut s = format!("{sign}{int}");
            if !digits.is_empty() {
                s.push('.');
            }
            for (i, c) in digits.chars().take(max).enumerate() {
                s.push(c);
                if !cut && repeat.is_some_and(|at| i == at || i + 1 == digits.len()) {
                    s.push('\u{307}');
                }
            }
            if cut {
                s.push('…');
            }
            s
        };
        let short = decimal(SHORT_DIGITS);
        let full = if den == 1 {
            short.clone()
        } else {
            format!("{}/{} = {}", self.num, self.den, decimal(FULL_DIGITS))
        };
        Some(ExactText { short, full })
    }
}

#[derive(Clone, Copy)]
enum Round {
    Nearest,
    Up,
    Down,
    Floor,
}

/// 参照先のセル。
enum Leaf {
    Num(Ratio, bool),
    /// 空・文字・真偽値（SUM の範囲では足さない。直接の参照では普通の表示）。
    Skip,
    No,
}

struct Eval<'a> {
    wb: &'a Workbook,
    dims: &'a mut HashMap<u32, (i32, i32)>,
    at: (i32, i32),
    leaf: &'a mut dyn FnMut(Pos) -> Leaf,
}

impl Eval<'_> {
    fn node(&mut self, node: &Node, depth: usize) -> Option<(Ratio, bool)> {
        if depth > MAX_DEPTH {
            return None;
        }
        let d = depth + 1;
        Some(match node {
            Node::NumberKind(v) => (Ratio::from_f64(*v)?, false),
            Node::ReferenceKind { .. } => {
                let (s, r, c, ..) = self.rect(node)?;
                match (self.leaf)((s, r, c)) {
                    Leaf::Num(v, rounded) => (v, rounded),
                    Leaf::Skip | Leaf::No => return None,
                }
            }
            Node::OpSumKind { kind, left, right } => {
                let (a, x) = self.node(left, d)?;
                let (b, y) = self.node(right, d)?;
                let b = match kind {
                    OpSum::Add => b,
                    OpSum::Minus => b.neg()?,
                };
                (a.add(b)?, x || y)
            }
            Node::OpProductKind { kind, left, right } => {
                let (a, x) = self.node(left, d)?;
                let (b, y) = self.node(right, d)?;
                let v = match kind {
                    OpProduct::Times => a.mul(b)?,
                    OpProduct::Divide => a.div(b)?,
                };
                (v, x || y)
            }
            Node::OpPowerKind { left, right } => {
                let (a, x) = self.node(left, d)?;
                let (b, y) = self.node(right, d)?;
                (a.pow(b)?, x || y)
            }
            Node::UnaryKind { kind, right } => {
                let (a, x) = self.node(right, d)?;
                let v = match kind {
                    OpUnary::Minus => a.neg()?,
                    OpUnary::Percentage => a.div(Ratio::new(100, 1)?)?,
                };
                (v, x)
            }
            Node::FunctionKind { kind, args } => {
                let name = kind.to_xlsx_string();
                let mode = match name.as_str() {
                    "SUM" => return self.sum(args, d),
                    "ROUND" if args.len() == 2 => Round::Nearest,
                    "ROUNDUP" if args.len() == 2 => Round::Up,
                    "ROUNDDOWN" if args.len() == 2 => Round::Down,
                    "TRUNC" if (1..=2).contains(&args.len()) => Round::Down,
                    "INT" if args.len() == 1 => Round::Floor,
                    _ => return None,
                };
                let (x, _) = self.node(args.first()?, d)?;
                let n = match args.get(1) {
                    Some(n) => self.node(n, d)?.0,
                    None => Ratio::ZERO,
                };
                (x.round(n, mode)?, true)
            }
            _ => return None,
        })
    }

    fn sum(&mut self, args: &[Node], depth: usize) -> Option<(Ratio, bool)> {
        let (mut total, mut rounded) = (Ratio::ZERO, false);
        for arg in args {
            if !matches!(arg, Node::ReferenceKind { .. } | Node::RangeKind { .. }) {
                let (v, x) = self.node(arg, depth)?;
                total = total.add(v)?;
                rounded |= x;
                continue;
            }
            let (sheet, r1, c1, r2, c2) = self.rect(arg)?;
            let dims = match self.dims.get(&sheet) {
                Some(d) => *d,
                None => {
                    let d = self.wb.sheet_dims(sheet);
                    self.dims.insert(sheet, d);
                    d
                }
            };
            let (r2, c2) = (r2.min(dims.0), c2.min(dims.1));
            if i64::from((r2 - r1 + 1).max(0)) * i64::from((c2 - c1 + 1).max(0)) > RANGE_MAX {
                return None;
            }
            for r in r1..=r2 {
                for c in c1..=c2 {
                    match (self.leaf)((sheet, r, c)) {
                        Leaf::Num(v, x) => {
                            total = total.add(v)?;
                            rounded |= x;
                        }
                        Leaf::Skip => {}
                        Leaf::No => return None,
                    }
                }
            }
        }
        Some((total, rounded))
    }

    /// 参照・範囲の指す長方形（シート, 行1, 列1, 行2, 列2）。
    fn rect(&self, node: &Node) -> Option<(u32, i32, i32, i32, i32)> {
        let at = |abs: bool, v: i32, base: i32| if abs { v } else { base + v };
        let (row, col) = self.at;
        let (s, r1, c1, r2, c2) = match *node {
            Node::ReferenceKind {
                sheet_index,
                absolute_row,
                absolute_column,
                row: r,
                column: c,
                ..
            } => {
                let r = at(absolute_row, r, row);
                let c = at(absolute_column, c, col);
                (sheet_index, r, c, r, c)
            }
            Node::RangeKind {
                sheet_index,
                absolute_row1,
                absolute_column1,
                row1,
                column1,
                absolute_row2,
                absolute_column2,
                row2,
                column2,
                ..
            } => (
                sheet_index,
                at(absolute_row1, row1, row),
                at(absolute_column1, column1, col),
                at(absolute_row2, row2, row),
                at(absolute_column2, column2, col),
            ),
            _ => return None,
        };
        let (r1, r2) = (r1.min(r2), r1.max(r2));
        let (c1, c2) = (c1.min(c2), c1.max(c2));
        crate::in_grid(r1, c1).then_some((s, r1, c1, r2, c2))
    }
}

/// 数式セルの今の値（数値でない・固定した保存値・配列数式は `None`）。
fn current(wb: &Workbook, (s, r, c): Pos) -> Option<f64> {
    if let Some((_, k)) = wb.frozen.get(&(s, r, c))
        && *k != FrozenKind::Typed
    {
        return None;
    }
    match &*wb.model.workbook.worksheet(s).ok()?.cell(r, c)? {
        Cell::CellFormula {
            v: FormulaValue::Number(v),
            ..
        } => Some(*v),
        _ => None,
    }
}

/// 参照先のセル。まだ計算していない数式セルは `missing` に積んで仮の 0 を返す。
fn leaf(wb: &Workbook, values: &HashMap<Pos, Option<(Ratio, bool)>>, pos: Pos) -> Option<Leaf> {
    let Ok(ws) = wb.model.workbook.worksheet(pos.0) else {
        return Some(Leaf::No);
    };
    Some(match ws.cell(pos.1, pos.2).as_deref() {
        None
        | Some(Cell::EmptyCell { .. } | Cell::BooleanCell { .. } | Cell::SharedString { .. }) => {
            Leaf::Skip
        }
        Some(Cell::NumberCell { v, .. }) => {
            Ratio::from_f64(*v).map_or(Leaf::No, |v| Leaf::Num(v, false))
        }
        Some(Cell::CellFormula { .. }) => match values.get(&pos)? {
            Some((v, rounded)) => Leaf::Num(*v, *rounded),
            None => Leaf::No,
        },
        Some(_) => Leaf::No,
    })
}

/// 数式セル `root` の正確な値。参照は再帰せず、積んだ一覧で順に計算する（循環は `None`）。
fn exact(wb: &Workbook, cache: &mut Cache, root: Pos) -> Option<(Ratio, bool)> {
    let mut stack = vec![root];
    // 参照先を待っているセル（いま計算中の列）。
    let mut waiting = HashSet::new();
    while let Some(&pos) = stack.last() {
        if cache.values.contains_key(&pos) {
            stack.pop();
            continue;
        }
        let mut missing = Vec::new();
        let value = current(wb, pos)
            .and(wb.cell_node(pos.0, pos.1, pos.2))
            .and_then(|node| {
                let values = &cache.values;
                let mut get = |p: Pos| {
                    leaf(wb, values, p).unwrap_or_else(|| {
                        missing.push(p);
                        Leaf::Num(Ratio::ZERO, false)
                    })
                };
                Eval {
                    wb,
                    dims: &mut cache.dims,
                    at: (pos.1, pos.2),
                    leaf: &mut get,
                }
                .node(node, 0)
            });
        if missing.is_empty() || missing.iter().any(|p| *p == pos || waiting.contains(p)) {
            cache
                .values
                .insert(pos, value.filter(|_| missing.is_empty()));
            waiting.remove(&pos);
            stack.pop();
        } else {
            waiting.insert(pos);
            // 先頭から順に計算する（累計が後ろから展開して、積む数が行数の2乗にならないように）
            missing.reverse();
            stack.append(&mut missing);
        }
    }
    cache.values.get(&root).copied().flatten()
}

/// 浮動小数点の誤差より大きく違うか。
fn differs(a: f64, b: f64) -> bool {
    (a - b).abs() > (a.abs().max(b.abs()) * 4e-15).max(1e-12)
}

fn depth_within(node: &Node, max: usize) -> bool {
    let Some(rest) = max.checked_sub(1) else {
        return false;
    };
    match node {
        Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right } => {
            depth_within(left, rest) && depth_within(right, rest)
        }
        Node::UnaryKind { right, .. } => depth_within(right, rest),
        Node::FunctionKind { args, .. } => args.iter().all(|a| depth_within(a, rest)),
        _ => true,
    }
}

/// 丸めの関数の中身を `ROUND(x, digits)` で包む。
fn wrap_rounding(node: &mut Node, digits: f64) {
    crate::edit::walk_ranges(node, &mut |n| {
        if let Node::FunctionKind { kind, args } = n
            && matches!(
                kind.to_xlsx_string().as_str(),
                "ROUND" | "ROUNDUP" | "ROUNDDOWN" | "INT" | "TRUNC"
            )
            && let Some(first) = args.first_mut()
        {
            let inner = std::mem::replace(first, Node::EmptyArgKind);
            *first = Node::NamedFunctionKind {
                id: None,
                name: "ROUND".into(),
                args: vec![inner, Node::NumberKind(digits)],
            };
        }
        false
    });
}

/// 直した式を、参照先の今の値だけを置いた小さな本で IronCalc に計算させ、`want` になる式を返す。
fn fixed_formula(wb: &Workbook, cache: &mut Cache, pos: Pos, want: f64) -> Option<String> {
    let node = wb.cell_node(pos.0, pos.1, pos.2)?;
    if !depth_within(node, FIX_DEPTH) {
        return None;
    }
    let mut refs = Vec::new();
    let values = &cache.values;
    let mut get = |p: Pos| {
        refs.push(p);
        leaf(wb, values, p).unwrap_or(Leaf::No)
    };
    Eval {
        wb,
        dims: &mut cache.dims,
        at: (pos.1, pos.2),
        leaf: &mut get,
    }
    .node(node, 0)?;
    let names = wb.sheet_names();
    let at = CellReferenceRC {
        sheet: names.get(pos.0 as usize)?.clone(),
        row: pos.1,
        column: pos.2,
    };
    catch_unwind(AssertUnwindSafe(|| {
        let mut m = Model::new_empty("exact", "en", "UTC", "en").ok()?;
        m.workbook.settings.date1904 = wb.model.workbook.settings.date1904;
        m.rename_sheet_by_index(0, names.first()?).ok()?;
        for name in names.iter().skip(1) {
            m.add_sheet(name).ok()?;
        }
        for &(s, r, c) in &refs {
            if let CellValue::Number(v) = wb.model.get_cell_value_by_index(s, r, c).ok()? {
                m.update_cell_with_number(s, r, c, v).ok()?;
            }
        }
        for digits in [10.0, 12.0, 8.0] {
            let mut fixed = node.clone();
            wrap_rounding(&mut fixed, digits);
            let text = format!("={}", to_english_string(&fixed, &at));
            m.set_user_input(pos.0, pos.1, pos.2, text).ok()?;
            m.evaluate();
            if let Ok(CellValue::Number(v)) = m.get_cell_value_by_index(pos.0, pos.1, pos.2)
                && !differs(v, want)
            {
                return m.get_cell_formula(pos.0, pos.1, pos.2).ok().flatten();
            }
        }
        None
    }))
    .ok()
    .flatten()
}

impl Workbook {
    pub fn precision(&self) -> Precision {
        self.precision.chosen.unwrap_or_else(|| {
            if self.precision.file.as_deref() == Some(Precision::ExactView.as_str()) {
                Precision::ExactView
            } else {
                Precision::Excel
            }
        })
    }

    /// 精度の設定を変える（元に戻せる）。CSV・.xls には保存できないので、画面が伝える。
    pub fn set_precision(&mut self, precision: Precision) -> Result<(), String> {
        self.apply(crate::Edit::SetPrecision { precision })
            .map(|_| ())
    }

    /// 選び直しても何も変わらないか（知らない値のファイルは、選べば書き換える）。
    pub(crate) fn precision_noop(&self, p: Precision) -> bool {
        let known = |f: &str| f == "excel" || f == "exact-view";
        self.precision() == p
            && (self.precision.chosen.is_some() || self.precision.file.as_deref().is_none_or(known))
    }

    pub(crate) fn swap_precision(&mut self, chosen: Option<Precision>) -> Option<Precision> {
        std::mem::replace(&mut self.precision.chosen, chosen)
    }

    pub(crate) fn chosen_precision(&self) -> Option<Precision> {
        self.precision.chosen
    }

    /// 「正確に見せる」で、表示形式が「標準」の、分数で計算し直せる数式セルの表示。
    /// 丸めの関数を通る値は `None`（食い違いは [`Workbook::rounding_mismatch`]）。
    pub fn exact_text(&self, sheet: u32, row: i32, col: i32) -> Option<ExactText> {
        if self.precision() != Precision::ExactView || !crate::in_grid(row, col) {
            return None;
        }
        current(self, (sheet, row, col))?;
        let style = self.model.get_style_for_cell(sheet, row, col).ok()?;
        if !style.num_fmt.eq_ignore_ascii_case("general") {
            return None;
        }
        let mut cache = self
            .precision
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (value, rounded) = exact(self, &mut cache, (sheet, row, col))?;
        if rounded {
            return None;
        }
        value.text()
    }

    /// 「正確に見せる」で、丸めを含む数式の正確な答えが今の値と違うセル。
    pub fn rounding_mismatch(&self, sheet: u32, row: i32, col: i32) -> Option<Mismatch> {
        if self.precision() != Precision::ExactView || !crate::in_grid(row, col) {
            return None;
        }
        let pos = (sheet, row, col);
        let now = current(self, pos)?;
        let mut cache = self
            .precision
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(m) = cache.mismatch.get(&pos) {
            return m.clone();
        }
        // 参照先だけに丸めがある式は対象外
        let mut own = false;
        let mut node = self.cell_node(sheet, row, col)?.clone();
        crate::edit::walk_ranges(&mut node, &mut |n| {
            if let Node::FunctionKind { kind, .. } = n {
                own |= matches!(
                    kind.to_xlsx_string().as_str(),
                    "ROUND" | "ROUNDUP" | "ROUNDDOWN" | "INT" | "TRUNC"
                );
            }
            false
        });
        let found = own
            .then(|| exact(self, &mut cache, pos))
            .flatten()
            .filter(|(v, _)| differs(v.to_f64(), now))
            .and_then(|(v, _)| {
                Some(Mismatch {
                    exact: v.text()?,
                    current: now,
                    fixed_formula: fixed_formula(self, &mut cache, pos, v.to_f64()),
                })
            });
        cache.mismatch.insert(pos, found.clone());
        found
    }

    /// 開いた時の設定を読む。読めない・壊れた部品は「無い」扱い（保存でも触らない）。
    pub(crate) fn read_precision(&mut self, pkg: &Package) {
        let part = custom_part(pkg);
        let xml = pkg.read_xml_part(&part).ok();
        self.precision.file = xml
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|x| scan(&x))
            .and_then(|s| s.value.map(|v| v.1));
    }

    /// 選んだ設定が開いた時と違えば、`changes` に書く部品を足す。
    pub(crate) fn save_precision(
        &self,
        pkg: &Package,
        changes: &mut PartChanges,
    ) -> Result<(), SaveError> {
        let Some(value) = self.precision.to_write() else {
            return Ok(());
        };
        let part = custom_part(pkg);
        let text = |changes: &PartChanges, name: &str| {
            let bytes = match changes.get(name) {
                Some(b) => Some(b.clone()),
                None => pkg.read_xml_part(name).ok(),
            };
            bytes.and_then(|b| String::from_utf8(b).ok())
        };
        if pkg.part_names().any(|n| n.eq_ignore_ascii_case(&part)) {
            let new = text(changes, &part)
                .and_then(|x| write_property(&x, value))
                .ok_or(SaveError::Unsupported(
                    "独自のプロパティの部品が壊れているので、精度の設定は保存できません",
                ))?;
            changes.insert(part, new.into_bytes());
            return Ok(());
        }
        let empty = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties\"/>";
        let new =
            write_property(empty, value).ok_or(SaveError::Broken("独自のプロパティを書けない"))?;
        let name = part.trim_start_matches('/');
        let types = text(changes, CT_PART)
            .and_then(|x| {
                let el = format!("Override PartName=\"{part}\" ContentType=\"{CONTENT_TYPE}\"");
                if x.contains(&format!("\"{part}\"")) {
                    Some(x)
                } else {
                    append_child(&x, &el)
                }
            })
            .ok_or(SaveError::Broken("[Content_Types].xml を読めない"))?;
        let rels = text(changes, RELS_PART)
            .and_then(|x| {
                if x.contains(REL_TYPE) {
                    return Some(x);
                }
                let mut id = String::from("rIdPpew");
                while x.contains(&format!("\"{id}\"")) {
                    id.push('1');
                }
                let el = format!("Relationship Id=\"{id}\" Type=\"{REL_TYPE}\" Target=\"{name}\"");
                append_child(&x, &el)
            })
            .ok_or(SaveError::Broken("パッケージの関係を読めない"))?;
        changes.insert(part, new.into_bytes());
        changes.insert(CT_PART.into(), types.into_bytes());
        changes.insert(RELS_PART.into(), rels.into_bytes());
        Ok(())
    }
}

/// 独自のプロパティの部品名（関係が指していればそれ、無ければ既定の名前）。
fn custom_part(pkg: &Package) -> String {
    let mut found = None;
    if let Ok(rels) = pkg.read_xml_part(RELS_PART) {
        let mut r = quick_xml::Reader::from_reader(rels.as_slice());
        loop {
            match r.read_event() {
                Ok(Event::Start(e) | Event::Empty(e)) => {
                    let get = |k: &str| {
                        let a = e.try_get_attribute(k).ok().flatten()?;
                        String::from_utf8(a.value.into_owned()).ok()
                    };
                    if get("Type").is_some_and(|t| t == REL_TYPE) {
                        found = get("Target").map(|t| format!("/{}", t.trim_start_matches('/')));
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
    }
    found.unwrap_or_else(|| PART.to_string())
}

/// ルート要素の最後に `<el/>` を足す（ルートの接頭辞を付ける）。
fn append_child(xml: &str, el: &str) -> Option<String> {
    let close = xml.rfind("</")?;
    let name = xml[close + 2..].split('>').next()?;
    let prefix = name.find(':').map_or("", |i| &name[..=i]);
    Some(format!("{}<{prefix}{el}/>{}", &xml[..close], &xml[close..]))
}

#[derive(Default)]
struct Scan {
    /// 自分の項目: (要素の中身の範囲か要素全体の範囲, 値, 空要素か)。
    value: Option<(std::ops::Range<usize>, String, bool)>,
    max_pid: u32,
    /// ルートの閉じタグの位置（空のルートなら `None`）。
    root_end: Option<usize>,
    /// ルートの名前。
    root: String,
}

/// 独自のプロパティの XML を読む。最後まで整っていなければ `None`。
fn scan(xml: &str) -> Option<Scan> {
    let mut out = Scan::default();
    let mut r = quick_xml::Reader::from_str(xml);
    let mut depth = 0usize;
    // 自分の項目の中にいる間の (中身の始まり, 文字)
    let mut mine: Option<(usize, String)> = None;
    loop {
        let before = usize::try_from(r.buffer_position()).ok()?;
        let event = r.read_event().ok()?;
        let after = usize::try_from(r.buffer_position()).ok()?;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(event, Event::Empty(_));
                if depth == 0 {
                    out.root = String::from_utf8(e.name().as_ref().to_vec()).ok()?;
                } else if depth == 1 && e.local_name().as_ref() == b"property" {
                    let get = |k: &str| {
                        let a = e.try_get_attribute(k).ok().flatten()?;
                        String::from_utf8(a.value.into_owned()).ok()
                    };
                    let pid = get("pid").and_then(|p| p.parse().ok()).unwrap_or(0);
                    out.max_pid = out.max_pid.max(pid);
                    if out.value.is_none() && get("name").is_some_and(|n| n == NAME) {
                        if empty {
                            out.value = Some((before..after, String::new(), true));
                        } else {
                            mine = Some((after, String::new()));
                        }
                    }
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::Text(t) => {
                if let Some(m) = &mut mine {
                    m.1.push_str(std::str::from_utf8(&t).ok()?.trim());
                }
            }
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                if depth == 1
                    && let Some((start, text)) = mine.take()
                {
                    out.value = Some((start..before, text, false));
                }
                if depth == 0 {
                    out.root_end = Some(before);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    (depth == 0 && !out.root.is_empty()).then_some(out)
}

/// `PPEW.Precision` を `value` にした XML（他の項目はそのまま）。
fn write_property(xml: &str, value: &str) -> Option<String> {
    let s = scan(xml)?;
    let typed = format!(
        "<vt:lpwstr xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">{value}</vt:lpwstr>"
    );
    let prefix = s.root.find(':').map_or("", |i| &s.root[..=i]);
    let property = |pid: u32| {
        format!(
            "<{prefix}property fmtid=\"{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}\" pid=\"{pid}\" name=\"{NAME}\">{typed}</{prefix}property>"
        )
    };
    let pid = s.max_pid.max(1).checked_add(1)?;
    let mut out = xml.to_string();
    match (s.value, s.root_end) {
        (Some((range, _, false)), _) => out.replace_range(range, &typed),
        (Some((range, _, true)), _) => out.replace_range(range, &property(pid)),
        (None, Some(end)) => out.insert_str(end, &property(pid)),
        (None, None) => {
            let at = out.rfind("/>")?;
            out.replace_range(at..at + 2, &format!(">{}</{}>", property(pid), s.root));
        }
    }
    Some(out)
}
