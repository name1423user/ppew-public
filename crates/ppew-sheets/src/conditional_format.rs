//! 右パネルの条件付き書式の欄の決まり（PLAN sheets M3-T07、AC-017）。GPUI に依存しない。
//! 欄の状態から `CfRuleSpec` を作る計算・一覧の上へ/下へを押せるか・操作の当て方をここに置き、
//! main.rs はボタンを並べるだけ。規則そのものの検査・評価・元に戻すは ppew-sml。

use ppew_sml::{CF_RANK_MAX, CellRange, CfOp, CfRuleInfo, CfRuleSpec, CfStyle, Edit};

use crate::format_panel::{RuleField, cell_range};
use crate::sheet_view::Book;
use crate::ui_layout::Rect;

const BAD_RANK: &str = "順位は数で入れてください";

/// 規則の種類（右パネルで作れるもの）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CfKind {
    CellValue,
    TopBottom,
    DataBar,
    ColorScale,
    Formula,
}

impl CfKind {
    pub const ALL: [CfKind; 5] = [
        CfKind::CellValue,
        CfKind::TopBottom,
        CfKind::DataBar,
        CfKind::ColorScale,
        CfKind::Formula,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CfKind::CellValue => "セルの値",
            CfKind::TopBottom => "上位/下位",
            CfKind::DataBar => "データバー",
            CfKind::ColorScale => "カラースケール",
            CfKind::Formula => "数式",
        }
    }

    pub fn of(spec: &CfRuleSpec) -> Self {
        match spec {
            CfRuleSpec::CellValue { .. } => CfKind::CellValue,
            CfRuleSpec::TopBottom { .. } => CfKind::TopBottom,
            CfRuleSpec::DataBar { .. } => CfKind::DataBar,
            CfRuleSpec::ColorScale { .. } => CfKind::ColorScale,
            CfRuleSpec::Formula { .. } => CfKind::Formula,
        }
    }

    /// その種類の新しい規則（書式は `style` を引き継ぐ）。
    fn spec(self, style: CfStyle) -> CfRuleSpec {
        match self {
            CfKind::CellValue => CfRuleSpec::CellValue {
                op: CfOp::GreaterThan,
                value: String::new(),
                value2: None,
                style,
            },
            CfKind::TopBottom => CfRuleSpec::TopBottom {
                bottom: false,
                rank: 10,
                percent: false,
                style,
            },
            CfKind::DataBar => CfRuleSpec::DataBar {
                color: BAR_COLOR,
                show_value: true,
            },
            CfKind::ColorScale => CfRuleSpec::ColorScale {
                colors: SCALE2.to_vec(),
            },
            CfKind::Formula => CfRuleSpec::Formula {
                formula: String::new(),
                style,
            },
        }
    }
}

/// セルの値の比べ方と名前。
pub const CF_OPS: [(CfOp, &str); 8] = [
    (CfOp::GreaterThan, "＞"),
    (CfOp::GreaterOrEqual, "≧"),
    (CfOp::LessThan, "＜"),
    (CfOp::LessOrEqual, "≦"),
    (CfOp::Equal, "＝"),
    (CfOp::NotEqual, "≠"),
    (CfOp::Between, "範囲内"),
    (CfOp::NotBetween, "範囲外"),
];

/// 2つ目の値を使う比べ方。
pub fn two_values(op: CfOp) -> bool {
    matches!(op, CfOp::Between | CfOp::NotBetween)
}

/// 新しい規則の書式（何も変えない規則にならないよう塗りを付ける。道具バーの塗りと同じ黄）。
pub const DEFAULT_STYLE: CfStyle = CfStyle {
    fill: Some(crate::format_panel::TOOLBAR_FILL),
    text_color: None,
    bold: None,
    italic: None,
    underline: None,
};
/// データバー・カラースケールの既定の色（色の見本の中から）。
pub const BAR_COLOR: u32 = 0x0070C0;
pub const SCALE2: [u32; 2] = [0xFFFFFF, 0x00B050];
pub const SCALE3: [u32; 3] = [0xFF0000, 0xFFFF00, 0x00B050];

