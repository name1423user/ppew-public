//! 書式の取得（画面の描画用）。座標は 0 始まり。範囲外・存在しないものは既定値を返す。

use crate::Workbook;
use ironcalc::base::types::{
    BorderItem, BorderStyle, Cell, Color, HorizontalAlignment, Style, VerticalAlignment,
};

/// Excel 準拠の既定の列幅・行高（px）。8.43 文字 = 64px、15pt = 20px（SPEC の表示の基準）。
pub const DEFAULT_COL_PX: f64 = 64.0;

/// 最大桁幅（px）。Calibri 11 の既定（ECMA-376 Part 1 18.3.1.13 col の width の説明）。
/// shortcut: 既定の文字がほかの大きさ・書体の本でも 7px とみなす。本ごとの最大桁幅が要るなら styles.xml の
/// 既定の文字から測る
const MAX_DIGIT_PX: f64 = 7.0;
/// 新しく持つ列の既定の幅（ファイルの単位。画面の 8.43 字 = `width_to_file(8.43)`）。
pub(crate) const DEFAULT_COL_WIDTH: f64 = 9.140625;

/// 画面の幅（文字数）→ ファイルの width（余白 5px 込み）。
/// ECMA-376 Part 1 18.3.1.13: width = Truncate([{文字数 × 最大桁幅 + 5} / 最大桁幅] × 256) / 256。
pub(crate) fn width_to_file(chars: f64) -> f64 {
    ((chars * MAX_DIGIT_PX + 5.0) / MAX_DIGIT_PX * 256.0).trunc() / 256.0
}

/// ファイルの width → px。ECMA-376 Part 1 18.3.1.13:
/// px = Truncate(((256 × width + Truncate(128 / 最大桁幅)) / 256) × 最大桁幅)。
pub(crate) fn file_width_px(width: f64) -> f64 {
    ((256.0 * width + (128.0 / MAX_DIGIT_PX).trunc()) / 256.0 * MAX_DIGIT_PX).trunc()
}
pub const DEFAULT_ROW_PX: f64 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HAlign {
    General,
    Left,
    Center,
    Right,
}

/// 縦の配置（既定は下詰め）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VAlign {
    Top,
    Center,
    #[default]
    Bottom,
}

/// 罫線の線の種類（IronCalc が持てる種類だけ）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineStyle {
    Thin,
    Medium,
    Thick,
    Double,
    Dotted,
    MediumDashed,
    MediumDashDot,
    MediumDashDotDot,
    SlantDashDot,
}

impl LineStyle {
    pub(crate) fn from_ic(b: &BorderStyle) -> Self {
        match b {
            BorderStyle::Thin => LineStyle::Thin,
            BorderStyle::Medium => LineStyle::Medium,
            BorderStyle::Thick => LineStyle::Thick,
            BorderStyle::Double => LineStyle::Double,
            BorderStyle::Dotted => LineStyle::Dotted,
            BorderStyle::MediumDashed => LineStyle::MediumDashed,
            BorderStyle::MediumDashDot => LineStyle::MediumDashDot,
            BorderStyle::MediumDashDotDot => LineStyle::MediumDashDotDot,
            BorderStyle::SlantDashDot => LineStyle::SlantDashDot,
        }
    }

    pub(crate) fn to_ic(self) -> BorderStyle {
        match self {
            LineStyle::Thin => BorderStyle::Thin,
            LineStyle::Medium => BorderStyle::Medium,
            LineStyle::Thick => BorderStyle::Thick,
            LineStyle::Double => BorderStyle::Double,
            LineStyle::Dotted => BorderStyle::Dotted,
            LineStyle::MediumDashed => BorderStyle::MediumDashed,
            LineStyle::MediumDashDot => BorderStyle::MediumDashDot,
            LineStyle::MediumDashDotDot => BorderStyle::MediumDashDotDot,
            LineStyle::SlantDashDot => BorderStyle::SlantDashDot,
        }
    }
}

/// 罫線 1 辺。`width` は px、`color` は 0xRRGGBB（未指定は黒）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderSide {
    pub width: f32,
    pub color: u32,
    pub style: LineStyle,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CellFmt {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub size: f32,
    /// フォント名（既定のフォントでも名前を返す。範囲外・読めないときは None）。
    pub font_name: Option<String>,
    pub text_color: Option<u32>,
    pub fill: Option<u32>,
    pub h_align: HAlign,
    pub v_align: VAlign,
    pub wrap: bool,
    /// 数値の書式コード（標準は `general`）。
    pub num_fmt: String,
    pub left: Option<BorderSide>,
    pub right: Option<BorderSide>,
    pub top: Option<BorderSide>,
    pub bottom: Option<BorderSide>,
}

