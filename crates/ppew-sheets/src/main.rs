//! PPEW Sheets の入口。引数なしなら起動画面、パスがあれば開く（`--demo` は試験用の5000行）。
//! 画面の組み立ては `screen/`（題名の帯・道具バー・数式バー・表・下の帯・右の欄）。
#![cfg_attr(test, allow(clippy::disallowed_methods))]
// 配布版を Windows でダブルクリックしたとき、黒いコンソール窓を出さない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autofill;
mod autosave;
mod book;
mod cell_paint;
mod chart_edit;
mod chart_paint;
mod chart_render;
mod clean_ui;
mod clipboard;
mod command_palette;
mod conditional_format;
mod cross_book;
mod csv_open;
mod drafts;
mod editor;
mod explain_ui;
mod external_ui;
mod find_replace;
mod format_panel;
mod formula_input;
mod freeze;
mod grid;
#[cfg(test)]
mod keep_tests;
mod pdf_export;
#[cfg(test)]
mod perf;
mod picture_ui;
mod pivot_ui;
mod precision_ui;
mod preflight_ui;
mod print_ui;
mod reader_mode;
mod recent;
mod render_format;
mod save_view;
mod screen;
mod sheet_tabs;
mod sheet_view;
mod sort_filter;
mod structure;
#[cfg(test)]
#[cfg(test)]
#[path = "../../ppew-ui/testkit/window.rs"]
mod testkit;
mod theme;
mod ui_layout;
mod validation;
mod versions_ui;
mod whatif_ui;
#[cfg(test)]
mod window_tests;

use ppew_ui::line_input::halves;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use ppew_ui::button::button;
use ppew_ui::quick::{self, Quick};
use ppew_ui::{notice, print, shell};
use std::ops::Range;

use format_panel::{FormatCmd, Inspect};
use gpui::{
    App, Bounds, ClipboardItem, Context, EntityInputHandler, ExternalPaths, FocusHandle,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions,
    Pixels, Rgba, ScrollEvent, UTF16Selection, Window, WindowBounds, WindowOptions, canvas, div,
    point, prelude::*, px, size,
};
use grid::{CellSource, DemoSource, HDR_H, HDR_W, ROW_H};
use sheet_view::{Book, Pane, PaneKey, TextOp};
use ui_layout::{Layout, OPEN_ERROR_TEXT, RIGHT_W, RightPanel};

/// 右の欄の部品。見出しの区切りとボタンは Writer・Slides の右の欄（`ppew_ui::side`・`button`）にそろえる。
mod panel {
    use gpui::{FontWeight, div, prelude::*, px};
    pub use ppew_ui::panel::{hint, row};

    use crate::theme;

    pub fn heading(text: &'static str) -> gpui::Div {
        div()
            .mt(px(6.))
            .pt(px(12.))
            .border_t_1()
            .border_color(theme::BORDER)
            .text_size(px(12.))
            .font_weight(FontWeight::BOLD)
            .text_color(theme::TEXT)
            .child(text)
    }

    pub fn button(
        id: impl Into<gpui::ElementId>,
        label: &'static str,
    ) -> gpui::Stateful<gpui::Div> {
        ppew_ui::button::normal(id, label, theme::SHEETS)
    }
}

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
    /// 起動画面に出す、保存していないまま残った新しい表の控え。
    drafts: Vec<(PathBuf, u128)>,
    /// 控えのフォルダ（テストでは None か一時フォルダ）。
    drafts_dir: Option<PathBuf>,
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
    /// 表の下の端に重ねた帯の高さ（描いた時に測る）。選んだセルが帯に隠れないように送る。
    covered: Rc<Cell<f32>>,
    /// 表と数式バーのどちらに焦点があるか（道具バー・シートタブは焦点の持ち主で見る）。
    pane: Pane,
    /// 右パネルの開いている入力欄を描いた場所（IME の候補の窓の位置）。
    field_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// 編集中のセルの欄・数式の欄の描いた配置（点から文字の位置を引く）。
    cell_editor: editor::Slot,
    bar_editor: editor::Slot,
    /// 文字をドラッグで選んでいる欄。
    text_drag: Option<editor::Slot>,
    /// グラフの文字のフォント（GPUI に登録済み）と、表示中のシートのグラフの準備（控えの番号つき）。
    chart_fonts: chart_paint::FontRegistry,
    chart_prep: (u64, Vec<Option<Rc<chart_paint::Prepared>>>),
    /// 予約した自動保存（捨てると取り消し）と、開いているファイルの見張り。
    autosave_task: Option<gpui::Task<()>>,
    /// 予約した控えの書き込み（`drafts`）。
    draft_task: Option<gpui::Task<()>>,
    watch_task: Option<gpui::Task<()>>,
    /// 閉じる途中（保存を待つ・問いを出している）。重ねて閉じる頼みは待たせる。
    closing: Option<(save_view::Intent, gpui::AnyWindowHandle)>,
    /// 表の拡大率（ファイルには書かない）。
    zoom: f32,
    /// 閉じる前の問いの主なボタンの焦点（Return で押せる）。
    primary_focus: FocusHandle,
    /// 閉じる前の問いを出している（中身は閉じられない理由）。
    close_ask: Option<String>,
    /// 入力規則のプルダウンの送り（↑↓ で選んだ行を見せる）。
    list_scroll: gpui::ScrollHandle,
    /// 右の欄の送り（▼で条件の欄を開いたら上へ戻す）。
    panel_scroll: gpui::ScrollHandle,
    /// シートタブの横の送りと、そこへ送ったときの表示中のシート。
    tab_scroll: gpui::ScrollHandle,
    tab_shown: Cell<usize>,
    /// 開いているメニューと、その焦点。
    menu: Option<screen::Menu>,
    over: FocusHandle,
    /// 題名の帯をつかんでいる（動かしたら窓を動かす）。
    moving: bool,
    /// 控えのフォルダ（テストでは None か一時フォルダ。使う人の控えに触らない）。
    backups: Option<PathBuf>,
    /// 開いている「前の版をのぞく」。
    versions: Option<versions_ui::Versions>,
    /// 右の欄に「印刷の設定」を出している。
    print_open: bool,
    /// 焦点が消えたら表へ戻す見張り（持っている間だけ効く）。
    focus_lost: Option<gpui::Subscription>,
}

