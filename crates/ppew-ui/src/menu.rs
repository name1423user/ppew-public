//! 押した部品の下に出るメニュー。寸法は docs/UI-DESIGN.md。
//!
//! 開くときは呼ぶ側が `window.focus(&handle, cx)`、閉じたら元の焦点へ戻す。
//! Esc と外を押すと `on_close`。外を押した操作はそこで止め、下のボタンや紙には渡さない。
//! ただし `menu_anchor` のボタンを左で押したときはそのまま渡し、呼ぶ側の `on_click` で決める
//! （開いているもののボタンなら閉じる、別のなら閉じて開く）。だから開くボタンは必ず `menu_anchor` で包む。
//! メニューでないボタンも並ぶ帯は `menu_bar` で包む（閉じるのと同時に、押したボタンが効く）。
//! 候補を選んだときに閉じるのも呼ぶ側の `on_click`。

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Anchor, App, BoxShadow, Div, ElementId, FocusHandle, MouseButton, MouseDownEvent, Pixels,
    Point, Role, SharedString, Stateful, Window, anchored, deferred, div, prelude::*, px, rgba,
};

use crate::button::button_as;
use crate::dialog::overlay_keys;
use crate::shell::{spacer, text};
use crate::theme;

thread_local! {
    /// 最後にメニューのボタンを左で押した位置（画面は1スレッド）。
    static ON_BUTTON: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    /// 最後に `menu_bar` の上を左で押した位置。
    static ON_BAR: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
}

/// この押し下げは、メニューのボタンに渡すものか。
fn for_button(e: &MouseDownEvent, on_button: Option<Point<Pixels>>) -> bool {
    e.button == MouseButton::Left && on_button == Some(e.position)
}

/// 道具バーなど、メニューを開いたままでもボタンが1回で効く帯。外を押したのがこの上なら、メニューを閉じて、
/// 押した操作はそのままボタンに渡す。
pub fn menu_bar(bar: Div) -> Div {
    bar.capture_any_mouse_down(|e, _, _| {
        if e.button == MouseButton::Left {
            ON_BAR.set(Some(e.position));
        }
    })
}

/// 浮いた物の影。
pub(crate) fn float_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(12.), rgba(0x00000080).into()).blur_radius(px(32.))]
}

/// `trigger`（開くボタン）を包み、開いていれば下に `menu` を出す。画面の端では内側に寄せる。
pub fn menu_anchor(trigger: impl IntoElement, menu: Option<Div>) -> Div {
    anchor_at(trigger, menu, false)
}

fn anchor_at(trigger: impl IntoElement, menu: Option<Div>, up: bool) -> Div {
    div()
        .relative()
        .flex_none()
        // Capture は描いた順に呼ばれ、メニューは後から描くので、外押しの判定より先に記録される。
        .capture_any_mouse_down(|e, _, _| {
            if e.button == MouseButton::Left {
                ON_BUTTON.set(Some(e.position));
            }
        })
        .child(trigger)
        .when_some(menu, |d, menu| {
            // 開いている間はボタンに乗っていない扱いにして、説明の吹き出しがメニューに重ならないようにする。
            // 押し下げはメニューの外と同じに扱い、閉じる。
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .capture_any_mouse_down(|_, _, _| ON_BUTTON.set(None)),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .map(|d| if up { d.bottom_full() } else { d.top_full() })
                    .child(
                        deferred(
                            anchored()
                                .anchor(if up {
                                    Anchor::BottomLeft
                                } else {
                                    Anchor::TopLeft
                                })
                                .snap_to_window_with_margin(px(8.))
                                .child(if up { menu.mb(px(4.)) } else { menu.mt(px(4.)) }),
                        )
                        // ダイアログの中でも上に出す。
                        .with_priority(3),
                    ),
            )
        })
}

/// 下の帯のボタン用: 開いていれば `trigger` の上に `menu` を出す。
pub fn menu_anchor_up(trigger: impl IntoElement, menu: Option<Div>) -> Div {
    anchor_at(trigger, menu, true)
}

/// メニューの箱。中に `menu_row`・`menu_row_off`・`menu_sep` を並べる。
pub fn menu(
    focus: &FocusHandle,
    width: f32,
    on_close: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> Div {
    let close = Rc::new(on_close);
    let outside = close.clone();
    let panel = div()
        .flex()
        .flex_col()
        .w(px(width))
        .p(px(6.))
        .rounded(px(8.))
        .border_1()
        .border_color(theme::BORDER)
        .bg(theme::RAISE)
        .shadow(float_shadow())
        .font_family(theme::UI_FONT)
        .text_color(theme::TEXT)
        .occlude()
        .on_mouse_down_out(move |e, window, cx| {
            if !for_button(e, ON_BUTTON.get()) {
                if !for_button(e, ON_BAR.get()) {
                    cx.stop_propagation();
                }
                outside(&(), window, cx);
            }
        });
    overlay_keys(panel, focus, true, close)
}

/// 行が多いとき（書体・スタイルの一覧）の、縦にスクロールする箱。`menu` の中に入れて行を足す。
/// `max_h` は呼ぶ側が窓の高さから決める。
// shortcut: ↑↓ で隠れた行へ移っても追いかけてスクロールしない。要るなら行の番号と ScrollHandle を持つ。
pub fn menu_scroll(id: impl Into<ElementId>, max_h: f32) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .max_h(px(max_h))
        .overflow_y_scroll()
}

/// 1行。右の補足 `note` は空でよい。
pub fn menu_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    note: impl Into<SharedString>,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let note: SharedString = note.into();
    let row = button_as(id, Role::MenuItem, label.clone());
    let row = if note.is_empty() {
        row
    } else {
        row.aria_description(note.clone())
    };
    row.hover(|s| s.bg(theme::HOVER))
        .flex()
        .flex_none()
        .items_center()
        .h(px(30.))
        .px(px(9.))
        .gap(px(12.))
        .rounded(px(5.))
        .child(text(label, 12., theme::TEXT))
        .child(spacer())
        .child(text(note, 11., theme::TEXT_MUTED))
}

/// 押せない行。`why` に理由を書く（薄い色だけで伝えない）。
pub fn menu_row_off(label: impl Into<SharedString>, why: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(30.))
        // 押せる行の枠の分（1px）をそろえる。
        .px(px(10.))
        .gap(px(12.))
        .child(text(label, 12., theme::TEXT_MUTED))
        .child(spacer())
        .child(text(why, 11., theme::TEXT_MUTED))
}

/// 区切り線。
pub fn menu_sep() -> Div {
    div()
        .flex_none()
        .h(px(1.))
        .my(px(5.))
        .mx(px(4.))
        .bg(theme::BORDER)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    #[test]
    fn only_left_press_on_a_menu_button_passes() {
        let at = point(px(10.), px(20.));
        let press = |button| MouseDownEvent {
            button,
            position: at,
            ..Default::default()
        };
        assert!(for_button(&press(MouseButton::Left), Some(at)));
        assert!(!for_button(&press(MouseButton::Right), Some(at)));
        assert!(!for_button(&press(MouseButton::Left), None));
        let elsewhere = Some(point(px(11.), px(20.)));
        assert!(!for_button(&press(MouseButton::Left), elsewhere));
    }
}
