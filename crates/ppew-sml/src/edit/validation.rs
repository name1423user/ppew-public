//! 入力規則（PLAN sheets M3-T07、AC-019）。
//!
//! IronCalc 0.9.1 は `<dataValidations>` を読まない（import 配下に処理が無い。API-NOTES 4章）。
//! 読み込み時にシートの XML から PPEW が読み（`<dataValidations>` と、別のシートを指すリストで
//! 使われる `<extLst>` の `<x14:dataValidations>`）、シートごとに持つ。保存は変えたシートだけ
//! `<dataValidations>` を書き直す（view_save::fix_validations）。読めない形の規則は持たず、元の XML のまま残る。
//!
//! 判定（`check_input`）は Excel の判定を数式にして IronCalc で評価する。公開の API に「セルの位置で
//! 数式を評価する」入口が無いので、ブックの写しに入力を入れ、条件付き書式（数式）の規則として
//! 評価して当たるかを見る（写しなので元のブックは何も変わらない）。

use super::cond::parse_sqref;
use super::{CellRange, Done, Edit};
use crate::print::{attrs, get};
use crate::save::col_name;
use crate::{SmlLimits, Value, Workbook, check_formula, in_grid};
use ironcalc::base::Model;
use ironcalc::base::cf_types::CfRuleInput;
use ironcalc::base::types::{Cell, Color, Dxf, Fill};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

const NO_RULE: &str = "その入力規則はありません";

/// IronCalc の解析が深い入れ子で落ちない（スタックを使い切らない）ように、渡す前に見る。
pub(super) fn too_complex(f: &str) -> bool {
    check_formula(f, &SmlLimits::default()).is_err()
}
/// リストの値を直接書くときの長さの上限（文字数。Excel と同じ）。
pub const LIST_MAX_CHARS: usize = 255;
/// リストの規則が名前を指すとき、名前から名前へたどる段の上限（ちょうどまでは読む）。
pub const LIST_NAME_DEPTH: usize = 16;

/// 入力の種類（Excel の「入力値の種類」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationKind {
    /// すべての値（入力時のメッセージだけの規則）。
    Any,
    List,
    Whole,
    Decimal,
    Date,
    Time,
    TextLength,
    Custom,
}

/// 比べ方（リスト・ユーザー設定では使わない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationOp {
    Between,
    NotBetween,
    Equal,
    NotEqual,
    GreaterThan,
    LessThan,
    GreaterOrEqual,
    LessOrEqual,
}

/// 合わない入力のときの扱い（Excel の「エラー メッセージ」のスタイル）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorStyle {
    /// 停止: 確定させない。
    Stop,
    /// 注意: 続けるか聞く。
    Warning,
    /// 情報: 知らせて確定する。
    Information,
}

/// 入力規則の1つ。値（`value1`・`value2`）は Excel のダイアログの欄と同じ形:
/// リストは `a,b,c`（値の並び）か `=$A$1:$A$5`（範囲・名前）、数値・日付・時刻・長さは
/// 数値か `=` 始まりの数式（日付は `2026/1/31`、時刻は `9:30` とも書ける）、ユーザー設定は数式。
/// 数式は規則の範囲の左上のセルから見た相対参照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validation {
    pub ranges: Vec<CellRange>,
    pub kind: ValidationKind,
    pub op: ValidationOp,
    pub value1: String,
    pub value2: String,
    /// 空白を無視する。
    pub allow_blank: bool,
    /// セルにプルダウンを出す（リストのとき。ファイルの showDropDown="1" は「出さない」）。
    pub in_cell_dropdown: bool,
    pub show_input: bool,
    pub prompt_title: String,
    pub prompt: String,
    pub show_error: bool,
    pub error_style: ErrorStyle,
    pub error_title: String,
    pub error: String,
}

impl Validation {
    /// 既定（Excel の新しい規則と同じ: 空白を無視・プルダウンあり・停止のエラーを出す）。
    pub fn new(ranges: Vec<CellRange>, kind: ValidationKind) -> Self {
        Validation {
            ranges,
            kind,
            op: ValidationOp::Between,
            value1: String::new(),
            value2: String::new(),
            allow_blank: true,
            in_cell_dropdown: true,
            show_input: true,
            prompt_title: String::new(),
            prompt: String::new(),
            show_error: true,
            error_style: ErrorStyle::Stop,
            error_title: String::new(),
            error: String::new(),
        }
    }

    pub(crate) fn two(&self) -> bool {
        matches!(self.op, ValidationOp::Between | ValidationOp::NotBetween)
    }

    fn check(&self) -> Result<(), String> {
        let ok = |&(r0, c0, r1, c1): &CellRange| {
            in_grid(r0, c0) && in_grid(r1, c1) && r0 <= r1 && c0 <= c1
        };
        if self.ranges.is_empty() || !self.ranges.iter().all(ok) {
            return Err("範囲が正しくありません".to_string());
        }
        let v1 = self.value1.trim();
        if self.kind == ValidationKind::Any {
            return Ok(());
        }
        if too_complex(&self.value1) || too_complex(&self.value2) {
            return Err("数式が長すぎるか、入れ子が深すぎます".to_string());
        }
        if self.kind == ValidationKind::List
            && !v1.starts_with('=')
            && v1.chars().count() > LIST_MAX_CHARS
        {
            return Err(format!(
                "リストの値は {LIST_MAX_CHARS} 文字までにしてください"
            ));
        }
        if v1.is_empty() || (self.uses_op() && self.two() && self.value2.trim().is_empty()) {
            return Err("値を入れてください".to_string());
        }
        self.check_constants()
    }