/// 書式の太字・斜体・下線。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CfFlag {
    Bold,
    Italic,
    Underline,
}

/// 規則を足す・変える欄。
#[derive(Clone, Debug, PartialEq)]
pub struct CfForm {
    pub sheet: usize,
    /// 変える規則の番号（`cond_formats` の index）。None なら足す。
    pub index: Option<usize>,
    /// 規則の範囲（1 始まり）。足すときは選択範囲、変えるときは規則の範囲。
    pub ranges: Vec<CellRange>,
    pub spec: CfRuleSpec,
    /// 上位/下位の数の欄（数でない文字も残す）。
    pub rank: String,
}

impl CfForm {
    /// 選択範囲に足す欄（セルの値・塗り）。
    pub fn new(sheet: usize, sel: &Rect) -> Self {
        Self {
            sheet,
            index: None,
            ranges: vec![cell_range(sel)],
            spec: CfKind::CellValue.spec(DEFAULT_STYLE),
            rank: "10".into(),
        }
    }

    /// 一覧の規則を変える欄。右パネルで扱えない種類（`rule` が None）は None。
    pub fn edit(sheet: usize, info: &CfRuleInfo) -> Option<Self> {
        let spec = info.rule.clone()?;
        let rank = match &spec {
            CfRuleSpec::TopBottom { rank, .. } => rank.to_string(),
            _ => "10".into(),
        };
        Some(Self {
            sheet,
            index: Some(info.index),
            ranges: info.ranges.clone(),
            spec,
            rank,
        })
    }

    pub fn kind(&self) -> CfKind {
        CfKind::of(&self.spec)
    }

    /// 書式（データバー・カラースケールには無い）。
    pub fn style(&self) -> Option<&CfStyle> {
        match &self.spec {
            CfRuleSpec::CellValue { style, .. }
            | CfRuleSpec::TopBottom { style, .. }
            | CfRuleSpec::Formula { style, .. } => Some(style),
            _ => None,
        }
    }

    fn style_mut(&mut self) -> Option<&mut CfStyle> {
        match &mut self.spec {
            CfRuleSpec::CellValue { style, .. }
            | CfRuleSpec::TopBottom { style, .. }
            | CfRuleSpec::Formula { style, .. } => Some(style),
            _ => None,
        }
    }

    /// 種類を変える（同じ種類なら何もしない。書式は引き継ぐ）。
    pub fn set_kind(&mut self, k: CfKind) {
        if k != self.kind() {
            self.spec = k.spec(self.style().copied().unwrap_or(DEFAULT_STYLE));
        }
    }

    /// セルの値の比べ方。
    pub fn set_op(&mut self, new: CfOp) {
        if let CfRuleSpec::CellValue { op, .. } = &mut self.spec {
            *op = new;
        }
    }

    /// 上位と下位・件数と % を切り替える。
    pub fn set_top(&mut self, is_bottom: Option<bool>, is_percent: Option<bool>) {
        if let CfRuleSpec::TopBottom {
            bottom, percent, ..
        } = &mut self.spec
        {
            *bottom = is_bottom.unwrap_or(*bottom);
            *percent = is_percent.unwrap_or(*percent);
        }
    }

    /// 色: データバーの色、カラースケールの `i` 番目の色。
    pub fn set_color(&mut self, i: usize, c: u32) {
        match &mut self.spec {
            CfRuleSpec::DataBar { color, .. } => *color = c,
            CfRuleSpec::ColorScale { colors } => {
                if let Some(x) = colors.get_mut(i) {
                    *x = c;
                }
            }
            _ => {}
        }
    }

    /// データバーの「値も出す」を切り替える。
    pub fn toggle_show_value(&mut self) {
        if let CfRuleSpec::DataBar { show_value, .. } = &mut self.spec {
            *show_value = !*show_value;
        }
    }

