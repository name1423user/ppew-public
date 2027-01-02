//! 右パネルの入力規則の欄・リストのセルの▼・確定前の判定の決まり（PLAN sheets M3-T07、AC-019）。
//! GPUI に依存しない。欄の状態から `Validation` を作る計算・重なる範囲の誘導・▼と一覧の位置と
//! 当たり判定・`check_input` の結果から確定するかの判断をここに置き、main.rs は配線だけ。
//! 規則の検査・判定・元に戻すは ppew-sml。

use ppew_sml::{CellRange, Edit, ErrorStyle, Invalid, Validation, ValidationKind, ValidationOp};

use crate::format_panel::{RuleField, cell_range};
use crate::sheet_view::{Book, Piece};

/// 入力の種類と名前。
pub const KINDS: [(ValidationKind, &str); 8] = [
    (ValidationKind::Any, "すべての値"),
    (ValidationKind::List, "リスト"),
    (ValidationKind::Whole, "整数"),
    (ValidationKind::Decimal, "小数"),
    (ValidationKind::Date, "日付"),
    (ValidationKind::Time, "時刻"),
    (ValidationKind::TextLength, "文字列の長さ"),
    (ValidationKind::Custom, "ユーザー設定"),
];

/// 比べ方と名前。
pub const OPS: [(ValidationOp, &str); 8] = [
    (ValidationOp::Between, "範囲内"),
    (ValidationOp::NotBetween, "範囲外"),
    (ValidationOp::Equal, "＝"),
    (ValidationOp::NotEqual, "≠"),
    (ValidationOp::GreaterThan, "＞"),
    (ValidationOp::LessThan, "＜"),
    (ValidationOp::GreaterOrEqual, "≧"),
    (ValidationOp::LessOrEqual, "≦"),
];

/// エラーの種類と名前。
pub const STYLES: [(ErrorStyle, &str); 3] = [
    (ErrorStyle::Stop, "停止"),
    (ErrorStyle::Warning, "注意"),
    (ErrorStyle::Information, "情報"),
];

const OVERLAP: &str = "この範囲には入力規則があります。いまある規則を変えてください";

/// 比べ方を使う種類か（リスト・ユーザー設定・すべての値は使わない）。
pub fn uses_op(k: ValidationKind) -> bool {
    !matches!(
        k,
        ValidationKind::Any | ValidationKind::List | ValidationKind::Custom
    )
}

/// 2つ目の値を使う比べ方か。
pub fn two_values(op: ValidationOp) -> bool {
    matches!(op, ValidationOp::Between | ValidationOp::NotBetween)
}

fn label<T: PartialEq + Copy>(list: &[(T, &'static str)], v: T) -> &'static str {
    list.iter().find(|(k, _)| *k == v).map_or("", |(_, s)| s)
}

pub fn kind_label(k: ValidationKind) -> &'static str {
    label(&KINDS, k)
}

pub fn op_label(op: ValidationOp) -> &'static str {
    label(&OPS, op)
}

/// 値1の欄の見出し（種類で変わる）。
pub fn value1_label(k: ValidationKind, op: ValidationOp) -> &'static str {
    match k {
        ValidationKind::List => "元の値",
        ValidationKind::Custom => "数式",
        _ if two_values(op) => "最小値",
        _ => "値",
    }
}

/// 規則の説明（右パネルに出す）。
pub fn summary(v: &Validation) -> String {
    let k = kind_label(v.kind);
    match v.kind {
        ValidationKind::Any => k.to_string(),
        ValidationKind::List | ValidationKind::Custom => format!("{k}: {}", v.value1),
        _ if two_values(v.op) => format!("{k}: {} 〜 {}（{}）", v.value1, v.value2, op_label(v.op)),
        _ => format!("{k}: {} {}", op_label(v.op), v.value1),
    }
}

fn intersects(a: &CellRange, b: &CellRange) -> bool {
    a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3
}

/// `ranges` と重なる規則の番号（`validations` の並び。`skip` の規則は除く）。
pub fn overlapping(
    rules: &[Validation],
    ranges: &[CellRange],
    skip: Option<usize>,
) -> Option<usize> {
    rules.iter().enumerate().find_map(|(i, v)| {
        (Some(i) != skip
            && v.ranges
                .iter()
                .any(|a| ranges.iter().any(|b| intersects(a, b))))
        .then_some(i)
    })
}

/// 規則を作る・変える欄。
#[derive(Clone, Debug, PartialEq)]
pub struct DvForm {
    pub sheet: usize,
    /// 変える規則の番号（`validations` の並び）。None なら作る。
    pub index: Option<usize>,
    pub rule: Validation,
}

impl DvForm {
    /// 選択範囲に作る欄（リスト）。
    pub fn new(sheet: usize, ranges: Vec<CellRange>) -> Self {
        Self {
            sheet,
            index: None,
            rule: Validation::new(ranges, ValidationKind::List),
        }
    }

    /// 種類を変える（値の欄は空にする。種類ごとに意味が違うので持ち越さない）。
    pub fn set_kind(&mut self, k: ValidationKind) {
        if self.rule.kind != k {
            self.rule.kind = k;
            self.rule.value1.clear();
            self.rule.value2.clear();
        }
    }

