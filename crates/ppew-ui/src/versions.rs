//! 前の版をのぞく（UX-01）の共通部品: 下の目盛りと「この時／いま」の欄。中身の読み方・違いの出し方は
//! アプリごと（Sheets はセル）。控えの一覧は [`crate::files::versions_of`]。

use gpui::{Context, SharedString, Stateful, div, prelude::*, px};

use crate::button::button;
use crate::theme::{self, AppColor};

/// どれだけ前か（時刻は 1970 年からのミリ秒）。時差の計算をしないで済むように、経った時間で出す。
pub fn ago(now: u128, then: u128) -> String {
    let s = now.saturating_sub(then) / 1000;
    match s {
        0..60 => format!("{s}秒前"),
        60..3600 => format!("{}分前", s / 60),
        3600..86400 => format!("{}時間前", s / 3600),
        _ => format!("{}日前", s / 86400),
    }
}

/// 下の目盛り。左が古い。右端の「いま」は印だけ（押せない）。`labels` の番号を `pick` に渡す。
/// ボタンの id は `version-<番号>`。
pub fn timeline<V: 'static>(
    labels: Vec<SharedString>,
    selected: Option<usize>,
    app: AppColor,
    pick: fn(&mut V, usize, &mut gpui::Window, &mut Context<V>),
    cx: &mut Context<V>,
) -> Stateful<gpui::Div> {
    let dot = |on: bool| {
        div()
            .size(px(9.))
            .rounded_full()
            .border_1()
            .border_color(if on { app.accent } else { theme::EDGE })
            .when(on, |d| d.bg(app.accent))
    };
    let line = || div().flex_1().min_w(px(8.)).h(px(1.)).bg(theme::BORDER);
    let mut row = div()
        .id("version-timeline")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .w_full()
        .h(px(52.))
        .px(px(12.))
        .overflow_x_scroll()
        .bg(theme::PANEL)
        .border_t_1()
        .border_color(theme::BORDER)
        .text_size(px(11.));
    for (i, label) in labels.into_iter().enumerate() {
        let on = selected == Some(i);
        row = row
            .child(
                button(("version", i), label.clone())
                    .aria_toggled(on.into())
                    .flex()
                    .flex_col()
                    .flex_none()
                    .items_center()
                    .gap(px(3.))
                    .px(px(6.))
                    .py(px(3.))
                    .rounded(px(5.))
                    .hover(|s| s.bg(theme::HOVER))
                    .when(on, |d| d.bg(app.tint))
                    .text_color(theme::muted_on(on))
                    .child(dot(on))
                    .child(label)
                    .on_click(cx.listener(move |v, _, w, cx| pick(v, i, w, cx))),
            )
            .child(line());
    }
    row.child(
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(3.))
            .text_color(theme::TEXT_MUTED)
            .child(dot(false))
            .child("いま"),
    )
}

/// 「この時／いま」の1件。`title` は場所（セル番地など）。空の中身は「（空）」。
pub fn compare(title: impl Into<SharedString>, then: &str, now: &str) -> gpui::Div {
    let side =
        |head: &'static str, text: &str| {
            let empty = text.is_empty();
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_color(theme::TEXT_MUTED).child(head))
                .child(div().truncate().text_color(theme::muted_on(!empty)).child(
                    SharedString::from(if empty { "（空）" } else { text }.to_string()),
                ))
        };
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .text_xs()
        .child(div().text_color(theme::TEXT).child(title.into()))
        .child(
            div()
                .flex()
                .gap(px(8.))
                .child(side("この時", then))
                .child(side("いま", now)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_ago_steps() {
        let at = |s: u128| ago(s * 1000, 0);
        assert_eq!(
            [
                at(0),
                at(59),
                at(60),
                at(3599),
                at(3600),
                at(86399),
                at(86400)
            ],
            [
                "0秒前",
                "59秒前",
                "1分前",
                "59分前",
                "1時間前",
                "23時間前",
                "1日前"
            ]
        );
        assert_eq!(ago(0, 5000), "0秒前");
    }
}