    /// カラースケールを2色・3色にする（両端の色は残す）。
    pub fn set_scale(&mut self, three: bool) {
        if let CfRuleSpec::ColorScale { colors } = &mut self.spec {
            let (lo, hi) = (
                colors.first().copied().unwrap_or(SCALE3[0]),
                colors.last().copied().unwrap_or(SCALE3[2]),
            );
            *colors = if three {
                vec![lo, SCALE3[1], hi]
            } else {
                vec![lo, hi]
            };
        }
    }

    /// 書式の塗り・文字色（None は変えない）。
    pub fn set_fill(&mut self, c: Option<u32>) {
        if let Some(s) = self.style_mut() {
            s.fill = c;
        }
    }

    pub fn set_text_color(&mut self, c: Option<u32>) {
        if let Some(s) = self.style_mut() {
            s.text_color = c;
        }
    }

    /// 太字などを付ける・外す（外すと「変えない」）。
    pub fn toggle_flag(&mut self, f: CfFlag) {
        if let Some(s) = self.style_mut() {
            let v = match f {
                CfFlag::Bold => &mut s.bold,
                CfFlag::Italic => &mut s.italic,
                CfFlag::Underline => &mut s.underline,
            };
            *v = if v.is_some() { None } else { Some(true) };
        }
    }

    pub fn flag(&self, f: CfFlag) -> bool {
        self.style().is_some_and(|s| {
            match f {
                CfFlag::Bold => s.bold,
                CfFlag::Italic => s.italic,
                CfFlag::Underline => s.underline,
            }
            .is_some()
        })
    }

    /// 入力欄に出す文字。今の種類で使わない欄なら None。
    pub fn text(&self, f: RuleField) -> Option<String> {
        match (f, &self.spec) {
            (RuleField::CfValue1, CfRuleSpec::CellValue { value, .. }) => Some(value.clone()),
            (RuleField::CfValue2, CfRuleSpec::CellValue { op, value2, .. }) if two_values(*op) => {
                Some(value2.clone().unwrap_or_default())
            }
            (RuleField::CfRank, CfRuleSpec::TopBottom { .. }) => Some(self.rank.clone()),
            (RuleField::CfFormula, CfRuleSpec::Formula { formula, .. }) => Some(formula.clone()),
            _ => None,
        }
    }

    /// 入力欄の文字を欄の状態に書く（当てるのは「追加」「変更」）。書いたら true。
    pub fn set_text(&mut self, f: RuleField, text: String) -> bool {
        if self.text(f).is_none() {
            return false;
        }
        match (f, &mut self.spec) {
            (RuleField::CfValue1, CfRuleSpec::CellValue { value, .. }) => *value = text,
            (RuleField::CfValue2, CfRuleSpec::CellValue { value2, .. }) => *value2 = Some(text),
            (RuleField::CfRank, _) => self.rank = text,
            (RuleField::CfFormula, CfRuleSpec::Formula { formula, .. }) => *formula = text,
            _ => return false,
        }
        true
    }

    /// 欄の状態 → 規則。順位が数でなければ理由（範囲・値の検査は ppew-sml が断る）。
    pub fn rule(&self) -> Result<CfRuleSpec, String> {
        let mut spec = self.spec.clone();
        match &mut spec {
            CfRuleSpec::TopBottom { rank, .. } => {
                *rank = self.rank.trim().parse().map_err(|_| BAD_RANK.to_string())?;
            }
            CfRuleSpec::CellValue { op, value2, .. } if !two_values(*op) => *value2 = None,
            _ => {}
        }
        Ok(spec)
    }

    /// 当てる操作（足す・変える）。
    pub fn to_edit(&self) -> Result<Edit, String> {
        let (sheet, ranges, rule) = (self.sheet as u32, self.ranges.clone(), self.rule()?);
        Ok(match self.index {
            None => Edit::AddCondFormat {
                sheet,
                ranges,
                rule,
            },
            Some(index) => Edit::UpdateCondFormat {
                sheet,
                index,
                ranges,
                rule,
            },
        })
    }
}