    /// 入力欄に出す文字。今の種類・比べ方で使わない欄なら None。
    pub fn text(&self, f: RuleField) -> Option<String> {
        let v = &self.rule;
        Some(match f {
            RuleField::DvValue1 if v.kind != ValidationKind::Any => v.value1.clone(),
            RuleField::DvValue2 if uses_op(v.kind) && two_values(v.op) => v.value2.clone(),
            RuleField::DvPromptTitle => v.prompt_title.clone(),
            RuleField::DvPrompt => v.prompt.clone(),
            RuleField::DvErrorTitle => v.error_title.clone(),
            RuleField::DvError => v.error.clone(),
            _ => return None,
        })
    }

    /// 入力欄の文字を欄の状態に書く。書いたら true。
    pub fn set_text(&mut self, f: RuleField, text: String) -> bool {
        if self.text(f).is_none() {
            return false;
        }
        let v = &mut self.rule;
        *match f {
            RuleField::DvValue1 => &mut v.value1,
            RuleField::DvValue2 => &mut v.value2,
            RuleField::DvPromptTitle => &mut v.prompt_title,
            RuleField::DvPrompt => &mut v.prompt,
            RuleField::DvErrorTitle => &mut v.error_title,
            RuleField::DvError => &mut v.error,
            _ => return false,
        } = text;
        true
    }

    /// 当てる操作（作る・変える）。比べ方を使わない種類・1つの値の比べ方では値2を空にして渡す。
    pub fn to_edit(&self) -> Edit {
        let mut rule = self.rule.clone();
        if !(uses_op(rule.kind) && two_values(rule.op)) {
            rule.value2.clear();
        }
        let sheet = self.sheet as u32;
        match self.index {
            None => Edit::AddValidation { sheet, rule },
            Some(index) => Edit::UpdateValidation { sheet, index, rule },
        }
    }
}

/// リストのセルの▼の大きさ（px。セルの右隣の上に置く）。
pub const LIST_BTN: f32 = 16.0;
/// 候補の一覧の1行の高さ・幅の下限・一度に見える行の数（それより多ければ一覧の中でスクロール）。
pub const LIST_ROW_H: f32 = 22.0;
pub const LIST_MIN_W: f32 = 120.0;
pub const LIST_ROWS: usize = 8;
/// 一覧に描く候補の上限。
// shortcut: 範囲を指すリストが長くても先頭のこの数だけ描く（毎フレーム数千行を描かない）。要るなら一覧を仮想化する。
pub const LIST_SHOWN: usize = 500;
/// ▼の色（フィルターの▼と同じ）。
pub const LIST_BTN_COLOR: u32 = crate::sort_filter::BTN_COLOR;
const NO_ITEMS: &str = "このリストの候補は出せません（数式で決まるリスト）";

/// 開いている候補の一覧（リストのセルの▼で開く）。
#[derive(Clone, Debug, PartialEq)]
pub struct ListMenu {
    pub sheet: usize,
    /// 入力するセル（0 始まり）。
    pub at: (usize, usize),
    pub items: Vec<String>,
    /// キーボードで選んでいる行（↑↓ で動かし Enter で入れる）。
    pub sel: usize,
}

/// 候補の一覧の枠（表の左上から）: セルの下、入らなければ上。`cell` はセルの枠、`view` は表の大きさ。
pub fn menu_box(cell: &Piece, n: usize, view: (f32, f32)) -> Piece {
    let h = LIST_ROW_H * n.clamp(1, LIST_ROWS) as f32 + 2.0;
    let below = cell.y + cell.h;
    let y = if below + h > view.1 && cell.y - h >= 0.0 {
        cell.y - h
    } else {
        below
    };
    Piece {
        x: cell.x,
        y,
        w: (cell.w + LIST_BTN).max(LIST_MIN_W),
        h,
        color: 0,
    }
}

fn inside(p: &Piece, x: f32, y: f32) -> bool {
    (p.x..=p.x + p.w).contains(&x) && (p.y..=p.y + p.h).contains(&y)
}

/// 確定の前の判定（`check_input` の結果）から決めること。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// そのまま確定する。
    Commit,
    /// 確定して、文を知らせる（情報）。
    Tell(String),
    /// 確定せず、続けるか聞く（注意）。
    Ask(String),
    /// 確定せず、文を知らせて編集を続ける（停止）。
    Refuse(String),
}

/// 判定の結果 → 確定するか（貼り付け・オートフィルはここを通らない。Excel と同じく判定しない）。
pub fn verdict(inv: Option<&Invalid>) -> Verdict {
    let Some(inv) = inv else {
        return Verdict::Commit;
    };
    let text = format!("{}: {}", inv.title, inv.message);
    match inv.style {
        ErrorStyle::Stop => Verdict::Refuse(text),
        ErrorStyle::Warning => Verdict::Ask(format!("{text}　続けますか？")),
        ErrorStyle::Information => Verdict::Tell(text),
    }
}

/// 注意の規則で聞いている入力。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputAsk {
    pub sheet: usize,
    pub at: (usize, usize),
    pub text: String,
    /// 帯に出す文（題・文・「続けますか？」）。
    pub message: String,
}

/// 右パネルの入力規則の欄。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ValidPanel {
    pub open: bool,
    pub form: Option<DvForm>,
}

impl Book {
    /// 選んだセルの入力規則と番号。
    pub fn active_validation(&self) -> Option<(usize, Validation)> {
        let (r, c) = self.state.sel;
        let (i, v) = self.doc.as_ref()?.wb.validation_at(
            self.active as u32,
            i32::try_from(r + 1).ok()?,
            i32::try_from(c + 1).ok()?,
        )?;
        Some((i, v.clone()))
    }

