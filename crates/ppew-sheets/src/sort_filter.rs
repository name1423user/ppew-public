//! 並べ替えとオートフィルターの画面の決まり（PLAN sheets M3-T06、AC-015）。GPUI に依存しない。
//! 周りの表の範囲の推定・見出しの判定・▼の位置と当たり判定・右パネルの欄の状態から条件を作る計算を
//! ここに置き、main.rs はボタンとマウスを渡すだけ。並べ替え・フィルターそのものは ppew-sml。

use ppew_sml::{Edit, FilterCond, NumberFilter, SORT_MAX_KEYS, SortKey, TextFilter, Value};

use crate::format_panel::Field;
use crate::grid::{HDR_H, HDR_W};
use crate::sheet_view::{Book, Piece};
use crate::ui_layout::Rect;

/// 見出しのセルの▼の大きさ（px。セルの右端に置く）。
pub const FILTER_BTN: f32 = 16.0;
/// 右パネルに並べる値の数の上限。
// shortcut: 値の一覧は先頭のこの数だけ描く（毎フレーム数千行を描かない）。後ろの値は選んだ状態のまま
// 条件に入る（見えない値の行を勝手に隠さない）。全部を扱うなら一覧に検索欄とスクロールの仮想化を足す。
pub const FILTER_LIST_SHOWN: usize = 300;

const NO_TABLE: &str = "並べ替え・フィルターする表がありません。表の中のセルを選んでください";
const NO_VALUE: &str = "表示する値を1つ以上選んでください";
const BAD_NUMBER: &str = "数値の条件は数値で入れてください";
const NO_TEXT: &str = "文字の条件に文字を入れてください";
const NO_KEY: &str = "並べ替えのキーを1つ以上足してください";
const SPLITS_ROWS: &str = "隣の列にもデータがあるので、行の対応がずれないよう並べ替えませんでした。表全体を選ぶか、表の中のセルを1つだけ選んでから並べ替えてください";

fn is_blank(v: &Value) -> bool {
    match v {
        Value::Empty => true,
        Value::Text(t) => t.is_empty(),
        _ => false,
    }
}

/// 周りの連続した表（Excel の「アクティブセル領域」）: `at` から、上下左右と斜めに隣り合う空でない
/// セルを増えなくなるまで広げる。`used`（行数, 列数）の外は空とみなす。周りに何も無い空のセルは None。
pub fn table_around(
    at: (usize, usize),
    used: (usize, usize),
    val: impl Fn(usize, usize) -> Value,
) -> Option<Rect> {
    let filled = |r: usize, c: usize| r < used.0 && c < used.1 && !is_blank(&val(r, c));
    let mut t = Rect {
        r0: at.0,
        c0: at.1,
        r1: at.0,
        c1: at.1,
    };
    loop {
        let before = t;
        // 1辺ずつ、その辺が止まるまで広げる（5000 行の表でも辺の長さ × 行数で済む）。
        while t.r0 > 0 && (t.c0.saturating_sub(1)..=t.c1 + 1).any(|c| filled(t.r0 - 1, c)) {
            t.r0 -= 1;
        }
        while (t.c0.saturating_sub(1)..=t.c1 + 1).any(|c| filled(t.r1 + 1, c)) {
            t.r1 += 1;
        }
        while t.c0 > 0 && (t.r0.saturating_sub(1)..=t.r1 + 1).any(|r| filled(r, t.c0 - 1)) {
            t.c0 -= 1;
        }
        while (t.r0.saturating_sub(1)..=t.r1 + 1).any(|r| filled(r, t.c1 + 1)) {
            t.c1 += 1;
        }
        if t == before {
            break;
        }
    }
    (!t.is_single() || filled(at.0, at.1)).then_some(t)
}

/// 並べ替え・フィルターの範囲: 1セルなら周りの表、範囲なら使用範囲に収めた範囲（列全体の選択で
/// 百万行を渡さない）。使用範囲の外だけなら None。
pub fn target(
    sel: Rect,
    at: (usize, usize),
    used: (usize, usize),
    val: impl Fn(usize, usize) -> Value,
) -> Option<Rect> {
    if sel.is_single() {
        return table_around(at, used, val);
    }
    if sel.r0 >= used.0 || sel.c0 >= used.1 {
        return None;
    }
    Some(Rect {
        r1: sel.r1.min(used.0 - 1),
        c1: sel.c1.min(used.1 - 1),
        ..sel
    })
}

/// 見出し行があるとみなすか: 2行以上で、1行目の空でないセルが全部文字（1つ以上）で、その下のどこかに
/// 文字でも空でもない（数値・真偽値）セルがある。2行目だけは見ない（CSV の「1,200」のような文字の数が
/// 先頭に来ると見出しまで並べ替わる）。
pub fn guess_header(t: Rect, val: impl Fn(usize, usize) -> Value) -> bool {
    if t.r1 <= t.r0 {
        return false;
    }
    let (mut text, mut differ) = (false, false);
    for c in t.c0..=t.c1 {
        match val(t.r0, c) {
            Value::Text(s) if !s.is_empty() => text = true,
            v if is_blank(&v) => {}
            _ => return false,
        }
        differ = differ
            || (t.r0 + 1..=t.r1).any(|r| {
                let below = val(r, c);
                !is_blank(&below) && !matches!(below, Value::Text(_))
            });
    }
    text && differ
}

/// 0 始まり → 1 始まりの番号。
fn n(v: usize) -> i32 {
    i32::try_from(v + 1).unwrap_or(i32::MAX)
}

/// 範囲（0 始まり）の並べ替えの操作。
pub fn sort_edit(sheet: usize, t: Rect, keys: Vec<SortKey>, header: bool) -> Edit {
    Edit::Sort {
        sheet: sheet as u32,
        range: (n(t.r0), n(t.c0), n(t.r1), n(t.c1)),
        keys,
        header,
    }
}

/// 右パネルの並べ替えの欄（キーの列は 1 始まりの絶対の列）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SortPanel {
    pub keys: Vec<SortKey>,
    /// 見出し行の有無を手で決めたか（None なら推定）。
    pub header: Option<bool>,
}

impl SortPanel {
    /// キーを足せるか（上限ちょうどで足せない）。
    pub fn can_add(&self) -> bool {
        self.keys.len() < SORT_MAX_KEYS
    }

    /// 列 `col`（0 始まり）を昇順のキーとして足す。もうキーなら何もしない。
    pub fn add(&mut self, col: usize) {
        let col = n(col);
        if self.can_add() && !self.keys.iter().any(|k| k.col == col) {
            self.keys.push(SortKey {
                col,
                descending: false,
            });
        }
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.keys.len() {
            self.keys.remove(i);
        }
    }

    /// 見出し行: 推定 → あり → なし → 推定 と切り替える。
    pub fn cycle_header(&mut self) {
        self.header = match self.header {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) => None,
        };
    }

    /// 見出し行のボタンの文字。
    pub fn header_label(&self) -> &'static str {
        match self.header {
            None => "見出し行: 自動で判定",
            Some(true) => "見出し行: あり",
            Some(false) => "見出し行: なし",
        }
    }

    /// i 番目のキーの昇順・降順を入れ替える。
    pub fn flip(&mut self, i: usize) {
        if let Some(k) = self.keys.get_mut(i) {
            k.descending = !k.descending;
        }
    }
}