/// 上位/下位の順位の上限（% なら 100）。
pub fn rank_max(percent: bool) -> u32 {
    if percent { 100 } else { CF_RANK_MAX }
}

/// 一覧の `pos` 番目（優先順位の順）を上へ・下へ動かせるか。
pub fn can_move(len: usize, pos: usize, up: bool) -> bool {
    if up {
        pos > 0 && pos < len
    } else {
        pos + 1 < len
    }
}

/// 規則の範囲（1 始まり）の文字（`A1:B5 D1`）。
pub fn ranges_text(ranges: &[CellRange]) -> String {
    let a1 = |r: i32, c: i32| {
        format!(
            "{}{r}",
            crate::grid::col_name(usize::try_from(c - 1).unwrap_or(0))
        )
    };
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

/// 一覧の1行の説明（優先順位・範囲・種類・条件）。
pub fn rule_label(info: &CfRuleInfo) -> String {
    let condition = match &info.rule {
        Some(CfRuleSpec::CellValue {
            op, value, value2, ..
        }) => match value2 {
            Some(v2) if two_values(*op) => {
                let side = if *op == CfOp::Between {
                    "の間"
                } else {
                    "の外"
                };
                format!(" {value}〜{v2} {side}")
            }
            _ => {
                let name = CF_OPS.iter().find(|o| o.0 == *op).map_or("", |o| o.1);
                format!(" {name} {value}")
            }
        },
        Some(CfRuleSpec::TopBottom {
            bottom,
            rank,
            percent,
            ..
        }) => {
            let side = if *bottom { "下位" } else { "上位" };
            let unit = if *percent { "%" } else { "" };
            format!(" {side} {rank}{unit}")
        }
        Some(CfRuleSpec::Formula { formula, .. }) => format!(" {formula}"),
        _ => String::new(),
    };
    format!(
        "{}. {}  {}{condition}",
        info.priority, info.sqref, info.kind
    )
}

/// 一覧の行に出す色の見本（塗り, 文字色）。データバー・カラースケールは色を塗りとして並べる。
pub fn rule_colors(info: &CfRuleInfo) -> Vec<(Option<u32>, Option<u32>)> {
    match &info.rule {
        Some(
            CfRuleSpec::CellValue { style, .. }
            | CfRuleSpec::TopBottom { style, .. }
            | CfRuleSpec::Formula { style, .. },
        ) => (style.fill.is_some() || style.text_color.is_some())
            .then_some((style.fill, style.text_color))
            .into_iter()
            .collect(),
        Some(CfRuleSpec::DataBar { color, .. }) => vec![(Some(*color), None)],
        Some(CfRuleSpec::ColorScale { colors }) => {
            colors.iter().map(|c| (Some(*c), None)).collect()
        }
        None => Vec::new(),
    }
}

/// 右パネルの条件付き書式の欄。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CondPanel {
    pub open: bool,
    pub form: Option<CfForm>,
}

impl Book {
    /// 表示中のシートの条件付き書式（優先順位の順）。編集できない本では空。
    pub fn cond_rules(&self) -> Vec<CfRuleInfo> {
        self.doc
            .as_ref()
            .map(|d| d.wb.cond_formats(self.active as u32))
            .unwrap_or_default()
    }

    /// 右パネルの条件付き書式（`valid` なら入力規則）の欄を開く。
    pub fn open_rules(&mut self, valid: bool) {
        // セルの欄を開いた: グラフの選択を外して右パネルにセルの欄を出す（AC-027）。
        self.chart_sel = None;
        if valid {
            self.valid.open = true;
        } else {
            self.cond.open = true;
        }
    }

    /// 条件付き書式の欄を閉じる（作りかけの欄も捨てる）。
    pub fn close_cond(&mut self) {
        self.cond = CondPanel::default();
    }

