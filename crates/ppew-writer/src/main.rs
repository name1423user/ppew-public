//! PPEW Writer の入口。起動画面・編集画面の骨組み・ページ表示・見出し一覧（配線だけ。決まりは各モジュール）。

// 配布版を Windows でダブルクリックしたとき、黒いコンソール窓を出さない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod outline;
mod page_view;
mod text_input;
mod ui_layout;

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, FocusHandle,
    KeyDownEvent, PathPromptOptions, Pixels, ScrollHandle, TitlebarOptions, UTF16Selection, Window,
    WindowBounds, WindowOptions, canvas, div, prelude::*, px, rgb, size,
};
use ppew_ui::canvas::paint::{FontRegistry, PreparedSlide, paint_slide};
use ppew_ui::{button, panel, theme};
use ppew_wml::docx::load_docx;

use outline::{Heading, headings};
use page_view::{PAGE_GAP, PageView};
use text_input::{Key, Para, TextInput};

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
    input: TextInput,
    /// `view` を作ったときの `input.rev`。
    shown_rev: u64,
}

impl Open {
    fn new(path: Option<PathBuf>, input: TextInput) -> Self {
        let doc = input.editor().document();
        let view = PageView::new(doc);
        Self {
            path,
            headings: headings(doc),
            prepared: vec![None; view.page_count()],
            view,
            shown_rev: input.rev,
            input,
        }
    }