/// 数値の条件の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumOp {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    Between,
}

impl NumOp {
    pub const ALL: [NumOp; 7] = [
        NumOp::Eq,
        NumOp::Ne,
        NumOp::Gt,
        NumOp::Ge,
        NumOp::Lt,
        NumOp::Le,
        NumOp::Between,
    ];

    pub fn label(self) -> &'static str {
        match self {
            NumOp::Eq => "＝",
            NumOp::Ne => "≠",
            NumOp::Gt => "＞",
            NumOp::Ge => "≧",
            NumOp::Lt => "＜",
            NumOp::Le => "≦",
            NumOp::Between => "範囲",
        }
    }
}

/// 文字の条件の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextOp {
    Equals,
    Contains,
    BeginsWith,
    EndsWith,
}

impl TextOp {
    pub const ALL: [TextOp; 4] = [
        TextOp::Equals,
        TextOp::Contains,
        TextOp::BeginsWith,
        TextOp::EndsWith,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TextOp::Equals => "等しい",
            TextOp::Contains => "含む",
            TextOp::BeginsWith => "で始まる",
            TextOp::EndsWith => "で終わる",
        }
    }
}

/// 列の条件の選び方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterMode {
    Values,
    Number(NumOp),
    Text(TextOp),
}

/// 右パネルのフィルターの欄（▼で開いた列）。
#[derive(Clone, Debug, PartialEq)]
pub struct FilterPanel {
    pub sheet: usize,
    /// 1 始まりの絶対の列。
    pub col: i32,
    pub mode: FilterMode,
    /// 値の一覧と、選んでいるか。
    pub values: Vec<(String, bool)>,
    /// 列に空のセルがあるか・空を含めるか。
    pub has_blanks: bool,
    pub blanks: bool,
    pub num_a: String,
    pub num_b: String,
    pub text: String,
    /// 文字の条件の否定（「含まない」など）。
    pub not: bool,
}

fn num_text(v: f64) -> String {
    format!("{v}")
}

impl FilterPanel {
    /// 列の値の一覧（`Workbook::filter_values`）と今の条件から開く。条件が無ければ全部選んだ状態。
    pub fn new(
        sheet: usize,
        col: i32,
        (list, has_blanks): (Vec<String>, bool),
        cond: Option<&FilterCond>,
    ) -> Self {
        let mut p = FilterPanel {
            sheet,
            col,
            mode: FilterMode::Values,
            values: list.into_iter().map(|v| (v, true)).collect(),
            has_blanks,
            blanks: true,
            num_a: String::new(),
            num_b: String::new(),
            text: String::new(),
            not: false,
        };
        match cond {
            None => {}
            Some(FilterCond::Values { values, blanks }) => {
                for (v, on) in &mut p.values {
                    let low = v.to_lowercase();
                    *on = values.iter().any(|w| w.to_lowercase() == low);
                }
                p.blanks = *blanks;
            }
            Some(FilterCond::Number(f)) => {
                let (op, a, b) = match *f {
                    NumberFilter::Eq(a) => (NumOp::Eq, a, None),
                    NumberFilter::Ne(a) => (NumOp::Ne, a, None),
                    NumberFilter::Gt(a) => (NumOp::Gt, a, None),
                    NumberFilter::Ge(a) => (NumOp::Ge, a, None),
                    NumberFilter::Lt(a) => (NumOp::Lt, a, None),
                    NumberFilter::Le(a) => (NumOp::Le, a, None),
                    NumberFilter::Between(a, b) => (NumOp::Between, a, Some(b)),
                };
                p.mode = FilterMode::Number(op);
                p.num_a = num_text(a);
                p.num_b = b.map(num_text).unwrap_or_default();
            }
            Some(FilterCond::Text { filter, not }) => {
                let (op, s) = match filter {
                    TextFilter::Equals(s) => (TextOp::Equals, s),
                    TextFilter::Contains(s) => (TextOp::Contains, s),
                    TextFilter::BeginsWith(s) => (TextOp::BeginsWith, s),
                    TextFilter::EndsWith(s) => (TextOp::EndsWith, s),
                };
                p.mode = FilterMode::Text(op);
                p.text = s.clone();
                p.not = *not;
            }
        }
        p
    }

    /// 条件の選び方を変える。同じ種類（数値の中の＝と＞など）でなければ、その種類の最初の条件にする。
    pub fn set_kind(&mut self, m: FilterMode) {
        if std::mem::discriminant(&self.mode) != std::mem::discriminant(&m) {
            self.mode = m;
        }
    }

    /// 空のセルを含める・含めない。
    pub fn toggle_blanks(&mut self) {
        self.blanks = !self.blanks;
    }

    /// 文字の条件の否定を切り替える。
    pub fn toggle_not(&mut self) {
        self.not = !self.not;
    }

    /// 値の一覧を読み直した一覧に合わせる（欄を開いたまま表を編集した）。前からある値は選んだ状態を
    /// 残し（大文字小文字を区別しない）、新しく現れた値・空は選んだ状態で足す（見たことのない値の行を
    /// 勝手に隠さない）。
    pub fn refresh_values(&mut self, (list, has_blanks): (Vec<String>, bool)) {
        let old: Vec<(String, bool)> = std::mem::take(&mut self.values)
            .into_iter()
            .map(|(v, on)| (v.to_lowercase(), on))
            .collect();
        self.values = list
            .into_iter()
            .map(|v| {
                let low = v.to_lowercase();
                let on = old.iter().find(|o| o.0 == low).is_none_or(|o| o.1);
                (v, on)
            })
            .collect();
        if has_blanks && !self.has_blanks {
            self.blanks = true;
        }
        self.has_blanks = has_blanks;
    }

    /// 一覧に描かない値があれば、その数の説明。
    pub fn more_hint(&self) -> Option<String> {
        let more = self.values.len().saturating_sub(FILTER_LIST_SHOWN);
        (more > 0).then(|| format!("ほか {more} 件は今の選択のままです"))
    }

    /// 値を選ぶ・外す。
    pub fn toggle(&mut self, i: usize) {
        if let Some(v) = self.values.get_mut(i) {
            v.1 = !v.1;
        }
    }

    /// すべて選ぶ・すべて外す（空を含む）。
    pub fn set_all(&mut self, on: bool) {
        self.values.iter_mut().for_each(|v| v.1 = on);
        self.blanks = on;
    }

