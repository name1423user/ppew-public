//! PPEW Sheets の入口。引数なしなら起動画面、パスがあれば開く（`--demo` は試験用の5000行）。
//! 上から 道具バー・数式バー・表・シートタブ（と合計）、右に右パネルの枠（SH-M2-4）。

// 配布版を Windows でダブルクリックしたとき、黒いコンソール窓を出さない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autofill;
mod autosave;
mod book;
mod chart_edit;
mod chart_paint;
mod chart_render;
mod clipboard;
mod command_palette;
mod conditional_format;
mod csv_open;
mod find_replace;
mod format_panel;
mod formula_input;
mod freeze;
mod grid;
mod pdf_export;
#[cfg(test)]
mod perf;
mod pivot_ui;
mod reader_mode;
mod recent;
mod render_format;
mod save_view;
mod sheet_tabs;
mod sheet_view;
mod sort_filter;
mod structure;
mod theme;
mod ui_layout;
mod validation;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use ppew_ui::button::button;
use ppew_ui::{notice, panel};
use std::ops::Range;

use format_panel::{FormatCmd, Inspect};
use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, FocusHandle,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions,
    Pixels, Rgba, ScrollEvent, TitlebarOptions, UTF16Selection, Window, WindowBounds,
    WindowOptions, canvas, div, point, prelude::*, px, size,
};
use grid::{CellSource, DemoSource, HDR_H, HDR_W, ROW_H};
use sheet_view::{Book, Pane, PaneKey};
use ui_layout::{
    FORMULA_H, Layout, NAME_BOX_W, OPEN_ERROR_TEXT, RIGHT_W, RightPanel, TABS_H, TOOLBAR_H,
};

const DEFAULT_SIZE: (f32, f32) = (1280., 800.);
/// 新しい表で開くウィンドウの引数（`--demo` と同じく、OS から渡るパスは絶対パスなのでぶつからない）。
const NEW_ARG: &str = "--new";

/// 保存先の選択画面で最初に出す場所（ホーム）。
fn home_dir() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// 初期のウィンドウの大きさ。画面より大きく開かない。
fn initial_size(screen: Option<(f32, f32)>) -> (f32, f32) {
    screen.map_or(DEFAULT_SIZE, |(w, h)| {
        (w.min(DEFAULT_SIZE.0), h.min(DEFAULT_SIZE.1))
    })
}

enum Phase {
    Start {
        error: Option<String>,
    },
    /// CSV の文字コードを判定できなかった。選んで開き直す（SH-M5-3e2）。
    Encoding(csv_open::EncodingPick),
    Loading,
    Ready(Box<Book>),
}

struct SheetsApp {
    phase: Phase,
    recent: Vec<PathBuf>,
    panel: RightPanel,
    /// 表（数式バーの編集もここで受ける）。
    focus: FocusHandle,
    /// F6 で回る道具バー・シートタブの枠（中のボタンは Tab で選ぶ）。
    toolbar_focus: FocusHandle,
    tabs_focus: FocusHandle,
    /// 右パネルの枠（開いているときだけ F6 で回る）。
    panel_focus: FocusHandle,
    /// 外での変更の帯・通知の帯（出ているときだけ F6 で回る。外での変更が先。焦点の枠は中のボタンに出る）。
    external_focus: FocusHandle,
    notice_focus: FocusHandle,
    /// 表と数式バーのどちらに焦点があるか（道具バー・シートタブは焦点の持ち主で見る）。
    pane: Pane,
    /// 右パネルの開いている入力欄を描いた場所（IME の候補の窓の位置）。
    field_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// グラフの文字のフォント（GPUI に登録済み）と、表示中のシートのグラフの準備（控えの番号つき）。
    chart_fonts: chart_paint::FontRegistry,
    chart_prep: (u64, Vec<Option<Rc<chart_paint::Prepared>>>),
    /// 予約した自動保存（捨てると取り消し）と、開いているファイルの見張り。
    autosave_task: Option<gpui::Task<()>>,
    watch_task: Option<gpui::Task<()>>,
    /// 閉じる途中（保存を待つ・問いを出している）。重ねて閉じる頼みは待たせる。
    closing: Option<(save_view::Intent, gpui::AnyWindowHandle)>,
    /// 入力規則のプルダウンの送り（↑↓ で選んだ行を見せる）。
    list_scroll: gpui::ScrollHandle,
}

impl SheetsApp {
    fn new(arg: Option<std::ffi::OsString>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_index(0).tab_stop(true);
        let mut v = Self {
            phase: Phase::Start { error: None },
            recent: recent::load(),
            panel: RightPanel::default(),
            focus,
            toolbar_focus: cx.focus_handle(),
            tabs_focus: cx.focus_handle(),
            panel_focus: cx.focus_handle(),
            external_focus: cx.focus_handle(),
            notice_focus: cx.focus_handle(),
            pane: Pane::Grid,
            field_bounds: Rc::default(),
            chart_fonts: Default::default(),
            chart_prep: Default::default(),
            autosave_task: None,
            watch_task: None,
            closing: None,
            list_scroll: gpui::ScrollHandle::new(),
        };
        Self::watch_close(window, cx);
        match arg {
            Some(a) if a == NEW_ARG => v.start_new(window, cx),
            Some(a) if a == "--demo" => {
                let demo: Box<dyn CellSource> = Box::new(DemoSource::new(5000, 50));
                v.phase = Phase::Ready(Box::new(Book::new(vec![("Sheet1".into(), demo)])));
                window.focus(&v.focus, cx);
            }
            Some(p) => v.open(PathBuf::from(p), window, cx),
            None => window.focus(&v.focus, cx),
        }
        v
    }

    // mutants: untested — Window::viewport_size を読むだけ（ウィンドウなしでは作れない）
    fn viewport(window: &Window) -> (f32, f32) {
        let s = window.viewport_size();
        (f32::from(s.width), f32::from(s.height))
    }

    /// 表の領域の大きさ（右パネルの出し入れ・閲覧モードを含む）。
    fn layout(&mut self, window: &Window) -> Layout {
        let (w, h) = Self::viewport(window);
        let normal = self.panel.visible(w);
        reader_mode::frame(w, h, self.reader(), normal)
    }

    /// 右パネルを出すか（閲覧モードは検索の欄を開いている間だけ）。
    // mutants: untested — RightPanel::visible と reader_mode::panel_shown（reader_mode_panel_and_layout）を渡すだけ
    fn panel_open(&mut self, width: f32) -> bool {
        let normal = self.panel.visible(width);
        reader_mode::panel_shown(self.reader(), normal)
    }

    /// 閲覧モードなら、右パネルに出す欄（検索の欄・ピボットの欄）があるか。
    // mutants: untested — Phase から Book の欄を読むだけ（閲覧モードの決まりは reader_mode、ピボットの当たりは pivot_ui でテスト済み）
    fn reader(&self) -> Option<bool> {
        match &self.phase {
            Phase::Ready(b) if b.reader => Some(b.reader_panel()),
            _ => None,
        }
    }

