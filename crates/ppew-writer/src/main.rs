//! PPEW Writer の入口。起動画面・編集画面の骨組み・ページ表示・見出し一覧（配線だけ。決まりは各モジュール）。
#![cfg_attr(test, allow(clippy::disallowed_methods))]
// 配布版を Windows でダブルクリックしたとき、黒いコンソール窓を出さない。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autosave;
mod caret_ui;
mod close_ui;
mod command_palette;
mod comments_ui;
mod drafts;
mod edit_ui;
mod external_change;
mod find_replace;
#[cfg(test)]
mod flow_tests;
mod footnotes_ui;
mod form_ui;
mod image_ui;
#[cfg(test)]
mod keep_tests;
mod linked_ui;
mod load_guard;
mod markdown_save;
mod marks;
mod nav;
mod notices;
mod open_files;
mod outline;
mod outline_drag;
mod page_view;
mod pdf_export;
mod png_export;
mod preflight_ui;
mod reader_mode;
mod recent;
mod review_ui;
mod revisions_ui;
mod run_style_ui;
mod screen;
mod screen_text;
mod sections_ui;
mod source_ui;
mod styles_ui;
mod table_ui;
#[cfg(test)]
#[path = "../../ppew-ui/testkit/window.rs"]
mod testkit;
mod text_input;
mod tidy_ui;
mod toc_ui;
mod toolbar_state;
mod ui_layout;
mod value_ui;
mod version_diff;
mod versions_ui;
#[cfg(test)]
mod window_tests;

use ppew_ui::files::Existing;
use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    App, Bounds, ClipboardItem, Context, Entity, EntityInputHandler, ExternalPaths, FocusHandle,
    KeyDownEvent, PathPromptOptions, Pixels, Point, ScrollHandle, UTF16Selection, Window,
    WindowBounds, WindowHandle, WindowOptions, div, point, prelude::*, px, size,
};
use ppew_core::layout::FontSystem;
use ppew_ui::canvas::paint::{FontRegistry, PreparedSlide, prepare_fonts};
use ppew_ui::print;
use ppew_ui::{shell, theme};
use ppew_wml::cell_edit::CellAt;
use ppew_wml::edit::Pos;
use ppew_wml::model::Run;

use autosave::Autosave;
use command_palette::{Command, Ctx, OpenPalette, PaletteKey};
use external_change::Choice;
use notices::Notices;
use ppew_ui::quick::{self, Quick};
use reader_mode::ReaderMode;
use screen_text::{FocusKey, LineCombo};

use outline::{Heading, headings};
use page_view::{PX_PER_PT, PageView};
use screen::Menu;
use styles_ui::ListKind;
use text_input::{ALIGN_ITEMS, EFFECT_ITEMS, Effect, Key, TextInput};
use toolbar_state::SelState;
use ui_layout::SideTab;

const DEFAULT_SIZE: (f32, f32) = (1280., 800.);

const MSG_EXPORTING: &str = "PDF を作っています…";

/// ファイルの選択画面の結果。画面を出せなかったときは理由を `error`（上の帯）に入れる
/// （黙ると、保存・書き出しを押しても何も起きないように見える）。
fn picked<T, E: std::fmt::Display, C>(
    got: Result<Result<Option<T>, E>, C>,
    error: &mut Option<String>,
) -> Option<T> {
    match got {
        Ok(Ok(chosen)) => chosen,
        Ok(Err(e)) => {
            *error = Some(format!("ファイルの選択画面を出せませんでした: {e}"));
            None
        }
        Err(_) => None,
    }
}

/// 開いている文書。ページの描画準備は見えているページの周りだけ（`prepare_pages`）。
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
    sel_key: Option<SelKey>,
    /// 検索の一致の場所。
    hits: caret_ui::HitRects,
    /// 上下の移動で保つ x（その移動で着いた位置のときだけ使う）。
    goal: Option<(Pos, f32)>,
    /// 本文にあるつながった数字と、直前に比べて古かったもの（UX-03）。
    links: Vec<linked_ui::Row>,
    stale: Option<Vec<ppew_wml::linked::Stale>>,
    /// 「見出しを整える」の候補の一覧。
    tidy: Option<tidy_ui::Tidy>,
    /// 「出す前の点検」の結果（UX-02）。
    preflight: Option<preflight_ui::Preflight>,
}

