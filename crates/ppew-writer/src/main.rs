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
mod load_guard;
mod markdown_save;
mod marks;
mod notices;
mod open_files;
mod outline;
mod outline_drag;
mod page_view;
mod pdf_export;
mod reader_mode;
mod recent;
mod review_ui;
mod revisions_ui;
mod run_style_ui;
mod screen;
mod screen_text;
mod sections_ui;
mod styles_ui;
mod table_ui;
mod text_input;
mod toc_ui;
mod toolbar_state;
mod ui_layout;

use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    App, Bounds, ClipboardItem, Context, EntityInputHandler, ExternalPaths, FocusHandle,
    KeyDownEvent, PathPromptOptions, Pixels, ScrollHandle, UTF16Selection, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, size,
};
use ppew_core::layout::FontSystem;
use ppew_ui::canvas::paint::{FontRegistry, PreparedSlide};
use ppew_ui::{button, notice, panel, shell, theme};
use ppew_wml::edit::Pos;

use autosave::Autosave;
use command_palette::{Command, Ctx, OpenPalette, PaletteKey};
use external_change::Choice;
use notices::Notices;
use reader_mode::ReaderMode;
use screen_text::FocusKey;

use outline::{Heading, headings};
use page_view::PageView;
use screen::Menu;
use styles_ui::ListKind;
use text_input::{ALIGN_ITEMS, EFFECT_ITEMS, Effect, Key, TextInput};
use toolbar_state::SelState;
use ui_layout::SideTab;

const DEFAULT_SIZE: (f32, f32) = (1280., 800.);

/// 表のセルを選んでいて、本文を変える操作を断ったときの一言。
const CELL_LOCKED: &str = "表のセルを選んでいます（本文に戻るには Esc）";

/// 開いている文書。ページの描画準備は1ページ目から、1フレームに1ページずつ（入力を止めない）。
struct Open {
    save: Autosave,
    notices: Notices,
    /// 通知バーの「閉じる」で隠した。
    notices_hidden: bool,
    /// 保存・書き出しの結果の一言。
    message: Option<String>,
    headings: Vec<Heading>,
    /// 余白の印を付ける物の紙の上の場所（紙の順）。
    anchors: Vec<marks::Anchor>,
    view: PageView,
    prepared: Vec<Option<Arc<PreparedSlide>>>,
    input: TextInput,
    /// `view` を作ったときの `input.rev`。
    shown_rev: u64,
    shown_view: ppew_wml::revisions::RevisionView,
    /// 毎フレーム全文を数えないための、文書が変わったときの集計。
    info: DocInfo,
    /// 道具バーと右の欄の状態。文書か選択が変わったときだけ作り直す。
    sel: SelState,
    sel_key: Option<(u64, Pos, Pos)>,
    /// 紙の上で表のセルを選んでいる（表の本文の番号）。本文のキャレットもその表に置く。
    cell: Option<usize>,
    /// 選んでいる表のセル。
    table_sel: table_ui::TableSel,
}

/// 文書全体から数えるもの。
#[derive(Default)]
struct DocInfo {
    chars: usize,
    revisions: usize,
}

impl DocInfo {
    fn new(doc: &ppew_wml::model::Document) -> Self {
        Self {
            chars: screen_text::char_count(doc),
            revisions: ppew_wml::revisions::list(doc).len(),
        }
    }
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
            anchors: anchors(doc, &view, ppew_wml::revisions::RevisionView::AllMarkup),
            prepared: vec![None; view.page_count()],
            view,
            shown_rev: input.rev,
            shown_view: ppew_wml::revisions::RevisionView::AllMarkup,
            info: DocInfo::new(doc),
            sel: SelState::default(),
            sel_key: None,
            cell: None,
            table_sel: table_ui::TableSel::default(),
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
        self.info = DocInfo::new(doc);
        self.anchors = anchors(doc, &self.view, rev_view);
        self.prepared = vec![None; self.view.page_count()];
        self.shown_rev = self.input.rev;
        self.shown_view = rev_view;
    }

    fn sync_sel(&mut self) {
        let (from, to) = self.input.selection();
        let key = (self.input.rev, from, to);
        if self.sel_key != Some(key) {
            self.sel = toolbar_state::compute(&self.input);
            self.sel_key = Some(key);
        }
    }
}