/// データバー（長さは 0..1）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DataBarFmt {
    pub len: f64,
    pub color: u32,
    pub negative_color: u32,
    /// 0 の位置（セル幅に対する 0..1）。
    pub axis: f64,
    /// 偽ならセルの値を出さない。
    pub show_value: bool,
}

/// アイコンセットの 1 つ。`icon` は IronCalc の `Icon` の並び順の番号（0 = ArrowUp, 1 = ArrowRight, 2 = ArrowDown …）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconFmt {
    pub icon: u32,
    pub color: u32,
}

/// 条件付き書式で基の書式から変わる分（変わらない欄は None）。colorScale は計算した色が `fill` に入る。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CellFmtDiff {
    pub fill: Option<u32>,
    pub text_color: Option<u32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub data_bar: Option<DataBarFmt>,
    pub icon: Option<IconFmt>,
}

impl Default for CellFmt {
    fn default() -> Self {
        CellFmt {
            bold: false,
            italic: false,
            underline: false,
            size: 11.0,
            font_name: None,
            text_color: None,
            fill: None,
            h_align: HAlign::General,
            v_align: VAlign::Bottom,
            wrap: false,
            num_fmt: "general".to_string(),
            left: None,
            right: None,
            top: None,
            bottom: None,
        }
    }
}

impl Workbook {
    pub(crate) fn rgb(&self, c: &Color) -> Option<u32> {
        let s = c.to_rgb(&self.model.workbook.theme);
        u32::from_str_radix(s.strip_prefix('#')?, 16).ok()
    }

    fn side(&self, b: &Option<BorderItem>) -> Option<BorderSide> {
        let b = b.as_ref()?;
        let width = match b.style {
            BorderStyle::Medium
            | BorderStyle::MediumDashed
            | BorderStyle::MediumDashDot
            | BorderStyle::MediumDashDotDot => 2.0,
            BorderStyle::Thick | BorderStyle::Double => 3.0,
            _ => 1.0,
        };
        Some(BorderSide {
            width,
            color: self.rgb(&b.color).unwrap_or(0),
            style: LineStyle::from_ic(&b.style),
        })
    }

    /// セルの書式で使われているフォント名（重複なし・出現順）。条件付き書式の dxf は含まない。
    pub fn used_font_names(&self) -> Vec<String> {
        let st = &self.model.workbook.styles;
        let mut v: Vec<String> = Vec::new();
        for xf in &st.cell_xfs {
            let name = usize::try_from(xf.font_id)
                .ok()
                .and_then(|i| st.fonts.get(i))
                .map(|f| &f.name);
            if let Some(n) = name
                && !v.contains(n)
            {
                v.push(n.clone());
            }
        }
        v
    }

    /// セルの書式（行・列は 0 始まり）。
    pub fn cell_style(&self, sheet: u32, row: u32, col: u32) -> CellFmt {
        let (Some(r), Some(c)) = (
            row.checked_add(1).and_then(|v| i32::try_from(v).ok()),
            col.checked_add(1).and_then(|v| i32::try_from(v).ok()),
        ) else {
            return CellFmt::default();
        };
        // セルの無い所は、範囲の書式の長方形が行・列の書式より先に効く（edit/wide.rs）
        if let Some(w) = self.wide_shown(sheet, r, c) {
            return self.fmt_of(&w.style);
        }
        let Ok(s) = self.model.get_style_for_cell(sheet, r, c) else {
            return CellFmt::default();
        };
        self.fmt_of(&s)
    }

    /// 行の高さを測るのに要る分だけの書式 `(文字の大きさ pt, 折り返し, フォント名)`（行・列は 0 始まり）。
    /// `cell_style` の `size`・`wrap`・`font_name` と同じ値で、色・罫線・書式の写しを作らないので速い
    /// （10 万セルで `cell_style` の約 20ms を詰める。SH-M5-4c5）。
    pub fn cell_height_style(&self, sheet: u32, row: u32, col: u32) -> (f32, bool, Option<&str>) {
        let none = (CellFmt::default().size, false, None);
        let (Some(r), Some(c)) = (
            row.checked_add(1).and_then(|v| i32::try_from(v).ok()),
            col.checked_add(1).and_then(|v| i32::try_from(v).ok()),
        ) else {
            return none;
        };
        let wrap =
            |a: &Option<ironcalc::base::types::Alignment>| a.as_ref().is_some_and(|a| a.wrap_text);
        if let Some(w) = self.wide_shown(sheet, r, c) {
            let f = &w.style.font;
            return (f.sz as f32, wrap(&w.style.alignment), Some(&f.name));
        }
        let Ok(idx) = self.model.get_cell_style_index(sheet, r, c) else {
            return none;
        };
        let st = &self.model.workbook.styles;
        let Some(xf) = usize::try_from(idx).ok().and_then(|i| st.cell_xfs.get(i)) else {
            return none;
        };
        let Some(f) = usize::try_from(xf.font_id)
            .ok()
            .and_then(|i| st.fonts.get(i))
        else {
            return none;
        };
        (f.sz as f32, wrap(&xf.alignment), Some(&f.name))
    }

