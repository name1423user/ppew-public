//! 新しい画面の外枠の部品（題名の帯・道具バー・状態の帯）。寸法は docs/UI-DESIGN.md。
//!
//! 押す部品は `Stateful<Div>` を返すので、呼ぶ側で `.on_click` を足す。帯は `Div` なので中身を `.child` で足す。
//! ホバーは道具・アイコン・検索の窓の部品が付ける（GPUI では1回しか付けられないので呼ぶ側で足さない）。`mode` には無い。

use gpui::{
    App, Context, Div, ElementId, FontWeight, Rgba, SharedString, Stateful, TitlebarOptions,
    Window, div, point, prelude::*, px,
};

use crate::button::{button, button_as};
use crate::icon::{self, Mark, icon};
use crate::theme::{self, AppColor};

/// 題名の帯を自分で描くウィンドウの設定。
pub fn titlebar_options(title: impl Into<SharedString>) -> TitlebarOptions {
    TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: true,
        traffic_light_position: Some(point(px(14.), px(12.))),
    }
}

/// 画面全体の土台（縦に帯と中身を積む）。
pub fn root() -> Div {
    div()
        // 重ねる物（ダイアログ・⌘K の窓）の位置の基準。
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .bg(theme::BACKGROUND)
        .text_color(theme::TEXT)
        .font_family(theme::UI_FONT)
        .text_size(px(13.))
        .line_height(px(18.))
}

/// 1行の文字。
pub fn text(s: impl Into<SharedString>, size: f32, color: Rgba) -> Div {
    div()
        .text_size(px(size))
        .text_color(color)
        .whitespace_nowrap()
        .child(s.into())
}

/// 残りの幅を空ける。
pub fn spacer() -> Div {
    div().flex_1()
}

/// 題名の帯: 信号の丸の場所・アプリの印・ファイル名。右側は呼ぶ側で足す。
pub fn title_bar(mark: &Mark, file: impl Into<SharedString>) -> Div {
    title_bar_with(
        mark,
        text(file, 13., theme::TEXT).font_weight(FontWeight::MEDIUM),
    )
}

/// ファイル名の所に部品を置く `title_bar`（文書名のメニューなど）。
pub fn title_bar_with(mark: &Mark, file: impl IntoElement) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .h(px(38.))
        .pl(px(if cfg!(target_os = "macos") { 86. } else { 14. }))
        .pr(px(10.))
        .gap(px(12.))
        .bg(theme::PANEL)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_w_0()
                .child(icon::mark(mark, 18.))
                .child(file),
        )
}

/// 保存の表示。失敗はアイコンと文の両方を変えて伝える。
pub fn save_state(glyph: &'static str, label: impl Into<SharedString>, error: bool) -> Div {
    let color = if error {
        theme::ERROR
    } else {
        theme::TEXT_MUTED
    };
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .child(icon(glyph, 12., color))
        .child(text(label, 12., color))
}

/// 編集／閲覧の切り替えの枠。中に `mode` を並べる。
pub fn mode_switch() -> Div {
    div()
        .flex()
        .items_center()
        .h(px(26.))
        .p(px(2.))
        .rounded(px(6.))
        .bg(theme::BACKGROUND)
}

pub fn mode(
    id: impl Into<ElementId>,
    glyph: &'static str,
    label: &'static str,
    on: bool,
    app: AppColor,
) -> Stateful<Div> {
    let color = if on { theme::TEXT } else { theme::TEXT_MUTED };
    button(id, label)
        .aria_toggled(on.into())
        .flex()
        .items_center()
        .h(px(22.))
        .px(px(9.))
        .gap(px(5.))
        .rounded(px(4.))
        .when(on, |s| s.bg(theme::HOVER))
        .focus_visible(move |s| s.border_color(app.accent))
        .child(icon(glyph, 13., color))
        .child(text(label, 12., color))
}

/// 道具バー。
pub fn tool_bar() -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .h(px(47.))
        .px(px(10.))
        .gap(px(2.))
        .bg(theme::PANEL)
        .border_b_1()
        .border_color(theme::BORDER)
}

/// 道具バーの区切り線。
pub fn sep() -> Div {
    div()
        .w(px(1.))
        .h(px(20.))
        .mx(px(5.))
        .flex_none()
        .bg(theme::BORDER)
}

