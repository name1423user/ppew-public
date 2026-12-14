//! PPEW PDF の入口。引数のファイルを開いて1ページ目を出す（PD-M1-2c）。

// 配布版を Windows でダブルクリックしたとき、黒いコンソール窓を出さない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod page_view;
mod render_cache;
mod ui_layout;
mod view_mode;
mod viewer;

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    App, Bounds, Context, FocusHandle, KeyDownEvent, ObjectFit, ScrollEvent, TitlebarOptions,
    Window, WindowBounds, WindowOptions, div, img, prelude::*, px, size,
};
use ppew_ui::{panel, theme};
use ui_layout::{LeftTab, Panels};
use view_mode::{ViewMode, wheel_zoom, zoom_in, zoom_out};
use viewer::{Job, Viewer};

enum State {
    NoFile,
    Loading,
    Ready(Box<Viewer>),
    Failed(&'static str),
}

struct PdfApp {
    state: State,
    panels: Panels,
    tab: LeftTab,
    focus: FocusHandle,
    focused: bool,
    /// 中央の表示領域の大きさ（論理 px）。操作の計算に使う。
    view_px: (f32, f32),
}

impl PdfApp {
    fn new(path: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let Some(path) = path else {
            return Self {
                state: State::NoFile,
                panels: Panels::default(),
                tab: LeftTab::default(),
                focus: cx.focus_handle(),
                focused: false,
                view_px: (800.0, 600.0),
            };
        };
        // 読み込みと描画は裏で行い、画面の入力を止めない。
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { page_view::open_document(&path) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state = match result {
                    Ok(doc) => State::Ready(Box::new(Viewer::new(doc))),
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
            focus: cx.focus_handle(),
            focused: false,
            view_px: (800.0, 600.0),
        }
    }

    /// 見えるページを決め、描く仕事を裏で動かす。古い結果は Viewer が捨てる。
    fn pump(&mut self, dpr: f32, cx: &mut Context<Self>) -> Option<view_mode::Layout> {
        let (vw, vh) = self.view_px;
        let State::Ready(v) = &mut self.state else {
            return None;
        };
        let (layout, jobs) = v.plan(vw, vh, dpr);
        let render = Arc::clone(&v.doc.render);
        for job in jobs {
            let render = Arc::clone(&render);
            cx.spawn(async move |this, cx| {
                for (key, scale) in job.low.into_iter().chain([job.full]) {
                    let r = Arc::clone(&render);
                    let page = job.page;
                    let result = cx
                        .background_executor()
                        .spawn(async move { r(page, scale) })
                        .await;
                    let _ = this.update(cx, |app, cx| app.deliver(&job, key, result, cx));
                }
            })
            .detach();
        }
        Some(layout)
    }

    fn deliver(
        &mut self,
        job: &Job,
        key: render_cache::Key,
        result: Result<ppew_pdfcore::render::RenderedPage, ppew_pdfcore::load::OpenError>,
        cx: &mut Context<Self>,
    ) {
        if let State::Ready(v) = &mut self.state
            && v.apply(job, key, result)
        {
            cx.notify();
        }
    }

    fn with_viewer(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Viewer, (f32, f32))) {
        let px = self.view_px;
        if let State::Ready(v) = &mut self.state {
            f(v, px);
            cx.notify();
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let cmd = ks.modifiers.secondary(cx);
        let key = ks.key.as_str();
        match (cmd, key) {
            (true, "=" | "+") => self.with_viewer(cx, |v, _| v.set_zoom(zoom_in(v.zoom))),
            (true, "-") => self.with_viewer(cx, |v, _| v.set_zoom(zoom_out(v.zoom))),
            (true, "0") => self.with_viewer(cx, |v, _| v.set_zoom(1.0)),
            (true, "1") => self.with_viewer(cx, |v, p| v.fit_width(p.0)),
            (true, "2") => self.with_viewer(cx, |v, p| v.fit_page(p.0, p.1)),
            (false, "pagedown" | "right") => self.with_viewer(cx, |v, _| v.step_page(true)),
            (false, "pageup" | "left") => self.with_viewer(cx, |v, _| v.step_page(false)),
            (false, "down") => self.with_viewer(cx, |v, _| v.scroll_by(0.0, 40.0)),
            (false, "up") => self.with_viewer(cx, |v, _| v.scroll_by(0.0, -40.0)),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn on_scroll(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(20.0));
        let (dx, dy): (f32, f32) = (d.x.into(), d.y.into());
        if e.modifiers.secondary(cx) {
            self.with_viewer(cx, |v, _| v.set_zoom(wheel_zoom(v.zoom, dy)));
        } else if let State::Ready(v) = &mut self.state {
            v.scroll_by(-dx, -dy);
            cx.notify();
        }
    }

    fn controls(&self, v: &Viewer, cx: &mut Context<Self>) -> gpui::Div {
        let mut bar = div()
            .flex_none()
            .h(px(32.0))
            .px_2()
            .flex()
            .items_center()
            .gap_1()
            .border_b_1()
            .border_color(theme::BORDER);
        for (i, mode) in [ViewMode::Single, ViewMode::Continuous, ViewMode::Spread]
            .into_iter()
            .enumerate()
        {
            let on = v.mode == mode;
            bar = bar.child(
                panel::button(("mode", i), if on { mode.label_on() } else { mode.label() })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.with_viewer(cx, |v, _| v.set_mode(mode));
                    })),
            );
        }
        bar.child(div().w(px(12.0)))
            .child(
                panel::button("zoom-out", "－").on_click(cx.listener(|app, _, _, cx| {
                    app.with_viewer(cx, |v, _| v.set_zoom(zoom_out(v.zoom)));
                })),
            )
            .child(
                div()
                    .w(px(48.0))
                    .text_sm()
                    .child(format!("{:.0}%", v.zoom * 100.0)),
            )
            .child(
                panel::button("zoom-in", "＋").on_click(cx.listener(|app, _, _, cx| {
                    app.with_viewer(cx, |v, _| v.set_zoom(zoom_in(v.zoom)));
                })),
            )
            .child(
                panel::button("fit-w", "幅に合わせる").on_click(cx.listener(|app, _, _, cx| {
                    app.with_viewer(cx, |v, p| v.fit_width(p.0));
                })),
            )
            .child(
                panel::button("fit-p", "ページに合わせる").on_click(cx.listener(
                    |app, _, _, cx| {
                        app.with_viewer(cx, |v, p| v.fit_page(p.0, p.1));
                    },
                )),
            )
            .child(div().flex_1())
            .child(div().text_sm().text_color(theme::TEXT_MUTED).child(format!(
                "{} / {}",
                v.current + 1,
                v.page_count()
            )))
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