    /// 欄の状態 → 条件。値の選択で全部（空があれば空も）選んでいれば None（条件を外す。Excel と同じ）。
    /// 読めない・何も選んでいなければ理由（通知に出す）。
    pub fn cond(&self) -> Result<Option<FilterCond>, String> {
        match self.mode {
            FilterMode::Values => {
                let blanks = self.has_blanks && self.blanks;
                let values: Vec<String> = self
                    .values
                    .iter()
                    .filter(|v| v.1)
                    .map(|v| v.0.clone())
                    .collect();
                if values.len() == self.values.len() && (blanks || !self.has_blanks) {
                    return Ok(None);
                }
                if values.is_empty() && !blanks {
                    return Err(NO_VALUE.into());
                }
                Ok(Some(FilterCond::Values { values, blanks }))
            }
            FilterMode::Number(op) => {
                let num = |s: &str| {
                    s.trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .ok_or_else(|| BAD_NUMBER.to_string())
                };
                let a = num(&self.num_a)?;
                Ok(Some(FilterCond::Number(match op {
                    NumOp::Eq => NumberFilter::Eq(a),
                    NumOp::Ne => NumberFilter::Ne(a),
                    NumOp::Gt => NumberFilter::Gt(a),
                    NumOp::Ge => NumberFilter::Ge(a),
                    NumOp::Lt => NumberFilter::Lt(a),
                    NumOp::Le => NumberFilter::Le(a),
                    NumOp::Between => NumberFilter::Between(a, num(&self.num_b)?),
                })))
            }
            FilterMode::Text(op) => {
                if self.text.is_empty() {
                    return Err(NO_TEXT.into());
                }
                let s = self.text.clone();
                let filter = match op {
                    TextOp::Equals => TextFilter::Equals(s),
                    TextOp::Contains => TextFilter::Contains(s),
                    TextOp::BeginsWith => TextFilter::BeginsWith(s),
                    TextOp::EndsWith => TextFilter::EndsWith(s),
                };
                Ok(Some(FilterCond::Text {
                    filter,
                    not: self.not,
                }))
            }
        }
    }
}

/// 見出しのセルの▼（表の左上から）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterButton {
    pub piece: Piece,
    /// 1 始まりの絶対の列。
    pub col: i32,
    /// 条件が掛かっている列（見分けがつくよう色を変える）。
    pub active: bool,
}

impl FilterButton {
    /// ▼の文字（条件ありは白抜きで形も変える）。
    pub fn label(&self) -> &'static str {
        if self.active { "▽" } else { "▼" }
    }
}

/// 列の名前（1 始まりの絶対の列 → A, B, …）。
pub fn col_label(col: i32) -> String {
    crate::grid::col_name(usize::try_from(col - 1).unwrap_or(0))
}

/// 並べ替えのキーの向きの文字。
pub fn dir_label(k: &SortKey) -> &'static str {
    if k.descending { "降順" } else { "昇順" }
}

/// ▼の色（条件なし・条件あり）。
pub const BTN_COLOR: u32 = 0x5B6170;
pub const BTN_ACTIVE: u32 = 0x2F6FEB;

impl Book {
    /// セルの値（0 始まり。編集できない本では空）。
    fn cell_value(&self, r: usize, c: usize) -> Value {
        match &self.doc {
            Some(d) => d.wb.value(self.active as u32, n(r), n(c)),
            None => Value::Empty,
        }
    }

    /// 選択から並べ替え・フィルターの範囲を決める。
    pub fn sort_target(&self) -> Option<Rect> {
        let sel = self.sel.rect(self.state.sel);
        target(sel, self.state.sel, self.src().used(), |r, c| {
            self.cell_value(r, c)
        })
    }

    /// 範囲の見出し行の推定。
    pub fn guess_header(&self, t: Rect) -> bool {
        guess_header(t, |r, c| self.cell_value(r, c))
    }

    /// 右パネル: 選択中のセルの列を並べ替えのキーに足す。
    pub fn add_sort_key(&mut self) {
        self.sort.add(self.state.sel.1);
    }

    /// 開いている条件の欄を変える（開いていなければ何もしない）。
    pub fn with_filter(&mut self, f: impl FnOnce(&mut FilterPanel)) {
        if let Some(p) = &mut self.filter {
            f(p);
        }
    }

    /// 範囲を並べ替える。編集中なら先に確定する。断られたら通知に出して false。
    fn run_sort(&mut self, keys: Vec<SortKey>, header: Option<bool>) -> bool {
        if self.doc.is_none() || !self.commit_edit() {
            return false;
        }
        let Some(t) = self.sort_target() else {
            self.notice = Some(NO_TABLE.into());
            return false;
        };
        if keys.is_empty() {
            self.notice = Some(NO_KEY.into());
            return false;
        }
        let header = header.unwrap_or_else(|| self.guess_header(t));
        // 範囲を選んだときに左右の列のデータを置いていくと行の対応が崩れる（Excel は広げるか聞く）。
        // shortcut: 聞かずに断る。「このまま並べ替える」が要るなら確認の画面を足す。
        let first = t.r0 + usize::from(header);
        let filled = |c| (first..=t.r1).any(|r| !is_blank(&self.cell_value(r, c)));
        if !self.sel.rect(self.state.sel).is_single()
            && (t.c0.checked_sub(1).is_some_and(filled) || filled(t.c1 + 1))
        {
            self.notice = Some(SPLITS_ROWS.into());
            return false;
        }
        self.apply_structure(sort_edit(self.active, t, keys, header))
    }

    /// 道具バーの「昇順」「降順」: 選択中のセルの列をキーに、見出しは推定。
    pub fn sort_quick(&mut self, descending: bool) -> bool {
        let key = SortKey {
            col: n(self.state.sel.1),
            descending,
        };
        self.run_sort(vec![key], None)
    }

    /// 右パネルの「並べ替え」を実行する。
    pub fn sort_from_panel(&mut self) -> bool {
        self.run_sort(self.sort.keys.clone(), self.sort.header)
    }

    /// 表示中のシートにオートフィルターがあるか。
    pub fn has_filter(&self) -> bool {
        self.doc
            .as_ref()
            .is_some_and(|d| d.wb.auto_filter(self.active as u32).is_some())
    }

    /// `r0..=r1`（0 始まり）のうち、絞り込みで隠していない行の続きごとの (初め, 終わり)。
    /// 手で隠した行は含める（Excel も消す操作が効く）。
    pub(crate) fn unfiltered_runs(&self, r0: usize, r1: usize) -> Vec<(usize, usize)> {
        let filter = self
            .doc
            .as_ref()
            .and_then(|d| d.wb.auto_filter(self.active as u32));
        let (mut out, mut from) = (Vec::new(), r0);
        for &row in filter
            .into_iter()
            .flat_map(|f| f.hidden.range(n(r0)..=n(r1)))
        {
            let i = (row - 1) as usize;
            if i > from {
                out.push((from, i - 1));
            }
            from = i + 1;
        }
        if from <= r1 {
            out.push((from, r1));
        }
        out
    }

    /// シート `sheet` の行 `row`（1 始まり）を絞り込みで隠しているか。
    pub(crate) fn is_filtered(&self, sheet: u32, row: i32) -> bool {
        self.doc
            .as_ref()
            .and_then(|d| d.wb.auto_filter(sheet))
            .is_some_and(|f| f.hidden.contains(&row))
    }

    /// `r0..=r1` に絞り込みで隠した行があるか。
    pub(crate) fn has_filtered(&self, r0: usize, r1: usize) -> bool {
        self.unfiltered_runs(r0, r1) != [(r0, r1)]
    }

    /// 道具バーの「フィルター」: あれば解除、無ければ選択（1セルなら周りの表）に付ける。
    pub fn toggle_filter(&mut self) -> bool {
        if self.doc.is_none() || !self.commit_edit() {
            return false;
        }
        let sheet = self.active as u32;
        let edit = if self.has_filter() {
            self.filter = None;
            Edit::ClearAutoFilter { sheet }
        } else {
            let Some(t) = self.sort_target() else {
                self.notice = Some(NO_TABLE.into());
                return false;
            };
            Edit::SetAutoFilter {
                sheet,
                range: (n(t.r0), n(t.c0), n(t.r1), n(t.c1)),
            }
        };
        self.apply_structure(edit)
    }

