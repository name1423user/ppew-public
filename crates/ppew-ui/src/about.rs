//! 「このアプリについて」（版・主なキー操作・ライセンス表記の場所）。4アプリ共通の小さな窓。
//! 別の窓にするのは、各アプリの焦点とキー処理に手を入れないため。

use gpui::{
    App, Bounds, Context, FocusHandle, MenuItem, Render, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, size,
};

use crate::dialog::dialog;
use crate::{button, theme};

/// リポジトリの VERSION（末尾の改行つき）。
pub const VERSION: &str = include_str!("../../../VERSION");

pub struct About {
    pub name: &'static str,
    pub accent: theme::AppColor,
    /// (操作, Mac のキー, ほかの OS のキー)。
    pub keys: &'static [(&'static str, &'static str, &'static str)],
}

gpui::actions!(ppew_about, [MenuAbout]);

/// アプリメニューの項目。`cx.set_menus` の前に呼ぶ。
pub fn menu_item(about: &'static About, cx: &mut App) -> MenuItem {
    cx.on_action(move |_: &MenuAbout, cx: &mut App| cx.defer(move |cx| open(about, cx)));
    MenuItem::action(format!("{} について", about.name), MenuAbout)
}

/// 開いていれば閉じる。終了の処理は、アプリの窓でないこの窓を残さないよう先に呼ぶ。
pub fn close(cx: &mut App) {
    crate::mirror::close(cx);
    for w in cx.windows() {
        if let Some(h) = w.downcast::<AboutView>() {
            let _ = h.update(cx, |_, window, _| window.remove_window());
        }
    }
}

pub fn open(about: &'static About, cx: &mut App) {
    for w in cx.windows() {
        if let Some(h) = w.downcast::<AboutView>() {
            let _ = h.update(cx, |_, window, _| window.activate_window());
            return;
        }
    }
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(480.), px(520.)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("{} について", about.name).into()),
                ..Default::default()
            }),
            is_resizable: false,
            ..Default::default()
        },
        |window, cx| {
            let view = cx.new(|cx| AboutView {
                about,
                focus: cx.focus_handle(),
            });
            window.focus(&view.read(cx).focus.clone(), cx);
            view
        },
    );
    if let Err(e) = opened {
        eprintln!("ウィンドウを開けませんでした: {e:#}");
    }
}

pub struct AboutView {
    about: &'static About,
    focus: FocusHandle,
}

impl Render for AboutView {
    // mutants: untested — GPUI の要素の組み立て
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mac = cfg!(target_os = "macos");
        let keys = self.about.keys.iter().map(|&(what, m, other)| {
            div()
                .flex()
                .justify_between()
                .child(what)
                .child(if mac { m } else { other })
        });
        let body = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(format!("版 {}", VERSION.trim()))
            .child(div().pt(px(6.)).child("主なキー操作"))
            .children(keys)
            .child(div().pt(px(6.)).child(if mac {
                "ライセンス表記: アプリ（.app）の中の Contents/Resources/THIRD-PARTY-LICENSES.txt"
            } else {
                "ライセンス表記: アプリと同じフォルダの THIRD-PARTY-LICENSES.txt"
            }));
        let ok = button::primary("about-close", "閉じる", self.about.accent)
            .on_click(|_, window, _| window.remove_window());
        div().size_full().bg(theme::BACKGROUND).child(dialog(
            &self.focus,
            self.about.name,
            body,
            vec![ok],
            |_, window, _| window.remove_window(),
        ))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_the_workspace_version() {
        assert_eq!(super::VERSION.trim(), env!("CARGO_PKG_VERSION"));
    }
}
