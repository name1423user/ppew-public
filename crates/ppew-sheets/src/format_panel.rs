//! 書式の道具バーと右パネル（セルの書式）の状態の決まり（PLAN sheets M3-T03、AC-011・AC-027）。
//! GPUI に依存しない。main.rs はここの名前つきの操作（`FormatCmd`）と表示の値（`Inspect`）を要素に写すだけ。

use ppew_sml::{
    BorderChange, BorderTarget, CellFmt, CellRange, Edit, FormatChange, HAlign, LineStyle,
    NUM_FMT_CURRENCY, NUM_FMT_DATE, NUM_FMT_GENERAL, NUM_FMT_NUMBER, NUM_FMT_PERCENT, NUM_FMT_TIME,
    VAlign,
};
use ppew_ui::line_input::LineInput;

use crate::formula_input::whole_ref;
use crate::render_format::Merge;
use crate::sheet_view::Book;
use crate::structure;
use crate::ui_layout::{Rect, name_box};

/// 右パネルの表示のために書式を読むセルの数の上限（毎回の描画で読むので）。
// shortcut: 上限を超えた範囲は先頭から上限までのセルで「混在」を決める。広い範囲の選択が増えたら、元に戻すの歩数をキーに控える。
pub const INSPECT_MAX_CELLS: usize = 10_000;

/// 範囲の中の値。全部同じなら `Same`、違うものがあれば `Mixed`（右パネルに「混在」と出す）。
#[derive(Clone, Debug, PartialEq)]
pub enum Mixed<T> {
    Same(T),
    Mixed,
}

impl<T: PartialEq> Mixed<T> {
    pub(crate) fn of(mut it: impl Iterator<Item = T>) -> Self {
        let Some(first) = it.next() else {
            return Mixed::Mixed;
        };
        if it.all(|v| v == first) {
            Mixed::Same(first)
        } else {
            Mixed::Mixed
        }
    }

    pub fn is(&self, v: &T) -> bool {
        matches!(self, Mixed::Same(x) if x == v)
    }
}

/// 選んだ範囲の書式（右パネルに出す値と、道具バーの押された状態）。
#[derive(Clone, Debug, PartialEq)]
pub struct Inspect {
    pub num_fmt: Mixed<String>,
    pub font_name: Mixed<String>,
    /// 文字の大きさ（pt）。
    pub size: Mixed<f32>,
    pub bold: Mixed<bool>,
    pub italic: Mixed<bool>,
    pub underline: Mixed<bool>,
    /// 文字色（None は自動）。
    pub text_color: Mixed<Option<u32>>,
    /// 塗り（None は塗りなし）。
    pub fill: Mixed<Option<u32>>,
    pub h_align: Mixed<HAlign>,
    pub v_align: Mixed<VAlign>,
    pub wrap: Mixed<bool>,
    /// 範囲が結合に重なっているか。
    pub merged: bool,
}

impl Inspect {
    /// 範囲のセルの書式（`fmt` は 0 始まりの行・列で引く）から作る。読むのは先頭から `INSPECT_MAX_CELLS` 個まで。
    pub fn of(rect: &Rect, merges: &[Merge], fmt: impl Fn(usize, usize) -> CellFmt) -> Self {
        let fmts: Vec<CellFmt> = (rect.r0..=rect.r1)
            .flat_map(|r| (rect.c0..=rect.c1).map(move |c| (r, c)))
            .take(INSPECT_MAX_CELLS)
            .map(|(r, c)| fmt(r, c))
            .collect();
        let it = || fmts.iter();
        Self {
            // 大文字小文字の違い（General と general）は同じとみなし、出すのは元の書式コード。
            num_fmt: match Mixed::of(it().map(|f| f.num_fmt.to_ascii_lowercase())) {
                Mixed::Same(_) => Mixed::of(fmts.first().map(|f| f.num_fmt.clone()).into_iter()),
                Mixed::Mixed => Mixed::Mixed,
            },
            font_name: Mixed::of(it().map(|f| f.font_name.clone().unwrap_or_default())),
            size: Mixed::of(it().map(|f| f.size)),
            bold: Mixed::of(it().map(|f| f.bold)),
            italic: Mixed::of(it().map(|f| f.italic)),
            underline: Mixed::of(it().map(|f| f.underline)),
            text_color: Mixed::of(it().map(|f| f.text_color)),
            fill: Mixed::of(it().map(|f| f.fill)),
            h_align: Mixed::of(it().map(|f| f.h_align)),
            v_align: Mixed::of(it().map(|f| f.v_align)),
            wrap: Mixed::of(it().map(|f| f.wrap)),
            merged: merges
                .iter()
                .any(|m| m.r0 <= rect.r1 && rect.r0 <= m.r1 && m.c0 <= rect.c1 && rect.c0 <= m.c1),
        }
    }

    /// 道具バー・右パネルのボタンを押された状態で出すか。
    pub fn pressed(&self, cmd: &FormatCmd) -> bool {
        match cmd {
            FormatCmd::Toggle(Flag::Bold) => self.bold.is(&true),
            FormatCmd::Toggle(Flag::Italic) => self.italic.is(&true),
            FormatCmd::Toggle(Flag::Underline) => self.underline.is(&true),
            FormatCmd::Toggle(Flag::Wrap) => self.wrap.is(&true),
            FormatCmd::NumFmt(k) => {
                matches!(&self.num_fmt, Mixed::Same(s) if s.eq_ignore_ascii_case(k.code()))
            }
            FormatCmd::HAlign(h) => self.h_align.is(h),
            FormatCmd::VAlign(v) => self.v_align.is(v),
            FormatCmd::TextColor(c) => self.text_color.is(c),
            FormatCmd::Fill(c) => self.fill.is(c),
            FormatCmd::MergeToggle => self.merged,
            _ => false,
        }
    }

    /// 入力欄に出す今の値（混在なら None）。
    pub fn field_text(&self, field: Field) -> Option<String> {
        let same = |m: &Mixed<String>| match m {
            Mixed::Same(s) => Some(s.clone()),
            Mixed::Mixed => None,
        };
        match field {
            Field::NumFmt => same(&self.num_fmt),
            Field::FontName => same(&self.font_name),
            Field::FontSize | Field::BarSize => match self.size {
                Mixed::Same(s) if s.fract() == 0.0 => Some(format!("{}", s as i32)),
                Mixed::Same(s) => Some(s.to_string()),
                Mixed::Mixed => None,
            },
            // 幅・高さ・フィルターの欄はセルの書式でない（Book::size_field_text・filter_text）。
            Field::Address
            | Field::ColWidth
            | Field::RowHeight
            | Field::SheetName
            | Field::FilterNum1
            | Field::FilterNum2
            | Field::FilterText
            | Field::FindText
            | Field::FindWith
            | Field::Rule(_)
            | Field::Chart(_)
            | Field::WhatIf(_) => None,
        }
    }
}

/// 太字などの入り切りの項目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    Bold,
    Italic,
    Underline,
    Wrap,
}

/// 数値の形式の主なもの。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumKind {
    General,
    Number,
    Currency,
    Percent,
    Date,
    Time,
}

impl NumKind {
    pub const ALL: [NumKind; 6] = [
        NumKind::General,
        NumKind::Number,
        NumKind::Currency,
        NumKind::Percent,
        NumKind::Date,
        NumKind::Time,
    ];

    pub fn code(self) -> &'static str {
        match self {
            NumKind::General => NUM_FMT_GENERAL,
            NumKind::Number => NUM_FMT_NUMBER,
            NumKind::Currency => NUM_FMT_CURRENCY,
            NumKind::Percent => NUM_FMT_PERCENT,
            NumKind::Date => NUM_FMT_DATE,
            NumKind::Time => NUM_FMT_TIME,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NumKind::General => "標準",
            NumKind::Number => "数値",
            NumKind::Currency => "通貨",
            NumKind::Percent => "%",
            NumKind::Date => "日付",
            NumKind::Time => "時刻",
        }
    }
}

/// 右パネルの入力欄。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// ユーザー定義の書式コード。
    NumFmt,
    FontName,
    FontSize,
    /// 道具の帯の文字の大きさ（`FontSize` と同じ値・当て方で、欄を出す場所だけが違う）。
    BarSize,
    /// 数式バーの左の番地。Enter でそこへ移る（`Book::address_key`）。離れたら移らずに閉じる。
    Address,
    /// 列の幅（文字数）。
    ColWidth,
    /// 行の高さ（pt）。
    RowHeight,
    /// シートの名前（シートタブのダブルクリック。右パネルでなくタブに出す）。
    SheetName,
    /// フィルターの数値の条件（範囲なら下限）・範囲の上限・文字の条件。当てずに欄の状態に書く。
    FilterNum1,
    FilterNum2,
    FilterText,
    /// 検索と置換の欄の検索語・置換後の文字（Enter は次へ。find_replace が扱う）。
    FindText,
    FindWith,
    /// 条件付き書式・入力規則の欄の文字（当てずに欄の状態に書く。当てるのは「追加」「変更」）。
    Rule(RuleField),
    /// 選んだグラフのタイトル・軸のタイトル・データ範囲（当てるのは `Book::set_chart_text`）。
    Chart(crate::chart_edit::ChartField),
    /// 試し書きの何番目の数か（当てても本は変えない）。
    WhatIf(u8),
}

