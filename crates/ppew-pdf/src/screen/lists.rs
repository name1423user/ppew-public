//! 左の欄（ページ一覧・しおり・検索・添付）と、検索・ページ番号の入力欄。
// mutants: untested — GPUI の要素の組み立て（決まりは各モジュールでテスト済み）

use gpui::{
    Context, Div, ElementInputHandler, MouseButton, SharedString, Stateful, canvas, div,
    prelude::*, px,
};
use ppew_ui::line_input::LineInput;
use ppew_ui::menu::menu_bar;
use ppew_ui::{button, side, theme};

use super::{APP, input_frame, note};
use crate::navigation::OutlineState;
use crate::ui_layout::{self, LeftTab};
use crate::{Field, PdfApp, attachments_ui, search_ui};

/// 左の欄の幅（docs/UI-DESIGN.md の Writer と同じ）。
pub(crate) const LEFT_W: f32 = ui_layout::LEFT_W;

impl PdfApp {
    pub(super) fn left_panel(&self, cx: &mut Context<Self>) -> Div {
        let tab = self.tab;
        let mut tabs = side::tabs();
        for (i, t) in LeftTab::ALL.into_iter().enumerate() {
            tabs = tabs.child(
                side::tab(("left-tab", i), t.label(), t == tab, APP).on_click(cx.listener(
                    move |app, _, _, cx| {
                        app.tab = t;
                        cx.notify();
                    },
                )),
            );
        }
        let body = div()
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_hidden()
            .p(px(8.));
        let body = match tab {
            LeftTab::Pages => self.pages_list(body, cx),
            LeftTab::Outline => self.outline_list(body, cx),
            LeftTab::Search => self.search_list(body, cx),
            LeftTab::Attachments => self.attachments_list(body, cx),
        };
        menu_bar(
            div()
                .w(px(LEFT_W))
                .flex_none()
                .flex()
                .flex_col()
                .bg(theme::PANEL)
                .border_r_1()
                .border_color(theme::BORDER),
        )
        .child(tabs)
        // ページ一覧は中の行だけが流れる。他の一覧はここで流す。
        .child(if tab == LeftTab::Pages {
            body.flex_1().into_any_element()
        } else {
            div()
                .id(("left-scroll", tab as usize))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(body)
                .into_any_element()
        })
    }