    /// 見えている見出しのセルの▼（`view` は表の領域の大きさ）。フィルターが無ければ空。
    pub fn filter_buttons(&self, view: (f32, f32)) -> Vec<FilterButton> {
        let Some(af) = self
            .doc
            .as_ref()
            .and_then(|d| d.wb.auto_filter(self.active as u32))
        else {
            return Vec::new();
        };
        let (r0, c0, _, c1) = af.range;
        let (Ok(row), Ok(c0), Ok(c1)) = (
            usize::try_from(r0 - 1),
            usize::try_from(c0 - 1),
            usize::try_from(c1 - 1),
        ) else {
            return Vec::new();
        };
        let (fixed, moving) = self.state.visible_cols(self.src(), self.panes(), view.0);
        moving
            .chain(fixed)
            .filter(|c| (c0..=c1).contains(c))
            .filter_map(|c| {
                let p = self.range_box((row, c, row, c), BTN_COLOR, view)?;
                if p.w <= 0.0 || p.h <= 0.0 {
                    return None;
                }
                let (w, h) = (FILTER_BTN.min(p.w), FILTER_BTN.min(p.h));
                let col = n(c);
                let active = af.columns.contains_key(&col);
                Some(FilterButton {
                    piece: Piece {
                        x: p.x + p.w - w,
                        y: p.y + p.h - h,
                        w,
                        h,
                        color: if active { BTN_ACTIVE } else { BTN_COLOR },
                    },
                    col,
                    active,
                })
            })
            .collect()
    }

    /// 表の左上からの座標が▼の上なら、その列（1 始まりの絶対の列）。見出しの行・列の上は None。
    pub fn hit_filter_button(&self, x: f32, y: f32) -> Option<i32> {
        // 閲覧モード: ▼は今の絞り込みを見せるだけで、条件の欄は開かない。
        if self.reader || x < HDR_W || y < HDR_H {
            return None;
        }
        let af = self.doc.as_ref()?.wb.auto_filter(self.active as u32)?;
        let (src, fz) = (self.src(), self.panes());
        let (r, c) = self.state.hit_test(x, y, src, fz)?;
        let (row, col) = (n(r), n(c));
        if row != af.range.0 || !(af.range.1..=af.range.3).contains(&col) {
            return None;
        }
        let right = self.state.col_x(src, fz, c) + src.col_axis().size(c);
        let bottom = self.state.row_y(src, fz, r) + src.row_axis().size(r);
        (right - x <= FILTER_BTN && bottom - y <= FILTER_BTN).then_some(col)
    }

    /// ▼を押した: その列の条件の欄を開く（同じ列ならそのまま）。編集中なら先に確定する。
    pub fn open_filter(&mut self, col: i32) -> bool {
        if self
            .filter
            .as_ref()
            .is_some_and(|f| f.col == col && f.sheet == self.active)
        {
            return true;
        }
        self.leave_field();
        if !self.commit_edit() {
            return false;
        }
        let Some(doc) = &self.doc else {
            return false;
        };
        let sheet = self.active as u32;
        let Some(af) = doc.wb.auto_filter(sheet) else {
            return false;
        };
        self.filter = Some(FilterPanel::new(
            self.active,
            col,
            doc.wb.filter_values(sheet, col),
            af.columns.get(&col),
        ));
        true
    }

    /// 開いている条件の欄を当てる（`clear` なら条件を外す）。当てたら欄を閉じる。
    /// 読めない・断られたら通知に出して開いたまま。
    pub fn apply_filter(&mut self, clear: bool) -> bool {
        self.leave_field();
        let Some(p) = &self.filter else {
            return false;
        };
        let cond = if clear {
            None
        } else {
            match p.cond() {
                Ok(c) => c,
                Err(msg) => {
                    self.notice = Some(msg);
                    return false;
                }
            }
        };
        let edit = Edit::SetFilterColumn {
            sheet: p.sheet as u32,
            col: p.col,
            cond,
        };
        if self.apply_structure(edit) {
            self.filter = None;
            true
        } else {
            false
        }
    }

    /// フィルターの入力欄に出す文字。その欄を使わない（欄が閉じている・条件の種類が違う）なら None。
    pub fn filter_text(&self, field: Field) -> Option<String> {
        let p = self.filter.as_ref()?;
        match (field, p.mode) {
            (Field::FilterNum1, FilterMode::Number(_)) => Some(p.num_a.clone()),
            (Field::FilterNum2, FilterMode::Number(NumOp::Between)) => Some(p.num_b.clone()),
            (Field::FilterText, FilterMode::Text(_)) => Some(p.text.clone()),
            _ => None,
        }
    }

    /// フィルターの入力欄の文字を欄の状態に書く（当てるのは「適用」）。書いたら true。
    pub fn set_filter_text(&mut self, field: Field, text: String) -> bool {
        let Some(p) = &mut self.filter else {
            return false;
        };
        match field {
            Field::FilterNum1 => p.num_a = text,
            Field::FilterNum2 => p.num_b = text,
            Field::FilterText => p.text = text,
            _ => return false,
        }
        true
    }