/// 条件付き書式・入力規則の欄の入力欄。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleField {
    CfValue1,
    CfValue2,
    CfRank,
    CfFormula,
    DvValue1,
    DvValue2,
    DvPromptTitle,
    DvPrompt,
    DvErrorTitle,
    DvError,
}

impl RuleField {
    /// 条件付き書式の欄か（でなければ入力規則の欄）。
    pub fn is_cond(self) -> bool {
        matches!(
            self,
            RuleField::CfValue1 | RuleField::CfValue2 | RuleField::CfRank | RuleField::CfFormula
        )
    }
}

/// 開いている入力欄（同時に1つ）。打った文字・IME はセルの編集より先にここへ回す。
#[derive(Clone, Debug, PartialEq)]
pub struct PanelField {
    pub field: Field,
    pub input: LineInput,
    /// 開いたときの文字（同じなら当てない。開いて離れただけで書式を書き換えない）。
    pub orig: String,
}

/// 罫線のボタンで付ける線（右パネルで選ぶ。`style` が None なら罫線を消す）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BorderPick {
    pub style: Option<LineStyle>,
    pub color: u32,
}

impl Default for BorderPick {
    fn default() -> Self {
        Self {
            style: Some(LineStyle::Thin),
            color: 0x000000,
        }
    }
}

/// 右パネルで選べる線の種類（None は罫線なし）。
pub const LINE_STYLES: [(Option<LineStyle>, &str); 6] = [
    (Some(LineStyle::Thin), "細線"),
    (Some(LineStyle::Medium), "中線"),
    (Some(LineStyle::Thick), "太線"),
    (Some(LineStyle::Double), "二重線"),
    (Some(LineStyle::Dotted), "点線"),
    (None, "なし"),
];

/// 罫線を付ける場所と名前。
pub const BORDER_TARGETS: [(BorderTarget, &str); 6] = [
    (BorderTarget::Outline, "外枠"),
    (BorderTarget::All, "格子"),
    (BorderTarget::Top, "上"),
    (BorderTarget::Bottom, "下"),
    (BorderTarget::Left, "左"),
    (BorderTarget::Right, "右"),
];

/// 色の見本（文字色・塗り・罫線の色）。
// shortcut: 色は決まった見本だけ（任意の色を選ぶ部品は ppew-ui に無い）。要るようになったら色の入力欄を足す。
pub const SWATCHES: [u32; 10] = [
    0x000000, 0xFFFFFF, 0x808080, 0xFF0000, 0xFFC000, 0xFFFF00, 0x00B050, 0x00B0F0, 0x0070C0,
    0x7030A0,
];

/// 道具バーの文字色・塗りのボタンで付ける色（Excel の既定と同じ赤・黄）。
pub const TOOLBAR_TEXT_COLOR: u32 = 0xFF0000;
pub const TOOLBAR_FILL: u32 = 0xFFFF00;

/// 文字の大きさ（pt）を 1 上げ下げする（Excel の 1〜409 の外へは出ない）。
pub fn step_size(size: f32, up: bool) -> Option<i32> {
    // 10.5pt のような半端な大きさは、すぐ上・下の整数へ。
    let next = if up {
        size.floor() as i32 + 1
    } else {
        size.ceil() as i32 - 1
    };
    (1..=409).contains(&next).then_some(next)
}