    /// 開いている規則の欄を変える（開いていなければ何もしない）。
    pub fn with_cf(&mut self, f: impl FnOnce(&mut CfForm)) {
        if let Some(form) = &mut self.cond.form {
            f(form);
        }
    }

    /// 規則の欄・候補の一覧が別のシートのもの（シートを切り替えた）なら閉じる（規則の番号はシートごと）。
    pub(crate) fn check_rule_forms(&mut self) {
        let active = self.active;
        if self.cond.form.as_ref().is_some_and(|f| f.sheet != active) {
            self.cond.form = None;
        }
        if self.valid.form.as_ref().is_some_and(|f| f.sheet != active) {
            self.valid.form = None;
        }
        if self.list_menu.as_ref().is_some_and(|m| m.sheet != active) {
            self.list_menu = None;
        }
    }

    /// 条件付き書式・入力規則の入力欄に出す文字。欄が閉じている・今の種類で使わないなら None。
    pub fn rule_text(&self, f: RuleField) -> Option<String> {
        if f.is_cond() {
            self.cond.form.as_ref()?.text(f)
        } else {
            self.valid.form.as_ref()?.text(f)
        }
    }

    /// 条件付き書式・入力規則の入力欄の文字を欄の状態に書く。書いたら true。
    pub fn set_rule_text(&mut self, f: RuleField, text: String) -> bool {
        if f.is_cond() {
            self.cond
                .form
                .as_mut()
                .is_some_and(|form| form.set_text(f, text))
        } else {
            self.valid
                .form
                .as_mut()
                .is_some_and(|form| form.set_text(f, text))
        }
    }

    /// 「追加」: 選択範囲に足す欄を開く。
    pub fn cf_new(&mut self) {
        if self.doc.is_some() {
            let sel = self.sel.rect(self.state.sel);
            self.cond.form = Some(CfForm::new(self.active, &sel));
        }
    }

    /// 「変更」: 一覧の規則（`index`）を変える欄を開く。
    pub fn cf_edit(&mut self, index: usize) {
        let rules = self.cond_rules();
        self.cond.form = rules
            .iter()
            .find(|i| i.index == index)
            .and_then(|i| CfForm::edit(self.active, i));
    }

    /// 欄の規則を当てる。当てたら欄を閉じる。読めない・断られたら通知に出して開いたまま。
    pub fn cf_save(&mut self) -> bool {
        self.leave_field();
        let Some(form) = &self.cond.form else {
            return false;
        };
        let edit = match form.to_edit() {
            Ok(e) => e,
            Err(msg) => {
                self.notice = Some(msg);
                return false;
            }
        };
        if !self.commit_edit() || !self.apply_structure(edit) {
            return false;
        }
        self.cond.form = None;
        true
    }

    /// 一覧の規則を消す。
    pub fn cf_delete(&mut self, index: usize) -> bool {
        self.cond.form = None;
        let sheet = self.active as u32;
        self.commit_edit() && self.apply_structure(Edit::DeleteCondFormat { sheet, index })
    }

