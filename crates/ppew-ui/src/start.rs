//! 起動画面（ファイルなしで開いたとき）。題名の帯は呼ぶ側で `shell::title_bar` を置く。

use gpui::{Div, ElementId, FontWeight, SharedString, Stateful, div, prelude::*, px};

use crate::button::button;
use crate::icon::{self, Mark};
use crate::notice;
use crate::shell::text;
use crate::theme::{self, AppColor};

/// `new`・`open` は「新しく作る」「開く」のボタン、`recent` は新しい順の `recent_row`。
pub fn start_screen(
    mark: &Mark,
    name: &'static str,
    new: Stateful<Div>,
    open: Stateful<Div>,
    recent: Vec<Stateful<Div>>,
) -> Stateful<Div> {
    // 行の余白の分だけ外へ出し、名前を見出しの左にそろえる。
    let list = div().flex().flex_col().gap(px(2.)).mx(px(-11.));
    let list = if recent.is_empty() {
        list.child(
            div()
                .px(px(11.))
                .text_size(px(12.))
                .text_color(theme::TEXT_MUTED)
                .child("最近使ったファイルはまだありません。「開く」でファイルを選べます。"),
        )
    } else {
        list.children(recent)
    };
    div()
        .id("start")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .flex_col()
                .w(px(520.))
                .mx_auto()
                .py(px(64.))
                .gap(px(24.))
                .children(crate::crash::notice().map(|t| notice::message(notice::Kind::Warn, t)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .child(icon::mark(mark, 48.))
                        .child(
                            text(name, 22., theme::TEXT)
                                .line_height(px(30.))
                                .font_weight(FontWeight::BOLD),
                        ),
                )
                .child(div().flex().gap(px(8.)).child(new).child(open))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            text("最近使ったファイル", 12., theme::TEXT)
                                .font_weight(FontWeight::BOLD),
                        )
                        .child(list),
                ),
        )
}

/// 最近使ったファイルの1件。`place` は置き場所（長ければ「…」で切る）。
pub fn recent_row(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    place: impl Into<SharedString>,
    app: AppColor,
) -> Stateful<Div> {
    let (name, place) = (name.into(), place.into());
    button(id, name.clone())
        .aria_description(place.clone())
        .flex()
        .flex_col()
        .px(px(10.))
        .py(px(5.))
        .rounded(px(5.))
        .hover(|s| s.bg(theme::HOVER))
        .focus_visible(move |s| s.border_color(app.accent))
        .child(div().truncate().text_size(px(13.)).child(name))
        .child(
            div()
                .truncate()
                .text_size(px(11.))
                .text_color(theme::TEXT_MUTED)
                .child(place),
        )
}
