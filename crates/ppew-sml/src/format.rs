//! 書式の変更（PLAN sheets M3-T03、AC-011）。範囲への適用は `Edit::SetFormat` で行い、元に戻せる。

use crate::style::{HAlign, LineStyle, VAlign};
use ironcalc::base::types::{
    Alignment, BorderItem, Color, HorizontalAlignment, Style, VerticalAlignment,
};

/// 数値の形式の既定の書式コード（ユーザー定義は任意の書式コードを `FormatChange::num_fmt` に入れる）。
pub const NUM_FMT_GENERAL: &str = "general";
pub const NUM_FMT_NUMBER: &str = "#,##0.00";
pub const NUM_FMT_CURRENCY: &str = "\"¥\"#,##0";
pub const NUM_FMT_PERCENT: &str = "0%";
pub const NUM_FMT_DATE: &str = "yyyy/m/d";
pub const NUM_FMT_TIME: &str = "h:mm:ss";

/// 書式コードの長さの上限（Excel と同じ 255 文字）。
pub const NUM_FMT_MAX_CHARS: usize = 255;
/// フォント名の長さの上限（Excel と同じ 31 文字）。
pub const FONT_NAME_MAX_CHARS: usize = 31;
/// 文字の大きさ（pt）の範囲（Excel と同じ 1〜409）。
pub const FONT_SIZE_RANGE: std::ops::RangeInclusive<i32> = 1..=409;

/// 罫線を付ける場所（範囲に対して）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderTarget {
    /// 範囲の上端の辺。
    Top,
    /// 範囲の下端の辺。
    Bottom,
    /// 範囲の左端の辺。
    Left,
    /// 範囲の右端の辺。
    Right,
    /// 外枠（範囲の四方の端）。
    Outline,
    /// 格子（全セルの4辺）。
    All,
}

/// 罫線の変更。`line` が `None` なら、その場所の罫線を消す（`All` で罫線なし）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BorderChange {
    pub target: BorderTarget,
    /// (線の種類, 色 0xRRGGBB)。
    pub line: Option<(LineStyle, u32)>,
}

/// 書式の差分。`Some` の項目だけ変える。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FormatChange {
    /// 数値の書式コード（`NUM_FMT_*` またはユーザー定義）。
    pub num_fmt: Option<String>,
    pub font_name: Option<String>,
    /// 文字の大きさ（pt）。IronCalc は整数しか持てない（10.5 などは扱えない）。
    pub size: Option<i32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    /// 文字色。`Some(None)` は自動。
    pub text_color: Option<Option<u32>>,
    /// 塗り。`Some(None)` は塗りなし。
    pub fill: Option<Option<u32>>,
    pub h_align: Option<HAlign>,
    pub v_align: Option<VAlign>,
    pub wrap: Option<bool>,
    pub border: Option<BorderChange>,
}

/// セルが範囲のどの端にあるか（罫線の外枠・上下左右に使う）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Edges {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

fn color(c: Option<u32>) -> Color {
    match c {
        Some(v) => Color::Rgb(format!("#{:06X}", v & 0xFF_FFFF)),
        None => Color::None,
    }
}

impl FormatChange {
    /// 値の範囲を確かめる（上限は「ちょうど」まで可）。
    pub(crate) fn check(&self) -> Result<(), String> {
        if let Some(f) = &self.num_fmt
            && (f.is_empty() || f.chars().count() > NUM_FMT_MAX_CHARS)
        {
            return Err(format!(
                "書式コードは1〜{NUM_FMT_MAX_CHARS}文字にしてください"
            ));
        }
        if let Some(n) = &self.font_name
            && (n.trim().is_empty() || n.chars().count() > FONT_NAME_MAX_CHARS)
        {
            return Err(format!(
                "フォント名は1〜{FONT_NAME_MAX_CHARS}文字にしてください"
            ));
        }
        if let Some(sz) = self.size
            && !FONT_SIZE_RANGE.contains(&sz)
        {
            return Err("文字の大きさは1〜409にしてください".to_string());
        }
        Ok(())
    }

    /// `style` に差分を当てた書式を返す。
    pub(crate) fn apply(&self, style: &Style, at: Edges) -> Style {
        let mut s = style.clone();
        if let Some(f) = &self.num_fmt {
            s.num_fmt = f.clone();
        }
        if let Some(n) = &self.font_name {
            s.font.name = n.clone();
        }
        if let Some(sz) = self.size {
            s.font.sz = sz;
        }
        if let Some(b) = self.bold {
            s.font.b = b;
        }
        if let Some(i) = self.italic {
            s.font.i = i;
        }
        if let Some(u) = self.underline {
            s.font.u = u;
        }
        if let Some(c) = self.text_color {
            s.font.color = color(c);
        }
        if let Some(c) = self.fill {
            s.fill.color = color(c);
        }
        if self.h_align.is_some() || self.v_align.is_some() || self.wrap.is_some() {
            let mut a = s.alignment.take().unwrap_or_default();
            if let Some(h) = self.h_align {
                a.horizontal = match h {
                    HAlign::General => HorizontalAlignment::General,
                    HAlign::Left => HorizontalAlignment::Left,
                    HAlign::Center => HorizontalAlignment::Center,
                    HAlign::Right => HorizontalAlignment::Right,
                };
            }
            if let Some(v) = self.v_align {
                a.vertical = match v {
                    VAlign::Top => VerticalAlignment::Top,
                    VAlign::Center => VerticalAlignment::Center,
                    VAlign::Bottom => VerticalAlignment::Bottom,
                };
            }
            if let Some(w) = self.wrap {
                a.wrap_text = w;
            }
            // 既定と同じなら持たない（開いた時の「配置なし」と同じ書式に戻れるように）
            s.alignment = (a != Alignment::default()).then_some(a);
        }
        if let Some(b) = self.border {
            let item = b.line.map(|(st, c)| BorderItem {
                style: st.to_ic(),
                color: color(Some(c)),
            });
            let (top, bottom, left, right) = match b.target {
                BorderTarget::Top => (at.top, false, false, false),
                BorderTarget::Bottom => (false, at.bottom, false, false),
                BorderTarget::Left => (false, false, at.left, false),
                BorderTarget::Right => (false, false, false, at.right),
                BorderTarget::Outline => (at.top, at.bottom, at.left, at.right),
                BorderTarget::All => (true, true, true, true),
            };
            for (on, side) in [
                (top, &mut s.border.top),
                (bottom, &mut s.border.bottom),
                (left, &mut s.border.left),
                (right, &mut s.border.right),
            ] {
                if on {
                    *side = item.clone();
                }
            }
        }
        s
    }
}