/// 表示形式の小数の桁を 1 増やす・減らした書式コード。日付・時刻・文字列や、数字の位置が無い形式は `None`。
pub fn step_decimals(code: &str, up: bool) -> Option<String> {
    if code.eq_ignore_ascii_case("general") {
        return Some(if up { "0.0" } else { "0" }.to_string());
    }
    // 引用符・[..]・エスケープの中は字面なので触らない。区分（;）ごとに数字の位置を探す。
    let chars: Vec<char> = code.chars().collect();
    let (mut quoted, mut bracket, mut skip) = (false, false, false);
    // 区分ごとの（最後の数字の位置、小数点の位置）。
    let mut sections = vec![(None::<usize>, None::<usize>)];
    for (i, &c) in chars.iter().enumerate() {
        if std::mem::take(&mut skip) {
            continue;
        }
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '[' => bracket = true,
            ']' => bracket = false,
            _ if bracket => {}
            '\\' | '_' | '*' => skip = true,
            'y' | 'Y' | 'd' | 'D' | 'h' | 'H' | 'm' | 'M' | 's' | 'S' | '@' => return None,
            ';' => sections.push((None, None)),
            '0' | '#' | '?' | '.' => {
                if let Some(s) = sections.last_mut() {
                    // 指数部（E+00）の数字は小数の桁ではない。
                    let exponent = chars[..i]
                        .iter()
                        .rev()
                        .find(|c| !matches!(c, '0' | '#' | '?' | '+' | '-'))
                        .is_some_and(|c| matches!(c, 'E' | 'e'));
                    if c == '.' {
                        s.1 = Some(i);
                    } else if !exponent {
                        s.0 = Some(i);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = chars.clone();
    let mut changed = false;
    // 後ろの区分から直すと、前の区分の位置がずれない。
    for &(digit, dot) in sections.iter().rev() {
        let Some(last) = digit else { continue };
        match (up, dot) {
            (true, Some(d)) => out.insert(last.max(d) + 1, '0'),
            (true, None) => {
                out.splice(last + 1..last + 1, ['.', '0']);
            }
            (false, Some(d)) if last > d => {
                out.remove(last);
                if last == d + 1 {
                    out.remove(d);
                }
            }
            (false, _) => continue,
        }
        changed = true;
    }
    changed.then(|| out.into_iter().collect())
}

/// 合計の式。上に数値が続いていればその範囲、無ければ左。どちらも無ければ引数が空の式。
pub fn sum_formula(src: &dyn crate::grid::CellSource, row: usize, col: usize) -> String {
    let number = |r, c| src.number(r, c).is_some();
    let name = |r: usize, c| format!("{}{}", crate::grid::col_name(c), r + 1);
    let up = (0..row).rev().take_while(|&r| number(r, col)).last();
    if let Some(from) = up {
        return format!("=SUM({}:{})", name(from, col), name(row - 1, col));
    }
    let left = (0..col).rev().take_while(|&c| number(row, c)).last();
    match left {
        Some(from) => format!("=SUM({}:{})", name(row, from), name(row, col - 1)),
        None => "=SUM(".to_string(),
    }
}

#[cfg(test)]
mod step_tests {
    use super::*;

    #[test]
    fn decimals_step_each_section_and_leave_text_alone() {
        let f = |c, up| step_decimals(c, up);
        assert_eq!(f("General", true).as_deref(), Some("0.0"));
        assert_eq!(f("0", true).as_deref(), Some("0.0"));
        assert_eq!(f("#,##0.00", false).as_deref(), Some("#,##0.0"));
        assert_eq!(f("0.0%", false).as_deref(), Some("0%"));
        assert_eq!(f("0", false), None);
        assert_eq!(
            f("\"¥\"#,##0;[Red]-\"¥\"#,##0", true).as_deref(),
            Some("\"¥\"#,##0.0;[Red]-\"¥\"#,##0.0")
        );
        assert_eq!(f("0.00E+00", true).as_deref(), Some("0.000E+00"));
        assert_eq!(f("yyyy/m/d", true), None);
        assert_eq!(f("@", true), None);
    }

    #[test]
    fn size_steps_by_one_point_within_limits() {
        assert_eq!(step_size(11.0, true), Some(12));
        assert_eq!(step_size(11.0, false), Some(10));
        assert_eq!(step_size(10.5, true), Some(11));
        assert_eq!(step_size(10.5, false), Some(10));
        assert_eq!(step_size(1.0, false), None);
        assert_eq!(step_size(409.0, true), None);
    }

    #[test]
    fn auto_sum_goes_below_or_right_and_never_overwrites() {
        let mut b = crate::sheet_view::new_book().unwrap();
        let vp = (800.0, 600.0);
        let select = |b: &mut crate::sheet_view::Book, to: (usize, usize)| {
            b.sel.collapse();
            b.sel.start_drag((1, 1));
            b.state.sel = to;
        };
        let text =
            |b: &crate::sheet_view::Book| b.edit.as_ref().map(|e| e.input.text().to_string());
        select(&mut b, (1, 3));
        b.auto_sum(vp);
        assert_eq!(
            (b.state.sel, text(&b).as_deref()),
            ((1, 4), Some("=SUM(B2:D2)"))
        );
        b.cancel_edit();
        select(&mut b, (3, 1));
        b.auto_sum(vp);
        assert_eq!(
            (b.state.sel, text(&b).as_deref()),
            ((4, 1), Some("=SUM(B2:B4)"))
        );
        assert!(b.commit_edit());
        select(&mut b, (3, 1));
        b.auto_sum(vp);
        assert!(b.edit.is_none(), "値のあるセルには入れない");
        assert!(b.notice.is_some());
    }

    #[test]
    fn sum_takes_numbers_above_then_left() {
        let src = crate::grid::DemoSource::new(20, 5);
        assert_eq!(sum_formula(&src, 0, 0), "=SUM(");
        let below = sum_formula(&src, 3, 0);
        assert!(
            below.starts_with("=SUM(A") && below.ends_with(":A3)"),
            "{below}"
        );
    }
}

/// 書式の名前つきの操作（道具バー・右パネル。コマンド検索に同じ名前で登録する）。
#[derive(Clone, Debug, PartialEq)]
pub enum FormatCmd {
    /// 範囲の全部が入なら切、それ以外（混在を含む）は入（Excel と同じ）。
    Toggle(Flag),
    NumFmt(NumKind),
    /// ユーザー定義の書式コード。
    NumCode(String),
    FontName(String),
    FontSize(i32),
    TextColor(Option<u32>),
    Fill(Option<u32>),
    HAlign(HAlign),
    VAlign(VAlign),
    /// 右パネルで選んだ線（`BorderPick`）を付ける。
    Border(BorderTarget),
    Merge,
    Unmerge,
    /// 道具バーの「結合」: 結合に重なっていれば解除、無ければ結合。
    MergeToggle,
}

impl FormatCmd {
    /// 操作の名前（コマンド検索に出す名前）。
    pub fn name(&self) -> &'static str {
        match self {
            FormatCmd::Toggle(Flag::Bold) => "太字",
            FormatCmd::Toggle(Flag::Italic) => "斜体",
            FormatCmd::Toggle(Flag::Underline) => "下線",
            FormatCmd::Toggle(Flag::Wrap) => "折り返して全体を表示",
            FormatCmd::NumFmt(k) => match k {
                NumKind::General => "数値の形式: 標準",
                NumKind::Number => "数値の形式: 数値",
                NumKind::Currency => "数値の形式: 通貨",
                NumKind::Percent => "数値の形式: パーセント",
                NumKind::Date => "数値の形式: 日付",
                NumKind::Time => "数値の形式: 時刻",
            },
            FormatCmd::NumCode(_) => "数値の形式: ユーザー定義",
            FormatCmd::FontName(_) => "フォント名",
            FormatCmd::FontSize(_) => "文字の大きさ",
            FormatCmd::TextColor(None) => "文字色: 自動",
            FormatCmd::TextColor(Some(_)) => "文字色",
            FormatCmd::Fill(None) => "塗りなし",
            FormatCmd::Fill(Some(_)) => "塗りつぶしの色",
            FormatCmd::HAlign(h) => match h {
                HAlign::General => "横の配置: 標準",
                HAlign::Left => "左揃え",
                HAlign::Center => "中央揃え",
                HAlign::Right => "右揃え",
            },
            FormatCmd::VAlign(v) => match v {
                VAlign::Top => "上揃え",
                VAlign::Center => "上下中央揃え",
                VAlign::Bottom => "下揃え",
            },
            FormatCmd::Border(t) => match t {
                BorderTarget::Outline => "罫線: 外枠",
                BorderTarget::All => "罫線: 格子",
                BorderTarget::Top => "罫線: 上",
                BorderTarget::Bottom => "罫線: 下",
                BorderTarget::Left => "罫線: 左",
                BorderTarget::Right => "罫線: 右",
            },
            FormatCmd::Merge => "セルを結合",
            FormatCmd::Unmerge => "セルの結合を解除",
            FormatCmd::MergeToggle => "セルの結合の切り替え",
        }
    }

    /// 使えるか（結合は2セル以上、解除は結合に重なるときだけ）。
    pub fn enabled(&self, rect: &Rect, ins: &Inspect) -> bool {
        match self {
            FormatCmd::Merge => !rect.is_single(),
            FormatCmd::Unmerge => ins.merged,
            FormatCmd::MergeToggle => ins.merged || !rect.is_single(),
            _ => true,
        }
    }

    /// 範囲（0 始まり）に当てる操作。
    pub fn edit(&self, sheet: usize, rect: &Rect, ins: &Inspect, pick: BorderPick) -> Edit {
        let sheet = sheet as u32;
        let range = cell_range(rect);
        let toggle = |m: &Mixed<bool>| Some(!m.is(&true));
        let ch = match self {
            FormatCmd::Merge => return Edit::Merge { sheet, range },
            FormatCmd::Unmerge => return Edit::Unmerge { sheet, range },
            FormatCmd::MergeToggle if ins.merged => return Edit::Unmerge { sheet, range },
            FormatCmd::MergeToggle => return Edit::Merge { sheet, range },
            FormatCmd::Toggle(Flag::Bold) => FormatChange {
                bold: toggle(&ins.bold),
                ..FormatChange::default()
            },
            FormatCmd::Toggle(Flag::Italic) => FormatChange {
                italic: toggle(&ins.italic),
                ..FormatChange::default()
            },
            FormatCmd::Toggle(Flag::Underline) => FormatChange {
                underline: toggle(&ins.underline),
                ..FormatChange::default()
            },
            FormatCmd::Toggle(Flag::Wrap) => FormatChange {
                wrap: toggle(&ins.wrap),
                ..FormatChange::default()
            },
            FormatCmd::NumFmt(k) => FormatChange {
                num_fmt: Some(k.code().to_string()),
                ..FormatChange::default()
            },
            FormatCmd::NumCode(s) => FormatChange {
                num_fmt: Some(s.clone()),
                ..FormatChange::default()
            },
            FormatCmd::FontName(s) => FormatChange {
                font_name: Some(s.clone()),
                ..FormatChange::default()
            },
            FormatCmd::FontSize(n) => FormatChange {
                size: Some(*n),
                ..FormatChange::default()
            },
            FormatCmd::TextColor(c) => FormatChange {
                text_color: Some(*c),
                ..FormatChange::default()
            },
            FormatCmd::Fill(c) => FormatChange {
                fill: Some(*c),
                ..FormatChange::default()
            },
            FormatCmd::HAlign(h) => FormatChange {
                h_align: Some(*h),
                ..FormatChange::default()
            },
            FormatCmd::VAlign(v) => FormatChange {
                v_align: Some(*v),
                ..FormatChange::default()
            },
            FormatCmd::Border(t) => FormatChange {
                border: Some(BorderChange {
                    target: *t,
                    line: pick.style.map(|s| (s, pick.color)),
                }),
                ..FormatChange::default()
            },
        };
        Edit::SetFormat {
            sheet,
            range,
            change: ch,
        }
    }
}

/// 選択範囲（0 始まり）→ ppew-sml の範囲（1 始まり・両端を含む）。
pub fn cell_range(r: &Rect) -> CellRange {
    let n = |v: usize| i32::try_from(v + 1).unwrap_or(i32::MAX);
    (n(r.r0), n(r.c0), n(r.r1), n(r.c1))
}

/// 入力欄の文字 → 操作。読めなければ理由（通知に出す）。空なら None（何もせず閉じる）。
/// 値の範囲（文字数・1〜409）は ppew-sml が確かめて断る。
pub fn field_cmd(field: Field, text: &str) -> Result<Option<FormatCmd>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    Ok(Some(match field {
        Field::NumFmt => FormatCmd::NumCode(t.to_string()),
        Field::FontName => FormatCmd::FontName(t.to_string()),
        Field::FontSize | Field::BarSize => FormatCmd::FontSize(
            half_width(t)
                .parse()
                .map_err(|_| "文字の大きさは1〜409の整数にしてください".to_string())?,
        ),
        // 幅・高さは structure::field_cmd。
        Field::Address
        | Field::ColWidth
        | Field::RowHeight
        | Field::SheetName
        | Field::FilterNum1
        | Field::FilterNum2
        | Field::FilterText
        | Field::FindText
        | Field::FindWith
        | Field::Rule(_)
        | Field::Chart(_)
        | Field::WhatIf(_) => return Ok(None),
    }))
}

/// 日本語入力のままの全角の英数字・記号を半角に。
fn half_width(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '！'..='～' => char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// 右パネルの本体（AC-027: 選んだ物の設定だけを出す）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelKind {
    /// グラフの欄だけ。
    Chart,
    /// ピボットの欄だけ。
    Pivot,
    /// セルの書式・行と列・枠の固定・並べ替え・規則。
    Cell,
}

/// 右パネルに出す欄。検索・フィルター・条件付き書式・入力規則は開いた間だけ（自分で開いた道具なので
/// ピボットの上でも出す。グラフはセルを対象にしないので出さない）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelPlan {
    /// 本体（閲覧モードでピボットの外なら None）。
    pub kind: Option<PanelKind>,
    pub find: bool,
    pub filter: bool,
    pub cond: bool,
    pub valid: bool,
}

/// セルの書式の欄か（コマンド検索で開いたら、グラフ・ピボットを選んでいてもセルの欄を出す）。
fn is_cell_field(f: Field) -> bool {
    matches!(
        f,
        Field::NumFmt | Field::FontName | Field::FontSize | Field::ColWidth | Field::RowHeight
    )
}

impl Book {
    /// 右パネルに出す欄（main.rs の `format_panel` はこれに従って並べるだけ）。
    pub fn panel_plan(&self) -> PanelPlan {
        let find = self.find.open;
        let pivot = self.pivot_here().is_some();
        if self.reader {
            return PanelPlan {
                kind: pivot.then_some(PanelKind::Pivot),
                find,
                filter: false,
                cond: false,
                valid: false,
            };
        }
        let cell_field = self.field.as_ref().is_some_and(|f| is_cell_field(f.field));
        let kind = if cell_field {
            PanelKind::Cell
        } else if self.chart_index().is_some() {
            PanelKind::Chart
        } else if pivot {
            PanelKind::Pivot
        } else {
            PanelKind::Cell
        };
        let cells = kind != PanelKind::Chart;
        PanelPlan {
            kind: Some(kind),
            find,
            filter: cells && self.filter.is_some(),
            cond: cells && self.cond.open,
            valid: cells && self.valid.open,
        }
    }

    /// 選んだ範囲の書式（編集できない本では None）。
    pub fn inspect(&self) -> Option<Inspect> {
        let doc = self.doc.as_ref()?;
        let rect = self.sel.rect(self.state.sel);
        let sheet = self.active as u32;
        Some(Inspect::of(&rect, self.src().merges(), |r, c| {
            doc.wb.cell_style(sheet, r as u32, c as u32)
        }))
    }

    /// 書式の操作を選んだ範囲に当てる。編集中なら先に確定する（確定できなければ当てない）。
    /// 断られたら文言を通知に出して false。当てたら表示中のシートを全部描き直す。
    pub fn run_format(&mut self, cmd: &FormatCmd) -> bool {
        if !self.cells_in_reach() {
            self.notice = Some(crate::command_palette::OBJECT_SELECTED.into());
            return false;
        }
        let Some(ins) = self.inspect() else {
            return false;
        };
        if !self.commit_edit() {
            return false;
        }
        let rect = self.sel.rect(self.state.sel);
        if !cmd.enabled(&rect, &ins) {
            return false;
        }
        let edit = cmd.edit(self.active, &rect, &ins, self.border_pick);
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.apply(edit) {
            Ok(a) => {
                self.note_applied(&a);
                // Applied.cells は中身のあるセルだけなので、シートごと作り直す。
                self.changed(&a.warnings);
                true
            }
            Err(msg) => {
                self.notice = Some(msg);
                false
            }
        }
    }

    /// 右パネルの入力欄を開く（今の値を入れて。混在なら空）。セルの編集は先に確定する。
    pub fn open_field(&mut self, field: Field) {
        // 番地は移動だけなので、書式を読めないとき（グラフの選択・閲覧）でも開ける。
        let ins = self.inspect();
        if ins.is_none() && field != Field::Address {
            return;
        }
        if self.field.as_ref().is_some_and(|f| f.field == field) {
            return;
        }
        self.leave_field();
        if !self.commit_edit() {
            return;
        }
        if !self.field_enabled(field) {
            return;
        }
        let orig = match ins {
            _ if field == Field::Address => name_box(&self.sel.rect(self.state.sel)),
            Some(ins) => self.field_text(field, &ins).unwrap_or_default(),
            None => return,
        };
        // 開いた時は全部を選ぶ（打てばそのまま置き換わる）。
        let mut input = LineInput::new(orig.clone());
        input.select_all();
        self.field = Some(PanelField { field, input, orig });
    }

    /// 番地の欄の Enter: 打った番地・範囲へ移る。読めない・表の外なら知らせて欄は開いたまま。
    /// 扱ったら true。変換中は IME に任せる。
    pub fn address_key(&mut self, key: &str, vp: (f32, f32)) -> bool {
        let Some(f) = self.field.as_ref().filter(|f| f.field == Field::Address) else {
            return false;
        };
        if key != "enter" || f.input.is_composing() {
            return false;
        }
        let text = half_width(&f.input.committed());
        if text.trim().is_empty() {
            self.field = None;
            return true;
        }
        let Some(r) = whole_ref(&text).filter(|r| r.sheet.is_none()) else {
            self.notice = Some("番地が読めません（例: A5、A1:C3）".into());
            return true;
        };
        let end = r.b.unwrap_or(r.a);
        let a = (r.a.row.min(end.row), r.a.col.min(end.col));
        let z = (r.a.row.max(end.row), r.a.col.max(end.col));
        // 出している表より先なら延ばす（番地は whole_ref がシートの大きさの中と確かめている）。
        if (z.0 >= self.src().rows() || z.1 >= self.src().cols()) && !self.grow_to(z) {
            self.notice = Some("その番地は表の外です".into());
            return true;
        }
        self.field = None;
        self.chart_sel = None;
        self.sel.collapse();
        let fz = self.panes();
        let src = &*self.sheets[self.active].1;
        self.state.select(a.0, a.1, src, vp, fz);
        if a != z {
            self.sel.set_end(z);
        }
        true
    }

    /// 入力欄の値を当てる。当てたか空なら閉じ、読めない・断られたら通知を出して開いたまま。
    pub fn commit_field(&mut self) {
        let Some(f) = &self.field else {
            return;
        };
        let text = f.input.committed();
        // 番地は Enter（address_key）でだけ移る。ほかで離れたら閉じるだけ。
        if text == f.orig || f.field == Field::Address {
            self.field = None;
            return;
        }
        let done = match f.field {
            Field::ColWidth | Field::RowHeight => match structure::field_cmd(f.field, &text) {
                Ok(None) => true,
                Ok(Some(cmd)) => self.run_structure(&cmd),
                Err(msg) => {
                    self.notice = Some(msg);
                    false
                }
            },
            Field::SheetName => self.rename_active(text),
            Field::FilterNum1 | Field::FilterNum2 | Field::FilterText => {
                self.set_filter_text(f.field, text)
            }
            Field::FindText | Field::FindWith => {
                self.set_find_text(f.field, text);
                true
            }
            Field::Rule(r) => self.set_rule_text(r, text),
            Field::Chart(c) => self.set_chart_text(c, text),
            Field::WhatIf(i) => self.set_whatif_text(i.into(), &text),
            _ => match field_cmd(f.field, &text) {
                Ok(None) => true,
                Ok(Some(cmd)) => self.run_format(&cmd),
                Err(msg) => {
                    self.notice = Some(msg);
                    false
                }
            },
        };
        if done {
            self.field = None;
        }
    }

    /// 入力欄に出す今の値（混在なら None）。
    pub fn field_text(&self, field: Field, ins: &Inspect) -> Option<String> {
        match field {
            Field::ColWidth | Field::RowHeight => self.size_field_text(field),
            Field::FilterNum1 | Field::FilterNum2 | Field::FilterText => self.filter_text(field),
            Field::FindText | Field::FindWith => Some(self.find_text(field)),
            Field::Rule(r) => self.rule_text(r),
            Field::Chart(c) => self.chart_text(c),
            Field::WhatIf(i) => self.whatif_text(i.into()),
            _ => ins.field_text(field),
        }
    }

    /// 入力欄を使えるか（幅は行全体・全体の選択では使えない。高さは列全体・全体の選択では使えない）。
    pub fn field_enabled(&self, field: Field) -> bool {
        let w = self.sel.whole;
        match field {
            Field::ColWidth => structure::StructCmd::ColWidth(0.0).enabled(w),
            Field::RowHeight => structure::StructCmd::RowHeight(0.0).enabled(w),
            Field::FilterNum1 | Field::FilterNum2 | Field::FilterText => {
                self.filter_text(field).is_some()
            }
            Field::Rule(r) => self.rule_text(r).is_some(),
            Field::Chart(c) => self.chart_text(c).is_some(),
            Field::WhatIf(i) => self.whatif_text(i.into()).is_some(),
            _ => true,
        }
    }

    /// 入力欄から離れる（表を押した・別の欄を開いた）: 当ててから閉じる（断られても閉じる。理由は通知に残る）。
    pub fn leave_field(&mut self) {
        self.commit_field();
        self.field = None;
    }

    /// 入力欄が開いているときのキー。扱ったら true（文字そのものは入力の経路へ）。変換中は IME に任せる。
    pub fn field_key(&mut self, key: &str, shift: bool) -> bool {
        let Some(f) = &mut self.field else {
            return false;
        };
        if f.input.is_composing() {
            return false;
        }
        match key {
            // フィルターの条件の欄の Enter は「適用」と同じ（Excel の OK）。
            "enter"
                if matches!(
                    f.field,
                    Field::FilterNum1 | Field::FilterNum2 | Field::FilterText
                ) =>
            {
                self.apply_filter(false);
            }
            "enter" => self.commit_field(),
            "escape" => self.field = None,
            "backspace" => f.input.backspace(),
            "delete" => f.input.delete(),
            k @ ("left" | "right" | "home" | "end") => f.input.move_key(k, shift),
            _ => return false,
        }
        true
    }

    /// 文字を受けている入力（コマンド検索、右パネルの欄、編集中のセルの順）。IME の問い合わせに使う。
    pub fn active_input_mut(&mut self) -> Option<&mut LineInput> {
        if let Some(p) = &mut self.palette {
            return Some(&mut p.input);
        }
        match &mut self.field {
            Some(f) => Some(&mut f.input),
            None => self.edit.as_mut().map(|e| &mut e.input),
        }
    }

    /// `active_input_mut` の読むだけの形（IME の問い合わせに使う）。
    pub fn active_input(&self) -> Option<&LineInput> {
        if let Some(p) = &self.palette {
            return Some(&p.input);
        }
        match &self.field {
            Some(f) => Some(&f.input),
            None => self.edit.as_ref().map(|e| &e.input),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{CellSource, HDR_H, HDR_W};
    use crate::sheet_view::load;
    use std::path::Path;

    fn book(name: &str) -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) =
            load(&dir.join("../../tests/fixtures").join(name)).unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        Book::from_parts(sheets, &w, f, prints, Some(doc)).unwrap_or_else(|| panic!("開けるはず"))
    }

    const VP: (f32, f32) = (800.0, 600.0);

    /// `a` から `b`（0 始まり）までを選ぶ。
    fn select(b: &mut Book, a: (usize, usize), z: (usize, usize)) {
        b.sel.collapse();
        b.state.sel = a;
        if a != z {
            b.sel.extend_from(a);
            b.state.sel = z;
        }
    }

    fn rect(r0: usize, c0: usize, r1: usize, c1: usize) -> Rect {
        Rect { r0, c0, r1, c1 }
    }

    #[test]
    fn format_edit_range_is_one_based_inclusive() {
        assert_eq!(cell_range(&rect(2, 1, 4, 3)), (3, 2, 5, 4));
        assert_eq!(cell_range(&rect(0, 0, 0, 0)), (1, 1, 1, 1));
    }

    #[test]
    fn format_edit_builds_named_operations() {
        let r = rect(1, 2, 3, 4);
        let plain = Inspect::of(&r, &[], |_, _| CellFmt::default());
        let pick = BorderPick::default();
        let set = |change| Edit::SetFormat {
            sheet: 1,
            range: (2, 3, 4, 5),
            change,
        };
        assert_eq!(
            FormatCmd::Toggle(Flag::Bold).edit(1, &r, &plain, pick),
            set(FormatChange {
                bold: Some(true),
                ..FormatChange::default()
            })
        );
        // 全部太字なら外す。混在なら付ける（Excel と同じ）。
        let bold = Inspect::of(&r, &[], |_, _| CellFmt {
            bold: true,
            ..CellFmt::default()
        });
        assert_eq!(
            FormatCmd::Toggle(Flag::Bold).edit(1, &r, &bold, pick),
            set(FormatChange {
                bold: Some(false),
                ..FormatChange::default()
            })
        );
        let mixed = Inspect::of(&r, &[], |row, _| CellFmt {
            italic: row == 1,
            underline: row == 1,
            wrap: row == 1,
            ..CellFmt::default()
        });
        for (cmd, want) in [
            (
                Flag::Italic,
                FormatChange {
                    italic: Some(true),
                    ..FormatChange::default()
                },
            ),
            (
                Flag::Underline,
                FormatChange {
                    underline: Some(true),
                    ..FormatChange::default()
                },
            ),
            (
                Flag::Wrap,
                FormatChange {
                    wrap: Some(true),
                    ..FormatChange::default()
                },
            ),
        ] {
            assert_eq!(FormatCmd::Toggle(cmd).edit(1, &r, &mixed, pick), set(want));
        }
        assert_eq!(
            FormatCmd::NumFmt(NumKind::Percent).edit(1, &r, &plain, pick),
            set(FormatChange {
                num_fmt: Some(NUM_FMT_PERCENT.into()),
                ..FormatChange::default()
            })
        );
        assert_eq!(
            FormatCmd::Fill(None).edit(1, &r, &plain, pick),
            set(FormatChange {
                fill: Some(None),
                ..FormatChange::default()
            })
        );
        assert_eq!(
            FormatCmd::TextColor(Some(0xFF0000)).edit(1, &r, &plain, pick),
            set(FormatChange {
                text_color: Some(Some(0xFF0000)),
                ..FormatChange::default()
            })
        );
        assert_eq!(
            FormatCmd::HAlign(HAlign::Center).edit(1, &r, &plain, pick),
            set(FormatChange {
                h_align: Some(HAlign::Center),
                ..FormatChange::default()
            })
        );
        assert_eq!(
            FormatCmd::VAlign(VAlign::Top).edit(1, &r, &plain, pick),
            set(FormatChange {
                v_align: Some(VAlign::Top),
                ..FormatChange::default()
            })
        );
        assert_eq!(
            FormatCmd::FontSize(14).edit(1, &r, &plain, pick),
            set(FormatChange {
                size: Some(14),
                ..FormatChange::default()
            })
        );
        assert_eq!(
            FormatCmd::FontName("Arial".into()).edit(1, &r, &plain, pick),
            set(FormatChange {
                font_name: Some("Arial".into()),
                ..FormatChange::default()
            })
        );
        assert_eq!(
            FormatCmd::NumCode("0.0".into()).edit(1, &r, &plain, pick),
            set(FormatChange {
                num_fmt: Some("0.0".into()),
                ..FormatChange::default()
            })
        );
        let red = BorderPick {
            style: Some(LineStyle::Double),
            color: 0xFF0000,
        };
        assert_eq!(
            FormatCmd::Border(BorderTarget::Outline).edit(1, &r, &plain, red),
            set(FormatChange {
                border: Some(BorderChange {
                    target: BorderTarget::Outline,
                    line: Some((LineStyle::Double, 0xFF0000)),
                }),
                ..FormatChange::default()
            })
        );
        let none = BorderPick { style: None, ..red };
        assert_eq!(
            FormatCmd::Border(BorderTarget::All).edit(1, &r, &plain, none),
            set(FormatChange {
                border: Some(BorderChange {
                    target: BorderTarget::All,
                    line: None,
                }),
                ..FormatChange::default()
            })
        );
        // 結合: 道具バーは重なっていれば解除。
        let m = Edit::Merge {
            sheet: 1,
            range: (2, 3, 4, 5),
        };
        let u = Edit::Unmerge {
            sheet: 1,
            range: (2, 3, 4, 5),
        };
        assert_eq!(FormatCmd::Merge.edit(1, &r, &plain, pick), m);
        assert_eq!(FormatCmd::Unmerge.edit(1, &r, &plain, pick), u);
        assert_eq!(FormatCmd::MergeToggle.edit(1, &r, &plain, pick), m);
        let merged = Inspect {
            merged: true,
            ..plain.clone()
        };
        assert_eq!(FormatCmd::MergeToggle.edit(1, &r, &merged, pick), u);
    }

    #[test]
    fn format_edit_names_are_unique() {
        let mut cmds = vec![
            FormatCmd::Toggle(Flag::Bold),
            FormatCmd::Toggle(Flag::Italic),
            FormatCmd::Toggle(Flag::Underline),
            FormatCmd::Toggle(Flag::Wrap),
            FormatCmd::NumCode(String::new()),
            FormatCmd::FontName(String::new()),
            FormatCmd::FontSize(0),
            FormatCmd::TextColor(None),
            FormatCmd::TextColor(Some(0)),
            FormatCmd::Fill(None),
            FormatCmd::Fill(Some(0)),
            FormatCmd::VAlign(VAlign::Top),
            FormatCmd::VAlign(VAlign::Center),
            FormatCmd::VAlign(VAlign::Bottom),
            FormatCmd::Merge,
            FormatCmd::Unmerge,
            FormatCmd::MergeToggle,
        ];
        cmds.extend(NumKind::ALL.map(FormatCmd::NumFmt));
        cmds.extend(
            [HAlign::General, HAlign::Left, HAlign::Center, HAlign::Right].map(FormatCmd::HAlign),
        );
        cmds.extend(BORDER_TARGETS.map(|(t, _)| FormatCmd::Border(t)));
        let mut names: Vec<_> = cmds.iter().map(FormatCmd::name).collect();
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n);
    }

    #[test]
    fn format_edit_merge_enabled_only_when_meaningful() {
        let one = rect(0, 0, 0, 0);
        let two = rect(0, 0, 0, 1);
        let plain = Inspect::of(&one, &[], |_, _| CellFmt::default());
        let merged = Inspect {
            merged: true,
            ..plain.clone()
        };
        assert!(!FormatCmd::Merge.enabled(&one, &plain));
        assert!(FormatCmd::Merge.enabled(&two, &plain));
        assert!(!FormatCmd::Unmerge.enabled(&two, &plain));
        assert!(FormatCmd::Unmerge.enabled(&one, &merged));
        assert!(!FormatCmd::MergeToggle.enabled(&one, &plain));
        assert!(FormatCmd::MergeToggle.enabled(&one, &merged));
        assert!(FormatCmd::MergeToggle.enabled(&two, &plain));
        assert!(FormatCmd::Toggle(Flag::Bold).enabled(&one, &plain));
    }

    #[test]
    fn format_edit_field_text_parses() {
        assert_eq!(field_cmd(Field::FontSize, "  "), Ok(None));
        assert_eq!(
            field_cmd(Field::FontSize, " 14 "),
            Ok(Some(FormatCmd::FontSize(14)))
        );
        assert_eq!(
            field_cmd(Field::FontSize, "10.5"),
            Err("文字の大きさは1〜409の整数にしてください".into())
        );
        assert_eq!(
            field_cmd(Field::FontName, " Arial "),
            Ok(Some(FormatCmd::FontName("Arial".into())))
        );
        assert_eq!(
            field_cmd(Field::NumFmt, "0.000"),
            Ok(Some(FormatCmd::NumCode("0.000".into())))
        );
    }

    #[test]
    fn inspector_mixed_and_same() {
        let r = rect(0, 0, 1, 1);
        let ins = Inspect::of(&r, &[], |row, col| CellFmt {
            bold: true,
            italic: row == 0,
            fill: (col == 0).then_some(0xFF0000),
            num_fmt: if row == 0 { "General" } else { "general" }.into(),
            size: if col == 0 { 11.0 } else { 12.0 },
            ..CellFmt::default()
        });
        assert_eq!(ins.bold, Mixed::Same(true));
        assert_eq!(ins.italic, Mixed::Mixed);
        assert_eq!(ins.fill, Mixed::Mixed);
        assert_eq!(ins.num_fmt, Mixed::Same("General".into()));
        assert_eq!(ins.size, Mixed::Mixed);
        assert_eq!(ins.text_color, Mixed::Same(None));
        assert!(ins.pressed(&FormatCmd::Toggle(Flag::Bold)));
        assert!(!ins.pressed(&FormatCmd::Toggle(Flag::Italic)));
        assert!(ins.pressed(&FormatCmd::NumFmt(NumKind::General)));
        assert!(!ins.pressed(&FormatCmd::NumFmt(NumKind::Number)));
        assert!(!ins.pressed(&FormatCmd::Fill(None)));
        assert!(ins.pressed(&FormatCmd::TextColor(None)));
        assert!(ins.pressed(&FormatCmd::HAlign(HAlign::General)));
        assert!(!ins.pressed(&FormatCmd::HAlign(HAlign::Left)));
        assert!(ins.pressed(&FormatCmd::VAlign(VAlign::Bottom)));
        assert!(!ins.pressed(&FormatCmd::Toggle(Flag::Wrap)));
        assert!(!ins.pressed(&FormatCmd::MergeToggle));
        assert!(!ins.pressed(&FormatCmd::Merge));
        assert_eq!(ins.field_text(Field::FontSize), None, "混在");
        assert_eq!(ins.field_text(Field::NumFmt), Some("General".into()));
        let one = Inspect::of(&rect(0, 0, 0, 0), &[], |_, _| CellFmt {
            size: 10.5,
            font_name: Some("Arial".into()),
            ..CellFmt::default()
        });
        assert_eq!(one.field_text(Field::FontSize), Some("10.5".into()));
        assert_eq!(one.field_text(Field::FontName), Some("Arial".into()));
        let one = Inspect::of(&rect(0, 0, 0, 0), &[], |_, _| CellFmt::default());
        assert_eq!(one.field_text(Field::FontSize), Some("11".into()));
        assert_eq!(one.field_text(Field::FontName), Some(String::new()));
    }

    #[test]
    fn inspector_merged_when_range_overlaps() {
        let m = [Merge {
            r0: 2,
            c0: 2,
            r1: 3,
            c1: 3,
        }];
        let f = |_, _| CellFmt::default();
        assert!(Inspect::of(&rect(3, 3, 3, 3), &m, f).merged);
        assert!(Inspect::of(&rect(0, 0, 2, 2), &m, f).merged);
        assert!(!Inspect::of(&rect(0, 0, 1, 5), &m, f).merged);
        assert!(!Inspect::of(&rect(4, 0, 9, 9), &m, f).merged);
        assert!(!Inspect::of(&rect(0, 4, 9, 9), &m, f).merged);
        assert!(!Inspect::of(&rect(0, 0, 9, 1), &m, f).merged);
        assert!(Inspect::of(&rect(0, 0, 9, 9), &m, f).merged);
    }

    #[test]
    fn inspector_reads_at_most_the_cap() {
        let n = std::cell::Cell::new(0);
        let _ = Inspect::of(&rect(0, 0, 9_999, 1), &[], |_, _| {
            n.set(n.get() + 1);
            CellFmt::default()
        });
        assert_eq!(n.get(), INSPECT_MAX_CELLS);
        n.set(0);
        let _ = Inspect::of(&rect(0, 0, 99, 99), &[], |_, _| {
            n.set(n.get() + 1);
            CellFmt::default()
        });
        assert_eq!(n.get(), INSPECT_MAX_CELLS, "ちょうど");
    }

    /// 描く計画での (行, 列) の地の色（選択していないセルで見る）。
    fn shown_bg(b: &Book, r: usize, c: usize) -> Option<u32> {
        let src = b.src();
        let (x, y) = (
            HDR_W + src.col_axis().start(c),
            HDR_H + src.row_axis().start(r),
        );
        b.plan(VP)
            .cells
            .iter()
            .find(|p| (p.left, p.top) == (x, y))
            .map(|p| p.bg)
    }

    #[test]
    fn format_edit_fill_on_empty_cell_redraws_and_undo_restores() {
        let mut b = book("style_basic.xlsx");
        let before = shown_bg(&b, 7, 6);
        select(&mut b, (6, 5), (7, 6)); // F7:G8（空のセル）
        assert_eq!(b.src().style(6, 5).bg, None);
        assert!(b.run_format(&FormatCmd::Fill(Some(0x00FF00))));
        assert_eq!(b.src().style(6, 5).bg, Some(0x00FF00));
        assert!(
            b.inspect()
                .is_some_and(|i| i.pressed(&FormatCmd::Fill(Some(0x00FF00))))
        );
        // 元に戻す: 中身のあるセルは無い（Applied.cells が空）が描き直し、選択は動かない。
        b.undo_redo(false, VP);
        assert_eq!(b.src().style(6, 5).bg, None);
        assert_eq!(b.sel.rect(b.state.sel), rect(6, 5, 7, 6));
        b.undo_redo(true, VP);
        select(&mut b, (0, 0), (0, 0));
        assert_eq!(shown_bg(&b, 7, 6), Some(0x00FF00));
        b.undo_redo(false, VP);
        select(&mut b, (0, 0), (0, 0));
        assert_eq!(shown_bg(&b, 7, 6), before);
        assert_ne!(before, Some(0x00FF00));
    }

    #[test]
    fn format_edit_bold_on_content_and_undo_redraws() {
        let mut b = book("style_basic.xlsx");
        select(&mut b, (1, 0), (1, 0)); // A2 = 1
        assert!(!b.src().style(1, 0).bold);
        assert!(b.run_format(&FormatCmd::Toggle(Flag::Bold)));
        assert!(b.src().style(1, 0).bold);
        assert!(b.inspect().is_some_and(|i| i.bold.is(&true)));
        assert!(b.run_format(&FormatCmd::Toggle(Flag::Bold)));
        assert!(!b.src().style(1, 0).bold);
        b.undo_redo(false, VP);
        assert!(b.src().style(1, 0).bold);
        b.undo_redo(false, VP);
        assert!(!b.src().style(1, 0).bold);
    }

    #[test]
    fn format_edit_text_color_auto_reads_back_as_auto() {
        let mut b = book("style_basic.xlsx");
        select(&mut b, (1, 0), (1, 0));
        assert!(b.run_format(&FormatCmd::TextColor(Some(0xFF0000))));
        assert!(
            b.inspect()
                .is_some_and(|i| i.text_color == Mixed::Same(Some(0xFF0000)))
        );
        assert!(b.run_format(&FormatCmd::TextColor(None)));
        assert!(
            b.inspect()
                .is_some_and(|i| i.pressed(&FormatCmd::TextColor(None)))
        );
    }

    #[test]
    fn format_edit_merge_and_unmerge() {
        let mut b = book("style_basic.xlsx");
        b.notice = None;
        select(&mut b, (5, 0), (6, 1)); // A6:B7（空）
        assert!(b.inspect().is_some_and(|i| !i.merged));
        assert!(b.run_format(&FormatCmd::MergeToggle));
        assert!(
            b.src()
                .merges()
                .iter()
                .any(|m| (m.r0, m.c0, m.r1, m.c1) == (5, 0, 6, 1))
        );
        assert!(b.inspect().is_some_and(|i| i.merged));
        assert!(b.run_format(&FormatCmd::MergeToggle));
        assert!(!b.src().merges().iter().any(|m| m.r0 == 5));
        // 1 セルは結合しない（何も積まない）。
        select(&mut b, (5, 0), (5, 0));
        assert!(!b.run_format(&FormatCmd::Merge));
        assert_eq!(b.notice, None);
    }

    #[test]
    fn format_edit_refusal_is_shown_as_notice() {
        let mut b = book("style_basic.xlsx");
        b.notice = None;
        // 中身のあるセルが2つ以上（A1:B1）の結合は断られる。
        select(&mut b, (0, 0), (0, 1));
        assert!(!b.run_format(&FormatCmd::Merge));
        assert_eq!(
            b.notice.as_deref(),
            Some("中身のあるマスが2つ以上あるので、結合できません")
        );
        assert!(b.src().merges().iter().all(|m| m.r0 != 0));
        // フォント名 32 文字は断られる（31 文字までは通る）。
        b.notice = None;
        assert!(!b.run_format(&FormatCmd::FontName("a".repeat(32))));
        assert_eq!(
            b.notice.as_deref(),
            Some("フォント名は1〜31文字にしてください")
        );
        assert!(b.run_format(&FormatCmd::FontName("a".repeat(31))));
        b.notice = None;
        assert!(!b.run_format(&FormatCmd::FontSize(410)));
        assert_eq!(
            b.notice.as_deref(),
            Some("文字の大きさは1〜409にしてください")
        );
        assert!(b.run_format(&FormatCmd::FontSize(409)));
    }

    #[test]
    fn format_edit_does_nothing_without_doc() {
        let src: Box<dyn CellSource> = Box::new(crate::grid::DemoSource::new(10, 10));
        let mut b = Book::new(vec![("S".into(), src)]);
        assert_eq!(b.inspect(), None);
        assert!(!b.run_format(&FormatCmd::Toggle(Flag::Bold)));
        b.open_field(Field::FontSize);
        assert_eq!(b.field, None);
    }

    #[test]
    fn format_edit_commits_cell_edit_first() {
        let mut b = book("style_basic.xlsx");
        select(&mut b, (5, 0), (5, 0));
        b.type_text(None, "42");
        assert!(b.edit.is_some());
        assert!(b.run_format(&FormatCmd::Toggle(Flag::Bold)));
        assert_eq!(b.edit, None);
        assert_eq!(b.src().input(5, 0), "42");
        assert!(b.src().style(5, 0).bold);
    }

    #[test]
    fn inspector_field_takes_typing_not_the_cell() {
        let mut b = book("style_basic.xlsx");
        select(&mut b, (0, 0), (0, 0)); // A1 = bold
        b.open_field(Field::FontSize);
        assert_eq!(
            b.field.as_ref().map(|f| f.input.text().to_string()),
            Some("11".into())
        );
        // Backspace でセルを消さない・打った文字でセルの編集を始めない。
        assert!(b.field_key("backspace", false));
        assert!(b.field_key("backspace", false));
        b.type_text(None, "2");
        b.mark_text(None, "0");
        assert!(!b.field_key("enter", false), "変換中は IME に任せる");
        b.type_text(None, "0");
        assert_eq!(b.edit, None);
        assert_eq!(b.src().input(0, 0), "bold");
        assert_eq!(b.active_input().map(LineInput::text), Some("20"));
        assert!(b.field_key("enter", false));
        assert_eq!(b.field, None);
        assert_eq!(b.inspect().map(|i| i.size), Some(Mixed::Same(20.0)));
        assert_eq!(b.src().input(0, 0), "bold");
    }

    #[test]
    fn inspector_field_refusal_keeps_field_open() {
        let mut b = book("style_basic.xlsx");
        b.notice = None;
        select(&mut b, (0, 0), (0, 0));
        b.open_field(Field::FontSize);
        assert!(b.field_key("end", false));
        b.type_text(None, "0"); // 110
        assert!(b.field_key("enter", false));
        assert_eq!(b.notice.as_deref(), None, "110 は通る");
        b.open_field(Field::FontSize);
        b.type_text(None, "x");
        assert!(b.field_key("enter", false));
        assert_eq!(
            b.notice.as_deref(),
            Some("文字の大きさは1〜409の整数にしてください")
        );
        assert!(b.field.is_some(), "打った文字を失わない");
        // Esc で当てずに閉じる。
        assert!(b.field_key("escape", false));
        assert_eq!(b.field, None);
        // 空は何もせず閉じる。
        b.open_field(Field::NumFmt);
        assert!(b.field_key("home", false));
        for _ in 0..10 {
            assert!(b.field_key("delete", false));
        }
        assert!(b.field_key("enter", false));
        assert_eq!(b.field, None);
        assert!(!b.field_key("enter", false), "欄が無ければ扱わない");
    }

    #[test]
    fn inspector_leave_field_applies_and_closes() {
        let mut b = book("style_basic.xlsx");
        select(&mut b, (1, 0), (1, 0));
        b.open_field(Field::NumFmt);
        assert!(b.field_key("left", false) && b.field_key("right", false));
        b.field = Some(PanelField {
            field: Field::NumFmt,
            input: LineInput::new("0.00"),
            orig: String::new(),
        });
        b.open_field(Field::FontName); // 別の欄へ: 先に当てる
        assert_eq!(
            b.inspect().map(|i| i.num_fmt),
            Some(Mixed::Same("0.00".into()))
        );
        assert_eq!(b.field.as_ref().map(|f| f.field), Some(Field::FontName));
        b.open_field(Field::FontName); // 同じ欄は開き直さない
        b.field = Some(PanelField {
            field: Field::FontName,
            input: LineInput::new("a".repeat(40)),
            orig: String::new(),
        });
        b.notice = None;
        b.leave_field();
        assert_eq!(b.field, None, "断られても閉じる");
        assert!(b.notice.is_some());
    }

    fn undo_depth(b: &mut Book) -> usize {
        let wb = &mut b.doc.as_mut().unwrap_or_else(|| panic!("本")).wb;
        let mut n = 0;
        while wb.can_undo() {
            let _ = wb.undo();
            n += 1;
        }
        n
    }

    #[test]
    fn inspector_field_keeps_raw_code_and_untouched_field_applies_nothing() {
        let mut b = book("style_basic.xlsx");
        select(&mut b, (1, 0), (2, 1));
        assert!(b.run_format(&FormatCmd::NumCode("0.00E+00".into())));
        b.open_field(Field::NumFmt);
        assert_eq!(
            b.active_input().map(LineInput::text),
            Some("0.00E+00"),
            "大文字のまま"
        );
        b.leave_field(); // 打たずに離れる: 当てない
        b.open_field(Field::FontSize);
        assert!(b.field_key("enter", false));
        assert_eq!(b.field, None);
        assert_eq!(undo_depth(&mut b), 1);
    }

    #[test]
    fn inspector_field_is_applied_before_switching_sheet_or_formula_bar() {
        let mut b = book("print_setup.xlsx");
        b.notice = None;
        assert!(b.sheets.len() >= 2, "シートが2つ以上の見本");
        select(&mut b, (0, 0), (0, 0));
        b.open_field(Field::FontSize);
        b.field = b.field.take().map(|f| PanelField {
            input: LineInput::new("20"),
            ..f
        });
        assert!(b.switch(1));
        assert_eq!(b.field, None);
        let doc = b.doc.as_ref().unwrap_or_else(|| panic!("本"));
        assert_eq!(doc.wb.cell_style(0, 0, 0).size, 20.0, "元のシートに当てた");
        assert_ne!(doc.wb.cell_style(1, 0, 0).size, 20.0);
        b.open_field(Field::FontSize);
        b.field = b.field.take().map(|f| PanelField {
            input: LineInput::new("21"),
            ..f
        });
        b.click_formula_bar();
        assert_eq!(b.field, None);
        assert!(b.edit.is_some());
        assert_eq!(b.inspect().map(|i| i.size), Some(Mixed::Same(21.0)));
    }

    mod structure_edit {
        use super::*;
        use crate::grid::{GridState, Head};
        use crate::ui_layout::{LAST_COLS, LAST_ROWS, Selection, Whole};

        #[test]
        fn structure_edit_hit_head_corner_cols_rows() {
            let b = book("calc_basic.xlsx");
            let (st, src) = (GridState::new(), b.src());
            assert_eq!(st.hit_head(1.0, 1.0, src, (0, 0)), Some(Head::Corner));
            assert_eq!(
                st.hit_head(HDR_W - 1.0, HDR_H - 1.0, src, (0, 0)),
                Some(Head::Corner)
            );
            let x1 = HDR_W + src.col_axis().start(1) + 1.0;
            assert_eq!(st.hit_head(x1, 1.0, src, (0, 0)), Some(Head::Col(1)));
            assert_eq!(st.hit_head(HDR_W, 1.0, src, (0, 0)), Some(Head::Col(0)));
            let y2 = HDR_H + src.row_axis().start(2) + 1.0;
            assert_eq!(st.hit_head(1.0, y2, src, (0, 0)), Some(Head::Row(2)));
            assert_eq!(st.hit_head(1.0, HDR_H, src, (0, 0)), Some(Head::Row(0)));
            // 表の中・外は見出しでない
            assert_eq!(st.hit_head(HDR_W, HDR_H, src, (0, 0)), None);
            assert_eq!(st.hit_head(-1.0, 1.0, src, (0, 0)), None);
            assert_eq!(st.hit_head(1.0, -1.0, src, (0, 0)), None);
            assert_eq!(
                st.hit_head(HDR_W + src.col_axis().total(), 1.0, src, (0, 0)),
                None
            );
            // スクロールした分だけずれる
            let mut s = GridState::new();
            s.scroll = (src.col_axis().start(3), src.row_axis().start(4));
            assert_eq!(
                s.hit_head(HDR_W + 1.0, 1.0, src, (0, 0)),
                Some(Head::Col(3))
            );
            assert_eq!(
                s.hit_head(1.0, HDR_H + 1.0, src, (0, 0)),
                Some(Head::Row(4))
            );
        }

        #[test]
        fn structure_edit_whole_rect_and_range() {
            let mut s = Selection::default();
            s.start_drag((5, 2));
            s.whole = Some(Whole::Cols);
            assert_eq!(cell_range(&s.rect((5, 4))), (1, 3, LAST_ROWS as i32, 5));
            s.whole = Some(Whole::Rows);
            assert_eq!(cell_range(&s.rect((7, 4))), (6, 1, 8, LAST_COLS as i32));
            s.whole = Some(Whole::All);
            assert_eq!(cell_range(&s.rect((7, 4))), (1, 1, 1_048_576, 16_384));
            // セルを押せば解ける
            s.start_drag((1, 1));
            assert_eq!(s.whole, None);
            assert_eq!(cell_range(&s.rect((1, 1))), (2, 2, 2, 2));
        }

        #[test]
        fn structure_edit_click_shift_drag_heads() {
            let mut b = book("calc_basic.xlsx");
            b.state.sel = (3, 3);
            b.state.scroll = (0.0, b.src().row_axis().start(2));
            b.click_head(Head::Col(1), false);
            // 端は見えている先頭の行、スクロールはそのまま
            assert_eq!(b.state.sel, (2, 1));
            assert_eq!(b.state.scroll.1, b.src().row_axis().start(2));
            assert_eq!(b.sel.rect(b.state.sel), rect(0, 1, LAST_ROWS - 1, 1));
            // Shift で広げる
            b.click_head(Head::Col(3), true);
            assert_eq!(b.sel.rect(b.state.sel), rect(0, 1, LAST_ROWS - 1, 3));
            // ドラッグ: 表の中に入っても x で列を決める
            b.click_head(Head::Col(4), false);
            let x = HDR_W + b.src().col_axis().start(2) + 1.0;
            assert!(b.drag_head(x, 300.0));
            assert!(!b.drag_head(x, 400.0));
            assert_eq!(b.sel.rect(b.state.sel), rect(0, 2, LAST_ROWS - 1, 4));
            // 行
            b.state.scroll = (0.0, 0.0);
            b.click_head(Head::Row(5), false);
            assert_eq!(b.state.sel, (5, 0));
            let y = HDR_H + b.src().row_axis().start(7) + 1.0;
            assert!(b.drag_head(5.0, y));
            assert_eq!(b.sel.rect(b.state.sel), rect(5, 0, 7, LAST_COLS - 1));
            b.click_head(Head::Row(2), true);
            assert_eq!(b.sel.rect(b.state.sel), rect(2, 0, 5, LAST_COLS - 1));
            // 角は全体、ドラッグは何もしない
            b.click_head(Head::Corner, false);
            assert_eq!(
                b.sel.rect(b.state.sel),
                rect(0, 0, LAST_ROWS - 1, LAST_COLS - 1)
            );
            assert!(!b.drag_head(x, y));
            // 矢印で解ける
            b.key(
                crate::sheet_view::CellKey::Move {
                    dr: 1,
                    dc: 0,
                    extend: false,
                },
                VP,
            );
            assert!(b.sel.rect(b.state.sel).is_single());
        }

        #[test]
        fn structure_edit_click_head_commits_edit_first() {
            let mut b = book("calc_basic.xlsx");
            b.state.sel = (20, 0);
            b.begin_edit(Some("x"));
            b.click_head(Head::Col(2), false);
            assert!(b.edit.is_none());
            assert_eq!(b.src().value(20, 0), "x");
            assert_eq!(b.sel.whole, Some(Whole::Cols));
        }

        #[test]
        fn structure_edit_whole_column_and_row_formats_draw() {
            let mut b = book("calc_basic.xlsx");
            // 列 C（2）全体を塗る
            b.state.sel = (0, 2);
            b.click_head(Head::Col(2), false);
            assert!(b.run_format(&FormatCmd::Fill(Some(0x00ff00))));
            let far = b.src().rows() - 1;
            assert_eq!(b.src().style(far, 2).bg, Some(0x00ff00));
            assert_eq!(b.src().style(far, 3).bg, None);
            // 行 50（49）全体を塗る: 交わるところは行が勝つ
            b.click_head(Head::Row(49), false);
            assert!(b.run_format(&FormatCmd::Fill(Some(0x0000ff))));
            assert_eq!(b.src().style(49, 2).bg, Some(0x0000ff));
            assert_eq!(b.src().style(49, 7).bg, Some(0x0000ff));
            assert_eq!(b.src().style(48, 2).bg, Some(0x00ff00));
            // セルの書式は行・列に勝つ
            b.sel.collapse();
            b.state.sel = (49, 2);
            assert!(b.run_format(&FormatCmd::Fill(Some(0xff0000))));
            assert_eq!(b.src().style(49, 2).bg, Some(0xff0000));
            assert_eq!(b.src().style(49, 3).bg, Some(0x0000ff));
            // 描く: 遠い行の空のセルも塗る
            b.state.scroll = (0.0, b.src().row_axis().start(far - 5));
            let p = b.plan((800.0, 400.0));
            assert!(
                p.cells
                    .iter()
                    .any(|c| c.bg == 0x00ff00 && c.text.is_empty())
            );
        }

        #[test]
        fn structure_edit_clear_whole_column_is_bounded() {
            let mut b = book("calc_basic.xlsx");
            b.click_head(Head::Corner, false);
            let t = std::time::Instant::now();
            b.clear_selection();
            assert!(t.elapsed().as_secs() < 5);
            assert_eq!(b.src().used(), (0, 0));
        }
    }
}
