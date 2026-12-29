//! 右パネルの小部品（見出し・説明・横並び・小さなボタン）。

use gpui::{div, prelude::*};

use crate::theme;

pub fn heading(text: &'static str) -> gpui::Div {
    div().pt_2().text_color(theme::TEXT).child(text)
}

pub fn hint(text: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .text_xs()
        .text_color(theme::TEXT_MUTED)
        .child(text.into())
}

pub fn row() -> gpui::Div {
    div().flex().flex_wrap().items_center().gap_1()
}

pub fn button(id: impl Into<gpui::ElementId>, label: &'static str) -> gpui::Stateful<gpui::Div> {
    named_button(id, label, label)
}

/// 画面の文字（記号など）と読み上げる名前が違うボタン。
pub fn named_button(
    id: impl Into<gpui::ElementId>,
    name: &'static str,
    label: &'static str,
) -> gpui::Stateful<gpui::Div> {
    crate::button::button(id, name)
        .hover(|s| s.bg(theme::HOVER))
        .px_2()
        .py_1()
        .rounded_md()
        .border_color(theme::BORDER)
        .text_xs()
        .child(label)
}
