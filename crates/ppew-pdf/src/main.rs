//! PPEW PDF の入口。引数のファイルを開いて1ページ目を出す（PD-M1-2c）。

// 配布版を Windows でダブルクリックしたとき、黒いコンソール窓を出さない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod page_view;
mod render_cache;
mod ui_layout;

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    App, Bounds, Context, Image, ImageFormat, ObjectFit, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, img, prelude::*, px, size,
};
use ppew_ui::{panel, theme};
use ui_layout::{LeftTab, Panels};

enum State {
    NoFile,
    Loading,
    Shown(Arc<Image>),
    Failed(&'static str),
}

struct PdfApp {
    state: State,
    panels: Panels,
    tab: LeftTab,
}

impl PdfApp {
    fn new(path: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let Some(path) = path else {
            return Self {
                state: State::NoFile,
                panels: Panels::default(),
                tab: LeftTab::default(),
            };
        };
        // 読み込みと描画は裏で行い、画面の入力を止めない。
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { page_view::open_first_page(&path) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state = match result {
                    Ok(p) => State::Shown(Arc::new(Image::from_bytes(ImageFormat::Bmp, p.bmp))),
                    Err(text) => State::Failed(text),
                };
                cx.notify();
            });
        })
        .detach();
        Self {
            state: State::Loading,
            panels: Panels::default(),
            tab: LeftTab::default(),
        }
    }
}

impl PdfApp {
    fn start_screen(&self) -> gpui::Div {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(div().text_color(theme::TEXT).child("PPEW PDF"))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(panel::button("start-open", ui_layout::START_OPEN))
                    .child(panel::button("start-merge", ui_layout::START_MERGE)),
            )
            .child(panel::heading("最近のファイル"))
            .child(panel::hint(ui_layout::RECENT_EMPTY))
    }

    fn page_area(&self) -> gpui::Div {
        let base = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_center()
            .text_color(theme::TEXT_MUTED);
        match &self.state {
            State::NoFile => base.child("PDF ファイルを引数に指定してください"),
            State::Loading => base.child("開いています…"),
            State::Failed(text) => base.text_color(theme::ERROR).child(*text),
            // ページは PDF の色のまま（ダークにしない）。
            State::Shown(image) => base.child(
                img(image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            ),
        }
    }

    fn toolbar(&self, narrow: bool, cx: &mut Context<Self>) -> gpui::Div {
        let mut bar = div()
            .h(px(ui_layout::TOOLBAR_H))
            .flex_none()
            .px_2()
            .flex()
            .items_center()
            .gap_1()
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER);
        if narrow {
            bar = bar.child(panel::button("toggle-left", "一覧").on_click(cx.listener(
                |app, _, _, cx| {
                    app.panels.toggle_left();
                    cx.notify();
                },
            )));
        }
        for (i, name) in ui_layout::TOOLS.iter().enumerate() {
            let b = panel::button(("tool", i), name);
            bar = bar.child(if *name == "閲覧" {
                b.on_click(cx.listener(|app, _, _, cx| {
                    app.panels.reader = true;
                    cx.notify();
                }))
            } else {
                b
            });
        }
        bar = bar.child(div().flex_1()).child(
            div()
                .text_xs()
                .text_color(theme::TEXT_MUTED)
                .child(ui_layout::SEARCH_HINT),
        );
        if narrow {
            bar = bar.child(panel::button("toggle-right", "設定").on_click(cx.listener(
                |app, _, _, cx| {
                    app.panels.toggle_right();
                    cx.notify();
                },
            )));
        }
        bar
    }

    fn left_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        let tab = self.tab;
        div()
            .w(px(ui_layout::LEFT_W))
            .flex_none()
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::BORDER)
            .child(
                panel::button("left-tab", "ページ一覧 / しおり").on_click(cx.listener(
                    |app, _, _, cx| {
                        app.tab = app.tab.toggled();
                        cx.notify();
                    },
                )),
            )
            .child(panel::heading(tab.label()))
            .child(panel::hint(match tab {
                LeftTab::Pages => "ページがここに並びます",
                LeftTab::Outline => "しおりはありません",
            }))
    }

    fn right_panel(&self) -> gpui::Div {
        div()
            .w(px(ui_layout::RIGHT_W))
            .flex_none()
            .p_2()
            .bg(theme::PANEL)
            .border_l_1()
            .border_color(theme::BORDER)
            .child(panel::heading("設定"))
            .child(panel::hint("選んだ物に合わせた設定がここに出ます"))
    }
}

impl Render for PdfApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .size_full()
            .bg(theme::BACKGROUND)
            .text_color(theme::TEXT)
            .flex()
            .flex_col();
        if matches!(self.state, State::NoFile) {
            return root.child(self.start_screen());
        }
        let width: f32 = window.viewport_size().width.into();
        self.panels.fit(width);
        let narrow = Panels::has_toggle(width);
        let mut body = div().flex_1().min_h_0().flex();
        if self.panels.left_visible(width) {
            body = body.child(self.left_panel(cx));
        }
        body = body.child(self.page_area());
        if self.panels.right_visible(width) {
            body = body.child(self.right_panel());
        }
        let root = if self.panels.toolbar_visible() {
            root.child(self.toolbar(narrow, cx))
        } else {
            root.child(div().flex_none().p_1().child(
                panel::button("reader-exit", "編集に戻る").on_click(cx.listener(
                    |app, _, _, cx| {
                        app.panels.reader = false;
                        cx.notify();
                    },
                )),
            ))
        };
        root.child(body)
    }
}

fn main() {
    ppew_ui::crash::install_panic_hook();
    let path = std::env::args_os().nth(1).map(PathBuf::from);
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("PPEW PDF".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| cx.new(|cx| PdfApp::new(path, cx)),
        );
        if let Err(error) = opened {
            eprintln!("ウィンドウを開けませんでした: {error:#}");
            cx.quit();
            return;
        }
        // 最後のウィンドウを閉じたら終了する。
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
