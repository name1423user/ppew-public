//! 画面の上に出す通知バー（保存の失敗・外での変更・フォントの代わりなど）の見た目。
//!
//! 文言・出す条件・消すまでの時間はアプリ側。文字の色もアプリ側で付ける（エラーは `theme::ERROR`）。

use gpui::{SharedString, div, prelude::*, px};

use crate::icon::{self, icon};
use crate::theme::{self, AppColor};

/// 帯の種類。印の形も変えるので、色だけに頼らない。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Error,
    Warn,
    Info,
}

/// 印＋文の帯。右に置く操作のボタンと `close_button` は呼ぶ側が `.child` で足す。
pub fn message(kind: Kind, text: impl Into<SharedString>) -> gpui::Div {
    let (glyph, color) = match kind {
        Kind::Error => (icon::ERROR, theme::ERROR),
        Kind::Warn => (icon::WARNING, theme::WARN),
        Kind::Info => (icon::INFO, theme::TEXT_MUTED),
    };
    bar()
        .child(icon(glyph, 16., color))
        .child(body(text.into()))
}

/// 横いっぱいの帯。中身は `body` と、ボタン（`close_button` など）。
pub fn bar() -> gpui::Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        // 長い文は折り返して帯が伸びる。
        .min_h(px(36.))
        .px(px(12.))
        .py(px(3.))
        .text_size(px(12.))
        .text_color(theme::TEXT)
        .bg(theme::RAISE)
        .border_b_1()
        .border_color(theme::BORDER)
}

/// 帯の操作のボタン。帯と同じ地なので、枠で形を見せる。
pub fn action(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    app: AppColor,
) -> gpui::Stateful<gpui::Div> {
    crate::button::normal(id, label, app).border_color(theme::EDGE)
}

/// 帯の文（残りの幅に入れる）。
pub fn body(text: impl IntoElement) -> gpui::Div {
    div().flex_1().min_w_0().child(text)
}

/// 帯を閉じるボタン。
pub fn close_button(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
) -> gpui::Stateful<gpui::Div> {
    // 「✕」は読み上げると意味が伝わらない。
    let name = if label == "✕" { "閉じる" } else { label };
    crate::button::button(id, name)
        // 乗った所の文字は TEXT で目立たせる。
        .hover(|s| s.bg(theme::HOVER).text_color(theme::TEXT))
        .px_2()
        .rounded_sm()
        .text_color(theme::TEXT_MUTED)
        .child(label)
}

/// 知らせの文（エラーは「エラー: 」を前に付ける）。
pub fn text(text: &str, error: bool) -> String {
    if error {
        format!("エラー: {text}")
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notice_text_prefixes_errors() {
        assert_eq!(
            text("保存できませんでした", true),
            "エラー: 保存できませんでした"
        );
        assert_eq!(text("書き出しました", false), "書き出しました");
    }
}
