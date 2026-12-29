//! 出す前の点検（UX-02）の右の欄。見つける決まりは `ppew_sml` の `Workbook::preflight`。
//! 一覧を出して、押した所へ移るだけ。表は変えない。

use gpui::{Context, FontWeight, div, prelude::*, px};
use ppew_sml::PreflightFinding;
use ppew_ui::button::button;
use ppew_ui::notice;

use crate::sheet_view::Book;
use crate::{SheetsApp, theme};

pub const NOTHING: &str = "見直す物は見つかりませんでした";

impl Book {
    /// 欄を開いて調べる。ほかの道具の欄は閉じる。
    pub fn open_preflight(&mut self) {
        if self.reader || self.doc.is_none() {
            return;
        }
        self.leave_field();
        if !self.commit_edit() {
            return;
        }
        self.close_find();
        self.filter = None;
        self.cond.open = false;
        self.valid.open = false;
        self.clean = None;
        self.whatif = None;
        self.explain = None;
        self.chart_sel = None;
        self.preflight = Some(Vec::new());
        self.refresh_preflight();
    }

    /// 欄が開いていれば調べ直す。
    /// shortcut: 編集のたびに全部のシートを見る。大きな本で遅ければ「もう一度調べる」にする。
    pub(crate) fn refresh_preflight(&mut self) {
        if self.preflight.is_none() {
            return;
        }
        let Some(doc) = &mut self.doc else {
            return;
        };
        match doc.read(|wb, _| wb.preflight()) {
            Ok(v) => self.preflight = Some(v),
            Err(e) => {
                self.preflight = None;
                self.notice = Some(e);
            }
        }
    }

    /// 一覧の `i` 件目の所へ移る（非表示のシートは移れない）。
    pub fn preflight_go(&mut self, i: usize, view: (f32, f32)) {
        let Some(f) = self.preflight.as_ref().and_then(|v| v.get(i)) else {
            return;
        };
        if let Some((r, c)) = f.cell {
            self.show_cell((f.sheet, r, c), view);
        }
    }
}

impl SheetsApp {
    // mutants: untested — GPUI の要素とクリックの配線（移り方は preflight_go、window_tests でテスト済み）
    pub(crate) fn preflight_section(
        &self,
        found: &[PreflightFinding],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut sec = div().flex().flex_col().flex_none().gap(px(8.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .child("出す前の点検"),
                )
                .child(
                    notice::close_button("preflight-close", "✕")
                        .on_click(cx.listener(|v, _, _, cx| v.book_op(|b| b.preflight = None, cx))),
                ),
        );
        if found.is_empty() {
            return sec.child(div().text_size(px(12.)).child(NOTHING));
        }
        for (i, f) in found.iter().enumerate() {
            let row = button(("preflight-item", i), f.message.clone())
                .text_size(px(11.))
                .child(f.message.clone());
            sec = sec.child(if f.cell.is_some() {
                row.hover(|s| s.bg(theme::HOVER)).on_click(
                    cx.listener(move |v, _, w, cx| v.grid_op(|b, vp| b.preflight_go(i, vp), w, cx)),
                )
            } else {
                row
            });
        }
        sec
    }
}
