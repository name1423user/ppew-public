//! 画面の上に出す通知バー（保存の失敗・外での変更・フォントの代わりなど）の見た目。
//!
//! 文言・出す条件・消すまでの時間はアプリ側。文字の色もアプリ側で付ける（エラーは `theme::ERROR`）。

use gpui::{div, prelude::*};

use crate::theme;

/// 横いっぱいの帯。中身は `body` と、ボタン（`close_button` など）。
pub fn bar() -> gpui::Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .text_sm()
        .bg(theme::PANEL)
        .border_b_1()
        .border_color(theme::BORDER)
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
    crate::button::button(id)
        // HOVER の上の TEXT_MUTED はコントラストが足りない。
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
