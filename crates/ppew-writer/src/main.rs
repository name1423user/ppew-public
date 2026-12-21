//! PPEW Writer の入口。WR-M0-5 時点では、ダークの空ウィンドウだけ。

// 配布版を Windows でダブルクリックしたとき、黒いコンソール窓を出さない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui::{
    App, Bounds, Context, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*,
    px, rgb, size,
};

/// ダークテーマの背景と文字（ppew-sheets と同じ色）。
const BACKGROUND_HEX: u32 = 0x1e1f22;
const TEXT_HEX: u32 = 0xdfe1e5;
const DEFAULT_SIZE: (f32, f32) = (1280., 800.);

struct WriterApp;

impl Render for WriterApp {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(BACKGROUND_HEX))
            .text_color(rgb(TEXT_HEX))
    }
}

fn open_window(cx: &mut App) {
    let screen = cx
        .primary_display()
        .map(|d| d.visible_bounds().size)
        .map(|s| (f32::from(s.width), f32::from(s.height)));
    let (w, h) = screen.map_or(DEFAULT_SIZE, |(w, h)| {
        (w.min(DEFAULT_SIZE.0), h.min(DEFAULT_SIZE.1))
    });
    let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("PPEW Writer".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        |_, cx| cx.new(|_| WriterApp),
    );
    if let Err(error) = opened {
        eprintln!("ウィンドウを開けませんでした: {error:#}");
        cx.quit();
    }
}

fn main() {
    ppew_ui::crash::install_panic_hook();
    gpui_platform::application().run(|cx: &mut App| {
        open_window(cx);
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