    /// 列の書式 `(最初の列, 最後の列, 書式)`（0 始まり、両端を含む、列順）。列全体に書式を付けた
    /// 列だけ。セル・行の書式はこれより優先する（`cell_style` が正）。
    pub fn col_formats(&self, sheet: u32) -> Vec<(u32, u32, CellFmt)> {
        let Ok(ws) = self.model.workbook.worksheet(sheet) else {
            return Vec::new();
        };
        let mut out: Vec<_> = ws
            .cols
            .iter()
            .filter(|c| c.min >= 1 && c.min <= c.max)
            .filter_map(|c| {
                c.style?;
                let st = self.model.get_column_style(sheet, c.min).ok()??;
                Some((
                    (c.min - 1) as u32,
                    (c.max.min(16_384) - 1) as u32,
                    self.fmt_of(&st),
                ))
            })
            .collect();
        out.sort_by_key(|x| x.0);
        out
    }

    /// 範囲の書式 `(上の行, 左の列, 下の行, 右の列, 書式)`（0 始まり、両端を含む）。広い範囲に書式を
    /// 付けたとき、セルを作らずに持つ長方形（重ならない）。セルのある位置ではセルの書式が優先し、
    /// 行・列の書式より先に効く（`cell_style` が正）。空のセルの文字の大きさで行を広げるときに使う。
    pub fn range_formats(&self, sheet: u32) -> Vec<(u32, u32, u32, u32, CellFmt)> {
        self.wide_list(sheet)
            .iter()
            .map(|w| {
                let (r0, c0, r1, c1) = w.range;
                let u = |v: i32| (v - 1) as u32;
                (u(r0), u(c0), u(r1), u(c1), self.fmt_of(&w.style))
            })
            .collect()
    }

    /// 行の書式 `(行, 書式)`（0 始まり、行順）。行全体に書式を付けた行だけ（セルの書式が優先）。
    pub fn row_formats(&self, sheet: u32) -> Vec<(u32, CellFmt)> {
        let Ok(ws) = self.model.workbook.worksheet(sheet) else {
            return Vec::new();
        };
        let mut out: Vec<_> = ws
            .rows
            .iter()
            .filter(|r| r.r >= 1 && r.custom_format)
            .filter_map(|r| {
                let st = self.model.get_row_style(sheet, r.r).ok()??;
                Some(((r.r - 1) as u32, self.fmt_of(&st)))
            })
            .collect();
        out.sort_by_key(|x| x.0);
        out
    }

    pub(crate) fn fmt_of(&self, s: &Style) -> CellFmt {
        let (h, v, wrap) = s.alignment.as_ref().map_or(
            (
                HorizontalAlignment::General,
                VerticalAlignment::Bottom,
                false,
            ),
            |a| (a.horizontal.clone(), a.vertical.clone(), a.wrap_text),
        );
        CellFmt {
            bold: s.font.b,
            italic: s.font.i,
            underline: s.font.u,
            size: s.font.sz as f32,
            font_name: Some(s.font.name.clone()),
            text_color: self.rgb(&s.font.color),
            fill: self.rgb(&s.fill.color),
            h_align: match h {
                HorizontalAlignment::Left => HAlign::Left,
                HorizontalAlignment::Right => HAlign::Right,
                HorizontalAlignment::Center | HorizontalAlignment::CenterContinuous => {
                    HAlign::Center
                }
                _ => HAlign::General,
            },
            v_align: match v {
                VerticalAlignment::Top => VAlign::Top,
                VerticalAlignment::Center => VAlign::Center,
                _ => VAlign::Bottom,
            },
            wrap,
            num_fmt: s.num_fmt.clone(),
            left: self.side(&s.border.left),
            right: self.side(&s.border.right),
            top: self.side(&s.border.top),
            bottom: self.side(&s.border.bottom),
        }
    }