    /// 値の欄の定数（`=` で始まらない）が種類に合い、最小 ≦ 最大か。合わない値はファイルに書くと
    /// 成り立たない規則になる。
    fn check_constants(&self) -> Result<(), String> {
        let (what, kind) = match self.kind {
            ValidationKind::Whole | ValidationKind::Decimal | ValidationKind::TextLength => {
                ("数値", self.kind)
            }
            ValidationKind::Date => ("日付（2026/1/31 の形）", self.kind),
            ValidationKind::Time => ("時刻（9:30 の形）", self.kind),
            _ => return Ok(()),
        };
        let two = self.uses_op() && self.two();
        let mut got = Vec::new();
        for v in [&self.value1, &self.value2]
            .into_iter()
            .take(1 + usize::from(two))
        {
            if v.trim().starts_with('=') {
                continue;
            }
            match constant(v, kind) {
                Some(n) => got.push(n),
                None => return Err(format!("値には{what}か、= で始まる数式を入れてください")),
            }
        }
        // 日付・時刻の数値（シリアル値）と「y/m/d」の形は比べない。
        if let [(a_form, a), (b_form, b)] = got[..]
            && a_form == b_form
            && a > b
        {
            return Err("最大値は最小値以上にしてください".to_string());
        }
        Ok(())
    }

    pub(crate) fn uses_op(&self) -> bool {
        !matches!(
            self.kind,
            ValidationKind::Any | ValidationKind::List | ValidationKind::Custom
        )
    }
}

/// 合わない入力の知らせ（`check_input`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid {
    pub style: ErrorStyle,
    /// 題（規則に無ければ「入力規則」）。
    pub title: String,
    /// 文（規則に無ければ Excel と同じ既定の文）。
    pub message: String,
}

/// 規則の文が無いときの文（日本語版 Excel の既定の文）。
const DEFAULT_ERROR: &str =
    "この値は、このセルに定義されているデータ入力規則の制限を満たしていません。";

/// 値の欄を数式（`=` なし）にする。数値はそのまま、`y/m/d` は DATE、`h:m(:s)` は TIME。
pub(crate) fn formula_of(v: &str, kind: ValidationKind) -> String {
    let t = v.trim();
    if let Some(f) = t.strip_prefix('=') {
        return f.to_string();
    }
    if t.parse::<f64>().is_ok() {
        return t.to_string();
    }
    let nums =
        |sep: char| -> Option<Vec<u32>> { t.split(sep).map(|p| p.trim().parse().ok()).collect() };
    if kind == ValidationKind::Date
        && let Some(d) = nums('/').or_else(|| nums('-'))
        && let [y, m, d] = d[..]
    {
        return format!("DATE({y},{m},{d})");
    }
    if kind == ValidationKind::Time
        && let Some(h) = nums(':')
        && (2..=3).contains(&h.len())
    {
        return format!("TIME({},{},{})", h[0], h[1], h.get(2).unwrap_or(&0));
    }
    format!("\"{}\"", t.replace('"', "\"\""))
}

/// 値の欄の定数 → (形, 大小を比べる値)。形は数値か、日付・時刻の区切りの形。読めなければ `None`。
fn constant(v: &str, kind: ValidationKind) -> Option<(bool, f64)> {
    let t = v.trim();
    if let Ok(n) = t.parse::<f64>() {
        return n.is_finite().then_some((false, n));
    }
    let parts =
        |sep: char| -> Option<Vec<u32>> { t.split(sep).map(|p| p.trim().parse().ok()).collect() };
    let n = match kind {
        ValidationKind::Date => match parts('/').or_else(|| parts('-'))?[..] {
            [y, m @ 1..=12, d @ 1..=31] => {
                f64::from(y) * 10_000.0 + f64::from(m) * 100.0 + f64::from(d)
            }
            _ => return None,
        },
        ValidationKind::Time => match parts(':')?[..] {
            [h, m @ 0..=59] => f64::from(h) * 3600.0 + f64::from(m) * 60.0,
            [h, m @ 0..=59, s @ 0..=59] => {
                f64::from(h) * 3600.0 + f64::from(m) * 60.0 + f64::from(s)
            }
            _ => return None,
        },
        _ => return None,
    };
    Some((true, n))
}

/// ファイルの formula（`=` なし）を値の欄の形にする。
fn field_of(f: &str, kind: ValidationKind) -> String {
    let t = f.trim();
    if kind == ValidationKind::List
        && let Some(inner) = t.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
    {
        return inner.replace("\"\"", "\"");
    }
    if t.is_empty() || t.parse::<f64>().is_ok() {
        t.to_string()
    } else {
        format!("={t}")
    }
}

fn value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Text(x), Value::Text(y)) => x.to_lowercase() == y.to_lowercase(),
        _ => false,
    }
}

fn literal_value(s: &str) -> Value {
    let t = s.trim();
    match t.parse::<f64>() {
        Ok(n) => Value::Number(n),
        Err(_) if t.eq_ignore_ascii_case("TRUE") => Value::Bool(true),
        Err(_) if t.eq_ignore_ascii_case("FALSE") => Value::Bool(false),
        Err(_) => Value::Text(t.to_string()),
    }
}