    /// 読み込みを裏で始める（CSV は既定の判定で）。開いている本に書いていない編集があれば、書いてから・聞いてから。
    // mutants: untested — open_after_leave に渡すだけ
    fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_after_leave(path, Default::default(), false, window, cx);
    }

    /// 読み込みを裏で始める。開けたら最近開いたファイルに記録する。CSV は `opts` で読み、
    /// 文字コードを判定できなければ選ぶ欄を出す（`pick` は選んで開き直したときの選択）。
    // mutants: untested — 裏スレッドと cx.spawn_in・update_in の受け渡し（ウィンドウなしでは動かない）。読み込みは sheet_view::load_with、欄を出すかは csv_open::pick_after_error、シート 0 個の扱いと通知の文は Book::from_parts でテスト済み
    fn open_with(
        &mut self,
        path: PathBuf,
        opts: ppew_sml::CsvOptions,
        pick: Option<csv_open::EncodingPick>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.phase = Phase::Loading;
        self.autosave_task = None;
        self.watch_task = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (res, path, stamp, can_write) = cx
                .background_executor()
                .spawn(async move {
                    // 読む前の形を覚える（読む間に変わっても、外での変更として拾う）。
                    let stamp = autosave::Stamp::read(&path);
                    let res = sheet_view::load_with(&path, &opts);
                    if res.is_ok() {
                        recent::record(&path);
                    }
                    let can_write = autosave::writable(&path);
                    (res, path, stamp, can_write)
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.phase = match res {
                    Ok((sheets, warnings, fonts_note, prints, doc)) => {
                        let sheets = sheets
                            .into_iter()
                            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
                            .collect();
                        let refused = csv_open::overwrite_refusal(&doc);
                        let xls = csv_open::is_xls(&doc);
                        window.set_window_title(&csv_open::title(&path));
                        match Book::from_parts(sheets, &warnings, fonts_note, prints, Some(doc)) {
                            Some(mut book) => {
                                book.file = Some(autosave::OpenFile::new(
                                    path.clone(),
                                    refused,
                                    can_write,
                                    stamp,
                                ));
                                book.notice =
                                    csv_open::open_notice(book.notice.take(), refused, xls);
                                Phase::Ready(Box::new(book))
                            }
                            None => Phase::Start {
                                error: Some(OPEN_ERROR_TEXT.into()),
                            },
                        }
                    }
                    Err(e) => match csv_open::pick_after_error(path, &e, pick) {
                        Some(p) => Phase::Encoding(p),
                        None => {
                            v.recent = recent::load();
                            Phase::Start { error: Some(e) }
                        }
                    },
                };
                // 表・起動画面・文字コードの欄のどれも同じ焦点でキーを受ける（選択画面から戻ると焦点が無い）。
                window.focus(&v.focus, cx);
                v.file_opened(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// 起動画面と文字コードの欄のキー（Tab・↑↓・⌘O・Enter・Space・Esc）。
    // mutants: untested — focus_next・focus_prev・選択画面・open_with の配線。キーの意味は csv_open::start_key、選ぶ位置は EncodingPick::step でテスト済み
    fn start_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        use csv_open::StartKey as K;
        let m = e.keystroke.modifiers;
        let picking = match &self.phase {
            Phase::Start { .. } => false,
            Phase::Encoding(_) => true,
            _ => return,
        };
        let on_button = !self.focus.is_focused(window);
        let Some(k) = csv_open::start_key(
            &e.keystroke.key,
            m.shift,
            m.secondary(cx),
            picking,
            on_button,
        ) else {
            return;
        };
        match k {
            K::Focus { back: true } => window.focus_prev(cx),
            K::Focus { back: false } => window.focus_next(cx),
            K::PromptOpen => self.prompt_open(window, cx),
            K::Cancel => self.cancel_pick(window, cx),
            K::OpenPicked => {
                if let Phase::Encoding(p) = &self.phase {
                    let p = p.clone();
                    self.open_with(p.path.clone(), p.options(), Some(p), window, cx);
                }
            }
            K::Choice { down } => {
                if let Phase::Encoding(p) = &mut self.phase {
                    p.step(down);
                }
            }
            K::ToggleReplace => {
                if let Phase::Encoding(p) = &mut self.phase {
                    p.replace = !p.replace;
                }
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// 文字コードの欄の「やめる」: 起動画面へ戻る。
    // mutants: untested — 起動画面へ戻して焦点を置くだけ
    fn cancel_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recent = recent::load();
        self.phase = Phase::Start { error: None };
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// 「PDF に書き出す」: 保存先を選び、いまのシートを印刷設定（既定）どおりに書き出す。
    /// 表の組み立て・文字の配置・書き込みは本の写しで裏のスレッドで行う（SH-M5-5s8）。書き出し中は断る。
    // mutants: untested — 保存先の選択画面（prompt_for_new_path）と cx.spawn_in・裏の仕事の受け渡し。書き出しは pdf_export（pdf_job_*・writes_searchable_pdf）でテスト済み
    fn export_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        if b.exporting_pdf {
            b.notice = Some(pdf_export::MSG_PDF_BUSY.into());
            cx.notify();
            return;
        }
        let name = format!("{}.pdf", b.current().0);
        let rx = cx.prompt_for_new_path(&home_dir(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let mut path = match rx.await {
                Ok(Ok(Some(p))) => p,
                Ok(Err(e)) => {
                    eprintln!("保存先の選択画面を出せませんでした: {e:#}");
                    return;
                }
                _ => return, // 取り消した
            };
            if path.extension().is_none() {
                path.set_extension("pdf");
            }
            let Ok(Some(job)) = this.update(cx, |v, cx| {
                let Phase::Ready(b) = &mut v.phase else {
                    return None;
                };
                let job = if b.exporting_pdf {
                    Err(pdf_export::MSG_PDF_BUSY.to_string())
                } else {
                    let setup = b.prints.get(b.active).cloned().unwrap_or_default();
                    b.doc.as_ref().map_or_else(
                        || Err("PDF に書き出せません。表を読めていません".to_string()),
                        |d| pdf_export::PdfJob::new(&d.wb, b.active as u32, setup),
                    )
                };
                b.notice = Some(match &job {
                    Ok(_) => pdf_export::MSG_PDF_EXPORTING.into(),
                    Err(e) => notice::text(e, true),
                });
                b.exporting_pdf |= job.is_ok();
                cx.notify();
                job.ok()
            }) else {
                return;
            };
            let target = path.clone();
            let r = cx
                .background_executor()
                .spawn(async move {
                    job.run()
                        .and_then(|bytes| pdf_export::write_atomic(&target, &bytes))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Phase::Ready(b) = &mut v.phase else {
                    return;
                };
                b.exporting_pdf = false;
                b.notice = Some(match r {
                    Ok(()) => pdf_export::done_text(&path),
                    Err(e) => notice::text(&e, true),
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// 新しい表（SH-M5-5u2b）: 起動画面ならこのウィンドウで、ほかは新しいウィンドウで作る。
    // mutants: untested — Phase を見て start_new か新しいウィンドウ（open_window）に渡すだけ
    fn new_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.phase, Phase::Start { .. }) {
            self.start_new(window, cx);
        } else {
            cx.defer(|cx| open_window(Some(NEW_ARG.into()), cx));
        }
    }

    /// このウィンドウを新しい表にする（題名「無題」。保存先が無いので自動保存と見張りは保存するまで止まる）。
    // mutants: untested — Phase と題名・焦点の配線。本の作り方は sheet_view::new_book（csv_open_new_book_*）でテスト済み
    fn start_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.phase = match sheet_view::new_book() {
            Some(b) => {
                window.set_window_title(autosave::UNTITLED);
                Phase::Ready(Box::new(b))
            }
            None => Phase::Start {
                error: Some(OPEN_ERROR_TEXT.into()),
            },
        };
        window.focus(&self.focus, cx);
        self.file_opened(cx);
        cx.notify();
    }

    // mutants: untested — ファイルの選択画面（prompt_for_paths）の結果を open に渡すだけ。Ok(Err) の腕は eprintln の有無だけ違う
    fn prompt_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_open_unsaved(cx) {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(e)) => {
                    eprintln!("ファイルの選択画面を出せませんでした: {e:#}");
                    None
                }
                _ => None,
            };
            if let Some(path) = path {
                let _ = this.update_in(cx, |v, window, cx| v.open(path, window, cx));
            }
        })
        .detach();
    }

    // mutants: untested — KeyDownEvent・クリップボード・cx.stop_propagation・cx.notify の配線。キーの意味は sheet_view::cell_key、当て方は Book::key・Book::clip_key（⌘D・⌘R は autofill_* ）でテスト済み
    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let vp = self.layout(window).grid_size;
        let width = Self::viewport(window).0;
        let m = e.keystroke.modifiers;
        let secondary = m.secondary(cx);
        // 閉じる・開くのを書き終えるまで待っている間の Esc は、離れるのをやめる（保存は続ける）。
        if e.keystroke.key == "escape" && self.cancel_close(cx) {
            cx.stop_propagation();
            return;
        }
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        let key = e.keystroke.key.as_str();
        // ⌘K で開閉。開いている間のキーは検索の欄へ（文字と変換中は入力の経路へ）。
        if command_palette::is_palette_key(key, secondary, m.shift) {
            self.toggle_palette(window, cx);
            cx.stop_propagation();
            return;
        }
        // ⌘S は何より先（コマンド検索・入力欄が開いていても保存する。編集中のセルは確定しない）。
        if autosave::is_save_key(key, secondary, m.shift) {
            self.save_key(window, cx);
            cx.stop_propagation();
            return;
        }
        // ⌘⇧R は ⌘R（右へコピー）より先。
        if reader_mode::is_toggle_key(key, secondary, m.shift) {
            self.toggle_reader(window, cx);
            cx.stop_propagation();
            return;
        }
        // 帯のボタンに焦点がある: Enter・Space はボタンが受け、F6・Tab・Esc は pane_key へ。
        if b.palette.is_none() && self.on_bar(window, cx) {
            return;
        }
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        if b.palette.is_some() {
            let Some(k) = b.palette_key(key) else {
                return;
            };
            cx.stop_propagation();
            cx.notify();
            if let command_palette::PaletteKey::Run(c) = k {
                self.run_command(c, window, cx);
            }
            return;
        }
        // 入力規則の問い（Y・Enter・N・Esc）。答えるまでほかのキーは表へ渡さない。
        let composing = b.edit.as_ref().is_some_and(|ed| ed.input.is_composing());
        if !composing && b.ask_key(key, secondary) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        // ⌘F・⌘H は右パネルの欄が開いていても拾う。畳んだ右パネルは開く。
        if let Some(replace) = find_replace::open_key(key, secondary) {
            if b.open_find(replace) {
                self.panel.reveal(width);
                self.pane = Pane::Grid;
                window.focus(&self.focus, cx);
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        // 検索の欄の Enter・Shift+Enter・Esc（Esc は欄を閉じて表へ）。
        if b.find_field_key(key, m.shift, vp) {
            self.pane = Pane::Grid;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        // 右パネルの入力欄が開いている: キーはそこへ（文字は入力の経路へ。セルを消さない）。
        if b.field.is_some() {
            if b.field_key(e.keystroke.key.as_str()) {
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        // 入力規則のプルダウン（Alt+↓・↑↓・Enter・Esc）。選んだ行が見えるよう一覧を送る。
        if !composing && b.list_key(key, m.alt) {
            if let Some(menu) = &b.list_menu {
                self.list_scroll.scroll_to_item(menu.sel);
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let editing = b.edit.as_ref();
        let Some(k) = sheet_view::cell_key(
            e.keystroke.key.as_str(),
            m.shift,
            secondary,
            editing.map(|ed| ed.mode),
            composing,
        ) else {
            return; // 文字は入力の経路（EntityInputHandler）へ
        };
        if let Some(t) = b.clip_key(k, vp, || cx.read_from_clipboard().and_then(|i| i.text())) {
            cx.write_to_clipboard(ClipboardItem::new_string(t));
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// いま焦点のある場所（道具バー・シートタブは GPUI の焦点の持ち主、表と数式バーは覚えた方）。
    // mutants: untested — FocusHandle::contains_focused を読むだけ（ウィンドウなしでは作れない）
    fn current_pane(&self, window: &Window, cx: &App) -> Pane {
        if self.toolbar_focus.contains_focused(window, cx) {
            Pane::Toolbar
        } else if self.tabs_focus.contains_focused(window, cx) {
            Pane::Tabs
        } else if self.panel_focus.contains_focused(window, cx) {
            Pane::Panel
        } else if self.on_bar(window, cx) {
            Pane::Notice
        } else {
            match &self.phase {
                Phase::Ready(b) => b.shown_pane(self.pane),
                _ => Pane::Grid,
            }
        }
    }

    /// 焦点が通知の帯・外での変更の帯のボタンにあるか（帯は表の中に重ねてあるが、キーは表へ渡さない）。
    // mutants: untested — FocusHandle::contains_focused を読むだけ
    fn on_bar(&self, window: &Window, cx: &App) -> bool {
        self.external_focus.contains_focused(window, cx)
            || self.notice_focus.contains_focused(window, cx)
    }

    /// F6・Shift+F6 と、道具バー・シートタブの中の Tab・Esc（表で扱わなかったキーがここへ来る）。
    // mutants: untested — window.focus・focus_next・focus_prev の配線（⌘K は toggle_palette へ）。キーの意味は sheet_view::pane_key、順と確定は Pane::next・Book::pane_step でテスト済み
    fn pane_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        if command_palette::is_palette_key(&e.keystroke.key, m.secondary(cx), m.shift) {
            self.toggle_palette(window, cx);
            cx.stop_propagation();
            return;
        }
        if reader_mode::is_toggle_key(&e.keystroke.key, m.secondary(cx), m.shift) {
            self.toggle_reader(window, cx);
            cx.stop_propagation();
            return;
        }
        let now = self.current_pane(window, cx);
        let panel_open = self.panel_open(Self::viewport(window).0);
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        if b.edit.as_ref().is_some_and(|ed| ed.input.is_composing()) {
            return;
        }
        let Some(k) = sheet_view::pane_key(&e.keystroke.key, e.keystroke.modifiers.shift, now)
        else {
            return;
        };
        match k {
            PaneKey::Cycle { back } => {
                let to = b.pane_step(now, back, panel_open);
                match to {
                    Pane::Grid | Pane::Formula => {
                        self.pane = to;
                        window.focus(&self.focus, cx);
                    }
                    Pane::Toolbar | Pane::Panel | Pane::Tabs | Pane::Notice => {
                        self.pane = Pane::Grid;
                        let f = match to {
                            Pane::Toolbar => &self.toolbar_focus,
                            Pane::Panel => &self.panel_focus,
                            Pane::Notice if b.has_external() => &self.external_focus,
                            Pane::Notice => &self.notice_focus,
                            _ => &self.tabs_focus,
                        };
                        // 枠に焦点を置いてから次へ送ると、枠の中の最初のボタンが選ばれる。
                        window.focus(f, cx);
                        window.focus_next(cx);
                    }
                }
            }
            PaneKey::Within { back: true } => window.focus_prev(cx),
            PaneKey::Within { back: false } => window.focus_next(cx),
            PaneKey::Leave => {
                self.pane = Pane::Grid;
                window.focus(&self.focus, cx);
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// ウィンドウの x から、編集中のセルの文字のカーソルのバイト位置を引く（クリック・IME の点）。
    // mutants: untested — GPUI の文字の配置（shape_line・closest_index_for_x）が要る。文字の左端と大きさは Book::edit_text_origin でテスト済み
    fn caret_byte_at(&self, l: &Layout, x: f32, window: &Window) -> Option<usize> {
        let Phase::Ready(b) = &self.phase else {
            return None;
        };
        let (left, size, font) = b.edit_text_origin(l)?;
        let text = b.edit.as_ref()?.input.text().to_string();
        let mut style = window.text_style();
        if let Some(f) = font {
            style.font_family = f.to_string().into();
        }
        // shortcut: 太字・斜体は測らない（カーソルの位置が少しずれる）。書式の編集（SH-M3-4）で合わせる。
        let run = style.to_run(text.len());
        let line = window
            .text_system()
            .shape_line(text.into(), px(size), &[run], None);
        Some(line.closest_index_for_x(px(x - left)))
    }

    // mutants: untested — MouseDownEvent・焦点・cx.notify の配線。座標の換算は sheet_view::to_grid、当たり判定と選択は grid.rs、見出しの境目は Book::begin_resize、見出しは hit_head と Book::click_head、オートフィルのつまみは Book::begin_fill、フィルターの▼は Book::hit_filter_button・open_filter、編集中の押下・ダブルクリックは Book::click_cell、数式の参照の選択は Book::pick_click、グラフの当たり判定は Book::chart_mouse_down でテスト済み
    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.pane = Pane::Grid;
        let l = self.layout(window);
        let width = Self::viewport(window).0;
        let caret = self.caret_byte_at(&l, f32::from(e.position.x), window);
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        if b.field.is_some() {
            b.leave_field();
            cx.notify();
        }
        let (x, y) = sheet_view::to_grid(&l, f32::from(e.position.x), f32::from(e.position.y));
        // 候補の一覧の上は一覧の項目が扱う。それ以外を押したら一覧は閉じる（▼なら下で開閉）。
        if b.hit_list_menu(x, y, l.grid_size) {
            return;
        }
        let on_list_button = b.hit_list_button(x, y, l.grid_size);
        if !on_list_button {
            b.list_menu = None;
        }
        // グラフはセルの上に重なるので、つまみ・セルより先（外なら選択を外して先へ）。
        if b.chart_mouse_down(x, y, l.grid_size) {
            cx.notify();
            return;
        }
        // 見出しの境目は見出しより先（境目のすぐ右を押して隣の列を選ばない）。
        if b.begin_resize(x, y) {
            cx.notify();
            return;
        }
        // つまみは右下のセルに重なるので、セルより先。
        if b.begin_fill(x, y, l.grid_size) {
            cx.notify();
            return;
        }
        // リストのセルの▼もつまみの後（角はつまみ）、セルより先。
        if on_list_button {
            b.toggle_list();
            self.list_scroll.scroll_to_item(0);
            cx.notify();
            return;
        }
        // フィルターの▼はセルより先（押しても見出しのセルを選ばない）。畳んだ右パネルは開く。
        if let Some(col) = b.hit_filter_button(x, y) {
            if b.open_filter(col) {
                self.panel.reveal(width);
            }
            cx.notify();
            return;
        }
        let fz = b.panes();
        let src = &*b.sheets[b.active].1;
        if let Some(at) = b.state.hit_test(x, y, src, fz) {
            // 数式の入力中: 参照を入れてよい位置なら参照の選択（Shift で広げる）。
            if b.pick_click(at, e.modifiers.shift) {
                cx.notify();
                return;
            }
            if !b.click_cell(at, e.click_count) {
                // 編集中のセルを押した: その位置にカーソルを置く。
                if let (Some(ed), Some(byte)) = (&mut b.edit, caret)
                    && ed.at == at
                    && e.click_count == 1
                {
                    ed.input.set_cursor_byte(byte);
                }
                cx.notify();
                return;
            }
            let src = &*b.sheets[b.active].1;
            if e.modifiers.shift {
                b.sel.whole = None;
                b.sel.extend_from(b.state.sel);
            } else {
                b.sel.start_drag(at);
            }
            b.state.select(at.0, at.1, src, l.grid_size, fz);
            cx.notify();
        } else if let Some(h) = b.state.hit_head(x, y, src, fz) {
            b.click_head(h, e.modifiers.shift);
            cx.notify();
        }
    }

    // mutants: untested — MouseMoveEvent・cx.notify の配線。ドラッグの継続は sheet_view::keep_dragging、見出しのドラッグは Book::drag_head、境目のドラッグは Book::drag_resize、参照を選ぶドラッグは Book::pick_drag、オートフィルは Book::drag_fill、グラフのドラッグは Book::chart_drag・chart_cancel_drag、座標は to_grid でテスト済み
    fn mouse_move(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.layout(window);
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        if b.chart_dragging() {
            if e.pressed_button == Some(MouseButton::Left) {
                let (x, y) =
                    sheet_view::to_grid(&l, f32::from(e.position.x), f32::from(e.position.y));
                if b.chart_drag(x, y) {
                    cx.notify();
                }
            } else {
                // 離したのを取りこぼした（ウィンドウの外で離した）: 当てずにやめる。
                b.chart_cancel_drag();
                cx.notify();
            }
            return;
        }
        if b.resize.is_some() {
            if e.pressed_button == Some(MouseButton::Left) {
                let (x, y) =
                    sheet_view::to_grid(&l, f32::from(e.position.x), f32::from(e.position.y));
                if b.drag_resize(x, y) {
                    cx.notify();
                }
            } else {
                // 離したのを取りこぼした（ウィンドウの外で離した）: 当てずにやめる。
                b.resize = None;
                cx.notify();
            }
            return;
        }
        if b.fill.is_some() {
            if e.pressed_button == Some(MouseButton::Left) {
                let (x, y) =
                    sheet_view::to_grid(&l, f32::from(e.position.x), f32::from(e.position.y));
                if b.drag_fill(x, y) {
                    cx.notify();
                }
            } else {
                // 離したのを取りこぼした（ウィンドウの外で離した）: 当てずにやめる。
                b.fill = None;
                cx.notify();
            }
            return;
        }
        if e.pressed_button != Some(MouseButton::Left) {
            b.end_pick_drag();
        } else {
            let (x, y) = sheet_view::to_grid(&l, f32::from(e.position.x), f32::from(e.position.y));
            let fz = b.panes();
            let src = &*b.sheets[b.active].1;
            if let Some(at) = b.state.hit_test(x, y, src, fz)
                && b.pick_drag(at)
            {
                cx.notify();
                return;
            }
        }
        if !sheet_view::keep_dragging(&mut b.sel, e.pressed_button == Some(MouseButton::Left)) {
            return;
        }
        let (x, y) = sheet_view::to_grid(&l, f32::from(e.position.x), f32::from(e.position.y));
        if b.sel.whole.is_some() {
            if b.drag_head(x, y) {
                cx.notify();
            }
            return;
        }
        let fz = b.panes();
        let src = &*b.sheets[b.active].1;
        if let Some((r, c)) = b.state.hit_test(x, y, src, fz) {
            b.state.select(r, c, src, l.grid_size, fz);
            cx.notify();
        }
    }

    // mutants: untested — MouseUpEvent のハンドラ（Context・Window が要る）。ドラッグを終えるだけ。境目のドラッグの当て方は Book::drag_resize・end_resize、オートフィルは Book::drag_fill・end_fill、グラフは Book::chart_end_drag でテスト済み
    fn mouse_up(&mut self, e: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.layout(window);
        if let Phase::Ready(b) = &mut self.phase {
            b.sel.dragging = false;
            b.end_pick_drag();
            if b.chart_dragging() {
                let (x, y) =
                    sheet_view::to_grid(&l, f32::from(e.position.x), f32::from(e.position.y));
                b.chart_drag(x, y);
                b.chart_end_drag();
                cx.notify();
            }
            if b.resize.is_some() {
                let (x, y) =
                    sheet_view::to_grid(&l, f32::from(e.position.x), f32::from(e.position.y));
                b.drag_resize(x, y);
                b.end_resize();
                cx.notify();
            }
            if b.fill.is_some() {
                let (x, y) =
                    sheet_view::to_grid(&l, f32::from(e.position.x), f32::from(e.position.y));
                b.drag_fill(x, y);
                b.end_fill();
                cx.notify();
            }
        }
    }

    // mutants: untested — ScrollEvent・cx.notify の配線。向きは sheet_view::wheel_scroll、範囲は grid.rs の scroll_by でテスト済み
    fn scroll(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let vp = self.layout(window).grid_size;
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        let d = e.delta.pixel_delta(px(ROW_H));
        let src = &*b.sheets[b.active].1;
        let (dx, dy) = sheet_view::wheel_scroll(f32::from(d.x), f32::from(d.y));
        b.state.scroll_by(dx, dy, src, vp);
        cx.notify();
    }

    // mutants: untested — cx.notify の配線。操作の作り方・断られた文言・描き直しは format_panel の format_edit_* でテスト済み
    fn run_format(&mut self, cmd: &FormatCmd, cx: &mut Context<Self>) {
        if let Phase::Ready(b) = &mut self.phase {
            b.leave_field();
            b.run_format(cmd);
            cx.notify();
        }
    }

    // mutants: untested — クリップボードを読む・cx.notify の配線。貼り方・断られた文言は clipboard の clipboard_* でテスト済み
    fn run_paste(&mut self, kind: ppew_sml::PasteKind, cx: &mut Context<Self>) {
        if let Phase::Ready(b) = &mut self.phase {
            b.paste(cx.read_from_clipboard().and_then(|i| i.text()), kind);
            cx.notify();
        }
    }

    // mutants: untested — cx.notify の配線。操作の作り方・断られた文言・描き直し・選択の収め方は structure_edit_* でテスト済み
    fn run_structure(&mut self, cmd: &structure::StructCmd, cx: &mut Context<Self>) {
        if let Phase::Ready(b) = &mut self.phase {
            b.leave_field();
            b.run_structure(cmd);
            cx.notify();
        }
    }

    // mutants: untested — window.focus と cx.notify の配線。欄の開き方は format_panel の inspector_* でテスト済み
    fn open_field(&mut self, f: format_panel::Field, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Phase::Ready(b) = &mut self.phase {
            b.open_field(f);
            cx.notify();
        }
    }

    // mutants: untested — window.focus と cx.notify の配線。切り替え・ダブルクリックで名前の入力を開くのは Book::click_tab（structure_edit_sheet_*）でテスト済み
    fn click_tab(&mut self, i: usize, clicks: usize, window: &mut Window, cx: &mut Context<Self>) {
        // 切り替えられなくても（確定できない入力）通知を出すので描き直す。
        if let Phase::Ready(b) = &mut self.phase {
            b.click_tab(i, clicks);
            // 名前の入力・数式の参照を選びに来た: 打つ・IME・Enter が届くよう焦点を表（入力の経路）に戻す。
            if b.field.is_some() || b.edit.is_some() {
                self.pane = Pane::Grid;
                window.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    // mutants: untested — cx.notify の配線。並べ替えは Book::drop_tab でテスト済み
    fn drop_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if let Phase::Ready(b) = &mut self.phase {
            b.drop_tab(from, to);
            cx.notify();
        }
    }

    // mutants: untested — cx.notify の配線。並べ替え・フィルターの操作と欄の状態は sort_filter の sort_filter_* でテスト済み
    fn book_op(&mut self, op: impl FnOnce(&mut Book), cx: &mut Context<Self>) {
        if let Phase::Ready(b) = &mut self.phase {
            b.leave_field();
            op(b);
            cx.notify();
        }
    }

    // mutants: untested — Window の大きさを読んで cx.notify する配線。操作は find_replace・freeze でテスト済み
    fn grid_op(
        &mut self,
        op: impl FnOnce(&mut Book, (f32, f32)),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let vp = self.layout(window).grid_size;
        if let Phase::Ready(b) = &mut self.phase {
            op(b, vp);
            cx.notify();
        }
    }

    // mutants: untested — cx.notify の配線。シートの追加・削除と断られた文言は structure_edit_sheet_* でテスト済み
    fn sheet_op(&mut self, op: fn(&mut Book) -> bool, cx: &mut Context<Self>) {
        if let Phase::Ready(b) = &mut self.phase {
            op(b);
            cx.notify();
        }
    }

    /// ⌘K・道具バーの「機能を検索」: コマンド検索を開閉する。打つ文字が届くよう焦点は表（入力の経路）へ。
    // mutants: untested — window.focus と cx.notify の配線。開閉と欄の扱いは Book::toggle_palette（command_palette_*）でテスト済み
    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Phase::Ready(b) = &mut self.phase {
            b.toggle_palette();
            self.pane = Pane::Grid;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    // mutants: untested — window.focus と cx.notify の配線。切り替えと片付けは Book::toggle_reader（reader_mode_*）でテスト済み
    fn toggle_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Phase::Ready(b) = &mut self.phase
            && b.toggle_reader()
        {
            // 道具バー・右パネルの焦点は隠れると消えるので、表へ戻す。
            self.pane = Pane::Grid;
            window.focus(&self.focus, cx);
        }
        // 閲覧中は自動保存しない。戻ったら予約し直す（AC-035）。
        self.schedule_autosave(cx);
        cx.notify();
    }

    /// コマンド検索で選んだ機能を、道具バー・右パネルのボタンと同じ関数で実行する。使えなければ理由を通知に出す。
    // mutants: untested — GPUI の Window・Context・クリップボードが要る配線。使えるかは command_palette::available、右パネルを見せるかは Command::shows_panel、書式の写し方は Command::format_cmd、各操作は個別にテスト済み
    fn run_command(
        &mut self,
        cmd: command_palette::Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use command_palette::Command as C;
        let width = Self::viewport(window).0;
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        let ctx = command_palette::Ctx::of(b, RightPanel::has_toggle(width));
        if let Err(why) = command_palette::available(cmd, &ctx) {
            b.notice = Some(why.into());
            cx.notify();
            return;
        }
        if cmd.shows_panel() {
            self.panel.reveal(width);
        }
        if let Some(f) = cmd.format_cmd() {
            self.run_format(&f, cx);
            return;
        }
        match cmd {
            C::LineStyle(s) => self.book_op(|b| b.border_pick.style = s, cx),
            C::LineColor(c) => self.book_op(|b| b.border_pick.color = c, cx),
            C::Field(f) => self.open_field(f, window, cx),
            C::Struct(s) => self.run_structure(&s, cx),
            C::AddSheet => self.sheet_op(Book::add_sheet, cx),
            C::DeleteSheet => self.sheet_op(Book::delete_sheet, cx),
            C::MoveSheet(right) => self.book_op(
                |b| {
                    b.move_sheet(right);
                },
                cx,
            ),
            C::RenameSheet => {
                let i = b.active;
                self.click_tab(i, 2, window, cx);
            }
            C::Copy | C::Cut => {
                if let Some(t) = b.copy(cmd == C::Cut) {
                    cx.write_to_clipboard(ClipboardItem::new_string(t));
                }
                cx.notify();
            }
            C::Paste(k) => self.run_paste(k, cx),
            C::FillDown | C::FillRight => self.book_op(
                |b| {
                    b.fill_copy(cmd == C::FillDown);
                },
                cx,
            ),
            C::SortAsc | C::SortDesc => self.book_op(
                |b| {
                    b.sort_quick(cmd == C::SortDesc);
                },
                cx,
            ),
            C::SortAddKey => self.book_op(Book::add_sort_key, cx),
            C::SortRun => self.book_op(
                |b| {
                    b.sort_from_panel();
                },
                cx,
            ),
            C::ToggleFilter => self.book_op(
                |b| {
                    b.toggle_filter();
                },
                cx,
            ),
            C::Find | C::Replace => {
                b.open_find(cmd == C::Replace);
                cx.notify();
            }
            C::ReplaceOne => self.grid_op(
                |b, vp| {
                    b.replace_one(vp);
                },
                window,
                cx,
            ),
            C::ReplaceAll => self.grid_op(
                |b, _| {
                    b.replace_all();
                },
                window,
                cx,
            ),
            C::FindOpt(o) => self.book_op(move |b| b.toggle_find_opt(o), cx),
            C::CloseFind => self.book_op(Book::close_find, cx),
            C::FilterApply | C::FilterClear => self.book_op(
                |b| {
                    b.apply_filter(cmd == C::FilterClear);
                },
                cx,
            ),
            C::FilterClose => self.book_op(|b| b.filter = None, cx),
            C::OpenRules(valid) => self.book_op(|b| b.open_rules(valid), cx),
            C::AddChart(k) => {
                self.panel.reveal(width);
                self.book_op(
                    |b| {
                        b.add_chart(k);
                    },
                    cx,
                )
            }
            C::AddPivot => {
                self.panel.reveal(width);
                self.book_op(
                    |b| {
                        b.add_pivot();
                    },
                    cx,
                )
            }
            C::RefreshPivot => self.book_op(
                |b| {
                    b.refresh_pivot();
                },
                cx,
            ),
            C::FindNext | C::FindPrev => self.grid_op(
                |b, vp| {
                    b.find_step(cmd == C::FindNext, vp);
                },
                window,
                cx,
            ),
            C::Freeze => self.grid_op(
                |b, vp| {
                    b.freeze_here(vp);
                },
                window,
                cx,
            ),
            C::Unfreeze => self.grid_op(
                |b, vp| {
                    b.unfreeze(vp);
                },
                window,
                cx,
            ),
            C::Undo | C::Redo => self.grid_op(|b, vp| b.undo_redo(cmd == C::Redo, vp), window, cx),
            C::Save => self.save_key(window, cx),
            C::NewBook => self.new_command(window, cx),
            C::SaveAs => self.save_as_command(window, cx),
            C::ExportPdf => self.export_pdf(window, cx),
            C::Open => self.prompt_open(window, cx),
            C::TogglePanel => {
                self.panel.toggle();
                cx.notify();
            }
            C::ToggleReader => self.toggle_reader(window, cx),
            C::Reload => self.reload(window, cx),
            C::Overwrite => self.overwrite(cx),
            C::CloseNotice => self.book_op(|b| b.notice = None, cx),
            // 書式は上で実行した
            _ => {}
        }
    }

    /// 画面の上に重ねるコマンド検索（外を押すと閉じる。下の表には押し下げを渡さない）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線。候補・使えない理由は command_palette、並べ方と描画は ppew_ui::command_palette でテスト済み
    fn palette_view(&self, width: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let Phase::Ready(b) = &self.phase else {
            return None;
        };
        let open = b.palette.as_ref()?;
        let ctx = command_palette::Ctx::of(b, RightPanel::has_toggle(width));
        let empty = open.input.text().is_empty();
        let input = input_children(
            div()
                .id("palette-input")
                .flex()
                .items_center()
                .w_full()
                .h_full(),
            &open.input,
            self.field_bounds.clone(),
        )
        .when(empty, |d| {
            d.child(
                div()
                    .text_color(theme::TEXT_MUTED)
                    .child("機能を検索（例: 太字、枠の固定、PDF）"),
            )
        });
        let close = |v: &mut Self| {
            if let Phase::Ready(b) = &mut v.phase {
                b.palette = None;
            }
        };
        Some(
            ppew_ui::command_palette::view(
                &open.palette,
                &open.entries,
                |c| command_palette::available(c, &ctx).err(),
                input,
                move |v: &mut Self, c, window, cx| {
                    close(v);
                    v.run_command(c, window, cx);
                    cx.notify();
                },
                move |v: &mut Self, cx| {
                    close(v);
                    cx.notify();
                },
                cx,
            )
            .occlude(),
        )
    }
}

/// 開いている入力欄の中身（カーソルの前・カーソル・後）。描いた場所は IME の候補の窓の位置に使う。
// mutants: untested — GPUI の要素を作るだけ（文字とカーソルの位置は LineInput でテスト済み）
fn input_children(
    el: gpui::Stateful<gpui::Div>,
    input: &ppew_ui::line_input::LineInput,
    cell: Rc<Cell<Option<Bounds<Pixels>>>>,
) -> gpui::Stateful<gpui::Div> {
    let text = input.text();
    let (before, after) = text.split_at(input.cursor().min(text.len()));
    el.child(div().child(before.to_string()))
        .child(caret(theme::CARET))
        .child(div().child(after.to_string()))
        .child(
            canvas(move |bounds, _, _| cell.set(Some(bounds)), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
}

/// シートタブのドラッグで運ぶもの（元の番号と、運ぶ間に出す名前）。
#[derive(Clone)]
struct DraggedTab(usize, String);

impl Render for DraggedTab {
    // mutants: untested — GPUI の描画配線
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_0p5()
            .rounded_md()
            .bg(theme::ACCENT)
            .text_sm()
            .text_color(theme::TEXT)
            .child(self.1.clone())
    }
}

/// 罫線 1 辺・データバー（セルの中の絶対位置）。
// mutants: untested — GPUI の要素を作るだけ（位置と大きさは sheet_view::plan_grid でテスト済み）
fn edge(p: &sheet_view::Piece) -> gpui::Div {
    div()
        .absolute()
        .left(px(p.x))
        .top(px(p.y))
        .w(px(p.w))
        .h(px(p.h))
        .bg(theme::rgb(p.color))
}

fn cell(left: f32, top: f32, w: f32, h: f32, bg: Rgba) -> gpui::Div {
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(w))
        .h(px(h))
        .bg(bg)
        .border_r_1()
        .border_b_1()
        .border_color(theme::GRID_LINE)
        .px_1()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_size(px(12.))
        .line_height(px(h))
}

/// 文字のカーソル（編集中のセルと数式バー）。
/// 未対応・壊れたグラフの枠と文言（白地・灰色の線。Slides の枠と同じ色）。表の外へ出る分は切る。
// mutants: untested — GPUI の div を組むだけ（位置は chart_render::place でテスト済み）
fn chart_frame(at: chart_render::Placed, text: String) -> gpui::Div {
    let (r, c) = (at.rect, at.clip);
    div()
        .absolute()
        .left(px(c.x))
        .top(px(c.y))
        .w(px(c.w))
        .h(px(c.h))
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .left(px(r.x - c.x))
                .top(px(r.y - c.y))
                .w(px(r.w))
                .h(px(r.h))
                .bg(theme::rgb(theme::CHART_FRAME_BG))
                .border_1()
                .border_color(theme::rgb(theme::CHART_FRAME_LINE))
                .p_2()
                .flex()
                .items_center()
                .justify_center()
                .text_center()
                .text_size(px(16.0))
                .text_color(theme::rgb(theme::CHART_FRAME_TEXT))
                .child(text),
        )
}

/// 選んだグラフの枠と四隅のつまみ（閲覧モードは枠だけ）。ドラッグ中は動かした先の枠。
// mutants: untested — GPUI の div を組むだけ（枠・つまみの位置は Book::chart_outline と chart_edit::handles でテスト済み）
fn chart_outline(b: &Book, view: (f32, f32)) -> Option<gpui::Div> {
    let (r, grips) = b.chart_outline(view)?;
    let at = |r: chart_render::Rect| {
        div()
            .absolute()
            .left(px(r.x))
            .top(px(r.y))
            .w(px(r.w))
            .h(px(r.h))
    };
    Some(
        div()
            .absolute()
            .size_full()
            .child(at(r).border_2().border_color(theme::SELECT_BORDER))
            .children(grips.into_iter().map(|g| {
                at(g)
                    .bg(theme::rgb(theme::FILL_HANDLE))
                    .border_1()
                    .border_color(theme::rgb(0xffffff))
            })),
    )
}

fn caret(color: gpui::Rgba) -> gpui::Div {
    div().flex_none().w(px(1.)).h(px(14.)).bg(color)
}

/// 編集中の文字（参照は色つき）とカーソル。
// mutants: untested — GPUI の要素を作るだけ（断片の分け方と色は formula_input::runs・Book::edit_runs でテスト済み）
fn edit_line(
    runs: Vec<formula_input::Run>,
    caret_color: gpui::Rgba,
) -> impl Iterator<Item = gpui::Div> {
    runs.into_iter().map(move |r| match r {
        formula_input::Run::Text(s, Some(c)) => div().text_color(theme::rgb(c)).child(s),
        formula_input::Run::Text(s, None) => div().child(s),
        formula_input::Run::Caret => caret(caret_color),
    })
}

/// 入力中の窓（関数の候補・引数の説明）。`at` は表の左上から。
// mutants: untested — GPUI の要素を作るだけ（中身と位置は Book::popup・popup_at でテスト済み）
fn popup(p: sheet_view::Popup, at: (f32, f32)) -> gpui::Div {
    let el = div()
        .absolute()
        .left(px(at.0))
        .top(px(at.1 + 2.0))
        .flex()
        .flex_col()
        .py_1()
        .bg(theme::PANEL)
        .border_1()
        .border_color(theme::BORDER)
        .rounded_md()
        .text_sm()
        .text_color(theme::TEXT);
    match p {
        sheet_view::Popup::Suggest(names, sel) => {
            el.children(names.into_iter().enumerate().map(|(i, n)| {
                div()
                    .px_2()
                    .when(i == sel, |d| d.bg(theme::SELECT_FILL))
                    .child(n)
            }))
        }
        sheet_view::Popup::Hint(parts) => el.child(div().px_2().flex().children(
            parts.into_iter().map(|(s, bold)| {
                div()
                    .when(bold, |d| d.font_weight(gpui::FontWeight::BOLD))
                    .child(s)
            }),
        )),
    }
}

/// リストのセルの候補の一覧（押すとそのセルに入力）。下の表には押し下げを渡さない。
// mutants: untested — GPUI の要素とクリックの配線（位置・当たり判定・入力は Book::list_menu_box・hit_list_menu・pick_list_item でテスト済み）
fn list_menu(
    b: &Book,
    view: (f32, f32),
    scroll: &gpui::ScrollHandle,
    cx: &mut Context<SheetsApp>,
) -> Option<gpui::Stateful<gpui::Div>> {
    let m = b.list_menu.as_ref()?;
    let p = b.list_menu_box(view)?;
    let shown = m.items.iter().take(validation::LIST_SHOWN).enumerate();
    Some(
        div()
            .id("list-menu")
            .absolute()
            .left(px(p.x))
            .top(px(p.y))
            .w(px(p.w))
            .h(px(p.h))
            .overflow_y_scroll()
            .track_scroll(scroll)
            .occlude()
            .bg(theme::PANEL)
            .border_1()
            .border_color(theme::BORDER)
            .rounded_sm()
            .text_sm()
            .text_color(theme::TEXT)
            .when(m.items.is_empty(), |d| {
                d.child(
                    div()
                        .px_2()
                        .text_color(theme::TEXT_MUTED)
                        .child("候補がありません"),
                )
            })
            .children(shown.map(|(i, t)| {
                // キーボードは ↑↓・Enter で選ぶ（Tab で止めると Enter が選んだ行と食い違う）。
                button(("list-item", i))
                    .tab_stop(false)
                    .h(px(validation::LIST_ROW_H))
                    .px_2()
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .when(i == m.sel, |s| s.bg(theme::SELECT_FILL))
                    .when(i != m.sel, |s| s.hover(|s| s.bg(theme::HOVER)))
                    .child(t.clone())
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.book_op(
                            |b| {
                                b.pick_list_item(i);
                            },
                            cx,
                        )
                    }))
            })),
    )
}

/// 使えないボタン: 薄く出し、Tab で止まらない（押す先が無いのに焦点だけ取らない）。
// mutants: untested — GPUI の見た目と tab_stop を付けるだけ
fn disabled(el: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
    el.opacity(0.5).cursor_default().tab_stop(false)
}

/// 書式の操作のボタン。`ctx` が None（編集できない本）なら使えない。
// mutants: untested — GPUI の要素を作るだけ（押された状態・使えるかは Inspect::pressed・FormatCmd::enabled でテスト済み）
fn cmd_button(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    cmd: FormatCmd,
    ctx: Option<(&Inspect, &ui_layout::Rect)>,
    cx: &mut Context<SheetsApp>,
) -> gpui::Stateful<gpui::Div> {
    let pressed = ctx.is_some_and(|(i, _)| i.pressed(&cmd));
    let enabled = ctx.is_some_and(|(i, r)| cmd.enabled(r, i));
    let el = panel::button(id, label).when(pressed, |d| {
        d.bg(theme::SELECT_FILL).border_color(theme::SELECT_BORDER)
    });
    if enabled {
        el.on_click(cx.listener(move |v, _, _, cx| v.run_format(&cmd, cx)))
    } else {
        disabled(el)
    }
}

/// 行・列の操作のボタン。`editable` が false（編集できない本）か選択に合わなければ使えない。
// mutants: untested — GPUI の要素を作るだけ（使えるかは StructCmd::enabled でテスト済み）
fn struct_button(
    id: impl Into<gpui::ElementId>,
    cmd: structure::StructCmd,
    whole: Option<ui_layout::Whole>,
    editable: bool,
    cx: &mut Context<SheetsApp>,
) -> gpui::Stateful<gpui::Div> {
    let el = panel::button(id, cmd.name());
    if editable && cmd.enabled(whole) {
        el.on_click(cx.listener(move |v, _, _, cx| v.run_structure(&cmd, cx)))
    } else {
        disabled(el)
    }
}

/// 本への操作のボタン（並べ替え・フィルター）。押された状態は選択の色。
// mutants: untested — GPUI の要素を作るだけ（操作は sort_filter でテスト済み）
fn op_button(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    enabled: bool,
    pressed: bool,
    op: impl Fn(&mut Book) + 'static,
    cx: &mut Context<SheetsApp>,
) -> gpui::Stateful<gpui::Div> {
    let el = panel::button(id, label).when(pressed, |d| {
        d.bg(theme::SELECT_FILL).border_color(theme::SELECT_BORDER)
    });
    if enabled {
        el.on_click(cx.listener(move |v, _, _, cx| v.book_op(&op, cx)))
    } else {
        disabled(el)
    }
}

/// 道具バーの「ピボット」: コマンド検索と同じ経路で作る（狭い幅では右パネルを開く）。
// mutants: untested — GPUI の要素とクリックの配線（範囲・操作・作った後の選択は pivot_ui の Book::add_pivot でテスト済み）
fn pivot_button(enabled: bool, cx: &mut Context<SheetsApp>) -> gpui::Stateful<gpui::Div> {
    let el = panel::button("t-pivot", "ピボット");
    if enabled {
        el.on_click(cx.listener(|v, _, window, cx| {
            v.run_command(command_palette::Command::AddPivot, window, cx)
        }))
    } else {
        disabled(el)
    }
}

/// 表の大きさが要る本への操作のボタン（検索の次へ・置換・枠の固定）。右パネルの欄は閉じない。
// mutants: untested — GPUI の要素を作るだけ（操作と押せるかは find_replace・freeze でテスト済み）
fn grid_button(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    enabled: bool,
    op: impl Fn(&mut Book, (f32, f32)) + 'static,
    cx: &mut Context<SheetsApp>,
) -> gpui::Stateful<gpui::Div> {
    let el = panel::button(id, label);
    if enabled {
        el.on_click(cx.listener(move |v, _, window, cx| v.grid_op(&op, window, cx)))
    } else {
        disabled(el)
    }
}

/// チェックのついた行（フィルターの値の選択）。
// mutants: untested — GPUI の要素を作るだけ（選んだ状態は FilterPanel でテスト済み）
fn check_button(
    id: impl Into<gpui::ElementId>,
    label: String,
    on: bool,
    op: impl Fn(&mut Book) + 'static,
    cx: &mut Context<SheetsApp>,
) -> gpui::Stateful<gpui::Div> {
    button(id)
        .hover(|s| s.bg(theme::HOVER))
        .px_1()
        .rounded_sm()
        .text_xs()
        .whitespace_nowrap()
        .overflow_hidden()
        .child(format!("{} {label}", if on { "☑" } else { "☐" }))
        .on_click(cx.listener(move |v, _, _, cx| v.book_op(&op, cx)))
}

/// ピボットのフィールドの札。`drag` があればドラッグでき、`drop` があればその前へ落とせる。
// mutants: untested — GPUI の要素とドラッグの配線（落とし先の扱いは pivot_ui::Boxes::drop_field でテスト済み）
fn pivot_chip(
    id: impl Into<gpui::ElementId>,
    label: String,
    drag: Option<pivot_ui::DraggedField>,
    drop: Option<pivot_ui::DropAt>,
    cx: &mut Context<SheetsApp>,
) -> gpui::Stateful<gpui::Div> {
    let mut el = button(id)
        .px_2()
        .py_0p5()
        .rounded_sm()
        .border_1()
        .border_color(theme::BORDER)
        .text_xs()
        .whitespace_nowrap()
        .overflow_hidden()
        .max_w(px(140.))
        .child(label);
    if let Some(d) = drag {
        el = el
            .hover(|s| s.bg(theme::HOVER))
            .on_drag(d, |d, _, _, cx| cx.new(|_| d.clone()));
    }
    if let Some(at) = drop {
        el = el
            .drag_over::<pivot_ui::DraggedField>(|s, _, _, _| s.bg(theme::HOVER))
            .on_drop(cx.listener(move |v, d: &pivot_ui::DraggedField, _, cx| {
                let d = d.clone();
                v.book_op(
                    move |b| {
                        b.pivot_change(|x, t| x.drop_field(t, &d, at));
                    },
                    cx,
                )
            }));
    }
    el
}

/// ピボットのフィルターの項目を1つ選ぶ行（選んだものに ●）。`enabled` が false なら見るだけ。
// mutants: untested — GPUI の要素を作るだけ（選び方は pivot_ui でテスト済み）
fn pivot_pick(
    id: impl Into<gpui::ElementId>,
    label: String,
    on: bool,
    enabled: bool,
    op: impl Fn(&mut Book) + 'static,
    cx: &mut Context<SheetsApp>,
) -> gpui::Stateful<gpui::Div> {
    let el = button(id)
        .px_1()
        .rounded_sm()
        .text_xs()
        .whitespace_nowrap()
        .overflow_hidden()
        .child(format!("{} {label}", if on { "●" } else { "○" }));
    if enabled {
        el.hover(|s| s.bg(theme::HOVER))
            .on_click(cx.listener(move |v, _, _, cx| v.book_op(&op, cx)))
    } else {
        disabled(el)
    }
}

impl Render for pivot_ui::DraggedField {
    // mutants: untested — GPUI の描画配線
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_0p5()
            .rounded_md()
            .bg(theme::ACCENT)
            .text_sm()
            .text_color(theme::TEXT)
            .child(self.name.clone())
    }
}

/// 色の見本のボタン（押された状態は太い枠）。
// mutants: untested — GPUI の要素を作るだけ
fn swatch(id: impl Into<gpui::ElementId>, color: u32, pressed: bool) -> gpui::Stateful<gpui::Div> {
    button(id)
        .size(px(18.))
        .rounded_sm()
        .bg(theme::rgb(color))
        .border_color(theme::BORDER)
        .when(pressed, |d| d.border_2().border_color(theme::SELECT_BORDER))
}

/// 色の見本の並び（`none` なら先頭に「なし」）。押すと `op` に色（「なし」は None）を渡す。
// mutants: untested — GPUI の要素を作るだけ（色を欄に書く計算は CfForm でテスト済み）
fn swatch_row(
    id: impl Into<gpui::ElementId>,
    now: Option<u32>,
    none: bool,
    cx: &mut Context<SheetsApp>,
    op: impl Fn(&mut Book, Option<u32>) + Clone + 'static,
) -> gpui::Stateful<gpui::Div> {
    let mut row = div().id(id).flex().flex_wrap().items_center().gap_1();
    if none {
        let op = op.clone();
        row = row.child(
            panel::button("none", "なし")
                .when(now.is_none(), |d| {
                    d.bg(theme::SELECT_FILL).border_color(theme::SELECT_BORDER)
                })
                .on_click(cx.listener(move |v, _, _, cx| v.book_op(|b| op(b, None), cx))),
        );
    }
    row.children(
        format_panel::SWATCHES
            .into_iter()
            .enumerate()
            .map(|(i, c)| {
                let op = op.clone();
                swatch(("sw", i), c, now == Some(c))
                    .on_click(cx.listener(move |v, _, _, cx| v.book_op(|b| op(b, Some(c)), cx)))
            }),
    )
}

/// 書式の操作の色の見本（文字色・塗り）。
// mutants: untested — GPUI の要素を作るだけ（押された状態は Inspect::pressed でテスト済み）
fn cmd_swatch(
    id: impl Into<gpui::ElementId>,
    color: u32,
    cmd: FormatCmd,
    ctx: Option<(&Inspect, &ui_layout::Rect)>,
    cx: &mut Context<SheetsApp>,
) -> gpui::Stateful<gpui::Div> {
    let el = swatch(id, color, ctx.is_some_and(|(i, _)| i.pressed(&cmd)));
    if ctx.is_some() {
        el.on_click(cx.listener(move |v, _, _, cx| v.run_format(&cmd, cx)))
    } else {
        disabled(el)
    }
}

/// 範囲の中で値が混ざっていれば「混在」。
// mutants: untested — GPUI の要素を作るだけ（混在の判定は Inspect でテスト済み）
fn mixed_hint(mixed: bool) -> Option<gpui::Div> {
    mixed.then(|| panel::hint("混在"))
}

/// 見えているセルだけを描く（5000 行以上でも軽い）。
// mutants: untested — Book::plan の計画を GPUI の要素に写すだけ（座標・範囲・罫線・はみ出し・順・編集中の文字・オートフィルのつまみと枠・未対応の関数の角の印は plan_grid と Book::plan、フィルターの▼は Book::filter_buttons でテスト済み）
fn grid_cells(b: &Book, vw: f32, vh: f32) -> gpui::Div {
    let plan = b.plan((vw, vh));
    let cells = plan.cells.into_iter().map(|p| {
        let st = &p.style;
        let mut el = cell(p.left, p.top, p.w, p.h, theme::rgb(p.bg))
            .text_color(theme::rgb(p.fg))
            .text_size(px(p.size));
        if let Some(f) = &st.font {
            el = el.font_family(f.to_string());
        }
        el = match p.align {
            render_format::Align::Left => el,
            render_format::Align::Center => el.text_center(),
            render_format::Align::Right => el.text_right(),
        };
        if st.wrap {
            el = el.whitespace_normal();
        }
        if st.bold {
            el = el.font_weight(gpui::FontWeight::BOLD);
        }
        if st.italic {
            el = el.italic();
        }
        if st.underline {
            el = el.underline();
        }
        el = el
            .children(p.edges.iter().map(edge))
            .children(p.bar.as_ref().map(|bar| edge(bar).opacity(0.6)));
        if p.active {
            el = el.border_1().border_color(theme::SELECT_BORDER);
        }
        if p.caret.is_some() {
            return el
                .flex()
                .items_center()
                .border_color(theme::SELECT_BORDER)
                .children(edit_line(
                    b.edit_runs().unwrap_or_default(),
                    theme::rgb(p.fg),
                ));
        }
        // 縦の配置: 文字の塊を plan の上端に置く（セルの枠で切る）。
        el.child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .px_1()
                .top(px(p.text_top))
                .line_height(px(p.line_h))
                .child(p.text),
        )
    });
    let head = |h: sheet_view::HeadPlan| {
        let bg = if h.hot {
            theme::SELECT_FILL
        } else {
            theme::PANEL
        };
        cell(h.left, h.top, h.w, h.h, bg)
            .text_center()
            // 選択中の見出しは TEXT（SELECT_FILL の地に TEXT_MUTED は 4.17:1 で足りない）。
            .text_color(if h.hot {
                theme::TEXT
            } else {
                theme::TEXT_MUTED
            })
            .child(h.label)
    };
    div()
        .size_full()
        .relative()
        .overflow_hidden()
        .children(cells)
        .children(plan.unsupported.iter().map(edge))
        .children(plan.ref_boxes.iter().map(|r| {
            div()
                .absolute()
                .left(px(r.x))
                .top(px(r.y))
                .w(px(r.w))
                .h(px(r.h))
                .border_2()
                .border_color(theme::rgb(r.color))
        }))
        .children(plan.copy_box.map(|r| {
            div()
                .absolute()
                .left(px(r.x))
                .top(px(r.y))
                .w(px(r.w))
                .h(px(r.h))
                .border_2()
                .border_dashed()
                .border_color(theme::rgb(r.color))
        }))
        // ▼はつまみの下（押したときはつまみが先）。
        .children(b.filter_buttons((vw, vh)).into_iter().map(|f| {
            edge(&f.piece)
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .text_size(px(9.))
                .text_color(theme::rgb(0xFFFFFF))
                .child(f.label())
        }))
        .children(b.list_button((vw, vh)).map(|p| {
            edge(&p)
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .text_size(px(9.))
                .text_color(theme::rgb(0xFFFFFF))
                .child("▼")
        }))
        .children(plan.fill_box.map(|r| {
            div()
                .absolute()
                .left(px(r.x))
                .top(px(r.y))
                .w(px(r.w))
                .h(px(r.h))
                .border_1()
                .border_dashed()
                .border_color(theme::rgb(r.color))
        }))
        .children(plan.fill_handle.map(|p| {
            edge(&p)
                .border_1()
                .border_color(theme::BACKGROUND)
                .cursor_crosshair()
        }))
        // 固定の境目の線（セルと枠の上、見出しの下）。
        .children(plan.freeze_x.map(|x| {
            edge(&sheet_view::Piece {
                x: x - 1.0,
                y: 0.0,
                w: 2.0,
                h: vh,
                color: theme::FREEZE_LINE,
            })
        }))
        .children(plan.freeze_y.map(|y| {
            edge(&sheet_view::Piece {
                x: 0.0,
                y: y - 1.0,
                w: vw,
                h: 2.0,
                color: theme::FREEZE_LINE,
            })
        }))
        .children(plan.col_heads.into_iter().map(head))
        .children(plan.row_heads.into_iter().map(head))
        .child(cell(0.0, 0.0, HDR_W, HDR_H, theme::PANEL))
        .children(b.resize_guide((vw, vh)).map(|p| edge(&p)))
}

impl SheetsApp {
    // mutants: untested — GPUI の描画配線（寸法・合計・範囲は ui_layout.rs、可視範囲は grid.rs で固定）
    /// `home` は画面の入れ物に焦点がある（Enter で「ファイルを開く」ので、そのボタンに枠を出す）。
    fn start_screen(
        &self,
        error: Option<&str>,
        loading: bool,
        home: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut col = div()
            .w(px(560.))
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_2xl().child("PPEW Sheets"));
        if loading {
            return Self::centered(
                col.child(div().text_color(theme::TEXT_MUTED).child("読み込み中…")),
            );
        }
        if let Some(e) = error {
            col = col.child(div().text_color(theme::ERROR).child(e.to_string()));
        }
        col = col.child(
            button("new")
                .w(px(160.))
                .py_1()
                .rounded_md()
                .bg(theme::PANEL)
                .text_color(theme::TEXT)
                .flex()
                .justify_center()
                .hover(|s| s.bg(theme::HOVER))
                .on_click(cx.listener(|v, _, window, cx| v.new_command(window, cx)))
                .child(if cfg!(target_os = "macos") {
                    "新しい表 ⌘N"
                } else {
                    "新しい表 Ctrl+N"
                }),
        );
        col = col.child(
            button("open")
                .w(px(160.))
                .py_1()
                .rounded_md()
                .bg(theme::ACCENT)
                .text_color(theme::TEXT)
                .flex()
                .justify_center()
                .when(home, |d| d.border_color(theme::FOCUS))
                .on_click(cx.listener(|v, _, window, cx| v.prompt_open(window, cx)))
                .child(if cfg!(target_os = "macos") {
                    "ファイルを開く ⌘O"
                } else {
                    "ファイルを開く Ctrl+O"
                }),
        );
        col = col.child(
            div()
                .pt_4()
                .text_sm()
                .text_color(theme::TEXT_MUTED)
                .child("最近使ったファイル"),
        );
        if self.recent.is_empty() {
            col = col.child(
                div()
                    .text_sm()
                    .text_color(theme::TEXT_MUTED)
                    .child("まだありません"),
            );
        }
        for (i, path) in self.recent.iter().enumerate() {
            let p = path.clone();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let dir = path
                .parent()
                .map(|d| d.to_string_lossy().into_owned())
                .unwrap_or_default();
            col = col.child(
                button(("recent", i))
                    .hover(|s| s.bg(theme::HOVER))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .on_click(cx.listener(move |v, _, window, cx| v.open(p.clone(), window, cx)))
                    .child(div().child(name))
                    .child(div().text_xs().text_color(theme::TEXT_MUTED).child(dir)),
            );
        }
        Self::centered(col)
    }

    /// CSV の文字コードを選ぶ欄（文字コードの一覧・「読めない文字を置き換える」・開く・やめる）。
    // mutants: untested — GPUI の要素とクリックの配線（選んだ設定・文言・開き直しの決まりは csv_open の csv_open_pick_encoding_and_reopen でテスト済み）
    /// `home` は画面の入れ物に焦点がある（↑↓ で選び Enter で開くので、一覧に枠を出す）。
    fn encoding_picker(
        &self,
        p: &csv_open::EncodingPick,
        home: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let name = csv_open::title(&p.path);
        let mut list = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(gpui::transparent_black())
            .when(home, |d| d.border_color(theme::FOCUS));
        for (i, enc) in ppew_sml::CsvEncoding::ALL.iter().enumerate() {
            let on = i == p.choice;
            list = list.child(
                // 一覧は ↑↓ で選ぶので、1つずつは Tab で止まらない。
                button(("csv-encoding", i))
                    .tab_stop(false)
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .when(on, |s| s.bg(theme::ACCENT))
                    .when(!on, |s| s.hover(|s| s.bg(theme::HOVER)))
                    .child(format!("{} {}", if on { "●" } else { "○" }, enc.label()))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if let Phase::Encoding(p) = &mut v.phase {
                            p.choice = i;
                            cx.notify();
                        }
                    })),
            );
        }
        let (path, opts) = (p.path.clone(), p.options());
        let again = p.clone();
        div()
            .w(px(560.))
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_2xl().child("PPEW Sheets"))
            .child(div().child(name))
            .child(div().child(p.message()))
            .child(list)
            .child(
                button("csv-replace")
                    .hover(|s| s.bg(theme::HOVER))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .child(format!(
                        "{} 読めない文字を置き換える（置き換えたら上書きせず、別名で保存します）",
                        if p.replace { "☑" } else { "☐" }
                    ))
                    .on_click(cx.listener(|v, _, _, cx| {
                        if let Phase::Encoding(p) = &mut v.phase {
                            p.replace = !p.replace;
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("csv-open")
                            .w(px(160.))
                            .py_1()
                            .rounded_md()
                            .bg(theme::ACCENT)
                            .text_color(theme::TEXT)
                            .flex()
                            .justify_center()
                            .child("この文字コードで開く")
                            .on_click(cx.listener(move |v, _, window, cx| {
                                v.open_with(path.clone(), opts, Some(again.clone()), window, cx)
                            })),
                    )
                    .child(
                        button("csv-cancel")
                            .w(px(120.))
                            .py_1()
                            .rounded_md()
                            .hover(|s| s.bg(theme::HOVER))
                            .flex()
                            .justify_center()
                            .child("やめる")
                            .on_click(cx.listener(|v, _, window, cx| v.cancel_pick(window, cx))),
                    ),
            )
    }

    fn centered(col: gpui::Div) -> gpui::Div {
        div()
            .size_full()
            .flex()
            .justify_center()
            .pt(px(120.))
            .child(col)
    }

    /// 右パネルの入力欄（押すと開く。開いていれば打っている文字とカーソル）。
    // mutants: untested — GPUI の要素とクリックの配線（出す値・混在は Inspect::field_text、開き方は Book::open_field でテスト済み）
    fn field_box(
        &self,
        f: format_panel::Field,
        b: &Book,
        ins: Option<&Inspect>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let name = match f {
            format_panel::Field::Rule(_) => "field-rule",
            format_panel::Field::Chart(_) => "field-chart",
            format_panel::Field::NumFmt => "field-numfmt",
            format_panel::Field::FontName => "field-font",
            format_panel::Field::FontSize => "field-size",
            format_panel::Field::ColWidth => "field-col-width",
            format_panel::Field::RowHeight => "field-row-height",
            format_panel::Field::SheetName => "field-sheet-name",
            format_panel::Field::FilterNum1 => "field-filter-num1",
            format_panel::Field::FilterNum2 => "field-filter-num2",
            format_panel::Field::FilterText => "field-filter-text",
            format_panel::Field::FindText => "field-find-text",
            format_panel::Field::FindWith => "field-find-with",
        };
        let id: gpui::ElementId = match f {
            format_panel::Field::Rule(r) => (name, r as usize).into(),
            format_panel::Field::Chart(c) => (name, c as usize).into(),
            _ => name.into(),
        };
        let el = button(id)
            .flex()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .h(px(24.))
            .px_1()
            .rounded_sm()
            .bg(theme::BACKGROUND)
            .border_color(theme::BORDER)
            .text_xs();
        let Some(ins) = ins.filter(|_| b.field_enabled(f)) else {
            return disabled(el);
        };
        if let Some(open) = b.field.as_ref().filter(|o| o.field == f) {
            return input_children(
                el.border_color(theme::SELECT_BORDER),
                &open.input,
                self.field_bounds.clone(),
            );
        }
        let el = el.on_click(cx.listener(move |v, _, window, cx| v.open_field(f, window, cx)));
        match b.field_text(f, ins) {
            Some(t) if !t.is_empty() => el.child(t),
            Some(_) => el.text_color(theme::TEXT_MUTED).child("既定"),
            None => el.text_color(theme::TEXT_MUTED).child("混在"),
        }
    }

    /// 右パネルの「グラフ」の欄（グラフを選んでいる間だけ）。種類・タイトル・凡例・軸のタイトル・データ範囲・
    /// 系列の色・削除。未対応の種類は変更を断る文言と削除だけ。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（出す値・使えるか・当て方は chart_edit の chart_edit_* でテスト済み）
    fn chart_section(
        &self,
        b: &Book,
        ins: Option<&Inspect>,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        use chart_edit::{ChartField, NewKind};
        use format_panel::Field;
        b.chart_index()?;
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .pb_2()
            .child(panel::heading("グラフ"));
        let delete = op_button(
            "chart-delete",
            "グラフを削除",
            true,
            false,
            |b| {
                b.delete_chart();
            },
            cx,
        );
        let Some(spec) = b.selected_spec() else {
            return Some(
                sec.child(panel::hint(chart_edit::UNSUPPORTED))
                    .child(delete),
            );
        };
        let now = NewKind::of(&spec.kind);
        sec = sec
            .child(panel::hint("種類"))
            .child(
                panel::row().children(NewKind::ALL.into_iter().enumerate().map(|(i, k)| {
                    op_button(
                        ("chart-kind", i),
                        k.label(),
                        true,
                        now == Some(k),
                        move |b| {
                            b.set_chart_kind(k);
                        },
                        cx,
                    )
                })),
            )
            .child(panel::hint("タイトル"))
            .child(self.field_box(Field::Chart(ChartField::Title), b, ins, cx))
            .child(check_button(
                "chart-legend",
                "凡例を出す".into(),
                spec.legend,
                |b| {
                    b.toggle_chart_legend();
                },
                cx,
            ))
            .child(panel::hint("横軸のタイトル"))
            .child(self.field_box(Field::Chart(ChartField::XTitle), b, ins, cx))
            .child(panel::hint("縦軸のタイトル"))
            .child(self.field_box(Field::Chart(ChartField::YTitle), b, ins, cx))
            .child(panel::hint("データ範囲（1行目が系列名、1列目が分類）"))
            .child(self.field_box(Field::Chart(ChartField::Data), b, ins, cx));
        for (i, c) in spec.colors.iter().enumerate() {
            sec = sec
                .child(panel::hint(format!("系列 {} の色", i + 1)))
                .child(swatch_row(
                    ("chart-color", i),
                    c.map(chart_edit::from_color),
                    true,
                    cx,
                    move |b, c| {
                        b.set_series_color(i, c);
                    },
                ));
        }
        Some(sec.child(delete))
    }

    /// 右パネル（選んだ物の設定だけ。グラフ・ピボット・セル）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（出す欄は Book::panel_plan、押された状態・混在・操作は format_panel でテスト済み）
    fn format_panel(
        &self,
        b: &Book,
        ins: Option<&Inspect>,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        use format_panel::{BORDER_TARGETS, Field, Flag, LINE_STYLES, Mixed, NumKind, SWATCHES};
        use ppew_sml::{HAlign, VAlign};
        let rect = b.sel.rect(b.state.sel);
        let ctx = ins.map(|i| (i, &rect));
        let mixed = |f: fn(&Inspect) -> bool| ins.is_some_and(f);
        let pick = b.border_pick;
        let mut col = div()
            .id("format-panel")
            .w(px(RIGHT_W))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .overflow_y_scroll()
            .bg(theme::PANEL)
            .border_l_1()
            .border_color(theme::BORDER)
            .track_focus(&self.panel_focus)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when(focused, |d| d.border_1().border_color(theme::FOCUS))
            .text_sm()
            .text_color(theme::TEXT);
        // 選んだ物の欄だけを出す（AC-027。決まりは Book::panel_plan）。閲覧モードは検索とピボット（見るだけ）。
        let plan = b.panel_plan();
        if plan.find {
            col = col.child(self.find_section(b, ins, cx));
        }
        if let (true, Some(p)) = (plan.filter, &b.filter) {
            col = col.child(self.filter_section(b, p, ins, cx));
        }
        if plan.cond {
            col = col.child(self.cond_section(b, ins, cx));
        }
        if plan.valid {
            col = col.child(self.valid_section(b, ins, cx));
        }
        match plan.kind {
            None => return col,
            Some(format_panel::PanelKind::Chart) => {
                return col.children(self.chart_section(b, ins, cx));
            }
            Some(format_panel::PanelKind::Pivot) => {
                return col.children(Self::pivot_section(b, cx));
            }
            Some(format_panel::PanelKind::Cell) => {}
        }
        col = col
            .child(panel::heading("セルの書式"))
            .child(panel::hint(ui_layout::name_box(&rect)));
        if ins.is_none() {
            col = col.child(panel::hint("この表は書式を変えられません"));
        }

        col = col
            .child(panel::heading("数値の形式"))
            .child(
                panel::row()
                    .children(NumKind::ALL.into_iter().enumerate().map(|(i, k)| {
                        cmd_button(("p-num", i), k.label(), FormatCmd::NumFmt(k), ctx, cx)
                    }))
                    .children(mixed_hint(mixed(|i| i.num_fmt == Mixed::Mixed))),
            )
            .child(panel::hint("ユーザー定義の書式コード"))
            .child(self.field_box(Field::NumFmt, b, ins, cx));

        col = col
            .child(panel::heading("フォント"))
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(self.field_box(
                        Field::FontName,
                        b,
                        ins,
                        cx,
                    )))
                    .child(
                        div()
                            .w(px(56.))
                            .child(self.field_box(Field::FontSize, b, ins, cx)),
                    ),
            )
            .child(
                panel::row().children(
                    [
                        (Flag::Bold, "太字"),
                        (Flag::Italic, "斜体"),
                        (Flag::Underline, "下線"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (f, label))| {
                        cmd_button(("p-flag", i), label, FormatCmd::Toggle(f), ctx, cx)
                    }),
                ),
            );

        col = col
            .child(panel::heading("文字色"))
            .child(
                panel::row()
                    .child(cmd_button(
                        "p-color-auto",
                        "自動",
                        FormatCmd::TextColor(None),
                        ctx,
                        cx,
                    ))
                    .children(SWATCHES.into_iter().enumerate().map(|(i, c)| {
                        cmd_swatch(("p-color", i), c, FormatCmd::TextColor(Some(c)), ctx, cx)
                    }))
                    .children(mixed_hint(mixed(|i| i.text_color == Mixed::Mixed))),
            )
            .child(panel::heading("塗りつぶし"))
            .child(
                panel::row()
                    .child(cmd_button(
                        "p-fill-none",
                        "なし",
                        FormatCmd::Fill(None),
                        ctx,
                        cx,
                    ))
                    .children(SWATCHES.into_iter().enumerate().map(|(i, c)| {
                        cmd_swatch(("p-fill", i), c, FormatCmd::Fill(Some(c)), ctx, cx)
                    }))
                    .children(mixed_hint(mixed(|i| i.fill == Mixed::Mixed))),
            );

        // 罫線: 線の種類と色を選んでから、付ける場所を押す。
        let usable = ins.is_some();
        col = col
            .child(panel::heading("罫線"))
            .child(
                panel::row().children(LINE_STYLES.into_iter().enumerate().map(
                    |(i, (st, label))| {
                        panel::button(("p-line", i), label)
                            .when(pick.style == st, |d| {
                                d.bg(theme::SELECT_FILL).border_color(theme::SELECT_BORDER)
                            })
                            .when(!usable, disabled)
                            .when(usable, |d| {
                                d.on_click(cx.listener(move |v, _, _, cx| {
                                    if let Phase::Ready(b) = &mut v.phase {
                                        b.border_pick.style = st;
                                        cx.notify();
                                    }
                                }))
                            })
                    },
                )),
            )
            .child(
                panel::row().children(SWATCHES.into_iter().enumerate().map(|(i, c)| {
                    swatch(("p-line-color", i), c, pick.color == c)
                        .when(!usable, disabled)
                        .when(usable, |d| {
                            d.on_click(cx.listener(move |v, _, _, cx| {
                                if let Phase::Ready(b) = &mut v.phase {
                                    b.border_pick.color = c;
                                    cx.notify();
                                }
                            }))
                        })
                })),
            )
            .child(
                panel::row().children(BORDER_TARGETS.into_iter().enumerate().map(
                    |(i, (t, label))| {
                        cmd_button(("p-border", i), label, FormatCmd::Border(t), ctx, cx)
                    },
                )),
            );

        col = col
            .child(panel::heading("配置"))
            .child(
                panel::row()
                    .children(
                        [
                            (HAlign::General, "標準"),
                            (HAlign::Left, "左"),
                            (HAlign::Center, "中央"),
                            (HAlign::Right, "右"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, (h, label))| {
                            cmd_button(("p-h", i), label, FormatCmd::HAlign(h), ctx, cx)
                        }),
                    )
                    .children(mixed_hint(mixed(|i| i.h_align == Mixed::Mixed))),
            )
            .child(
                panel::row()
                    .children(
                        [
                            (VAlign::Top, "上"),
                            (VAlign::Center, "上下中央"),
                            (VAlign::Bottom, "下"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, (v, label))| {
                            cmd_button(("p-v", i), label, FormatCmd::VAlign(v), ctx, cx)
                        }),
                    )
                    .children(mixed_hint(mixed(|i| i.v_align == Mixed::Mixed))),
            )
            .child(panel::row().child(cmd_button(
                "p-wrap",
                "折り返して全体を表示",
                FormatCmd::Toggle(Flag::Wrap),
                ctx,
                cx,
            )));

        let col = col.child(panel::heading("結合")).child(
            panel::row()
                .child(cmd_button("p-merge", "結合", FormatCmd::Merge, ctx, cx))
                .child(cmd_button("p-unmerge", "解除", FormatCmd::Unmerge, ctx, cx)),
        );

        // 行と列（列全体・行全体を見出しで選んで使う）。
        let whole = b.sel.whole;
        let editable = ins.is_some();
        let [ic, dc, hc, uc, ir, dr, hr, ur] = structure::StructCmd::BUTTONS;
        let mut row = |id, cmds: [structure::StructCmd; 4]| {
            panel::row().flex_wrap().children(
                cmds.into_iter()
                    .enumerate()
                    .map(|(i, c)| struct_button((id, i), c, whole, editable, cx)),
            )
        };
        let cols_row = row("p-col", [ic, dc, hc, uc]);
        let rows_row = row("p-row", [ir, dr, hr, ur]);
        col.child(panel::heading("行と列"))
            .child(panel::hint("列・行の見出しを押して選ぶと使えます"))
            .child(cols_row)
            .child(
                panel::row()
                    .child(div().child("列の幅"))
                    .child(self.field_box(Field::ColWidth, b, ins, cx)),
            )
            .child(rows_row)
            .child(
                panel::row()
                    .child(div().child("行の高さ"))
                    .child(self.field_box(Field::RowHeight, b, ins, cx)),
            )
            .child(panel::heading("枠の固定"))
            .child(panel::hint(
                "選んだセルの上の行と左の列を、スクロールしても残します",
            ))
            .child(
                panel::row()
                    .child(grid_button(
                        "p-freeze",
                        "枠を固定",
                        b.can_freeze(),
                        |b, vp| {
                            b.freeze_here(vp);
                        },
                        cx,
                    ))
                    .child(grid_button(
                        "p-unfreeze",
                        "固定を解除",
                        b.can_unfreeze(),
                        |b, vp| {
                            b.unfreeze(vp);
                        },
                        cx,
                    )),
            )
            .child(Self::sort_section(b, editable, cx))
            .child(panel::heading("規則"))
            .child(
                panel::row()
                    .child(op_button(
                        "open-cf",
                        "条件付き書式",
                        editable,
                        b.cond.open,
                        |b| b.open_rules(false),
                        cx,
                    ))
                    .child(op_button(
                        "open-dv",
                        "入力規則",
                        editable,
                        b.valid.open,
                        |b| b.open_rules(true),
                        cx,
                    )),
            )
    }

    /// 右パネルのピボットの欄（選んだセルがピボットの中のとき）: 更新・フィールドの一覧・4つの箱。
    /// フィールドは箱へドラッグするか一覧のボタンで置く。箱の札は ↑↓ で並べ替え・× で外す（一覧へ
    /// ドラッグしても外れる）。閲覧モードは見るだけ。
    // mutants: untested — GPUI の要素の組み立てとドラッグ・クリックの配線（当たり・箱の中身・落とし先・操作は pivot_ui でテスト済み）
    fn pivot_section(b: &Book, cx: &mut Context<Self>) -> Option<gpui::Div> {
        use pivot_ui::{Area, Boxes, DraggedField, DropAt, PAGE_ITEMS_SHOWN};
        let t = b.current_pivot()?;
        let on = b.can_edit_pivot();
        let x = Boxes::of(t);
        let name = |f: u32| pivot_ui::field_name(t, f);
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading("ピボット"))
            .child(panel::hint(t.name.clone()))
            .child(panel::row().child(op_button(
                "pv-refresh",
                "更新",
                on,
                false,
                |b| {
                    b.refresh_pivot();
                },
                cx,
            )));
        if b.reader {
            sec = sec.child(panel::hint("閲覧モードでは変更・更新できません"));
        }
        // フィールドの一覧（箱からここへ落とすと外す）
        sec = sec.child(panel::hint(
            "フィールド（箱へドラッグするか、ボタンで置く）",
        ));
        let mut list = div()
            .id("pv-fields")
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .border_1()
            .border_color(theme::BORDER)
            .rounded_sm();
        if on {
            list = list
                .drag_over::<DraggedField>(|s, _, _, _| s.bg(theme::HOVER))
                .on_drop(cx.listener(|v, d: &DraggedField, _, cx| {
                    let d = d.clone();
                    v.book_op(
                        move |b| {
                            b.pivot_change(|x, t| x.drop_field(t, &d, DropAt::List));
                        },
                        cx,
                    )
                }));
        }
        let n = t.cache.fields.len();
        for f in (0..n).take(PAGE_ITEMS_SHOWN) {
            let f = f as u32;
            let drag = on.then(|| DraggedField {
                field: f,
                from: None,
                name: name(f),
            });
            let mut r =
                panel::row().child(pivot_chip(("pv-f", f as usize), name(f), drag, None, cx));
            for a in [Area::Rows, Area::Cols, Area::Values, Area::Filters] {
                let pressed = match a {
                    Area::Values => x.data.iter().any(|d| d.field == f),
                    _ => x.on_axis(f) == Some(a),
                };
                r = r.child(op_button(
                    (a.label(), f as usize),
                    a.label(),
                    on,
                    pressed,
                    move |b| {
                        b.pivot_change(|x, t| x.place(t, f, None, a, None));
                    },
                    cx,
                ));
            }
            list = list.child(r);
        }
        if n > PAGE_ITEMS_SHOWN {
            list = list.child(panel::hint(format!("ほか {} 件", n - PAGE_ITEMS_SHOWN)));
        }
        sec = sec.child(list);
        // 4つの箱
        for a in Area::ALL {
            let mut bx = div()
                .id(("pv-box", a as usize))
                .flex()
                .flex_col()
                .gap_1()
                .p_1()
                .min_h(px(28.))
                .border_1()
                .border_color(theme::BORDER)
                .rounded_sm();
            if on {
                bx = bx
                    .drag_over::<DraggedField>(|s, _, _, _| s.bg(theme::HOVER))
                    .on_drop(cx.listener(move |v, d: &DraggedField, _, cx| {
                        let d = d.clone();
                        v.book_op(
                            move |b| {
                                b.pivot_change(|x, t| x.drop_field(t, &d, DropAt::Box(a)));
                            },
                            cx,
                        )
                    }));
            }
            if x.len(a) == 0 {
                bx = bx.child(panel::hint("（ここへドラッグ）"));
            }
            for i in 0..x.len(a) {
                let Some(f) = x.field_at(a, i) else {
                    continue;
                };
                let label = match a {
                    Area::Values => x.data.get(i).map_or_else(String::new, |d| d.name.clone()),
                    _ => name(f),
                };
                let drag = on.then(|| DraggedField {
                    field: f,
                    from: Some((a, i)),
                    name: label.clone(),
                });
                let id = (a as usize) * 100_000 + i;
                let r = panel::row()
                    .child(pivot_chip(
                        ("pv-chip", id),
                        label,
                        drag,
                        on.then_some(DropAt::Chip(a, i)),
                        cx,
                    ))
                    .child(op_button(
                        ("pv-up", id),
                        "↑",
                        on && i > 0,
                        false,
                        move |b| {
                            b.pivot_change(|x, _| x.shift(a, i, true));
                        },
                        cx,
                    ))
                    .child(op_button(
                        ("pv-down", id),
                        "↓",
                        on && i + 1 < x.len(a),
                        false,
                        move |b| {
                            b.pivot_change(|x, _| x.shift(a, i, false));
                        },
                        cx,
                    ))
                    .child(op_button(
                        ("pv-remove", id),
                        "×",
                        on,
                        false,
                        move |b| {
                            b.pivot_change(|x, _| x.remove(a, i));
                        },
                        cx,
                    ));
                // 値は集計の種類、フィルターは選ぶ項目
                let sub = match a {
                    Area::Values => {
                        let now = x.data.get(i).map(|d| d.subtotal.clone());
                        let mut row = panel::row();
                        for (k, (s, label)) in pivot_ui::subtotals().into_iter().enumerate() {
                            let pressed = now.as_ref() == Some(&s);
                            row = row.child(op_button(
                                ("pv-sub", id * 8 + k),
                                label,
                                on,
                                pressed,
                                move |b| {
                                    let s = s.clone();
                                    b.pivot_change(move |x, t| x.set_subtotal(t, i, s));
                                },
                                cx,
                            ));
                        }
                        Some(row)
                    }
                    Area::Filters => {
                        let now = x.pages.get(i).and_then(|p| p.item);
                        Some(match pivot_ui::page_items(t, f) {
                            Err(why) => panel::hint(why),
                            Ok(items) => {
                                let more = items.len().saturating_sub(PAGE_ITEMS_SHOWN);
                                let mut l = div()
                                    .id(("pv-items", id))
                                    .flex()
                                    .flex_col()
                                    .max_h(px(160.))
                                    .overflow_y_scroll()
                                    .child(pivot_pick(
                                        ("pv-all", id),
                                        "(すべて)".into(),
                                        now.is_none(),
                                        on,
                                        move |b| {
                                            b.pivot_change(|x, _| x.set_page_item(i, None));
                                        },
                                        cx,
                                    ));
                                for (k, label) in items.into_iter().take(PAGE_ITEMS_SHOWN) {
                                    l = l.child(pivot_pick(
                                        ("pv-item", id * PAGE_ITEMS_SHOWN + k as usize),
                                        label,
                                        now == Some(k),
                                        on,
                                        move |b| {
                                            b.pivot_change(|x, _| x.set_page_item(i, Some(k)));
                                        },
                                        cx,
                                    ));
                                }
                                if more > 0 {
                                    l = l.child(panel::hint(format!("ほか {more} 件")));
                                }
                                div().child(l)
                            }
                        })
                    }
                    _ => None,
                };
                bx = bx.child(r).children(sub);
            }
            sec = sec.child(panel::hint(a.label())).child(bx);
        }
        Some(sec)
    }

    /// 右パネルの条件付き書式の欄（優先順位の順の一覧・追加・変更・削除・上へ/下へ）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（規則の作り方・押せるか・当て方は conditional_format でテスト済み）
    fn cond_section(&self, b: &Book, ins: Option<&Inspect>, cx: &mut Context<Self>) -> gpui::Div {
        use conditional_format::{can_move, rule_label};
        let editable = ins.is_some();
        let rules = b.cond_rules();
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading("条件付き書式"))
            .child(panel::hint("表示中のシートの規則（上ほど先に当たる）"));
        if rules.is_empty() {
            sec = sec.child(panel::hint("このシートに条件付き書式はありません"));
        }
        let len = rules.len();
        for (pos, info) in rules.iter().enumerate() {
            let i = info.index;
            sec = sec.child(div().text_xs().child(rule_label(info))).child(
                panel::row()
                    .child(op_button(
                        ("cf-edit", pos),
                        "変更",
                        editable && info.rule.is_some(),
                        false,
                        move |b| b.cf_edit(i),
                        cx,
                    ))
                    .child(op_button(
                        ("cf-up", pos),
                        "上へ",
                        editable && can_move(len, pos, true),
                        false,
                        move |b| {
                            b.cf_move(i, true);
                        },
                        cx,
                    ))
                    .child(op_button(
                        ("cf-down", pos),
                        "下へ",
                        editable && can_move(len, pos, false),
                        false,
                        move |b| {
                            b.cf_move(i, false);
                        },
                        cx,
                    ))
                    .child(op_button(
                        ("cf-del", pos),
                        "削除",
                        editable,
                        false,
                        move |b| {
                            b.cf_delete(i);
                        },
                        cx,
                    )),
            );
        }
        if rules.iter().any(|r| r.rule.is_none()) {
            sec = sec.child(panel::hint(
                "変更できない種類は、削除と順番の入れ替えだけできます",
            ));
        }
        sec = sec.child(
            panel::row()
                .child(op_button(
                    "cf-add",
                    "選択範囲に追加",
                    editable,
                    false,
                    Book::cf_new,
                    cx,
                ))
                .child(op_button(
                    "cf-close",
                    "閉じる",
                    true,
                    false,
                    Book::close_cond,
                    cx,
                )),
        );
        match &b.cond.form {
            Some(f) => sec.child(self.cf_form(b, f, ins, cx)),
            None => sec,
        }
    }

    /// 条件付き書式の規則を足す・変える欄（種類・条件・書式）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（欄の状態から規則を作る計算は CfForm でテスト済み）
    fn cf_form(
        &self,
        b: &Book,
        f: &conditional_format::CfForm,
        ins: Option<&Inspect>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        use conditional_format::{CF_OPS, CfFlag, CfKind, ranges_text, rank_max, two_values};
        use format_panel::{Field, RuleField};
        use ppew_sml::CfRuleSpec;
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .border_1()
            .border_color(theme::BORDER)
            .rounded_sm()
            .child(panel::hint(format!(
                "{}: {}",
                if f.index.is_some() {
                    "規則を変える"
                } else {
                    "規則を追加"
                },
                ranges_text(&f.ranges)
            )))
            .child(
                panel::row().children(CfKind::ALL.into_iter().enumerate().map(|(i, k)| {
                    op_button(
                        ("cf-kind", i),
                        k.label(),
                        true,
                        f.kind() == k,
                        move |b| b.with_cf(|f| f.set_kind(k)),
                        cx,
                    )
                })),
            );
        match &f.spec {
            CfRuleSpec::CellValue { op, .. } => {
                let now = *op;
                sec = sec
                    .child(panel::row().children(CF_OPS.into_iter().enumerate().map(
                        |(i, (o, label))| {
                            op_button(
                                ("cf-op", i),
                                label,
                                true,
                                now == o,
                                move |b| b.with_cf(|f| f.set_op(o)),
                                cx,
                            )
                        },
                    )))
                    .child(self.field_box(Field::Rule(RuleField::CfValue1), b, ins, cx));
                if two_values(now) {
                    sec = sec.child(panel::hint("から")).child(self.field_box(
                        Field::Rule(RuleField::CfValue2),
                        b,
                        ins,
                        cx,
                    ));
                }
                sec = sec.child(panel::hint("数値・文字・= で始まる数式"));
            }
            CfRuleSpec::TopBottom {
                bottom, percent, ..
            } => {
                let (bottom, percent) = (*bottom, *percent);
                sec = sec
                    .child(
                        panel::row()
                            .child(op_button(
                                "cf-top",
                                "上位",
                                true,
                                !bottom,
                                |b| b.with_cf(|f| f.set_top(Some(false), None)),
                                cx,
                            ))
                            .child(op_button(
                                "cf-bottom",
                                "下位",
                                true,
                                bottom,
                                |b| b.with_cf(|f| f.set_top(Some(true), None)),
                                cx,
                            ))
                            .child(op_button(
                                "cf-count",
                                "件",
                                true,
                                !percent,
                                |b| b.with_cf(|f| f.set_top(None, Some(false))),
                                cx,
                            ))
                            .child(op_button(
                                "cf-percent",
                                "%",
                                true,
                                percent,
                                |b| b.with_cf(|f| f.set_top(None, Some(true))),
                                cx,
                            )),
                    )
                    .child(self.field_box(Field::Rule(RuleField::CfRank), b, ins, cx))
                    .child(panel::hint(format!("1〜{}", rank_max(percent))));
            }
            CfRuleSpec::DataBar { color } => {
                sec = sec.child(panel::hint("バーの色")).child(swatch_row(
                    "cf-bar",
                    Some(*color),
                    false,
                    cx,
                    |b, c| b.with_cf(|f| f.set_color(0, c.unwrap_or(0))),
                ));
            }
            CfRuleSpec::ColorScale { colors } => {
                let three = colors.len() == 3;
                sec = sec.child(
                    panel::row()
                        .child(op_button(
                            "cf-2",
                            "2色",
                            true,
                            !three,
                            |b| b.with_cf(|f| f.set_scale(false)),
                            cx,
                        ))
                        .child(op_button(
                            "cf-3",
                            "3色",
                            true,
                            three,
                            |b| b.with_cf(|f| f.set_scale(true)),
                            cx,
                        )),
                );
                let names: &[&'static str] = if three {
                    &["最小", "中間", "最大"]
                } else {
                    &["最小", "最大"]
                };
                for (i, (name, c)) in names.iter().zip(colors).enumerate() {
                    sec = sec.child(panel::hint(*name)).child(swatch_row(
                        ("cf-scale", i),
                        Some(*c),
                        false,
                        cx,
                        move |b, c| b.with_cf(|f| f.set_color(i, c.unwrap_or(0))),
                    ));
                }
            }
            CfRuleSpec::Formula { .. } => {
                sec = sec
                    .child(self.field_box(Field::Rule(RuleField::CfFormula), b, ins, cx))
                    .child(panel::hint(
                        "真になるセルに書式を付けます（参照は範囲の左上のセルから見た位置）",
                    ));
            }
        }
        if let Some(st) = f.style() {
            sec = sec
                .child(panel::hint("塗り"))
                .child(swatch_row("cf-fill", st.fill, true, cx, |b, c| {
                    b.with_cf(|f| f.set_fill(c))
                }))
                .child(panel::hint("文字色（黒は付けられません）"))
                .child(swatch_row("cf-color", st.text_color, true, cx, |b, c| {
                    b.with_cf(|f| f.set_text_color(c))
                }))
                .child(
                    panel::row().children(
                        [
                            (CfFlag::Bold, "太字"),
                            (CfFlag::Italic, "斜体"),
                            (CfFlag::Underline, "下線"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, (fl, label))| {
                            op_button(
                                ("cf-flag", i),
                                label,
                                true,
                                f.flag(fl),
                                move |b| b.with_cf(|f| f.toggle_flag(fl)),
                                cx,
                            )
                        }),
                    ),
                );
        }
        sec.child(
            panel::row()
                .child(op_button(
                    "cf-save",
                    if f.index.is_some() {
                        "変更"
                    } else {
                        "追加"
                    },
                    ins.is_some(),
                    false,
                    |b| {
                        b.cf_save();
                    },
                    cx,
                ))
                .child(op_button(
                    "cf-cancel",
                    "やめる",
                    true,
                    false,
                    |b| b.cond.form = None,
                    cx,
                )),
        )
    }

    /// 右パネルの入力規則の欄（選んだセルの規則の表示・作る・変更・削除）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（欄の状態・重なりの誘導・当て方は validation でテスト済み）
    fn valid_section(&self, b: &Book, ins: Option<&Inspect>, cx: &mut Context<Self>) -> gpui::Div {
        use conditional_format::ranges_text;
        let editable = ins.is_some();
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading("入力規則"));
        match b.active_validation() {
            None => {
                sec = sec
                    .child(panel::hint("選んだセルに入力規則はありません"))
                    .child(panel::row().child(op_button(
                        "dv-new",
                        "選択範囲に作る",
                        editable,
                        false,
                        Book::dv_new,
                        cx,
                    )));
            }
            Some((_, v)) => {
                sec = sec
                    .child(panel::hint(format!("範囲: {}", ranges_text(&v.ranges))))
                    .child(div().text_xs().child(validation::summary(&v)));
                if v.show_input && !(v.prompt_title.is_empty() && v.prompt.is_empty()) {
                    sec = sec.child(panel::hint(format!("{} {}", v.prompt_title, v.prompt)));
                }
                sec = sec.child(
                    panel::row()
                        .child(op_button(
                            "dv-edit",
                            "変更",
                            editable,
                            false,
                            Book::dv_edit,
                            cx,
                        ))
                        .child(op_button(
                            "dv-del",
                            "削除",
                            editable,
                            false,
                            |b| {
                                b.dv_delete();
                            },
                            cx,
                        )),
                );
            }
        }
        sec = sec.child(panel::row().child(op_button(
            "dv-close",
            "閉じる",
            true,
            false,
            Book::close_valid,
            cx,
        )));
        match &b.valid.form {
            Some(f) => sec.child(self.dv_form(b, f, ins, cx)),
            None => sec,
        }
    }

    /// 入力規則を作る・変える欄（種類・比べ方・値・空白・プルダウン・メッセージ・エラー）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（欄の状態から規則を作る計算は DvForm でテスト済み）
    fn dv_form(
        &self,
        b: &Book,
        f: &validation::DvForm,
        ins: Option<&Inspect>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        use conditional_format::ranges_text;
        use format_panel::{Field, RuleField};
        use ppew_sml::ValidationKind;
        use validation::{KINDS, OPS, STYLES, two_values, uses_op, value1_label};
        let v = &f.rule;
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .border_1()
            .border_color(theme::BORDER)
            .rounded_sm()
            .child(panel::hint(format!(
                "{}: {}",
                if f.index.is_some() {
                    "規則を変える"
                } else {
                    "規則を作る"
                },
                ranges_text(&v.ranges)
            )))
            .child(
                panel::row().children(KINDS.into_iter().enumerate().map(|(i, (k, label))| {
                    op_button(
                        ("dv-kind", i),
                        label,
                        true,
                        v.kind == k,
                        move |b| b.with_dv(|f| f.set_kind(k)),
                        cx,
                    )
                })),
            );
        if uses_op(v.kind) {
            sec = sec.child(panel::row().children(OPS.into_iter().enumerate().map(
                |(i, (o, label))| {
                    op_button(
                        ("dv-op", i),
                        label,
                        true,
                        v.op == o,
                        move |b| b.with_dv(|f| f.rule.op = o),
                        cx,
                    )
                },
            )));
        }
        if v.kind != ValidationKind::Any {
            sec = sec
                .child(panel::hint(value1_label(v.kind, v.op)))
                .child(self.field_box(Field::Rule(RuleField::DvValue1), b, ins, cx));
            if v.kind == ValidationKind::List {
                sec = sec.child(panel::hint("a,b,c のように区切るか、=$A$1:$A$5"));
            }
        }
        if uses_op(v.kind) && two_values(v.op) {
            sec = sec.child(panel::hint("最大値")).child(self.field_box(
                Field::Rule(RuleField::DvValue2),
                b,
                ins,
                cx,
            ));
        }
        sec = sec.child(check_button(
            "dv-blank",
            "空白を無視する".into(),
            v.allow_blank,
            |b| b.with_dv(|f| f.rule.allow_blank = !f.rule.allow_blank),
            cx,
        ));
        if v.kind == ValidationKind::List {
            sec = sec.child(check_button(
                "dv-dropdown",
                "セルにプルダウンを出す".into(),
                v.in_cell_dropdown,
                |b| b.with_dv(|f| f.rule.in_cell_dropdown = !f.rule.in_cell_dropdown),
                cx,
            ));
        }
        sec.child(check_button(
            "dv-show-input",
            "入力時のメッセージを出す".into(),
            v.show_input,
            |b| b.with_dv(|f| f.rule.show_input = !f.rule.show_input),
            cx,
        ))
        .child(panel::hint("メッセージの題"))
        .child(self.field_box(Field::Rule(RuleField::DvPromptTitle), b, ins, cx))
        .child(panel::hint("メッセージ"))
        .child(self.field_box(Field::Rule(RuleField::DvPrompt), b, ins, cx))
        .child(check_button(
            "dv-show-error",
            "合わない入力にエラーを出す".into(),
            v.show_error,
            |b| b.with_dv(|f| f.rule.show_error = !f.rule.show_error),
            cx,
        ))
        .child(
            panel::row().children(STYLES.into_iter().enumerate().map(|(i, (s, label))| {
                op_button(
                    ("dv-style", i),
                    label,
                    true,
                    v.error_style == s,
                    move |b| b.with_dv(|f| f.rule.error_style = s),
                    cx,
                )
            })),
        )
        .child(panel::hint("エラーの題"))
        .child(self.field_box(Field::Rule(RuleField::DvErrorTitle), b, ins, cx))
        .child(panel::hint("エラーの文"))
        .child(self.field_box(Field::Rule(RuleField::DvError), b, ins, cx))
        .child(
            panel::row()
                .child(op_button(
                    "dv-save",
                    if f.index.is_some() {
                        "変更"
                    } else {
                        "作る"
                    },
                    ins.is_some(),
                    false,
                    |b| {
                        b.dv_save();
                    },
                    cx,
                ))
                .child(op_button(
                    "dv-cancel",
                    "やめる",
                    true,
                    false,
                    |b| b.valid.form = None,
                    cx,
                )),
        )
    }

    /// 右パネルの並べ替えの欄（キーを足す・消す・向き、見出し行、実行）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（キーの上限・見出し行・実行は sort_filter でテスト済み）
    fn sort_section(b: &Book, editable: bool, cx: &mut Context<Self>) -> gpui::Div {
        let keys = &b.sort.keys;
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading("並べ替え"))
            .child(panel::hint(
                "選んだ範囲（1つのセルなら周りの表）を、上のキーから順に並べ替えます",
            ));
        if keys.is_empty() {
            sec = sec.child(panel::hint("キーがありません"));
        }
        for (i, k) in keys.iter().enumerate() {
            sec = sec.child(
                panel::row()
                    .child(
                        div()
                            .w(px(56.))
                            .child(format!("{} 列", sort_filter::col_label(k.col))),
                    )
                    .child(op_button(
                        ("s-dir", i),
                        sort_filter::dir_label(k),
                        editable,
                        false,
                        move |b| b.sort.flip(i),
                        cx,
                    ))
                    .child(op_button(
                        ("s-del", i),
                        "消す",
                        editable,
                        false,
                        move |b| b.sort.remove(i),
                        cx,
                    )),
            );
        }
        sec.child(
            panel::row()
                .child(op_button(
                    "s-add",
                    "選択中の列を足す",
                    editable && b.sort.can_add(),
                    false,
                    Book::add_sort_key,
                    cx,
                ))
                .child(op_button(
                    "s-header",
                    b.sort.header_label(),
                    editable,
                    false,
                    |b| b.sort.cycle_header(),
                    cx,
                )),
        )
        .child(panel::row().child(op_button(
            "s-run",
            "並べ替え",
            editable && !keys.is_empty(),
            false,
            |b| {
                b.sort_from_panel();
            },
            cx,
        )))
    }

    /// 右パネルのフィルターの欄（▼で開いた列の条件）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（条件の作り方・開き方・当て方は sort_filter でテスト済み）
    /// 右パネルの検索と置換の欄（⌘F・⌘H で開く）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（キー・欄の状態・次へ・置換・条件・押せるかは find_replace でテスト済み）
    fn find_section(&self, b: &Book, ins: Option<&Inspect>, cx: &mut Context<Self>) -> gpui::Div {
        use find_replace::FindOpt;
        use format_panel::Field;
        let f = &b.find;
        let has = b.find_has_query();
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading(if b.reader {
                "検索"
            } else {
                "検索と置換"
            }))
            .child(
                panel::row()
                    .child(div().w(px(56.)).child("検索"))
                    .child(self.field_box(Field::FindText, b, ins, cx)),
            );
        if f.replace {
            sec = sec.child(
                panel::row()
                    .child(div().w(px(56.)).child("置換後"))
                    .child(self.field_box(Field::FindWith, b, ins, cx)),
            );
        }
        sec = sec.child(
            panel::row()
                .child(grid_button(
                    "find-prev",
                    "前へ",
                    has,
                    |b, vp| {
                        b.find_step(false, vp);
                    },
                    cx,
                ))
                .child(grid_button(
                    "find-next",
                    "次へ",
                    has,
                    |b, vp| {
                        b.find_step(true, vp);
                    },
                    cx,
                )),
        );
        if f.replace {
            let can = has && f.can_replace();
            sec = sec.child(
                panel::row()
                    .child(grid_button(
                        "find-replace",
                        "置換",
                        can,
                        |b, vp| {
                            b.replace_one(vp);
                        },
                        cx,
                    ))
                    .child(grid_button(
                        "find-replace-all",
                        "すべて置換",
                        can,
                        |b, _| {
                            b.replace_all();
                        },
                        cx,
                    )),
            );
            if !f.can_replace() {
                sec = sec.child(panel::hint(
                    "置換は数式が対象です（値を対象を切ると使えます）",
                ));
            }
        }
        for (i, o) in FindOpt::ALL.into_iter().enumerate() {
            sec = sec.child(check_button(
                ("find-opt", i),
                o.label().to_string(),
                f.is_on(o),
                move |b| b.toggle_find_opt(o),
                cx,
            ));
        }
        let mut close = panel::row().child(op_button(
            "find-close",
            "閉じる",
            true,
            false,
            Book::close_find,
            cx,
        ));
        if !f.replace && !b.reader {
            close = close.child(op_button(
                "find-show-replace",
                "置換も出す",
                true,
                false,
                |b| b.find.replace = true,
                cx,
            ));
        }
        sec.child(close).child(panel::hint(
            "Enter で次へ・Shift+Enter で前へ・Esc で閉じる",
        ))
    }

    fn filter_section(
        &self,
        b: &Book,
        p: &sort_filter::FilterPanel,
        ins: Option<&Inspect>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        use format_panel::Field;
        use sort_filter::{FILTER_LIST_SHOWN, FilterMode, NumOp, TextOp};
        let kind = |b: &mut Book, m: FilterMode| b.with_filter(|p| p.set_kind(m));
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading("フィルター"))
            .child(panel::hint(format!(
                "{} 列の条件",
                sort_filter::col_label(p.col)
            )))
            .child(
                panel::row()
                    .child(op_button(
                        "f-values",
                        "値の選択",
                        true,
                        p.mode == FilterMode::Values,
                        move |b| kind(b, FilterMode::Values),
                        cx,
                    ))
                    .child(op_button(
                        "f-number",
                        "数値の条件",
                        true,
                        matches!(p.mode, FilterMode::Number(_)),
                        move |b| kind(b, FilterMode::Number(NumOp::Eq)),
                        cx,
                    ))
                    .child(op_button(
                        "f-text",
                        "文字の条件",
                        true,
                        matches!(p.mode, FilterMode::Text(_)),
                        move |b| kind(b, FilterMode::Text(TextOp::Contains)),
                        cx,
                    )),
            );
        match p.mode {
            FilterMode::Values => {
                sec = sec.child(
                    panel::row()
                        .child(op_button(
                            "f-all",
                            "すべて選ぶ",
                            true,
                            false,
                            |b| b.with_filter(|p| p.set_all(true)),
                            cx,
                        ))
                        .child(op_button(
                            "f-none",
                            "すべて外す",
                            true,
                            false,
                            |b| b.with_filter(|p| p.set_all(false)),
                            cx,
                        )),
                );
                let mut list = div()
                    .id("f-list")
                    .flex()
                    .flex_col()
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .border_1()
                    .border_color(theme::BORDER)
                    .rounded_sm();
                if p.values.is_empty() && !p.has_blanks {
                    list = list.child(panel::hint("値がありません"));
                }
                for (i, (v, on)) in p.values.iter().take(FILTER_LIST_SHOWN).enumerate() {
                    list = list.child(check_button(
                        ("f-val", i),
                        v.clone(),
                        *on,
                        move |b| b.with_filter(|p| p.toggle(i)),
                        cx,
                    ));
                }
                if p.has_blanks {
                    list = list.child(check_button(
                        "f-blanks",
                        "（空白）".into(),
                        p.blanks,
                        |b| b.with_filter(sort_filter::FilterPanel::toggle_blanks),
                        cx,
                    ));
                }
                sec = sec.child(list);
                sec = sec.children(p.more_hint().map(panel::hint));
            }
            FilterMode::Number(now) => {
                sec = sec
                    .child(
                        panel::row().children(NumOp::ALL.into_iter().enumerate().map(|(i, op)| {
                            op_button(
                                ("f-num-op", i),
                                op.label(),
                                true,
                                now == op,
                                move |b| b.with_filter(|p| p.mode = FilterMode::Number(op)),
                                cx,
                            )
                        })),
                    )
                    .child(self.field_box(Field::FilterNum1, b, ins, cx));
                if now == NumOp::Between {
                    sec = sec.child(panel::hint("から")).child(self.field_box(
                        Field::FilterNum2,
                        b,
                        ins,
                        cx,
                    ));
                }
            }
            FilterMode::Text(now) => {
                sec = sec
                    .child(
                        panel::row().children(TextOp::ALL.into_iter().enumerate().map(
                            |(i, op)| {
                                op_button(
                                    ("f-text-op", i),
                                    op.label(),
                                    true,
                                    now == op,
                                    move |b| b.with_filter(|p| p.mode = FilterMode::Text(op)),
                                    cx,
                                )
                            },
                        )),
                    )
                    .child(op_button(
                        "f-not",
                        "否定（〜でない）",
                        true,
                        p.not,
                        |b| b.with_filter(sort_filter::FilterPanel::toggle_not),
                        cx,
                    ))
                    .child(self.field_box(Field::FilterText, b, ins, cx));
            }
        }
        sec.child(
            panel::row()
                .child(op_button(
                    "f-apply",
                    "適用",
                    true,
                    false,
                    |b| {
                        b.apply_filter(false);
                    },
                    cx,
                ))
                .child(op_button(
                    "f-clear",
                    "条件を外す",
                    true,
                    false,
                    |b| {
                        b.apply_filter(true);
                    },
                    cx,
                ))
                .child(op_button(
                    "f-close",
                    "閉じる",
                    true,
                    false,
                    |b| b.filter = None,
                    cx,
                )),
        )
    }

    /// 表の上のグラフの層（見えている物だけ）。グラフが無ければ None。
    // mutants: untested — GPUI の canvas と div を組むだけ（ウィンドウなしでは描けない）。位置・控えの取り直しは chart_render でテスト済み
    fn chart_layer(&mut self, view: (f32, f32), cx: &mut Context<Self>) -> Option<gpui::Div> {
        let Phase::Ready(b) = &mut self.phase else {
            return None;
        };
        let generation = b.chart_views().generation;
        let b = &**b;
        if b.charts.views.is_empty() {
            return None;
        }
        if self.chart_prep.0 != generation {
            let ts = cx.text_system().clone();
            let fonts = &mut self.chart_fonts;
            let prep =
                b.charts
                    .views
                    .iter()
                    .map(|v| match &v.body {
                        chart_render::Body::List(list) => Some(Rc::new(
                            chart_paint::Prepared::new(list.clone(), fonts, &ts),
                        )),
                        chart_render::Body::Frame(_) => None,
                    })
                    .collect();
            self.chart_prep = (generation, prep);
        }
        let (src, fz) = (b.src(), b.panes());
        let mut lists = Vec::new();
        let mut frames = Vec::new();
        for (v, prep) in b.charts.views.iter().zip(&self.chart_prep.1) {
            let Some(at) = chart_render::place(&v.anchor, src, &b.state, fz, view) else {
                continue;
            };
            match (&v.body, prep) {
                (chart_render::Body::Frame(t), _) => frames.push(chart_frame(at, t.clone())),
                (_, Some(p)) => lists.push((p.clone(), at)),
                _ => {}
            }
        }
        Some(
            div()
                .absolute()
                .size_full()
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, cx| {
                            let o = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                            for (p, at) in &lists {
                                chart_paint::paint(p, *at, o, window, cx);
                            }
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                .children(frames),
        )
    }

    // mutants: untested — GPUI の要素の組み立てとクリックの配線（寸法・畳みは ui_layout.rs、空の判定・タブの表示中・数式の入力中のシートの切り替えは Book 、グラフの枠は Book::chart_outline でテスト済み）
    fn editor(&mut self, l: Layout, width: f32, pane: Pane, cx: &mut Context<Self>) -> gpui::Div {
        let chart_el = self.chart_layer(l.grid_size, cx);
        let panel_open = self.panel_open(width);
        let has_toggle = RightPanel::has_toggle(width);
        let Phase::Ready(b) = &self.phase else {
            return div();
        };
        let rect = b.sel.rect(b.state.sel);
        let formula = b.formula_text();
        let formula_note = b.formula_note();
        let formula_runs = b.edit_runs();
        let popup_el = b.popup().map(|p| popup(p, b.popup_at()));
        let list_el = list_menu(b, l.grid_size, &self.list_scroll, cx);
        let summary = ui_layout::summary_text(&rect, &ui_layout::summarize(b.src(), &rect));
        // グラフだけのシート（別のシートを参照する集計など）には「空です」を出さない。
        let blank = b.is_blank() && b.charts.views.is_empty();

        // 道具バー（書式の主なもの。名前つきの操作は format_panel::FormatCmd）。
        let ins = b.inspect();
        let ctx = ins.as_ref().map(|i| (i, &rect));
        let editable = ins.is_some();
        let has_filter = b.has_filter();
        let reader = b.reader;
        let tools = {
            use format_panel::{Flag, TOOLBAR_FILL, TOOLBAR_TEXT_COLOR};
            use ppew_sml::HAlign;
            use ui_layout::Tool;
            let sep = || div().w(px(1.)).h(px(16.)).bg(theme::BORDER);
            let mut tools = div()
                .flex()
                .items_center()
                .gap_1()
                .min_w_0()
                .overflow_hidden();
            for (i, t) in Tool::ALL.into_iter().enumerate() {
                if Tool::sep_before(i) {
                    tools = tools.child(sep());
                }
                let (id, l) = (("t", i), t.label());
                let fmt = |c: FormatCmd, cx: &mut Context<Self>| cmd_button(id, l, c, ctx, cx);
                let el = match t {
                    Tool::Bold => fmt(FormatCmd::Toggle(Flag::Bold), cx),
                    Tool::Italic => fmt(FormatCmd::Toggle(Flag::Italic), cx),
                    Tool::Underline => fmt(FormatCmd::Toggle(Flag::Underline), cx),
                    Tool::TextColor => fmt(FormatCmd::TextColor(Some(TOOLBAR_TEXT_COLOR)), cx),
                    Tool::Fill => fmt(FormatCmd::Fill(Some(TOOLBAR_FILL)), cx),
                    Tool::AlignLeft => fmt(FormatCmd::HAlign(HAlign::Left), cx),
                    Tool::AlignCenter => fmt(FormatCmd::HAlign(HAlign::Center), cx),
                    Tool::AlignRight => fmt(FormatCmd::HAlign(HAlign::Right), cx),
                    Tool::Wrap => fmt(FormatCmd::Toggle(Flag::Wrap), cx),
                    Tool::Merge => fmt(FormatCmd::MergeToggle, cx),
                    Tool::SortAsc => op_button(
                        id,
                        l,
                        editable,
                        false,
                        |b| {
                            b.sort_quick(false);
                        },
                        cx,
                    ),
                    Tool::SortDesc => op_button(
                        id,
                        l,
                        editable,
                        false,
                        |b| {
                            b.sort_quick(true);
                        },
                        cx,
                    ),
                    Tool::Filter => op_button(
                        id,
                        l,
                        editable,
                        has_filter,
                        |b| {
                            b.toggle_filter();
                        },
                        cx,
                    ),
                    Tool::Chart => op_button(
                        id,
                        l,
                        editable,
                        false,
                        |b| {
                            b.add_chart(chart_edit::NewKind::Bar);
                        },
                        cx,
                    ),
                    Tool::Pivot => pivot_button(editable, cx),
                    Tool::Pdf if b.exporting_pdf => disabled(panel::button(id, l)),
                    Tool::Pdf => panel::button(id, l)
                        .on_click(cx.listener(|v, _, window, cx| v.export_pdf(window, cx))),
                };
                tools = tools.child(el);
            }
            tools
        };
        let mut toolbar = div()
            .h(px(TOOLBAR_H))
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .gap_2()
            .px_2()
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER)
            .track_focus(&self.toolbar_focus)
            // 地を押しても表から焦点を奪わない（文字の入力は表の焦点で受ける）。
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when(pane == Pane::Toolbar, |d| {
                d.border_1().border_color(theme::FOCUS)
            })
            .child(tools)
            .child(div().flex_1())
            .children(self.save_label())
            .child(
                button("reader-on")
                    .hover(|s| s.bg(theme::HOVER))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .on_click(cx.listener(|v, _, window, cx| v.toggle_reader(window, cx)))
                    .child("閲覧"),
            );
        if has_toggle {
            toolbar = toolbar.child(
                button("panel-toggle")
                    .hover(|s| s.bg(theme::HOVER))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .on_click(cx.listener(|v, _, window, cx| {
                        // 右パネルに焦点があるまま閉じると焦点が消えるので、表へ戻す。
                        if v.panel_focus.contains_focused(window, cx) {
                            window.focus(&v.focus, cx);
                        }
                        v.panel.toggle();
                        cx.notify();
                    }))
                    .child(if panel_open {
                        "パネルを閉じる"
                    } else {
                        "パネル"
                    }),
            );
        }
        // コマンド検索は右端（SPEC 9章）。
        toolbar = toolbar.child(
            button("palette-open")
                .flex_none()
                .hover(|s| s.bg(theme::HOVER))
                .px_2()
                .py_1()
                .rounded_md()
                .text_sm()
                .text_color(theme::TEXT_MUTED)
                .on_click(cx.listener(|v, _, window, cx| v.toggle_palette(window, cx)))
                .child(ui_layout::PALETTE_LABEL),
        );

        // 数式バー（表示のみ）。
        let formula_bar = div()
            .h(px(FORMULA_H))
            .flex_none()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(theme::BORDER)
            .text_size(px(12.))
            .child(
                div()
                    .w(px(NAME_BOX_W))
                    .px_2()
                    .border_r_1()
                    .border_color(theme::BORDER)
                    .child(ui_layout::name_box(&rect)),
            )
            .child(div().px_2().text_color(theme::TEXT_MUTED).child("fx"))
            .child(
                div()
                    .id("formula-input")
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .border_1()
                    .border_color(if pane == Pane::Formula {
                        theme::FOCUS
                    } else {
                        gpui::transparent_black().into()
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|v, _, window, cx| {
                            window.focus(&v.focus, cx);
                            v.pane = Pane::Formula;
                            if let Phase::Ready(b) = &mut v.phase {
                                b.click_formula_bar();
                            }
                            cx.notify();
                        }),
                    )
                    .map(|d| match formula_runs {
                        Some(runs) => d.children(edit_line(runs, theme::CARET)),
                        None => d.child(formula.clone()),
                    }),
            )
            .children(formula_note.map(|n| {
                div()
                    .flex_none()
                    .px_2()
                    .text_color(theme::TEXT_MUTED)
                    .child(n)
            }))
            // 閲覧モードの印と、編集モードへ戻るボタン（道具バーは隠れている）。
            .when(reader, |d| {
                d.child(
                    div()
                        .flex_none()
                        .px_2()
                        .text_color(theme::SELECT_BORDER)
                        .child("閲覧モード（編集できません）"),
                )
                .child(
                    button("reader-off")
                        .flex_none()
                        .hover(|s| s.bg(theme::HOVER))
                        .px_2()
                        .rounded_md()
                        .on_click(cx.listener(|v, _, window, cx| v.toggle_reader(window, cx)))
                        .child(if cfg!(target_os = "macos") {
                            "編集に戻る ⇧⌘R"
                        } else {
                            "編集に戻る Ctrl+Shift+R"
                        }),
                )
            });

        let mut grid = div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::scroll))
            .relative()
            .flex_none()
            .w(px(l.grid_size.0))
            .h(px(l.grid_size.1))
            .when(pane == Pane::Grid, |d| {
                d.focus_visible(|s| s.border_1().border_color(theme::FOCUS))
            })
            .child(grid_cells(b, l.grid_size.0, l.grid_size.1))
            .children(chart_el)
            .children(chart_outline(b, l.grid_size))
            .children(popup_el)
            .children(list_el)
            .child({
                // 打った文字と IME をこのビューへ回す（表に焦点があるときだけ）。
                let (entity, focus) = (cx.entity(), self.focus.clone());
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                    },
                )
                .absolute()
                .size_full()
            });
        if blank {
            grid = grid.child(
                div()
                    .absolute()
                    .top(px(sheet_view::BLANK_NOTE_TOP))
                    .left(px(HDR_W))
                    .right_0()
                    .flex()
                    .justify_center()
                    .text_color(theme::TEXT_MUTED)
                    .child("このシートは空です"),
            );
        }
        // 外での変更（選ぶまで自動保存しない）と入力規則（注意）の問いは、表の上に縦に積む
        // （両方出ても重ならない。下の通知の帯とも重ならない）。
        let external = self
            .external_bar(cx)
            .map(|bar| bar.track_focus(&self.external_focus).occlude());
        let ask = b.ask.as_ref().map(|a| {
            let answer = |yes: bool| {
                cx.listener(move |v: &mut Self, _: &gpui::ClickEvent, _, cx| {
                    if let Phase::Ready(b) = &mut v.phase {
                        b.answer_ask(yes);
                    }
                    cx.notify();
                })
            };
            notice::bar()
                .occlude()
                .text_color(theme::TEXT)
                .child(notice::body(a.message.clone()))
                // キーボードは Y・Enter・N・Esc で答える（Tab で止めると Enter の意味が食い違う）。
                .child(
                    panel::button("ask-yes", "はい")
                        .tab_stop(false)
                        .on_click(answer(true)),
                )
                .child(
                    panel::button("ask-no", "いいえ")
                        .tab_stop(false)
                        .on_click(answer(false)),
                )
        });
        if external.is_some() || ask.is_some() {
            grid = grid.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .flex_col()
                    .children(external)
                    .children(ask),
            );
        }
        if let Some(n) = b.notice.clone() {
            grid = grid.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .bg(theme::PANEL)
                    .border_t_1()
                    .border_color(theme::BORDER)
                    .track_focus(&self.notice_focus)
                    .text_sm()
                    .text_color(if ui_layout::notice_is_error(&n) {
                        theme::ERROR
                    } else {
                        theme::TEXT
                    })
                    .child(notice::body(n))
                    .child(notice::close_button("notice-close", "閉じる").on_click(
                        // 帯ごとボタンが消えるので、焦点は表へ戻す。
                        cx.listener(|v, _, window, cx| {
                            if let Phase::Ready(b) = &mut v.phase {
                                b.notice = None;
                            }
                            window.focus(&v.focus, cx);
                            cx.notify();
                        }),
                    )),
            );
        }
        let mut middle = div().flex().flex_none().h(px(l.grid_size.1)).child(grid);
        if panel_open {
            middle = middle.child(self.format_panel(b, ins.as_ref(), pane == Pane::Panel, cx));
        }

        // シートタブ（名前の変更・ドラッグで並べ替え）・シートの追加と削除・合計。
        let mut tabs = div()
            .flex()
            .items_center()
            .gap_1()
            .px_1()
            .min_w_0()
            .overflow_hidden();
        let renaming = b.renaming_tab();
        let editable = b.can_edit_sheets();
        for (i, name, active, color) in b.tabs() {
            let tab = button(("sheet", i)).px_3().py_0p5().rounded_md().text_sm();
            // 長い名前（ファイルからは 255 バイトまで）は幅で切って「…」。全文は名前の欄に出す。
            let label = sheet_tabs::tab_label(name, sheet_tabs::TAB_NAME_MAX_W).into_owned();
            if let (Some(_), Some(open)) = (renaming.filter(|&r| r == i), b.field.as_ref()) {
                tabs = tabs.child(input_children(
                    tab.flex()
                        .items_center()
                        .whitespace_nowrap()
                        .bg(theme::BACKGROUND)
                        .border_color(theme::SELECT_BORDER)
                        .cursor_text(),
                    &open.input,
                    self.field_bounds.clone(),
                ));
                continue;
            }
            // タブの色: 表示中は選択の地に色の枠、他は色の地に読める文字色（sheet_tabs::tab_text_on）。
            let tab = match (active, color) {
                (true, c) => tab
                    .bg(theme::SELECT_FILL)
                    .text_color(theme::TEXT)
                    .when_some(c, |s, c| s.border_color(theme::rgb(c))),
                (false, Some(c)) => tab
                    .bg(theme::rgb(c))
                    .text_color(theme::rgb(sheet_tabs::tab_text_on(c))),
                (false, None) => tab
                    .text_color(theme::TEXT_MUTED)
                    .hover(|s| s.bg(theme::HOVER)),
            };
            let tab = tab
                .on_click(cx.listener(move |v, e: &gpui::ClickEvent, window, cx| {
                    v.click_tab(i, e.click_count(), window, cx)
                }))
                .whitespace_nowrap()
                .child(label.clone());
            let tab = if editable && renaming.is_none() {
                let dragged = DraggedTab(i, label);
                tab.on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                    .drag_over::<DraggedTab>(|s, _, _, _| s.bg(theme::HOVER))
                    .on_drop(cx.listener(move |v, d: &DraggedTab, _, cx| v.drop_tab(d.0, i, cx)))
            } else {
                tab
            };
            tabs = tabs.child(tab);
        }
        let sheet_button =
            |id: &'static str, label: &'static str, enabled: bool, op: fn(&mut Book) -> bool| {
                let el = panel::button(id, label);
                if enabled {
                    el.on_click(cx.listener(move |v, _, _, cx| v.sheet_op(op, cx)))
                } else {
                    disabled(el)
                }
            };
        // 追加・削除はタブが多くて隠れても押せるよう、タブの外に置く（閲覧モードは出さない）。
        let tabs = div()
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .child(tabs)
            .when(!reader, |d| {
                d.child(sheet_button("sheet-add", "＋", editable, Book::add_sheet).flex_none())
                    .child(
                        sheet_button(
                            "sheet-delete",
                            "シートを削除",
                            b.can_delete_sheet(),
                            Book::delete_sheet,
                        )
                        .flex_none(),
                    )
            });
        let bottom = div()
            .h(px(TABS_H))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .bg(theme::PANEL)
            .border_t_1()
            .border_color(theme::BORDER)
            .track_focus(&self.tabs_focus)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when(pane == Pane::Tabs, |d| {
                d.border_1().border_color(theme::FOCUS)
            })
            .child(tabs)
            .child(
                div()
                    .px_3()
                    .text_sm()
                    .text_color(theme::TEXT_MUTED)
                    .child(summary),
            );

        div()
            .size_full()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::pane_key))
            .when(!reader, |d| d.child(toolbar))
            .child(formula_bar)
            .child(middle)
            .child(bottom)
    }
}

