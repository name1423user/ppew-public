//! 紙の上に浮く小さな検索の箱（モックアップ Pdf の検索）。
// mutants: untested — GPUI の要素の組み立て（決まりは search_ui、道は window_tests でテスト済み）

use gpui::{Context, Div, FontWeight, SharedString, div, prelude::*, px};
use ppew_ui::menu::menu_bar;
use ppew_ui::{button, icon, shell, side, theme};

use super::{LIST_ROWS, list_window, snippet};
use crate::screen::{APP, float_shadow, note};
use crate::{Field, PdfApp};

impl PdfApp {
    pub(crate) fn search_box_view(&self, cx: &mut Context<Self>) -> Option<Div> {
        let s = &self.search;
        if !s.open {
            return None;
        }
        let step = |id: &'static str, glyph, name, forward| {
            shell::icon_button(id, glyph, name, false, APP)
                .on_click(cx.listener(move |app, _, _, cx| app.search_step(forward, cx)))
        };
        let mac = cfg!(target_os = "macos");
        let prev = if mac {
            "前へ（⇧⌘G）"
        } else {
            "前へ（Ctrl+Shift+G）"
        };
        let next = if mac {
            "次へ（⌘G）"
        } else {
            "次へ（Ctrl+G）"
        };
        let prev = step("search-prev", icon::UP, prev, false);
        let next = step("search-next", icon::DOWN, next, true);
        let close = shell::icon_button("search-close", icon::CLOSE, "検索を閉じる", false, APP)
            .on_click(cx.listener(|app, _, window, cx| {
                app.close_search(cx);
                window.focus(&app.focus, cx);
            }));
        let mut hits = div()
            .id("search-hits")
            .max_h(px(240.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(1.))
            .track_scroll(&s.list);
        let window = list_window(s.hits.len(), s.current, LIST_ROWS);
        // 当たりが変わったときだけ送る（毎回だと手で送った一覧が戻る）。
        if s.listed.replace(s.current) != s.current
            && let Some(c) = s.current
        {
            s.list.scroll_to_item(c - window.start);
        }
        for i in window {
            let h = &s.hits[i];
            let (before, word, after) = snippet(&h.line, h.start, h.end);
            hits = hits.child(
                button::button(
                    ("hit-row", i),
                    format!("{}ページ: {before}{word}{after}", h.page + 1),
                )
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .h(px(26.))
                .rounded(px(5.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(px(12.))
                .hover(|s| s.bg(theme::HOVER))
                .when(s.current == Some(i), |b| b.bg(APP.tint))
                .child(
                    div()
                        .flex_none()
                        .text_color(theme::TEXT_MUTED)
                        .child(SharedString::from(format!("{}ページ", h.page + 1))),
                )
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .overflow_hidden()
                        .child(SharedString::from(before))
                        .child(
                            div()
                                .font_weight(FontWeight::BOLD)
                                .text_color(APP.accent)
                                .child(SharedString::from(word)),
                        )
                        .child(div().min_w_0().truncate().child(SharedString::from(after))),
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.search.current = Some(i);
                    app.show_current_hit();
                    cx.notify();
                })),
            );
        }
        Some(
            menu_bar(div())
                .absolute()
                .top(px(12.))
                .right(px(16.))
                .w(px(320.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(theme::BORDER)
                .bg(theme::RAISE)
                .shadow(float_shadow())
                .text_color(theme::TEXT)
                // 下の紙に押下やホイールを通さない。
                .occlude()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(self.text_box(Field::Search, 0, cx).flex_1())
                        .child(prev)
                        .child(next)
                        .child(close),
                )
                .child(
                    side::toggle("search-case", "大文字と小文字を区別", s.case_sensitive, APP)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.search.case_sensitive = !app.search.case_sensitive;
                            app.run_search(cx);
                        })),
                )
                .child(note(s.message()))
                .child(hits),
        )
    }
}