impl Workbook {
    /// シートの入力規則（ファイルの並び。足したものは後ろ）。
    pub fn validations(&self, sheet: u32) -> &[Validation] {
        self.history
            .validations
            .get(&sheet)
            .map_or(&[], Vec::as_slice)
    }

    /// セルに掛かる入力規則と、その番号（`validations` の並び）。
    pub fn validation_at(&self, sheet: u32, row: i32, col: i32) -> Option<(usize, &Validation)> {
        self.validations(sheet).iter().enumerate().find(|(_, v)| {
            v.ranges
                .iter()
                .any(|&(r0, c0, r1, c1)| (r0..=r1).contains(&row) && (c0..=c1).contains(&col))
        })
    }

    /// リストの規則のセルの候補（範囲の参照なら今の表示の文字。空のセルは飛ばす）。リストでない・
    /// 候補を出せない形（OFFSET・INDIRECT など）なら `None`。
    pub fn list_items(&self, sheet: u32, row: i32, col: i32) -> Option<Vec<String>> {
        let (_, v) = self.validation_at(sheet, row, col)?;
        if v.kind != ValidationKind::List {
            return None;
        }
        Some(match v.value1.trim().strip_prefix('=') {
            None => v.value1.split(',').map(|s| s.trim().to_string()).collect(),
            Some(f) => {
                let (s, rng) = self.resolve_range(sheet, f)?;
                // 値のあるセルだけを回す（列まるごとの範囲でも空のセルを1つずつ見ない）
                self.cells_in(s, rng)
                    .ok()?
                    .into_iter()
                    .map(|(s, r, c)| self.cell_text(s, r, c))
                    .filter(|t| !t.is_empty())
                    .collect()
            }
        })
    }

    /// `Sheet!$A$1:$A$5`・`$A$1:$A$5`・名前（範囲を指すもの）を（シート, 範囲）にする。名前は
    /// [`LIST_NAME_DEPTH`] 段までたどり、同じ名前に戻ったら（循環）`None`。
    fn resolve_range(&self, sheet: u32, f: &str) -> Option<(u32, CellRange)> {
        let names = self.model.workbook.get_defined_names_with_scope();
        // 名前の範囲（get_defined_names_with_scope の2つ目）はシートの番号で、sheet_id ではない
        self.model.workbook.worksheet(sheet).ok()?;
        let scope = sheet;
        let mut f = f.trim();
        // 同じ名前はいつも同じ（名前, 範囲）に解決するので、名前だけで循環を見る
        let mut seen: Vec<&str> = Vec::new();
        // 名前はシートの名前を先に、無ければブックの名前
        while let Some((n, _, def)) = names
            .iter()
            .filter(|(n, s, _)| n.eq_ignore_ascii_case(f) && (s.is_none() || *s == Some(scope)))
            .max_by_key(|(_, s, _)| s.is_some())
        {
            if seen.len() >= LIST_NAME_DEPTH || seen.iter().any(|m| m.eq_ignore_ascii_case(n)) {
                return None;
            }
            seen.push(n.as_str());
            f = def.trim_start_matches('=').trim();
        }
        let (sh, rng) = match f.rsplit_once('!') {
            Some((name, rng)) => {
                let name = name.trim_matches('\'').replace("''", "'");
                let i = self
                    .model
                    .workbook
                    .worksheets
                    .iter()
                    .position(|w| w.name.eq_ignore_ascii_case(&name))?;
                (i as u32, rng)
            }
            None => (sheet, f),
        };
        match parse_sqref(rng).as_slice() {
            [r] if !rng.contains(' ') => Some((sh, *r)),
            _ => None,
        }
    }

    /// 入力 `text` をセルに入れてよいか。合わなければ規則の扱い（停止・注意・情報）と文を返す。
    /// 規則が無い・エラーを出さない規則・空の入力（消す）は `None`（Excel と同じく消すのは判定しない）。
    /// ブックは変えない。
    // shortcut: ユーザー設定・上限下限が数式の規則・数式の入力は、ブック全体を写して計算する
    // （3万の数式で約 170ms）。上限下限が定数なら、そのセルだけの本で判定する。
    pub fn check_input(&self, sheet: u32, row: i32, col: i32, text: &str) -> Option<Invalid> {
        let (_, v) = self.validation_at(sheet, row, col)?;
        // 長すぎる・深すぎる入力は `apply` が断るので、ここでは判定しない
        if !v.show_error
            || v.kind == ValidationKind::Any
            || text.trim().is_empty()
            || too_complex(text)
        {
            return None;
        }
        let ok = match v.kind {
            ValidationKind::List => self.in_list(sheet, row, col, text),
            _ => self.formula_ok(sheet, row, col, text, v, false),
        };
        if ok {
            return None;
        }
        Some(Invalid {
            style: v.error_style,
            title: if v.error_title.is_empty() {
                "入力規則".to_string()
            } else {
                v.error_title.clone()
            },
            message: if v.error.is_empty() {
                DEFAULT_ERROR.to_string()
            } else {
                v.error.clone()
            },
        })
    }