    /// 結合範囲 `(r0, c0, r1, c1)`（両端を含む）。
    pub fn merges(&self, sheet: u32) -> Vec<(u32, u32, u32, u32)> {
        let Ok(m) = self.model.get_merged_cells(sheet) else {
            return Vec::new();
        };
        let u = |v: i32| u32::try_from(v - 1).unwrap_or(0);
        m.iter()
            .map(|m| (u(m.row), u(m.column), u(m.last_row()), u(m.last_column())))
            .collect()
    }

    /// 既定（64px）と違う列の幅 `(列, px)`。非表示は 0。モデルの width はファイルと同じ単位（余白込み）。
    pub fn col_widths(&self, sheet: u32) -> Vec<(u32, f64)> {
        let Ok(ws) = self.model.workbook.worksheet(sheet) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for c in &ws.cols {
            let px = if c.hidden {
                0.0
            } else if c.custom_width {
                file_width_px(c.width)
            } else {
                continue;
            };
            if px != DEFAULT_COL_PX {
                out.extend((c.min.max(1)..=c.max.min(16_384)).map(|i| ((i - 1) as u32, px)));
            }
        }
        out.sort_by_key(|x| x.0);
        out
    }

    /// 既定（20px）と違う行の高さ `(行, px)`。非表示は 0。
    pub fn row_heights(&self, sheet: u32) -> Vec<(u32, f64)> {
        let Ok(ws) = self.model.workbook.worksheet(sheet) else {
            return Vec::new();
        };
        let mut out: Vec<_> = ws
            .rows
            .iter()
            .filter(|r| r.r >= 1)
            .map(|r| {
                let px = if r.hidden || self.filter_hidden(sheet, r.r) {
                    0.0
                } else {
                    r.height * 96.0 / 72.0
                };
                ((r.r - 1) as u32, px)
            })
            .filter(|x| x.1 != DEFAULT_ROW_PX)
            .collect();
        // フィルターで隠した行（行の設定を持たない行も）
        if let Some(f) = self.auto_filter(sheet) {
            out.extend(f.hidden.iter().map(|r| ((r - 1) as u32, 0.0)));
        }
        out.sort_by_key(|x| x.0);
        out.dedup_by_key(|x| x.0);
        out
    }

