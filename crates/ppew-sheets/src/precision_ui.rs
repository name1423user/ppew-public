//! 精度の設定「正確に見せる」の画面: 切り替え・丸めの食い違いの「！」と右の欄。
//! 分数の計算と食い違いの判定は `ppew_sml`（`exact.rs`）。

use gpui::{Context, FontWeight, MouseButton, div, prelude::*, px};
use ppew_sml::{Edit, Mismatch, Precision};
use ppew_ui::button::button;
use ppew_ui::notice;

use crate::sheet_view::{Book, CellPlan, GridPlan, Piece};
use crate::{Phase, SheetsApp, csv_open, render_format, theme};

pub const ABOUT_TEXT: &str =
    "保存する値は変わりません。判定やほかの関数は Excel と同じ値を使います";
pub const NOT_SAVED_TEXT: &str = "この形式には保存できません";
pub const NO_EXACT: &str = "このセルには正確な値がありません";
pub const CANNOT_FIX: &str = "この式は自動では直せません";
pub const FIX_LABEL: &str = "正確な値に合わせる（式を直します）";
/// 「！」の印の幅（px。100% のとき）。
pub const MARK_W: f32 = 12.0;

pub fn label(p: Precision) -> &'static str {
    match p {
        Precision::Excel => "Excelと同じ",
        Precision::ExactView => "正確に見せる",
    }
}

/// 選んだセルの正確な値。
pub enum ExactInfo {
    /// 丸めのせいで正確な答えと違う（今の値の表示の文字つき）。
    Mismatch(Mismatch, String),
    /// 分数で計算し直した表示（分数と続き）。
    Full(String),
}