/// 表の入力の経路（打った文字・IME）。中身の決まりは Book::type_text・mark_text と ppew-ui の LineInput。
// mutants: untested — GPUI の入力の経路の配線（Window・Context が要る）。編集の始め方と文字の扱いは Book・LineInput でテスト済み
impl EntityInputHandler for SheetsApp {
    // mutants: untested — LineInput::text_for_utf16 を渡すだけ
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let Phase::Ready(b) = &self.phase else {
            return None;
        };
        let (text, r) = b.active_input()?.text_for_utf16(range);
        *adjusted = Some(r);
        Some(text)
    }

    // mutants: untested — LineInput::cursor_utf16 を IME に伝えるだけ
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let Phase::Ready(b) = &self.phase else {
            return None;
        };
        let n = b.active_input().map_or(0, |i| i.cursor_utf16());
        Some(UTF16Selection {
            range: n..n,
            reversed: false,
        })
    }

    // mutants: untested — LineInput::marked_utf16 を渡すだけ
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let Phase::Ready(b) = &self.phase else {
            return None;
        };
        b.active_input()?.marked_utf16()
    }

    // mutants: untested — LineInput::unmark と cx.notify の配線
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        if let Some(i) = b.active_input_mut() {
            i.unmark();
            cx.notify();
        }
    }

    // mutants: untested — Book::type_text と cx.notify の配線
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Phase::Ready(b) = &mut self.phase {
            b.type_text(range, text);
            cx.notify();
        }
    }

    // mutants: untested — Book::mark_text と cx.notify の配線
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Phase::Ready(b) = &mut self.phase {
            b.mark_text(range, text);
            cx.notify();
        }
    }

    // mutants: untested — Window の大きさが要る。編集中のセルの枠は Book::edit_bounds でテスト済み
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // shortcut: 範囲によらず編集中のセル（右パネルの欄が開いていればその欄）の枠を返す（候補の窓の位置にだけ使われる）。
        let l = self.layout(window);
        let Phase::Ready(b) = &self.phase else {
            return None;
        };
        if b.field.is_some() || b.palette.is_some() {
            return self.field_bounds.get();
        }
        let (x, y, w, h) = b.edit_bounds(&l)?;
        Some(Bounds::new(point(px(x), px(y)), size(px(w), px(h))))
    }

    // mutants: untested — caret_byte_at（GPUI の文字の配置）の結果を LineInput::utf16_of_byte で寄せるだけ
    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if let Phase::Ready(b) = &self.phase
            && (b.palette.is_some() || b.field.is_some())
        {
            // shortcut: 検索の欄・右パネルの欄では点によらずカーソルの位置を返す。
            return b.active_input().map(|i| i.cursor_utf16());
        }
        let l = self.layout(window);
        let byte = self.caret_byte_at(&l, f32::from(point.x), window)?;
        let Phase::Ready(b) = &self.phase else {
            return None;
        };
        Some(b.edit.as_ref()?.input.utf16_of_byte(byte))
    }

    // mutants: untested — Book::accepts_text（reader_mode_text_input_only_for_palette_and_fields）を渡すだけ
    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        matches!(&self.phase, Phase::Ready(b) if b.accepts_text())
    }
}