    /// 選んだセルの枠（表の左上から。見えなければ None）。
    fn active_box(&self, view: (f32, f32)) -> Option<Piece> {
        let (r, c) = self.state.sel;
        self.range_box((r, c, r, c), LIST_BTN_COLOR, view)
            .filter(|p| p.w > 0.0 && p.h > 0.0)
    }

    /// 選んだセルがプルダウンを出すリストの規則か（編集中・閲覧モードは false）。
    fn has_list(&self) -> bool {
        if self.edit.is_some() || self.reader {
            return false;
        }
        let (r, c) = self.state.sel;
        let (Ok(row), Ok(col)) = (i32::try_from(r + 1), i32::try_from(c + 1)) else {
            return false;
        };
        self.doc
            .as_ref()
            .and_then(|d| d.wb.validation_at(self.active as u32, row, col))
            .is_some_and(|(_, v)| v.kind == ValidationKind::List && v.in_cell_dropdown)
    }

    /// 選んだセルがプルダウンを出すリストの規則なら、その右隣の▼（表の左上から）。
    /// 編集中・見えないなら None。
    pub fn list_button(&self, view: (f32, f32)) -> Option<Piece> {
        if !self.has_list() {
            return None;
        }
        let p = self.active_box(view)?;
        Some(Piece {
            x: p.x + p.w,
            y: p.y,
            w: LIST_BTN,
            h: LIST_BTN.min(p.h),
            color: LIST_BTN_COLOR,
        })
    }

    /// 表の左上からの座標が▼の上か。
    pub fn hit_list_button(&self, x: f32, y: f32, view: (f32, f32)) -> bool {
        self.list_button(view).is_some_and(|p| inside(&p, x, y))
    }

    /// ▼を押した: 候補の一覧を開く（開いていれば閉じる）。候補を出せなければ通知に出す。
    pub fn toggle_list(&mut self) {
        if self.list_menu.take().is_some() {
            return;
        }
        let (r, c) = self.state.sel;
        let (Ok(row), Ok(col)) = (i32::try_from(r + 1), i32::try_from(c + 1)) else {
            return;
        };
        let Some(doc) = &self.doc else {
            return;
        };
        match doc.wb.list_items(self.active as u32, row, col) {
            Some(items) => {
                self.list_menu = Some(ListMenu {
                    sheet: self.active,
                    at: (r, c),
                    items,
                    sel: 0,
                })
            }
            None => self.notice = Some(NO_ITEMS.into()),
        }
    }

    /// プルダウンのキー（Excel と同じ）: Alt+↓ で開く、開いている間は ↑↓ で選び Enter で入れ、Esc で閉じる。
    /// 扱ったら true（表へ渡さない）。
    pub fn list_key(&mut self, key: &str, alt: bool) -> bool {
        let Some(m) = self.list_menu.as_mut().filter(|m| m.sheet == self.active) else {
            if alt && key == "down" && self.has_list() {
                self.toggle_list();
                return true;
            }
            return false;
        };
        let last = m.items.len().min(LIST_SHOWN).saturating_sub(1);
        match key {
            "down" | "up" if alt => self.list_menu = None,
            "down" => m.sel = (m.sel + 1).min(last),
            "up" => m.sel = m.sel.saturating_sub(1),
            "enter" => {
                let i = m.sel;
                self.pick_list_item(i);
            }
            "escape" => self.list_menu = None,
            _ => return false,
        }
        true
    }

    /// 開いている一覧の枠（表の左上から）。セルが見えなければ None。
    pub fn list_menu_box(&self, view: (f32, f32)) -> Option<Piece> {
        let m = self.list_menu.as_ref().filter(|m| m.sheet == self.active)?;
        let (r, c) = m.at;
        let cell = self.range_box((r, c, r, c), 0, view)?;
        Some(menu_box(&cell, m.items.len(), view))
    }

    /// 表の左上からの座標が開いている一覧の上か（押しても表のセルを選ばない）。
    pub fn hit_list_menu(&self, x: f32, y: f32, view: (f32, f32)) -> bool {
        self.list_menu_box(view).is_some_and(|p| inside(&p, x, y))
    }

    /// 一覧の `i` 番目を選んだ: そのセルに入力する（元に戻せる）。一覧は閉じる。
    pub fn pick_list_item(&mut self, i: usize) -> bool {
        let Some(m) = self.list_menu.take() else {
            return false;
        };
        let (Some(text), Ok(row), Ok(col)) = (
            m.items.get(i),
            i32::try_from(m.at.0 + 1),
            i32::try_from(m.at.1 + 1),
        ) else {
            return false;
        };
        if self.in_pivot(m.sheet, &crate::ui_layout::Rect::cell(m.at)) {
            self.notice = Some(crate::pivot_ui::INTO_PIVOT.into());
            return false;
        }
        self.apply_structure(Edit::SetInput {
            sheet: m.sheet as u32,
            row,
            col,
            text: text.clone(),
        })
    }

    /// 注意の問いに答える。「はい」なら聞いた入力のまま確定する（その後に打ち直していればもう一度判定）。
    /// 「いいえ」なら編集を続ける。確定したら true。
    pub fn answer_ask(&mut self, yes: bool) -> bool {
        let Some(a) = self.ask.take() else {
            return false;
        };
        if !yes {
            return false;
        }
        let same = self
            .edit
            .as_ref()
            .is_some_and(|e| e.sheet == a.sheet && e.at == a.at && e.input.committed() == a.text);
        self.commit_checked(!same)
    }

