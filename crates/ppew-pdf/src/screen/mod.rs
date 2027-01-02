//! 画面の組み立て（題名の帯・道具バー・左右の欄・状態の帯）。並べ方と寸法は docs/UI-DESIGN.md。
//! 押した後の動きは main.rs と各モジュール。
// mutants: untested — GPUI の要素の組み立て（決まりは各モジュールで、道は window_tests でテスト済み）

mod chrome;
mod lists;
mod start;

pub(crate) use chrome::tool_icon;

use gpui::{
    BoxShadow, Context, Div, FontWeight, SharedString, Stateful, Window, div, prelude::*, px, rgba,
};
use ppew_ui::line_input::{LineInput, halves};
use ppew_ui::{button, shell, theme};

use crate::ui_layout::SimpleScreen;
use crate::{PdfApp, State};

pub(crate) const APP: theme::AppColor = theme::PDF;

/// 道具バーの1段目で選ぶ種類。2段目にその道具が並ぶ（モックアップと同じ）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ToolTab {
    #[default]
    Annot,
    Form,
    Sign,
    Page,
    Text,
    Ocr,
}

/// 浮いた物の影（`ppew_ui::menu` の物と同じ値。あちらは非公開）。
pub(crate) fn float_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(12.), rgba(0x00000080).into()).blur_radius(px(32.))]
}

/// 文字とカーソル（縦線）。選んだ部分は塗る。
pub(crate) fn caret(input: &LineInput) -> Div {
    let (before, after) = halves(input, APP.tint);
    div()
        .flex()
        .items_center()
        .child(before)
        .child(div().flex_none().w(px(1.0)).h(px(14.0)).bg(APP.accent))
        .child(after)
}

/// 入力欄の枠。打っている欄はアプリの色。
pub(crate) fn input_frame(active: bool) -> Div {
    div()
        .relative()
        .flex()
        .items_center()
        .h(px(28.0))
        .px(px(8.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(if active { APP.accent } else { theme::BORDER })
        .bg(theme::BACKGROUND)
        .text_size(px(12.0))
}

/// 補足の文。
pub(crate) fn note(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(11.0))
        .text_color(theme::TEXT_MUTED)
        .child(text.into())
}

/// 失敗の文（無くても高さを取って、下のボタンが動かないようにする）。
pub(crate) fn error_line(text: impl Into<SharedString>) -> Div {
    div()
        .min_h(px(18.0))
        .text_size(px(12.0))
        .text_color(theme::ERROR)
        .child(text.into())
}

/// 選ぶと色が付くボタン。
pub(crate) fn chip(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    on: bool,
) -> Stateful<Div> {
    button::normal(id, label, APP).when(on, |b| b.bg(APP.tint).border_color(APP.accent))
}

/// ダイアログの中身の箱。
pub(crate) fn card(title: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .w(px(440.0))
        .p(px(20.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(theme::BORDER)
        .bg(theme::PANEL)
        .text_color(theme::TEXT)
        .text_size(px(12.0))
        .child(
            div()
                .text_size(px(16.0))
                .line_height(px(24.0))
                .font_weight(FontWeight::BOLD)
                .child(title),
        )
}

/// ダイアログの下に並ぶボタン（右寄せ。主なボタンは最後）。
pub(crate) fn button_row() -> Div {
    div().flex().justify_end().gap(px(8.0)).pt(px(4.0))
}

/// 横に並べる。
pub(crate) fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.0))
}

/// 後ろを暗くして中央に出す。
pub(crate) fn backdrop(card: impl IntoElement) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .bg(rgba(0x00000099))
        // 低い窓では中を送って、下のボタンまで届くようにする。
        .child(
            div()
                .id("dialog-scroll")
                .max_h_full()
                .overflow_y_scroll()
                .py(px(8.0))
                .child(card),
        )
}

impl Render for PdfApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = shell::root()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_drop(cx.listener(Self::open_dropped));
        // 起動・読み込み中・失敗の画面でもキーが届くように、最初に根へ焦点を当てる。
        if !self.focused {
            self.focused = true;
            window.focus(&self.focus, cx);
        }
        self.release_images(window, cx);
        if !matches!(self.state, State::Ready(_)) {
            let simple = match &self.state {
                State::Loading => Some(SimpleScreen::loading()),
                State::Failed(t) => Some(SimpleScreen::failed(t)),
                _ => None,
            };
            let body = match (&self.state, simple) {
                (_, Some(screen)) => self.simple_view(&screen, cx),
                (State::Locked { .. }, _) => self.password_view(cx),
                _ => self.start_view(cx),
            };
            return root
                .child(self.title_bar(cx))
                .children(self.error_bar(cx))
                .child(body)
                .children(self.merge_view(cx));
        }
        if let Some(v) = &self.versions {
            return root.child(self.versions_view(v, cx));
        }
        self.sync_field(window);
        self.palette_sync();
        self.refs_sync(cx);
        self.watch_edits(window, cx);
        let width: f32 = window.viewport_size().width.into();
        let height: f32 = window.viewport_size().height.into();
        self.view_px = self.panels.view(width, height);
        self.pages_frame();
        // 格子を出している間は、下の紙を描かない。
        let grid = self.page_grid_shown();
        let layout = (!grid)
            .then(|| self.pump(window.scale_factor(), cx))
            .flatten();
        // この描画で描く画像も覚えておく（次の描画までに入れ替わっても手放せる）。
        self.release_images(window, cx);
        let mut body = div().flex_1().min_h_0().flex();
        if self.panels.left_visible() {
            body = body.child(self.left_panel(cx));
        }
        body = body.child(if grid {
            self.page_grid(cx).into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .flex()
                .child(self.page_area(layout, cx))
                .children(self.search_box_view(cx))
                .children(self.peek_view(cx))
                .into_any_element()
        });
        if self.panels.right_visible() {
            body = body.child(self.right_panel(cx));
        }
        root.child(self.title_bar(cx))
            .children((!self.panels.reader).then(|| self.tool_bar(cx)))
            .children((!self.panels.reader).then(|| self.sub_bar(width, cx)))
            .children(self.panels.reader.then(|| self.reader_bar(cx)))
            .children(self.notice_bars(cx))
            .child(body)
            .child(self.status_bar(cx))
            .children(self.page_menu(window, cx))
            .children(self.context_view(cx))
            .children(self.annot_text_view(cx))
            .children(self.palette_view(cx))
            .children(self.sign_view(cx))
            .children(self.sig_view(cx))
            .children(self.merge_view(cx))
            .children(self.summary_view(cx))
            .children(self.preflight_view(cx))
    }
}