/// `sel` を作ったときの文書・キャレットと、次に打つ文字の書式。
type SelKey = ((u64, Option<CellAt>, Pos, Pos), Option<Run>);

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
    fn new(mut save: Autosave, notices: Notices, mut input: TextInput) -> Self {
        let links = save.linked.items(input.editor().document());
        input.check = save.save_check(input.editor());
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
            hits: caret_ui::HitRects::default(),
            goal: None,
            links,
            stale: None,
            tidy: None,
            preflight: None,
            input,
        }
    }

    /// 文書が変わっていたらページと見出しを組み直す。shortcut: 行に分けるのは変わった段落だけだが、
    /// ページ割りは同じ場で全部やり直す。長い文書で 16ms を超えたら、後ろのページを裏に回す（AC-029）。
    fn refresh(&mut self, rev_view: ppew_wml::revisions::RevisionView) {
        if self.shown_rev == self.input.rev && self.shown_view == rev_view {
            return;
        }
        let doc = self.input.editor().document();
        self.view.rebuild(doc, rev_view);
        self.headings = headings(doc);
        self.links = self.save.linked.items(doc);
        self.info = DocInfo::new(doc);
        self.anchors = anchors(doc, &self.view, rev_view);
        // shortcut: 欄を開いている間は編集のたびに全部を調べ直す。長い文書で重ければ「調べ直す」にする。
        if let Some(p) = &mut self.preflight {
            p.found = ppew_wml::check::check(doc, self.save.package(), &p.fonts);
        }
        self.prepared = vec![None; self.view.page_count()];
        self.shown_rev = self.input.rev;
        self.shown_view = rev_view;
    }

    fn sync_sel(&mut self) {
        let (from, to) = self.input.selection();
        let key = (self.input.rev, self.input.cell(), from, to);
        let key = (key, self.input.pending().cloned());
        if self.sel_key.as_ref() != Some(&key) {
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
    /// 起動画面に出す、戻せる控え。
    drafts: Vec<(PathBuf, u128)>,
    error: Option<String>,
    outline_open: bool,
    /// 右の欄（閉じていれば `None`）。
    side: Option<SideTab>,
    /// 開いているプルダウンと、その焦点。
    menu: Option<Menu>,
    over: FocusHandle,
    /// 右クリックした所のリンク（開くときに確認する）。
    context_link: Option<String>,
    /// 長いプルダウン（スタイル）の行の焦点・スクロール・前の描画で焦点のあった行。
    menu_rows: Vec<FocusHandle>,
    menu_list: ScrollHandle,
    menu_row_at: Option<usize>,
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
    /// 読み込み中のファイル（同じ物を二つの窓で開かない）。
    loading_path: Option<PathBuf>,
    /// 描いたページの画面上の位置（クリックの位置決め）と、ドラッグで選択中か。
    page_bounds: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    dragging: bool,
    /// 掴んでいる画像。離した所へ動かす。
    image_drag: Option<caret_ui::ImageDrag>,
    /// 前の描画で表・画像の帯が出ていた。
    object_bar_shown: bool,
    /// 次の描画でキャレットまでスクロールする。
    follow: bool,
    /// 閲覧モード（WR-M3-10）。
    reader: ReaderMode,
    /// コマンド検索（⌘K）。開いている間だけ。
    palette: Option<OpenPalette>,
    /// ⌘K の行き先を試している間の、元の表示の位置と見せているページ（UX-04）。
    preview: Option<(Point<Pixels>, usize)>,
    /// 文書内の検索・置換の欄（⌘F・⌘H）。
    find: Option<find_replace::FindBar>,
    /// ヘッダー・フッター・表のセルの文字を入れる欄。
    prompt: Option<sections_ui::Prompt>,
    /// 右パネルで選んでいる画像のラン・セクション。
    image_run: Option<usize>,
    section: usize,
    /// 画像の大きさを数値で入れるとき、縦横の比を保つか。
    keep_ratio: bool,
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
    /// 閉じる前の問い（中身は保存できない理由）。
    close_ask: Option<Option<String>>,
    /// 外での変更の3択・通知の全文のダイアログを開いているか。
    show_external: bool,
    show_notices: bool,
    /// 前の描画でダイアログを出していた（閉じたら焦点を本文へ戻す）。
    dialog_shown: bool,
    /// 「保存せずに閉じる」を選んだ（終了の直前にも書かない）。
    discarded: bool,
    /// 「前の版をのぞく」の画面。
    versions: Option<versions_ui::Versions>,
    /// 次に開き終わった文書の下の帯に出す一言。
    after_load: Option<&'static str>,
    /// 左に置いた資料（UX-12）。
    source: source_ui::Source,
}

/// .md の確認の後にすること。
enum MdTarget {
    /// 保存（`Some` は別名で保存の行き先）。
    Save(Option<PathBuf>),
    /// 写しの書き出し。
    Export(PathBuf),
    /// 外で変わったファイルの上書き。
    Overwrite,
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
            loading_path: None,
            page_bounds: Rc::default(),
            dragging: false,
            image_drag: None,
            object_bar_shown: false,
            follow: false,
            reader: ReaderMode::default(),
            palette: None,
            preview: None,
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
            close_ask: None,
            show_external: false,
            show_notices: false,
            dialog_shown: false,
            discarded: false,
            versions: None,
            after_load: None,
            image_run: None,
            section: 0,
            keep_ratio: true,
            need_focus: true,
            focus: cx.focus_handle(),
            recent: recent::load(),
            drafts: drafts::list(),
            error: None,
            outline_open: panels.outline,
            source: Default::default(),
            side: panels.side,
            menu: None,
            context_link: None,
            over: cx.focus_handle(),
            menu_rows: vec![],
            menu_list: ScrollHandle::new(),
            menu_row_at: None,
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
        let mut changed = false;
        if let Some(r) = o.save.collect() {
            o.message = r.err();
            changed = true;
        }
        changed |= o.save.poll();
        let md_ok = markdown_save::needs_confirm(
            o.save.path(),
            o.input.editor().document(),
            &self.md_confirmed,
        )
        .is_none();
        let auto_ok = screen_text::autosave_allowed(self.reader.on, md_ok);
        // 本体に書けない間は控えに残す。
        if o.save.draft_due(o.input.rev, Instant::now(), auto_ok) {
            o.message = o.save.write_draft(o.input.editor(), o.input.rev).err();
            changed = true;
        }
        if auto_ok && o.save.due(o.input.rev, Instant::now()) {
            o.message = o.save.autosave(o.input.editor(), o.input.rev).err();
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// 別の文書を開く。いまの文書は置き換えない（`open_document`）。
    fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let here = cx.weak_entity();
        // ほかの窓を調べるので、この窓の操作が終わってから。
        cx.defer(move |cx| open_document(cx, path, here.upgrade()));
    }

    /// `path` をこの窓が開いている（読み込み中も含む）。
    fn holds(&self, path: &std::path::Path) -> bool {
        let same = |p: &std::path::Path| p == path || autosave::same_file(p, path);
        self.loading_path.as_deref().is_some_and(same)
            || self
                .open
                .as_ref()
                .is_some_and(|o| o.save.path().is_some_and(same))
    }

    /// 起動画面か、何も書いていない新しい文書（ここには別の文書を読み込んでよい）。
    fn unused(&self) -> bool {
        !self.loading
            && self
                .open
                .as_ref()
                .is_none_or(|o| o.save.path().is_none() && !o.save.dirty(o.input.rev))
    }

    /// 裏で読み、終わったら差し替える。
    // mutants: untested — 裏の読み込みと画面の差し替えの配線（読み込みは load_guard と autosave でテスト済み）
    fn load(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.pending_open = None;
        self.error = None;
        self.loading = true;
        self.loading_path = Some(path.clone());
        self.load_seq += 1;
        let seq = self.load_seq;
        let rev = self.open.as_ref().map(|o| o.input.rev);
        let ts = cx.text_system().clone();
        cx.spawn(async move |this, cx| {
            let p = path.clone();
            let read = cx
                .background_executor()
                .spawn(async move {
                    let read = read_document(p);
                    // フォント名の一覧がまだなら、UI スレッドではなくここで待つ。
                    prepare_fonts(&ts);
                    read
                })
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
        self.loading_path = None;
        match read {
            Ok(open) => {
                // 読んでいる間に打った分は捨てない。もう一度聞く。
                let edited = self.open.as_ref().is_some_and(|o| {
                    Some(o.input.rev) != rev_at_start && o.save.dirty(o.input.rev)
                });
                if edited {
                    self.pending_open = Some(path);
                } else {
                    // 控えは名前の無い書類なので、最近使った一覧には足さない。
                    if !drafts::is_draft(&path) {
                        recent::record(&path);
                        self.recent = recent::load();
                    }
                    // 前の書類を捨てて開いた（聞いた後だけここに来る）。
                    if let Some(o) = self.open.as_mut() {
                        o.save.discard_draft();
                    }
                    // 前の文書の保存の確認は持ち越さない。
                    self.md_ask = None;
                    self.md_confirmed.clear();
                    self.menu = None;
                    self.show_external = false;
                    self.show_notices = false;
                    // 前の文書の位置を持つ欄も閉じる。
                    self.find = None;
                    self.prompt = None;
                    self.section = 0;
                    self.preview = None;
                    self.open = Some(open);
                    // 開いた時から記録中なら、設定の作成者名で記録する。
                    let author = self.author_name();
                    if let Some(o) = self.open.as_mut().filter(|o| o.input.is_tracking()) {
                        o.input.set_tracking(Some(&author));
                    }
                    self.need_focus = true;
                    // 前の文書の版の画面は持ち越さない。
                    self.versions = None;
                    if let (Some(note), Some(o)) = (self.after_load.take(), self.open.as_mut()) {
                        o.input.notice = Some(note.into());
                    }
                }
            }
            Err(e) => {
                self.after_load = None;
                self.error = Some(e);
            }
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
            let got = rx.await;
            let _ = this.update(cx, |v, cx| {
                if let Some(path) = picked(got, &mut v.error).and_then(|p| p.into_iter().next()) {
                    v.open_path(path, cx);
                }
                cx.notify();
            });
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
            let got = rx.await;
            let _ = this.update_in(cx, |v, window, cx| {
                cx.notify();
                let Some(path) = picked(got, &mut v.error) else {
                    return;
                };
                let Some(o) = v.open.as_mut() else {
                    return;
                };
                let macros = o.input.editor().document().has_macros;
                match autosave::save_as_target(path, macros, autosave::backup_dir().as_deref()) {
                    Ok(path) => v.save_to(path, cx),
                    Err(e) => o.message = Some(e),
                }
                if close && v.open.as_ref().is_some_and(|o| !o.save.dirty(o.input.rev)) {
                    window.remove_window();
                }
            });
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
                MdTarget::Overwrite => self.overwrite(cx),
            }
        }
    }

    // mutants: untested — 保存先の選択画面の結果を pdf_export::export_snapshot に渡すだけ（書き出しは pdf_export でテスト済み）
    fn export_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_ref() else {
            return;
        };
        let name = pdf_export::default_name(o.save.path());
        let rx = cx.prompt_for_new_path(&home_dir(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let got = rx.await;
            let _ = this.update(cx, |v, cx| {
                cx.notify();
                let Some(typed) = picked(got, &mut v.error) else {
                    return;
                };
                let path = ppew_ui::files::pdf_path(&typed);
                let Some(o) = v.open.as_mut() else {
                    return;
                };
                if ppew_ui::files::renamed_onto_existing(&typed, &path) {
                    o.message = Some(ppew_ui::files::msg_renamed_exists(&path));
                    return;
                }
                if let Some(why) = o.save.export_refusal(&path) {
                    o.message = Some(why.into());
                    return;
                }
                o.message = None;
                o.input.notice = Some(MSG_EXPORTING.into());
                let doc = o.input.editor().document().clone();
                let view = o.view.revision_view();
                cx.spawn(async move |this, cx| {
                    let to = path.clone();
                    let done = cx
                        .background_spawn(async move {
                            autosave::keep_before_overwrite(
                                autosave::backup_dir().as_deref(),
                                &to,
                                "writer",
                                "pdf",
                            )?;
                            pdf_export::export_snapshot(&doc, view, &to, Existing::BackedUp)
                        })
                        .await;
                    let _ = this.update(cx, |v, cx| {
                        if let Some(o) = v.open.as_mut() {
                            match done {
                                Ok(()) => o.input.notice = Some(screen_text::exported(&path)),
                                Err(e) => o.message = Some(e),
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            });
        })
        .detach();
    }

    // mutants: untested — 閲覧ソフトを起こす配線（書き出しは pdf_export、開き方は ppew_ui::print でテスト済み）
    fn print(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_mut() else {
            return;
        };
        cx.notify();
        let name = pdf_export::default_name(o.save.path());
        o.input.notice = Some(MSG_EXPORTING.into());
        let doc = o.input.editor().document().clone();
        let view = o.view.revision_view();
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_spawn(async move {
                    let path = print::temp_pdf(name.trim_end_matches(".pdf"))?;
                    pdf_export::export_snapshot(&doc, view, &path, Existing::Own)?;
                    print::open(&path)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some(o) = v.open.as_mut() {
                    match done {
                        Ok(()) => {
                            o.message = None;
                            o.input.notice = Some(print::MSG_OPENED.into());
                        }
                        Err(e) => o.message = Some(e),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // mutants: untested — 保存先の選択画面の結果を png_export::export に渡すだけ（書き出しは png_export でテスト済み）
    fn export_png(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_ref() else {
            return;
        };
        let name = export_name(o.save.path(), "png");
        let rx = cx.prompt_for_new_path(&home_dir(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(typed))) = rx.await else {
                return;
            };
            let path = with_export_ext(typed.clone(), "png");
            let Ok(Some(lists)) = this.update(cx, |v, cx| {
                let o = v.open.as_mut()?;
                o.input.notice = Some("PNG に書き出しています…".into());
                cx.notify();
                Some(
                    (0..o.view.page_count())
                        .filter_map(|i| o.view.page(i))
                        .collect::<Vec<_>>(),
                )
            }) else {
                return;
            };
            // ページ数だけ時間がかかるので、画面を止めない。
            let done = cx
                .background_spawn(async move { png_export::export(&lists, &path, &typed) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some(o) = v.open.as_mut() {
                    o.input.clear_notice();
                    match done {
                        Ok(files) => {
                            o.message = None;
                            o.input.notice = files.first().map(|f| match files.len() {
                                1 => screen_text::exported(f),
                                n => format!("{} ほか {} 枚", screen_text::exported(f), n - 1),
                            });
                        }
                        Err(e) => o.message = Some(e),
                    }
                }
                cx.notify();
            });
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
            if o.message.is_none() {
                o.input.notice = Some(screen_text::exported(&path));
            }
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
            let got = rx.await;
            let _ = this.update(cx, |v, cx| {
                    cx.notify();
                    let Some(mut path) = picked(got, &mut v.error) else {
                        return;
                    };
                    let typed = path.clone();
                    path = with_export_ext(path, ext);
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
                    // 未保存の編集は、控えに残せたときだけ読み直す。
                    if let Some(o) = self.open.as_mut().filter(|o| o.save.dirty(o.input.rev)) {
                        if let Err(e) = o.save.keep_draft(o.input.editor(), o.input.rev) {
                            o.message = Some(e);
                            return cx.notify();
                        }
                        self.after_load = Some(external_change::KEPT_DRAFT);
                    }
                    self.pending_open = None;
                    self.load(p, cx);
                }
            }
            Choice::Overwrite => self.overwrite(cx),
            Choice::SaveAs => self.save_as(window, cx),
        }
        cx.notify();
    }

    /// 外で変わったファイルを上書きする（.md・.txt で消える物があれば先に聞く）。
    fn overwrite(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_mut() else {
            return;
        };
        let doc = o.input.editor().document();
        if let Some(l) = markdown_save::needs_confirm(o.save.path(), doc, &self.md_confirmed) {
            self.md_ask = Some((l, MdTarget::Overwrite));
        } else {
            o.message = o
                .save
                .accept_overwrite(autosave::backup_dir().as_deref())
                .and_then(|()| o.save.save(o.input.editor(), o.input.rev))
                .err();
        }
        cx.notify();
    }

    /// 文書を変える操作を1つ行い、組み直しを頼む（行き先が本文かセルかは `TextInput` が決める）。
    fn act(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut TextInput)) {
        self.act_linked(cx, |t, _| f(t));
    }

    /// `act` に、つながった数字も渡す（貼る・直す）。
    fn act_linked(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut TextInput, &mut ppew_wml::linked::LinkedNumbers),
    ) {
        // 閲覧モードでは文書を変えない（自動保存の印も付かない）。
        if self.reader.on {
            return;
        }
        if let Some(o) = self.open.as_mut() {
            let at = |t: &TextInput| (t.cell(), t.head());
            let (before, rev) = (at(&o.input), o.input.rev);
            // 前の操作の知らせは残さない。
            o.input.clear_notice();
            f(&mut o.input, &mut o.save.linked);
            // 選択への書式の適用（rev だけ変わる）ではスクロールしない。
            self.follow |=
                at(&o.input) != before || (o.input.rev != rev && !o.input.has_selection());
            o.save.edited(o.input.rev, Instant::now());
            o.refresh(self.rev_view);
            // 文書が変わったら、検索の一致の位置も引き直す（古い位置を置き換えない）。
            if let Some(b) = self.find.as_mut().filter(|_| o.input.rev != rev) {
                b.refresh(o.input.editor(), (o.input.cell(), o.input.selection().0));
            }
            if at(&o.input) != before {
                self.follow_section();
            }
            cx.notify();
        }
    }

    /// 右の欄の「ページ」の相手を、キャレットのあるセクションにする。
    fn follow_section(&mut self) {
        if let Some(o) = self.open.as_ref() {
            let doc = o.input.editor().document();
            self.section = sections_ui::section_at(doc, o.input.body_block());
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
        // ダイアログを開いている間の ⌘Z などは捨てる（Esc・Tab はダイアログが受ける）。
        if self.asking().is_some() {
            if key == "enter" && self.over.is_focused(window) {
                self.ask_enter(window, cx);
            }
            if m.secondary(cx) || key == "enter" {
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
        if self.versions.is_some() {
            return self.versions_key(e, window, cx);
        }
        if command_palette::is_palette_key(key, m.secondary(cx), shift) {
            self.palette = match self.palette {
                Some(_) => None,
                None => {
                    self.recent = recent::load();
                    Some(self.new_palette())
                }
            };
            // 打った文字は本文と同じ経路（IME）で欄に届く。
            window.focus(&self.focus, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        // 1行の欄に打っている間、編集のキーを本文に効かせない（⌘V は欄に入れる）。
        if m.secondary(cx) && self.focus.is_focused(window) && self.line_input().is_some() {
            let combo = screen_text::line_combo(key);
            if combo == LineCombo::SelectAll {
                if let Some(l) = self.line_input() {
                    l.select_all();
                    cx.notify();
                }
                cx.stop_propagation();
                return;
            }
            if combo != LineCombo::Pass {
                self.line_edit(combo, shift, cx);
                cx.stop_propagation();
                return;
            }
        }
        // ボタンの上の Tab は、開いている欄より先に焦点を移す。
        let on_button = !self.focus.is_focused(window);
        if plain && on_button && self.palette.is_none() && self.move_focus(key, shift, window, cx) {
            return;
        }
        // ボタンの上の Enter・Space は、開いている欄に効かせない（押す動作はキーを離した時）。
        if on_button && self.palette.is_none() && matches!(key, "enter" | "space") {
            cx.stop_propagation();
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
        if self.focus.is_focused(window) && self.line_input().is_none() && self.nav_key(key, m, cx)
        {
            cx.stop_propagation();
            return;
        }
        if m.secondary(cx) {
            // 揃え（Word と同じ ⌘L・⌘E・⌘R・⌘J）は、本文に打てる時だけ。
            let on_body = !self.reader.on && self.line_input().is_none();
            if let Some(align) = screen_text::align_combo(key).filter(|_| on_body && !shift) {
                self.act(cx, |t| t.set_align(align));
                cx.stop_propagation();
                return;
            }
            // 改ページ（Word と同じ）。
            if key == "enter" && on_body && !shift && !self.ctx().in_cell {
                self.act(cx, TextInput::break_page);
                cx.stop_propagation();
                return;
            }
            match key {
                "r" if shift => self.run_command(Command::ReaderMode, window, cx),
                "n" => open_window(cx, true, None),
                // 拡大縮小（PDF と同じキー）。0 は 100%。日本語配列の「+」は ";" のキー。
                "=" | "+" | ";" => self.zoom_key(Some(true), cx),
                "-" => self.zoom_key(Some(false), cx),
                "0" => self.zoom_key(None, cx),
                "o" => self.run_command(Command::Open, window, cx),
                "p" if !shift => self.run_command(Command::Print, window, cx),
                "f" => self.run_command(Command::Find, window, cx),
                "h" if !self.reader.on => self.run_command(Command::Replace, window, cx),
                "s" if shift => self.save_as(window, cx),
                "s" => self.save(window, cx),
                "a" => self.act(cx, |t| t.key(Key::SelectAll, false)),
                "z" if shift => self.act(cx, TextInput::redo),
                "z" => self.act(cx, TextInput::undo),
                "y" if !cfg!(target_os = "macos") => self.act(cx, TextInput::redo),
                "b" => self.act(cx, |t| t.toggle(true)),
                "i" => self.act(cx, |t| t.toggle(false)),
                "u" => self.act(cx, |t| t.toggle_effect(Effect::Underline)),
                "c" => self.copy(false, cx),
                "x" => self.copy(true, cx),
                "v" => {
                    self.paste_clipboard(shift, cx);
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
        // 一覧の段落の頭の Tab は、文字を入れずに段を変える。
        if on_body && typing && key == "tab" {
            let mut moved = false;
            self.act(cx, |t| moved = t.tab_list(shift));
            if moved {
                cx.stop_propagation();
                return true;
            }
        }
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
            let typed = p.input.text().to_string();
            match p.key(key, shift, &ctx) {
                None => return !plain,
                Some(PaletteKey::Handled) => {
                    if p.input.text() != typed {
                        self.palette_refresh();
                    }
                }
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
                k @ ("left" | "right" | "home" | "end") => input.move_key(k, shift),
                _ => return false,
            }
            cx.notify();
            return true;
        }
        false
    }

    fn open_reader_find(&mut self) {
        self.reader.find_active = true;
        self.reader.find.select_all();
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
    /// 1行の欄の ⌘C・⌘X・⌘V・⌘Z。
    fn line_edit(&mut self, combo: LineCombo, shift: bool, cx: &mut Context<Self>) {
        let pasted = match combo {
            LineCombo::Paste => cx.read_from_clipboard().and_then(|i| i.text()),
            _ => None,
        };
        let Some(l) = self.line_input() else { return };
        let picked = l.selected_text().map(str::to_string);
        match combo {
            LineCombo::Copy | LineCombo::Cut => {
                let Some(picked) = picked else { return };
                if combo == LineCombo::Cut {
                    l.replace(None, "");
                }
                cx.write_to_clipboard(ClipboardItem::new_string(picked));
            }
            LineCombo::Paste => {
                let Some(t) = pasted else { return };
                l.replace(None, &t);
            }
            LineCombo::Undo if !shift => l.undo(),
            _ => return,
        }
        if combo != LineCombo::Copy {
            self.line_changed(cx);
        }
        cx.notify();
    }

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
        if self.palette.is_some() {
            self.palette_refresh();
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

    /// ⌘K の欄が変わった: 打った文字から作る候補を足して引き直す（UX-04）。
    fn palette_refresh(&mut self) {
        let ctx = self.ctx();
        let (Some(o), Some(p)) = (self.open.as_ref(), self.palette.as_mut()) else {
            // 起動画面は機能の名前だけで引く。
            if let Some(p) = self.palette.as_mut() {
                p.refresh();
            }
            return;
        };
        let q = p.input.text();
        // shortcut: ページをまたぐ段落は始まりのページを指す。行ごとの位置が要るようになったら caret_map で引く。
        let mut hits: Vec<usize> = reader_mode::find_blocks(o.input.editor().document(), q)
            .into_iter()
            .filter_map(|b| o.view.page_of_block(b))
            .collect();
        hits.dedup();
        let (top, bottom) =
            command_palette::quick_entries(q, &ctx, o.view.page_count(), &hits, &self.recent);
        p.refresh_quick(top, bottom);
    }

    /// 選んでいる候補が行き先なら、そのページを見せる。そうでなければ（閉じた後も）元の位置に戻す。
    /// 表示の位置だけで、文書もキャレットも変えない。
    fn palette_preview(&mut self) {
        let target = match self.palette.as_ref().and_then(OpenPalette::chosen) {
            Some(Command::Quick(Quick::Nth(i))) => Some(i),
            _ => None,
        };
        match target {
            Some(page) => {
                let from = self.preview.map_or_else(|| self.scroll.offset(), |p| p.0);
                // 同じページのままなら、ホイールで動かした位置を保つ。
                if self.preview.is_none_or(|p| p.1 != page) {
                    self.scroll.scroll_to_top_of_item(page / self.columns());
                    self.preview = Some((from, page));
                }
            }
            None => {
                if let Some((from, _)) = self.preview.take() {
                    self.scroll.set_offset(from);
                }
            }
        }
    }

    /// 打った文字から作った候補を実行する。
    fn run_quick(&mut self, q: Quick, cx: &mut Context<Self>) {
        match q {
            Quick::Nth(i) => self.scroll.scroll_to_top_of_item(i / self.columns()),
            Quick::Size(s) => {
                // 文書の大きさは半ポイント。
                let choice = run_style_ui::Choice::Size(Some(s / 50));
                self.act(cx, |t| t.set_run_style(&choice));
            }
            Quick::Color(c) => {
                let choice = run_style_ui::Choice::Color(Some(format!("{c:06X}")));
                self.act(cx, |t| t.set_run_style(&choice));
            }
            Quick::Recent(i) => {
                if let Some(path) = self.recent.get(i).cloned() {
                    self.open_path(path, cx);
                }
            }
            Quick::Calc(v) => {
                cx.write_to_clipboard(ClipboardItem::new_string(quick::number(v)));
                if let Some(o) = self.open.as_mut() {
                    let text = quick::grouped(v);
                    o.input.notice = Some(format!("{text} をコピーしました"));
                }
                cx.notify();
            }
            Quick::Cell(..) | Quick::Find => {}
        }
    }

    fn ctx(&self) -> Ctx {
        Ctx {
            has_selection: self.open.as_ref().is_some_and(|o| o.input.has_selection()),
            reader: self.reader.on,
            in_table: self.table_target().is_some(),
            in_cell: self.open.as_ref().is_some_and(|o| o.input.cell().is_some()),
            in_image: self.image_target().is_some(),
            picture: self.picture_target().is_some(),
            picked: self
                .open
                .as_ref()
                .is_some_and(|o| o.input.picked_picture().is_some()),
            linked: self.has_link(),
        }
    }

    /// コマンド検索・道具バーから呼ぶ実行。使えないものは何もしない。
    // mutants: untested — 既存の操作を呼ぶ配線（使えるかは command_palette::available でテスト済み）
    fn run_command(&mut self, c: Command, window: &mut Window, cx: &mut Context<Self>) {
        // 試していた行き先から戻ってから実行する。
        self.palette_preview();
        if let Err(why) = command_palette::available(c, &self.ctx()) {
            if let Some(o) = self.open.as_mut() {
                o.input.notice = Some(why.to_string());
                cx.notify();
            }
            return;
        }
        // 欄を開く操作は、ボタンに焦点があっても打った文字が欄に届くようにする。
        if matches!(
            c,
            Command::Find | Command::Replace | Command::ReaderFind | Command::FindOpt(_)
        ) {
            window.focus(&self.focus, cx);
        }
        match c {
            Command::Quick(q) => self.run_quick(q, cx),
            Command::About => ppew_ui::about::open(&command_palette::ABOUT, cx),
            Command::Mirror => ppew_ui::mirror::open(cx),
            Command::New => open_window(cx, true, None),
            Command::Open => self.prompt_open(window, cx),
            Command::Save => self.save(window, cx),
            Command::SaveAs => self.save_as(window, cx),
            Command::ExportPdf => self.export_pdf(window, cx),
            Command::Print => self.print(cx),
            Command::ExportPng => self.export_png(window, cx),
            Command::Versions => self.open_versions(window, cx),
            Command::PasteLinked => self.paste_linked(cx),
            Command::SourcePane => self.toggle_source(window, cx),
            Command::CheckLinks => self.check_links(cx),
            Command::Preflight => self.open_preflight(cx),
            Command::FillFields => self.open_fields(cx),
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
                self.paste_clipboard(c == Command::PasteText, cx);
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
                if let Some(o) = self.open.as_mut() {
                    o.input.leave_cell();
                    o.input.clear_notice();
                }
                // 開いていた欄がキーを奪わないように閉じる。
                self.find = None;
                self.prompt = None;
                self.menu = None;
            }
            Command::ReaderSpread => self.reader.spread = !self.reader.spread,
            Command::ReaderZoomIn => self.reader.zoom(true),
            Command::ReaderZoomOut => self.reader.zoom(false),
            Command::ReaderFind => self.open_reader_find(),
            Command::Find if self.reader.on => self.open_reader_find(),
            Command::Find => self.open_find(false, cx),
            Command::Replace => self.open_find(true, cx),
            Command::FindOpt(i) => {
                self.open_find(false, cx);
                self.toggle_find_opt(i, cx);
            }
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
            Command::DeleteImage => self.delete_picture(cx),
            Command::Unlink => self.unlink(cx),
            Command::Page(i) => self.run_page(i, cx),
            Command::Field(i) => self.run_field(i, cx),
            Command::StyleDef(i) => self.redefine_style(i, cx),
            Command::Font(_) | Command::Color(_) | Command::Style(_) => self.run_look(c, cx),
            Command::Spread => {
                self.spread = !self.spread;
                self.follow = true;
            }
            Command::KeepRatio => self.keep_ratio = !self.keep_ratio,
            Command::Value(i) => {
                if let Some(f) = self.value_field(i) {
                    self.open_value(f, cx);
                }
            }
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

    fn paste_clipboard(&mut self, plain: bool, cx: &mut Context<Self>) {
        let item = cx.read_from_clipboard();
        let text = item.as_ref().and_then(ClipboardItem::text);
        let meta = item.as_ref().and_then(ClipboardItem::metadata).cloned();
        // 文字が無ければ画像（画面の写しなど）。
        if text.as_deref().is_none_or(str::is_empty) {
            let image = item.into_iter().flat_map(ClipboardItem::into_entries);
            let image = image.into_iter().find_map(|e| match e {
                gpui::ClipboardEntry::Image(i) => Some(i.bytes),
                _ => None,
            });
            if let Some(data) = image {
                self.act(cx, |t| t.paste_image(data));
            }
            return;
        }
        self.act(cx, |t| {
            t.paste_item(text.as_deref(), meta.as_deref(), plain)
        });
    }

    fn copy(&mut self, cut: bool, cx: &mut Context<Self>) {
        let mut out = None;
        self.act(cx, |t| out = if cut { t.cut() } else { t.copy() });
        if let Some(text) = out {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// 見出し一覧を押した: キャレットを見出しの頭へ移し、追って画面に出す。
    fn go_to_heading(&mut self, block: usize, body: usize, cx: &mut Context<Self>) {
        // 閲覧モードはキャレットが無いので、紙を送るだけ。
        if self.reader.on {
            return self.jump_to_heading(block, cx);
        }
        self.act(cx, |t| {
            t.click_in(
                None,
                Pos {
                    block: body,
                    offset: 0,
                },
            )
        });
        self.follow = true;
        // 位置の分からない縦書きは、ページを送る。
        if self.open.as_ref().is_some_and(|o| o.head_caret().is_none()) {
            self.jump_to_heading(block, cx);
        }
        cx.notify();
    }

    /// `block`（`Other` を除いた通し番号）の段落の先頭が、画面の上に来るように送る。
    fn jump_to_heading(&mut self, block: usize, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_ref() else { return };
        let doc = o.input.editor().document();
        let shown = doc.body.iter().enumerate();
        let mut shown = shown.filter(|(_, b)| !matches!(b, ppew_wml::model::Block::Other(_)));
        let at = shown.nth(block).and_then(|(body, _)| {
            o.view.caret_map(doc).caret(Pos {
                block: body,
                offset: 0,
            })
        });
        // 位置の分かる段落は、その行まで。分からなければ（縦書き・表）ページを送る。
        let line = at.and_then(|(page, r)| {
            let b = *self.page_bounds.borrow().get(page)?;
            (b.size.width > px(0.)).then(|| b.origin.y + px(r.y * PX_PER_PT * self.page_scale))
        });
        match line {
            Some(y) => {
                let top = self.scroll.bounds().origin.y + px(24.);
                let offset = self.scroll.offset();
                self.scroll
                    .set_offset(point(offset.x, (offset.y + top - y).min(px(0.))));
            }
            None => {
                let Some(page) = o.view.page_of_block(block) else {
                    return;
                };
                self.scroll.scroll_to_item(page / self.columns());
            }
        }
        cx.notify();
    }

    /// 見えているページ（前の描画の位置と上下に半画面）とキャレットを追う先だけ描画の準備をし、
    /// ほかは手放す（ページ数に比例して打鍵・スクロールが重くならないように）。飛んだ先がまだなら、
    /// 紙の描画が次のコマを頼む。
    fn prepare_pages(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_mut() else { return };
        let caret = self.follow.then(|| o.head_caret()).flatten().map(|c| c.0);
        let view = self.scroll.bounds();
        let near = view.dilate(view.size.height * 0.5);
        let bounds = self.page_bounds.borrow();
        let seen = |i: usize| bounds.get(i).is_some_and(|b| b.intersects(&near));
        // 開いた直後など、位置がまだ分からなければ1ページ目。
        let unknown = !(0..o.prepared.len()).any(seen);
        for (i, slot) in o.prepared.iter_mut().enumerate() {
            if !(seen(i) || caret == Some(i) || (unknown && i == 0)) {
                *slot = None;
            } else if slot.is_none()
                && let Some(list) = o.view.page(i)
            {
                *slot = Some(Arc::new(PreparedSlide::new(
                    list,
                    &mut self.registry,
                    cx.text_system(),
                )));
            }
        }
    }

    /// このウィンドウで新しい文書を始める（起動画面の「新しく作る」）。
    fn new_here(&mut self, cx: &mut Context<Self>) {
        self.open = Some(Open::new(
            Autosave::new_document(),
            Notices::default(),
            TextInput::new_blank(),
        ));
        self.need_focus = true;
        cx.notify();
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
        self.flush_sources();
        self.prepare_pages(cx);
        if let Some(o) = self.open.as_mut() {
            o.sync_sel();
        }
        // 倍率は追従（`follow_caret`）より先に決める。
        self.update_layout(f32::from(window.viewport_size().width));
        self.hold_pages();
        self.follow_caret(window);
        // ⌘K はどこからでも閉じるので、描く前にまとめて合わせる。
        self.palette_preview();
        self.sync_hits(window);
        self.sync_marks(window, cx);
        self.sync_dialog(window, cx);
        self.follow_menu_focus(window);
        if std::mem::take(&mut self.focus_over) {
            window.focus(&self.over, cx);
        }
        let root = div()
            .size_full()
            // 写真は落とした所に入れ、ほかのファイルは開く。
            .on_drop(cx.listener(|v, dropped: &ExternalPaths, window, cx| {
                v.drop_files(dropped.paths(), window.mouse_position(), cx);
            }));
        if let Some(v) = &self.versions {
            let view = self.versions_view(v, window, cx);
            self.prepare_version_page(cx);
            root.child(view)
        } else if self.open.is_some() {
            root.child(self.editor(window, cx))
        } else {
            root.child(
                shell::root()
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::key_down))
                    .child(self.title_bar(cx))
                    .children(self.bars(cx))
                    .child(self.start_view(cx))
                    .children(self.palette_view(cx)),
            )
        }
    }
}

/// 文書を開く。開いている窓があれば前に出し、無ければ `here`（か空いている窓）か新しい窓で読む。
fn open_document(cx: &mut App, path: PathBuf, here: Option<Entity<WriterApp>>) {
    let windows: Vec<WindowHandle<WriterApp>> = cx
        .windows()
        .into_iter()
        .filter_map(|w| w.downcast())
        .collect();
    let found =
        |f: &dyn Fn(&WriterApp) -> bool| windows.iter().find(|w| w.read(cx).is_ok_and(f)).copied();
    if let Some(w) = found(&|v| v.holds(&path)) {
        let _ = w.update(cx, |_, window, _| window.activate_window());
        return;
    }
    if let Some(v) = here {
        if v.read(cx).unused() {
            return v.update(cx, |v, cx| v.load(path, cx));
        }
    } else if let Some(w) = found(&|v| v.unused()) {
        let _ = w.update(cx, |v, window, cx| {
            window.activate_window();
            v.load(path, cx);
        });
        return;
    }
    open_window(cx, false, Some(path));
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
    let mut bounds = Bounds::centered(None, size(px(w), px(h)), cx);
    // 前の窓にぴったり重なると置き換わったように見えるので、少しずつずらす。
    let step = px((cx.windows().len() % 8) as f32 * 24.);
    bounds.origin += gpui::point(step, step);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // Windows は帯の右上のボタンを自分で描く必要があるので、まだ OS の題名の帯のまま。
            // これより狭いと道具バーが切れる。
            window_min_size: Some(size(px(1200.), px(560.))),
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
    ppew_ui::crash::install_panic_hook(recent::app_dir_with(recent::env));
    ppew_wml::pagination::use_system_fonts();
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
                    cx.update(|cx| paths.into_iter().for_each(|p| open_document(cx, p, None)))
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
        let ts = cx.text_system().clone();
        std::thread::spawn(move || prepare_fonts(&ts));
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
            open_document(cx, p, None);
        }
        close_ui::set_app_menus(cx);
        ppew_ui::mirror::start(
            autosave::backup_dir(),
            ppew_ui::theme::WRITER,
            ppew_ui::mirror::opens,
            cx,
        );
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

#[cfg(test)]
mod tests {
    use super::{export_name, picked, with_export_ext};
    use std::path::{Path, PathBuf};

    #[test]
    fn a_dialog_that_cannot_open_is_reported() {
        let mut error = None;
        assert_eq!(picked::<u8, &str, ()>(Ok(Ok(None)), &mut error), None);
        assert_eq!(error, None);
        assert_eq!(
            picked::<u8, &str, ()>(Ok(Err("no portal")), &mut error),
            None
        );
        assert!(error.is_some_and(|e| e.ends_with("no portal")));
    }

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