    fn page_area(
        &mut self,
        layout: Option<view_mode::Layout>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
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
            State::Ready(v) => {
                let (vw, _) = self.view_px;
                let layout = layout.unwrap_or_default();
                let off_x = ((vw - layout.width) / 2.0).max(0.0) - v.scroll.0;
                let mut canvas = div().flex_1().min_h_0().relative().overflow_hidden();
                for b in &layout.boxes {
                    // ページは PDF の色のまま（ダークにしない）。画像が来るまでは白。
                    let mut page = div()
                        .absolute()
                        .left(px(off_x + b.x))
                        .top(px(b.y - v.scroll.1))
                        .w(px(b.w))
                        .h(px(b.h))
                        .bg(gpui::white());
                    if let Some((_, image)) = v.images.get(&b.page) {
                        page =
                            page.child(img(image.clone()).size_full().object_fit(ObjectFit::Fill));
                    }
                    canvas = canvas.child(page);
                }
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(self.controls(v, cx))
                    .child(canvas.on_scroll(cx.listener(Self::on_scroll)))
            }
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
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down));
        if matches!(self.state, State::NoFile) {
            return root.child(self.start_screen());
        }
        let width: f32 = window.viewport_size().width.into();
        self.panels.fit(width);
        let narrow = Panels::has_toggle(width);
        if !self.focused {
            self.focused = true;
            window.focus(&self.focus, cx);
        }
        let mut body = div().flex_1().min_h_0().flex();
        if self.panels.left_visible(width) {
            body = body.child(self.left_panel(cx));
        }
        // 中央の表示領域: 窓から左右のパネルと道具バー・操作バーを引く。
        let side = |on: bool, w: f32| if on { w } else { 0.0 };
        let (lv, rv) = (
            self.panels.left_visible(width),
            self.panels.right_visible(width),
        );
        let height: f32 = window.viewport_size().height.into();
        self.view_px = (
            (width - side(lv, ui_layout::LEFT_W) - side(rv, ui_layout::RIGHT_W)).max(100.0),
            (height - ui_layout::TOOLBAR_H - 32.0).max(100.0),
        );
        let layout = self.pump(window.scale_factor(), cx);
        body = body.child(self.page_area(layout, cx));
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