    /// 高さを手で決めた行（xlsx の customHeight。ht が既定と同じでも含む）と非表示の行（昇順）。
    /// 文字に合わせて広げてはいけない行。
    pub fn fixed_rows(&self, sheet: u32) -> Vec<u32> {
        let Ok(ws) = self.model.workbook.worksheet(sheet) else {
            return Vec::new();
        };
        let mut out: Vec<u32> = ws
            .rows
            .iter()
            .filter(|r| r.r >= 1 && (r.custom_height || r.hidden))
            .map(|r| (r.r - 1) as u32)
            .collect();
        if let Some(f) = self.auto_filter(sheet) {
            out.extend(f.hidden.iter().map(|r| (r - 1) as u32));
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// 中身（値・数式）のあるセルの `(行, 列)`。順序は不定。
    pub fn non_empty_cells(&self, sheet: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.model
            .workbook
            .worksheet(sheet)
            .ok()
            .into_iter()
            .flat_map(|ws| ws.sheet_data.cells())
            .map(|(r, c, _)| ((r - 1).max(0) as u32, (c - 1).max(0) as u32))
    }

    /// 値は無く、書式（背景・罫線）だけが付いたセルの `(行, 列)`（行・列順）。
    pub fn styled_cells(&self, sheet: u32) -> Vec<(u32, u32)> {
        let Ok(ws) = self.model.workbook.worksheet(sheet) else {
            return Vec::new();
        };
        let visible = |f: &CellFmt| {
            f.fill.is_some()
                || f.left.is_some()
                || f.right.is_some()
                || f.top.is_some()
                || f.bottom.is_some()
        };
        let mut out: Vec<(u32, u32)> = ws
            .sheet_data
            .cells()
            .filter(|(_, _, c)| matches!(&**c, Cell::EmptyCell { s } if *s != 0))
            .map(|(r, c, _)| ((r - 1).max(0) as u32, (c - 1).max(0) as u32))
            .filter(|&(r, c)| visible(&self.cell_style(sheet, r, c)))
            .collect();
        // 範囲の書式の長方形（セルを作るやり方ではここに空のセルがあった）
        out.extend(
            self.wide_cells_where(sheet, |st| visible(&self.fmt_of(st)))
                .into_iter()
                .map(|(r, c, _)| ((r - 1) as u32, (c - 1) as u32)),
        );
        out.sort_unstable();
        out
    }

    /// 条件付き書式（IronCalc が読んで IronCalc の計算結果で評価したもの）で変わる分。当たらなければ None。
    pub fn conditional_format(&self, sheet: u32, row: u32, col: u32) -> Option<CellFmtDiff> {
        // 条件付き書式の無いシートは評価を引かない（開くときに全部のセルで呼ぶ）
        let ws = self.model.workbook.worksheet(sheet).ok()?;
        if ws.conditional_formatting.is_empty() {
            return None;
        }
        let (r, c) = (
            i32::try_from(row.checked_add(1)?).ok()?,
            i32::try_from(col.checked_add(1)?).ok()?,
        );
        let ext = self.model.get_extended_style_for_cell(sheet, r, c).ok()?;
        // IronCalc は範囲の書式の長方形を知らず、セルの無い所は行・列の書式に当てて評価する。同じ元と比べる
        let base = self.fmt_of(&self.model.get_style_for_cell(sheet, r, c).ok()?);
        let (fill, text) = (
            self.rgb(&ext.style.fill.color),
            self.rgb(&ext.style.font.color),
        );
        let (b, i, u) = (ext.style.font.b, ext.style.font.i, ext.style.font.u);
        let d = CellFmtDiff {
            fill: fill.filter(|_| fill != base.fill),
            text_color: text.filter(|_| text != base.text_color),
            bold: (b != base.bold).then_some(b),
            italic: (i != base.italic).then_some(i),
            underline: (u != base.underline).then_some(u),
            data_bar: ext.data_bar.map(|d| DataBarFmt {
                len: d.value,
                color: self.rgb(&d.positive_color).unwrap_or(0x638EC6),
                negative_color: self.rgb(&d.negative_color).unwrap_or(0xFF0000),
                axis: d.axis_position,
                show_value: d.show_value,
            }),
            icon: ext.icon.map(|i| IconFmt {
                icon: i.icon as u32,
                color: self.rgb(&i.color).unwrap_or(0),
            }),
        };
        (d != CellFmtDiff::default()).then_some(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ironcalc::base::types::Alignment;

    fn set(wb: &mut Workbook, row: i32, col: i32, f: impl FnOnce(&mut Style)) {
        let mut st = Style::default();
        f(&mut st);
        wb.model.set_cell_style(0, row, col, &st).unwrap();
    }

    #[test]
    fn left_and_right_alignment() {
        let mut wb = crate::tests::blank();
        for (col, h) in [
            (1, HorizontalAlignment::Left),
            (2, HorizontalAlignment::Right),
        ] {
            set(&mut wb, 1, col, |s| {
                s.alignment = Some(Alignment {
                    horizontal: h,
                    ..Default::default()
                })
            });
        }
        assert_eq!(wb.cell_style(0, 0, 0).h_align, HAlign::Left);
        assert_eq!(wb.cell_style(0, 0, 1).h_align, HAlign::Right);
    }

    #[test]
    fn styled_cells_with_any_single_border_side() {
        let mut wb = crate::tests::blank();
        let thin = || {
            Some(BorderItem {
                style: BorderStyle::Thin,
                color: Color::None,
            })
        };
        set(&mut wb, 1, 1, |s| s.border.left = thin());
        set(&mut wb, 2, 1, |s| s.border.right = thin());
        set(&mut wb, 3, 1, |s| s.border.top = thin());
        set(&mut wb, 4, 1, |s| s.border.bottom = thin());
        set(&mut wb, 5, 1, |s| s.font.b = true);
        assert_eq!(wb.styled_cells(0), vec![(0, 0), (1, 0), (2, 0), (3, 0)]);
    }

    /// SH-M5-1m-h: 幅の px（128 / 7 の切り捨ては 18）と、min > max の壊れた列の書式を外すこと。
    #[test]
    fn file_width_px_and_broken_col_ranges() {
        // (320 + 18) / 256 * 7 = 9.24 → 9（余りの 2 なら 8.80 → 8）
        assert_eq!(file_width_px(1.25), 9.0);
        let mut wb = crate::tests::blank();
        let col = |min, max| ironcalc::base::types::Col {
            min,
            max,
            width: 10.0,
            custom_width: true,
            hidden: false,
            style: Some(0),
        };
        // 後ろの正しい列（C）が同じ min でも、壊れた列（C〜B）は出さない
        wb.model.workbook.worksheets[0].cols = vec![col(3, 2), col(3, 3)];
        let got: Vec<(u32, u32)> = wb.col_formats(0).iter().map(|x| (x.0, x.1)).collect();
        assert_eq!(got, vec![(2, 2)]);
    }
}
