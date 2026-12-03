//! ボタンの共通部品。Tab で選べ（`tab_index`）、キーボードで選んだときだけ枠を出し（`focus_visible`）、
//! Enter / Space で押せる（GPUI が選ばれた要素の `on_click` に渡す）。
//! マウスで押しても選択を移さない（文字の入力は編集画面の焦点で受けるので、そこから焦点を奪わない）。

use gpui::{MouseButton, Stateful, div, prelude::*};

use crate::theme;

/// 押せるボタンの土台。見た目（余白・地・文字の大きさ・ホバー）は呼ぶ側で足す（GPUI の hover は1回しか付けられない）。
pub fn button(id: impl Into<gpui::ElementId>) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .tab_index(0)
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|s| s.border_color(theme::FOCUS))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}
