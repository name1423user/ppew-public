//! 印刷の設定の欄（AC-026）: 用紙・向き・拡大縮小・印刷範囲。変更は本の操作（元に戻せる・.xlsx に残る）。

use gpui::{Context, FontWeight, div, prelude::*, px};
use ppew_sml::{Edit, PrintSetupInfo};
use ppew_ui::{notice, panel};

use crate::command_palette::Command;
use crate::sheet_view::Book;
use crate::ui_layout::{self, Rect, Whole};
use crate::{SheetsApp, pdf_export, theme};

/// (xlsx の paperSize, 名前)。
const PAPERS: [(u32, &str); 5] = [
    (9, "A4"),
    (8, "A3"),
    (11, "A5"),
    (1, "レター"),
    (5, "リーガル"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScaleChoice {
    Percent,
    OnePage,
    /// 横 1 ページ（すべての列）。
    Columns,
    /// 縦 1 ページ（すべての行）。
    Rows,
}

const SCALES: [(ScaleChoice, &str); 4] = [
    (ScaleChoice::Percent, "拡大率"),
    (ScaleChoice::OnePage, "1ページに収める"),
    (ScaleChoice::Columns, "全列を1ページ"),
    (ScaleChoice::Rows, "全行を1ページ"),
];

/// いまの設定に当たる選び方（ページ数を2以上にした本はどれでもない）。
pub fn scale_choice(s: &PrintSetupInfo) -> Option<ScaleChoice> {
    if !s.fit_to_page {
        return Some(ScaleChoice::Percent);
    }
    match (s.fit_to_width_pages, s.fit_to_height) {
        (Some(1), Some(1)) => Some(ScaleChoice::OnePage),
        (Some(1), None) => Some(ScaleChoice::Columns),
        (None, Some(1)) => Some(ScaleChoice::Rows),
        _ => None,
    }
}

pub fn choose_scale(s: &mut PrintSetupInfo, c: ScaleChoice) {
    let (w, h) = match c {
        ScaleChoice::Percent => (None, None),
        ScaleChoice::OnePage => (Some(1), Some(1)),
        ScaleChoice::Columns => (Some(1), None),
        ScaleChoice::Rows => (None, Some(1)),
    };
    s.fit_to_page = c != ScaleChoice::Percent;
    s.fit_to_width = w.is_some();
    s.fit_to_width_pages = w;
    s.fit_to_height = h;
}

/// 拡大率を 10% 刻みで1段動かす（10〜400%）。
pub fn step_scale(s: &mut PrintSetupInfo, up: bool) {
    let now = s.scale_pct.unwrap_or(100);
    let next = if up {
        now / 10 * 10 + 10
    } else {
        now.saturating_sub(1) / 10 * 10
    };
    s.scale_pct = Some(next.clamp(10, 400));
}

/// 選択を印刷範囲にする。列・行まるごとの選択は使っている所まで（100万行を印刷しない）。
pub fn area_of(
    r: &Rect,
    whole: Option<Whole>,
    (rows, cols): (usize, usize),
) -> (u32, u32, u32, u32) {
    let (mut r1, mut c1) = (r.r1, r.c1);
    if matches!(whole, Some(Whole::Cols | Whole::All)) {
        r1 = r1.min(rows.saturating_sub(1)).max(r.r0);
    }
    if matches!(whole, Some(Whole::Rows | Whole::All)) {
        c1 = c1.min(cols.saturating_sub(1)).max(r.c0);
    }
    (r.r0 as u32, r.c0 as u32, r1 as u32, c1 as u32)
}

impl Book {
    /// 表示中のシートの印刷設定（本の無いデモは既定）。
    pub fn print_info(&self) -> PrintSetupInfo {
        self.doc
            .as_ref()
            .map(|d| d.wb.print_setup(self.active as u32))
            .unwrap_or_default()
    }

    /// PDF に使う設定（`prints`）を本の今の設定にする。
    pub fn sync_prints(&mut self) {
        if let Some(d) = &self.doc {
            self.prints = (0..self.sheets.len())
                .map(|i| pdf_export::PrintSetup::from_info(&d.wb.print_setup(i as u32)))
                .collect();
        }
    }

    /// 表示中のシートの印刷設定を変える。変わらなければ何もしない。
    pub fn set_print(&mut self, change: impl FnOnce(&mut PrintSetupInfo)) {
        self.leave_field();
        if self.reader || !self.commit_edit() {
            return;
        }
        let mut setup = self.print_info();
        let old = setup.clone();
        change(&mut setup);
        let sheet = self.active as u32;
        let Some(doc) = self.doc.as_mut().filter(|_| setup != old) else {
            return;
        };
        match doc.apply(Edit::SetPrint { sheet, setup }) {
            Ok(a) => {
                self.note_applied(&a);
                self.changed(&a.warnings);
            }
            Err(msg) => self.notice = Some(msg),
        }
    }

    pub fn set_print_area_from_selection(&mut self) {
        let r = self.sel.rect(self.state.sel);
        let area = area_of(&r, self.sel.whole, self.src().used());
        self.set_print(|s| s.print_area = Some(area));
    }

    /// 欄を出す前に、同じ場所を使うほかの欄を閉じる。
    pub fn clear_panels_for_print(&mut self) {
        self.leave_field();
        self.close_find();
        self.filter = None;
        self.cond.open = false;
        self.valid.open = false;
        self.clean = None;
        self.explain = None;
        self.whatif = None;
        self.chart_sel = None;
    }

    /// 印刷の欄を出せるか（ほかの欄を開いている間と閲覧モードは出さない）。
    pub fn print_panel_free(&self) -> bool {
        let p = self.panel_plan();
        !(self.reader || p.find || p.filter || p.cond || p.valid)
            && self.clean.is_none()
            && !self.explain_visible()
            && !self.whatif_visible()
    }
}

impl SheetsApp {
    // mutants: untested — 欄を開く配線（閉じる欄は Book::clear_panels_for_print）
    pub(crate) fn open_print(&mut self, cx: &mut Context<Self>) {
        self.print_open = true;
        self.book_op(Book::clear_panels_for_print, cx);
    }

    /// 右の欄の「印刷の設定」。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（中身は Book::set_print と上の純関数でテスト済み）
    pub(crate) fn print_section(&self, b: &Book, cx: &mut Context<Self>) -> gpui::Div {
        let s = b.print_info();
        let button = |id: (&'static str, usize), label: &'static str, pressed: bool| {
            let name = match label {
                "−" => "縮小率を下げる",
                "＋" => "縮小率を上げる",
                _ => label,
            };
            panel::named_button(id, name, label).when(pressed, |d| {
                d.aria_toggled(true.into())
                    .bg(theme::SELECT_FILL)
                    .border_color(theme::SELECT_BORDER)
            })
        };
        let set = |el: gpui::Stateful<gpui::Div>,
                   change: Box<dyn Fn(&mut PrintSetupInfo)>,
                   cx: &mut Context<Self>| {
            el.on_click(cx.listener(move |v, _, _, cx| v.book_op(|b| b.set_print(&change), cx)))
        };

        let mut papers = panel::row();
        for (i, (n, name)) in PAPERS.into_iter().enumerate() {
            let el = button(("print-paper", i), name, s.paper.unwrap_or(9) == n);
            papers = papers.child(set(el, Box::new(move |s| s.paper = Some(n)), cx));
        }
        let mut orient = panel::row();
        for (i, (land, name)) in [(false, "縦"), (true, "横")].into_iter().enumerate() {
            let el = button(("print-orient", i), name, s.landscape == land);
            orient = orient.child(set(el, Box::new(move |s| s.landscape = land), cx));
        }
        let now = scale_choice(&s);
        let mut scales = panel::row();
        for (i, (c, name)) in SCALES.into_iter().enumerate() {
            let el = button(("print-scale", i), name, now == Some(c));
            scales = scales.child(set(el, Box::new(move |s| choose_scale(s, c)), cx));
        }
        let percent = (now == Some(ScaleChoice::Percent)).then(|| {
            panel::row()
                .child(set(
                    button(("print-step", 0), "−", false),
                    Box::new(|s| step_scale(s, false)),
                    cx,
                ))
                .child(div().child(format!("{}%", s.scale_pct.unwrap_or(100))))
                .child(set(
                    button(("print-step", 1), "＋", false),
                    Box::new(|s| step_scale(s, true)),
                    cx,
                ))
        });
        let area = s.print_area.map_or_else(
            || "使っている範囲すべて".to_string(),
            |(r0, c0, r1, c1)| {
                ui_layout::name_box(&Rect {
                    r0: r0 as usize,
                    c0: c0 as usize,
                    r1: r1 as usize,
                    c1: c1 as usize,
                })
            },
        );
        let areas = panel::row()
            .child(button(("print-area", 0), "選択範囲にする", false).on_click(
                cx.listener(|v, _, _, cx| v.book_op(Book::set_print_area_from_selection, cx)),
            ))
            .when(s.print_area.is_some(), |d| {
                d.child(set(
                    button(("print-area", 1), "解除", false),
                    Box::new(|s| s.print_area = None),
                    cx,
                ))
            });
        let run = |id, label, c: Command, cx: &mut Context<Self>| {
            button(id, label, false)
                .on_click(cx.listener(move |v, _, window, cx| v.run_command(c, window, cx)))
        };

        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .debug_selector(|| "print-panel".into())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .font_weight(FontWeight::BOLD)
                            .child("印刷の設定"),
                    )
                    .child(
                        notice::close_button("print-close", "✕").on_click(cx.listener(
                            |v, _, _, cx| {
                                v.print_open = false;
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(panel::hint(format!("シート: {}", b.current().0)))
            .child(panel::heading("用紙"))
            .child(papers)
            .child(panel::heading("向き"))
            .child(orient)
            .child(panel::heading("拡大縮小"))
            .child(scales)
            .children(percent)
            .child(panel::heading("印刷範囲"))
            .child(panel::hint(area))
            .child(areas)
            .child(panel::heading("出力"))
            .child(
                panel::row()
                    .child(run(("print-run", 0), "印刷", Command::Print, cx))
                    .child(run(
                        ("print-run", 1),
                        "PDF に書き出す",
                        Command::ExportPdf,
                        cx,
                    )),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn print_ui_scale_choices_round_trip() {
        let mut s = PrintSetupInfo::default();
        for (c, _) in SCALES {
            choose_scale(&mut s, c);
            assert_eq!(scale_choice(&s), Some(c));
        }
        s.fit_to_width_pages = Some(2);
        assert_eq!(scale_choice(&s), None);
    }

    #[test]
    fn print_ui_scale_steps_and_limits() {
        let mut s = PrintSetupInfo::default();
        step_scale(&mut s, false);
        assert_eq!(s.scale_pct, Some(90));
        s.scale_pct = Some(95);
        step_scale(&mut s, true);
        assert_eq!(s.scale_pct, Some(100));
        s.scale_pct = Some(400);
        step_scale(&mut s, true);
        assert_eq!(s.scale_pct, Some(400));
        s.scale_pct = Some(10);
        step_scale(&mut s, false);
        assert_eq!(s.scale_pct, Some(10));
    }

    #[test]
    fn print_ui_whole_selection_stops_at_used() {
        let r = Rect {
            r0: 0,
            c0: 1,
            r1: 1_048_575,
            c1: 2,
        };
        assert_eq!(area_of(&r, Some(Whole::Cols), (10, 5)), (0, 1, 9, 2));
        assert_eq!(area_of(&r, None, (10, 5)), (0, 1, 1_048_575, 2));
    }
}
