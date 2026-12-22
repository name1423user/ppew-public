//! ボタンの共通部品。Tab で選べ（`tab_index`）、キーボードで選んだときだけ枠を出し（`focus_visible`）、
//! Enter / Space で押せる（GPUI が選ばれた要素の `on_click` に渡す）。
//! マウスで押しても選択を移さない（文字の入力は編集画面の焦点で受けるので、そこから焦点を奪わない）。

use gpui::{ElementId, FontWeight, MouseButton, SharedString, Stateful, div, prelude::*, px};

use crate::theme::{self, AppColor};

/// 押せるボタンの土台。見た目（余白・地・文字の大きさ・ホバー）は呼ぶ側で足す（GPUI の hover は1回しか付けられない）。
pub fn button(id: impl Into<gpui::ElementId>) -> Stateful<gpui::Div> {
    let id = id.into();
    let name = id.clone();
    div()
        .id(id)
        // テストが場所を探す名前（`testkit/window.rs`）。通常のビルドでは何もしない。
        .debug_selector(move || name.to_string())
        .tab_index(0)
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|s| s.border_color(theme::FOCUS))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}

fn labelled(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<gpui::Div> {
    button(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(28.))
        .px(px(11.))
        .gap(px(6.))
        .rounded(px(5.))
        .text_size(px(12.))
        .whitespace_nowrap()
        .child(label.into())
}

/// 新しい画面の主ボタン。枠はアプリの色の地で見えるように TEXT のまま。
pub fn primary(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    app: AppColor,
) -> Stateful<gpui::Div> {
    labelled(id, label)
        .bg(app.accent)
        .text_color(theme::INK)
        .font_weight(FontWeight::BOLD)
        .hover(|s| s.opacity(0.9))
}

/// 新しい画面のふつうのボタン。
pub fn normal(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    app: AppColor,
) -> Stateful<gpui::Div> {
    labelled(id, label)
        .focus_visible(move |s| s.border_color(app.accent))
        .bg(theme::RAISE)
        .text_color(theme::TEXT)
        .hover(|s| s.bg(theme::HOVER))
}
