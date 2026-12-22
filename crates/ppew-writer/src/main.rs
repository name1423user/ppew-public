//! PPEW Writer の入口。起動画面・編集画面の骨組み・ページ表示・見出し一覧（配線だけ。決まりは各モジュール）。

// 配布版を Windows でダブルクリックしたとき、黒いコンソール窓を出さない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autosave;
mod caret_ui;
mod close_ui;
mod command_palette;
mod comments_ui;
mod edit_ui;
mod external_change;
mod find_replace;
mod footnotes_ui;
mod image_ui;
mod inspector;
mod load_guard;
mod margin_ui;
mod markdown_save;
mod notices;
mod open_files;
mod outline;
mod outline_drag;
mod page_view;
mod pdf_export;
mod reader_mode;
mod recent;
mod revisions_ui;
mod run_style_ui;
mod screen_text;
mod sections_ui;
mod styles_ui;
mod table_ui;
mod text_input;
mod toc_ui;
mod ui_layout;

use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, ExternalPaths,
    FocusHandle, KeyDownEvent, MouseButton, PathPromptOptions, Pixels, ScrollHandle,
    TitlebarOptions, UTF16Selection, Window, WindowBounds, WindowOptions, canvas, div, fill, point,
    prelude::*, px, rgb, rgba, size,
};
use ppew_core::layout::{FontSystem, TextRect};
use ppew_ui::canvas::paint::{FontRegistry, PreparedSlide, paint_layer};
use ppew_ui::{button, notice, panel, theme};

use autosave::Autosave;
use command_palette::{Command, Ctx, OpenPalette, PaletteKey};
use external_change::Choice;
use notices::Notices;
use reader_mode::ReaderMode;
use screen_text::FocusKey;

use outline::{Heading, headings};
use page_view::{PAGE_GAP, PX_PER_PT, PageView};
use styles_ui::ListKind;
use text_input::{ALIGN_ITEMS, EFFECT_ITEMS, Effect, Key, TextInput};

/// ダークテーマの背景と文字（ppew-sheets と同じ色）。
const BACKGROUND_HEX: u32 = 0x1e1f22;
const TEXT_HEX: u32 = 0xdfe1e5;
const DEFAULT_SIZE: (f32, f32) = (1280., 800.);
/// 本文の選択の色（白い紙の上で文字が読める濃さ）とキャレットの幅（px）。
const SELECTION_RGBA: u32 = 0x285bbd55;
const CARET_W: f32 = 1.5;

/// 開いている文書。ページの描画準備は1ページ目から、1フレームに1ページずつ（入力を止めない）。
struct Open {
    save: Autosave,
    notices: Notices,
    /// 通知バーの「閉じる」で隠した。
    notices_hidden: bool,
    /// 保存・書き出しの結果の一言。
    message: Option<String>,
    headings: Vec<Heading>,
    view: PageView,
    prepared: Vec<Option<Arc<PreparedSlide>>>,
    input: TextInput,
    /// `view` を作ったときの `input.rev`。
    shown_rev: u64,
    shown_view: ppew_wml::revisions::RevisionView,
}

impl Open {
    fn new(save: Autosave, notices: Notices, input: TextInput) -> Self {
        let doc = input.editor().document();
        let view = PageView::new(doc, ppew_wml::revisions::RevisionView::AllMarkup);
        Self {
            save,
            notices,
            notices_hidden: false,
            message: None,
            headings: headings(doc),
            prepared: vec![None; view.page_count()],
            view,
            shown_rev: input.rev,
            shown_view: ppew_wml::revisions::RevisionView::AllMarkup,
            input,
        }
    }

    /// 文書が変わっていたらページと見出しを組み直す。shortcut: 全ページをやり直す（WR-M3-2 の差分の組み直しの後で置き換える）。
    fn refresh(&mut self, rev_view: ppew_wml::revisions::RevisionView) {
        if self.shown_rev == self.input.rev && self.shown_view == rev_view {
            return;
        }
        let doc = self.input.editor().document();
        self.view = PageView::new(doc, rev_view);
        self.headings = headings(doc);
        self.prepared = vec![None; self.view.page_count()];
        self.shown_rev = self.input.rev;
        self.shown_view = rev_view;
    }
}

/// 文書を読んで最初のページ割りまで作る（裏のスレッドで呼ぶ）。失敗は利用者向けの文。
fn read_document(path: PathBuf) -> Result<Open, String> {
    let p = path.clone();
    load_guard::guarded(move || {
        let (doc, save) = Autosave::open(p)?;
        let notices = Notices::for_document(&doc, &mut FontSystem::new());
        let vertical = doc.sections.first().is_some_and(|s| s.vertical);
        Ok(Open::new(save, notices, TextInput::new(doc, vertical)))
    })
    .map_err(|e| {
        let mut head = [0u8; 8];
        let n = std::fs::File::open(&path)
            .and_then(|mut f| std::io::Read::read(&mut f, &mut head))
            .unwrap_or(0);
        screen_text::open_error_message(&path, &head[..n], &e)
    })
}

struct WriterApp {
    open: Option<Open>,
    /// 読み込み中。番号は後から頼んだ読み込みを勝たせるため。
    loading: bool,
    load_seq: u64,
    recent: Vec<PathBuf>,
    error: Option<String>,
    outline_open: bool,
    right_open: bool,
    /// 道具バーの「スタイル▼」の一覧を開いているか。
    style_menu: bool,
    registry: FontRegistry,
    scroll: ScrollHandle,
    focus: FocusHandle,
    /// 文書を開いたら、次の描画で本文に焦点を移す。
    need_focus: bool,
    /// 保存していない変更を捨てて開くかを聞いている先。
    pending_open: Option<PathBuf>,
    /// 描いたページの画面上の位置（クリックの位置決め）と、ドラッグで選択中か。
    page_bounds: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    dragging: bool,
    /// 次の描画でキャレットまでスクロールする。
    follow: bool,
    /// 閲覧モード（WR-M3-10）。
    reader: ReaderMode,
    /// コマンド検索（⌘K）。開いている間だけ。
    palette: Option<OpenPalette>,
    /// 文書内の検索・置換の欄（⌘F・⌘H）。
    find: Option<find_replace::FindBar>,
    /// ヘッダー・フッター・表のセルの文字を入れる欄。
    prompt: Option<sections_ui::Prompt>,
    /// 右パネルで選んでいる表のセル・画像のラン・セクション。
    table_sel: table_ui::TableSel,
    image_run: Option<usize>,
    section: usize,
    /// コマンド検索の「ページ設定」で右パネルに出す。
    page_open: bool,
    /// 余白の吹き出し（変更履歴・コメント・脚注）を出すか、変更履歴の表示の種類、解決済みコメントを出すか。
    margin_open: bool,
    rev_view: ppew_wml::revisions::RevisionView,
    show_resolved: bool,
    /// .md で保存すると消える書式の確認中（一覧と、別名で保存の行き先）。
    md_ask: Option<(Vec<String>, Option<PathBuf>)>,
    /// 「保存する」と答えた失う書式の一覧（同じ内容のあいだは聞かない）。
    md_confirmed: Vec<String>,
    /// 変更履歴の作成者名（この起動の間だけ。空なら既定）。
    author: String,
    /// 閉じる前の問いを出している間（二重に出さない）。
    closing: bool,
    /// 「保存せずに閉じる」を選んだ（終了の直前にも書かない）。
    discarded: bool,
}

/// 見出し一覧のドラッグで運ぶもの（一覧の番号と表示名）。
#[derive(Clone)]
struct DraggedHeading(usize, String);