    /// 欄が古くなった（シートの切り替え・フィルターの解除・範囲の外）なら閉じる。
    pub(crate) fn check_filter_panel(&mut self) {
        let ok = self.filter.as_ref().is_some_and(|p| {
            p.sheet == self.active
                && self.doc.as_ref().is_some_and(|d| {
                    d.wb.auto_filter(p.sheet as u32)
                        .is_some_and(|af| (af.range.1..=af.range.3).contains(&p.col))
                })
        });
        if !ok {
            self.filter = None;
            return;
        }
        if let (Some(p), Some(d)) = (&mut self.filter, &self.doc) {
            p.refresh_values(d.wb.filter_values(p.sheet as u32, p.col));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::CellSource;
    use crate::sheet_view::load;
    use crate::ui_layout::Whole;
    use std::path::Path;

    const VP: (f32, f32) = (HDR_W + 800.0, HDR_H + 600.0);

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

    /// calc_basic の使用範囲の右に、見出しつきの表（名前・点数）を作る。左上の (行, 列)。
    fn table(b: &mut Book) -> (usize, usize) {
        let c = b.src().used().1 + 2;
        let rows = [
            ["名前", "点数"],
            ["b", "30"],
            ["c", "10"],
            ["a", "20"],
            ["d", "40"],
        ];
        for (r, row) in rows.iter().enumerate() {
            for (j, t) in row.iter().enumerate() {
                put(b, (r, c + j), t);
            }
        }
        (0, c)
    }

    fn text(b: &Book, r: usize, c: usize) -> String {
        b.src().value(r, c)
    }

    fn rect(r0: usize, c0: usize, r1: usize, c1: usize) -> Rect {
        Rect { r0, c0, r1, c1 }
    }

    /// 0 始まりの格子の値（`#` が空でない）。
    fn grid<'a>(rows: &'a [&'a str]) -> impl Fn(usize, usize) -> Value + 'a {
        move |r, c| match rows.get(r).and_then(|s| s.as_bytes().get(c)) {
            Some(b'#') => Value::Text("x".into()),
            _ => Value::Empty,
        }
    }

    #[test]
    fn sort_filter_table_around_spans_neighbours_and_diagonals() {
        let g = [
            "......", //
            ".##...", //
            ".#....", //
            "..#...", // 斜めでつながる
            "......", // 空の行で区切る
            ".##..#",
        ];
        let used = (6, 6);
        assert_eq!(table_around((1, 1), used, grid(&g)), Some(rect(1, 1, 3, 2)));
        // 表の中の空のセルからでも同じ表
        assert_eq!(table_around((2, 2), used, grid(&g)), Some(rect(1, 1, 3, 2)));
        // 空の行の下の表は別
        assert_eq!(table_around((5, 1), used, grid(&g)), Some(rect(5, 1, 5, 2)));
        // 1つだけのセル
        assert_eq!(table_around((5, 5), used, grid(&g)), Some(rect(5, 5, 5, 5)));
        // 周りに何も無い空のセル
        assert_eq!(table_around((0, 5), used, grid(&g)), None);
        // 使用範囲の外は見ない
        assert_eq!(
            table_around((1, 1), (2, 6), grid(&g)),
            Some(rect(1, 1, 1, 2))
        );
        // 表のすぐ外（隣）の空のセルは表を含む範囲
        assert_eq!(table_around((4, 3), used, grid(&g)), Some(rect(1, 1, 5, 3)));
    }

    #[test]
    fn sort_filter_target_clamps_whole_columns_to_used() {
        let g = ["##", "##", "##"];
        let used = (3, 2);
        let whole = rect(0, 0, ui_layout_last(), 1);
        assert_eq!(
            target(whole, (0, 0), used, grid(&g)),
            Some(rect(0, 0, 2, 1))
        );
        assert_eq!(target(rect(5, 0, 9, 1), (5, 0), used, grid(&g)), None);
        assert_eq!(target(rect(0, 3, 2, 4), (0, 3), used, grid(&g)), None);
        // 1セルは周りの表
        assert_eq!(
            target(rect(1, 1, 1, 1), (1, 1), used, grid(&g)),
            Some(rect(0, 0, 2, 1))
        );
        // 範囲はそのまま（使用範囲の中）
        assert_eq!(
            target(rect(1, 0, 2, 1), (1, 0), used, grid(&g)),
            Some(rect(1, 0, 2, 1))
        );
    }

    fn ui_layout_last() -> usize {
        crate::ui_layout::LAST_ROWS - 1
    }

    #[test]
    fn sort_filter_guesses_header_from_types() {
        let t = |s: &str| Value::Text(s.into());
        let rows = [
            vec![t("名前"), t("点数"), Value::Empty],
            vec![t("a"), Value::Number(1.0), Value::Empty],
            vec![t("b"), Value::Number(2.0), Value::Empty],
        ];
        let val = |r: usize, c: usize| rows[r][c].clone();
        assert!(guess_header(rect(0, 0, 2, 2), val));
        // 2行目が全部文字なら見出しとみなさない
        assert!(!guess_header(rect(0, 0, 2, 0), val));
        // 1行だけ
        assert!(!guess_header(rect(0, 0, 0, 1), val));
        // 1行目に数値があれば見出しでない
        assert!(!guess_header(rect(1, 0, 2, 1), val));
        // 1行目が空だけ
        assert!(!guess_header(rect(0, 2, 2, 2), val));
        let bools = |r: usize, _c: usize| {
            if r == 0 {
                t("済み")
            } else {
                Value::Bool(true)
            }
        };
        assert!(guess_header(rect(0, 0, 1, 0), bools));
        // 2行目が文字でも、下に数値があれば見出し
        let late = |r: usize, _c: usize| match r {
            0 => t("金額"),
            1 => t("1,200"),
            _ => Value::Number(5.0),
        };
        assert!(guess_header(rect(0, 0, 2, 0), late));
    }

    #[test]
    fn sort_filter_panel_keys_stop_at_the_limit() {
        let mut p = SortPanel::default();
        for c in 0..SORT_MAX_KEYS - 1 {
            p.add(c);
        }
        assert!(p.can_add());
        p.add(0); // もうキーの列は足さない
        assert_eq!(p.keys.len(), SORT_MAX_KEYS - 1);
        p.add(500);
        assert_eq!(p.keys.len(), SORT_MAX_KEYS);
        assert!(!p.can_add());
        p.add(501);
        assert_eq!(p.keys.len(), SORT_MAX_KEYS);
        assert_eq!(
            p.keys[0],
            SortKey {
                col: 1,
                descending: false
            }
        );
        p.flip(0);
        assert!(p.keys[0].descending);
        p.flip(999);
        p.remove(0);
        assert_eq!(p.keys[0].col, 2);
        p.remove(999);
        assert_eq!(p.keys.len(), SORT_MAX_KEYS - 1);
    }

    #[test]
    fn sort_filter_sort_edit_is_one_based() {
        let e = sort_edit(1, rect(0, 2, 4, 3), vec![], true);
        assert_eq!(
            e,
            Edit::Sort {
                sheet: 1,
                range: (1, 3, 5, 4),
                keys: vec![],
                header: true
            }
        );
    }

    #[test]
    fn sort_filter_quick_sort_uses_region_and_header() {
        let mut b = book();
        let (r, c) = table(&mut b);
        // 点数の列の1セルを選んで降順
        select(&mut b, (r + 2, c + 1), (r + 2, c + 1));
        assert!(b.sort_quick(true));
        assert_eq!(text(&b, r, c), "名前", "見出しは動かない");
        let col: Vec<String> = (1..5).map(|i| text(&b, r + i, c)).collect();
        assert_eq!(col, ["d", "b", "a", "c"]);
        // 名前の列で昇順
        select(&mut b, (r, c), (r, c));
        assert!(b.sort_quick(false));
        let col: Vec<String> = (1..5).map(|i| text(&b, r + i, c + 1)).collect();
        assert_eq!(col, ["20", "30", "10", "40"]);
        // 元に戻す
        b.undo_redo(false, VP);
        assert_eq!(text(&b, r + 1, c), "d");
    }

    #[test]
    fn sort_filter_panel_sort_and_refusals() {
        let mut b = book();
        let (r, c) = table(&mut b);
        select(&mut b, (r, c), (r, c));
        // キーが無い
        assert!(!b.sort_from_panel());
        assert!(b.notice.take().is_some());
        b.sort.add(c + 1);
        b.sort.flip(0);
        assert!(b.sort_from_panel());
        assert_eq!(text(&b, r + 1, c), "d");
        // 見出しなしにすると見出しも並べ替える（文字は数値の後）
        b.sort.cycle_header();
        assert_eq!(b.sort.header_label(), "見出し行: あり");
        b.sort.cycle_header();
        assert_eq!(b.sort.header, Some(false));
        assert_eq!(b.sort.header_label(), "見出し行: なし");
        b.sort.flip(0);
        assert!(b.sort_from_panel());
        assert_eq!(text(&b, r + 4, c + 1), "点数");
        b.sort.cycle_header();
        assert_eq!(b.sort.header, None);
        assert_eq!(b.sort.header_label(), "見出し行: 自動で判定");
        // 周りに何も無い空のセル
        let far = b.src().used().1 + 5;
        select(&mut b, (0, far), (0, far));
        assert!(!b.sort_quick(false));
        assert!(b.notice.is_some());
    }

    #[test]
    fn sort_filter_refuses_a_selection_that_splits_rows() {
        let mut b = book();
        let (r, c) = table(&mut b);
        // 左隣の名前の列を外して点数の列だけを選ぶ（右隣を外すのも同じ）
        for col in [c + 1, c] {
            select(&mut b, (r, col), (r + 4, col));
            assert!(!b.sort_quick(false));
            assert_eq!(b.notice.take().as_deref(), Some(SPLITS_ROWS));
        }
        assert_eq!(text(&b, r + 1, c + 1), "30", "動かない");
    }

    #[test]
    fn sort_filter_whole_column_selection_is_clamped() {
        let mut b = book();
        let (r, c) = table(&mut b);
        select(&mut b, (r, c), (r, c + 1));
        b.sel.whole = Some(Whole::Cols);
        let t = b.sort_target().unwrap_or_else(|| panic!("範囲"));
        assert_eq!(t.r1 + 1, b.src().used().0);
        assert!(b.sort_quick(false));
    }

    #[test]
    fn sort_filter_toggle_draws_buttons_and_hides_rows() {
        let mut b = book();
        let (r, c) = table(&mut b);
        // 表から離れたところに置くと Excel と同じく右の表を巻き込まない
        select(&mut b, (r + 1, c), (r + 1, c));
        assert!(!b.has_filter());
        assert!(b.filter_buttons(VP).is_empty());
        assert!(b.toggle_filter());
        assert!(b.has_filter());
        // ▼は見出しの2列だけ（スクロールして見えるところで）
        b.state.scroll.0 = b.src().col_axis().start(c);
        let btns = b.filter_buttons(VP);
        assert_eq!(
            btns.iter().map(|x| x.col).collect::<Vec<_>>(),
            [n(c), n(c + 1)]
        );
        assert!(btns.iter().all(|x| !x.active && x.piece.color == BTN_COLOR));
        // ▼の当たり判定: 右下の角は当たり、セルの左端は外れ
        let p = btns[1].piece;
        assert_eq!(
            b.hit_filter_button(p.x + p.w - 1.0, p.y + p.h - 1.0),
            Some(n(c + 1))
        );
        assert_eq!(b.hit_filter_button(p.x + 1.0, p.y + 1.0), Some(n(c + 1)));
        assert_eq!(b.hit_filter_button(p.x - 1.0, p.y + 1.0), None);
        assert_eq!(b.hit_filter_button(p.x + 1.0, p.y - 1.0), None);
        // データの行の右端は▼でない
        let h = b.src().row_axis().size(r);
        assert_eq!(b.hit_filter_button(p.x + 1.0, p.y + h), None);
        // 見出しの上は None
        assert_eq!(b.hit_filter_button(HDR_W - 1.0, p.y + 1.0), None);
        // 点数の列を開いて 20 と 40 だけ
        assert!(b.open_filter(n(c + 1)));
        let pnl = b.filter.as_mut().unwrap_or_else(|| panic!("開く"));
        assert_eq!(pnl.values.len(), 4);
        for (i, v) in pnl.values.clone().iter().enumerate() {
            if v.0 == "10" || v.0 == "30" {
                pnl.toggle(i);
            }
        }
        assert!(b.apply_filter(false));
        assert!(b.filter.is_none(), "当てたら閉じる");
        let hidden = |b: &Book, i: usize| b.src().row_axis().size(r + i) == 0.0;
        assert!(hidden(&b, 1) && hidden(&b, 2));
        assert!(!hidden(&b, 3) && !hidden(&b, 4));
        let btns = b.filter_buttons(VP);
        assert!(btns[1].active && btns[1].piece.color == BTN_ACTIVE);
        assert!(!btns[0].active);
        // 元に戻すと行も戻る
        b.undo_redo(false, VP);
        assert!(!hidden(&b, 1));
        b.undo_redo(true, VP);
        assert!(hidden(&b, 1));
        // 開き直すと今の条件が入っている
        assert!(b.open_filter(n(c + 1)));
        let on: Vec<bool> = b
            .filter
            .as_ref()
            .map_or(vec![], |p| p.values.iter().map(|v| v.1).collect());
        assert_eq!(on.iter().filter(|x| **x).count(), 2);
        // 条件を外す
        assert!(b.apply_filter(true));
        assert!(!hidden(&b, 1));
        // 解除
        assert!(b.open_filter(n(c)));
        assert!(b.toggle_filter());
        assert!(!b.has_filter());
        assert!(b.filter.is_none());
        assert!(b.filter_buttons(VP).is_empty());
    }

    #[test]
    fn sort_filter_panel_builds_conditions() {
        let list = (vec!["a".to_string(), "B".to_string()], true);
        let mut p = FilterPanel::new(0, 3, list.clone(), None);
        assert!(p.values.iter().all(|v| v.1) && p.blanks);
        assert_eq!(p.cond(), Ok(None), "全部選べば条件なし");
        p.blanks = false;
        assert_eq!(
            p.cond(),
            Ok(Some(FilterCond::Values {
                values: vec!["a".into(), "B".into()],
                blanks: false
            }))
        );
        p.set_all(false);
        assert!(p.cond().is_err());
        p.blanks = true;
        assert_eq!(
            p.cond(),
            Ok(Some(FilterCond::Values {
                values: vec![],
                blanks: true
            }))
        );
        p.set_all(true);
        assert_eq!(p.cond(), Ok(None));
        // 空のセルが無い列は空の選択を見ない
        let mut q = FilterPanel::new(0, 3, (vec!["a".into()], false), None);
        q.blanks = false;
        assert_eq!(q.cond(), Ok(None));

        // 数値
        p.mode = FilterMode::Number(NumOp::Ge);
        assert!(p.cond().is_err());
        p.num_a = " 10 ".into();
        assert_eq!(
            p.cond(),
            Ok(Some(FilterCond::Number(NumberFilter::Ge(10.0))))
        );
        p.mode = FilterMode::Number(NumOp::Between);
        assert!(p.cond().is_err());
        p.num_b = "2".into();
        assert_eq!(
            p.cond(),
            Ok(Some(FilterCond::Number(NumberFilter::Between(10.0, 2.0))))
        );
        p.num_a = "inf".into();
        assert!(p.cond().is_err());
        for (op, f) in [
            (NumOp::Eq, NumberFilter::Eq(1.0)),
            (NumOp::Ne, NumberFilter::Ne(1.0)),
            (NumOp::Gt, NumberFilter::Gt(1.0)),
            (NumOp::Lt, NumberFilter::Lt(1.0)),
            (NumOp::Le, NumberFilter::Le(1.0)),
        ] {
            p.mode = FilterMode::Number(op);
            p.num_a = "1".into();
            assert_eq!(p.cond(), Ok(Some(FilterCond::Number(f))));
        }

        // 文字
        p.mode = FilterMode::Text(TextOp::Contains);
        assert!(p.cond().is_err());
        p.text = "ab".into();
        p.not = true;
        assert_eq!(
            p.cond(),
            Ok(Some(FilterCond::Text {
                filter: TextFilter::Contains("ab".into()),
                not: true
            }))
        );
        for (op, f) in [
            (TextOp::Equals, TextFilter::Equals("ab".into())),
            (TextOp::BeginsWith, TextFilter::BeginsWith("ab".into())),
            (TextOp::EndsWith, TextFilter::EndsWith("ab".into())),
        ] {
            p.mode = FilterMode::Text(op);
            assert_eq!(
                p.cond(),
                Ok(Some(FilterCond::Text {
                    filter: f,
                    not: true
                }))
            );
        }
    }

    #[test]
    fn sort_filter_panel_opens_from_existing_condition() {
        let list = (vec!["a".to_string(), "B".to_string()], true);
        let v = FilterCond::Values {
            values: vec!["b".into()],
            blanks: false,
        };
        let p = FilterPanel::new(0, 3, list.clone(), Some(&v));
        assert_eq!(
            p.values,
            [("a".to_string(), false), ("B".to_string(), true)]
        );
        assert!(!p.blanks);
        assert_eq!(
            p.cond(),
            Ok(Some(FilterCond::Values {
                values: vec!["B".into()],
                blanks: false
            }))
        );

        let num = FilterCond::Number(NumberFilter::Between(1.5, 3.0));
        let p = FilterPanel::new(0, 3, list.clone(), Some(&num));
        assert_eq!(p.mode, FilterMode::Number(NumOp::Between));
        assert_eq!((p.num_a.as_str(), p.num_b.as_str()), ("1.5", "3"));
        assert_eq!(p.cond(), Ok(Some(num)));
        for f in [
            NumberFilter::Eq(1.0),
            NumberFilter::Ne(1.0),
            NumberFilter::Gt(1.0),
            NumberFilter::Ge(1.0),
            NumberFilter::Lt(1.0),
            NumberFilter::Le(1.0),
        ] {
            let c = FilterCond::Number(f);
            assert_eq!(
                FilterPanel::new(0, 3, list.clone(), Some(&c)).cond(),
                Ok(Some(c))
            );
        }
        for f in [
            TextFilter::Equals("x".into()),
            TextFilter::Contains("x".into()),
            TextFilter::BeginsWith("x".into()),
            TextFilter::EndsWith("x".into()),
        ] {
            let c = FilterCond::Text {
                filter: f,
                not: true,
            };
            let p = FilterPanel::new(0, 3, list.clone(), Some(&c));
            assert!(p.not);
            assert_eq!(p.cond(), Ok(Some(c)));
        }
    }

    #[test]
    fn sort_filter_panel_small_switches() {
        let mut p = FilterPanel::new(0, 1, (vec![], true), None);
        p.set_kind(FilterMode::Number(NumOp::Gt));
        assert_eq!(p.mode, FilterMode::Number(NumOp::Gt));
        // 同じ種類のボタンを押しても選んだ条件は変えない
        p.set_kind(FilterMode::Number(NumOp::Eq));
        assert_eq!(p.mode, FilterMode::Number(NumOp::Gt));
        p.set_kind(FilterMode::Text(TextOp::Contains));
        assert_eq!(p.mode, FilterMode::Text(TextOp::Contains));
        p.set_kind(FilterMode::Values);
        assert_eq!(p.mode, FilterMode::Values);
        p.toggle_blanks();
        assert!(!p.blanks);
        p.toggle_not();
        assert!(p.not);
        p.toggle(5); // 範囲外は何もしない
        assert_eq!(p.more_hint(), None);
        let many = |k: usize| (0..k).map(|i| i.to_string()).collect::<Vec<_>>();
        let full = FilterPanel::new(0, 1, (many(FILTER_LIST_SHOWN), false), None);
        assert_eq!(full.more_hint(), None);
        let over = FilterPanel::new(0, 1, (many(FILTER_LIST_SHOWN + 1), false), None);
        assert_eq!(
            over.more_hint().as_deref(),
            Some("ほか 1 件は今の選択のままです")
        );
        assert_eq!(col_label(1), "A");
        assert_eq!(col_label(28), "AB");
        assert_eq!(col_label(0), "A");
        assert_eq!(
            dir_label(&SortKey {
                col: 1,
                descending: true
            }),
            "降順"
        );
        assert_eq!(
            dir_label(&SortKey {
                col: 1,
                descending: false
            }),
            "昇順"
        );
        let piece = Piece {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
            color: 0,
        };
        assert_eq!(
            FilterButton {
                piece,
                col: 1,
                active: true
            }
            .label(),
            "▽"
        );
        assert_eq!(
            FilterButton {
                piece,
                col: 1,
                active: false
            }
            .label(),
            "▼"
        );
        let mut b = book();
        b.state.sel = (3, 4);
        b.add_sort_key();
        assert_eq!(
            b.sort.keys,
            [SortKey {
                col: 5,
                descending: false
            }]
        );
        b.with_filter(|p| p.not = true); // 開いていなければ何もしない
        assert!(b.filter.is_none());
    }

    #[test]
    fn sort_filter_panel_text_fields() {
        let mut b = book();
        let (r, c) = table(&mut b);
        select(&mut b, (r, c), (r, c));
        assert_eq!(b.filter_text(Field::FilterText), None);
        assert!(!b.set_filter_text(Field::FilterText, "x".into()));
        assert!(b.toggle_filter());
        assert!(b.open_filter(n(c + 1)));
        // 値の選択では数値・文字の欄は使わない
        assert_eq!(b.filter_text(Field::FilterNum1), None);
        b.with_filter(|p| p.set_kind(FilterMode::Number(NumOp::Ge)));
        assert_eq!(b.filter_text(Field::FilterNum1).as_deref(), Some(""));
        assert_eq!(b.filter_text(Field::FilterNum2), None);
        assert!(!b.field_enabled(Field::FilterNum2));
        assert!(b.field_enabled(Field::FilterNum1));
        // 欄を開いて打って Enter → 欄の状態に入る（まだ当てない）
        b.open_field(Field::FilterNum1);
        b.type_text(None, "25");
        assert!(b.field_key("enter", false));
        assert_eq!(b.filter.as_ref().map(|p| p.num_a.as_str()), Some("25"));
        assert!(b.apply_filter(false));
        let hidden = |b: &Book, i: usize| b.src().row_axis().size(r + i) == 0.0;
        // 30, 10, 20, 40 のうち 10 と 20 が隠れる
        assert!(!hidden(&b, 1) && hidden(&b, 2) && hidden(&b, 3) && !hidden(&b, 4));
        // 範囲の上限の欄
        assert!(b.open_filter(n(c + 1)));
        b.with_filter(|p| p.mode = FilterMode::Number(NumOp::Between));
        assert!(b.set_filter_text(Field::FilterNum2, "35".into()));
        assert_eq!(b.filter_text(Field::FilterNum2).as_deref(), Some("35"));
        assert!(b.apply_filter(false));
        assert!(hidden(&b, 4) && !hidden(&b, 1));
        // 文字の条件（否定）: 名前が b でない
        assert!(b.open_filter(n(c + 1)));
        assert!(b.apply_filter(true));
        assert!(b.open_filter(n(c)));
        b.with_filter(|p| {
            p.set_kind(FilterMode::Text(TextOp::Equals));
            p.toggle_not();
        });
        assert!(b.set_filter_text(Field::FilterText, "B".into()));
        assert_eq!(b.filter_text(Field::FilterText).as_deref(), Some("B"));
        assert!(!b.set_filter_text(Field::FontName, "x".into()));
        assert!(b.apply_filter(false));
        assert!(hidden(&b, 1) && !hidden(&b, 2));
    }

    #[test]
    fn sort_filter_panel_refreshes_values_after_edit() {
        let mut p = FilterPanel::new(0, 1, (vec!["a".into(), "b".into()], false), None);
        p.toggle(0);
        p.blanks = false;
        p.refresh_values((vec!["A".into(), "c".into(), "b".into()], true));
        assert_eq!(
            p.values,
            [
                ("A".to_string(), false),
                ("c".to_string(), true),
                ("b".to_string(), true)
            ]
        );
        assert!(p.has_blanks && p.blanks, "新しく現れた空は選んだ状態");
        p.blanks = false;
        p.refresh_values((vec!["b".into()], true));
        assert!(!p.blanks, "前からある空は選んだ状態を残す");
        p.refresh_values((vec!["b".into()], false));
        assert!(!p.has_blanks);

        // 開いたまま表に新しい値を入れて、別の値を外して当てても、新しい値の行は隠れない
        let mut b = book();
        let (r, c) = table(&mut b);
        select(&mut b, (r, c), (r, c));
        assert!(b.toggle_filter());
        assert!(b.open_filter(n(c)));
        put(&mut b, (r + 4, c), "e"); // d を e に
        let vals: Vec<String> = b
            .filter
            .as_ref()
            .map_or(vec![], |p| p.values.iter().map(|v| v.0.clone()).collect());
        assert!(vals.contains(&"e".to_string()) && !vals.contains(&"d".to_string()));
        let i = vals
            .iter()
            .position(|v| v == "a")
            .unwrap_or_else(|| panic!("a"));
        b.with_filter(|p| p.toggle(i));
        assert!(b.apply_filter(false));
        let hidden = |b: &Book, i: usize| b.src().row_axis().size(r + i) == 0.0;
        assert!(hidden(&b, 3), "a は隠れる");
        assert!(!hidden(&b, 4), "e は見えたまま");
    }

    #[test]
    fn sort_filter_panel_closes_when_stale() {
        let mut b = book();
        let (r, c) = table(&mut b);
        select(&mut b, (r, c), (r, c));
        assert!(b.toggle_filter());
        assert!(b.open_filter(n(c)));
        // 読めない条件は通知に出して開いたまま
        if let Some(p) = &mut b.filter {
            p.set_all(false);
        }
        assert!(!b.apply_filter(false));
        assert!(b.notice.take().is_some() && b.filter.is_some());
        // 元に戻す（フィルターが外れる）と閉じる
        b.undo_redo(false, VP);
        assert!(!b.has_filter());
        assert!(b.filter.is_none());
        // 開いていなければ当てられない
        assert!(!b.apply_filter(false));
    }

    /// 名前が a の行だけに絞った表（a は r+3 の行）。
    fn filtered_table(b: &mut Book) -> (usize, usize) {
        let (r, c) = table(b);
        select(b, (r, c), (r, c));
        assert!(b.toggle_filter());
        assert!(b.open_filter(n(c)));
        b.with_filter(|p| p.set_kind(FilterMode::Text(TextOp::Equals)));
        assert!(b.set_filter_text(Field::FilterText, "a".into()));
        assert!(b.apply_filter(false));
        (r, c)
    }

    fn names(b: &Book, r: usize, c: usize) -> Vec<String> {
        (1..=4).map(|i| b.src().value(r + i, c)).collect()
    }

    #[test]
    fn filtered_rows_are_left_alone_by_delete_copy_enter_and_paste() {
        let mut b = book();
        let (r, c) = filtered_table(&mut b);
        // Delete は見えている行だけ
        select(&mut b, (r + 1, c), (r + 4, c + 1));
        b.clear_selection();
        assert!(b.toggle_filter());
        assert_eq!(names(&b, r, c), ["b", "c", "", "d"]);
        b.undo_redo(false, VP);
        b.undo_redo(false, VP);
        // コピーは見えている行だけ
        select(&mut b, (r + 1, c), (r + 4, c + 1));
        assert_eq!(b.copy(false).as_deref(), Some("a\t20\r\n"));
        assert!(!b.can_paste(ppew_sml::PasteKind::Formats));
        // 切り取り・隠れた行への貼り付け・下へコピーは断る
        assert_eq!(b.copy(true), None);
        select(&mut b, (r + 1, c + 3), (r + 1, c + 3));
        assert!(!b.paste(Some("z".into()), ppew_sml::PasteKind::All));
        select(&mut b, (r + 1, c), (r + 4, c));
        assert!(!b.fill_copy(true));
        // Enter・上矢印は隠れた行を飛ばす
        select(&mut b, (r, c), (r, c));
        b.key(crate::sheet_view::CellKey::Commit { dr: 1, dc: 0 }, VP);
        assert_eq!(b.state.sel, (r + 3, c));
        b.key(crate::sheet_view::CellKey::Commit { dr: -1, dc: 0 }, VP);
        assert_eq!(b.state.sel, (r, c));
        // 行の削除は見えている行だけ（1歩で戻る）
        select(&mut b, (r + 1, c), (r + 4, c));
        assert!(b.run_structure(&crate::structure::StructCmd::DeleteRows));
        assert!(b.toggle_filter());
        assert_eq!(names(&b, r, c), ["b", "c", "d", ""]);
        b.undo_redo(false, VP);
        b.undo_redo(false, VP);
        assert_eq!(names(&b, r, c), ["b", "c", "a", "d"]);
    }

    #[test]
    fn filtered_rows_are_left_alone_by_replace_and_clean() {
        let mut b = book();
        let (r, c) = filtered_table(&mut b);
        // すべて置換: 見えている a の行の 20 だけ（隠れた行の数字の 0 は残る）
        b.find.query = "0".into();
        b.find.with = "5".into();
        select(&mut b, (r, c), (r, c));
        assert!(b.replace_all(), "{:?}", b.notice);
        let points = |b: &Book| {
            (1..=4)
                .map(|i| b.src().input(r + i, c + 1))
                .collect::<Vec<_>>()
        };
        assert_eq!(points(&b), ["30", "10", "25", "40"]);
        // 置換: 隠れた行のセルは変えない
        select(&mut b, (r + 1, c + 1), (r + 1, c + 1));
        b.replace_one(VP);
        assert_eq!(points(&b), ["30", "10", "25", "40"]);
        // 掃除: 隠れた行の余分な空白は候補に出ない
        assert!(b.toggle_filter());
        put(&mut b, (r + 2, c), " c ");
        put(&mut b, (r + 3, c), " a ");
        select(&mut b, (r, c), (r, c));
        assert!(b.toggle_filter());
        assert!(b.open_filter(n(c + 1)));
        b.with_filter(|p| p.set_kind(FilterMode::Number(NumOp::Ge)));
        assert!(b.set_filter_text(Field::FilterNum1, "25".into()));
        assert!(b.apply_filter(false));
        select(&mut b, (r, c), (r + 4, c + 1));
        b.open_clean();
        let rows: Vec<i32> = b
            .clean
            .as_ref()
            .map(|p| p.items.iter().map(|i| i.cand.row).collect())
            .unwrap_or_default();
        // 25 以上は b・a(25)・d。c の行だけが隠れる
        assert!(rows.contains(&n(r + 3)), "{rows:?}");
        assert!(!rows.contains(&n(r + 2)), "{rows:?}");
    }

    #[test]
    fn delete_still_clears_rows_hidden_by_hand() {
        let mut b = book();
        let (r, c) = table(&mut b);
        b.click_head(crate::grid::Head::Row(r + 2), false);
        assert!(b.run_structure(&crate::structure::StructCmd::HideRows));
        select(&mut b, (r + 1, c), (r + 4, c));
        b.clear_selection();
        assert_eq!(names(&b, r, c), ["", "", "", ""]);
    }
}
