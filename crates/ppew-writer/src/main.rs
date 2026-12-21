//! PPEW Writer の入口。起動画面・編集画面の骨組み・ページ表示・見出し一覧（配線だけ。決まりは各モジュール）。

// 配布版を Windows でダブルクリックしたとき、黒いコンソール窓を出さない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod outline;
mod page_view;
mod ui_layout;

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    App, Bounds, Context, PathPromptOptions, ScrollHandle, TitlebarOptions, Window, WindowBounds,
    WindowOptions, canvas, div, prelude::*, px, rgb, size,
};
use ppew_ui::canvas::paint::{FontRegistry, PreparedSlide, paint_slide};
use ppew_ui::{button, panel, theme};
use ppew_wml::docx::load_docx;
use ppew_wml::model::Document;

use outline::{Heading, headings};
use page_view::{PAGE_GAP, PageView};

/// ダークテーマの背景と文字（ppew-sheets と同じ色）。
const BACKGROUND_HEX: u32 = 0x1e1f22;
const TEXT_HEX: u32 = 0xdfe1e5;
const DEFAULT_SIZE: (f32, f32) = (1280., 800.);

/// 開いている文書。ページの描画準備は1ページ目から、1フレームに1ページずつ（入力を止めない）。
struct Open {
    path: Option<PathBuf>,
    headings: Vec<Heading>,
    view: PageView,
    prepared: Vec<Option<Arc<PreparedSlide>>>,
}

impl Open {
    fn new(path: Option<PathBuf>, doc: &Document) -> Self {
        let view = PageView::new(doc);
        Self {
            path,
            headings: headings(doc),
            prepared: vec![None; view.page_count()],
            view,
        }
    }
}

struct WriterApp {
    open: Option<Open>,
    /// shortcut: 最近のファイルはこの起動の間だけ覚える（保存先は WR-M2 の後続で）。
    recent: Vec<PathBuf>,
    error: Option<String>,
    outline_open: bool,
    right_open: bool,
    registry: FontRegistry,
    scroll: ScrollHandle,
}

impl WriterApp {
    fn new() -> Self {
        Self {
            open: None,
            recent: vec![],
            error: None,
            outline_open: false,
            right_open: false,
            registry: FontRegistry::default(),
            scroll: ScrollHandle::new(),
        }
    }

    fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match load_docx(&path) {
            Ok(doc) => {
                self.recent.retain(|p| p != &path);
                self.recent.insert(0, path.clone());
                self.recent.truncate(10);
                self.error = None;
                self.open = Some(Open::new(Some(path), &doc));
            }
            Err(e) => self.error = Some(format!("開けませんでした: {e}")),
        }
        cx.notify();
    }

    // mutants: untested — ファイルの選択画面（prompt_for_paths）の結果を open_path に渡すだけ
    fn prompt_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |v, cx| v.open_path(path, cx));
            }
        })
        .detach();
    }

    fn jump_to_heading(&mut self, block: usize, cx: &mut Context<Self>) {
        if let Some(page) = self.open.as_ref().and_then(|o| o.view.page_of_block(block)) {
            self.scroll.scroll_to_item(page);
            cx.notify();
        }
    }

    // mutants: untested — GPUI の TextSystem が要る
    fn prepare_next_page(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_mut() else { return };
        let Some(i) = o.prepared.iter().position(Option::is_none) else {
            return;
        };
        if let Some(list) = o.view.page(i) {
            o.prepared[i] = Some(Arc::new(PreparedSlide::new(
                list,
                &mut self.registry,
                cx.text_system(),
            )));
        }
        cx.notify();
    }

    fn start_screen(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut col = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(div().text_xl().child("PPEW Writer"))
            .child(
                panel::row()
                    .child(panel::button("new", "新しい文書").on_click(cx.listener(
                        |v, _, _, cx| {
                            v.open = Some(Open::new(None, &Document::new_blank()));
                            cx.notify();
                        },
                    )))
                    .child(
                        panel::button("open", "開く")
                            .on_click(cx.listener(|v, _, w, cx| v.prompt_open(w, cx))),
                    ),
            );
        if let Some(e) = &self.error {
            col = col.child(div().text_color(theme::ERROR).child(e.clone()));
        }
        for (i, p) in self.recent.iter().enumerate() {
            let path = p.clone();
            let name = p
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            col = col.child(
                button::button(("recent", i))
                    .hover(|s| s.bg(theme::HOVER))
                    .px_2()
                    .child(name)
                    .on_click(cx.listener(move |v, _, _, cx| v.open_path(path.clone(), cx))),
            );
        }
        col
    }

    fn pages(&self) -> impl IntoElement {
        let Some(o) = self.open.as_ref() else {
            return div().id("pages");
        };
        let (w, h) = o.view.page_size_px();
        let mut col = div()
            .id("pages")
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(PAGE_GAP))
            .py(px(PAGE_GAP))
            .bg(theme::PANEL);
        for slot in &o.prepared {
            let page = div().w(px(w)).h(px(h)).flex_none().bg(rgb(0xffffff));
            col = col.child(match slot.clone() {
                Some(p) => page.child(
                    canvas(
                        |_, _, _| (),
                        move |b: Bounds<gpui::Pixels>, (), window, cx| {
                            paint_slide(&p, b, 0.0, window, cx)
                        },
                    )
                    .size_full(),
                ),
                None => page,
            });
        }
        col
    }

    fn outline_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut col = div()
            .w(px(ui_layout::OUTLINE_W))
            .h_full()
            .flex_none()
            .overflow_hidden()
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::BORDER)
            .p_2()
            .child(panel::heading("見出し"));
        let list = self.open.as_ref().map_or(&[][..], |o| &o.headings[..]);
        if list.is_empty() {
            col = col.child(panel::hint("見出しはありません"));
        }
        for (i, h) in list.iter().enumerate() {
            let block = h.block;
            col = col.child(
                button::button(("heading", i))
                    .hover(|s| s.bg(theme::HOVER))
                    .pl(px(f32::from(h.level.saturating_sub(1)) * 12.0 + 4.0))
                    .text_sm()
                    .child(h.text.clone())
                    .on_click(cx.listener(move |v, _, _, cx| v.jump_to_heading(block, cx))),
            );
        }
        col
    }

    fn editor(&self, width: f32, cx: &mut Context<Self>) -> gpui::Div {
        let panes = ui_layout::panes(width, self.outline_open, self.right_open);
        let pages = self.open.as_ref().map_or(0, |o| o.view.page_count());
        let title = self
            .open
            .as_ref()
            .and_then(|o| o.path.as_ref())
            .and_then(|p| p.file_name())
            .map_or_else(|| "無題".to_string(), |n| n.to_string_lossy().into_owned());
        let toolbar = panel::row()
            .h(px(ui_layout::TOOLBAR_H))
            .flex_none()
            .px_2()
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER)
            .child(
                panel::button("tb-open", "開く")
                    .on_click(cx.listener(|v, _, w, cx| v.prompt_open(w, cx))),
            )
            .child(
                panel::button("tb-outline", "見出し").on_click(cx.listener(|v, _, _, cx| {
                    v.outline_open = !v.outline_open;
                    cx.notify();
                })),
            )
            .child(
                panel::button("tb-right", "書式").on_click(cx.listener(|v, _, _, cx| {
                    v.right_open = !v.right_open;
                    cx.notify();
                })),
            )
            .child(div().text_color(theme::TEXT_MUTED).child(title));
        let mut body = div().flex().flex_1().min_h_0();
        if panes.outline {
            body = body.child(self.outline_pane(cx));
        }
        body = body
            .child(self.pages())
            .child(div().w(px(ui_layout::BALLOON_W)).flex_none());
        if panes.right {
            body = body.child(
                div()
                    .w(px(ui_layout::RIGHT_W))
                    .h_full()
                    .flex_none()
                    .bg(theme::PANEL)
                    .border_l_1()
                    .border_color(theme::BORDER)
                    .p_2()
                    .child(panel::heading("書式"))
                    .child(panel::hint("編集機能は準備中です")),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(body)
            .child(
                div()
                    .h(px(ui_layout::STATUS_H))
                    .flex_none()
                    .px_2()
                    .text_xs()
                    .text_color(theme::TEXT_MUTED)
                    .bg(theme::PANEL)
                    .child(format!("{pages} ページ")),
            )
    }
}

impl Render for WriterApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare_next_page(cx);
        let root = div()
            .size_full()
            .bg(rgb(BACKGROUND_HEX))
            .text_color(rgb(TEXT_HEX));
        if self.open.is_some() {
            root.child(self.editor(f32::from(window.viewport_size().width), cx))
        } else {
            root.child(self.start_screen(cx))
        }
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
        |_, cx| cx.new(|_| WriterApp::new()),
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