/// 印を付ける物の紙の上の場所。場所が分からない物（範囲の無いコメント・表の中など）も、
/// そのページの上端に置く（落とすと操作できない）。
fn anchors(
    doc: &ppew_wml::model::Document,
    view: &PageView,
    rev_view: ppew_wml::revisions::RevisionView,
) -> Vec<marks::Anchor> {
    let map = view.caret_map(doc);
    let mut out: Vec<_> = marks::targets(doc, rev_view)
        .into_iter()
        .map(|t| {
            let caret = t.block.and_then(|block| {
                map.caret(Pos {
                    block,
                    offset: t.offset,
                })
            });
            let (page, y) = caret.map_or_else(
                || {
                    let block = t.block.map_or(0, |b| outline::page_block(doc, b));
                    let page = view.page_of_block(block).unwrap_or(0);
                    let cell = view
                        .cells(page)
                        .into_iter()
                        .find(|c| Some(c.block) == t.block);
                    (page, cell.map_or(72.0, |c| c.rect.y))
                },
                |(page, r)| (page, r.y),
            );
            marks::Anchor {
                item: t.item,
                resolved: t.resolved,
                page,
                y,
            }
        })
        .collect();
    marks::sort(&mut out);
    out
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
    /// 右の欄（閉じていれば `None`）。
    side: Option<SideTab>,
    /// 開いているプルダウンと、その焦点。
    menu: Option<Menu>,
    over: FocusHandle,
    /// 利用者が決めた拡大率（%）。`None` は幅に合わせる。
    zoom: Option<u32>,
    /// いま紙を描く倍率（`update_layout` が決める）。
    page_scale: f32,
    /// この描画で倍率か列の数が変わった（前の描画の紙の位置は使えない）。
    relayout: bool,
    /// 編集中の見開き表示。
    spread: bool,
    /// 前の描画の列の数。
    shown_columns: usize,
    /// 題名の帯を押している（動かしたら窓の移動を始める）。
    moving: bool,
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
    /// 右パネルで選んでいる画像のラン・セクション。
    image_run: Option<usize>,
    section: usize,
    /// 余白の吹き出し（変更履歴・コメント・脚注）を出すか、変更履歴の表示の種類、解決済みコメントを出すか。
    margin_open: bool,
    rev_view: ppew_wml::revisions::RevisionView,
    show_resolved: bool,
    /// .md にすると消える書式の確認中（一覧と、確認の後にすること）。
    md_ask: Option<(Vec<String>, MdTarget)>,
    /// 「保存する」と答えた失う書式の一覧（同じ内容のあいだは聞かない）。
    md_confirmed: Vec<String>,
    /// 次の描画で、開いた吹き出しの印までスクロールする。
    follow_mark: bool,
    /// 次の描画で、焦点を重ねて出した物（`over`）へ移す。
    focus_over: bool,
    /// 変更履歴の作成者名（この起動の間だけ。空なら既定）。
    author: String,
    /// 閉じる前の問いを出している間（二重に出さない）。
    closing: bool,
    /// 「保存せずに閉じる」を選んだ（終了の直前にも書かない）。
    discarded: bool,
}

/// .md の確認の後にすること。
enum MdTarget {
    /// 保存（`Some` は別名で保存の行き先）。
    Save(Option<PathBuf>),
    /// 写しの書き出し。
    Export(PathBuf),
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
            .bg(theme::WRITER.tint)
            .text_xs()
            .text_color(theme::TEXT)
            .child(self.1.clone())
    }
}

impl WriterApp {
    fn new(cx: &mut Context<Self>, blank: bool, path: Option<PathBuf>) -> Self {
        let panels = ui_layout::load();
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
            follow_mark: false,
            focus_over: false,
            author: String::new(),
            closing: false,
            discarded: false,
            image_run: None,
            section: 0,
            need_focus: true,
            focus: cx.focus_handle(),
            recent: recent::load(),
            error: None,
            outline_open: panels.outline,
            side: panels.side,
            menu: None,
            over: cx.focus_handle(),
            zoom: None,
            page_scale: 1.0,
            relayout: false,
            spread: false,
            shown_columns: 1,
            moving: false,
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
                    self.menu = None;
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
            self.md_ask = Some((l, MdTarget::Save(target)));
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
                MdTarget::Save(Some(p)) => self.save_to(p, cx),
                MdTarget::Save(None) => self.save(window, cx),
                MdTarget::Export(p) => self.export_to(p, cx),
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

    /// 写しを書き出す（いまの文書の保存先は変えない）。.md で消える書式があれば先に聞く。
    fn export_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_mut() else {
            return;
        };
        if let Some(l) = markdown_save::needs_confirm(
            Some(&path),
            o.input.editor().document(),
            &self.md_confirmed,
        ) {
            self.md_ask = Some((l, MdTarget::Export(path)));
        } else {
            o.message = o.save.export_copy(&path, o.input.editor()).err();
        }
        cx.notify();
    }

