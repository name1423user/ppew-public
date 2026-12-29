//! 文書を開いていないときの画面（起動・読み込み中・失敗・パスワード）。
// mutants: untested — GPUI の要素の組み立て（道は window_tests でテスト済み）

use std::path::Path;

use gpui::{AnyElement, Context, ElementInputHandler, SharedString, canvas, div, prelude::*, px};
use ppew_ui::start::{recent_row, start_screen};
use ppew_ui::{button, icon, side, theme};

use super::{APP, button_row, card, caret, error_line, input_frame, note};
use crate::password_dialog::{self, Phase, REMEMBER_LABEL};
use crate::ui_layout::{self, SimpleScreen};
use crate::{PdfApp, State};

fn centered() -> gpui::Div {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.))
}

impl PdfApp {
    pub(super) fn start_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = button::primary("start-open", ui_layout::START_OPEN, APP)
            .on_click(cx.listener(|app, _, window, cx| app.pick_and_open(window, cx)));
        let merge = button::normal("start-merge", ui_layout::START_MERGE, APP)
            .on_click(cx.listener(|app, _, window, cx| app.merge_open(window, cx)));
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let recent = self
            .recent
            .iter()
            .enumerate()
            .map(|(i, path)| {
                let parent = path.parent().unwrap_or(Path::new(""));
                let place = home
                    .as_deref()
                    .and_then(|h| parent.strip_prefix(h).ok())
                    .map_or_else(
                        || parent.display().to_string(),
                        |d| format!("~/{}", d.display()),
                    );
                let name = path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let p = path.clone();
                recent_row(("recent", i), name, place, APP)
                    .on_click(cx.listener(move |app, _, w, cx| app.open_recent(p.clone(), w, cx)))
            })
            .collect();
        start_screen(&icon::PDF_MARK, "PPEW PDF", open, merge, recent).into_any_element()
    }

    /// 読み込み中・失敗の単純な画面（エラー文と「閉じる」だけ）。
    pub(super) fn simple_view(&self, screen: &SimpleScreen, cx: &mut Context<Self>) -> AnyElement {
        centered()
            .child(
                div()
                    .text_color(if screen.error {
                        theme::ERROR
                    } else {
                        theme::TEXT_MUTED
                    })
                    .child(screen.text),
            )
            .when(screen.open_button, |d| {
                d.child(
                    button::primary("simple-open", ui_layout::START_OPEN_OTHER, APP)
                        .on_click(cx.listener(|app, _, window, cx| app.pick_and_open(window, cx))),
                )
            })
            .when(screen.close_button, |d| {
                d.child(
                    button::normal("simple-close", "閉じる", APP)
                        .on_click(cx.listener(|_, _, window, _| window.remove_window())),
                )
            })
            .into_any_element()
    }

    /// パスワード入力。入力は伏せ字で、カーソルと IME の受け口だけ本物の欄と同じ。
    pub(super) fn password_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let State::Locked { dialog, .. } = &self.state else {
            return div().into_any_element();
        };
        let (entity, focus, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        let busy = dialog.phase() == Phase::Checking;
        // 値は渡さない（パスワード）。
        let field = ppew_ui::a11y::named(
            input_frame(true).id("password-field"),
            gpui::Role::PasswordInput,
            "パスワード",
        )
        .child(caret(&dialog.input().masked(password_dialog::MASK_MAX)))
        .child(
            canvas(
                move |b, _, _| cell.set(Some(b)),
                move |bounds, (), window, cx| {
                    window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                },
            )
            .absolute()
            .size_full(),
        );
        let card = card("パスワードが必要です")
            .child(dialog.prompt())
            .child(note("パスワード"))
            .child(field)
            .child(error_line(SharedString::from(
                dialog.notice().unwrap_or_default(),
            )))
            .child(
                side::toggle("pw-remember", REMEMBER_LABEL, dialog.remember(), APP).on_click(
                    cx.listener(|app, _, _, cx| {
                        if let State::Locked { dialog, .. } = &mut app.state {
                            dialog.toggle_remember();
                            cx.notify();
                        }
                    }),
                ),
            )
            .child(
                button_row()
                    .child(
                        button::normal("pw-cancel", "キャンセル", APP)
                            .on_click(cx.listener(|app, _, _, cx| app.password_cancel(cx))),
                    )
                    .child(
                        button::primary("pw-open", if busy { "確認中…" } else { "開く" }, APP)
                            .on_click(cx.listener(|app, _, _, cx| app.password_submit(cx))),
                    ),
            );
        centered()
            .child(self.modal_card(card, cx))
            .into_any_element()
    }
}