    /// 一覧の1行（押すと移動する）。
    pub(crate) fn list_row(
        id: (&'static str, usize),
        label: String,
        indent: f32,
        selected: bool,
    ) -> Stateful<Div> {
        button::button(id)
            .pl(px(indent + 6.0))
            .pr(px(6.0))
            .h(px(26.0))
            .flex()
            .items_center()
            .text_size(px(12.0))
            .whitespace_nowrap()
            .overflow_hidden()
            .rounded(px(5.0))
            .hover(|s| s.bg(theme::HOVER))
            .when(selected, |b| b.bg(APP.tint).text_color(APP.accent))
            .child(SharedString::from(label))
    }

    fn outline_list(&self, body: Div, cx: &mut Context<Self>) -> Div {
        if let Some(text) = self.outline.notice() {
            return body.child(note(text));
        }
        let OutlineState::Ready(rows) = &self.outline else {
            return body;
        };
        let mut body = body;
        for (i, r) in rows.iter().enumerate().take(500) {
            let row = Self::list_row(("outline-row", i), r.title.clone(), r.indent, false);
            body = body.child(match r.page {
                Some(p) => row.on_click(cx.listener(move |app, _, _, cx| app.go_to(p, cx))),
                None => row.text_color(theme::TEXT_MUTED).cursor_default(),
            });
        }
        match ui_layout::more_note(rows.len(), 500) {
            Some(n) => body.child(note(n)),
            None => body,
        }
    }

    fn attachments_list(&self, body: Div, cx: &mut Context<Self>) -> Div {
        use attachments_ui::SaveState;
        let Some(r) = &self.attachments else {
            return body.child(note(ui_layout::LOADING_TEXT));
        };
        if let Some(t) = attachments_ui::list_notice(r) {
            return body.child(note(t));
        }
        let mut body = body.gap(px(8.0));
        match &self.save {
            SaveState::Idle => {}
            SaveState::Message(t) => body = body.child(note(*t)),
            SaveState::AskOverwrite { index, path } => {
                let (i, path) = (*index, path.clone());
                body =
                    body.child(note(attachments_ui::OVERWRITE_TITLE)).child(
                        super::row()
                            .child(button::normal("att-overwrite", "上書き", APP).on_click(
                                cx.listener(move |app, _, _, cx| {
                                    app.write_attachment(i, path.clone(), true, cx)
                                }),
                            ))
                            .child(button::normal("att-cancel", "やめる", APP).on_click(
                                cx.listener(|app, _, _, cx| {
                                    app.save = SaveState::Idle;
                                    cx.notify();
                                }),
                            )),
                    );
            }
        }
        if let Ok(list) = r {
            for (i, a) in list.iter().enumerate().take(attachments_ui::MAX_ROWS) {
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .child(SharedString::from(attachments_ui::row_label(a))),
                        )
                        .child(div().flex().child(
                            button::normal(("att-save", i), "保存", APP).on_click(
                                cx.listener(move |app, _, _, cx| app.save_attachment(i, cx)),
                            ),
                        )),
                );
            }
            if let Some(n) = ui_layout::more_note(list.len(), attachments_ui::MAX_ROWS) {
                body = body.child(note(n));
            }
        }
        body
    }

    fn search_list(&self, body: Div, cx: &mut Context<Self>) -> Div {
        let s = &self.search;
        let mut body = body
            .gap(px(8.0))
            .child(self.text_box(Field::Search, 0, cx))
            .child(
                super::row()
                    .child(
                        button::normal("search-prev", "前へ", APP)
                            .on_click(cx.listener(|app, _, _, cx| app.search_step(false, cx))),
                    )
                    .child(
                        button::normal("search-next", "次へ", APP)
                            .on_click(cx.listener(|app, _, _, cx| app.search_step(true, cx))),
                    ),
            )
            .child(
                side::toggle("search-case", "大文字と小文字を区別", s.case_sensitive, APP)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.search.case_sensitive = !app.search.case_sensitive;
                        app.run_search(cx);
                    })),
            )
            .child(note(s.message()));
        for i in search_ui::list_window(s.hits.len(), s.current, search_ui::LIST_ROWS) {
            let h = &s.hits[i];
            let label = format!(
                "{}  {}",
                h.page + 1,
                h.line.chars().take(40).collect::<String>()
            );
            body = body.child(
                Self::list_row(("hit-row", i), label, 0.0, s.current == Some(i)).on_click(
                    cx.listener(move |app, _, _, cx| {
                        app.search.current = Some(i);
                        app.show_current_hit();
                        cx.notify();
                    }),
                ),
            );
        }
        body
    }

    /// 入力欄。開いている欄には文字とカーソルを出し、打った文字をここで受ける。
    /// 閉じている欄は `idle`（ページ番号なら今のページ）を出し、押すと開く。
    pub(super) fn text_box(
        &self,
        field: Field,
        idle: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let search = field == Field::Search;
        let input: &LineInput = if search {
            &self.search.input
        } else {
            &self.page_input
        };
        let (id, handle) = if search {
            ("search-field", self.search_focus.clone())
        } else {
            ("page-field", self.page_focus.clone())
        };
        let frame = input_frame(self.field == field)
            .id(id)
            .debug_selector(move || id.into())
            .track_focus(&handle)
            .tab_index(0)
            .focus_visible(|s| s.border_color(APP.accent))
            .min_w_0()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, window, cx| {
                    app.form_commit();
                    app.field = field;
                    if field == Field::Page {
                        app.page_input = LineInput::default();
                    }
                    let h = if search {
                        &app.search_focus
                    } else {
                        &app.page_focus
                    };
                    window.focus(h, cx);
                    cx.notify();
                }),
            );
        if self.field != field {
            let empty = search && input.text().is_empty();
            let shown = match field {
                Field::Search if empty => "検索語".to_string(),
                Field::Search => input.text().to_string(),
                _ => idle.to_string(),
            };
            return frame
                .text_color(if empty {
                    theme::TEXT_MUTED
                } else {
                    theme::TEXT
                })
                .child(SharedString::from(shown));
        }
        let (entity, focus, cell) = (cx.entity(), handle, self.input_bounds.clone());
        let text = input.text();
        let (before, after) = text.split_at(input.cursor().min(text.len()));
        let composing = input.is_composing();
        frame
            .child(
                div()
                    .when(composing, |d| d.underline())
                    .child(SharedString::from(before.to_string())),
            )
            .child(div().flex_none().w(px(1.0)).h(px(14.0)).bg(APP.accent))
            .child(
                div()
                    .when(composing, |d| d.underline())
                    .child(SharedString::from(after.to_string())),
            )
            .child(
                canvas(
                    move |b, _, _| cell.set(Some(b)),
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}