    /// 文書が変わっていたらページと見出しを組み直す。shortcut: 全ページをやり直す（WR-M3-2 の差分の組み直しの後で置き換える）。
    fn refresh(&mut self) {
        if self.shown_rev == self.input.rev {
            return;
        }
        let doc = self.input.editor().document();
        self.view = PageView::new(doc);
        self.headings = headings(doc);
        self.prepared = vec![None; self.view.page_count()];
        self.shown_rev = self.input.rev;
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
    focus: FocusHandle,
    /// 文書を開いたら、次の描画で本文に焦点を移す。
    need_focus: bool,
}

impl WriterApp {
    fn new(cx: &mut Context<Self>, blank: bool) -> Self {
        Self {
            open: blank.then(|| Open::new(None, TextInput::new_blank())),
            need_focus: blank,
            focus: cx.focus_handle(),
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
                self.open = Some(Open::new(Some(path), TextInput::new(doc, false)));
                self.need_focus = true;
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

    /// 文書を変える操作を1つ行い、組み直しを頼む。
    fn act(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut TextInput)) {
        if let Some(o) = self.open.as_mut() {
            f(&mut o.input);
            o.refresh();
            cx.notify();
        }
    }

    // mutants: untested — キー名を text_input の操作に渡すだけ（操作の決まりは text_input でテスト済み）
    fn key_down(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_none() {
            return;
        }
        let m = e.keystroke.modifiers;
        let shift = m.shift;
        let key = e.keystroke.key.as_str();
        if m.secondary(cx) {
            match key {
                "n" => open_window(cx, true),
                "a" => self.act(cx, |t| t.key(Key::SelectAll, false)),
                "z" if shift => self.act(cx, TextInput::redo),
                "z" => self.act(cx, TextInput::undo),
                "b" => self.act(cx, |t| t.toggle(true)),
                "i" => self.act(cx, |t| t.toggle(false)),
                "c" => self.copy(false, cx),
                "x" => self.copy(true, cx),
                "v" => {
                    let text = cx.read_from_clipboard().and_then(|i| i.text());
                    self.act(cx, |t| t.paste(text.as_deref(), shift));
                }
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        let k = match key {
            "left" => Key::Left,
            "right" => Key::Right,
            "up" => Key::Up,
            "down" => Key::Down,
            "home" => Key::Home,
            "end" => Key::End,
            "backspace" => Key::Backspace,
            "delete" => Key::Delete,
            "enter" => Key::Enter,
            _ => return, // 文字は入力の経路（EntityInputHandler）へ
        };
        self.act(cx, |t| t.key(k, shift));
        cx.stop_propagation();
    }

    fn copy(&mut self, cut: bool, cx: &mut Context<Self>) {
        let mut out = None;
        self.act(cx, |t| out = if cut { t.cut() } else { t.copy() });
        if let Some(text) = out {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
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
                            v.open = Some(Open::new(None, TextInput::new_blank()));
                            v.need_focus = true;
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

    fn para_buttons(&self, cx: &mut Context<Self>) -> gpui::Div {
        // (ボタンの名前, 当てる書式)。行間は 1/240 行、間隔・インデントは twip（12pt = 240、1字 = 210）。
        let items: [(&str, Para); 10] = [
            ("行間 1.0", Para::Line(240)),
            ("行間 1.5", Para::Line(360)),
            ("行間 2.0", Para::Line(480)),
            ("前 0pt", Para::Before(0)),
            ("前 12pt", Para::Before(240)),
            ("後 0pt", Para::After(0)),
            ("後 12pt", Para::After(240)),
            ("インデント +", Para::IndentBy(420)),
            ("インデント -", Para::IndentBy(-420)),
            ("この段落の前で改ページ", Para::PageBreakBefore(true)),
        ];
        let mut col = div().flex().flex_col().gap_1();
        for (i, (label, what)) in items.into_iter().enumerate() {
            col = col.child(
                panel::button(("para", i), label)
                    .on_click(cx.listener(move |v, _, _, cx| v.act(cx, |t| t.set_para(what)))),
            );
        }
        col
    }

    fn status_text(&self) -> String {
        let Some(o) = self.open.as_ref() else {
            return String::new();
        };
        let h = o.input.head();
        let mut s = format!(
            "{} ページ ・ 段落 {} ・ {} 文字目",
            o.view.page_count(),
            h.block + 1,
            h.offset
        );
        if o.input.editor().is_modified() {
            s.push_str(" ・ 変更あり");
        }
        if let Some(n) = &o.input.notice {
            s.push_str(" ・ ");
            s.push_str(n);
        }
        s
    }

    fn editor(&self, width: f32, cx: &mut Context<Self>) -> gpui::Div {
        let panes = ui_layout::panes(width, self.outline_open, self.right_open);
        let status = self.status_text();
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
            .child(
                panel::button("tb-bold", "太字")
                    .on_click(cx.listener(|v, _, _, cx| v.act(cx, |t| t.toggle(true)))),
            )
            .child(
                panel::button("tb-italic", "斜体")
                    .on_click(cx.listener(|v, _, _, cx| v.act(cx, |t| t.toggle(false)))),
            )
            .child(
                panel::button("tb-undo", "元に戻す")
                    .on_click(cx.listener(|v, _, _, cx| v.act(cx, TextInput::undo))),
            )
            .child(
                panel::button("tb-redo", "やり直す")
                    .on_click(cx.listener(|v, _, _, cx| v.act(cx, TextInput::redo))),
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
                    .child(panel::heading("段落の書式"))
                    .child(self.para_buttons(cx))
                    .child(panel::hint(
                        "フォント・大きさ・色・下線・取り消し線・上付き/下付き・揃えは準備中です",
                    )),
            );
        }
        let (entity, focus) = (cx.entity(), self.focus.clone());
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .child(toolbar)
            .child(body)
            .child(
                // 打った文字と IME をこのビューへ回す。
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                    },
                )
                .absolute()
                .size_0(),
            )
            .child(
                div()
                    .h(px(ui_layout::STATUS_H))
                    .flex_none()
                    .px_2()
                    .text_xs()
                    .text_color(theme::TEXT_MUTED)
                    .bg(theme::PANEL)
                    .child(status),
            )
    }
}

impl Render for WriterApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.need_focus && self.open.is_some() {
            window.focus(&self.focus, cx);
            self.need_focus = false;
        }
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

/// 文書を持たない起動画面、または空の新しい文書（⌘N）のウィンドウを開く。
fn open_window(cx: &mut App, blank: bool) {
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
        |_, cx| cx.new(|cx| WriterApp::new(cx, blank)),
    );
    if let Err(error) = opened {
        eprintln!("ウィンドウを開けませんでした: {error:#}");
        cx.quit();
    }
}

fn main() {
    ppew_ui::crash::install_panic_hook();
    gpui_platform::application().run(|cx: &mut App| {
        open_window(cx, false);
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

impl EntityInputHandler for WriterApp {
    // mutants: untested — TextInput の UTF-16 の窓口を渡すだけ（text_input の utf16_for_ime でテスト済み）
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let t = &self.open.as_ref()?.input;
        *adjusted = Some(range.clone());
        Some(t.text_utf16(range))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let n = self.open.as_ref()?.input.caret_utf16();
        Some(UTF16Selection {
            range: n..n,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.open.as_ref()?.input.marked_utf16()
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.act(cx, TextInput::unmark);
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // shortcut: 範囲は見ず、変換中の文字（無ければ選択・キャレット）を置き換える。
        self.act(cx, |t| t.commit(text));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.act(cx, |t| t.set_marked(text));
    }

    // shortcut: 文字の位置を描画側から引けるまでは候補の窓の位置を OS 任せにする（None）。
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        None
    }

    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