    /// 問いが出ている間のキー: Y・Enter は「はい」、N は「いいえ」（編集を続ける）、Esc は入力を取り消す。
    /// 問いが出ていれば、ほかのキーも表へ渡さない（true）。⌘ 付きは扱わない（⌘S などは先に拾う）。
    pub fn ask_key(&mut self, key: &str, secondary: bool) -> bool {
        if self.ask.is_none() || secondary {
            return false;
        }
        match key.to_ascii_lowercase().as_str() {
            "y" | "enter" => {
                self.answer_ask(true);
            }
            "n" => {
                self.answer_ask(false);
            }
            "escape" => self.cancel_edit(),
            _ => {}
        }
        true
    }

    /// 入力規則の欄を閉じる（作りかけの欄も捨てる）。
    pub fn close_valid(&mut self) {
        self.valid = ValidPanel::default();
    }

    /// 開いている規則の欄を変える（開いていなければ何もしない）。
    pub fn with_dv(&mut self, f: impl FnOnce(&mut DvForm)) {
        if let Some(form) = &mut self.valid.form {
            f(form);
        }
    }

    /// 「作る」: 選択範囲に作る欄を開く。
    pub fn dv_new(&mut self) {
        if self.doc.is_some() {
            let sel = self.sel.rect(self.state.sel);
            self.valid.form = Some(DvForm::new(self.active, vec![cell_range(&sel)]));
        }
    }

    /// 規則 `index` を変える欄を開く。
    fn dv_open_edit(&mut self, index: usize) {
        let rule = self
            .doc
            .as_ref()
            .and_then(|d| d.wb.validations(self.active as u32).get(index).cloned());
        self.valid.form = rule.map(|rule| DvForm {
            sheet: self.active,
            index: Some(index),
            rule,
        });
    }

    /// 「変更」: 選んだセルの規則を変える欄を開く。
    pub fn dv_edit(&mut self) {
        if let Some((i, _)) = self.active_validation() {
            self.dv_open_edit(i);
        }
    }

    /// 欄の規則を当てる。当てたら欄を閉じる。断られたら通知に出して開いたまま。
    /// 作るときにほかの規則と重なっていれば、その規則を変える欄に切り替えて知らせる。
    pub fn dv_save(&mut self) -> bool {
        self.leave_field();
        let Some(form) = &self.valid.form else {
            return false;
        };
        let (sheet, index, ranges) = (form.sheet, form.index, form.rule.ranges.clone());
        let edit = form.to_edit();
        if !self.commit_edit() {
            return false;
        }
        if self.apply_structure(edit) {
            self.valid.form = None;
            return true;
        }
        if index.is_none()
            && let Some(i) = self
                .doc
                .as_ref()
                .and_then(|d| overlapping(d.wb.validations(sheet as u32), &ranges, None))
        {
            self.dv_open_edit(i);
            self.notice = Some(OVERLAP.into());
        }
        false
    }

