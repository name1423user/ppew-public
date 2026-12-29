//! 新しい画面の右の欄の部品。寸法は docs/UI-DESIGN.md。
//!
//! 数値の欄の中身は呼ぶ側の要素を受ける（文字の入力と IME は `line_input` を持つアプリが受ける）。

use gpui::{
    Div, ElementId, FontWeight, IntoElement, Rgba, Role, SharedString, Stateful, div, prelude::*,
    px,
};

use crate::button::{button, button_as};
use crate::icon::{self, icon};
use crate::shell::{spacer, text, tip};
use crate::theme::{self, AppColor};

pub fn panel() -> Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .w(px(273.))
        .bg(theme::PANEL)
        .border_l_1()
        .border_color(theme::BORDER)
}

/// 見出しの切り替えの帯。中に `tab` を並べる。
pub fn tabs() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(41.))
        .px(px(10.))
        .border_b_1()
        .border_color(theme::BORDER)
}

pub fn tab(
    id: impl Into<ElementId>,
    label: &'static str,
    on: bool,
    app: AppColor,
) -> Stateful<Div> {
    let color = if on { theme::TEXT } else { theme::TEXT_MUTED };
    let line = if on {
        app.accent
    } else {
        gpui::transparent_black().into()
    };
    button_as(id, Role::Tab, label)
        .aria_selected(on)
        .flex()
        .h_full()
        // 下線を帯の区切り線に接させる。
        .border_b_0()
        .focus_visible(move |s| s.border_color(app.accent))
        // 下線は内側に引く（外の枠はキーボードの枠に使う）。
        .child(
            div()
                .flex()
                .items_center()
                .h_full()
                .px(px(7.))
                .border_b_2()
                .border_color(line)
                .child(text(label, 12., color).when(on, |s| s.font_weight(FontWeight::BOLD))),
        )
}

/// 欄のまとまり（小見出し付き、下に線）。
pub fn section(title: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .pt(px(14.))
        .pb(px(16.))
        .px(px(16.))
        .border_b_1()
        .border_color(theme::BORDER)
        .child(text(title, 12., theme::TEXT).font_weight(FontWeight::BOLD))
}

/// 見出し（幅 64）と中身の1行。
pub fn row(label: &'static str, body: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .min_h(px(28.))
        .gap(px(8.))
        .child(text(label, 12., theme::TEXT_MUTED).w(px(64.)).flex_none())
        .child(div().flex().flex_1().min_w_0().gap(px(6.)).child(body))
}

fn field(id: impl Into<ElementId>, role: Role, name: impl Into<SharedString>) -> Stateful<Div> {
    button_as(id, role, name)
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .h(px(28.))
        .px(px(8.))
        .gap(px(4.))
        .rounded(px(5.))
        .border_color(theme::BORDER)
        .bg(theme::BACKGROUND)
}

/// 数値の欄。押してもフォーカスは移らないので、呼ぶ側が `.on_click` で入力へ移す。`label`・`unit` は空でよい。
/// `name` は読み上げる名前。値は呼ぶ側で `.aria_value(..)`。
pub fn number(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    label: &'static str,
    value: impl IntoElement,
    unit: &'static str,
    app: AppColor,
) -> Stateful<Div> {
    field(id, Role::TextInput, name)
        .cursor_text()
        .focus_visible(move |s| s.border_color(app.accent))
        .child(text(label, 11., theme::TEXT_MUTED))
        .child(spacer())
        // 欄より長い文は枠で切り、打っている末尾を見せる。
        .child(
            div()
                .min_w_0()
                .flex()
                .justify_end()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(px(12.))
                .child(value),
        )
        .child(text(unit, 11., theme::TEXT_MUTED))
}

/// 選ぶ欄。`name` は欄の名前（今の値は読み上げの値になる）。
pub fn drop(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    value: impl Into<SharedString>,
    app: AppColor,
) -> Stateful<Div> {
    let value = value.into();
    field(id, Role::ComboBox, name)
        .aria_value(value.clone())
        .hover(|s| s.bg(theme::HOVER))
        .focus_visible(move |s| s.border_color(app.accent))
        .justify_between()
        .child(div().min_w_0().truncate().text_size(px(12.)).child(value))
        .child(icon(icon::DOWN, 12., theme::TEXT_MUTED))
}

/// 並んだ切り替えの枠。中に `pick_item` か `pick_icon` を並べる。
pub fn pick() -> Div {
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .h(px(28.))
        .rounded(px(5.))
        .border_1()
        .border_color(theme::BORDER)
        .bg(theme::BACKGROUND)
        .overflow_hidden()
}

fn pick_base(
    id: impl Into<ElementId>,
    name: &'static str,
    on: bool,
    app: AppColor,
) -> Stateful<Div> {
    button(id, name)
        .aria_toggled(on.into())
        .focus_visible(move |s| s.border_color(app.accent))
        .flex()
        .flex_auto()
        .items_center()
        .justify_center()
        .px(px(5.))
        .when(on, |s| s.bg(theme::HOVER))
}

pub fn pick_item(
    id: impl Into<ElementId>,
    label: &'static str,
    on: bool,
    app: AppColor,
) -> Stateful<Div> {
    let color = if on { theme::TEXT } else { theme::TEXT_MUTED };
    pick_base(id, label, on, app).child(text(label, 12., color))
}

pub fn pick_icon(
    id: impl Into<ElementId>,
    glyph: &'static str,
    name: &'static str,
    on: bool,
    app: AppColor,
) -> Stateful<Div> {
    let color = if on { theme::TEXT } else { theme::TEXT_MUTED };
    pick_base(id, name, on, app)
        .child(icon(glyph, 16., color))
        .tooltip(tip(name))
}

/// 色見本。`name` はツールチップに出す（色だけで伝えない）。
pub fn swatch(
    id: impl Into<ElementId>,
    color: Rgba,
    name: &'static str,
    on: bool,
    app: AppColor,
) -> Stateful<Div> {
    button(id, name)
        .aria_toggled(on.into())
        .focus_visible(move |s| s.border_color(app.accent))
        .flex_none()
        .size(px(20.))
        .rounded_full()
        .border_color(theme::EDGE)
        .when(on, |s| s.border_2().border_color(theme::TEXT))
        .bg(color)
        .tooltip(tip(name))
}

/// オンオフ。つまみの位置でも状態が分かる。
pub fn toggle(
    id: impl Into<ElementId>,
    label: &'static str,
    on: bool,
    app: AppColor,
) -> Stateful<Div> {
    let (track, knob) = if on {
        (app.accent, theme::INK)
    } else {
        (theme::HOVER, theme::TEXT_MUTED)
    };
    button_as(id, Role::Switch, label)
        .aria_toggled(on.into())
        .flex()
        .items_center()
        .justify_between()
        .min_h(px(28.))
        .rounded(px(5.))
        .focus_visible(move |s| s.border_color(app.accent))
        .child(text(label, 12., theme::TEXT))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .when(on, |s| s.justify_end())
                .w(px(30.))
                .h(px(18.))
                .px(px(3.))
                .rounded_full()
                .bg(track)
                .child(div().size(px(12.)).rounded_full().bg(knob)),
        )
}