    /// リストの候補のどれかと同じ値か（数値は数値で、文字は大文字小文字を区別せず比べる）。
    /// 候補を出せない形のリストは通す。
    fn in_list(&self, sheet: u32, row: i32, col: i32, text: &str) -> bool {
        let input = literal_value(text);
        let Some((_, v)) = self.validation_at(sheet, row, col) else {
            return true;
        };
        match v.value1.trim().strip_prefix('=') {
            None => v
                .value1
                .split(',')
                .any(|s| value_eq(&input, &literal_value(s))),
            Some(f) => {
                let Some(cells) = self
                    .resolve_range(sheet, f)
                    .and_then(|(s, rng)| self.cells_in(s, rng).ok())
                else {
                    return true;
                };
                // 空の入力は呼ぶ前に外しているので、空のセルは比べなくてよい
                cells.into_iter().any(|(s, r, c)| {
                    let cell = self.value(s, r, c);
                    value_eq(&input, &cell)
                        || value_eq(&input, &Value::Text(self.cell_text(s, r, c)))
                })
            }
        }
    }

    /// 数式の規則（数値・日付・時刻・長さ・ユーザー設定）に合うか。評価できなければ通す。
    /// `whole` はそのセルだけの本を使わない（2つの道が同じ判定になることの確認用）。
    fn formula_ok(
        &self,
        sheet: u32,
        row: i32,
        col: i32,
        text: &str,
        v: &Validation,
        whole: bool,
    ) -> bool {
        let Some((ar, ac)) = v
            .ranges
            .iter()
            .map(|r| (r.0, r.1))
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1)))
        else {
            return true;
        };
        let x = format!("{}{ar}", col_name(ac));
        let (f1, f2) = (formula_of(&v.value1, v.kind), formula_of(&v.value2, v.kind));
        let subject = if v.kind == ValidationKind::TextLength {
            format!("LEN({x})")
        } else {
            x.clone()
        };
        let cond = match v.op {
            ValidationOp::Between => format!("AND({subject}>=({f1}),{subject}<=({f2}))"),
            ValidationOp::NotBetween => format!("OR({subject}<({f1}),{subject}>({f2}))"),
            ValidationOp::Equal => format!("{subject}=({f1})"),
            ValidationOp::NotEqual => format!("{subject}<>({f1})"),
            ValidationOp::GreaterThan => format!("{subject}>({f1})"),
            ValidationOp::LessThan => format!("{subject}<({f1})"),
            ValidationOp::GreaterOrEqual => format!("{subject}>=({f1})"),
            ValidationOp::LessOrEqual => format!("{subject}<=({f1})"),
        };
        let formula = match v.kind {
            ValidationKind::Whole => format!("AND(ISNUMBER({x}),{x}=INT({x}),{cond})"),
            ValidationKind::Decimal | ValidationKind::Date | ValidationKind::Time => {
                format!("AND(ISNUMBER({x}),{cond})")
            }
            ValidationKind::TextLength => cond,
            _ => f1,
        };
        if too_complex(&formula) {
            return true;
        }
        let target = format!("{}{row}", col_name(col));
        let _date = self.model.date_scope();
        let text = super::japanese_number(text).0;
        let style = (!whole && self.input_decides(sheet, row, col, &text, v))
            .then(|| self.model.get_style_for_cell(sheet, row, col).ok())
            .flatten();
        let wb = style.is_none().then(|| self.model.workbook.clone());
        let settings = &self.model.workbook.settings;
        let r = catch_unwind(AssertUnwindSafe(move || -> Option<bool> {
            let (mut m, sheet) = match wb {
                Some(wb) => (Model::from_workbook(wb, "en").ok()?, sheet),
                None => {
                    let mut m = Model::new_empty("v", &settings.locale, &settings.tz, "en").ok()?;
                    m.workbook.settings.date1904 = settings.date1904;
                    m.set_cell_style(0, row, col, &style?).ok()?;
                    (m, 0)
                }
            };
            m.set_user_input(sheet, row, col, text).ok()?;
            m.evaluate();
            for ws in &mut m.workbook.worksheets {
                ws.conditional_formatting.clear();
            }
            // 当たったかは、基の背景と違う色が付くかで見る
            let base = m.get_style_for_cell(sheet, row, col).ok()?.fill.color;
            let mark = ["#010203", "#030201"]
                .into_iter()
                .map(|c| Color::Rgb(c.to_string()))
                .find(|c| *c != base)?;
            let rule = CfRuleInput::Formula {
                formula,
                format: Dxf {
                    fill: Some(Fill {
                        color: mark.clone(),
                    }),
                    ..Default::default()
                },
                stop_if_true: false,
            };
            m.add_conditional_formatting(sheet, &format!("{x} {target}"), rule)
                .ok()?;
            m.evaluate_conditional_formatting();
            let ext = m.get_extended_style_for_cell(sheet, row, col).ok()?;
            Some(ext.style.fill.color == mark)
        }));
        r.ok().flatten().unwrap_or(true)
    }

    /// 判定が入力とそのセルの書式だけで決まるか（本のほかのセルを読まない）。
    fn input_decides(&self, sheet: u32, row: i32, col: i32, text: &str, v: &Validation) -> bool {
        let constant = |s: &str| !s.trim().starts_with('=');
        // 数式の入力（`+A1`・`-A1` も）は、ほかのセルを読む
        let formula =
            text.starts_with(['=', '+']) || (text.starts_with('-') && text.parse::<f64>().is_err());
        v.kind != ValidationKind::Custom
            && constant(&v.value1)
            && (!v.two() || constant(&v.value2))
            && !formula
            // 結合の中・配列数式の上は書けない（本を写す道は「通す」になる）
            && self.model.workbook.worksheet(sheet).is_ok_and(|ws| {
                !ws.is_covered_cell(row, col)
                    && !matches!(
                        ws.sheet_data.cell(row, col).as_deref(),
                        Some(Cell::ArrayFormula { .. } | Cell::SpillCell { .. })
                    )
            })
    }

    /// 入力規則の操作を当てる。元に戻すはシートの控えで入れ替える。
    pub(super) fn run_validation(&mut self, edit: &Edit) -> Result<Done, String> {
        let (sheet, index, new) = match edit {
            Edit::AddValidation { sheet, rule } => (*sheet, None, Some(rule)),
            Edit::UpdateValidation { sheet, index, rule } => (*sheet, Some(*index), Some(rule)),
            Edit::DeleteValidation { sheet, index } => (*sheet, Some(*index), None),
            _ => return Err("この操作はここでは扱えません".to_string()),
        };
        let snap = self.snap(sheet)?;
        let mut list = snap.dv.clone().unwrap_or_default();
        if let Some(i) = index
            && i >= list.len()
        {
            return Err(NO_RULE.to_string());
        }
        match (index, new) {
            (_, Some(rule)) => {
                rule.check()?;
                // 打ち間違えた式はそのままファイルに書かない。変えていない値は見ない
                // （もらったファイルの、読めない式の規則の範囲や文は直せるように）。
                let old = index.and_then(|i| list.get(i));
                let at = rule.ranges.first().map_or((1, 1), |r| (r.0, r.1));
                for (new, old) in [
                    (&rule.value1, old.map(|o| &o.value1)),
                    (&rule.value2, old.map(|o| &o.value2)),
                ] {
                    if rule.kind != ValidationKind::Any
                        && Some(new) != old
                        && let Some(body) = new.trim().strip_prefix('=')
                        && !self.formula_parses(sheet, at.0, at.1, body)
                    {
                        return Err(format!("数式が正しくありません: {}", new.trim()));
                    }
                }
                let overlap = list.iter().enumerate().any(|(i, o)| {
                    Some(i) != index
                        && o.ranges.iter().any(|a| {
                            rule.ranges
                                .iter()
                                .any(|b| a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3)
                        })
                });
                if overlap {
                    return Err(
                        "ほかの入力規則と重なる範囲です。先にその規則を変えるか消してください"
                            .to_string(),
                    );
                }
                match index {
                    Some(i) => list[i] = rule.clone(),
                    None => list.push(rule.clone()),
                }
            }
            (Some(i), None) => {
                list.remove(i);
            }
            (None, None) => {}
        }
        self.history.validations.insert(sheet, list);
        Ok((Vec::new(), Some((sheet, snap))))
    }

    /// 入力規則が開いた時と違うシート（保存で `<dataValidations>` を書き直す）。
    pub(crate) fn validation_changed_sheets(&self) -> BTreeSet<u32> {
        let h = &self.history;
        let get =
            |m: &BTreeMap<u32, Vec<Validation>>, s: &u32| m.get(s).cloned().unwrap_or_default();
        h.validations
            .keys()
            .chain(h.validations_open.keys())
            .filter(|s| get(&h.validations, s) != get(&h.validations_open, s))
            .copied()
            .collect()
    }

    /// 読み込み時に、各シートの XML の入力規則を読む。読めない形の規則は数えて警告にする。
    pub(crate) fn read_validations(&mut self, pkg: &ppew_core::package::Package) {
        let Ok(paths) = crate::save::sheet_paths(pkg) else {
            return;
        };
        let mut unread = 0;
        for (i, p) in paths.iter().enumerate() {
            let Ok(b) = pkg.read_xml_part(p) else {
                continue;
            };
            let (list, bad) = parse(&b);
            unread += bad;
            if !list.is_empty() {
                self.history.validations.insert(i as u32, list);
            }
        }
        self.history.validations_open = self.history.validations.clone();
        if unread > 0 {
            self.warnings
                .push("入力規則の一部は読めないため働きません（保存ではそのまま残します）".into());
        }
    }
}