impl SheetsApp {
    fn new(arg: Option<std::ffi::OsString>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_index(0).tab_stop(true);
        let mut v = Self {
            phase: Phase::Start { error: None },
            recent: recent::load(),
            drafts: drafts::list(drafts::dir().as_deref()),
            drafts_dir: drafts::dir(),
            panel: RightPanel::new(recent::panel_open()),
            focus,
            toolbar_focus: cx.focus_handle(),
            tabs_focus: cx.focus_handle(),
            panel_focus: cx.focus_handle(),
            external_focus: cx.focus_handle(),
            notice_focus: cx.focus_handle(),
            covered: Rc::default(),
            pane: Pane::Grid,
            field_bounds: Rc::default(),
            cell_editor: Default::default(),
            bar_editor: Default::default(),
            text_drag: None,
            chart_fonts: Default::default(),
            chart_prep: Default::default(),
            autosave_task: None,
            draft_task: None,
            watch_task: None,
            closing: None,
            close_ask: None,
            zoom: 1.0,
            primary_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            list_scroll: gpui::ScrollHandle::new(),
            panel_scroll: gpui::ScrollHandle::new(),
            tab_scroll: gpui::ScrollHandle::new(),
            tab_shown: Cell::new(usize::MAX),
            menu: None,
            over: cx.focus_handle(),
            moving: false,
            backups: autosave::backup_dir(),
            versions: None,
            print_open: false,
            focus_lost: None,
        };
        // 焦点のあったボタンが欄ごと消える（右の欄の「閉じる」を Enter）と、キーが効かなくなる。
        // 描いている途中の知らせは描き直しにならない（文字の入力が届かない）ので、後で戻す。
        v.focus_lost = Some(cx.on_focus_lost(window, |_, window, cx| {
            cx.defer_in(window, |v, window, cx| {
                v.pane = Pane::Grid;
                window.focus(&v.focus, cx);
                cx.notify();
            });
        }));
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
        let mut l = reader_mode::frame(w, h, self.reader(), normal);
        l.zoom = self.zoom;
        l.covered = self.covered.get();
        l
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
        self.versions = None;
        self.autosave_task = None;
        self.draft_task = None;
        self.watch_task = None;
        cx.notify();
        // 控えは、ほかの窓が持っていたら開かない（二重に書かない）。
        let draft = if path.parent().is_some() && path.parent() == self.drafts_dir.as_deref() {
            match drafts::Draft::claim(path.clone()) {
                Ok(d) => Some(d),
                Err(e) => {
                    self.phase = Phase::Start {
                        error: Some(e.to_string()),
                    };
                    window.focus(&self.focus, cx);
                    return;
                }
            }
        } else {
            None
        };
        let is_draft = draft.is_some();
        // 読み込みはここで始める。下の spawn_in の中で始めると、最初の描画が終わるまで待たされる。
        let loading = cx.background_executor().spawn(async move {
            // 読む前の形を覚える（読む間に変わっても、外での変更として拾う）。
            let stamp = autosave::Stamp::read(&path);
            let res = sheet_view::load_with(&path, &opts);
            // 控えは名前の無い表なので、最近使った一覧には足さない。
            if res.is_ok() && !is_draft {
                recent::record(&path);
            }
            let can_write = autosave::writable(&path);
            (res, path, stamp, can_write)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (res, path, stamp, can_write) = loading.await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.phase = match res {
                    Ok((sheets, warnings, fonts_note, prints, doc)) => {
                        let sheets = sheets
                            .into_iter()
                            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
                            .collect();
                        let refused = csv_open::overwrite_refusal(&doc);
                        let xls = csv_open::is_xls(&doc);
                        window.set_window_title(&if is_draft {
                            autosave::UNTITLED.into()
                        } else {
                            csv_open::title(&path)
                        });
                        match Book::from_parts(sheets, &warnings, fonts_note, prints, Some(doc)) {
                            Some(mut book) => {
                                match draft {
                                    Some(draft) => book.restored(draft),
                                    None => {
                                        book.file = Some(autosave::OpenFile::new(
                                            path.clone(),
                                            refused,
                                            can_write,
                                            stamp,
                                        ));
                                    }
                                }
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
                            v.drafts = drafts::list(v.drafts_dir.as_deref());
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
        self.drafts = drafts::list(self.drafts_dir.as_deref());
        self.phase = Phase::Start { error: None };
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// 印刷（⌘P）: 一時フォルダに書き出して閲覧ソフトで開く。
    // mutants: untested — 一時の場所を作って write_pdf に渡すだけ
    fn print(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        let made = print::temp_pdf(&b.current().0);
        match made {
            Ok(path) => self.write_pdf(path, true, cx),
            Err(e) => {
                b.notice = Some(notice::text(&e, true));
                cx.notify();
            }
        }
    }

    /// いまのシートを裏で `path` に書き出す。`open` なら続けて閲覧ソフトで開く。
    // mutants: untested — 裏の仕事の受け渡し。書き出しは pdf_export、開き方は ppew_ui::print でテスト済み
    fn write_pdf(&mut self, path: PathBuf, open: bool, cx: &mut Context<Self>) {
        let job = {
            let Phase::Ready(b) = &mut self.phase else {
                return;
            };
            let job = if b.exporting_pdf {
                Err(pdf_export::MSG_PDF_BUSY.to_string())
            } else {
                b.sync_prints();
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
        };
        let Some(job) = job else {
            return;
        };
        let backups = self.backups.clone();
        cx.spawn(async move |this, cx| {
            let target = path.clone();
            let r = cx
                .background_executor()
                .spawn(async move {
                    autosave::keep_before_overwrite(backups.as_deref(), &target, "sheets", "pdf")?;
                    job.run().and_then(|bytes| {
                        pdf_export::write_atomic(&target, autosave::Existing::BackedUp, &bytes)
                    })?;
                    if open {
                        print::open(&target)?;
                    }
                    Ok::<(), String>(())
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Phase::Ready(b) = &mut v.phase else {
                    return;
                };
                b.exporting_pdf = false;
                b.notice = Some(match r {
                    Ok(()) if open => print::MSG_OPENED.into(),
                    Ok(()) => pdf_export::done_text(&path),
                    Err(e) => notice::text(&e, true),
                });
                cx.notify();
            });
        })
        .detach();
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
        let file = b.file.as_ref().map(|f| f.path.as_path());
        let name = pdf_export::suggested_name(file, &b.current().0, b.sheets.len() > 1);
        let dir = file
            .and_then(|p| p.parent())
            .map_or_else(home_dir, PathBuf::from);
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let typed = match rx.await {
                Ok(Ok(Some(p))) => p,
                Ok(Err(e)) => {
                    let _ = this.update(cx, |v, cx| v.dialog_failed(&format!("{e:#}"), cx));
                    return;
                }
                _ => return, // 取り消した
            };
            let path = ppew_ui::files::pdf_path(&typed);
            let _ = this.update(cx, |v, cx| {
                if !ppew_ui::files::renamed_onto_existing(&typed, &path) {
                    v.write_pdf(path, false, cx);
                } else if let Phase::Ready(b) = &mut v.phase {
                    let msg = ppew_ui::files::msg_renamed_exists(&path);
                    b.notice = Some(notice::text(&msg, true));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 保存先・ファイルの選択画面が出せなかった。黙っていると保存できたように見えるので帯に出す。
    fn dialog_failed(&mut self, e: &str, cx: &mut Context<Self>) {
        let msg = format!("ファイルの選択画面を出せませんでした: {e}");
        eprintln!("{msg}");
        match &mut self.phase {
            Phase::Ready(b) => b.notice = Some(notice::text(&msg, true)),
            Phase::Start { error } => *error = Some(msg),
            _ => {}
        }
        cx.notify();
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

    /// 落としたファイルを開く。起動画面ならこのウィンドウで、ほかは新しいウィンドウで（今の表は置き換えない）。
    // mutants: untested — GPUI のドロップとウィンドウの配線
    fn drop_files(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let (pictures, files): (Vec<PathBuf>, Vec<PathBuf>) = paths
            .iter()
            .cloned()
            .partition(|p| picture_ui::is_picture_path(p));
        self.drop_pictures(&pictures, window, cx);
        for path in files {
            if matches!(self.phase, Phase::Start { .. }) {
                self.open(path, window, cx);
            } else {
                cx.defer(|cx| open_window(Some(path.into_os_string()), cx));
            }
        }
    }

    /// 落とした写真を、落とした所のセルに入れる。
    // mutants: untested — GPUI のドロップの配線。入れ方は picture_ui でテスト済み
    fn drop_pictures(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let l = self.layout(window);
        let at = window.mouse_position();
        if let Phase::Ready(b) = &mut self.phase {
            let (x, y) = sheet_view::to_grid(&l, f32::from(at.x), f32::from(at.y));
            let fz = b.panes();
            let src = &*b.sheets[b.active].1;
            if let Some(hit) = b.state.hit_test(x, y, src, fz)
                && b.commit_edit()
            {
                let src = &*b.sheets[b.active].1;
                b.state.select(hit.0, hit.1, src, l.view(), fz);
                b.sel.collapse();
            }
        } else {
            return;
        }
        self.insert_pictures(paths, cx);
    }

    // mutants: untested — cx.notify の配線。読み方・入れ方は picture_ui でテスト済み
    fn insert_pictures(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let files = paths.iter().map(|p| picture_ui::read_picture(p)).collect();
        if let Phase::Ready(b) = &mut self.phase {
            b.add_pictures(files);
            cx.notify();
        }
    }

    // mutants: untested — ファイルの選択画面（prompt_for_paths）の結果を insert_pictures に渡すだけ
    fn prompt_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let got = rx.await;
            let _ = this.update(cx, |v, cx| match got {
                Ok(Ok(Some(paths))) => v.insert_pictures(&paths, cx),
                Ok(Err(e)) => v.dialog_failed(&format!("{e:#}"), cx),
                _ => {}
            });
        })
        .detach();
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
                    let _ = this.update(cx, |v, cx| v.dialog_failed(&format!("{e:#}"), cx));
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
        let vp = self.layout(window).view();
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
        if let Some(c) = command_palette::zoom_key(key, secondary) {
            self.run_command(c, window, cx);
            cx.stop_propagation();
            return;
        }
        // ⌘K で開閉。開いている間のキーは検索の欄へ（文字と変換中は入力の経路へ）。
        if key == "p" && secondary && !m.shift {
            self.run_command(command_palette::Command::Print, window, cx);
            cx.stop_propagation();
            return;
        }
        if command_palette::is_palette_key(key, secondary, m.shift) {
            self.toggle_palette(window, cx);
            cx.stop_propagation();
            return;
        }
        if command_palette::is_sum_key(key, secondary, m.alt, m.shift, cfg!(target_os = "macos")) {
            self.run_command(command_palette::Command::AutoSum, window, cx);
            cx.stop_propagation();
            return;
        }
        // ⌘S は何より先（コマンド検索・入力欄が開いていても保存する。編集中のセルは確定しない）。
        if autosave::is_save_key(key, secondary, m.shift) {
            self.save_key(window, cx);
            cx.stop_propagation();
            return;
        }
        if key == "o" && secondary && !m.shift {
            self.run_command(command_palette::Command::Open, window, cx);
            cx.stop_propagation();
            return;
        }
        if key == "s" && secondary && m.shift {
            self.run_command(command_palette::Command::SaveAs, window, cx);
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
        // 1行の欄・セルの編集中の ⌘V は文字を入れる（表のセルには貼らない）。
        if key == "v"
            && secondary
            && !m.shift
            && b.active_input().is_some_and(|i| !i.is_composing())
        {
            if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text())
                && !b.edit_paste(&text)
            {
                b.type_text(None, &text);
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if b.palette.is_some() {
            let Some(k) = b.palette_key(key, m.shift) else {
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
        // セルの編集中の Alt+Enter は改行。
        if key == "enter"
            && m.alt
            && !composing
            && b.ask.is_none()
            && b.field.is_none()
            && b.edit_newline()
        {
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
        // 番地の欄の Enter は移る先が見えるようにスクロールする（表の大きさが要る）。
        if b.address_key(key, vp) {
            self.pane = Pane::Grid;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        // 右パネルの入力欄が開いている: キーはそこへ（文字は入力の経路へ。セルを消さない）。
        if b.field.is_some() {
            if b.field_key(e.keystroke.key.as_str(), m.shift) {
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
        if key == "escape" && b.edit.is_none() && self.print_open && b.print_panel_free() {
            self.print_open = false;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        // 「この数字はどこから」は Esc で閉じる（入力中の Esc は入力の取り消し）。
        if key == "escape" && b.edit.is_none() && b.whatif_visible() {
            b.whatif = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if key == "escape" && b.edit.is_none() && b.exact_open && b.exact_info().is_some() {
            b.exact_open = false;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if key == "escape" && b.edit.is_none() && b.explain_visible() {
            b.explain = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let editing = b.edit.as_ref();
        let Some(k) = sheet_view::cell_key(
            e.keystroke.key.as_str(),
            m.shift,
            // シートの送りは Mac でも Ctrl+PageUp・PageDown を受ける
            secondary || (m.control && e.keystroke.key.starts_with("page")),
            editing.map(|ed| ed.mode),
            composing,
        ) else {
            return; // 文字は入力の経路（EntityInputHandler）へ
        };
        match k {
            sheet_view::CellKey::Copy { cut } if b.picture_selected() => copy_picture(b, cut, cx),
            sheet_view::CellKey::Paste if paste_picture(b, cx) => {}
            sheet_view::CellKey::Text(op @ (TextOp::Copy | TextOp::Cut)) => {
                if let Some(t) = b.edit_copy(op == TextOp::Cut) {
                    cx.write_to_clipboard(ClipboardItem::new_string(t));
                }
            }
            _ => {
                if let Some(t) =
                    b.clip_key(k, vp, || cx.read_from_clipboard().and_then(|i| i.text()))
                {
                    write_cells(b, t, cx);
                }
            }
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
        if let Some(c) = command_palette::zoom_key(&e.keystroke.key, m.secondary(cx)) {
            self.run_command(c, window, cx);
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

    /// 欄の上を押した: その位置にカーソルを置き、ドラッグで選べるようにする。
    // mutants: untested — GPUI の配置（editor::byte_at）と MouseDownEvent の配線。当て方は Book::edit_press でテスト済み
    fn press_editor(&mut self, slot: editor::Slot, e: &MouseDownEvent, cx: &mut Context<Self>) {
        if let Phase::Ready(b) = &mut self.phase
            && let Some(byte) = editor::byte_at(&slot, e.position)
        {
            b.edit_press(byte, e.modifiers.shift, e.click_count);
            self.text_drag = Some(slot);
        }
        cx.notify();
    }

    // mutants: untested — MouseMoveEvent の配線。当て方は Book::edit_drag でテスト済み
    fn drag_editor(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(slot) = &self.text_drag else {
            return;
        };
        if e.pressed_button != Some(MouseButton::Left) {
            self.text_drag = None;
        } else if let (Phase::Ready(b), Some(byte)) =
            (&mut self.phase, editor::byte_at(slot, e.position))
        {
            b.edit_drag(byte);
            cx.notify();
        }
    }

    // mutants: untested — MouseDownEvent・焦点・cx.notify の配線。座標の換算は sheet_view::to_grid、当たり判定と選択は grid.rs、見出しの境目は Book::begin_resize、見出しは hit_head と Book::click_head、オートフィルのつまみは Book::begin_fill、フィルターの▼は Book::hit_filter_button・open_filter、編集中の押下・ダブルクリックは Book::click_cell、数式の参照の選択は Book::pick_click、グラフの当たり判定は Book::chart_mouse_down でテスト済み
    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.pane = Pane::Grid;
        let l = self.layout(window);
        let width = Self::viewport(window).0;
        self.text_drag = None;
        let in_editor = editor::hit(&self.cell_editor, e.position);
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        if b.field.is_some() {
            b.leave_field();
            cx.notify();
        }
        // 編集中の欄はセルより大きく伸びるので、セルの当たり判定より先。
        if in_editor && b.edit.is_some() {
            self.press_editor(self.cell_editor.clone(), e, cx);
            return;
        }
        let (x, y) = sheet_view::to_grid(&l, f32::from(e.position.x), f32::from(e.position.y));
        // 候補の一覧の上は一覧の項目が扱う。それ以外を押したら一覧は閉じる（▼なら下で開閉）。
        if b.hit_list_menu(x, y, l.view()) {
            return;
        }
        let on_list_button = b.hit_list_button(x, y, l.view());
        if !on_list_button {
            b.list_menu = None;
        }
        // グラフはセルの上に重なるので、つまみ・セルより先（外なら選択を外して先へ）。
        if b.chart_mouse_down(x, y, l.view()) {
            cx.notify();
            return;
        }
        // 見出しの境目は見出しより先（境目のすぐ右を押して隣の列を選ばない）。
        if e.click_count == 2 && b.autofit_column(x, y) {
            cx.notify();
            return;
        }
        if b.begin_resize(x, y) {
            cx.notify();
            return;
        }
        // つまみは右下のセルに重なるので、セルより先。
        if e.click_count == 2 && b.fill_to_data(x, y, l.view()) {
            cx.notify();
            return;
        }
        if b.begin_fill(x, y, l.view()) {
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
                // 条件の欄は右の欄の上に出る。下へ送ったままだと見えない。
                self.panel_scroll.set_offset(point(px(0.), px(0.)));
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
                cx.notify();
                return;
            }
            if e.modifiers.shift {
                b.sel.whole = None;
                b.select_to(at, l.view());
            } else {
                b.sel.start_drag(at);
                let src = &*b.sheets[b.active].1;
                b.state.select(at.0, at.1, src, l.view(), fz);
            }
            cx.notify();
        } else if let Some(h) = b.state.hit_head(x, y, src, fz) {
            b.click_head(h, e.modifiers.shift);
            cx.notify();
        }
    }

    // mutants: untested — MouseMoveEvent・cx.notify の配線。ドラッグの継続は sheet_view::keep_dragging、見出しのドラッグは Book::drag_head、境目のドラッグは Book::drag_resize、参照を選ぶドラッグは Book::pick_drag、オートフィルは Book::drag_fill、グラフのドラッグは Book::chart_drag・chart_cancel_drag、座標は to_grid でテスト済み
    fn mouse_move(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.layout(window);
        if self.text_drag.is_some() {
            self.drag_editor(e, window, cx);
            return;
        }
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
        if let Some(at) = b.state.hit_test(x, y, src, fz) {
            b.select_to(at, l.view());
            cx.notify();
        }
    }

    // mutants: untested — MouseUpEvent のハンドラ（Context・Window が要る）。ドラッグを終えるだけ。境目のドラッグの当て方は Book::drag_resize・end_resize、オートフィルは Book::drag_fill・end_fill、グラフは Book::chart_end_drag でテスト済み
    fn mouse_up(&mut self, e: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.layout(window);
        self.text_drag = None;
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

    // mutants: untested — PinchEvent の配線。範囲は ui_layout::pinch_zoom のテスト
    fn pinch(&mut self, e: &gpui::PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(ui_layout::pinch_zoom(self.zoom, e.delta), cx);
    }

    // mutants: untested — ScrollEvent・cx.notify の配線。向きは sheet_view::wheel_scroll、範囲は grid.rs の scroll_by でテスト済み
    fn scroll(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let vp = self.layout(window).view();
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        let d = e.delta.pixel_delta(px(ROW_H));
        let zoom = self.zoom;
        let src = &*b.sheets[b.active].1;
        let (dx, dy) = sheet_view::wheel_scroll(f32::from(d.x), f32::from(d.y));
        b.state.scroll_by(dx / zoom, dy / zoom, src, vp);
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
            if !paste_picture(b, cx) {
                b.paste(cx.read_from_clipboard().and_then(|i| i.text()), kind);
            }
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
        self.pane = Pane::Grid;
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
        let vp = self.layout(window).view();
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

    /// 「シートを削除」（下の帯・右クリック・⌘K）。中身のあるシートは確かめてから消す。
    // mutants: untested — 確認の画面の配線。聞くかどうかと削除は structure_edit_sheet_delete_* でテスト済み
    pub(crate) fn delete_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        if !b.delete_sheet_asks() {
            b.delete_sheet();
            cx.notify();
            return;
        }
        let sheet = b.active;
        let name = b.current().0.clone();
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            &format!("シート「{name}」を削除しますか？"),
            Some("このシートの中身もいっしょに削除します（元に戻せます）。"),
            &[
                gpui::PromptButton::ok("削除"),
                gpui::PromptButton::cancel("キャンセル"),
            ],
            cx,
        );
        cx.spawn(async move |view, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = view.update(cx, |v, cx| {
                if let Phase::Ready(b) = &mut v.phase
                    && b.active == sheet
                    && b.current().0 == name
                {
                    b.delete_sheet();
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// ⌘K・道具バーの「機能を検索」: コマンド検索を開閉する。打つ文字が届くよう焦点は表（入力の経路）へ。
    // mutants: untested — window.focus と cx.notify の配線。開閉と欄の扱いは Book::toggle_palette（command_palette_*）でテスト済み
    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        if let Phase::Ready(b) = &mut self.phase {
            b.toggle_palette();
            if let Some(p) = &mut b.palette {
                self.recent = recent::load();
                p.recent.clone_from(&self.recent);
            }
            self.pane = Pane::Grid;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    // mutants: untested — window.focus と cx.notify の配線。切り替えと片付けは Book::toggle_reader（reader_mode_*）でテスト済み
    fn toggle_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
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

    /// 打った文字から作った候補のうち、書式でないもの。
    // mutants: untested — クリップボード・window の配線。候補は command_palette_quick_* でテスト済み
    fn run_quick(&mut self, q: Quick, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.layout(window).view();
        let recent = match q {
            Quick::Recent(i) => self.recent.get(i).cloned(),
            _ => None,
        };
        if let Some(path) = recent {
            if !self.refuse_open_unsaved(cx) {
                self.open(path, window, cx);
            }
            return;
        }
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        match q {
            Quick::Calc(v) => {
                let text = quick::number(v);
                b.notice = Some(format!("{} をコピーしました", quick::grouped(v)));
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            }
            Quick::Cell(s, r, c) => {
                self.pane = Pane::Grid;
                window.focus(&self.focus, cx);
                b.show_cell((s, r, c), view);
            }
            _ => {}
        }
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
        let view = self.layout(window).view();
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        // 試していた行き先から戻ってから実行する。
        b.palette_preview(view);
        let ctx = command_palette::Ctx::of(b);
        if let Err(why) = command_palette::available(cmd, &ctx) {
            b.notice = Some(why.into());
            cx.notify();
            return;
        }
        if cmd.shows_panel() {
            self.print_open = false;
            self.panel.reveal(width);
        }
        if let Some(f) = cmd.format_cmd() {
            self.run_format(&f, cx);
            return;
        }
        match cmd {
            C::Quick(q) => self.run_quick(q, window, cx),
            C::Zoom(bigger) => self.set_zoom(ui_layout::step_zoom(self.zoom, bigger), cx),
            C::ZoomReset => self.set_zoom(1.0, cx),
            C::FontStep(up) => {
                if let Some(format_panel::Mixed::Same(s)) = ctx.ins.map(|i| i.size)
                    && let Some(next) = format_panel::step_size(s, up)
                {
                    self.run_format(&FormatCmd::FontSize(next), cx);
                }
            }
            C::Decimals(up) => {
                if let Some(format_panel::Mixed::Same(c)) = ctx.ins.map(|i| i.num_fmt)
                    && let Some(code) = format_panel::step_decimals(&c, up)
                {
                    self.run_format(&FormatCmd::NumCode(code), cx);
                }
            }
            C::AutoSum => {
                self.pane = Pane::Grid;
                window.focus(&self.focus, cx);
                self.grid_op(Book::auto_sum, window, cx);
            }
            C::LineStyle(s) => self.book_op(|b| b.border_pick.style = s, cx),
            C::LineColor(c) => self.book_op(|b| b.border_pick.color = c, cx),
            C::Field(f) => self.open_field(f, window, cx),
            C::Struct(s) => self.run_structure(&s, cx),
            C::AddSheet => self.sheet_op(Book::add_sheet, cx),
            C::DuplicateSheet => self.sheet_op(Book::duplicate_sheet, cx),
            C::DeleteSheet => self.delete_sheet(window, cx),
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
            C::InsertPicture => self.prompt_picture(window, cx),
            C::Copy | C::Cut => {
                if b.picture_selected() {
                    copy_picture(b, cmd == C::Cut, cx);
                } else if let Some(t) = b.copy(cmd == C::Cut) {
                    write_cells(b, t, cx);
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
            C::AddChart(k) => self.book_op(
                |b| {
                    b.add_chart(k);
                },
                cx,
            ),
            C::CleanData => self.book_op(Book::open_clean, cx),
            C::Preflight => self.book_op(Book::open_preflight, cx),
            C::Explain => self.book_op(Book::open_explain, cx),
            C::Precision(p) => self.book_op(|b| b.set_precision(p), cx),
            C::ExactValue => self.book_op(Book::open_exact, cx),
            C::WhatIf => self.book_op(Book::open_whatif, cx),
            C::Versions => self.open_versions(window, cx),
            C::RefreshExternal => self.ask_refresh_external(window, cx),
            C::CopyLink => {
                b.notice = Some(match b.copy_link() {
                    Ok(copied) => {
                        cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(
                            copied.value.clone(),
                            copied.encode(),
                        ));
                        "コピーしました。Slides の「表の数字をつないで貼り付ける」で入れられます"
                            .into()
                    }
                    Err(why) => why.into(),
                });
                cx.notify();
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
            C::ChartKind(k) => self.book_op(
                |b| {
                    b.set_chart_kind(k);
                },
                cx,
            ),
            C::ChartLegend => self.book_op(
                |b| {
                    b.toggle_chart_legend();
                },
                cx,
            ),
            C::ChartGridlines => self.book_op(
                |b| {
                    b.toggle_chart_gridlines();
                },
                cx,
            ),
            C::PivotGrandTotals => self.book_op(
                |b| {
                    b.toggle_pivot_grand_totals();
                },
                cx,
            ),
            C::ChartDelete => self.book_op(
                |b| {
                    b.delete_chart();
                },
                cx,
            ),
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
            C::About => ppew_ui::about::open(&command_palette::ABOUT, cx),
            C::Mirror => ppew_ui::mirror::open(cx),
            C::NewBook => self.new_command(window, cx),
            C::SaveAs => self.save_as_command(window, cx),
            C::ExportPdf => self.export_pdf(window, cx),
            C::Print => self.print(cx),
            C::PrintSettings => self.open_print(cx),
            C::Open => self.prompt_open(window, cx),
            C::TogglePanel => self.toggle_panel(window, cx),
            C::ToggleReader => self.toggle_reader(window, cx),
            C::Reload => self.reload(window, cx),
            C::Overwrite => self.overwrite(cx),
            C::CloseNotice => self.book_op(|b| b.notice = None, cx),
            // 書式は上で実行した
            _ => {}
        }
    }

    // mutants: untested — cx.notify の配線。段は ui_layout::step_zoom（ui_layout_zoom_*）でテスト済み
    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom;
        cx.notify();
    }

    /// 右の欄を出す（グラフ・ピボットの道具から）。
    // mutants: untested — RightPanel::reveal と cx.notify の配線
    fn show_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel.reveal(Self::viewport(window).0);
        cx.notify();
    }

    /// 右の欄の開け閉め（次に開いたときも覚える）。
    // mutants: untested — 焦点と記録の配線。開閉の決まりは RightPanel（ui_layout_panel_*）でテスト済み
    fn toggle_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 右の欄に焦点があるまま閉じると焦点が消えるので、表へ戻す。
        if self.panel_focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        // 見えない欄がキーを受けないよう、打ちかけは当てて閉じる。
        if let Phase::Ready(b) = &mut self.phase {
            b.leave_field();
            // 欄を閉じるのに表だけ暗いままにしない。
            if self.panel.is_open() {
                b.explain = None;
                b.whatif = None;
                self.print_open = false;
            }
        }
        self.panel.toggle(Self::viewport(window).0);
        recent::set_panel_open(self.panel.is_open());
        cx.notify();
    }

    /// 画面の上に重ねるコマンド検索（外を押すと閉じる。下の表には押し下げを渡さない）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線。候補・使えない理由は command_palette、並べ方と描画は ppew_ui::command_palette でテスト済み
    fn palette_view(&self, cx: &mut Context<Self>) -> Option<gpui::Deferred> {
        let Phase::Ready(b) = &self.phase else {
            return None;
        };
        let open = b.palette.as_ref()?;
        let ctx = command_palette::Ctx::of(b);
        let empty = open.input.text().is_empty();
        let input = input_children(
            ppew_ui::a11y::named(
                div().id("palette-input"),
                gpui::Role::TextInput,
                "機能を検索",
            )
            .aria_value(open.input.text().to_string())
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
                    .child("機能を検索（例: 太字、B12、420-372.9、朱）"),
            )
        });
        let close = |v: &mut Self| {
            if let Phase::Ready(b) = &mut v.phase {
                b.palette = None;
            }
        };
        Some(ppew_ui::command_palette::window_view(
            &open.palette,
            &open.entries,
            theme::SHEETS,
            |_| None,
            |c| command_palette::available(c, &ctx).err(),
            input,
            move |v: &mut Self, c, window, cx| {
                close(v);
                v.run_command(c, window, cx);
                cx.notify();
            },
            move |v: &mut Self, _, cx| {
                close(v);
                cx.notify();
            },
            cx,
        ))
    }
}

/// 開いている入力欄の中身（カーソルの前・カーソル・後）。描いた場所は IME の候補の窓の位置に使う。
// mutants: untested — GPUI の要素を作るだけ（文字とカーソルの位置は LineInput でテスト済み）
fn input_children(
    el: gpui::Stateful<gpui::Div>,
    input: &ppew_ui::line_input::LineInput,
    cell: Rc<Cell<Option<Bounds<Pixels>>>>,
) -> gpui::Stateful<gpui::Div> {
    let (before, after) = halves(input, theme::SELECT_FILL);
    el.child(div().child(before))
        .child(caret(theme::CARET, 14.0))
        .child(div().child(after))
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
/// 選んだ写真をクリップボードへ（`cut` なら消す）。
// mutants: untested — クリップボードへの書き込み。中身は picture_ui でテスト済み
/// セルのコピー: 文字（タブ区切り）に、見た目ごと貼るための表を添える。
fn write_cells(b: &Book, text: String, cx: &mut App) {
    cx.write_to_clipboard(match b.copy_table() {
        Some(t) => ClipboardItem::new_string_with_metadata(text, t.encode()),
        None => ClipboardItem::new_string(text),
    });
}

fn copy_picture(b: &mut Book, cut: bool, cx: &mut App) {
    if let Some(data) = b.copy_picture(cut)
        && let Some(format) = ppew_ui::canvas::paint::image_format(&data)
    {
        let image = gpui::Image::from_bytes(format, data.to_vec());
        cx.write_to_clipboard(ClipboardItem::new_image(&image));
    }
}

/// クリップボードが画像だけ（文字が無い）なら写真として貼って true。
// mutants: untested — クリップボードの読み取り。貼り方は picture_ui でテスト済み
fn paste_picture(b: &mut Book, cx: &mut App) -> bool {
    if b.edit.is_some() || b.field.is_some() || b.reader {
        return false;
    }
    let Some(item) = cx.read_from_clipboard() else {
        return false;
    };
    if item.text().is_some_and(|t| !t.is_empty()) {
        return false;
    }
    let image = item.into_entries().find_map(|e| match e {
        gpui::ClipboardEntry::Image(i) => Some(i.bytes),
        _ => None,
    });
    image.is_some_and(|data| {
        b.paste_picture(data);
        true
    })
}

/// 未対応・壊れたグラフの枠と文言（白地・灰色の線。Slides の枠と同じ色）。表の外へ出る分は切る。
// mutants: untested — GPUI の div を組むだけ（位置は chart_render::place でテスト済み）
fn chart_frame(at: chart_render::Placed, zoom: f32, text: String) -> gpui::Div {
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
                // 縦並びにして文の幅を枠に合わせる（横並びだと1行の幅のまま左右が切れる）。
                .flex()
                .flex_col()
                .justify_center()
                .text_center()
                .text_size(px(16.0 * zoom))
                .text_color(theme::rgb(theme::CHART_FRAME_TEXT))
                .child(text),
        )
}

/// 選んだグラフの枠と四隅のつまみ（閲覧モードは枠だけ）。ドラッグ中は動かした先の枠。
// mutants: untested — GPUI の div を組むだけ（枠・つまみの位置は Book::chart_outline と chart_edit::handles でテスト済み）
fn chart_outline(b: &Book, l: Layout) -> Option<gpui::Div> {
    let z = l.zoom;
    let (r, grips) = b.chart_outline(l.view())?;
    let at = |r: chart_render::Rect| {
        div()
            .absolute()
            .left(px(r.x * z))
            .top(px(r.y * z))
            .w(px(r.w * z))
            .h(px(r.h * z))
    };
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                at(r)
                    .border_2()
                    .border_color(theme::rgb(theme::CELL_SELECT)),
            )
            .children(grips.into_iter().map(|g| {
                at(g)
                    .bg(theme::rgb(theme::FILL_HANDLE))
                    .border_1()
                    .border_color(theme::rgb(0xffffff))
            })),
    )
}

fn caret(color: gpui::Rgba, height: f32) -> gpui::Div {
    div().flex_none().w(px(1.)).h(px(height)).bg(color)
}

/// 入力中の窓（関数の候補・引数の説明・入力時のメッセージ）。`(x, y, above)` は `Book::popup_place`。
// mutants: untested — GPUI の要素を作るだけ（中身と位置は Book::popup・popup_place でテスト済み）
fn popup(p: sheet_view::Popup, (x, y, above): (f32, f32, bool), grid_h: f32) -> gpui::Div {
    let el = div()
        .absolute()
        .left(px(x))
        .map(|d| {
            if above {
                d.bottom(px(grid_h - y + 2.0))
            } else {
                d.top(px(y + 2.0))
            }
        })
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
        sheet_view::Popup::Message(title, text) => el
            .max_w(px(240.0))
            .px_2()
            .child(div().font_weight(gpui::FontWeight::BOLD).child(title))
            .child(text),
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
    l: Layout,
    scroll: &gpui::ScrollHandle,
    cx: &mut Context<SheetsApp>,
) -> Option<gpui::Stateful<gpui::Div>> {
    let m = b.list_menu.as_ref()?;
    let z = l.zoom;
    let p = b.list_menu_box(l.view())?.scaled(z);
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
            .text_size(px(14.0 * z))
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
                ppew_ui::button::button_as(("list-item", i), gpui::Role::ListBoxOption, t.clone())
                    .aria_selected(i == m.sel)
                    .tab_stop(false)
                    .h(px(validation::LIST_ROW_H * z))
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
        d.aria_toggled(true.into())
            .bg(theme::SELECT_FILL)
            .border_color(theme::SELECT_BORDER)
    });
    if enabled {
        el.on_click(cx.listener(move |v, _, _, cx| v.book_op(&op, cx)))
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
    ppew_ui::button::button_as(id, gpui::Role::CheckBox, label.clone())
        .aria_toggled(on.into())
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
    let mut el = button(id, label.clone())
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
    let el = ppew_ui::button::button_as(id, gpui::Role::RadioButton, label.clone())
        .aria_toggled(on.into())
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
    let name = command_palette::color_name(color);
    button(id, name)
        .aria_toggled(pressed.into())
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

/// 見えているセルだけを描く（5000 行以上でも軽い）。
// mutants: untested — Book::plan の計画を GPUI の要素と canvas に写すだけ（座標・範囲・罫線・はみ出し・順・編集中の文字・オートフィルのつまみと枠・未対応の関数の角の印は plan_grid と Book::plan、フィルターの▼は Book::filter_buttons でテスト済み）
fn grid_cells(
    b: &Book,
    l: Layout,
    slot: Option<editor::Slot>,
    cx: Option<&mut Context<SheetsApp>>,
) -> gpui::Div {
    let (view, z) = (l.view(), l.zoom);
    let (vw, vh) = l.grid_size;
    let mut plan = b.plan(view).scaled(z);
    // セルは canvas に塗る。編集中のセルだけは div（中身に合わせて右と下へ伸びる）で、ほかのセルの上に描く。
    let mut before = std::mem::take(&mut plan.cells);
    let editing = before.iter().position(|p| p.caret.is_some());
    let (edit, after) = match editing {
        Some(i) => {
            let after = before.split_off(i + 1);
            (before.pop(), after)
        }
        None => (None, Vec::new()),
    };
    let frozen = b.panes();
    let cells = move |cells: Vec<sheet_view::CellPlan>| {
        canvas(
            |_, _, _| {},
            move |area, (), window, cx| cell_paint::paint(&cells, area, z, frozen, window, cx),
        )
        .absolute()
        .size_full()
    };
    let edit = edit.zip(b.edit_view()).map(|(p, v)| {
        let st = &p.style;
        let max_w = (vw - p.left).max(p.w);
        let mut el = div()
            .absolute()
            .left(px(p.left))
            .top(px(p.top))
            .min_w(px(p.w))
            .min_h(px(p.h))
            .max_w(px(max_w))
            .flex()
            .flex_col()
            .justify_center()
            .px(px(4.0 * z))
            .bg(theme::rgb(p.bg))
            .text_color(theme::rgb(p.fg))
            .text_size(px(p.size))
            .line_height(px(p.size * 1.35))
            .border_1()
            .border_color(theme::rgb(theme::CELL_SELECT));
        if let Some(f) = &st.font {
            el = el.font_family(f.to_string());
        }
        if st.wrap {
            el = el.w(px(p.w));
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
        let el = el.children(p.edges.iter().map(edge)).children(
            p.bar
                .as_ref()
                .map(|bar| edge(bar).opacity(cell_paint::BAR_OPACITY)),
        );
        let fg = theme::rgb(p.fg);
        editor::fill_editor(el, &v, Some(fg), slot.clone().unwrap_or_default())
    });
    let head = |h: sheet_view::HeadPlan| {
        let bg = if h.hot {
            theme::SELECT_FILL
        } else {
            theme::PANEL
        };
        cell(h.left, h.top, h.w, h.h, bg)
            .text_size(px(12.0 * z))
            .border_color(theme::BORDER)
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
        .child(cells(before))
        .children((!after.is_empty()).then(|| cells(after)))
        .children(plan.unsupported.iter().map(edge))
        // 前の版をのぞく画面（`cx` なし）では押せないので出さない。
        .children(cx.into_iter().flat_map(|cx| {
            plan.exact_marks
                .iter()
                .map(|(at, p)| SheetsApp::mark_button(*at, p, z, cx))
                .collect::<Vec<_>>()
        }))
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
        .children(b.filter_buttons(view).into_iter().map(|f| {
            edge(&f.piece.scaled(z))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .text_size(px(9.0 * z))
                .text_color(theme::rgb(0xFFFFFF))
                .child(f.label())
        }))
        .children(b.list_button(view).map(|p| {
            edge(&p.scaled(z))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .text_size(px(9.0 * z))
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
                .border_color(theme::rgb(theme::CELL_BG))
                .cursor_crosshair()
        }))
        // 編集中の欄は伸びるので、セルと印の上。
        .children(edit)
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
        .child(cell(0.0, 0.0, HDR_W * z, HDR_H * z, theme::PANEL).border_color(theme::BORDER))
        .children(b.resize_guide(view).map(|p| edge(&p.scaled(z))))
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
        let body = div().size_full().flex().flex_col();
        if loading {
            return body.child(notice::message(notice::Kind::Info, "読み込み中…"));
        }
        let new = ppew_ui::button::primary("new", "新しい表", theme::SHEETS)
            .on_click(cx.listener(|v, _, window, cx| v.new_command(window, cx)));
        // 画面の入れ物に焦点がある間は Enter で開くので、「開く」に枠を出す。
        let open = ppew_ui::button::normal("open", "開く", theme::SHEETS)
            .when(home, |d| d.border_color(theme::FOCUS))
            .on_click(cx.listener(|v, _, window, cx| v.prompt_open(window, cx)));
        // 保存していないまま残った新しい表を先に出す。
        let now = ppew_ui::files::millis(std::time::SystemTime::now());
        let drafts = self.drafts.iter().enumerate().map(|(i, (path, at))| {
            let p = path.clone();
            let when = ppew_ui::versions::ago(now, *at);
            ppew_ui::start::recent_row(
                ("draft", i),
                "保存していない表".to_string(),
                when,
                theme::SHEETS,
            )
            .on_click(cx.listener(move |v, _, window, cx| v.open(p.clone(), window, cx)))
        });
        let mut rows: Vec<_> = drafts.collect();
        let recent = self
            .recent
            .iter()
            .enumerate()
            .map(|(i, path)| {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                // ホームの下は `~/` で出す。
                let place = path.parent().map_or_else(String::new, |d| {
                    d.strip_prefix(home_dir()).map_or_else(
                        |_| d.display().to_string(),
                        |d| format!("~/{}", d.display()),
                    )
                });
                let p = path.clone();
                ppew_ui::start::recent_row(("recent", i), name, place, theme::SHEETS)
                    .on_click(cx.listener(move |v, _, window, cx| v.open(p.clone(), window, cx)))
            })
            .collect::<Vec<_>>();
        rows.extend(recent);
        body.children(error.map(|e| notice::message(notice::Kind::Error, e.to_string())))
            .child(ppew_ui::start::start_screen(
                &ppew_ui::icon::SHEETS_MARK,
                "PPEW Sheets",
                new,
                open,
                rows,
            ))
    }

    /// CSV の読み込みの画面（文字コード・区切り・「読めない文字を置き換える」・開く・やめる）。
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
                ppew_ui::button::button_as(
                    ("csv-encoding", i),
                    gpui::Role::ListBoxOption,
                    enc.label(),
                )
                .aria_selected(on)
                .tab_stop(false)
                .px_2()
                .py_1()
                .rounded_md()
                .when(on, |s| s.bg(theme::SELECT_FILL))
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
        let delimiters = csv_open::DELIMITERS.map(|(d, id, label)| {
            let mark = if p.delimiter == d { "●" } else { "○" };
            ppew_ui::button::normal(id, format!("{mark} {label}"), theme::SHEETS).on_click(
                cx.listener(move |v, _, _, cx| {
                    if let Phase::Encoding(p) = &mut v.phase {
                        p.delimiter = d;
                        cx.notify();
                    }
                }),
            )
        });
        let (path, opts) = (p.path.clone(), p.options());
        let again = p.clone();
        let replace = ppew_ui::button::normal(
            "csv-replace",
            format!(
                "{} 読めない文字を置き換える（置き換えたら上書きせず、別名で保存します）",
                if p.replace { "☑" } else { "☐" }
            ),
            theme::SHEETS,
        )
        .on_click(cx.listener(|v, _, _, cx| {
            if let Phase::Encoding(p) = &mut v.phase {
                p.replace = !p.replace;
                cx.notify();
            }
        }));
        let open = ppew_ui::button::primary("csv-open", "この文字コードで開く", theme::SHEETS)
            .on_click(cx.listener(move |v, _, window, cx| {
                v.open_with(path.clone(), opts, Some(again.clone()), window, cx)
            }));
        let cancel = ppew_ui::button::normal("csv-cancel", "やめる", theme::SHEETS)
            .on_click(cx.listener(|v, _, window, cx| v.cancel_pick(window, cx)));
        div()
            .w(px(560.))
            .flex()
            .flex_col()
            .gap_3()
            .child(shell::text(name, 16., theme::TEXT).font_weight(gpui::FontWeight::BOLD))
            .child(div().text_size(px(12.)).child(p.message()))
            .child(list)
            .child(div().text_size(px(12.)).child("区切り文字"))
            .child(div().flex().gap_2().children(delimiters))
            .child(div().flex().child(replace))
            .child(div().flex().gap_2().child(open).child(cancel))
    }

    fn centered(col: gpui::Div) -> gpui::Div {
        div()
            .size_full()
            .flex()
            .justify_center()
            .pt(px(120.))
            .child(col)
    }

    /// 表の上のグラフの層（見えている物だけ）。グラフが無ければ None。
    // mutants: untested — GPUI の canvas と div を組むだけ（ウィンドウなしでは描けない）。位置・控えの取り直しは chart_render でテスト済み
    fn chart_layer(&mut self, l: Layout, cx: &mut Context<Self>) -> Option<gpui::Div> {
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
            let Some(at) = chart_render::place(&v.anchor, src, &b.state, fz, l.view()) else {
                continue;
            };
            let at = at.scaled(l.zoom);
            match (&v.body, prep) {
                (chart_render::Body::Frame(t), _) => {
                    frames.push(chart_frame(at, l.zoom, t.clone()))
                }
                (_, Some(p)) => lists.push((p.clone(), at, !v.picture)),
                _ => {}
            }
        }
        Some(
            div()
                .debug_selector(|| "chart-layer".into())
                // 左上を指定しないと、表の後ろ（画面の外）から始まる位置に置かれる。
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, cx| {
                            let o = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                            for (p, at, opaque) in &lists {
                                chart_paint::paint(p, *at, *opaque, o, window, cx);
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

    // mutants: untested — editor::byte_at（GPUI の文字の配置）の結果を LineInput::utf16_of_byte で寄せるだけ
    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if let Phase::Ready(b) = &self.phase
            && (b.palette.is_some() || b.field.is_some())
        {
            // shortcut: 検索の欄・右パネルの欄では点によらずカーソルの位置を返す。
            return b.active_input().map(|i| i.cursor_utf16());
        }
        let slot = if editor::hit(&self.bar_editor, point) {
            &self.bar_editor
        } else {
            &self.cell_editor
        };
        let byte =
            editor::byte_at(slot, point).or_else(|| editor::byte_at(&self.bar_editor, point))?;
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
        // 前のフレームの配置は使わない（描いた欄だけが入れ直す）。
        self.cell_editor.take();
        self.bar_editor.take();
        let l = self.layout(window);
        let width = Self::viewport(window).0;
        let pane = self.current_pane(window, cx);
        if let Phase::Ready(b) = &mut self.phase {
            b.palette_preview(l.view());
        }
        // 題名の帯は自分で描くので、どの画面にも出す。
        let framed = |v: &Self, body: gpui::Div, cx: &mut Context<Self>| {
            shell::root()
                .child(v.title_bar(cx))
                .child(div().flex_1().min_h_0().child(body))
        };
        let root = match &self.phase {
            Phase::Start { error } => {
                let error = error.clone();
                let home = self.focus.is_focused(window);
                let body = self.start_screen(error.as_deref(), false, home, cx);
                framed(self, body, cx)
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::start_key))
            }
            Phase::Encoding(p) => {
                let p = p.clone();
                let home = self.focus.is_focused(window);
                let body = Self::centered(self.encoding_picker(&p, home, cx));
                framed(self, body, cx)
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::start_key))
            }
            Phase::Loading => {
                let body = self.start_screen(None, true, false, cx);
                framed(self, body, cx)
            }
            Phase::Ready(_) if self.versions.is_some() => {
                let view = self
                    .versions
                    .as_ref()
                    .map(|v| self.versions_view(v, window, cx));
                shell::root().children(view).children(self.close_dialog(cx))
            }
            Phase::Ready(_) => self
                .editor(l, width, pane, cx)
                .children(self.palette_view(cx))
                .children(self.close_dialog(cx)),
        };
        root.on_drop(cx.listener(|v, dropped: &ExternalPaths, window, cx| {
            v.drop_files(dropped.paths(), window, cx)
        }))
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
            titlebar: Some(shell::titlebar_options("PPEW Sheets")),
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
    // 操作はウィンドウの更新中に届くので、同じウィンドウを借りる処理は後に回す（直に借りると失敗して何も起きない）。
    cx.on_action(|_: &Quit, cx: &mut App| cx.defer(save_view::quit_all));
    // アプリ全体で受ける（表に焦点が無くてもメニューから届く）。
    cx.on_action(|_: &CloseWindow, cx: &mut App| cx.defer(save_view::close_active));
    cx.on_action(|_: &NewBook, cx: &mut App| cx.defer(new_book_action));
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
    let new = gpui::MenuItem::action(ui_layout::MENU_NEW, NewBook);
    let close = gpui::MenuItem::action(ui_layout::MENU_CLOSE, CloseWindow);
    let [file, edit] = ppew_ui::app_menu::menus(cx, Some(new), close);
    let about = ppew_ui::about::menu_item(&command_palette::ABOUT, cx);
    cx.set_menus([
        gpui::Menu::new(ui_layout::MENU_APP)
            .items([about, gpui::MenuItem::action(ui_layout::MENU_QUIT, Quit)]),
        file,
        edit,
    ]);
}

// mutants: untested — GPUI のアプリの配線（ウィンドウなしでは試せない）。URL の読み方は ppew_ui::files::path_from_url、控えの片付けは prune_expired でテスト済み
fn main() {
    ppew_ui::crash::install_panic_hook(recent::app_dir());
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
        ppew_ui::mirror::start(
            autosave::backup_dir(),
            ppew_ui::theme::SHEETS,
            ppew_ui::mirror::opens,
            cx,
        );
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
