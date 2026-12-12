//! PPEW PDF の入口。引数のファイルを開いて1ページ目を出す（PD-M1-2c）。

// 配布版を Windows でダブルクリックしたとき、黒いコンソール窓を出さない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod page_view;

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    App, Bounds, Context, Image, ImageFormat, ObjectFit, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, img, prelude::*, px, size,
};
use ppew_ui::theme;

enum State {
    NoFile,
    Loading,
    Shown(Arc<Image>),
    Failed(&'static str),
}

struct PdfApp {
    state: State,
}

impl PdfApp {
    fn new(path: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let Some(path) = path else {
            return Self {
                state: State::NoFile,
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
        }
    }
}

impl Render for PdfApp {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let base = div()
            .size_full()
            .bg(theme::BACKGROUND)
            .flex()
            .items_center()
            .justify_center()
            .text_color(theme::TEXT_MUTED);
        match &self.state {
            State::NoFile => base.child("PDF ファイルを引数に指定してください"),
            State::Loading => base.child("開いています…"),
            State::Failed(text) => base.text_color(theme::ERROR).child(*text),
            State::Shown(image) => base.child(
                img(image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            ),
        }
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