    // mutants: untested — 保存先の選択画面の結果を export_to に渡すだけ（書き出しは export_copy でテスト済み）
    fn export_as(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some((_, ext))) = (self.open.as_ref(), command_palette::EXPORT_ITEMS.get(i))
        else {
            return;
        };
        let name = export_name(o.save.path(), ext);
        let rx = cx.prompt_for_new_path(&home_dir(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut path))) = rx.await {
                let typed = path.clone();
                path = with_export_ext(path, ext);
                let _ = this.update(cx, |v, cx| {
                    // 名前を足した先は、選択画面の上書き確認を通っていない。
                    if path != typed && path.exists() {
                        if let Some(o) = v.open.as_mut() {
                            o.message = Some(format!(
                                "同じ名前のファイルがあるので書き出しませんでした（.{ext} まで入れて選んでください）"
                            ));
                        }
                        cx.notify();
                    } else {
                        v.export_to(path, cx);
                    }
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

    /// 文書を変える操作を1つ行い、組み直しを頼む。表のセルを選んでいる間は断る。
    fn act(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut TextInput)) {
        self.act_on(false, cx, f);
    }

    /// セルを選んでいても行う操作（表の操作・元に戻す・欄の決定）。
    fn act_in_cell(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut TextInput)) {
        self.act_on(true, cx, f);
    }

    fn act_on(&mut self, in_cell: bool, cx: &mut Context<Self>, f: impl FnOnce(&mut TextInput)) {
        // 閲覧モードでは文書を変えない（自動保存の印も付かない）。
        if self.reader.on {
            return;
        }
        if let Some(o) = self.open.as_mut() {
            let before = (o.input.head(), o.input.rev);
            if !o.apply(in_cell, f) {
                cx.notify();
                return;
            }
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
        // プルダウンが開いている間の ⌘Z などは捨てる（Esc・Tab・↑↓はメニューが受ける）。
        if self.menu.is_some() {
            if m.secondary(cx) {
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
        if plain
            && self.focus.is_focused(window)
            && self.line_input().is_none()
            && self.cell_key(key, shift, cx)
        {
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
                "z" if shift => self.act_in_cell(cx, TextInput::redo),
                "z" => self.act_in_cell(cx, TextInput::undo),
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
        if plain && self.prompt_key(key, shift, cx) {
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
        if let Err(why) = command_palette::available(c, &self.ctx()) {
            if let Some(o) = self.open.as_mut() {
                o.input.notice = Some(why.to_string());
                cx.notify();
            }
            return;
        }
        match c {
            Command::New => open_window(cx, true, None),
            Command::Open => self.prompt_open(window, cx),
            Command::Save => self.save(window, cx),
            Command::SaveAs => self.save_as(window, cx),
            Command::ExportPdf => self.export_pdf(window, cx),
            Command::Undo => self.act_in_cell(cx, TextInput::undo),
            Command::Redo => self.act_in_cell(cx, TextInput::redo),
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
            Command::ToggleOutline => {
                self.outline_open = !self.outline_open;
                self.save_panels();
            }
            Command::ToggleRight => {
                self.side = match self.side {
                    Some(_) => None,
                    None => Some(SideTab::Para),
                };
                self.save_panels();
            }
            Command::Export(i) => self.export_as(i, window, cx),
            Command::List(i) => self.run_list(i, cx),
            Command::Para(i) => {
                if let Some(p) = command_palette::para_of(i) {
                    self.act(cx, |t| t.set_para(p));
                }
            }
            Command::ReaderMode => {
                self.reader.toggle();
                if let Some(o) = self.open.as_mut()
                    && o.cell.take().is_some()
                {
                    o.leave_table();
                }
                // 開いていた欄がキーを奪わないように閉じる。
                self.find = None;
                self.prompt = None;
                self.menu = None;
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
                self.side = Some(SideTab::Page);
                self.save_panels();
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

    /// 箇条書き・番号（`command_palette::LIST_ITEMS` の番号）。
    fn run_list(&mut self, i: usize, cx: &mut Context<Self>) {
        self.act(cx, |t| {
            t.edit_selection(|e, a, b| match i {
                0 => styles_ui::toggle_list(e, a, b, ListKind::Bullet),
                1 => styles_ui::toggle_list(e, a, b, ListKind::Number),
                2 => e.remove_list(a, b),
                3 => e.shift_list_level(a, b, 1),
                _ => e.shift_list_level(a, b, -1),
            });
        });
    }

    fn sel_state(&self) -> SelState {
        self.open
            .as_ref()
            .map(|o| o.sel.clone())
            .unwrap_or_default()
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
            self.scroll.scroll_to_item(page / self.columns());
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
            .flex_1()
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
}

impl Render for WriterApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.need_focus {
            window.focus(&self.focus, cx);
            self.need_focus = false;
        }
        self.prepare_next_page(window, cx);
        if let Some(o) = self.open.as_mut() {
            o.sync_sel();
        }
        // 倍率は追従（`follow_caret`）より先に決める。
        self.update_layout(f32::from(window.viewport_size().width));
        self.follow_caret(window);
        self.sync_marks(window, cx);
        if std::mem::take(&mut self.focus_over) {
            window.focus(&self.over, cx);
        }
        let root = div()
            .size_full()
            // ファイルを落とすと開く。2つ目以降は別のウィンドウで。
            .on_drop(cx.listener(|v, dropped: &ExternalPaths, _, cx| {
                let mut paths = dropped.paths().iter().cloned();
                if let Some(first) = paths.next() {
                    v.open_path(first, cx);
                }
                paths.for_each(|p| open_window(cx, false, Some(p)));
            }));
        if self.open.is_some() {
            root.child(self.editor(window, cx))
        } else {
            root.child(
                shell::root()
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::key_down))
                    .child(self.title_bar(cx))
                    .child(self.start_screen(cx)),
            )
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
            // Windows は帯の右上のボタンを自分で描く必要があるので、まだ OS の題名の帯のまま。
            titlebar: Some(if cfg!(windows) {
                gpui::TitlebarOptions {
                    title: Some("PPEW Writer".into()),
                    ..Default::default()
                }
            } else {
                shell::titlebar_options("PPEW Writer")
            }),
            // 題名の帯の移動は自分で始める（AppKit に任せると帯のボタンの反応が遅れる。macOS 27）。
            app_owns_titlebar_drag: true,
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

/// 書き出しの初めの名前。開いている文書と同じ形式なら、上書きにならないよう「のコピー」を付ける。
fn export_name(current: Option<&std::path::Path>, ext: &str) -> String {
    let stem = current
        .and_then(std::path::Path::file_stem)
        .map_or_else(|| "無題".into(), |s| s.to_string_lossy().into_owned());
    let same = current
        .and_then(std::path::Path::extension)
        .is_some_and(|e| e.eq_ignore_ascii_case(ext));
    let copy = if same { " のコピー" } else { "" };
    format!("{stem}{copy}.{ext}")
}

/// 選んだ形式の拡張子にそろえる。違う拡張子（「議事録 12.22」など）は消さずに後ろへ足す。
fn with_export_ext(path: PathBuf, ext: &str) -> PathBuf {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(format!(".{ext}"));
    PathBuf::from(name)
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
        if self.open.as_ref().is_some_and(|o| o.cell.is_some()) {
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
        // セルを選んでいれば、セルの文字の欄を開いてそこへ入れる（`range` は本文の位置なので使わない）。
        if self.open.as_ref().is_some_and(|o| o.cell.is_some()) {
            if !text.is_empty() {
                self.open_cell_prompt(cx);
                if let Some(l) = self.line_input() {
                    l.replace(None, text);
                    self.line_changed(cx);
                }
            }
            return;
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
        if self.open.as_ref().is_some_and(|o| o.cell.is_some()) {
            if !text.is_empty() {
                self.open_cell_prompt(cx);
                if let Some(l) = self.line_input() {
                    l.set_marked(None, text);
                    self.line_changed(cx);
                }
            }
            return;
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

#[cfg(test)]
mod tests {
    use super::{export_name, with_export_ext};
    use std::path::{Path, PathBuf};

    #[test]
    fn export_keeps_the_chosen_format() {
        let ext = |p: &str| with_export_ext(PathBuf::from(p), "md");
        assert_eq!(ext("/a/x.MD"), PathBuf::from("/a/x.MD"));
        assert_eq!(ext("/a/議事録 12.22"), PathBuf::from("/a/議事録 12.22.md"));
        assert_eq!(ext("/a/x"), PathBuf::from("/a/x.md"));
    }

    #[test]
    fn export_name_never_offers_the_open_file() {
        let p = Path::new("/a/b.DOCX");
        assert_eq!(export_name(Some(p), "docx"), "b のコピー.docx");
        assert_eq!(export_name(Some(p), "md"), "b.md");
        assert_eq!(export_name(None, "txt"), "無題.txt");
    }
}