impl Render for SheetsApp {
    // mutants: untested — GPUI の描画配線
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_edits(cx);
        let l = self.layout(window);
        let width = Self::viewport(window).0;
        let pane = self.current_pane(window, cx);
        let root = div()
            .size_full()
            .bg(theme::BACKGROUND)
            .text_color(theme::TEXT);
        match &self.phase {
            Phase::Start { error } => {
                let error = error.clone();
                let home = self.focus.is_focused(window);
                root.track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::start_key))
                    .child(self.start_screen(error.as_deref(), false, home, cx))
            }
            Phase::Encoding(p) => {
                let p = p.clone();
                let home = self.focus.is_focused(window);
                root.track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::start_key))
                    .child(Self::centered(self.encoding_picker(&p, home, cx)))
            }
            Phase::Loading => root.child(self.start_screen(None, true, false, cx)),
            Phase::Ready(_) => root
                .relative()
                .child(self.editor(l, width, pane, cx))
                .children(self.palette_view(width, cx)),
        }
    }
}

/// OS から開くよう頼まれたファイル（Finder のダブルクリック）。起動の前に来た分は溜めておく。
#[derive(Default)]
struct OpenQueue {
    cx: Option<gpui::AsyncApp>,
    pending: Vec<PathBuf>,
}

// mutants: untested — GPUI のウィンドウ配線（ウィンドウなしでは試せない）
fn open_window(arg: Option<std::ffi::OsString>, cx: &mut App) {
    let screen = cx
        .primary_display()
        .map(|d| d.visible_bounds().size)
        .map(|s| (f32::from(s.width), f32::from(s.height)));
    let (w, h) = initial_size(screen);
    let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("PPEW Sheets".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| SheetsApp::new(arg, window, cx)),
    );
    if let Err(error) = opened {
        eprintln!("ウィンドウを開けませんでした: {error:#}");
        if cx.windows().is_empty() {
            cx.quit();
        }
    }
}