impl Render for DraggedHeading {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_sm()
            .bg(theme::ACCENT)
            .text_xs()
            .text_color(theme::TEXT)
            .child(self.1.clone())
    }
}

impl WriterApp {
    fn new(cx: &mut Context<Self>, blank: bool, path: Option<PathBuf>) -> Self {
        let mut app = Self {
            open: blank.then(|| {
                Open::new(
                    Autosave::new_document(),
                    Notices::default(),
                    TextInput::new_blank(),
                )
            }),
            loading: false,
            load_seq: 0,
            pending_open: None,
            page_bounds: Rc::default(),
            dragging: false,
            follow: false,
            reader: ReaderMode::default(),
            palette: None,
            find: None,
            prompt: None,
            margin_open: true,
            rev_view: ppew_wml::revisions::RevisionView::AllMarkup,
            show_resolved: true,
            md_ask: None,
            md_confirmed: vec![],
            author: String::new(),
            closing: false,
            discarded: false,
            table_sel: table_ui::TableSel::default(),
            image_run: None,
            section: 0,
            page_open: false,
            need_focus: true,
            focus: cx.focus_handle(),
            recent: recent::load(),
            error: None,
            outline_open: false,
            right_open: false,
            style_menu: false,
            registry: FontRegistry::default(),
            scroll: ScrollHandle::new(),
        };
        if let Some(p) = path {
            app.load(p, cx);
        }
        // 外での変更の見張り（1秒ごと）と自動保存（手が止まって2秒後）。
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(autosave::POLL).await;
                if this.update(cx, |v, cx| v.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        app
    }

    /// 1秒ごと。外での変更を見て、自動保存の時なら書く。
    fn tick(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_mut() else {
            return;
        };
        let mut changed = o.save.poll();
        let md_ok = markdown_save::needs_confirm(
            o.save.path(),
            o.input.editor().document(),
            &self.md_confirmed,
        )
        .is_none();
        if screen_text::autosave_allowed(self.reader.on, md_ok)
            && o.save.due(o.input.rev, Instant::now())
        {
            o.message = o.save.save(o.input.editor(), o.input.rev).err();
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// 開く。保存していない変更があれば先に聞く（捨てるまで開かない）。
    fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let dirty = self
            .open
            .as_ref()
            .is_some_and(|o| external_change::ask_before_leaving(o.save.dirty(o.input.rev)));
        if dirty {
            self.pending_open = Some(path);
            cx.notify();
        } else {
            self.load(path, cx);
        }
    }

    /// 裏で読み、終わったら差し替える。
    // mutants: untested — 裏の読み込みと画面の差し替えの配線（読み込みは load_guard と autosave でテスト済み）
    fn load(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.pending_open = None;
        self.error = None;
        self.loading = true;
        self.load_seq += 1;
        let seq = self.load_seq;
        let rev = self.open.as_ref().map(|o| o.input.rev);
        cx.spawn(async move |this, cx| {
            let p = path.clone();
            let read = cx
                .background_executor()
                .spawn(async move { read_document(p) })
                .await;
            let _ = this.update(cx, |v, cx| v.loaded(seq, rev, path, read, cx));
        })
        .detach();
        cx.notify();
    }

    // mutants: untested — GPUI の状態の差し替え
    fn loaded(
        &mut self,
        seq: u64,
        rev_at_start: Option<u64>,
        path: PathBuf,
        read: Result<Open, String>,
        cx: &mut Context<Self>,
    ) {
        if seq != self.load_seq {
            return;
        }
        self.loading = false;
        match read {
            Ok(open) => {
                // 読んでいる間に打った分は捨てない。もう一度聞く。
                let edited = self.open.as_ref().is_some_and(|o| {
                    Some(o.input.rev) != rev_at_start && o.save.dirty(o.input.rev)
                });
                if edited {
                    self.pending_open = Some(path);
                } else {
                    recent::record(&path);
                    self.recent = recent::load();
                    // 前の文書の保存の確認は持ち越さない。
                    self.md_ask = None;
                    self.open = Some(open);
                    self.need_focus = true;
                }
            }
            Err(e) => self.error = Some(e),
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

    /// ⌘S。保存先が無ければ別名で保存に回す。
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_mut() else {
            return;
        };
        if o.save.path().is_none() {
            return self.save_as(window, cx);
        }
        if self.ask_md(None, cx) {
            return;
        }
        let Some(o) = self.open.as_mut() else {
            return;
        };
        o.message = o.save.save(o.input.editor(), o.input.rev).err();
        cx.notify();
    }

    // mutants: untested — 保存先の選択画面（prompt_for_new_path）の結果を Autosave::save_as に渡すだけ
    fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_as_then(false, window, cx);
    }

    /// 別名で保存。`close` なら、書けたらウィンドウを閉じる（取り消し・失敗なら閉じない）。
    // mutants: untested — 保存先の選択画面の結果を Autosave::save_as に渡すだけ
    fn save_as_then(&mut self, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_ref() else {
            return;
        };
        let name = o.save.suggested_name();
        let rx = cx.prompt_for_new_path(&home_dir(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut path))) = rx.await {
                if path.extension().is_none() {
                    path.set_extension("docx");
                }
                let _ = this.update_in(cx, |v, window, cx| {
                    v.save_to(path, cx);
                    if close && v.open.as_ref().is_some_and(|o| !o.save.dirty(o.input.rev)) {
                        window.remove_window();
                    }
                });
            }
        })
        .detach();
    }

    /// .md への保存で消える書式があれば確認の帯を出す（出したら true）。決まりは `markdown_save`。
    fn ask_md(&mut self, target: Option<PathBuf>, cx: &mut Context<Self>) -> bool {
        let Some(o) = self.open.as_ref() else {
            return false;
        };
        let path = target.as_deref().or(o.save.path());
        let found =
            markdown_save::needs_confirm(path, o.input.editor().document(), &self.md_confirmed);
        let ask = found.is_some();
        if let Some(l) = found {
            self.md_ask = Some((l, target));
            cx.notify();
        }
        ask
    }

    /// 選んだ先へ別名で保存する（.md なら先に確認）。
    fn save_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.ask_md(Some(path.clone()), cx) {
            return;
        }
        if let Some(o) = self.open.as_mut() {
            o.message = o.save.save_as(path, o.input.editor(), o.input.rev).err();
        }
        cx.notify();
    }

    /// 確認で「保存する」: 一覧を了承済みにして、止めていた保存をやり直す。
    fn confirm_md(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((losses, target)) = self.md_ask.take() {
            self.md_confirmed = losses;
            match target {
                Some(p) => self.save_to(p, cx),
                None => self.save(window, cx),
            }
        }
    }

    // mutants: untested — 保存先の選択画面の結果を pdf_export::export に渡すだけ（書き出しは pdf_export でテスト済み）
    fn export_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_ref() else {
            return;
        };
        let name = pdf_export::default_name(o.save.path());
        let rx = cx.prompt_for_new_path(&home_dir(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut path))) = rx.await {
                if path.extension().is_none() {
                    path.set_extension("pdf");
                }
                let _ = this.update(cx, |v, cx| {
                    if let Some(o) = v.open.as_mut() {
                        o.message = match o.save.export_refusal(&path) {
                            Some(why) => Some(why.into()),
                            None => pdf_export::export(o.input.editor().document(), &o.view, &path)
                                .err(),
                        };
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 外での変更の3択。
    fn choose(&mut self, c: Choice, window: &mut Window, cx: &mut Context<Self>) {
        match c {
            Choice::Reload => {
                if let Some(p) = self
                    .open
                    .as_ref()
                    .and_then(|o| o.save.path().map(PathBuf::from))
                {
                    self.pending_open = None;
                    self.load(p, cx);
                }
            }
            Choice::Overwrite => {
                if let Some(o) = self.open.as_mut() {
                    o.save.accept_overwrite();
                    o.message = o.save.save(o.input.editor(), o.input.rev).err();
                }
            }
            Choice::SaveAs => self.save_as(window, cx),
        }
        cx.notify();
    }

    /// 通知バー（外での変更・開く前の確認・保存の結果・無いフォントなど）。
    fn bars(&self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let mut bars = vec![];
        if self.loading && self.open.is_some() {
            bars.push(notice::bar().child(notice::body(screen_text::LOADING)));
        }
        // 編集中に別のファイルを開けなかったとき（起動画面では start_screen が出す）。
        if let (Some(e), Some(_)) = (&self.error, &self.open) {
            bars.push(
                notice::bar()
                    .text_color(theme::ERROR)
                    .child(notice::body(e.clone()))
                    .child(notice::close_button("open-error-close", "閉じる").on_click(
                        cx.listener(|v, _, _, cx| {
                            v.error = None;
                            cx.notify();
                        }),
                    )),
            );
        }
        let Some(o) = self.open.as_ref() else {
            return bars;
        };
        if let Some(p) = &self.pending_open {
            let p2 = p.clone();
            bars.push(
                notice::bar()
                    .child(notice::body(external_change::CLOSE_ASK))
                    .child(
                        notice::close_button("ask-discard", "保存せずに開く")
                            .on_click(cx.listener(move |v, _, _, cx| v.load(p2.clone(), cx))),
                    )
                    .child(
                        notice::close_button("ask-cancel", external_change::CANCEL).on_click(
                            cx.listener(|v, _, _, cx| {
                                v.pending_open = None;
                                cx.notify();
                            }),
                        ),
                    ),
            );
        }
        if let Some((losses, _)) = &self.md_ask {
            bars.push(
                notice::bar()
                    .child(notice::body(markdown_save::message(losses)))
                    .child(
                        notice::close_button("md-ok", "保存する")
                            .on_click(cx.listener(|v, _, w, cx| v.confirm_md(w, cx))),
                    )
                    .child(
                        notice::close_button("md-cancel", external_change::CANCEL).on_click(
                            cx.listener(|v, _, _, cx| {
                                v.md_ask = None;
                                cx.notify();
                            }),
                        ),
                    ),
            );
        }
        let ext = o.save.external();
        if let Some(m) = ext.message() {
            let mut bar = notice::bar().child(notice::body(m));
            for (i, (c, label)) in external_change::choices(ext).into_iter().enumerate() {
                bar = bar.child(
                    notice::close_button(("ext", i), label)
                        .on_click(cx.listener(move |v, _, w, cx| v.choose(c, w, cx))),
                );
            }
            bars.push(bar);
        }
        if let Some(m) = &o.message {
            bars.push(
                notice::bar()
                    .text_color(theme::ERROR)
                    .child(notice::body(notice::text(m, true)))
                    .child(
                        notice::close_button("msg-close", "閉じる").on_click(cx.listener(
                            |v, _, _, cx| {
                                if let Some(o) = v.open.as_mut() {
                                    o.message = None;
                                }
                                cx.notify();
                            },
                        )),
                    ),
            );
        }
        if !o.notices_hidden {
            let lines = o.notices.lines();
            if !lines.is_empty() {
                let bar = notice::bar().child(notice::body(lines.join(" ／ ")));
                bars.push(
                    bar.child(notice::close_button("notices-close", "閉じる").on_click(
                        cx.listener(|v, _, _, cx| {
                            if let Some(o) = v.open.as_mut() {
                                o.notices_hidden = true;
                            }
                            cx.notify();
                        }),
                    )),
                );
            }
        }
        bars
    }

    /// 文書を変える操作を1つ行い、組み直しを頼む。
    fn act(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut TextInput)) {
        // 閲覧モードでは文書を変えない（自動保存の印も付かない）。
        if self.reader.on {
            return;
        }
        if let Some(o) = self.open.as_mut() {
            let before = (o.input.head(), o.input.rev);
            f(&mut o.input);
            // 選択への書式の適用（rev だけ変わる）ではスクロールしない。
            self.follow |=
                o.input.head() != before.0 || (o.input.rev != before.1 && !o.input.has_selection());
            o.save.edited(o.input.rev, Instant::now());
            o.refresh(self.rev_view);
            cx.notify();
        }
    }

    // mutants: untested — キー名を text_input の操作に渡すだけ（操作の決まりは text_input でテスト済み）
    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        let shift = m.shift;
        let key = e.keystroke.key.as_str();
        let plain = !m.secondary(cx) && !m.control && !m.alt;
        // 起動画面は新規と開くだけ。
        if self.open.is_none() {
            if plain && self.move_focus(key, shift, window, cx) {
                return;
            }
            if m.secondary(cx) {
                match key {
                    "n" => open_window(cx, true, None),
                    "o" => self.prompt_open(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }
            return;
        }
        if command_palette::is_palette_key(key, m.secondary(cx), shift) {
            self.palette = match self.palette {
                Some(_) => None,
                None => Some(OpenPalette::new()),
            };
            cx.stop_propagation();
            cx.notify();
            return;
        }
        // ボタンの上の Tab は、開いている欄より先に焦点を移す。
        let on_button = !self.focus.is_focused(window);
        if plain && on_button && self.palette.is_none() && self.move_focus(key, shift, window, cx) {
            return;
        }
        if self.line_key(key, !m.secondary(cx), shift, window, cx) {
            cx.stop_propagation();
            return;
        }
        if m.secondary(cx) {
            match key {
                "r" if shift => self.run_command(Command::ReaderMode, window, cx),
                "n" => open_window(cx, true, None),
                "o" => self.run_command(Command::Open, window, cx),
                "f" => self.run_command(Command::Find, window, cx),
                "h" if !self.reader.on => self.run_command(Command::Replace, window, cx),
                "s" if shift => self.save_as(window, cx),
                "s" => self.save(window, cx),
                "a" => self.act(cx, |t| t.key(Key::SelectAll, false)),
                "z" if shift => self.act(cx, TextInput::redo),
                "z" => self.act(cx, TextInput::undo),
                "b" => self.act(cx, |t| t.toggle(true)),
                "i" => self.act(cx, |t| t.toggle(false)),
                "u" => self.act(cx, |t| t.toggle_effect(Effect::Underline)),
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
        if plain && self.move_focus(key, shift, window, cx) {
            return;
        }
        // 道具バーのボタンなどに焦点がある間は、Enter・Space などを本文へ渡さない（Esc で本文へ戻す）。
        if !self.focus.is_focused(window) {
            if screen_text::off_body_key(key) == screen_text::OffBody::ReturnFocus {
                window.focus(&self.focus, cx);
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

    /// Tab・F6（行き先は `screen_text::focus_key`）。受け取ったら true。
    // mutants: untested — focus_next・focus_prev の配線（キーの意味は screen_text::focus_key でテスト済み）
    fn move_focus(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let on_body = self.focus.is_focused(window);
        // 帯の欄に打っている間・本文の変換中の Tab は本文に入れない。
        if on_body
            && key == "tab"
            && (self.line_input().is_some()
                || self
                    .open
                    .as_ref()
                    .is_some_and(|o| o.input.marked_utf16().is_some()))
        {
            return false;
        }
        let typing = self.open.is_some() && !self.reader.on;
        let Some(to) = screen_text::focus_key(key, shift, on_body, typing) else {
            return false;
        };
        match to {
            FocusKey::Next => window.focus_next(cx),
            FocusKey::Prev => window.focus_prev(cx),
            FocusKey::Body => window.focus(&self.focus, cx),
            FocusKey::InsertTab => self.act(cx, |t| t.commit("\t")),
            FocusKey::Ignore => {}
        }
        cx.stop_propagation();
        true
    }

    /// コマンド検索・閲覧の検索欄が開いているときのキー。受け取ったら true（文字は IME の経路へ回す）。
    fn line_key(
        &mut self,
        key: &str,
        plain: bool,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ctx = self.ctx();
        if let Some(p) = self.palette.as_mut() {
            match p.key(key, &ctx) {
                None => return !plain,
                Some(PaletteKey::Handled) => {}
                Some(PaletteKey::Closed) => self.palette = None,
                Some(PaletteKey::Run(c)) => {
                    self.palette = None;
                    self.run_command(c, window, cx);
                }
            }
            cx.notify();
            return true;
        }
        if plain && self.prompt_key(key, cx) {
            return true;
        }
        if plain && self.find_key(key, shift, cx) {
            return true;
        }
        if self.prompt.is_some() || self.find.as_ref().is_some_and(|b| b.active) {
            return false;
        }
        if self.reader.on && self.reader.find_active && plain {
            let input = &mut self.reader.find;
            if input.is_composing() {
                return false;
            }
            match key {
                "escape" => self.reader.find_active = false,
                "enter" => {
                    if let Some(block) = self.reader.step(!shift) {
                        self.jump_to_heading(block, cx);
                    }
                }
                "backspace" | "delete" => {
                    if key == "backspace" {
                        input.backspace();
                    } else {
                        input.delete();
                    }
                    self.research(cx);
                }
                "left" => input.move_left(),
                "right" => input.move_right(),
                "home" => input.home(),
                "end" => input.end(),
                _ => return false,
            }
            cx.notify();
            return true;
        }
        false
    }

    /// 閲覧の検索語が変わった: 当たりを引き直して最初の当たりへ移る。
    fn research(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_ref() else { return };
        self.reader.research(o.input.editor().document());
        if let Some(block) = self.reader.current() {
            self.jump_to_heading(block, cx);
        }
    }

    /// 文字・変換の入力を受ける1行の欄（開いていれば）。
    fn line_input(&mut self) -> Option<&mut ppew_ui::line_input::LineInput> {
        if let Some(p) = self.palette.as_mut() {
            return Some(&mut p.input);
        }
        if let Some(p) = self.prompt.as_mut() {
            return Some(&mut p.input);
        }
        if let Some(b) = self.find.as_mut().filter(|b| b.active) {
            return Some(b.input_mut());
        }
        (self.reader.on && self.reader.find_active).then_some(&mut self.reader.find)
    }

    /// 1行の欄が変わった後の引き直し。
    fn line_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.palette.as_mut() {
            p.refresh();
        } else if self.prompt.is_some() {
        } else if self.find.as_ref().is_some_and(|b| b.active) {
            if self
                .find
                .as_ref()
                .is_some_and(|b| !(b.on_replace && b.show_replace))
            {
                self.find_changed(cx);
            }
        } else {
            self.research(cx);
        }
        cx.notify();
    }

    fn ctx(&self) -> Ctx {
        Ctx {
            has_selection: self.open.as_ref().is_some_and(|o| o.input.has_selection()),
            reader: self.reader.on,
            in_table: self.table_target().is_some(),
            in_image: self.image_target().is_some(),
        }
    }

    /// コマンド検索・道具バーから呼ぶ実行。使えないものは何もしない。
    // mutants: untested — 既存の操作を呼ぶ配線（使えるかは command_palette::available でテスト済み）
    fn run_command(&mut self, c: Command, window: &mut Window, cx: &mut Context<Self>) {
        if command_palette::available(c, &self.ctx()).is_err() {
            return;
        }
        match c {
            Command::New => open_window(cx, true, None),
            Command::Open => self.prompt_open(window, cx),
            Command::Save => self.save(window, cx),
            Command::SaveAs => self.save_as(window, cx),
            Command::ExportPdf => self.export_pdf(window, cx),
            Command::Undo => self.act(cx, TextInput::undo),
            Command::Redo => self.act(cx, TextInput::redo),
            Command::Bold => self.act(cx, |t| t.toggle(true)),
            Command::Italic => self.act(cx, |t| t.toggle(false)),
            Command::Effect(i) => {
                if let Some(&(_, what)) = EFFECT_ITEMS.get(i) {
                    self.act(cx, |t| t.toggle_effect(what));
                }
            }
            Command::Align(i) => {
                if let Some(&(_, align)) = ALIGN_ITEMS.get(i) {
                    self.act(cx, |t| t.set_align(align));
                }
            }
            Command::Copy => self.copy(false, cx),
            Command::Cut => self.copy(true, cx),
            Command::Paste | Command::PasteText => {
                let text = cx.read_from_clipboard().and_then(|i| i.text());
                let plain = c == Command::PasteText;
                self.act(cx, |t| t.paste(text.as_deref(), plain));
            }
            Command::SelectAll => self.act(cx, |t| t.key(Key::SelectAll, false)),
            Command::ToggleOutline => self.outline_open = !self.outline_open,
            Command::ToggleRight => self.right_open = !self.right_open,
            Command::Para(i) => {
                if let Some(p) = command_palette::para_of(i) {
                    self.act(cx, |t| t.set_para(p));
                }
            }
            Command::ReaderMode => {
                self.reader.toggle();
                // 開いていた欄がキーを奪わないように閉じる。
                self.find = None;
                self.prompt = None;
                self.style_menu = false;
            }
            Command::ReaderSpread => self.reader.spread = !self.reader.spread,
            Command::ReaderZoomIn => self.reader.zoom(true),
            Command::ReaderZoomOut => self.reader.zoom(false),
            Command::ReaderFind => self.reader.find_active = true,
            Command::Find if self.reader.on => self.reader.find_active = true,
            Command::Find => self.open_find(false, cx),
            Command::Replace => self.open_find(true, cx),
            Command::InsertTable => self.insert_table(cx),
            Command::InsertImage => self.insert_image(window, cx),
            Command::PageSetup => {
                self.page_open = true;
                self.right_open = true;
            }
            Command::EditHeader => {
                self.open_prompt(sections_ui::PromptKind::Header(self.section), cx)
            }
            Command::EditFooter => {
                self.open_prompt(sections_ui::PromptKind::Footer(self.section), cx)
            }
            Command::Table(i) => self.run_table(i, cx),
            Command::Image(i) => self.run_image(i, cx),
            Command::Page(i) => self.run_page(i, cx),
            Command::Field(i) => self.run_field(i, cx),
            Command::StyleDef(i) => self.redefine_style(i, cx),
            _ => {
                self.run_review_command(c, cx);
            }
        }
        cx.notify();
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
            self.scroll.scroll_to_item(page / self.reader.columns());
            cx.notify();
        }
    }

    // mutants: untested — GPUI の TextSystem が要る
    fn prepare_next_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        // render 中の cx.notify() は次の描画を予約しないので、フレームを頼む。
        window.request_animation_frame();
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
                            v.open = Some(Open::new(
                                Autosave::new_document(),
                                Notices::default(),
                                TextInput::new_blank(),
                            ));
                            v.need_focus = true;
                            cx.notify();
                        },
                    )))
                    .child(
                        panel::button("open", "開く")
                            .on_click(cx.listener(|v, _, w, cx| v.prompt_open(w, cx))),
                    ),
            );
        if self.loading {
            col = col.child(
                div()
                    .text_color(theme::TEXT_MUTED)
                    .child(screen_text::LOADING),
            );
        }
        if let Some(e) = &self.error {
            col = col.child(div().text_color(theme::ERROR).child(e.clone()));
        }
        if self.recent.is_empty() && self.error.is_none() {
            col = col.child(
                div()
                    .text_sm()
                    .text_color(theme::TEXT_MUTED)
                    .child(screen_text::EMPTY_RECENT),
            );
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

    fn pages(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(o) = self.open.as_ref() else {
            return div().id("pages");
        };
        let (w, h) = o.view.page_size_px();
        let (w, h) = (w * self.reader.scale(), h * self.reader.scale());
        let mut col = div()
            .id("pages")
            .flex_1()
            .min_w_0()
            .h_full()
            // 欄を出して紙より狭くなったら横にもスクロールする。
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .items_start()
            .gap(px(PAGE_GAP))
            .py(px(PAGE_GAP))
            .bg(theme::PANEL)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::body_mouse_down))
            .on_mouse_move(cx.listener(Self::body_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.dragging = false),
            );
        let marks = if self.reader.on { vec![] } else { o.marks() };
        let scale = PX_PER_PT * self.reader.scale();
        self.page_bounds
            .borrow_mut()
            .resize(o.prepared.len(), Bounds::default());
        let mut pages: Vec<gpui::Div> = vec![];
        for (i, slot) in o.prepared.iter().enumerate() {
            let slot = slot.clone();
            let mark = marks.get(i).cloned().unwrap_or_default();
            let bounds = self.page_bounds.clone();
            let page = div().w(px(w)).h(px(h)).flex_none().bg(rgb(0xffffff));
            pages.push(
                page.child(
                    canvas(
                        |_, _, _| (),
                        move |b: Bounds<gpui::Pixels>, (), window, cx| {
                            if let Some(slot) = bounds.borrow_mut().get_mut(i) {
                                *slot = b;
                            }
                            let quad = |r: TextRect, min_w: f32| {
                                Bounds::new(
                                    b.origin + point(px(r.x * scale), px(r.y * scale)),
                                    size(px((r.width * scale).max(min_w)), px(r.height * scale)),
                                )
                            };
                            // 選択は文字の下、キャレットは上に描く。
                            for r in &mark.selection {
                                window.paint_quad(fill(quad(*r, 0.0), rgba(SELECTION_RGBA)));
                            }
                            if let Some(p) = &slot {
                                paint_layer(p, b, 0.0, false, window, cx);
                            }
                            if let Some(r) = mark.caret {
                                window.paint_quad(fill(quad(r, CARET_W), rgb(0x000000)));
                            }
                        },
                    )
                    .size_full(),
                ),
            );
        }
        // 見開きは2ページずつ横に並べる（行ごとに1つの子）。
        let n = self.reader.columns();
        while !pages.is_empty() {
            let rest = pages.split_off(n.min(pages.len()));
            col = col.child(
                div()
                    .flex()
                    // 行は欄の幅以上にして中で中央寄せ。紙より狭い欄では左端から始まり、横に送れる。
                    .min_w_full()
                    .justify_center()
                    .flex_none()
                    .px(px(PAGE_GAP))
                    .gap(px(PAGE_GAP))
                    .children(std::mem::replace(&mut pages, rest)),
            );
        }
        col
    }

    fn outline_pane(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut col = div()
            .id("outline")
            .w(px(ui_layout::OUTLINE_W))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::BORDER)
            .p_2()
            .child(panel::heading("見出し"));
        let list = self.open.as_ref().map_or(&[][..], |o| &o.headings[..]);
        if list.is_empty() {
            col = col.child(panel::hint("見出しはありません"));
        }
        // 閲覧モードはキャレットが無いので色を付けない。
        let current = self
            .open
            .as_ref()
            .filter(|_| !self.reader.on)
            .and_then(|o| {
                let doc = o.input.editor().document();
                outline::current(list, outline::page_block(doc, o.input.head().block))
            });
        for (i, h) in list.iter().enumerate() {
            let block = h.block;
            col = col.child(
                button::button(("heading", i))
                    .hover(|s| s.bg(theme::HOVER))
                    .pl(px(f32::from(h.level.saturating_sub(1)) * 12.0 + 4.0))
                    .text_sm()
                    .child(h.text.clone())
                    .when(current == Some(i), |d| d.bg(theme::ACCENT))
                    .on_click(cx.listener(move |v, _, _, cx| v.jump_to_heading(block, cx)))
                    // 閲覧モードでは並べ替えない。
                    .when(!self.reader.on, |d| {
                        d.on_drag(DraggedHeading(i, h.text.clone()), |d, _, _, cx| {
                            cx.new(|_| d.clone())
                        })
                        .drag_over::<DraggedHeading>(|s, _, _, _| s.bg(theme::HOVER))
                        .on_drop(cx.listener(
                            move |v, d: &DraggedHeading, _, cx| v.drop_heading(d.0, i, cx),
                        ))
                    }),
            );
        }
        col
    }

    fn para_buttons(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut col = div().flex().flex_col().gap_1();
        for (i, (label, what)) in text_input::PARA_ITEMS.into_iter().enumerate() {
            col = col.child(
                panel::button(("para", i), label)
                    .on_click(cx.listener(move |v, _, _, cx| v.act(cx, |t| t.set_para(what)))),
            );
        }
        col
    }

    /// 箇条書き・番号のボタン。いまの選択がその一覧なら色を付ける。
    fn effect_buttons(&self, cx: &mut Context<Self>) -> Vec<gpui::Stateful<gpui::Div>> {
        let input = self.open.as_ref().map(|o| &o.input);
        EFFECT_ITEMS
            .iter()
            .enumerate()
            .map(|(i, &(label, what))| {
                panel::button(("tb-effect", i), label)
                    .when(input.is_some_and(|t| t.has_effect(what)), |b| {
                        b.bg(theme::ACCENT)
                    })
                    .on_click(
                        cx.listener(move |v, _, w, cx| v.run_command(Command::Effect(i), w, cx)),
                    )
            })
            .collect()
    }

    fn align_buttons(&self, cx: &mut Context<Self>) -> Vec<gpui::Stateful<gpui::Div>> {
        let now = self.open.as_ref().and_then(|o| o.input.align());
        ALIGN_ITEMS
            .iter()
            .enumerate()
            .map(|(i, &(label, align))| {
                panel::button(("tb-align", i), label)
                    .when(now == Some(align), |b| b.bg(theme::ACCENT))
                    .on_click(
                        cx.listener(move |v, _, w, cx| v.run_command(Command::Align(i), w, cx)),
                    )
            })
            .collect()
    }

    fn list_button(
        &self,
        id: &'static str,
        label: &'static str,
        kind: ListKind,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let on = self.open.as_ref().is_some_and(|o| {
            let (a, b) = o.input.selection();
            styles_ui::list_state(o.input.editor().document(), a.block, b.block) == Some(kind)
        });
        let b = panel::button(id, label).on_click(cx.listener(move |v, _, _, cx| {
            v.act(cx, |t| {
                t.edit_selection(|e, a, b| styles_ui::toggle_list(e, a, b, kind));
            })
        }));
        if on { b.bg(theme::ACCENT) } else { b }
    }

    /// 道具バーの「スタイル▼」の一覧（段落スタイル。選ぶと当てて閉じる）。
    fn style_menu_view(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if !self.style_menu || self.reader.on {
            return None;
        }
        let o = self.open.as_ref()?;
        let (a, _) = o.input.selection();
        let doc = o.input.editor().document();
        let choices = styles_ui::choices(doc);
        let cur = styles_ui::current(doc, a.block);
        let mut row = panel::row()
            .flex_none()
            .px_2()
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER);
        for (i, (id, _)) in choices.iter().enumerate() {
            let on = cur.as_deref() == Some(id.as_str());
            let id = id.clone();
            let item = button::button(("tb-style-item", i))
                .hover(|s| s.bg(theme::HOVER))
                .px_2()
                .text_xs()
                .child(styles_ui::label(&choices, i))
                .on_click(cx.listener(move |v, _, _, cx| {
                    let id = id.clone();
                    v.style_menu = false;
                    v.act(cx, move |t| {
                        t.edit_selection(|e, a, b| e.apply_style(a, b, Some(&id)));
                    })
                }));
            row = row.child(if on { item.bg(theme::ACCENT) } else { item });
        }
        Some(row)
    }

    /// 右パネルの「文字」欄: フォント・大きさ・文字色。選択に当てる（`Edit::SetRunStyle`）。
    fn text_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        use run_style_ui::{COLORS, Choice, FONTS, SIZE_LABELS, SIZES_PT};
        let Some(o) = self.open.as_ref() else {
            return div();
        };
        let (a, b) = o.input.selection();
        let (font, size, color) = run_style_ui::current(o.input.editor(), a, b);
        let pick = |on: bool, btn: gpui::Stateful<gpui::Div>| {
            if on { btn.bg(theme::ACCENT) } else { btn }
        };
        let mut col = div().flex().flex_col().gap_1();
        col = col.child(panel::hint("フォント"));
        let mut r = panel::row();
        for (i, f) in FONTS.iter().enumerate() {
            let on = font.as_deref() == Some(*f);
            r = r.child(pick(
                on,
                panel::button(("rs-font", i), f).on_click(cx.listener(move |v, _, _, cx| {
                    v.run_style(Choice::Font(Some((*f).to_string())), cx)
                })),
            ));
        }
        r = r.child(
            panel::button("rs-font-none", "既定")
                .on_click(cx.listener(|v, _, _, cx| v.run_style(Choice::Font(None), cx))),
        );
        col = col.child(r).child(panel::hint("大きさ（pt）"));
        let mut r = panel::row().child(panel::button("rs-size-down", "－").on_click(cx.listener(
            move |v, _, _, cx| v.run_style(Choice::Size(Some(run_style_ui::step(size, false))), cx),
        )));
        for (i, (pt, label)) in SIZES_PT.iter().zip(SIZE_LABELS).enumerate() {
            let half = run_style_ui::half(*pt);
            r = r.child(pick(
                size == Some(half),
                panel::button(("rs-size", i), label).on_click(
                    cx.listener(move |v, _, _, cx| v.run_style(Choice::Size(Some(half)), cx)),
                ),
            ));
        }
        r = r
            .child(
                panel::button("rs-size-up", "＋").on_click(cx.listener(move |v, _, _, cx| {
                    v.run_style(Choice::Size(Some(run_style_ui::step(size, true))), cx)
                })),
            )
            .child(
                panel::button("rs-size-none", "既定")
                    .on_click(cx.listener(|v, _, _, cx| v.run_style(Choice::Size(None), cx))),
            );
        col = col.child(r).child(panel::hint("文字色"));
        let mut r = panel::row();
        for (i, (name, hex)) in COLORS.iter().enumerate() {
            r = r.child(pick(
                color.as_deref() == Some(*hex),
                panel::button(("rs-color", i), name).on_click(cx.listener(move |v, _, _, cx| {
                    v.run_style(Choice::Color(Some((*hex).to_string())), cx)
                })),
            ));
        }
        r = r.child(
            panel::button("rs-color-none", "既定")
                .on_click(cx.listener(|v, _, _, cx| v.run_style(Choice::Color(None), cx))),
        );
        col.child(r)
    }

    fn run_style(&mut self, c: run_style_ui::Choice, cx: &mut Context<Self>) {
        self.act(cx, |t| t.set_run_style(|a, b| run_style_ui::edit(&c, a, b)));
    }

    /// 右パネル。選んだ物に関係する項目だけを出す（`inspector::sections`）。
    fn inspector_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut col = div().flex().flex_col().gap_1();
        let Some(o) = self.open.as_ref() else {
            return col;
        };
        let (a, b) = o.input.selection();
        let doc = o.input.editor().document();
        let secs = inspector::sections(doc, a.block, b.block, o.input.has_selection());
        let show_page = self.page_open || secs.contains(&inspector::Section::Page);
        for sec in secs {
            match sec {
                inspector::Section::Text => {
                    col = col.child(panel::heading("文字")).child(self.text_pane(cx));
                }
                inspector::Section::Paragraph => {
                    col = col
                        .child(panel::heading("段落の書式"))
                        .child(self.para_buttons(cx));
                }
                inspector::Section::Style => {
                    let choices = styles_ui::choices(doc);
                    let cur = styles_ui::current(doc, a.block);
                    col = col.child(panel::heading("スタイル"));
                    let mut defs = panel::row();
                    for (i, label) in ["太字", "斜体", "大", "小", "段落を反映"]
                        .into_iter()
                        .enumerate()
                    {
                        defs = defs.child(
                            panel::button(("style-def", i), label)
                                .on_click(cx.listener(move |v, _, _, cx| v.redefine_style(i, cx))),
                        );
                    }
                    for (i, (id, _)) in choices.iter().enumerate() {
                        let id = id.clone();
                        let on = cur.as_deref() == Some(id.as_str());
                        let item = button::button(("style", i))
                            .hover(|s| s.bg(theme::HOVER))
                            .px_2()
                            .text_xs()
                            .child(styles_ui::label(&choices, i))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                let id = id.clone();
                                v.act(cx, move |t| {
                                    t.edit_selection(|e, a, b| e.apply_style(a, b, Some(&id)));
                                })
                            }));
                        col = col.child(if on { item.bg(theme::ACCENT) } else { item });
                    }
                    col = col
                        .child(panel::hint(
                            "いまのスタイルの定義を変える（同じスタイルの段落すべてに反映。元に戻せません）",
                        ))
                        .child(defs);
                }
                inspector::Section::List => {
                    col = col
                        .child(panel::heading("箇条書きと番号"))
                        .child(panel::hint(
                            "道具バーの「箇条書き」「番号」と、ここの「段下げ」「段上げ」で操作します",
                        ))
                        .child(
                            panel::row()
                                .child(panel::button("rp-lvl-down", "段下げ").on_click(
                                    cx.listener(|v, _, _, cx| {
                                        v.act(cx, |t| {
                                            t.edit_selection(|e, a, b| e.shift_list_level(a, b, 1));
                                        })
                                    }),
                                ))
                                .child(panel::button("rp-lvl-up", "段上げ").on_click(
                                    cx.listener(|v, _, _, cx| {
                                        v.act(cx, |t| {
                                            t.edit_selection(|e, a, b| {
                                                e.shift_list_level(a, b, -1)
                                            });
                                        })
                                    }),
                                )),
                        );
                }
                inspector::Section::Table => {
                    col = col.child(self.table_pane(cx));
                }
                inspector::Section::Image => {
                    col = col.child(self.image_pane(cx));
                }
                inspector::Section::Page => {}
            }
        }
        if show_page {
            col = col.child(self.page_pane(cx));
        }
        col
    }

    /// 閲覧モードの操作の帯（表示の切り替え・拡大縮小・文書内の検索）。
    // mutants: untested — GPUI の要素の組み立て（状態の決まりは reader_mode でテスト済み）
    fn reader_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if !self.reader.on {
            return None;
        }
        let r = &self.reader;
        let (before, after) = r
            .find
            .text()
            .split_at(r.find.cursor().min(r.find.text().len()));
        let mut find = div()
            .id("reader-find")
            .flex()
            .items_center()
            .w(px(220.))
            .px_1()
            .border_1()
            .border_color(theme::BORDER)
            .on_click(cx.listener(|v, _, _, cx| {
                v.reader.find_active = true;
                cx.notify();
            }))
            .child(before.to_string());
        if r.find_active {
            find = find.child(div().flex_none().w(px(1.)).h(px(14.)).bg(theme::TEXT));
        }
        find = find.child(after.to_string());
        if r.find.text().is_empty() && !r.find_active {
            find = find.child(div().text_color(theme::TEXT_MUTED).child("文書内を検索"));
        }
        let count = if r.find.text().is_empty() {
            String::new()
        } else if r.hits.is_empty() {
            "該当なし".to_string()
        } else {
            format!("{} / {}", r.hit + 1, r.hits.len())
        };
        Some(
            panel::row()
                .flex_none()
                .px_2()
                .py_1()
                .bg(theme::PANEL)
                .child(div().text_sm().child("閲覧モード（読み取り専用）"))
                .child(
                    panel::button("rd-spread", if r.spread { "連続" } else { "見開き" }).on_click(
                        cx.listener(|v, _, w, cx| v.run_command(Command::ReaderSpread, w, cx)),
                    ),
                )
                .child(panel::button("rd-out", "縮小").on_click(
                    cx.listener(|v, _, w, cx| v.run_command(Command::ReaderZoomOut, w, cx)),
                ))
                .child(div().text_sm().child(format!("{}%", r.zoom_pct)))
                .child(panel::button("rd-in", "拡大").on_click(
                    cx.listener(|v, _, w, cx| v.run_command(Command::ReaderZoomIn, w, cx)),
                ))
                .child(find)
                .child(div().text_sm().text_color(theme::TEXT_MUTED).child(count)),
        )
    }

    /// コマンド検索（⌘K）の重ね表示。
    // mutants: untested — GPUI の要素の組み立て（候補・並べ方は command_palette と ppew_ui::command_palette でテスト済み）
    fn palette_view(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let open = self.palette.as_ref()?;
        let ctx = self.ctx();
        let text = open.input.text();
        let (before, after) = text.split_at(open.input.cursor().min(text.len()));
        let mut input = div()
            .flex()
            .items_center()
            .w_full()
            .h_full()
            .child(before.to_string())
            .child(div().flex_none().w(px(1.)).h(px(14.)).bg(theme::TEXT))
            .child(after.to_string());
        if text.is_empty() {
            input = input.child(
                div()
                    .text_color(theme::TEXT_MUTED)
                    .child("機能を検索（例: 太字、行間、PDF）"),
            );
        }
        Some(
            ppew_ui::command_palette::view(
                &open.palette,
                &open.entries,
                |c| command_palette::available(c, &ctx).err(),
                input,
                |v: &mut Self, c, window, cx| {
                    v.palette = None;
                    v.run_command(c, window, cx);
                    cx.notify();
                },
                |v: &mut Self, cx| {
                    v.palette = None;
                    cx.notify();
                },
                cx,
            )
            .occlude(),
        )
    }

    fn author_name(&self) -> String {
        revisions_ui::author_or_default(&self.author)
    }

    fn status_text(&self) -> String {
        let Some(o) = self.open.as_ref() else {
            return String::new();
        };
        let h = o.input.head();
        let page = o.view.page_of_block(h.block).unwrap_or(0);
        let mut s = format!(
            "{} ・ 段落 {} ・ {} 文字目",
            screen_text::page_and_chars(
                page,
                o.view.page_count(),
                screen_text::char_count(o.input.editor().document())
            ),
            h.block + 1,
            h.offset
        );
        if o.prepared.iter().any(Option::is_none) {
            s.push_str(" ・ ");
            s.push_str(screen_text::COMPUTING);
        }
        s.push_str(" ・ ");
        s.push_str(o.save.status(o.input.rev).label());
        s.push_str(" ・ ");
        s.push_str(&revisions_ui::status_label(
            o.input
                .is_tracking()
                .then_some(self.author_name())
                .as_deref(),
            ppew_wml::revisions::list(o.input.editor().document()).len(),
        ));
        if let Some(why) = o.save.stopped().filter(|w| *w != autosave::MSG_NO_PATH) {
            s.push_str(" ・ ");
            s.push_str(why);
        }
        if let Some(n) = &o.input.notice {
            s.push_str(" ・ ");
            s.push_str(n);
        }
        s
    }

    fn editor(&self, width: f32, cx: &mut Context<Self>) -> gpui::Div {
        let panes = ui_layout::panes(width, self.outline_open, self.right_open, self.reader.on);
        // 欄の開け閉めは、畳む幅の編集中だけ意味がある。
        let toggles = ui_layout::has_pane_toggles(width, self.reader.on);
        let status = self.status_text();
        let title = self
            .open
            .as_ref()
            .and_then(|o| o.save.path())
            .and_then(|p| p.file_name())
            .map_or_else(|| "無題".to_string(), |n| n.to_string_lossy().into_owned());
        let toolbar = panel::row()
            .min_h(px(ui_layout::TOOLBAR_H))
            .flex_none()
            .px_2()
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER)
            .when(!self.reader.on, |d| {
                d.child(
                    panel::button("tb-open", "開く")
                        .on_click(cx.listener(|v, _, w, cx| v.prompt_open(w, cx))),
                )
            })
            .when(toggles, |d| {
                d.child(panel::button("tb-outline", "見出し").on_click(cx.listener(
                    |v, _, _, cx| {
                        v.outline_open = !v.outline_open;
                        cx.notify();
                    },
                )))
                .child(
                    panel::button("tb-right", "書式").on_click(cx.listener(|v, _, _, cx| {
                        v.right_open = !v.right_open;
                        cx.notify();
                    })),
                )
            })
            .when(!self.reader.on, |d| {
                d.child(
                    panel::button("tb-palette", "機能検索").on_click(cx.listener(|v, _, _, cx| {
                        v.palette = Some(OpenPalette::new());
                        cx.notify();
                    })),
                )
            })
            .child(
                panel::button(
                    "tb-reader",
                    if self.reader.on {
                        "閲覧を終える"
                    } else {
                        "閲覧"
                    },
                )
                .on_click(cx.listener(|v, _, w, cx| v.run_command(Command::ReaderMode, w, cx))),
            )
            // 閲覧中は「閲覧を終える」と検索（reader_bar）だけにする。
            .when(!self.reader.on, |d| {
                d.child(panel::button("tb-style", "スタイル▼").on_click(cx.listener(
                    |v, _, _, cx| {
                        v.style_menu = !v.style_menu;
                        cx.notify();
                    },
                )))
                .child(
                    panel::button("tb-bold", "太字")
                        .on_click(cx.listener(|v, _, _, cx| v.act(cx, |t| t.toggle(true)))),
                )
                .child(
                    panel::button("tb-italic", "斜体")
                        .on_click(cx.listener(|v, _, _, cx| v.act(cx, |t| t.toggle(false)))),
                )
                .children(self.effect_buttons(cx))
                .children(self.align_buttons(cx))
                .child(self.list_button("tb-bullet", "箇条書き", ListKind::Bullet, cx))
                .child(self.list_button("tb-number", "番号", ListKind::Number, cx))
                .child(panel::button("tb-table", "表").on_click(
                    cx.listener(|v, _, w, cx| v.run_command(Command::InsertTable, w, cx)),
                ))
                .child(panel::button("tb-image", "画像").on_click(
                    cx.listener(|v, _, w, cx| v.run_command(Command::InsertImage, w, cx)),
                ))
                .child(
                    panel::button("tb-undo", "元に戻す")
                        .on_click(cx.listener(|v, _, _, cx| v.act(cx, TextInput::undo))),
                )
                .child(
                    panel::button("tb-redo", "やり直す")
                        .on_click(cx.listener(|v, _, _, cx| v.act(cx, TextInput::redo))),
                )
                .child(
                    panel::button(
                        "tb-track",
                        if self.open.as_ref().is_some_and(|o| o.input.is_tracking()) {
                            "履歴を記録中"
                        } else {
                            "変更履歴"
                        },
                    )
                    .on_click(
                        cx.listener(|v, _, w, cx| v.run_command(Command::ToggleTracking, w, cx)),
                    ),
                )
                .child(
                    panel::button("tb-save", "保存")
                        .on_click(cx.listener(|v, _, w, cx| v.save(w, cx))),
                )
                .child(
                    panel::button("tb-pdf", "PDF")
                        .on_click(cx.listener(|v, _, w, cx| v.export_pdf(w, cx))),
                )
            })
            .child(div().text_color(theme::TEXT_MUTED).child(title));
        let mut body = div().flex().flex_1().min_h_0();
        if panes.outline {
            body = body.child(self.outline_pane(cx));
        }
        body = body
            .child(self.pages(cx))
            .child(div().w(px(ui_layout::BALLOON_W)).flex_none())
            .children(self.has_margin().then(|| self.margin_pane(cx)));
        if panes.right {
            body = body.child(
                div()
                    .id("inspector")
                    .overflow_y_scroll()
                    .w(px(ui_layout::RIGHT_W))
                    .h_full()
                    .flex_none()
                    .bg(theme::PANEL)
                    .border_l_1()
                    .border_color(theme::BORDER)
                    .p_2()
                    .child(self.inspector_pane(cx)),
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
            .children(self.style_menu_view(cx))
            .children(self.reader_bar(cx))
            .children(self.find_bar_view(cx))
            .children(self.prompt_view(cx))
            .children(self.bars(cx))
            .child(body)
            .children(self.palette_view(cx))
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
        if self.need_focus {
            window.focus(&self.focus, cx);
            self.need_focus = false;
        }
        self.prepare_next_page(window, cx);
        self.follow_caret(window);
        let root = div()
            .size_full()
            .bg(rgb(BACKGROUND_HEX))
            .text_color(rgb(TEXT_HEX))
            // ファイルを落とすと開く。2つ目以降は別のウィンドウで。
            .on_drop(cx.listener(|v, dropped: &ExternalPaths, _, cx| {
                let mut paths = dropped.paths().iter().cloned();
                if let Some(first) = paths.next() {
                    v.open_path(first, cx);
                }
                paths.for_each(|p| open_window(cx, false, Some(p)));
            }));
        if self.open.is_some() {
            root.child(self.editor(f32::from(window.viewport_size().width), cx))
        } else {
            root.track_focus(&self.focus)
                .on_key_down(cx.listener(Self::key_down))
                .child(self.start_screen(cx))
        }
    }
}