fn tool_base(
    id: impl Into<ElementId>,
    name: &'static str,
    on: bool,
    app: AppColor,
) -> Stateful<Div> {
    button(id, name)
        .when(on, |s| s.aria_toggled(true.into()))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(30.))
        .gap(px(6.))
        .rounded(px(5.))
        .when(on, |s| s.bg(app.tint))
        .hover(|s| s.bg(theme::HOVER))
        .focus_visible(move |s| s.border_color(app.accent))
}

/// 道具バーのボタン（アイコン＋名前）。`on` はいま効いている道具。
pub fn tool(
    id: impl Into<ElementId>,
    glyph: &'static str,
    label: &'static str,
    on: bool,
    app: AppColor,
) -> Stateful<Div> {
    let color = if on { app.accent } else { theme::TEXT };
    // 枠の 1px を引いて左右の余白 9。
    tool_base(id, label, on, app)
        .px(px(8.))
        .child(icon(glyph, 16., color))
        .child(text(label, 12., color))
}

/// アイコンだけのボタン。`name` はツールチップに出す。
pub fn icon_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    name: &'static str,
    on: bool,
    app: AppColor,
) -> Stateful<Div> {
    let color = if on { app.accent } else { theme::TEXT };
    tool_base(id, name, on, app)
        .px(px(6.))
        .child(icon(glyph, 16., color))
        .tooltip(tip(name))
}

/// 数を −／＋ で変える欄。`minus`・`plus` は `zoom_button` に `.on_click` を付けた物。
/// `value` は単位まで含めた表示（例: 「11 pt」）。範囲の丸めは呼ぶ側。
pub fn stepper(value: impl Into<SharedString>, minus: Stateful<Div>, plus: Stateful<Div>) -> Div {
    let value = text(value, 12., theme::TEXT)
        .min_w(px(44.))
        .flex()
        .justify_center();
    stepper_with(value, minus, plus)
}

/// `stepper` の値の所を、押して打てる欄などの要素にする。
pub fn stepper_with(value: impl IntoElement, minus: Stateful<Div>, plus: Stateful<Div>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .mx(px(4.))
        .h(px(30.))
        .rounded(px(5.))
        .border_1()
        .border_color(theme::BORDER)
        .bg(theme::BACKGROUND)
        .child(minus)
        .child(value)
        .child(plus)
}

/// 検索の窓（⌘K）。狭い画面では呼ぶ側で `.w(..)` を縮める。
pub fn search_box(id: impl Into<ElementId>, app: AppColor) -> Stateful<Div> {
    let key = if cfg!(target_os = "macos") {
        "⌘K"
    } else {
        "Ctrl+K"
    };
    button_as(id, gpui::Role::Button, "機能を検索")
        .flex()
        .flex_none()
        .items_center()
        .w(px(208.))
        .h(px(30.))
        .mx(px(6.))
        .pl(px(9.))
        .pr(px(8.))
        .gap(px(8.))
        .rounded(px(5.))
        .border_color(theme::BORDER)
        .bg(theme::BACKGROUND)
        .hover(|s| s.bg(theme::HOVER))
        .focus_visible(move |s| s.border_color(app.accent))
        .child(icon(icon::SEARCH, 14., theme::TEXT_MUTED))
        .child(text("機能を検索", 12., theme::TEXT_MUTED).flex_1())
        .child(text(key, 11., theme::TEXT_MUTED))
}

/// 状態の帯。
pub fn status_bar() -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .h(px(29.))
        .pl(px(16.))
        .pr(px(8.))
        .gap(px(16.))
        .bg(theme::PANEL)
        .border_t_1()
        .border_color(theme::BORDER)
        .text_size(px(12.))
        .text_color(theme::TEXT_MUTED)
        .whitespace_nowrap()
}

/// 状態の帯の拡大・縮小（小さいアイコンだけのボタン）。
pub fn zoom_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    name: &'static str,
    app: AppColor,
) -> Stateful<Div> {
    tool_base(id, name, false, app)
        .w(px(24.))
        .h(px(22.))
        .child(icon(glyph, 12., theme::TEXT))
        .tooltip(tip(name))
}

struct Tip(&'static str);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        text(self.0, 11., theme::TEXT)
            .font_family(theme::UI_FONT)
            .px(px(8.))
            .py(px(4.))
            .rounded(px(5.))
            .border_1()
            .border_color(theme::BORDER)
            .bg(theme::RAISE)
    }
}

/// `.tooltip(tip("名前"))` に渡す。
pub fn tip(name: &'static str) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    move |_, cx| cx.new(|_| Tip(name)).into()
}