gpui::actions!(ppew_sheets, [Quit, CloseWindow, NewBook]);

/// ⌘N・メニューの「新しい表」: 前に出ているウィンドウが起動画面ならそこで、ほかは新しいウィンドウで作る。
// mutants: untested — GPUI のウィンドウの配線
fn new_book_action(cx: &mut App) {
    let done = cx
        .active_window()
        .and_then(|w| w.downcast::<SheetsApp>())
        .map(|h| h.update(cx, |v, window, cx| v.new_command(window, cx)));
    if !matches!(done, Some(Ok(()))) {
        open_window(Some(NEW_ARG.into()), cx);
    }
}

/// メニューバー（終了・ウィンドウを閉じる）とそのキー。閉じる・終了は OS の閉じるボタンと同じ扱い。
// mutants: untested — GPUI のメニューとキーの配線（キーは ui_layout::app_keys でテスト済み）
fn set_app_menus(cx: &mut App) {
    // 終了・閉じるは、書いていない編集を書いてから（書けない本は聞いてから）。
    cx.on_action(|_: &Quit, cx: &mut App| save_view::quit_all(cx));
    // アプリ全体で受ける（表に焦点が無くてもメニューから届く）。
    cx.on_action(|_: &CloseWindow, cx: &mut App| save_view::close_active(cx));
    cx.on_action(|_: &NewBook, cx: &mut App| new_book_action(cx));
    let mac = cfg!(target_os = "macos");
    let (quit, close) = ui_layout::app_keys(mac);
    cx.bind_keys(
        quit.map(|k| gpui::KeyBinding::new(k, Quit, None))
            .into_iter()
            .chain([
                gpui::KeyBinding::new(close, CloseWindow, None),
                gpui::KeyBinding::new(ui_layout::new_key(mac), NewBook, None),
            ]),
    );
    cx.set_menus([
        gpui::Menu::new(ui_layout::MENU_APP)
            .items([gpui::MenuItem::action(ui_layout::MENU_QUIT, Quit)]),
        gpui::Menu::new(ui_layout::MENU_FILE).items([
            gpui::MenuItem::action(ui_layout::MENU_NEW, NewBook),
            gpui::MenuItem::action(ui_layout::MENU_CLOSE, CloseWindow),
        ]),
    ]);
}