/// 行・列の挿入削除に合わせて範囲を動かす（全部消えた範囲・規則は捨てる。Excel と同じ）。
pub(super) fn shift_validations(list: Vec<Validation>, st: &super::Structure) -> Vec<Validation> {
    use super::sort_filter::map_span;
    list.into_iter()
        .filter_map(|mut v| {
            v.ranges = v
                .ranges
                .iter()
                .filter_map(|&(r0, c0, r1, c1)| {
                    if st.cols {
                        map_span(st, c0, c1).map(|(a, b)| (r0, a, r1, b))
                    } else {
                        map_span(st, r0, r1).map(|(a, b)| (a, c0, b, c1))
                    }
                })
                .collect();
            (!v.ranges.is_empty()).then_some(v)
        })
        .collect()
}

/// 読みかけの `<dataValidation>`。
#[derive(Default)]
struct Raw {
    attrs: Vec<(String, String)>,
    f1: String,
    f2: String,
    sqref: String,
}

impl Raw {
    fn finish(self) -> Option<Validation> {
        let a = &self.attrs;
        let kind = match get(a, "type").unwrap_or("none") {
            "none" => ValidationKind::Any,
            "list" => ValidationKind::List,
            "whole" => ValidationKind::Whole,
            "decimal" => ValidationKind::Decimal,
            "date" => ValidationKind::Date,
            "time" => ValidationKind::Time,
            "textLength" => ValidationKind::TextLength,
            "custom" => ValidationKind::Custom,
            _ => return None,
        };
        let op = match get(a, "operator").unwrap_or("between") {
            "between" => ValidationOp::Between,
            "notBetween" => ValidationOp::NotBetween,
            "equal" => ValidationOp::Equal,
            "notEqual" => ValidationOp::NotEqual,
            "greaterThan" => ValidationOp::GreaterThan,
            "lessThan" => ValidationOp::LessThan,
            "greaterThanOrEqual" => ValidationOp::GreaterOrEqual,
            "lessThanOrEqual" => ValidationOp::LessOrEqual,
            _ => return None,
        };
        let error_style = match get(a, "errorStyle").unwrap_or("stop") {
            "stop" => ErrorStyle::Stop,
            "warning" => ErrorStyle::Warning,
            "information" => ErrorStyle::Information,
            _ => return None,
        };
        let flag = |k: &str| matches!(get(a, k), Some("1" | "true"));
        let text = |k: &str| get(a, k).unwrap_or_default().to_string();
        let sqref = get(a, "sqref").map_or(self.sqref.clone(), str::to_string);
        let ranges = parse_sqref(&sqref);
        if ranges.is_empty() || ranges.len() != sqref.split_whitespace().count() {
            return None;
        }
        Some(Validation {
            ranges,
            kind,
            op,
            value1: field_of(&self.f1, kind),
            value2: field_of(&self.f2, kind),
            allow_blank: flag("allowBlank"),
            in_cell_dropdown: !flag("showDropDown"),
            show_input: flag("showInputMessage"),
            prompt_title: text("promptTitle"),
            prompt: text("prompt"),
            show_error: flag("showErrorMessage"),
            error_style,
            error_title: text("errorTitle"),
            error: text("error"),
        })
    }
}