/// 点を数字の上に描く 1 行の文字（フォントの U+0307 の位置に任せない）。
// mutants: untested — GPUI の要素を作るだけ（点の位置の分け方は split_dots でテスト済み）
fn dotted(text: &str) -> gpui::Div {
    let (plain, dots) = render_format::split_dots(text);
    let mut row = div().flex().whitespace_nowrap();
    let mut from = 0;
    for i in dots {
        let digit = div().relative().child(plain[i..=i].to_string()).child(
            div()
                .absolute()
                .top(px(2.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(div().size(px(2.)).rounded_full().bg(theme::TEXT_MUTED)),
        );
        row = row.child(plain[from..i].to_string()).child(digit);
        from = i + 1;
    }
    row.child(plain[from..].to_string())
}

/// 数式バーに出す長さまで切る（途中までの点は別の値に読めるので外す）。
pub fn short_note(full: &str, max: usize) -> String {
    if full.chars().filter(|&c| c != '\u{307}').count() <= max {
        return full.into();
    }
    let cut: String = full.chars().filter(|&c| c != '\u{307}').take(max).collect();
    format!("{cut}…")
}

/// 長い数字の列を折り返せるように切る（点 U+0307 は前の数字と離さない）。
pub fn wrap_digits(s: &str, n: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut len = 0;
    for c in s.chars() {
        if c != '\u{307}' {
            if len == n {
                lines.push(String::new());
                len = 0;
            }
            len += 1;
        }
        if let Some(l) = lines.last_mut() {
            l.push(c);
        }
    }
    lines
}

impl Book {
    pub fn precision(&self) -> Precision {
        self.doc
            .as_ref()
            .map_or(Precision::Excel, |d| d.wb.precision())
    }

    /// 本全体の設定を変える（元に戻せる）。
    pub fn set_precision(&mut self, p: Precision) {
        self.leave_field();
        if self.reader || !self.commit_edit() || self.precision() == p {
            return;
        }
        let Some(doc) = &mut self.doc else {
            return;
        };
        let unsaved = !doc.new_xlsx && (doc.csv.is_some() || csv_open::is_xls(doc));
        match doc.apply(Edit::SetPrecision { precision: p }) {
            Ok(a) => {
                self.note_applied(&a);
                self.changed(&a.warnings);
                let mut text = format!("「{}」にしました。{ABOUT_TEXT}", label(p));
                if unsaved {
                    text = format!("{text}。{NOT_SAVED_TEXT}");
                }
                self.notice = Some(text);
            }
            Err(why) => self.notice = Some(why),
        }
    }

    /// 「正確に見せる」で、選んだセルに出せる正確な値（編集中は出さない）。
    pub fn exact_info(&self) -> Option<ExactInfo> {
        let wb = &self.doc.as_ref()?.wb;
        if wb.precision() != Precision::ExactView || self.edit.is_some() {
            return None;
        }
        let (sheet, row, col) = (
            self.active as u32,
            self.state.sel.0 as i32 + 1,
            self.state.sel.1 as i32 + 1,
        );
        // 数式の木をたどるので大きなスタックで（D-083）。
        ppew_sml::on_calc_stack(|| match wb.rounding_mismatch(sheet, row, col) {
            Some(m) => Some(ExactInfo::Mismatch(m, wb.cell_text(sheet, row, col))),
            None => wb
                .exact_text(sheet, row, col)
                .map(|t| ExactInfo::Full(t.full)),
        })
        .ok()
        .flatten()
    }

    /// 右の欄で正確な値を見る。
    pub fn open_exact(&mut self) {
        self.leave_field();
        if !self.commit_edit() {
            return;
        }
        if self.exact_info().is_none() {
            self.notice = Some(NO_EXACT.into());
            return;
        }
        self.exact_open = true;
    }

    /// 「！」を押した: そのセルを選んで右の欄を開く。
    pub fn open_exact_at(&mut self, at: (usize, usize), view: (f32, f32)) {
        self.leave_field();
        if !self.commit_edit() {
            return;
        }
        self.show_cell((self.active, at.0, at.1), view);
        self.open_exact();
    }

    /// 丸めの食い違うセルの式を、正確な値になる式に直す（ふつうの入力。元に戻せる）。
    pub fn fix_mismatch(&mut self) {
        let Some(ExactInfo::Mismatch(m, _)) = self.exact_info() else {
            return;
        };
        let Some(formula) = m.fixed_formula else {
            return;
        };
        self.begin_edit(Some(&formula));
        self.commit_edit();
    }

    /// 見えているセルだけを正確な値の表示に置き換え、食い違うセルに「！」の印を付けて幅に収め直す。
    /// 全部のセルを計算すると大きい表で重いので、写し（`SheetGrid`）は普通の文字のまま。
    pub(crate) fn exact_overlay(&self, p: &mut GridPlan) {
        let Some(wb) = self.doc.as_ref().map(|d| &d.wb) else {
            return;
        };
        if wb.precision() != Precision::ExactView {
            return;
        }
        let sheet = self.active as u32;
        let cells = &p.cells;
        // 数式の木をたどるので大きなスタックで（D-083）。
        let found = ppew_sml::on_calc_stack(|| {
            cells
                .iter()
                .enumerate()
                .filter(|(_, c)| c.caret.is_none())
                .filter_map(|(i, c)| {
                    let (row, col) = (c.at.0 as i32 + 1, c.at.1 as i32 + 1);
                    let mark = wb.rounding_mismatch(sheet, row, col).is_some();
                    let short = wb.exact_text(sheet, row, col).map(|e| e.short);
                    (mark || short.is_some()).then_some((i, mark, short))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
        let fz = self.panes();
        let (fx, fy) = (
            p.freeze_x.unwrap_or(crate::grid::HDR_W),
            p.freeze_y.unwrap_or(crate::grid::HDR_H),
        );
        for (i, mark, short) in found {
            let src = self.src();
            let Some(c) = p.cells.get_mut(i) else {
                continue;
            };
            c.mark = mark;
            let hidden = c.style.data_bar.is_some_and(|b| !b.show_value);
            if let Some(n) = src.number(c.at.0, c.at.1)
                && !hidden
            {
                let text = short.unwrap_or_else(|| src.value(c.at.0, c.at.1));
                let w = if mark { c.w - MARK_W } else { c.w };
                let text = render_format::fit_number(n, &text, c.style.fixed_fmt, c.size, w)
                    .unwrap_or(text);
                c.text = match c.style.icon {
                    Some(i) => format!("{} {text}", render_format::icon_glyph(i.icon)),
                    None => text,
                };
            }
            // 固定の部分の下に隠れた印は出さない。
            if mark
                && let Some(piece) = mark_piece(c)
                && !((c.at.1 >= fz.1 && piece.x < fx) || (c.at.0 >= fz.0 && piece.y < fy))
            {
                p.exact_marks.push((c.at, piece));
            }
        }
    }
}

fn mark_piece(c: &CellPlan) -> Option<Piece> {
    (c.w >= MARK_W && c.h > 2.0).then(|| Piece {
        x: c.left + c.w - MARK_W - 1.0,
        y: c.top + 1.0,
        w: MARK_W,
        h: (c.h - 3.0).min(16.0),
        color: theme::EXACT_MARK,
    })
}

impl SheetsApp {
    /// 表の「！」。押すと右の欄を開く（キーボードは ⌘K「正確な値を見る」と数式バーのボタン）。
    // mutants: untested — GPUI の要素とクリックの配線（window_tests の precision_ で通す）
    pub(crate) fn mark_button(
        (row, col): (usize, usize),
        p: &Piece,
        z: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        button(
            ("exact-mark", row * 16384 + col),
            format!(
                "{}{} は正確な答えと違います",
                crate::grid::col_name(col),
                row + 1
            ),
        )
        .tab_stop(false)
        .absolute()
        .left(px(p.x))
        .top(px(p.y))
        .w(px(p.w))
        .h(px(p.h))
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .bg(theme::rgb(p.color))
        .text_color(theme::rgb(theme::CELL_BG))
        .text_size(px(10.0 * z))
        .font_weight(FontWeight::BOLD)
        .child("！")
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, _, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                let view = v.layout(window).view();
                v.print_open = false;
                v.panel.reveal(Self::viewport(window).0);
                if let Phase::Ready(b) = &mut v.phase {
                    b.open_exact_at((row, col), view);
                }
                cx.notify();
            }),
        )
    }

    /// 数式バーの右に出す正確な値（押すと右の欄で全部読める）。
    // mutants: untested — GPUI の要素とクリックの配線（window_tests の precision_ で通す）
    pub(crate) fn exact_note(
        info: &ExactInfo,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let text = match info {
            ExactInfo::Mismatch(..) => "！ 正確な答えと違います".to_string(),
            ExactInfo::Full(full) => short_note(full, 48),
        };
        button("exact-note", text.clone())
            .flex_none()
            .max_w(px(420.))
            .overflow_hidden()
            .px_2()
            .text_color(theme::TEXT_MUTED)
            .child(dotted(&text))
            .on_click(cx.listener(|v, _, window, cx| {
                v.run_command(crate::command_palette::Command::ExactValue, window, cx)
            }))
    }

    // mutants: untested — GPUI の要素とクリックの配線（直し方は fix_mismatch、window_tests の precision_ で通す）
    pub(crate) fn exact_section(
        &self,
        info: &ExactInfo,
        reader: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let block = |title: &'static str, text: &str| {
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme::TEXT_MUTED)
                        .child(title),
                )
                .children(
                    wrap_digits(text, 30)
                        .into_iter()
                        .map(|l| dotted(&l).text_size(px(12.))),
                )
        };
        let sec =
            div().flex().flex_col().flex_none().gap(px(8.)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .font_weight(FontWeight::BOLD)
                            .child("正確な値"),
                    )
                    .child(notice::close_button("exact-close", "✕").on_click(
                        cx.listener(|v, _, _, cx| v.book_op(|b| b.exact_open = false, cx)),
                    )),
            );
        match info {
            ExactInfo::Full(full) => sec.child(block("分数で計算した値", full)),
            ExactInfo::Mismatch(m, now) => {
                let sec = sec
                    .child(block("正確な答え", &m.exact.full))
                    .child(block("今の答え", now));
                let why = |t: &'static str| div().text_size(px(12.)).child(t);
                if m.fixed_formula.is_none() {
                    sec.child(why(CANNOT_FIX))
                } else if reader {
                    sec.child(why(crate::reader_mode::BLOCKED))
                } else {
                    sec.child(
                        crate::panel::button("exact-fix", FIX_LABEL)
                            .on_click(cx.listener(|v, _, _, cx| v.book_op(Book::fix_mismatch, cx))),
                    )
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_digits_keeps_the_dot_with_its_digit() {
        assert_eq!(wrap_digits("12\u{307}34", 2), ["12\u{307}", "34"]);
        assert_eq!(wrap_digits("", 2), [""]);
        assert_eq!(short_note("0.3\u{307}", 48), "0.3\u{307}");
        assert_eq!(short_note("0.3\u{307}45", 3), "0.3…");
    }
}