// mutants: untested — GPUI のアプリの配線（ウィンドウなしでは試せない）。URL の読み方は ppew_ui::files::path_from_url、控えの片付けは prune_expired でテスト済み
fn main() {
    ppew_ui::crash::install_panic_hook();
    let queue = Rc::new(std::cell::RefCell::new(OpenQueue::default()));
    let app = gpui_platform::application();
    let q = queue.clone();
    app.on_open_urls(move |urls| {
        let paths: Vec<PathBuf> = urls
            .iter()
            .filter_map(|u| ppew_ui::files::path_from_url(u))
            .collect();
        let mut q = q.borrow_mut();
        match q.cx.clone() {
            // 呼び出し元がアプリを借りている最中かもしれないので、次の機会に開く。
            Some(cx) => cx
                .spawn(async move |cx| {
                    cx.update(|cx| {
                        paths
                            .into_iter()
                            .for_each(|p| open_window(Some(p.into_os_string()), cx))
                    })
                })
                .detach(),
            None => q.pending.extend(paths),
        }
    });
    // 30日より古い控えを消す（SPEC 6章）。起動を待たせないよう裏で。
    std::thread::spawn(|| {
        let Some(dir) = autosave::backup_dir() else {
            return;
        };
        if let Err(e) = autosave::prune_expired(&dir, std::time::SystemTime::now())
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("古い控えを消せませんでした: {e}");
        }
    });
    app.run(move |cx: &mut App| {
        set_app_menus(cx);
        let arg = std::env::args_os().nth(1);
        let pending = {
            let mut q = queue.borrow_mut();
            q.cx = Some(cx.to_async());
            std::mem::take(&mut q.pending)
        };
        if pending.is_empty() || arg.is_some() {
            open_window(arg, cx);
        }
        for p in pending {
            open_window(Some(p.into_os_string()), cx);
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

#[cfg(test)]
mod tests {
    use super::initial_size;

    #[test]
    fn size_is_capped_by_screen() {
        assert_eq!(initial_size(None), (1280., 800.));
        assert_eq!(initial_size(Some((1000., 900.))), (1000., 800.));
        assert_eq!(initial_size(Some((2560., 1440.))), (1280., 800.));
    }
}