    /// 一覧の規則の優先順位を1つ上げる（`up`）・下げる。
    pub fn cf_move(&mut self, index: usize, up: bool) -> bool {
        self.cond.form = None;
        let sheet = self.active as u32;
        self.commit_edit() && self.apply_structure(Edit::MoveCondFormat { sheet, index, up })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format_panel::Field;
    use crate::grid::CellSource;
    use crate::sheet_view::load;
    use std::path::Path;

    const VP: (f32, f32) = (800.0, 600.0);

    fn book() -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) = load(&dir.join("../../tests/fixtures/calc_basic.xlsx"))
            .unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        let mut b = Book::from_parts(sheets, &w, f, prints, Some(doc))
            .unwrap_or_else(|| panic!("開けるはず"));
        b.notice = None;
        b
    }

    fn select(b: &mut Book, a: (usize, usize), z: (usize, usize)) {
        b.sel.collapse();
        b.state.sel = a;
        if a != z {
            b.sel.extend_from(a);
            b.state.sel = z;
        }
    }

    fn put(b: &mut Book, at: (usize, usize), text: &str) {
        select(b, at, at);
        b.type_text(None, text);
        assert!(b.commit_edit());
    }

    fn rect(r0: usize, c0: usize, r1: usize, c1: usize) -> Rect {
        Rect { r0, c0, r1, c1 }
    }

    #[test]
    fn conditional_format_form_builds_rules() {
        let mut f = CfForm::new(2, &rect(0, 1, 4, 1));
        assert_eq!(f.ranges, vec![(1, 2, 5, 2)]);
        assert_eq!(f.kind(), CfKind::CellValue);
        assert_eq!(f.style(), Some(&DEFAULT_STYLE));
        // 2つ目の値は範囲の比べ方のときだけ
        assert_eq!(f.text(RuleField::CfValue2), None);
        assert!(!f.set_text(RuleField::CfValue2, "9".into()));
        assert!(!f.set_text(RuleField::CfRank, "9".into()));
        assert!(f.set_text(RuleField::CfValue1, "5".into()));
        f.set_op(CfOp::Between);
        assert_eq!(f.text(RuleField::CfValue2).as_deref(), Some(""));
        assert!(f.set_text(RuleField::CfValue2, "9".into()));
        f.set_fill(None);
        f.set_text_color(Some(0xFF0000));
        f.toggle_flag(CfFlag::Bold);
        assert!(f.flag(CfFlag::Bold));
        assert!(!f.flag(CfFlag::Italic));
        let style = CfStyle {
            text_color: Some(0xFF0000),
            bold: Some(true),
            ..CfStyle::default()
        };
        assert_eq!(
            f.to_edit(),
            Ok(Edit::AddCondFormat {
                sheet: 2,
                ranges: vec![(1, 2, 5, 2)],
                rule: CfRuleSpec::CellValue {
                    op: CfOp::Between,
                    value: "5".into(),
                    value2: Some("9".into()),
                    style,
                },
            })
        );
        // 範囲でない比べ方に戻すと2つ目の値は渡さない
        f.set_op(CfOp::Equal);
        assert!(matches!(
            f.rule(),
            Ok(CfRuleSpec::CellValue { value2: None, .. })
        ));
        f.toggle_flag(CfFlag::Bold);
        assert!(!f.flag(CfFlag::Bold));

        // 種類を変えても書式は引き継ぐ
        f.set_kind(CfKind::Formula);
        assert_eq!(f.text(RuleField::CfValue1), None);
        assert!(f.set_text(RuleField::CfFormula, "=A1>0".into()));
        assert!(matches!(
            f.rule(),
            Ok(CfRuleSpec::Formula { ref formula, style: s }) if formula == "=A1>0"
                && s.text_color == Some(0xFF0000)
        ));
        f.set_kind(CfKind::Formula); // 同じ種類なら消さない
        assert_eq!(f.text(RuleField::CfFormula).as_deref(), Some("=A1>0"));

        f.set_kind(CfKind::DataBar);
        assert_eq!(f.style(), None);
        f.set_fill(Some(1)); // 書式が無い種類では何もしない
        f.toggle_flag(CfFlag::Bold);
        assert!(!f.flag(CfFlag::Bold));
        f.set_color(0, 0x00B050);
        let bar = |show_value| {
            Ok(CfRuleSpec::DataBar {
                color: 0x00B050,
                show_value,
            })
        };
        assert_eq!(f.rule(), bar(true));
        f.toggle_show_value();
        assert_eq!(f.rule(), bar(false));

        f.set_kind(CfKind::ColorScale);
        f.set_color(1, 0x7030A0);
        f.set_color(5, 0x000000); // 無い色は何もしない
        assert_eq!(
            f.rule(),
            Ok(CfRuleSpec::ColorScale {
                colors: vec![0xFFFFFF, 0x7030A0]
            })
        );
        f.set_scale(true);
        assert_eq!(
            f.rule(),
            Ok(CfRuleSpec::ColorScale {
                colors: vec![0xFFFFFF, SCALE3[1], 0x7030A0]
            })
        );
        f.set_scale(false);
        assert_eq!(
            f.rule(),
            Ok(CfRuleSpec::ColorScale {
                colors: vec![0xFFFFFF, 0x7030A0]
            })
        );
    }

    #[test]
    fn conditional_format_rank_parses_and_bounds() {
        let mut f = CfForm::new(0, &rect(0, 0, 9, 0));
        f.set_kind(CfKind::TopBottom);
        f.set_top(Some(true), Some(true));
        assert_eq!(f.text(RuleField::CfRank).as_deref(), Some("10"));
        assert!(f.set_text(RuleField::CfRank, " 25 ".into()));
        assert_eq!(
            f.rule(),
            Ok(CfRuleSpec::TopBottom {
                bottom: true,
                rank: 25,
                percent: true,
                style: DEFAULT_STYLE,
            })
        );
        f.set_top(None, Some(false));
        assert!(matches!(
            f.rule(),
            Ok(CfRuleSpec::TopBottom {
                bottom: true,
                percent: false,
                ..
            })
        ));
        f.set_text(RuleField::CfRank, "abc".into());
        assert_eq!(f.rule(), Err(BAD_RANK.to_string()));
        f.set_text(RuleField::CfRank, "-1".into());
        assert_eq!(f.rule(), Err(BAD_RANK.to_string()));
        assert_eq!(rank_max(false), CF_RANK_MAX);
        assert_eq!(rank_max(true), 100);
    }

    #[test]
    fn conditional_format_move_buttons() {
        assert!(!can_move(3, 0, true));
        assert!(can_move(3, 1, true));
        assert!(can_move(3, 2, true));
        assert!(!can_move(3, 3, true));
        assert!(can_move(3, 0, false));
        assert!(can_move(3, 1, false));
        assert!(!can_move(3, 2, false));
        assert!(!can_move(1, 0, false));
        assert!(!can_move(1, 0, true));
    }

    #[test]
    fn conditional_format_panel_add_change_move_delete_undo() {
        let mut b = book();
        let c = b.src().used().1 + 2;
        put(&mut b, (0, c), "1");
        put(&mut b, (1, c), "-1");
        assert!(b.cond_rules().is_empty());
        b.open_rules(false);
        assert!(b.cond.open && !b.valid.open);
        select(&mut b, (0, c), (1, c));
        b.cf_new();
        b.with_cf(|f| {
            f.set_text(RuleField::CfValue1, "0".into());
        });
        assert!(b.cf_save());
        assert!(b.cond.form.is_none());
        let rules = b.cond_rules();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].kind, "セルの値");
        let label = rule_label(&rules[0]);
        assert!(
            label.starts_with("1. ") && label.ends_with("セルの値 ＞ 0"),
            "{label}"
        );
        assert_eq!(rule_colors(&rules[0]), [(DEFAULT_STYLE.fill, None)]);
        // 画面に反映: 1 は塗られ、-1 は塗られない
        assert_eq!(
            b.src().style(0, c).bg,
            Some(DEFAULT_STYLE.fill.unwrap_or(0))
        );
        assert_eq!(b.src().style(1, c).bg, None);

        // 元に戻すと消え、やり直すと戻る
        b.undo_redo(false, VP);
        assert!(b.cond_rules().is_empty());
        assert_eq!(b.src().style(0, c).bg, None);
        b.undo_redo(true, VP);
        assert_eq!(b.cond_rules().len(), 1);
        assert!(b.src().style(0, c).bg.is_some());

        // 変更: 範囲は規則のまま（選択は使わない）
        select(&mut b, (5, 5), (5, 5));
        let index = b.cond_rules()[0].index;
        b.cf_edit(index);
        let f = b.cond.form.clone().unwrap_or_else(|| panic!("開くはず"));
        assert_eq!(f.index, Some(index));
        assert_eq!(f.ranges, b.cond_rules()[0].ranges);
        b.with_cf(|f| f.set_op(CfOp::LessThan));
        assert!(b.cf_save());
        assert_eq!(b.src().style(0, c).bg, None);
        assert!(b.src().style(1, c).bg.is_some());

        // 2つ目を足すと一番先になる。下へ・上へ
        select(&mut b, (0, c), (0, c));
        b.cf_new();
        b.with_cf(|f| f.set_kind(CfKind::DataBar));
        assert!(b.cf_save());
        let rules = b.cond_rules();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].kind, "データバー");
        assert!(b.cf_move(rules[0].index, false));
        assert_eq!(b.cond_rules()[0].kind, "セルの値");
        assert!(b.cf_move(b.cond_rules()[1].index, true));
        assert_eq!(b.cond_rules()[0].kind, "データバー");

        // 削除
        assert!(b.cf_delete(b.cond_rules()[0].index));
        assert_eq!(b.cond_rules().len(), 1);
        b.close_cond();
        assert!(!b.cond.open);
    }

    #[test]
    fn conditional_format_rejections_keep_form_open() {
        let mut b = book();
        b.open_rules(false);
        b.cf_new();
        // 値が空: ppew-sml が断り、欄は開いたまま
        assert!(!b.cf_save());
        assert!(b.notice.is_some());
        assert!(b.cond.form.is_some());
        b.notice = None;
        b.with_cf(|f| {
            f.set_kind(CfKind::TopBottom);
            f.set_text(RuleField::CfRank, "x".into());
        });
        assert!(!b.cf_save());
        assert_eq!(b.notice.as_deref(), Some(BAD_RANK));
        // 上限ちょうどは通り、1つ超えは断られる
        b.with_cf(|f| {
            f.set_text(RuleField::CfRank, CF_RANK_MAX.to_string());
        });
        assert!(b.cf_save());
        b.cf_new();
        b.with_cf(|f| {
            f.set_kind(CfKind::TopBottom);
            f.set_text(RuleField::CfRank, (CF_RANK_MAX + 1).to_string());
        });
        assert!(!b.cf_save());
        b.with_cf(|f| {
            f.set_top(None, Some(true));
            f.set_text(RuleField::CfRank, "100".into());
        });
        assert!(b.cf_save());
        b.cf_new();
        b.with_cf(|f| {
            f.set_kind(CfKind::TopBottom);
            f.set_top(None, Some(true));
            f.set_text(RuleField::CfRank, "101".into());
        });
        assert!(!b.cf_save());
        // 無い番号は断る・変更の欄は開かない
        b.cond.form = None;
        assert!(!b.cf_delete(99));
        b.cf_edit(99);
        assert!(b.cond.form.is_none());
    }

    #[test]
    fn conditional_format_fields_write_into_form() {
        let mut b = book();
        let f = Field::Rule(RuleField::CfValue1);
        assert!(!b.field_enabled(f));
        b.cf_new();
        assert!(b.field_enabled(f));
        assert!(!b.field_enabled(Field::Rule(RuleField::CfRank)));
        b.open_field(f);
        b.type_text(None, "42");
        b.leave_field();
        assert_eq!(
            b.cond
                .form
                .as_ref()
                .and_then(|f| f.text(RuleField::CfValue1))
                .as_deref(),
            Some("42")
        );
    }

    #[test]
    fn conditional_format_none_rule_cannot_open_editor() {
        let info = CfRuleInfo {
            index: 0,
            sqref: "A1".into(),
            ranges: vec![(1, 1, 1, 1)],
            priority: 1,
            kind: "アイコン",
            rule: None,
        };
        assert_eq!(CfForm::edit(0, &info), None);
        assert_eq!(rule_label(&info), "1. A1  アイコン");
        assert_eq!(ranges_text(&[(1, 1, 5, 2), (3, 4, 3, 4)]), "A1:B5 D3");
        assert_eq!(ranges_text(&[]), "");
    }
}