/// 文書を持たない起動画面、または空の新しい文書（⌘N）のウィンドウを開く。
fn open_window(cx: &mut App, blank: bool, path: Option<PathBuf>) {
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
        |window, cx| {
            cx.new(|cx| {
                WriterApp::watch_close(window, cx);
                WriterApp::new(cx, blank, path)
            })
        },
    );
    if let Err(error) = opened {
        eprintln!("ウィンドウを開けませんでした: {error:#}");
        cx.quit();
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// OS から開くよう頼まれたファイル（Finder のダブルクリック）。起動の前に来た分は溜めておく。
#[derive(Default)]
struct OpenQueue {
    cx: Option<gpui::AsyncApp>,
    pending: Vec<PathBuf>,
}

// mutants: untested — GPUI のアプリの配線（ウィンドウなしでは試せない）。URL の選別は open_files、控えの片付けは prune_expired でテスト済み
fn main() {
    ppew_ui::crash::install_panic_hook();
    let queue = std::rc::Rc::new(std::cell::RefCell::new(OpenQueue::default()));
    let app = gpui_platform::application();
    let q = queue.clone();
    app.on_open_urls(move |urls| {
        let paths = open_files::paths_from_urls(&urls);
        let mut q = q.borrow_mut();
        match q.cx.clone() {
            // 呼び出し元がアプリを借りている最中かもしれないので、次の機会に開く。
            Some(cx) => cx
                .spawn(async move |cx| {
                    cx.update(|cx| {
                        paths
                            .into_iter()
                            .for_each(|p| open_window(cx, false, Some(p)))
                    })
                })
                .detach(),
            None => q.pending.extend(paths),
        }
    });
    // 30日より古い控えを消す。起動を待たせないよう裏で。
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
        let pending = {
            let mut q = queue.borrow_mut();
            q.cx = Some(cx.to_async());
            std::mem::take(&mut q.pending)
        };
        let arg = std::env::args_os().nth(1).map(PathBuf::from);
        if pending.is_empty() || arg.is_some() {
            open_window(cx, false, arg);
        }
        for p in pending {
            open_window(cx, false, Some(p));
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

impl EntityInputHandler for WriterApp {
    // mutants: untested — TextInput の UTF-16 の窓口を渡すだけ（text_input の utf16_for_ime でテスト済み）
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        if let Some(l) = self.line_input() {
            let (text, r) = l.text_for_utf16(range);
            *adjusted = Some(r);
            return Some(text);
        }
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
        let n = match self.line_input() {
            Some(l) => l.cursor_utf16(),
            None => self.open.as_ref()?.input.caret_utf16(),
        };
        Some(UTF16Selection {
            range: n..n,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        if let Some(p) = &self.palette {
            return p.input.marked_utf16();
        }
        if let Some(p) = &self.prompt {
            return p.input.marked_utf16();
        }
        if let Some(b) = self.find.as_ref().filter(|b| b.active) {
            return b.input().marked_utf16();
        }
        if self.reader.on && self.reader.find_active {
            return self.reader.find.marked_utf16();
        }
        self.open.as_ref()?.input.marked_utf16()
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(l) = self.line_input() {
            l.unmark();
            return;
        }
        self.act(cx, TextInput::unmark);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(l) = self.line_input() {
            l.replace(range, text);
            return self.line_changed(cx);
        }
        // shortcut: 範囲は見ず、変換中の文字（無ければ選択・キャレット）を置き換える。
        self.act(cx, |t| t.commit(text));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(l) = self.line_input() {
            l.set_marked(range, text);
            return self.line_changed(cx);
        }
        self.act(cx, |t| t.set_marked(text));
    }

    // 候補の窓は本文の文字の位置に出す。shortcut: 1行の欄（検索・機能検索など）は OS 任せ。
    // mutants: untested — GPUI の窓口（位置は caret_ui でテスト済み）
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.line_input().is_some() {
            return None;
        }
        self.ime_bounds(range.start)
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
