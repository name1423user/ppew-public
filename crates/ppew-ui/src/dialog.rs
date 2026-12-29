//! ダイアログと、重ねて出す物（ダイアログ・メニュー）のキー操作。寸法は docs/UI-DESIGN.md。
//!
//! 開くときは呼ぶ側が `window.focus(&handle, cx)`、閉じたら元の焦点へ戻す。
//! ここで止めるキーは Esc と Tab だけ（中の入力欄の文字入力を壊さない）。
//! 開いている間の ⌘Z などは、呼ぶ側のキー処理で捨てる。

use std::rc::Rc;

use gpui::{
    App, Deferred, Div, ElementId, FocusHandle, FontWeight, MouseButton, Role, SharedString,
    Stateful, Window, deferred, div, prelude::*, px, rgba,
};

use crate::a11y::named;
use crate::menu::float_shadow;
use crate::theme;

type Close = dyn Fn(&(), &mut Window, &mut App);

/// Tab を `scope` の中で回す。
fn cycle(scope: &FocusHandle, back: bool, window: &mut Window, cx: &mut App) {
    // shortcut: 画面全体の Tab の順を、中に戻るまで進める。止まる所が 4096 を超える画面では箱に戻るだけ。
    for _ in 0..4096 {
        if back {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        if scope.contains_focused(window, cx) && !scope.is_focused(window) {
            return;
        }
    }
    window.focus(scope, cx);
}

/// `el` に焦点を持たせ、Esc で閉じ、Tab（`arrows` なら ↑↓ も）を中で回す。
pub(crate) fn overlay_keys(el: Div, focus: &FocusHandle, arrows: bool, close: Rc<Close>) -> Div {
    let scope = focus.clone();
    el.track_focus(focus).on_key_down(move |e, window, cx| {
        match e.keystroke.key.as_str() {
            "escape" => close(&(), window, cx),
            "tab" => cycle(&scope, e.keystroke.modifiers.shift, window, cx),
            "up" if arrows => cycle(&scope, true, window, cx),
            "down" if arrows => cycle(&scope, false, window, cx),
            _ => return,
        }
        cx.stop_propagation();
    })
}

/// 後ろを暗くして中央に出す。`shell::root()` の子として足す。
/// `buttons` は右下に左から並ぶ（`button::normal`、最後に `button::primary`）。
/// 長い文は `body` に `div().child(..)` で入れると折り返す。
pub fn dialog(
    focus: &FocusHandle,
    title: impl Into<SharedString>,
    body: impl IntoElement,
    buttons: impl IntoIterator<Item = Stateful<Div>>,
    on_close: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> Deferred {
    let title: SharedString = title.into();
    let panel = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .w(px(440.))
        .p(px(20.))
        .rounded(px(10.))
        .border_1()
        .border_color(theme::BORDER)
        .bg(theme::PANEL)
        .shadow(float_shadow())
        .child(
            div()
                .text_size(px(16.))
                .line_height(px(24.))
                .font_weight(FontWeight::BOLD)
                .child(title.clone()),
        )
        .child(div().text_size(px(12.)).child(body))
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .pt(px(4.))
                .children(buttons),
        );
    let backdrop = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000099))
        .font_family(theme::UI_FONT)
        .text_color(theme::TEXT)
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(named(
            overlay_keys(panel, focus, false, Rc::new(on_close)).id(ElementId::Name(title.clone())),
            Role::Dialog,
            title,
        ));
    // メニューや余白の札より上。
    deferred(backdrop).with_priority(2)
}