/// 1シートで読む `<dataValidation>` の数の上限。超えた分は読まず「読めなかった」に数える（ファイルには残る）。
/// 1件ごとに範囲・式・メッセージの文字列を持つので、部品の大きさだけでは件数が抑えられない。
const MAX_VALIDATIONS: usize = 65_536;

/// シートの XML の入力規則（読めたもの, 読めなかった数）。
pub(crate) fn parse(xml: &[u8]) -> (Vec<Validation>, usize) {
    if !crate::print::mentions(xml, "dataValidation") {
        return (Vec::new(), 0);
    }
    parse_max(xml, MAX_VALIDATIONS)
}

fn parse_max(xml: &[u8], max: usize) -> (Vec<Validation>, usize) {
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let (mut out, mut bad) = (Vec::new(), 0);
    let mut cur: Option<Raw> = None;
    // 読んでいる子要素（formula1・formula2・sqref）
    let mut field: Option<Vec<u8>> = None;
    let push = |cur: &mut Option<Raw>, field: &Option<Vec<u8>>, s: &str| {
        if let (Some(raw), Some(f)) = (cur.as_mut(), field) {
            match f.as_slice() {
                b"formula1" => raw.f1.push_str(s),
                b"formula2" => raw.f2.push_str(s),
                b"sqref" => raw.sqref.push_str(s),
                _ => {}
            }
        }
    };
    loop {
        let ev = match r.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(ev) => ev,
        };
        match ev {
            Event::Start(e) | Event::Empty(e)
                if e.local_name().as_ref() == b"dataValidation" && out.len() >= max =>
            {
                bad += 1;
            }
            Event::Start(e) if e.local_name().as_ref() == b"dataValidation" => {
                cur = Some(Raw {
                    attrs: attrs(&e),
                    ..Default::default()
                });
            }
            Event::Empty(e) if e.local_name().as_ref() == b"dataValidation" => {
                let raw = Raw {
                    attrs: attrs(&e),
                    ..Default::default()
                };
                match raw.finish() {
                    Some(v) => out.push(v),
                    None => bad += 1,
                }
            }
            Event::Start(e) if cur.is_some() => {
                let n = e.local_name().as_ref().to_vec();
                if matches!(n.as_slice(), b"formula1" | b"formula2" | b"sqref") {
                    field = Some(n);
                }
            }
            Event::Text(t) => {
                if let Ok(s) = t.decode() {
                    push(&mut cur, &field, &s);
                }
            }
            Event::GeneralRef(g) => {
                let c = match g.resolve_char_ref() {
                    Ok(Some(c)) => Some(c),
                    _ => match g.decode().ok().as_deref() {
                        Some("quot") => Some('"'),
                        Some("amp") => Some('&'),
                        Some("lt") => Some('<'),
                        Some("gt") => Some('>'),
                        Some("apos") => Some('\''),
                        _ => None,
                    },
                };
                if let Some(c) = c {
                    push(&mut cur, &field, c.encode_utf8(&mut [0; 4]));
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                b"dataValidation" => {
                    if let Some(raw) = cur.take() {
                        match raw.finish() {
                            Some(v) => out.push(v),
                            None => bad += 1,
                        }
                    }
                    field = None;
                }
                b"formula1" | b"formula2" | b"sqref" => field = None,
                _ => {}
            },
            _ => {}
        }
        buf.clear();
    }
    (out, bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// そのセルだけの本と、本を丸ごと写す道が同じ判定になる（書式・結合・配列数式も）。
    #[test]
    fn validation_one_cell_model_matches_whole_book() {
        let mut wb = crate::new_workbook().unwrap();
        // 1行目は素、2行目は文字列の書式、3行目は日付の書式、4行目は ' 付き、5行目は配列数式
        wb.set_input(0, 3, 1, "2026/1/1").unwrap();
        wb.set_input(0, 4, 1, "'1").unwrap();
        wb.set_input(0, 5, 1, "=SEQUENCE(1,2)").unwrap();
        let mut st = wb.model.get_style_for_cell(0, 2, 1).unwrap();
        st.num_fmt = "@".into();
        wb.model.set_cell_style(0, 2, 1, &st).unwrap();
        wb.apply(crate::Edit::Merge {
            sheet: 0,
            range: (6, 1, 7, 1),
        })
        .unwrap();
        use ValidationKind::*;
        use ValidationOp::*;
        let inputs = [
            "5",
            "0",
            "10",
            "11",
            "-3",
            "-",
            "1.5",
            "５",
            "¥7",
            "50%",
            "1,000",
            "abc",
            "TRUE",
            "#N/A",
            "'5",
            "2026/1/2",
            "2025/12/31",
            "12:30",
            "=1+4",
            "+A3",
            "-A3",
            "a@b.test",
        ];
        let kinds = [
            (Whole, "0", "10"),
            (Decimal, "-3", "1.5"),
            (Date, "2026/1/1", "2026/12/31"),
            (Time, "9:00", "17:30:00"),
            (TextLength, "1", "3"),
            (Whole, "abc", "10"),
        ];
        let ops = [
            Between,
            NotBetween,
            Equal,
            NotEqual,
            GreaterThan,
            LessThan,
            GreaterOrEqual,
            LessOrEqual,
        ];
        let mut seen = [0, 0];
        for (kind, a, b) in kinds {
            for op in ops {
                let v = Validation {
                    op,
                    value1: a.into(),
                    value2: b.into(),
                    ..Validation::new(vec![(1, 1, 8, 1)], kind)
                };
                for row in [1, 2, 3, 4, 5, 7] {
                    for text in inputs {
                        let own = wb.formula_ok(0, row, 1, text, &v, false);
                        let whole = wb.formula_ok(0, row, 1, text, &v, true);
                        assert_eq!(own, whole, "{kind:?} {op:?} 行{row} {text}");
                        seen[usize::from(own)] += 1;
                    }
                }
            }
        }
        assert!(seen[0] > 0 && seen[1] > 0);
    }

    fn one(xml: &str) -> (Vec<Validation>, usize) {
        parse(format!("<worksheet><dataValidations>{xml}</dataValidations></worksheet>").as_bytes())
    }

    #[test]
    fn validation_reads_every_kind_and_operator() {
        let kinds = [
            ("", ValidationKind::Any),
            (r#"type="none""#, ValidationKind::Any),
            (r#"type="list""#, ValidationKind::List),
            (r#"type="whole""#, ValidationKind::Whole),
            (r#"type="decimal""#, ValidationKind::Decimal),
            (r#"type="date""#, ValidationKind::Date),
            (r#"type="time""#, ValidationKind::Time),
            (r#"type="textLength""#, ValidationKind::TextLength),
            (r#"type="custom""#, ValidationKind::Custom),
        ];
        for (a, k) in kinds {
            let (v, bad) = one(&format!(r#"<dataValidation {a} sqref="A1"/>"#));
            assert_eq!((v.first().map(|v| v.kind), bad), (Some(k), 0), "{a}");
        }
        let ops = [
            ("", ValidationOp::Between),
            ("between", ValidationOp::Between),
            ("notBetween", ValidationOp::NotBetween),
            ("equal", ValidationOp::Equal),
            ("notEqual", ValidationOp::NotEqual),
            ("greaterThan", ValidationOp::GreaterThan),
            ("lessThan", ValidationOp::LessThan),
            ("greaterThanOrEqual", ValidationOp::GreaterOrEqual),
            ("lessThanOrEqual", ValidationOp::LessOrEqual),
        ];
        for (o, op) in ops {
            let a = if o.is_empty() {
                String::new()
            } else {
                format!(r#"operator="{o}""#)
            };
            let (v, bad) = one(&format!(r#"<dataValidation type="whole" {a} sqref="A1"/>"#));
            assert_eq!((v.first().map(|v| v.op), bad), (Some(op), 0), "{o}");
        }
    }

    #[test]
    fn validation_with_children_keeps_attrs_and_formulas() {
        let (v, bad) = one(
            r#"<dataValidation type="whole" operator="lessThan" sqref="B2"><formula1>5</formula1><formula2>7</formula2></dataValidation>"#,
        );
        assert_eq!(bad, 0);
        let mut want = Validation::new(vec![(2, 2, 2, 2)], ValidationKind::Whole);
        want.op = ValidationOp::LessThan;
        want.value1 = "5".into();
        want.value2 = "7".into();
        (want.allow_blank, want.show_input, want.show_error) = (false, false, false);
        assert_eq!(v, vec![want]);
    }

    #[test]
    fn validation_formula_resolves_char_and_entity_refs() {
        let (v, _) = one(
            r#"<dataValidation type="custom" sqref="A1"><formula1>&#65;&#x31;&lt;&gt;&quot;x&apos;&amp;&quot;</formula1></dataValidation>"#,
        );
        assert_eq!(v[0].value1, r#"=A1<>"x'&""#);
    }

    #[test]
    fn validation_text_outside_formula_children_is_ignored() {
        // formula1 の後ろの文字
        let (v, _) = one(
            r#"<dataValidation type="whole" sqref="A1"><formula1>1</formula1>2</dataValidation>"#,
        );
        assert_eq!(v[0].value1, "1");
        // 規則の外の formula1 の中に規則があっても、規則の直下の文字は値ではない
        let (v, _) = one(
            r#"<formula1><dataValidation type="whole" sqref="A1">5</dataValidation></formula1>"#,
        );
        assert_eq!(v[0].value1, "");
    }

    #[test]
    fn validation_bad_rules_are_counted() {
        // 種類・比べ方・スタイルが分からない、sqref が空・一部だけ読める
        let (v, bad) = one(
            r#"<dataValidation type="bogus" sqref="A1"><formula1>1</formula1></dataValidation>
            <dataValidation type="whole" operator="bogus" sqref="A1"><formula1>1</formula1></dataValidation>
            <dataValidation errorStyle="bogus" sqref="A1"/>
            <dataValidation type="whole" sqref=""/>
            <dataValidation type="whole" sqref="A1 B"/>
            <dataValidation type="whole" sqref="C3"/>"#,
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].ranges, vec![(3, 3, 3, 3)]);
        assert_eq!(bad, 5);
    }

    #[test]
    fn validation_count_exact_and_one_over() {
        let dv =
            r#"<dataValidation type="whole" sqref="A1"><formula1>1</formula1></dataValidation>"#;
        let xml = |n: usize| {
            format!(
                "<worksheet><dataValidations>{}</dataValidations></worksheet>",
                dv.repeat(n)
            )
        };
        let (ok, bad) = parse_max(xml(3).as_bytes(), 3);
        assert_eq!((ok.len(), bad), (3, 0));
        let (ok, bad) = parse_max(xml(4).as_bytes(), 3);
        assert_eq!((ok.len(), bad), (3, 1));
        let empty = r#"<dataValidation type="whole" sqref="A1"/>"#.repeat(4);
        let (ok, bad) = parse_max(format!("<w>{empty}</w>").as_bytes(), 2);
        assert_eq!(ok.len() + bad, 4);
        assert!(ok.len() <= 2);
    }

    #[test]
    fn validation_refuses_impossible_values() {
        let mut wb = crate::new_workbook().unwrap();
        use ValidationKind::*;
        let mut add = |kind, v1: &str, v2: &str| {
            let mut rule = Validation::new(vec![(1, 1, 1, 1)], kind);
            (rule.value1, rule.value2) = (v1.into(), v2.into());
            let ok = wb
                .apply(crate::Edit::AddValidation { sheet: 0, rule })
                .is_ok();
            if ok {
                wb.apply(crate::Edit::DeleteValidation { sheet: 0, index: 0 })
                    .unwrap();
            }
            ok
        };
        assert!(!add(Whole, "10", "1"));
        assert!(!add(Decimal, "abc", "1"));
        assert!(!add(Whole, "=((", "5"));
        assert!(!add(Custom, "=SUM(", ""));
        assert!(!add(Date, "2026/2/1", "2026/1/31"));
        assert!(!add(Time, "9時", "18:00"));
        assert!(add(Whole, "1", "1"));
        assert!(add(Decimal, "=A2", "-3"));
        assert!(add(Date, "2026/1/1", "=TODAY()"));
        assert!(add(Time, "9:00", "18:00"));
        assert!(add(List, "abc", ""));
    }

    #[test]
    fn validation_two_values_only_for_between() {
        let mut v = Validation::new(vec![(1, 1, 1, 1)], ValidationKind::Whole);
        assert!(v.two());
        v.op = ValidationOp::NotBetween;
        assert!(v.two());
        v.op = ValidationOp::Equal;
        assert!(!v.two());
    }

    #[test]
    fn validation_literal_and_value_eq() {
        assert_eq!(literal_value(" true "), Value::Bool(true));
        assert_eq!(literal_value("False"), Value::Bool(false));
        assert_eq!(literal_value("x"), Value::Text("x".into()));
        assert_eq!(literal_value("2"), Value::Number(2.0));
        assert!(value_eq(&Value::Bool(true), &Value::Bool(true)));
        assert!(!value_eq(&Value::Bool(true), &Value::Bool(false)));
        assert!(!value_eq(&Value::Bool(true), &Value::Number(1.0)));
    }

    #[test]
    fn validation_resolve_range_scope_and_spaces() {
        let mut wb = crate::tests::blank();
        let (second, _) = wb.model.new_sheet();
        wb.model
            .new_defined_name("L", None, "Sheet1!$B$1:$B$3")
            .unwrap();
        wb.model
            .new_defined_name("L", Some(1), &format!("{second}!$A$1:$A$2"))
            .unwrap();
        // シートの名前はそのシートだけ。ほかのシートはブックの名前
        assert_eq!(wb.resolve_range(0, "L"), Some((0, (1, 2, 3, 2))));
        assert_eq!(wb.resolve_range(1, "L"), Some((1, (1, 1, 2, 1))));
        assert_eq!(wb.resolve_range(0, "$A$1:$A$3"), Some((0, (1, 1, 3, 1))));
        // 空白で区切った範囲（読めない片を含む）は1つの範囲ではない
        assert_eq!(wb.resolve_range(0, "$A$1:$A$3 x"), None);
    }
}