    /// 選んだセルの規則を消す。
    pub fn dv_delete(&mut self) -> bool {
        let Some((index, _)) = self.active_validation() else {
            return false;
        };
        self.valid.form = None;
        let sheet = self.active as u32;
        self.commit_edit() && self.apply_structure(Edit::DeleteValidation { sheet, index })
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

    pub(super) fn book() -> Book {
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

    pub(super) fn select(b: &mut Book, a: (usize, usize), z: (usize, usize)) {
        b.sel.collapse();
        b.state.sel = a;
        if a != z {
            b.sel.extend_from(a);
            b.state.sel = z;
        }
    }

    #[test]
    fn validation_form_fields_follow_kind_and_op() {
        let mut f = DvForm::new(1, vec![(1, 1, 3, 1)]);
        assert_eq!(f.rule.kind, ValidationKind::List);
        assert_eq!(f.text(RuleField::DvValue1).as_deref(), Some(""));
        assert_eq!(f.text(RuleField::DvValue2), None); // リストは値2を使わない
        assert!(!f.set_text(RuleField::DvValue2, "x".into()));
        assert!(!f.set_text(RuleField::CfValue1, "x".into()));
        assert!(f.set_text(RuleField::DvValue1, "a,b".into()));
        f.set_kind(ValidationKind::List); // 同じなら消さない
        assert_eq!(f.rule.value1, "a,b");
        f.set_kind(ValidationKind::Whole);
        assert_eq!(f.rule.value1, "");
        assert_eq!(f.text(RuleField::DvValue2).as_deref(), Some("")); // 既定は範囲内
        f.set_text(RuleField::DvValue1, "1".into());
        f.set_text(RuleField::DvValue2, "9".into());
        for (fld, t) in [
            (RuleField::DvPromptTitle, "pt"),
            (RuleField::DvPrompt, "p"),
            (RuleField::DvErrorTitle, "et"),
            (RuleField::DvError, "e"),
        ] {
            assert!(f.set_text(fld, t.into()));
            assert_eq!(f.text(fld).as_deref(), Some(t));
        }
        let Edit::AddValidation { sheet: 1, rule } = f.to_edit() else {
            panic!("作る操作のはず");
        };
        assert_eq!((rule.value1.as_str(), rule.value2.as_str()), ("1", "9"));
        assert_eq!(
            (rule.prompt_title.as_str(), rule.error.as_str()),
            ("pt", "e")
        );
        // 1つの値の比べ方では値2を渡さない
        f.rule.op = ValidationOp::GreaterThan;
        assert_eq!(f.text(RuleField::DvValue2), None);
        let Edit::AddValidation { rule, .. } = f.to_edit() else {
            panic!("作る操作のはず");
        };
        assert_eq!(rule.value2, "");
        f.index = Some(3);
        assert!(matches!(
            f.to_edit(),
            Edit::UpdateValidation { index: 3, .. }
        ));
        f.set_kind(ValidationKind::Any);
        assert_eq!(f.text(RuleField::DvValue1), None);
    }

    #[test]
    fn validation_labels_and_summary() {
        assert!(uses_op(ValidationKind::Whole));
        assert!(uses_op(ValidationKind::TextLength));
        assert!(!uses_op(ValidationKind::List));
        assert!(!uses_op(ValidationKind::Custom));
        assert!(!uses_op(ValidationKind::Any));
        assert!(two_values(ValidationOp::NotBetween));
        assert!(!two_values(ValidationOp::Equal));
        assert_eq!(kind_label(ValidationKind::Date), "日付");
        assert_eq!(
            value1_label(ValidationKind::List, ValidationOp::Between),
            "元の値"
        );
        assert_eq!(
            value1_label(ValidationKind::Custom, ValidationOp::Between),
            "数式"
        );
        assert_eq!(
            value1_label(ValidationKind::Whole, ValidationOp::Between),
            "最小値"
        );
        assert_eq!(
            value1_label(ValidationKind::Whole, ValidationOp::Equal),
            "値"
        );
        let mut v = Validation::new(vec![(1, 1, 1, 1)], ValidationKind::List);
        v.value1 = "a,b".into();
        assert_eq!(summary(&v), "リスト: a,b");
        v.kind = ValidationKind::Whole;
        v.value1 = "1".into();
        v.value2 = "9".into();
        assert_eq!(summary(&v), "整数: 1 〜 9（範囲内）");
        v.op = ValidationOp::GreaterThan;
        assert_eq!(summary(&v), "整数: ＞ 1");
        v.kind = ValidationKind::Any;
        assert_eq!(summary(&v), "すべての値");
    }

    #[test]
    fn validation_overlap_finds_rule() {
        let a = Validation::new(vec![(1, 1, 3, 1)], ValidationKind::List);
        let b = Validation::new(vec![(5, 5, 5, 5), (1, 3, 1, 3)], ValidationKind::Any);
        let rules = [a, b];
        assert_eq!(overlapping(&rules, &[(3, 1, 4, 2)], None), Some(0));
        assert_eq!(overlapping(&rules, &[(4, 1, 4, 2)], None), None);
        assert_eq!(overlapping(&rules, &[(1, 2, 1, 2)], None), None);
        assert_eq!(overlapping(&rules, &[(1, 2, 1, 3)], None), Some(1));
        assert_eq!(overlapping(&rules, &[(1, 1, 1, 3)], Some(0)), Some(1));
        assert_eq!(overlapping(&rules, &[(5, 5, 5, 5)], Some(1)), None);
    }

    #[test]
    fn validation_panel_create_change_delete_undo() {
        let mut b = book();
        let c = b.src().used().1 + 2;
        select(&mut b, (0, c), (2, c));
        assert_eq!(b.active_validation(), None);
        b.open_rules(true);
        assert!(b.valid.open);
        b.dv_new();
        b.with_dv(|f| {
            f.set_text(RuleField::DvValue1, "りんご,みかん".into());
        });
        assert!(b.dv_save());
        assert!(b.valid.form.is_none());
        select(&mut b, (1, c), (1, c));
        let (i, v) = b
            .active_validation()
            .unwrap_or_else(|| panic!("規則があるはず"));
        assert_eq!(v.value1, "りんご,みかん");

        // 重なる範囲に作ると、いまある規則の変更に切り替わる
        select(&mut b, (2, c), (3, c));
        b.dv_new();
        b.with_dv(|f| f.set_kind(ValidationKind::Whole));
        b.with_dv(|f| {
            f.set_text(RuleField::DvValue1, "1".into());
            f.set_text(RuleField::DvValue2, "2".into());
        });
        assert!(!b.dv_save());
        assert_eq!(b.notice.as_deref(), Some(OVERLAP));
        assert_eq!(b.valid.form.as_ref().and_then(|f| f.index), Some(i));
        assert_eq!(
            b.valid.form.as_ref().map(|f| f.rule.value1.as_str()),
            Some("りんご,みかん")
        );
        // 変更
        b.with_dv(|f| f.rule.error_style = ErrorStyle::Warning);
        assert!(b.dv_save());
        select(&mut b, (0, c), (0, c));
        assert_eq!(
            b.active_validation().map(|v| v.1.error_style),
            Some(ErrorStyle::Warning)
        );
        b.dv_edit();
        assert_eq!(b.valid.form.as_ref().and_then(|f| f.index), Some(i));
        // 元に戻すと前の規則
        b.undo_redo(false, VP);
        assert_eq!(
            b.active_validation().map(|v| v.1.error_style),
            Some(ErrorStyle::Stop)
        );
        assert!(b.valid.form.is_none()); // 古い番号の欄は閉じる
        // 削除
        assert!(b.dv_delete());
        assert_eq!(b.active_validation(), None);
        assert!(!b.dv_delete());
        b.dv_edit();
        assert!(b.valid.form.is_none());
        b.close_valid();
        assert!(!b.valid.open);
    }

    #[test]
    fn validation_rejected_value_keeps_form() {
        let mut b = book();
        b.dv_new();
        // 値が空: 断られて開いたまま（重なりではないので切り替えない）
        assert!(!b.dv_save());
        assert!(b.notice.is_some());
        assert_eq!(b.valid.form.as_ref().and_then(|f| f.index), None);
    }

    #[test]
    fn validation_fields_write_into_form() {
        let mut b = book();
        let f = Field::Rule(RuleField::DvPrompt);
        assert!(!b.field_enabled(f));
        b.dv_new();
        assert!(b.field_enabled(f));
        assert!(!b.field_enabled(Field::Rule(RuleField::DvValue2)));
        b.open_field(f);
        b.type_text(None, "選んでください");
        b.leave_field();
        assert_eq!(
            b.valid.form.as_ref().map(|f| f.rule.prompt.as_str()),
            Some("選んでください")
        );
    }

    #[test]
    fn validation_input_message_shows_on_selected_cell() {
        use crate::sheet_view::Popup;
        let mut b = book();
        let c = b.src().used().1 + 2;
        select(&mut b, (0, c), (0, c));
        b.dv_new();
        b.with_dv(|f| {
            f.set_text(RuleField::DvValue1, "a,b".into());
            f.set_text(RuleField::DvPromptTitle, "題".into());
            f.set_text(RuleField::DvPrompt, "本文".into());
        });
        assert!(b.dv_save());
        let want = Some(Popup::Message("題".into(), "本文".into()));
        assert_eq!(b.popup(), want);
        b.begin_edit(None);
        assert_eq!(b.popup(), want);
        b.cancel_edit();
        select(&mut b, (1, c), (1, c));
        assert_eq!(b.popup(), None);
    }

    /// 使用範囲の右の列に、範囲 (0..=2, c) のリストの規則を作る。
    fn list_book(items: &str) -> (Book, usize) {
        let mut b = book();
        let c = b.src().used().1 + 2;
        select(&mut b, (0, c), (2, c));
        b.dv_new();
        b.with_dv(|f| {
            f.set_text(RuleField::DvValue1, items.into());
        });
        assert!(b.dv_save());
        select(&mut b, (0, c), (0, c));
        (b, c)
    }

    #[test]
    fn validation_list_keys() {
        let (mut b, c) = list_book("赤,青,黄");
        // 規則の無いセル・Alt なしの↓は表のキー
        select(&mut b, (3, c), (3, c));
        assert!(!b.list_key("down", true));
        select(&mut b, (1, c), (1, c));
        assert!(!b.list_key("down", false));
        assert!(!b.list_key("enter", false));
        // Alt+↓ で開く。↑↓ は端で止まる。Esc・Alt+↓ で閉じる
        assert!(b.list_key("down", true));
        assert_eq!(b.list_menu.as_ref().map(|m| m.sel), Some(0));
        assert!(b.list_key("up", false));
        assert_eq!(b.list_menu.as_ref().map(|m| m.sel), Some(0));
        for _ in 0..5 {
            assert!(b.list_key("down", false));
        }
        assert_eq!(b.list_menu.as_ref().map(|m| m.sel), Some(2));
        assert!(b.list_key("up", false));
        assert!(!b.list_key("a", false));
        assert!(b.list_key("escape", false));
        assert_eq!(b.list_menu, None);
        assert!(b.list_key("down", true));
        assert!(b.list_key("down", true));
        assert_eq!(b.list_menu, None);
        // Enter で選んだ行を入れる
        assert!(b.list_key("down", true));
        assert!(b.list_key("down", false));
        assert!(b.list_key("enter", false));
        assert_eq!(b.list_menu, None);
        assert_eq!(b.src().value(1, c), "青");
        // 編集中は開かない
        b.begin_edit(None);
        assert!(!b.list_key("down", true));
        assert_eq!(b.list_menu, None);
    }

    #[test]
    fn validation_list_button_opens_menu_and_inputs() {
        let (mut b, c) = list_book("赤,青,黄");
        let p = b.list_button(VP).unwrap_or_else(|| panic!("▼が出るはず"));
        let cell = b
            .range_box((0, c, 0, c), 0, VP)
            .unwrap_or_else(|| panic!("見えるはず"));
        assert_eq!((p.x, p.y, p.w), (cell.x + cell.w, cell.y, LIST_BTN));
        assert_eq!(p.h, LIST_BTN.min(cell.h));
        let (mx, my) = (p.x + p.w / 2.0, p.y + p.h / 2.0);
        assert!(b.hit_list_button(mx, my, VP));
        assert!(b.hit_list_button(p.x, p.y, VP));
        assert!(b.hit_list_button(p.x + p.w, p.y + p.h, VP));
        assert!(!b.hit_list_button(p.x - 1.0, my, VP));
        assert!(!b.hit_list_button(p.x + p.w + 1.0, my, VP));
        assert!(!b.hit_list_button(mx, p.y + p.h + 1.0, VP));
        // ▼の真ん中はつまみではない（つまみは角だけ）
        assert!(!b.begin_fill(mx, my, VP));
        // 規則の無いセル・編集中には出ない
        select(&mut b, (3, c), (3, c));
        assert_eq!(b.list_button(VP), None);
        select(&mut b, (1, c), (1, c));
        b.begin_edit(None);
        assert_eq!(b.list_button(VP), None);
        b.cancel_edit();
        assert!(b.list_button(VP).is_some());

        // 開く・閉じる
        assert_eq!(b.list_menu_box(VP), None);
        b.toggle_list();
        let m = b.list_menu.clone().unwrap_or_else(|| panic!("開くはず"));
        assert_eq!(m.items, vec!["赤", "青", "黄"]);
        assert_eq!(m.at, (1, c));
        let mb = b
            .list_menu_box(VP)
            .unwrap_or_else(|| panic!("枠があるはず"));
        assert!(b.hit_list_menu(mb.x + 1.0, mb.y + 1.0, VP));
        assert!(!b.hit_list_menu(mb.x + 1.0, mb.y + mb.h + 1.0, VP));
        b.toggle_list();
        assert_eq!(b.list_menu, None);
        assert!(!b.hit_list_menu(mb.x + 1.0, mb.y + 1.0, VP));

        // 選ぶと入力され、元に戻せる
        b.toggle_list();
        assert!(b.pick_list_item(1));
        assert_eq!(b.list_menu, None);
        assert_eq!(b.src().value(1, c), "青");
        b.undo_redo(false, VP);
        assert_eq!(b.src().value(1, c), "");
        assert!(!b.pick_list_item(0)); // 開いていない
        b.toggle_list();
        assert!(!b.pick_list_item(9)); // 無い項目
        // キーを押す・別のシートに移ると閉じる
        b.toggle_list();
        b.key(crate::sheet_view::CellKey::Cancel, VP);
        assert_eq!(b.list_menu, None);
        b.toggle_list();
        b.active = 1;
        b.refresh_active();
        assert_eq!(b.list_menu, None);
    }

    #[test]
    fn validation_list_dropdown_can_be_off_and_items_from_range() {
        let (mut b, c) = list_book("a,b");
        b.dv_edit();
        b.with_dv(|f| f.rule.in_cell_dropdown = false);
        assert!(b.dv_save());
        assert_eq!(b.list_button(VP), None);
        // 範囲を指すリスト（空のセルは飛ばす）
        let mut b = book();
        let c2 = b.src().used().1 + 3;
        for (r, t) in [(0, "x"), (2, "z")] {
            select(&mut b, (r, c2), (r, c2));
            b.type_text(None, t);
            assert!(b.commit_edit());
        }
        let col = crate::grid::col_name(c2);
        select(&mut b, (5, c2), (5, c2));
        b.dv_new();
        b.with_dv(|f| {
            f.set_text(RuleField::DvValue1, format!("=${col}$1:${col}$3"));
        });
        assert!(b.dv_save());
        b.toggle_list();
        assert_eq!(
            b.list_menu.as_ref().map(|m| m.items.clone()),
            Some(vec!["x".to_string(), "z".to_string()])
        );
        let _ = c;
        // 候補を出せない形は通知
        select(&mut b, (6, c2), (6, c2));
        b.dv_new();
        b.with_dv(|f| {
            f.set_text(RuleField::DvValue1, "=OFFSET(A1,0,0,3,1)".into());
        });
        assert!(b.dv_save());
        b.list_menu = None;
        b.toggle_list();
        assert_eq!(b.list_menu, None);
        assert_eq!(b.notice.as_deref(), Some(NO_ITEMS));
    }

    #[test]
    fn validation_list_menu_goes_above_when_no_room() {
        let cell = Piece {
            x: 50.0,
            y: 100.0,
            w: 60.0,
            h: 20.0,
            color: 0,
        };
        let m = menu_box(&cell, 3, (800.0, 600.0));
        assert_eq!((m.x, m.y, m.w), (50.0, 120.0, LIST_MIN_W));
        assert_eq!(m.h, LIST_ROW_H * 3.0 + 2.0);
        // 行の数は 1〜LIST_ROWS に収める
        assert_eq!(menu_box(&cell, 0, (800.0, 600.0)).h, LIST_ROW_H + 2.0);
        let full = LIST_ROW_H * LIST_ROWS as f32 + 2.0;
        assert_eq!(menu_box(&cell, 100, (800.0, 600.0)).h, full);
        // 幅の広いセルはセル + ▼の幅
        let wide = Piece { w: 200.0, ..cell };
        assert_eq!(menu_box(&wide, 1, (800.0, 600.0)).w, 200.0 + LIST_BTN);
        // 下に入らなければ上（上にも入らなければ下のまま）
        let low = Piece { y: 560.0, ..cell };
        let up = menu_box(&low, 3, (800.0, 600.0));
        assert_eq!(up.y, 560.0 - up.h);
        let tight = menu_box(&cell, 100, (800.0, 150.0));
        assert_eq!(tight.y, 120.0);
        // ちょうど入るなら下
        let exact = Piece {
            y: 600.0 - 20.0 - (LIST_ROW_H + 2.0),
            ..cell
        };
        assert_eq!(menu_box(&exact, 1, (800.0, 600.0)).y, exact.y + 20.0);
    }

    #[test]
    fn validation_verdict_by_style() {
        let inv = |style| Invalid {
            style,
            title: "題".into(),
            message: "文".into(),
        };
        assert_eq!(verdict(None), Verdict::Commit);
        assert_eq!(
            verdict(Some(&inv(ErrorStyle::Stop))),
            Verdict::Refuse("題: 文".into())
        );
        assert_eq!(
            verdict(Some(&inv(ErrorStyle::Warning))),
            Verdict::Ask("題: 文　続けますか？".into())
        );
        assert_eq!(
            verdict(Some(&inv(ErrorStyle::Information))),
            Verdict::Tell("題: 文".into())
        );
    }

    /// リストの規則（a,b）のエラーの種類を `style` にし、(1, c) に `text` を打って確定する。
    fn type_into_list(style: ErrorStyle, text: &str) -> (Book, usize, bool) {
        let (mut b, c) = list_book("a,b");
        b.dv_edit();
        b.with_dv(|f| {
            f.rule.error_style = style;
            f.set_text(RuleField::DvErrorTitle, "合わない".into());
        });
        assert!(b.dv_save());
        select(&mut b, (1, c), (1, c));
        b.type_text(None, text);
        let ok = b.commit_edit();
        (b, c, ok)
    }

    #[test]
    fn validation_check_input_stop_refuses() {
        let (mut b, c, ok) = type_into_list(ErrorStyle::Stop, "z");
        assert!(!ok);
        assert!(b.edit.is_some()); // 打った文字を失わない
        assert!(
            b.notice
                .as_deref()
                .is_some_and(|n| n.starts_with("合わない: "))
        );
        assert_eq!(b.src().value(1, c), "");
        assert_eq!(b.ask, None);
        // 合う入力・空（消す）は確定する
        b.cancel_edit();
        b.type_text(None, "A");
        assert!(b.commit_edit());
        assert_eq!(b.src().value(1, c), "A");
        select(&mut b, (1, c), (1, c));
        b.begin_edit(Some(""));
        assert!(b.commit_edit());
        assert_eq!(b.src().value(1, c), "");
        // 貼り付けは判定しない（Excel と同じ）
        select(&mut b, (1, c), (1, c));
        assert!(b.paste(Some("zz".into()), ppew_sml::PasteKind::All));
        assert_eq!(b.src().value(1, c), "zz");
    }

    #[test]
    fn reader_mode_waits_for_warning_rule_answer() {
        let (mut b, c, _) = type_into_list(ErrorStyle::Warning, "z");
        // 問いが出ている: 切り替えない（閲覧モードで「はい」を押して書き換えない）。
        assert!(!b.toggle_reader());
        assert!(!b.reader);
        // いいえ（編集は続く）→ 切り替えようとすると確定の前の判定でまた聞く。
        assert!(!b.answer_ask(false));
        assert!(b.edit.is_some());
        assert!(!b.toggle_reader());
        assert!(!b.reader && b.ask.is_some());
        assert_eq!(b.src().value(1, c), "");
    }

    #[test]
    fn validation_check_input_warning_asks() {
        let (mut b, c, ok) = type_into_list(ErrorStyle::Warning, "z");
        assert!(!ok);
        let a = b.ask.clone().unwrap_or_else(|| panic!("聞くはず"));
        assert_eq!((a.at, a.text.as_str()), ((1, c), "z"));
        assert!(a.message.ends_with("続けますか？"));
        // いいえ: 編集を続ける
        assert!(!b.answer_ask(false));
        assert_eq!(b.ask, None);
        assert!(b.edit.is_some());
        assert_eq!(b.src().value(1, c), "");
        // はい: そのまま確定（元に戻せる）
        assert!(!b.commit_edit());
        assert!(b.answer_ask(true));
        assert_eq!(b.ask, None);
        assert!(b.edit.is_none());
        assert_eq!(b.src().value(1, c), "z");
        b.undo_redo(false, VP);
        assert_eq!(b.src().value(1, c), "");
        // 問いの間は打っても文字を変えない（Y・N は答えのキー）
        select(&mut b, (1, c), (1, c));
        b.type_text(None, "y");
        assert!(!b.commit_edit());
        b.type_text(None, "y");
        b.mark_text(None, "ゆ");
        assert_eq!(b.edit.as_ref().map(|e| e.input.text()), Some("y"));
        // 「いいえ」の後に打ち直せば、もう一度判定する
        assert!(!b.answer_ask(false));
        b.type_text(None, "y");
        assert!(!b.commit_edit());
        assert!(b.ask.as_ref().is_some_and(|a| a.text == "yy"));
        // 取り消すと問いも消える
        b.cancel_edit();
        assert_eq!(b.ask, None);
        assert!(!b.answer_ask(true));
    }

    #[test]
    fn validation_ask_keys() {
        // N: 編集を続ける。ほかのキーも表へ渡さない。⌘ 付きは扱わない。
        let (mut b, c, _) = type_into_list(ErrorStyle::Warning, "z");
        assert!(!b.ask_key("y", true));
        assert!(b.ask_key("a", false));
        assert!(b.ask.is_some());
        assert!(b.ask_key("n", false));
        assert_eq!(b.ask, None);
        assert!(b.edit.is_some());
        assert!(!b.ask_key("n", false)); // 問いが無ければ表のキー
        // Y（大文字も）: 確定する
        assert!(!b.commit_edit());
        assert!(b.ask_key("Y", false));
        assert!(b.ask.is_none() && b.edit.is_none());
        assert_eq!(b.src().value(1, c), "z");
        // Enter: 確定する
        let (mut b, c, _) = type_into_list(ErrorStyle::Warning, "z");
        assert!(b.ask_key("enter", false));
        assert_eq!(b.src().value(1, c), "z");
        // Esc: 入力を取り消す
        let (mut b, c, _) = type_into_list(ErrorStyle::Warning, "z");
        assert!(b.ask_key("escape", false));
        assert!(b.ask.is_none() && b.edit.is_none());
        assert_eq!(b.src().value(1, c), "");
    }

    #[test]
    fn validation_check_input_information_tells_and_commits() {
        let (b, c, ok) = type_into_list(ErrorStyle::Information, "z");
        assert!(ok);
        assert_eq!(b.src().value(1, c), "z");
        assert!(
            b.notice
                .as_deref()
                .is_some_and(|n| n.starts_with("合わない: "))
        );
        assert_eq!(b.ask, None);
    }
}
