//! 1つの資料のウィンドウの中身。起動画面（最近開いたファイルと「開く」）と、
//! 編集画面の骨組み（レイアウト A: 道具バー・スライド一覧・中央・右パネル。SPEC 5章・9章、PLAN M2-T03）。
//!
//! 状態（`Phase`、ページ移動、右パネルの開閉 `ui::layout::RightPanel`）は描画と分けてあり、ウィンドウなしでテストできる。

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    BorderStyle, Bounds, Context, ElementInputHandler, Entity, FocusHandle, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions, Pixels,
    ScrollStrategy, SharedString, Subscription, Task, UniformListScrollHandle, Window, canvas, div,
    point, prelude::*, px, relative, size, uniform_list,
};
use ppew_core::edit::{CellRange, History, Op};
use ppew_core::layout::{FontSystem, layout_slide};
use ppew_core::model::{Presentation, Rect as EmuRect, Slide};
use ppew_core::package::Package;
use ppew_slides::autosave::{self, Autosave};
use ppew_slides::canvas::paint::{
    FontRegistry, MARGIN, PreparedSlide, paint_layer, paint_slide, slide_rect,
};
use ppew_slides::command_palette::InsertCmd;
use ppew_slides::command_palette::{Entry, is_palette_key};
use ppew_slides::comments_panel;
use ppew_slides::external::{Stamp, Watcher};
use ppew_slides::link;
use ppew_slides::open::{Opened, open_first};
use ppew_slides::reader::{self as rd, Mode, Search, WheelPager};
use ppew_slides::selection_transform::{self as st, Align, Gesture, Selection};
use ppew_slides::slide_ops::{self, Effect, Effects, SlideMenu};
use ppew_slides::slideshow::presenter::Presenter;
use ppew_slides::slideshow::view::{Exit, Slideshow};
use ppew_slides::slideshow::{NO_SECOND_SCREEN, Show, audience_display};
use ppew_slides::ui::layout::{self as ly, RightPanel};
use ppew_slides::ui::missing_fonts::MissingFonts;
use ppew_slides::ui::recent;

use crate::theme;
use ppew_ui::button::button;
use ppew_ui::notice;

mod animation;
mod comments;
mod find;
mod line;
mod menus;
mod notes;
mod palette;
mod panel;
mod reading;
mod save;
mod text;

enum Phase {
    /// 起動画面（引数なしで起動、または開けなかった）。開けなかったときは理由を上に出す。
    Start {
        error: Option<String>,
    },
    Loading,
    Ready(Box<Doc>),
}

/// 1枚分の配置済みの絵。編集で中身が変わると `version` を進め、古い絵は新しい絵ができるまで出しておく。
/// 裏の配置の結果は `id` で枠を探す（その間にスライドが足されたり並べ替えられたりしても取り違えない）。
struct Slot {
    id: u64,
    prepared: Option<Arc<PreparedSlide>>,
    version: u64,
    /// `prepared` を作った版と、裏で配置中の版。
    laid: Option<u64>,
    pending: Option<u64>,
}

impl Slot {
    fn new(id: u64) -> Self {
        Self {
            id,
            prepared: None,
            version: 0,
            laid: None,
            pending: None,
        }
    }
}

struct Doc {
    path: PathBuf,
    /// 編集は `history` を通して `Arc::make_mut` で行う（PDF・発表が持っている間は写しができる）。
    presentation: Arc<Presentation>,
    /// 開いた時のパッケージと、読み込み直後の資料モデル（保存で比べる元。D-015）。保存後も差し替えない。
    /// `base` は開いた時は `presentation` と同じ `Arc` で、最初の編集で写しが分かれる。
    package: Option<Arc<Package>>,
    base: Arc<Presentation>,
    /// .ppt として開いた（上書きせず .pptx の別名保存。D-012）。
    legacy: bool,
    autosave: Autosave,
    /// 外での変更の見張り（AC-020）。
    watcher: Watcher,
    fonts: Arc<Mutex<FontSystem>>,
    slides: Vec<Slot>,
    next_id: u64,
    current: usize,
    /// 無いフォントの通知（AC-019）。資料ごとに持つので、同じ資料では再表示しない。
    missing: MissingFonts,
    history: History,
    effects: Effects,
    selection: Selection,
    gesture: Option<Gesture>,
    /// 文字の編集中（M3-T03）。ドラッグで文字を選んでいる間は `text_drag`。
    text: Option<ppew_slides::text_editing::TextEditor>,
    text_drag: bool,
    /// 編集中の文字の枠の配置（文字が変わったら捨てる）。
    text_cache: Option<Rc<text::TextGeom>>,
    /// 表の Shift+クリックで選んだセルの範囲（図形の番号と範囲）。
    cells: Option<(usize, CellRange)>,
    /// 今のスライドのノートの紙（M7-T03）。
    notes_view: Option<notes::NotesView>,
}

impl Doc {
    fn slide(&self) -> Option<&Slide> {
        self.presentation.slides.get(self.current)
    }

    fn size(&self) -> (i64, i64) {
        (
            self.presentation.slide_size.0.0,
            self.presentation.slide_size.1.0,
        )
    }

    fn prepared(&self, i: usize) -> Option<Arc<PreparedSlide>> {
        self.slides.get(i).and_then(|s| s.prepared.clone())
    }
}

/// 押したキーが元に戻す・やり直しか（Mac は ⌘Z / ⇧⌘Z、それ以外は Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z）。
#[derive(Debug, PartialEq, Eq)]
enum UndoKey {
    Undo,
    Redo,
}

fn undo_key(key: &str, secondary: bool, shift: bool, mac: bool) -> Option<UndoKey> {
    match (key, secondary, shift) {
        ("z", true, false) => Some(UndoKey::Undo),
        ("z", true, true) => Some(UndoKey::Redo),
        ("y", true, false) if !mac => Some(UndoKey::Redo),
        _ => None,
    }
}

/// どの画面でも同じに扱うキー（起動画面を含む）。
#[derive(Debug, PartialEq, Eq)]
enum CommonKey {
    /// ⌘O / Ctrl+O: ファイルを開く。
    Open,
    /// Tab / Shift+Tab: 次・前のボタンへ。
    FocusNext,
    FocusPrev,
    /// ボタンを選んでいる間の Enter / Space（ボタンが押される。編集画面には渡さない）。
    ButtonPress,
    /// Esc: 知らせを閉じる。
    CloseNotice,
    /// Esc: ボタンの選択をやめて編集画面に戻る。
    Unfocus,
}

#[derive(Default)]
struct CommonCtx {
    loading: bool,
    /// 入力欄・文字の編集中（Tab・Esc・Enter はそちらへ）。
    typing: bool,
    /// ボタンにキーボードの焦点がある。
    on_button: bool,
    notice: bool,
}

fn common_key(
    key: &str,
    secondary: bool,
    shift: bool,
    alt: bool,
    c: CommonCtx,
) -> Option<CommonKey> {
    match key {
        "o" if secondary && !shift && !alt && !c.loading => Some(CommonKey::Open),
        "tab" if !secondary && !alt && !c.typing => Some(if shift {
            CommonKey::FocusPrev
        } else {
            CommonKey::FocusNext
        }),
        "enter" | "space" if c.on_button && !secondary && !alt => Some(CommonKey::ButtonPress),
        "escape" if c.notice && !c.typing => Some(CommonKey::CloseNotice),
        "escape" if c.on_button && !c.typing => Some(CommonKey::Unfocus),
        _ => None,
    }
}

/// 裏で読み終えたもの。
struct Loaded {
    opened: Opened,
    stamp: Option<Stamp>,
    /// 開いた場所に上書き保存できそうか（できなければ読み取り専用の知らせを出す）。
    writable: bool,
}

/// 開けなかった後の状態。編集中の資料があれば捨てずに残し、知らせる文言を返す。
/// それ以外は起動画面に理由を出す。
fn open_failed(phase: &mut Phase, error: String) -> Option<String> {
    if let Phase::Ready(_) = phase {
        return Some(error);
    }
    *phase = Phase::Start { error: Some(error) };
    None
}

/// スライド一覧のドラッグで運ぶもの（元の番号）。
#[derive(Clone, Copy)]
struct DraggedSlide(usize);

impl Render for DraggedSlide {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_sm()
            .bg(theme::ACCENT)
            .text_xs()
            .text_color(theme::TEXT)
            .child(format!("スライド {}", self.0 + 1))
    }
}

/// つまみの当たりの幅と、描く大きさ（論理ピクセル）。
const HANDLE_HIT_PX: f32 = 6.0;
const HANDLE_PX: f32 = 7.0;

/// 発表中の状態。`presenter` があればこのウィンドウに発表者ツールを出し、観客の画面は `audience` の
/// ウィンドウ（2つ目のディスプレイ）か、無ければ出さない（1ウィンドウ内。D-020 の TBD-006）。
struct Showing {
    show: Entity<Slideshow>,
    presenter: Option<Entity<Presenter>>,
    audience: Option<gpui::WindowHandle<Slideshow>>,
    /// 終了の通知と、観客のウィンドウが閉じられたことの購読。
    _subs: Vec<Subscription>,
    /// 発表のために全画面にしたか。
    fullscreen: bool,
}

pub struct Viewer {
    phase: Phase,
    focus: FocusHandle,
    registry: FontRegistry,
    recent: Vec<PathBuf>,
    panel: RightPanel,
    list_scroll: UniformListScrollHandle,
    /// 発表中のスライドショー（発表者ツールを含む）。
    show: Option<Showing>,
    /// 開けたらすぐ発表を始める（`--show`）。
    present_on_open: bool,
    /// 道具バーの下に出す短い知らせ（PDF の書き出しの結果など）。真なら失敗（クリックで消すまで残す）。
    notice: Option<(SharedString, bool)>,
    /// PDF を書き出し中（二重に始めない）。
    exporting: bool,
    /// 中央のスライドを描いた場所（クリックした所のリンクを探す）。
    center: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// ノート欄（M7-T03）の開け閉めと、ノートの紙を描いた場所。
    notes: ppew_slides::notes_pane::NotesPane,
    notes_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// ノート欄のスクロールと、最後に見えるようにしたカーソルの位置。
    notes_scroll: gpui::ScrollHandle,
    notes_caret: Option<ppew_core::edit::TextPos>,
    /// 印を押して一覧で強調するコメント（M8-T03d）。
    comment_focus: comments_panel::Focus,
    /// 連続入力のまとめに使う時刻の起点、カーソルの点滅の起点と点滅の仕事。
    started: Instant,
    blink_epoch: Instant,
    blink: Option<Task<()>>,
    /// 開いている1行の入力欄（コマンド検索・右パネルの数値・閲覧モードの検索）。
    line: Option<line::Line>,
    /// コマンド検索の一覧（開いたときに作る）。
    commands: Vec<Entry>,
    /// 狭い幅（右パネルの開閉ボタンが出ている）。描くたびに更新する。
    narrow: bool,
    /// 編集モード・閲覧モード（AC-032）と、閲覧モードのズーム・スクロール・検索。
    mode: Mode,
    zoom: f32,
    wheel: WheelPager,
    search: Search,
    /// 編集モードの検索と置換の欄（出している間だけ `Some`）と、今のスライドの当たりの強調の層。
    find: Option<ppew_slides::find_replace::FindReplace>,
    find_layer: Option<(find::LayerKey, Option<Arc<PreparedSlide>>)>,
    /// スライド一覧の「追加」で開くレイアウトの一覧。
    layout_menu: bool,
    /// スライド一覧の右クリックメニュー（M5-T01）と、道具バーの挿入の選び方（M5-T02）。
    slide_menu: Option<SlideMenu>,
    insert_menu: Option<menus::InsertMenu>,
    /// 今のマウスの押し下げで外として閉じた挿入メニュー（同じボタンの2度押しで開き直さないため）。
    menu_dismissed: Option<menus::InsertMenu>,
    /// 予約した自動保存（予約し直すと前のものは捨てる）。
    autosave_task: Option<Task<()>>,
    /// 開いているファイルの見張り（1秒ごと。開き直すと前のものは捨てる）。
    watch_task: Option<Task<()>>,
}

/// PDF の保存先の初めの名前（資料と同じ名前で拡張子だけ .pdf）。
fn pdf_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "スライド".into());
    format!("{stem}.pdf")
}

/// 選ばれた保存先。拡張子が無ければ .pdf を足す。
fn pdf_path(mut path: PathBuf) -> PathBuf {
    if path.extension().is_none() {
        path.set_extension("pdf");
    }
    path
}

/// ←→ などのキーで動いた後のページ。範囲の外には出ない。
fn step(key: &str, current: usize, count: usize) -> usize {
    let last = count.saturating_sub(1);
    match key {
        "right" | "down" | "pagedown" | "space" => (current + 1).min(last),
        "left" | "up" | "pageup" => current.saturating_sub(1),
        "home" => 0,
        "end" => last,
        _ => current,
    }
}

impl Viewer {
    pub fn new(
        path: Option<PathBuf>,
        present: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut v = Self {
            phase: Phase::Start { error: None },
            focus,
            registry: FontRegistry::default(),
            recent: recent::load(),
            panel: RightPanel::default(),
            list_scroll: UniformListScrollHandle::new(),
            show: None,
            present_on_open: present,
            notice: None,
            exporting: false,
            center: Rc::default(),
            notes: Default::default(),
            notes_bounds: Rc::default(),
            notes_scroll: gpui::ScrollHandle::new(),
            notes_caret: None,
            comment_focus: Default::default(),
            started: Instant::now(),
            blink_epoch: Instant::now(),
            blink: None,
            line: None,
            commands: Vec::new(),
            narrow: false,
            mode: Mode::Edit,
            zoom: 1.0,
            wheel: WheelPager::default(),
            search: Search::default(),
            find: None,
            find_layer: None,
            layout_menu: false,
            slide_menu: None,
            insert_menu: None,
            menu_dismissed: None,
            autosave_task: None,
            watch_task: None,
        };
        if let Some(path) = path {
            v.open(path, window, cx);
        }
        v
    }

    /// 読み込みを裏で始める。開けたら「最近開いたファイル」に記録する。
    /// 編集中の資料があれば、開けるまでそのまま残す（開けなければ知らせを出して続ける）。
    fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Phase::Ready(_) = self.phase {
            self.notify("読み込み中…", false, cx);
        } else {
            self.phase = Phase::Loading;
            self.notice = None;
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (opened, path) = cx
                .background_executor()
                .spawn(async move {
                    // 読む前に形を覚える（読んでいる間の外での変更も見逃さない）。
                    let stamp = Stamp::read(&path);
                    let opened = match open_first(&path) {
                        Ok(o) => Ok(Loaded {
                            opened: o,
                            stamp,
                            writable: autosave::writable(&path),
                        }),
                        Err(e) => Err(ppew_slides::open::error_message(&path, &e)),
                    };
                    if opened.is_ok()
                        && let Err(e) = recent::record(&path)
                    {
                        eprintln!("最近開いたファイルを記録できませんでした: {e}");
                    }
                    (opened, path)
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| v.opened(path, opened, window, cx));
        })
        .detach();
    }

    /// 「開く」: OS のファイル選択を出す。
    fn prompt_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn opened(
        &mut self,
        path: PathBuf,
        opened: Result<Loaded, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Loaded {
            opened,
            stamp,
            writable,
        } = match opened {
            Ok(o) => o,
            Err(e) => {
                self.recent = recent::load();
                if let Some(error) = open_failed(&mut self.phase, e) {
                    self.notify(error, true, cx);
                }
                cx.notify();
                return;
            }
        };
        if let Some(name) = path.file_name() {
            window.set_window_title(&name.to_string_lossy());
        }
        window.focus(&self.focus, cx);
        self.line = None;
        self.mode = Mode::Edit;
        self.zoom = 1.0;
        self.search = Search::default();
        self.find = None;
        self.find_layer = None;
        if matches!(self.notice, Some((ref t, false)) if t == "読み込み中…") {
            self.notice = None;
        }
        let count = opened.presentation.slides.len();
        let warning = ppew_slides::open::warnings_message(&opened.presentation.warnings);
        let presentation = Arc::new(opened.presentation);
        let mut missing = MissingFonts::default();
        missing.update(opened.fonts.substitutions());
        let legacy = opened.legacy;
        let mut doc = Doc {
            path,
            base: presentation.clone(),
            presentation,
            package: opened.package.map(Arc::new),
            legacy: opened.legacy,
            autosave: Autosave::new(opened.legacy),
            watcher: Watcher::new(stamp),
            fonts: Arc::new(Mutex::new(opened.fonts)),
            slides: (0..count as u64).map(Slot::new).collect(),
            next_id: count as u64,
            current: 0,
            missing,
            history: History::new(),
            effects: Effects::default(),
            selection: Selection::default(),
            gesture: None,
            text: None,
            text_drag: false,
            text_cache: None,
            cells: None,
            notes_view: None,
        };
        if let (Some(list), Some(slot)) = (opened.first, doc.slides.first_mut()) {
            slot.prepared = Some(Arc::new(PreparedSlide::new(
                list,
                &mut self.registry,
                cx.text_system(),
            )));
            slot.laid = Some(0);
        }
        if !writable && !legacy {
            doc.autosave.read_only();
        }
        self.phase = Phase::Ready(Box::new(doc));
        self.autosave_task = None;
        if !writable && !legacy {
            self.notify(autosave::MSG_READONLY, true, cx);
        }
        // 閉じるまで残す（警告なので「エラー:」の頭は付けない）。
        if let Some(w) = warning
            && self.notice.is_none()
        {
            self.notice = Some((w.into(), false));
        }
        self.start_backup(cx);
        self.start_watch(cx);
        cx.notify();
        // 1枚目を出した後で、残りを前から順に配置する。
        for i in 1..count {
            self.ensure(i, cx);
        }
    }
    /// `i` 枚目の配置を裏で始める（今の版が済み・作業中なら何もしない）。
    fn ensure(&mut self, i: usize, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let (Some(slot), Some(slide)) = (doc.slides.get_mut(i), doc.presentation.slides.get(i))
        else {
            return;
        };
        if slot.laid == Some(slot.version) || slot.pending == Some(slot.version) {
            return;
        }
        let (id, version) = (slot.id, slot.version);
        slot.pending = Some(version);
        // 番号は裏の作業中に変わりうるので、その時点の1枚を写して渡す（画像は Arc なので軽い）。
        let slide = slide.clone();
        let (size, fonts) = (doc.presentation.slide_size, doc.fonts.clone());
        cx.spawn(async move |this, cx| {
            let (list, subs) = cx
                .background_executor()
                .spawn(async move {
                    let mut fonts = fonts.lock().unwrap_or_else(|e| e.into_inner());
                    let list = layout_slide(&slide, size, &mut fonts);
                    // UI スレッドで錠を取らないよう、差し替え一覧も裏で写しておく。
                    (list, fonts.substitutions().clone())
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Phase::Ready(doc) = &mut v.phase else {
                    return;
                };
                if doc.missing.update(&subs) {
                    cx.notify();
                }
                let Some(slot) = doc.slides.iter_mut().find(|s| s.id == id) else {
                    return; // 消したスライド
                };
                if slot.pending == Some(version) {
                    slot.pending = None;
                }
                if slot.version == version {
                    slot.prepared = Some(Arc::new(PreparedSlide::new(
                        list,
                        &mut v.registry,
                        cx.text_system(),
                    )));
                    slot.laid = Some(version);
                    // サムネイルにも出るので、どの枚でも描き直す。
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 操作を1回分として適用する（整列・複数の図形の移動もまとめて1回の元に戻す）。
    /// 閲覧モードでは何も書き換えない（AC-032。ここがすべての編集の入口）。
    fn edit(&mut self, ops: Vec<Op>, cx: &mut Context<Self>) {
        if !self.mode.allows_edit() {
            return;
        }
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        if ops.is_empty() {
            return;
        }
        let result = doc
            .history
            .apply_group(Arc::make_mut(&mut doc.presentation), ops.clone());
        match result {
            Ok(()) => {
                let effects = doc.effects.applied(&ops);
                self.after_edit(effects, false, cx);
            }
            Err(e) => self.notify(e.to_string(), true, cx),
        }
    }

    /// 元に戻す（⌘Z / Ctrl+Z）・やり直し。変わったスライドを表示する。
    fn undo_redo(&mut self, redo: bool, cx: &mut Context<Self>) {
        if !self.mode.allows_edit() {
            return;
        }
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let pres = Arc::make_mut(&mut doc.presentation);
        let result = if redo {
            doc.history.redo(pres)
        } else {
            doc.history.undo(pres)
        };
        match result {
            Ok(true) => {
                let effects = if redo {
                    doc.effects.redone()
                } else {
                    doc.effects.undone()
                };
                self.text_after_undo();
                self.after_edit(effects, true, cx);
            }
            Ok(false) => {}
            Err(e) => self.notify(e.to_string(), true, cx),
        }
    }

    /// 編集の後: 配置済みの絵を資料と同じ並びにし、変わった枚を描き直す。
    /// `follow` なら変わった枚を表示する（元に戻したとき、どこが戻ったか見えるように）。
    fn after_edit(&mut self, effects: Vec<Effect>, follow: bool, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let mut show = None;
        // スライドの並びが変わったら、同じ番号でも別のスライドなので選択を外す。
        if effects
            .iter()
            .any(|e| !matches!(e, Effect::Dirty(_) | Effect::Notes(_)))
        {
            doc.selection = Selection::default();
            doc.text = None;
            doc.cells = None;
        }
        doc.text_cache = None;
        for e in effects {
            let next_id = &mut doc.next_id;
            e.apply_to(
                &mut doc.slides,
                || {
                    *next_id += 1;
                    Slot::new(*next_id)
                },
                |s| s.version += 1,
            );
            show = match e {
                Effect::Insert(i) | Effect::Dirty(i) | Effect::Notes(i) => Some(i),
                Effect::Move(_, b) => Some(b),
                Effect::Remove(i) => Some(slide_ops::after_delete(i, doc.slides.len())),
            };
        }
        let count = doc.slides.len();
        let target = if follow { show } else { None };
        let before = doc.current;
        doc.current = slide_ops::after_delete(target.unwrap_or(doc.current), count);
        let current = doc.current;
        if current != before {
            doc.selection = Selection::default();
            doc.text = None;
            doc.cells = None;
        }
        let slide = doc.presentation.slides.get(current);
        doc.selection.retain_valid(slide);
        if follow || doc.gesture.is_some() {
            doc.gesture = None;
        }
        for i in 0..count {
            self.ensure(i, cx);
        }
        self.list_scroll
            .scroll_to_item(current, ScrollStrategy::Center);
        self.refresh_find();
        self.mark_edited(cx);
        cx.notify();
    }

    fn go(&mut self, next: usize, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        if next != doc.current && next < doc.slides.len() {
            doc.current = next;
            doc.selection = Selection::default();
            doc.gesture = None;
            doc.text = None;
            doc.text_cache = None;
            doc.cells = None;
            // 右パネルの欄は前のスライドの図形を指しているので閉じる（閲覧モードの検索は残す）。
            if matches!(
                &self.line,
                Some(line::Line {
                    target: line::LineTarget::Field { .. },
                    ..
                })
            ) {
                self.line = None;
            }
            self.list_scroll
                .scroll_to_item(next, ScrollStrategy::Center);
            self.ensure(next, cx);
            cx.notify();
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let m = ks.modifiers;
        if self.menu_key(&ks.key, m.secondary(cx), cx) {
            cx.stop_propagation();
            return;
        }
        let editing_text = matches!(&self.phase, Phase::Ready(d) if d.text.is_some());
        let common = common_key(
            &ks.key,
            m.secondary(cx),
            m.shift,
            m.alt,
            CommonCtx {
                loading: matches!(self.phase, Phase::Loading),
                typing: self.line.is_some() || editing_text,
                on_button: !self.focus.is_focused(window),
                notice: self.notice.is_some(),
            },
        );
        if let Some(k) = common {
            match k {
                CommonKey::Open => self.prompt_open(window, cx),
                CommonKey::FocusNext => window.focus_next(cx),
                CommonKey::FocusPrev => window.focus_prev(cx),
                // 押すのは GPUI（キーを離したとき）。ここではページを送らない。
                CommonKey::ButtonPress => return,
                CommonKey::CloseNotice => {
                    self.notice = None;
                    window.focus(&self.focus, cx);
                    cx.notify();
                }
                CommonKey::Unfocus => {
                    window.focus(&self.focus, cx);
                    cx.notify();
                }
            }
            cx.stop_propagation();
            return;
        }
        let Phase::Ready(_) = &self.phase else {
            return;
        };
        if is_palette_key(&ks.key, m.secondary(cx), m.shift) {
            self.toggle_palette(cx);
            cx.stop_propagation();
            return;
        }
        if rd::is_toggle_key(&ks.key, m.secondary(cx), m.shift) {
            self.toggle_reader(cx);
            cx.stop_propagation();
            return;
        }
        if !self.reading()
            && let Some(k) = ppew_slides::find_replace::find_key(&ks.key, m.secondary(cx), m.shift)
        {
            self.find_key(k, cx);
            cx.stop_propagation();
            return;
        }
        // 入力欄が開いていれば、そこへ（文字そのものは入力の経路で届く）。
        if self.line.is_some() {
            if self.line_key(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if self.reading() {
            self.reader_key(event, cx);
            cx.stop_propagation();
            return;
        }
        if ks.key == "s" && m.secondary(cx) && !m.shift && !m.alt {
            self.save_manual(window, cx);
            cx.stop_propagation();
            return;
        }
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let mac = cx.platform_info().is_mac();
        let editing = doc.text.is_some();
        if let Some(k) = undo_key(&ks.key, m.secondary(cx), m.shift, mac) {
            self.undo_redo(k == UndoKey::Redo, cx);
            cx.stop_propagation();
            return;
        }
        // 文字の編集中: 扱わないキー（文字そのもの）は入力の経路（IME）へ流す。ページ移動はしない。
        if editing {
            if self.text_key(event, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if self.shape_text_key(event, cx) {
            cx.stop_propagation();
            return;
        }
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        if ks.key == "escape" {
            doc.selection = Selection::default();
            doc.gesture = None;
            doc.cells = None;
            self.layout_menu = false;
            cx.notify();
            return;
        }
        // 図形を選んでいれば矢印キーで動かす（Alt / ⌘ / Ctrl で細かく）。選んでいなければページ移動。
        if !doc.selection.is_empty()
            && doc.gesture.is_none()
            && let Some((dx, dy)) = st::nudge(&ks.key, m.alt || m.secondary(cx))
            && let Some(slide) = doc.slide()
        {
            let rects: Vec<EmuRect> = doc
                .selection
                .rects(slide)
                .into_iter()
                .map(|r| st::moved(r, dx, dy))
                .collect();
            let ops = st::transform_ops(slide, doc.current, &doc.selection, &rects);
            self.edit(ops, cx);
            return;
        }
        let next = step(&ks.key, doc.current, doc.slides.len());
        self.go(next, cx);
    }

    /// 整列（右パネルのボタン）。選んだ図形をまとめて1回で動かす。
    fn align(&mut self, how: Align, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let Some(slide) = doc.slide() else {
            return;
        };
        let rects = st::align(&doc.selection.rects(slide), how, doc.size());
        let ops = st::transform_ops(slide, doc.current, &doc.selection, &rects);
        self.edit(ops, cx);
    }

    /// 「追加」: レイアウト（`None` なら今のスライドと同じ）の空のスライドを次に足す。
    fn add_slide(&mut self, layout: Option<usize>, cx: &mut Context<Self>) {
        self.layout_menu = false;
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        match slide_ops::add_slide_op(&doc.presentation, doc.current, layout) {
            Ok((op, index)) => {
                self.edit(vec![op], cx);
                self.go(index, cx);
            }
            Err(e) => self.notify(e.to_string(), true, cx),
        }
    }

    /// 「複製」: 今のスライドを次に写す。
    fn duplicate_slide(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let Some(slide) = doc.slide() else {
            return;
        };
        let index = doc.current + 1;
        let slide = Box::new(slide_ops::duplicate(slide));
        self.edit(vec![Op::InsertSlide { index, slide }], cx);
        self.go(index, cx);
    }

    /// 「削除」: 今のスライドを消す（元に戻せる）。
    fn delete_slide(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        if doc.slides.is_empty() {
            return;
        }
        let index = doc.current;
        self.edit(vec![Op::DeleteSlide { index }], cx);
    }

    /// 一覧のドラッグで `from` を `to` の行へ動かし、動かした枚を表示する。
    fn drop_slide(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        if let Some(op) = slide_ops::move_op(from, to, doc.slides.len()) {
            self.edit(vec![op], cx);
            self.go(to, cx);
        }
    }

    /// 中央のスライドの白地の位置（論理ピクセルの 左, 上, 右, 下）。
    fn slide_area(&self, doc: &Doc) -> Option<(f32, f32, f32, f32)> {
        let bounds = self.center.get()?;
        let prepared = doc.prepared(doc.current)?;
        let (_, a) = slide_rect(&prepared.list, bounds, MARGIN)?;
        Some((a.x0, a.y0, a.x1, a.y1))
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.text_drag_move(event, cx) {
            return;
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        if doc.gesture.is_none() {
            return;
        }
        let Some(area) = self.slide_area(doc) else {
            return;
        };
        let p = st::to_emu(
            area,
            doc.size(),
            event.position.x.into(),
            event.position.y.into(),
        );
        if let Phase::Ready(doc) = &mut self.phase
            && let Some(g) = &mut doc.gesture
        {
            g.update(p, event.modifiers.shift);
            cx.notify();
        }
    }

    /// ボタンを離した: 囲んだ図形を選ぶか、動かした結果を1回分として適用する。
    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        doc.text_drag = false;
        let Some(g) = doc.gesture.take() else {
            return;
        };
        let Some(slide) = doc.presentation.slides.get(doc.current) else {
            return;
        };
        if let Gesture::Marquee { start, now, add } = g {
            doc.selection
                .set_marquee(st::marquee(slide, start, now), add);
            cx.notify();
            return;
        }
        let ops = g
            .preview(&doc.selection.rects(slide))
            .map(|rects| st::transform_ops(slide, doc.current, &doc.selection, &rects))
            .unwrap_or_default();
        cx.notify();
        self.edit(ops, cx);
    }

    /// 「PDF」: 保存先を選んで、全スライドを裏で PDF に書き出す（AC-014）。
    fn export_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        if self.exporting {
            return;
        }
        let dir = doc.path.parent().map(Path::to_path_buf).unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&pdf_name(&doc.path)));
        cx.spawn_in(window, async move |this, cx| {
            let path = match rx.await {
                Ok(Ok(Some(path))) => pdf_path(path),
                Ok(Err(e)) => {
                    eprintln!("保存先の選択画面を出せませんでした: {e:#}");
                    let _ = this.update(cx, |v, cx| {
                        v.notify("保存先の選択画面を出せませんでした", true, cx)
                    });
                    return;
                }
                _ => return, // 取り消した
            };
            let Ok(Some((pres, fonts))) = this.update(cx, |v, cx| {
                let Phase::Ready(doc) = &v.phase else {
                    return None;
                };
                v.exporting = true;
                let job = (doc.presentation.clone(), doc.fonts.clone());
                v.notify("PDF に書き出しています…", false, cx);
                Some(job)
            }) else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut fonts = fonts.lock().unwrap_or_else(|e| e.into_inner());
                    ppew_core::pdf::export_presentation(&pres, &mut fonts, &path)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.exporting = false;
                match result {
                    Ok(()) => v.notify("PDF に書き出しました", false, cx),
                    Err(e) => v.notify(e.to_string(), true, cx),
                }
            });
        })
        .detach();
    }

    /// 知らせを出す。成功の知らせは少し経ったら消す（その間に別の知らせが出ていれば残す）。
    /// エラーの知らせは「閉じる」か Esc で閉じるまで残す。
    fn notify(&mut self, text: impl Into<SharedString>, error: bool, cx: &mut Context<Self>) {
        let text = text.into();
        // 保存の失敗が続く間は、その知らせを普通の知らせで上書きしない（失敗に気づけるように）。
        if !error && self.save_failing() && self.notice.as_ref().is_some_and(|(_, e)| *e) {
            return;
        }
        self.notice = Some((text.clone(), error));
        cx.notify();
        if error {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |v, cx| {
                if v.notice.as_ref().is_some_and(|(t, _)| *t == text) && !v.exporting {
                    v.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 中央のスライドでボタンを押した: つまみならサイズ変更、図形なら選んで移動、何も無い所なら範囲選択。
    /// Shift で選択に足す・外す。⌘ / Ctrl を押しながらリンクの上なら、確認してから開く（AC-027）。
    fn center_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.layout_menu = false;
        self.close_menus();
        // 開いている入力欄: 数値は当ててから閉じる（読めなければ捨てる）、検索は閉じる。
        if self.line.is_some() {
            self.commit_field(cx);
            self.close_line(cx);
        }
        // 閲覧モードでは選択も移動もしない。⌘ / Ctrl＋クリックのリンクだけ開く。
        let reading = self.reading();
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let (Some(area), Some(slide)) = (self.slide_area(doc), doc.slide()) else {
            return;
        };
        let (x, y): (f32, f32) = (event.position.x.into(), event.position.y.into());
        let size = doc.size();
        let p = st::to_emu(area, size, x, y);
        let m = event.modifiers;
        if m.secondary(cx) {
            let rect = ppew_slides::canvas::Rect {
                x0: area.0,
                y0: area.1,
                x1: area.2,
                y1: area.3,
            };
            let url = link::to_slide(&rect, doc.presentation.slide_size, x, y)
                .and_then(|(x, y)| link::link_at(slide, x, y));
            if let Some(url) = url {
                link::confirm_open(url, window, cx);
                return;
            }
        }
        if reading {
            return;
        }
        let width = area.2 - area.0;
        let tol = if width > 0.0 {
            (f64::from(HANDLE_HIT_PX / width) * size.0 as f64) as i64
        } else {
            0
        };
        let handle =
            st::bounds(&doc.selection.rects(slide)).and_then(|b| st::handle_at(&b, p.0, p.1, tol));
        let hit = st::hit(slide, p.0, p.1);
        if handle.is_none() && self.text_mouse_down(hit, p, (x, y), m.shift, event.click_count, cx)
        {
            return;
        }
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        doc.cells = None;
        doc.gesture = Some(if let Some(handle) = handle {
            Gesture::Resize {
                handle,
                start: p,
                now: p,
                keep_ratio: m.shift,
            }
        } else {
            doc.selection.click(hit, m.shift);
            match hit {
                Some(i) if doc.selection.contains(i) => Gesture::Move { start: p, now: p },
                Some(_) => {
                    cx.notify();
                    return; // Shift で外した
                }
                None => Gesture::Marquee {
                    start: p,
                    now: p,
                    add: m.shift,
                },
            }
        });
        cx.notify();
    }

    /// 「発表」: 1枚目からスライドショーを全画面で始める。Esc で編集画面に戻る。
    fn start_show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // mutants: untested — GPUI の Window・Context の配線（Show::new と begin_show は別にテスト済み）
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let (pres, fonts) = (doc.presentation.clone(), doc.fonts.clone());
        let package = doc.package.clone();
        let Some(show) = Show::new(pres, Instant::now()) else {
            return; // 発表するスライドが無い（すべて非表示）
        };
        let show = cx.new(|cx| Slideshow::new(show, fonts, package, window, cx));
        self.begin_show(show, None, None, window, cx);
    }

    /// 発表者ツール（AC-039）: 2つ目のディスプレイがあれば観客の画面をそこに全画面で出し、このウィンドウに
    /// 発表者の表示を出す。無ければこのウィンドウの中だけに出して知らせる（D-020 の TBD-006: A、だめなら B）。
    fn start_presenter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // mutants: untested — GPUI の Window・Context の配線（Show::new と begin_show は別にテスト済み）
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let (pres, fonts) = (doc.presentation.clone(), doc.fonts.clone());
        let package = doc.package.clone();
        let Some(show) = Show::new(pres.clone(), Instant::now()) else {
            return;
        };
        let here = window.display(cx).map(|d| d.id());
        let ids: Vec<gpui::DisplayId> = cx.displays().iter().map(|d| d.id()).collect();
        let mut opened = None;
        if let Some(id) = audience_display(&ids, here) {
            let size = cx
                .find_display(id)
                .map_or(size(px(1280.), px(720.)), |d| d.bounds().size);
            let options = gpui::WindowOptions {
                // mutants: untested — GPUI の WindowOptions（2画面の実機が要る）。手動確認待ち
                window_bounds: Some(gpui::WindowBounds::Fullscreen(Bounds::centered(
                    Some(id),
                    size,
                    cx,
                ))),
                // mutants: untested — GPUI の WindowOptions（2画面の実機が要る）。手動確認待ち
                display_id: Some(id),
                // mutants: untested — GPUI の WindowOptions（2画面の実機が要る）。手動確認待ち
                focus: false,
                ..Default::default()
            };
            let mut made = None;
            let f = fonts.clone();
            match cx.open_window(options, |w, cx| {
                let e = cx.new(|cx| Slideshow::new(show, f, package.clone(), w, cx));
                made = Some(e.clone());
                e
            }) {
                Ok(handle) => opened = made.map(|e| (e, handle)),
                Err(e) => eprintln!("観客の画面を開けませんでした: {e:#}"),
            }
        }
        let (slideshow, audience, message) = match opened {
            Some((e, handle)) => (e, Some(handle), None),
            None => {
                let Some(show) = Show::new(pres, Instant::now()) else {
                    return;
                };
                let f = fonts.clone();
                let e = cx.new(|cx| Slideshow::new(show, f, package.clone(), window, cx));
                (e, None, Some(NO_SECOND_SCREEN))
            }
        };
        let s = slideshow.clone();
        let presenter = cx.new(|cx| Presenter::new(s, fonts, message, window, cx));
        self.begin_show(slideshow, Some(presenter), audience, window, cx);
    }

    fn begin_show(
        &mut self,
        show: Entity<Slideshow>,
        presenter: Option<Entity<Presenter>>,
        audience: Option<gpui::WindowHandle<Slideshow>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut subs = vec![
            cx.subscribe_in(&show, window, |v, _, _: &Exit, window, cx| {
                v.end_show(window, cx)
            }),
        ];
        if let Some(h) = audience {
            // 観客のウィンドウを閉じられたら発表を終える。
            let (id, s) = (h.window_id(), show.downgrade());
            subs.push(cx.on_window_closed(move |cx, closed| {
                if closed == id {
                    let _ = s.update(cx, |_, cx| cx.emit(Exit));
                }
            }));
        }
        let fullscreen = !window.is_fullscreen();
        if fullscreen {
            window.toggle_fullscreen();
        }
        self.show = Some(Showing {
            show,
            presenter,
            audience,
            _subs: subs,
            fullscreen,
        });
        cx.notify();
    }

    fn end_show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.show.take() else {
            return;
        };
        if let Some(h) = s.audience {
            let _ = h.update(cx, |_, w, _| w.remove_window());
        }
        if s.fullscreen && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn start_screen(&self, error: Option<&str>, cx: &mut Context<Self>) -> gpui::Div {
        let mut col = div().w(px(560.)).flex().flex_col().gap_3().child(
            div()
                .text_2xl()
                .text_color(theme::TEXT)
                .child("PPEW Slides"),
        );
        if let Some(e) = error {
            col = col.child(div().text_color(theme::ERROR).child(e.to_string()));
        }
        col = col.child(
            button("open")
                .w(px(120.))
                .py_1()
                .rounded_md()
                .bg(theme::ACCENT)
                .text_color(theme::TEXT)
                .flex()
                .justify_center()
                .on_click(cx.listener(|v, _, window, cx| v.prompt_open(window, cx)))
                .child(OPEN_LABEL),
        );
        col = col.child(
            div()
                .pt_4()
                .text_sm()
                .text_color(theme::TEXT_MUTED)
                .child("最近開いたファイル"),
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
            col = col.child(
                button(("recent", i))
                    .hover(|s| s.bg(theme::HOVER))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .on_click(cx.listener(move |v, _, window, cx| v.open(p.clone(), window, cx)))
                    .child(div().text_color(theme::TEXT).child(file_name(path)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::TEXT_MUTED)
                            .child(parent_dir(path)),
                    ),
            );
        }
        div()
            .size_full()
            .flex()
            .justify_center()
            .pt(px(120.))
            .child(col)
    }

    fn toolbar(&self, narrow: bool, panel_open: bool, cx: &mut Context<Self>) -> gpui::Div {
        let tool = |label: &'static str| {
            button(label)
                .hover(|s| s.bg(theme::HOVER))
                .px_2()
                .py_1()
                .rounded_md()
                .text_sm()
                .text_color(theme::TEXT)
                .child(label)
        };
        let mut bar = div()
            .h(px(ly::TOOLBAR_H))
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER)
            .children(ly::TOOLS_CREATE.map(|label| {
                match label {
                    ly::TOOL_TEXT => {
                        tool(label)
                            .on_click(cx.listener(|v, _, window, cx| {
                                v.run_insert(InsertCmd::Text, window, cx)
                            }))
                            .into_any_element()
                    }
                    ly::TOOL_SHAPE => tool(label)
                        .on_click(cx.listener(|v, e: &gpui::ClickEvent, _, cx| {
                            v.open_insert_menu(menus::InsertMenu::Shape(e.position()), cx)
                        }))
                        .into_any_element(),
                    ly::TOOL_IMAGE => tool(label)
                        .on_click(cx.listener(|v, _, window, cx| {
                            v.run_insert(InsertCmd::Image, window, cx)
                        }))
                        .into_any_element(),
                    ly::TOOL_TABLE => tool(label)
                        .on_click(cx.listener(|v, e: &gpui::ClickEvent, _, cx| {
                            v.open_insert_menu(menus::InsertMenu::Table(e.position()), cx)
                        }))
                        .into_any_element(),
                    // 残りは TOOL_CHART（TOOLS_CREATE の5つ目）。
                    _ => tool(label)
                        .on_click(cx.listener(|v, e: &gpui::ClickEvent, _, cx| {
                            v.open_insert_menu(menus::InsertMenu::Chart(e.position()), cx)
                        }))
                        .into_any_element(),
                }
            }))
            .child(div().w(px(16.)))
            .children(ly::TOOLS_OUTPUT.map(|label| {
                let t = tool(label);
                match label {
                    ly::TOOL_SHOW => {
                        t.on_click(cx.listener(|v, _, window, cx| v.start_show(window, cx)))
                    }
                    ly::TOOL_PDF => {
                        t.on_click(cx.listener(|v, _, window, cx| v.export_pdf(window, cx)))
                    }
                    ly::TOOL_READER => t.on_click(cx.listener(|v, _, _, cx| v.toggle_reader(cx))),
                    _ => t,
                }
            }))
            .child(div().flex_1())
            .children(self.save_label().map(|(label, failed)| {
                div()
                    .px_2()
                    .text_sm()
                    .text_color(if failed {
                        theme::ERROR
                    } else {
                        theme::TEXT_MUTED
                    })
                    .child(label)
            }))
            .child(
                button("search-hint")
                    .hover(|s| s.bg(theme::HOVER))
                    .px_3()
                    .py_1()
                    .w(px(220.))
                    .rounded_md()
                    .border_color(theme::BORDER)
                    .text_sm()
                    .text_color(theme::TEXT_MUTED)
                    .on_click(cx.listener(|v, _, _, cx| v.toggle_palette(cx)))
                    .child(ly::SEARCH_HINT),
            );
        if narrow {
            bar = bar.child(
                tool(if panel_open {
                    "設定を閉じる"
                } else {
                    "設定を開く"
                })
                .on_click(cx.listener(|v, _, _, cx| {
                    v.panel.toggle();
                    cx.notify();
                })),
            );
        }
        bar
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn parent_dir(path: &Path) -> String {
    path.parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

/// 起動画面の「開く」（⌘O / Ctrl+O でも開ける）。
const OPEN_LABEL: &str = if cfg!(target_os = "macos") {
    "開く…（⌘O）"
} else {
    "開く…（Ctrl+O）"
};

/// 空の資料（0枚）の中央の説明（SPEC 5章のエッジケース）。
const EMPTY_HINT: &str = "この資料にはスライドがありません。下のボタンで1枚目を追加できます。";

/// 知らせの文言。エラーは色だけに頼らず「エラー:」を頭に付ける。
fn message(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .size_full()
        .flex()
        .justify_center()
        .items_center()
        .text_color(theme::TEXT_MUTED)
        .child(text.into())
}

/// 選択枠・つまみ・範囲選択の枠（EMU）。描くときに白地の位置で画面の座標に直す。
struct Overlay {
    size: (i64, i64),
    shapes: Vec<EmuRect>,
    marquee: Option<EmuRect>,
    /// 表の選んだセルの範囲。
    cells: Option<EmuRect>,
}

impl Overlay {
    fn new(doc: &Doc) -> Self {
        let size = doc.size();
        let Some(slide) = doc.slide() else {
            return Self {
                size,
                shapes: Vec::new(),
                marquee: None,
                cells: None,
            };
        };
        let rects = doc.selection.rects(slide);
        let shapes = doc
            .gesture
            .as_ref()
            .and_then(|g| g.preview(&rects))
            .unwrap_or(rects);
        let marquee = match doc.gesture {
            Some(Gesture::Marquee { start, now, .. }) => st::bounds(&[
                EmuRect {
                    x: ppew_core::model::Emu(start.0),
                    y: ppew_core::model::Emu(start.1),
                    width: ppew_core::model::Emu(0),
                    height: ppew_core::model::Emu(0),
                },
                EmuRect {
                    x: ppew_core::model::Emu(now.0),
                    y: ppew_core::model::Emu(now.1),
                    width: ppew_core::model::Emu(0),
                    height: ppew_core::model::Emu(0),
                },
            ]),
            _ => None,
        };
        Self {
            size,
            shapes,
            marquee,
            cells: panel::table_range_rect(doc),
        }
    }

    fn paint(&self, slide: &PreparedSlide, bounds: Bounds<Pixels>, window: &mut Window) {
        let Some((_, a)) = slide_rect(&slide.list, bounds, MARGIN) else {
            return;
        };
        let area = (a.x0, a.y0, a.x1, a.y1);
        let to_bounds = |r: &EmuRect| {
            let (x, y, w, h) = st::to_px(area, self.size, r);
            Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
        };
        for r in &self.shapes {
            window.paint_quad(gpui::outline(
                to_bounds(r),
                theme::ACCENT,
                BorderStyle::Solid,
            ));
        }
        if let Some(b) = st::bounds(&self.shapes) {
            for h in st::Handle::ALL {
                let (hx, hy) = h.point(&b);
                let c = to_bounds(&EmuRect {
                    x: ppew_core::model::Emu(hx),
                    y: ppew_core::model::Emu(hy),
                    width: ppew_core::model::Emu(0),
                    height: ppew_core::model::Emu(0),
                });
                let half = HANDLE_PX / 2.0;
                let hb = Bounds::new(
                    point(c.origin.x - px(half), c.origin.y - px(half)),
                    size(px(HANDLE_PX), px(HANDLE_PX)),
                );
                window.paint_quad(gpui::quad(
                    hb,
                    px(1.),
                    gpui::white(),
                    px(1.),
                    theme::ACCENT,
                    BorderStyle::Solid,
                ));
            }
        }
        if let Some(c) = &self.cells {
            let mut fill = theme::ACCENT;
            fill.a = 0.25;
            window.paint_quad(gpui::fill(to_bounds(c), fill));
        }
        if let Some(m) = &self.marquee {
            window.paint_quad(gpui::outline(
                to_bounds(m),
                theme::ACCENT,
                BorderStyle::Dashed,
            ));
        }
    }
}

fn slide_view(slide: Arc<PreparedSlide>, margin: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| paint_slide(&slide, bounds, margin, window, cx),
    )
    .size_full()
}

impl Viewer {
    fn slide_list(&self, doc: &Doc, cx: &mut Context<Self>) -> impl IntoElement {
        let count = doc.slides.len();
        let reading = self.reading();
        let button = |id: &'static str| {
            button(id)
                .hover(|s| s.bg(theme::HOVER))
                .px_2()
                .py_1()
                .rounded_md()
                .text_xs()
                .text_color(theme::TEXT)
                .child(id)
        };
        div()
            .w(px(ly::SLIDE_LIST_W))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::BORDER)
            .when(!reading, |d| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .gap_1()
                        .p_1()
                        .border_b_1()
                        .border_color(theme::BORDER)
                        .child(button(ly::SLIDE_ADD).on_click(cx.listener(|v, _, _, cx| {
                            let has_layouts = matches!(&v.phase, Phase::Ready(d) if !d.presentation.layouts.is_empty());
                            if has_layouts {
                                v.layout_menu = !v.layout_menu;
                                cx.notify();
                            } else {
                                v.add_slide(None, cx);
                            }
                        })))
                        .child(
                            button(ly::SLIDE_DUPLICATE)
                                .on_click(cx.listener(|v, _, _, cx| v.duplicate_slide(cx))),
                        )
                        .child(
                            button(ly::SLIDE_DELETE)
                                .on_click(cx.listener(|v, _, _, cx| v.delete_slide(cx))),
                        ),
                )
            })
            .when(!reading && self.layout_menu, |d| {
                d.child(
                    div()
                        .id("layout-menu")
                        .flex_none()
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .p_1()
                        .flex()
                        .flex_col()
                        .border_b_1()
                        .border_color(theme::BORDER)
                        .child(
                            div()
                                .px_2()
                                .text_xs()
                                .text_color(theme::TEXT_MUTED)
                                .child("レイアウトを選んで追加"),
                        )
                        .children(self.layout_buttons(doc, "menu-layout", cx, |v, i, cx| {
                            v.add_slide(Some(i), cx)
                        })),
                )
            })
            .child(
                uniform_list(
                    "slides",
                    count,
                    cx.processor(|v, range: std::ops::Range<usize>, _window, cx| {
                        let Phase::Ready(doc) = &v.phase else {
                            return Vec::new();
                        };
                        range
                            .map(|i| {
                                let selected = i == doc.current;
                                let thumb = match doc.prepared(i) {
                                    Some(s) => div().size_full().child(slide_view(s, 2.0)),
                                    None => message("…"),
                                };
                                let row = div()
                                    .id(("slide", i))
                                    .h(px(ly::THUMB_ROW_H))
                                    .flex()
                                    .gap_1()
                                    .p_1()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |v, _, _, cx| v.go(i, cx)))
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                                            v.open_slide_menu(i, e, cx)
                                        }),
                                    );
                                // 閲覧モードでは並べ替えない。
                                let row = if v.reading() {
                                    row
                                } else {
                                    row.on_drag(DraggedSlide(i), |d, _, _, cx| cx.new(|_| *d))
                                        .drag_over::<DraggedSlide>(|s, _, _, _| s.bg(theme::HOVER))
                                        .on_drop(cx.listener(move |v, d: &DraggedSlide, _, cx| {
                                            v.drop_slide(d.0, i, cx)
                                        }))
                                };
                                row
                                    .child(
                                        div()
                                            .w(px(20.))
                                            .text_xs()
                                            .text_color(if selected {
                                                theme::TEXT
                                            } else {
                                                theme::TEXT_MUTED
                                            })
                                            .child(format!("{}", i + 1)),
                                    )
                                    .child(
                                        div()
                                            // uniform_list の行は中身の幅で測られるので、幅を決めて渡す。
                                            .w(px(ly::SLIDE_LIST_W - 40.))
                                            .h_full()
                                            .rounded_sm()
                                            .border_2()
                                            .border_color(if selected {
                                                theme::ACCENT
                                            } else {
                                                theme::PANEL
                                            })
                                            .child(thumb),
                                    )
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.list_scroll)
                .flex_1()
                .min_h_0(),
            )
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.present_on_open && matches!(self.phase, Phase::Ready(_)) {
            self.present_on_open = false;
            self.start_show(window, cx);
        }
        if let Some(s) = &self.show {
            return match &s.presenter {
                Some(p) => div().size_full().child(p.clone()),
                None => div().size_full().child(s.show.clone()),
            };
        }
        self.sync_find_layer(cx);
        let (text_overlay, notes_overlay) = match self.text_overlay() {
            Some(t) if t.notes => (None, Some(t)),
            t => (t, None),
        };
        let marked = self.marked_element(false);
        let entity = cx.entity();
        let focus = self.focus.clone();
        let width = f32::from(window.viewport_size().width);
        let reading = self.reading();
        let panel_fits = self.panel.visible(width);
        let show_panel = panel_fits && !reading;
        let narrow = RightPanel::has_toggle(width);
        self.narrow = narrow;
        let zoom = self.zoom;
        let notes_pane = self.notes_pane(width, show_panel, notes_overlay, cx);
        let body = match &self.phase {
            Phase::Start { error } => self.start_screen(error.as_deref(), cx),
            Phase::Loading => message("読み込み中…"),
            Phase::Ready(doc) => {
                let center = if doc.slides.is_empty() {
                    // 空の資料（SPEC 5章のエッジケース）: 追加を促す。
                    message("")
                        .flex_col()
                        .gap_3()
                        .child(EMPTY_HINT)
                        .child(
                            button("add-first-slide")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .bg(theme::ACCENT)
                                .text_color(theme::TEXT)
                                .on_click(cx.listener(|v, _, _, cx| v.add_slide(None, cx)))
                                .child("スライドを追加"),
                        )
                        .into_any_element()
                } else {
                    match doc.prepared(doc.current) {
                        None => message("読み込み中…").into_any_element(),
                        Some(slide) if reading => {
                            // 閲覧モード: 選択の印も文字の入力も無い。ズームは中をスクロールする。
                            let center = self.center.clone();
                            let view = div()
                                .relative()
                                .w(relative(zoom))
                                .h(relative(zoom))
                                .flex_none()
                                .child(
                                    canvas(
                                        move |bounds, _, _| center.set(Some(bounds)),
                                        move |bounds, (), window, cx| {
                                            paint_slide(&slide, bounds, MARGIN, window, cx)
                                        },
                                    )
                                    .size_full(),
                                )
                                .children(self.comment_markers(doc, cx));
                            div()
                                .id("reader-center")
                                .size_full()
                                .flex()
                                .when(zoom <= 1.0, |d| d.justify_center().items_center())
                                .overflow_scroll()
                                .on_mouse_down(MouseButton::Left, cx.listener(Self::center_down))
                                .on_scroll(cx.listener(Self::reader_scroll))
                                .child(view)
                                .into_any_element()
                        }
                        Some(slide) => {
                            let center = self.center.clone();
                            let overlay = Overlay::new(doc);
                            let found = self.find_layer_for(doc.current);
                            div()
                                .size_full()
                                .relative()
                                .on_mouse_down(MouseButton::Left, cx.listener(Self::center_down))
                                .child(
                                    canvas(
                                        move |bounds, _, _| center.set(Some(bounds)),
                                        move |bounds, (), window, cx| {
                                            paint_slide(&slide, bounds, MARGIN, window, cx);
                                            if let Some(f) = &found {
                                                paint_layer(f, bounds, MARGIN, false, window, cx);
                                            }
                                            overlay.paint(&slide, bounds, window);
                                            if let Some(t) = &text_overlay {
                                                if let Some((a, _)) =
                                                    slide_rect(&slide.list, bounds, MARGIN)
                                                {
                                                    t.paint(a, window);
                                                }
                                                // 文字の編集中だけ、打った文字と IME を受け取る。
                                                window.handle_input(
                                                    &focus,
                                                    ElementInputHandler::new(
                                                        bounds,
                                                        entity.clone(),
                                                    ),
                                                    cx,
                                                );
                                            }
                                        },
                                    )
                                    .size_full(),
                                )
                                .children(marked)
                                .children(self.comment_markers(doc, cx))
                                .into_any_element()
                        }
                    }
                };
                let mut row = div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.slide_list(doc, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(div().flex_1().min_h_0().child(center))
                            .children(notes_pane),
                    );
                if show_panel {
                    row = row.child(self.right_panel(doc, cx));
                } else if panel_fits
                    && comments_panel::shown_in_reader(&doc.presentation, self.mode)
                {
                    row = row.child(self.reader_comments_panel(doc, cx));
                }
                let mut col = div().size_full().flex().flex_col().child(if reading {
                    self.reader_bar(cx)
                } else {
                    self.toolbar(narrow, show_panel, cx)
                });
                if !reading {
                    col = col.children(self.find_bar(cx));
                }
                if let Some(text) = doc.missing.text() {
                    col = col.child(
                        notice::bar()
                            .id("missing-fonts")
                            .child(notice::body(text))
                            .child(
                                notice::close_button("missing-fonts-close", "閉じる").on_click(
                                    cx.listener(|v, _, _, cx| {
                                        if let Phase::Ready(doc) = &mut v.phase {
                                            doc.missing.dismiss();
                                            cx.notify();
                                        }
                                    }),
                                ),
                            ),
                    );
                }
                if let Some(bar) = self.external_bar(cx) {
                    col = col.child(bar);
                }
                if let Some((text, error)) = &self.notice {
                    col = col.child(
                        notice::bar()
                            .text_color(if *error { theme::ERROR } else { theme::TEXT })
                            .child(notice::body(notice::text(text, *error)))
                            .child(
                                notice::close_button("notice-close", "閉じる（Esc）").on_click(
                                    cx.listener(|v, _, _, cx| {
                                        v.notice = None;
                                        cx.notify();
                                    }),
                                ),
                            ),
                    );
                }
                col.child(row)
            }
        };
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            // ドラッグは中央の外に出ても続ける（ウィンドウ全体で受ける）。
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            // 押し下げのたびに最初に消す（この後でメニューの外の押し下げが入れ直す）。
            .capture_any_mouse_down(cx.listener(|v, _, _, _| v.menu_dismissed = None))
            .size_full()
            .relative()
            .bg(theme::BACKGROUND)
            .text_color(theme::TEXT)
            .child(body)
            .children(self.slide_menu_view(cx))
            .children(self.insert_menu_view(cx))
            .children(self.palette_view(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Autosave, CommonCtx, CommonKey, Effects, FontSystem, History, MissingFonts, Phase,
        Presentation, Selection, UndoKey, Watcher, common_key, open_failed, pdf_name, pdf_path,
        step, undo_key,
    };
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    #[test]
    fn pdf_save_names() {
        assert_eq!(pdf_name(Path::new("/a/資料 A.pptx")), "資料 A.pdf");
        assert_eq!(pdf_path(PathBuf::from("/a/x")), PathBuf::from("/a/x.pdf"));
        assert_eq!(
            pdf_path(PathBuf::from("/a/x.PDF")),
            PathBuf::from("/a/x.PDF")
        );
    }

    #[test]
    fn selection_transform_undo_shortcuts() {
        // Mac: ⌘Z / ⇧⌘Z（secondary は ⌘）。Windows: Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z。
        assert_eq!(undo_key("z", true, false, true), Some(UndoKey::Undo));
        assert_eq!(undo_key("z", true, true, true), Some(UndoKey::Redo));
        assert_eq!(undo_key("y", true, false, true), None);
        assert_eq!(undo_key("y", true, false, false), Some(UndoKey::Redo));
        assert_eq!(undo_key("z", false, false, false), None);
        assert_eq!(undo_key("y", true, true, false), None);
    }

    #[test]
    fn common_keys_work_on_every_screen() {
        let none = || CommonCtx::default();
        assert_eq!(
            common_key("o", true, false, false, none()),
            Some(CommonKey::Open)
        );
        let loading = CommonCtx {
            loading: true,
            ..none()
        };
        assert_eq!(common_key("o", true, false, false, loading), None);
        assert_eq!(common_key("o", false, false, false, none()), None);
        assert_eq!(
            common_key("tab", false, false, false, none()),
            Some(CommonKey::FocusNext)
        );
        assert_eq!(
            common_key("tab", false, true, false, none()),
            Some(CommonKey::FocusPrev)
        );
        let typing = || CommonCtx {
            typing: true,
            notice: true,
            ..none()
        };
        assert_eq!(common_key("tab", false, false, false, typing()), None);
        assert_eq!(common_key("escape", false, false, false, typing()), None);
        let on_button = || CommonCtx {
            on_button: true,
            ..none()
        };
        assert_eq!(
            common_key("space", false, false, false, on_button()),
            Some(CommonKey::ButtonPress)
        );
        assert_eq!(
            common_key("enter", false, false, false, on_button()),
            Some(CommonKey::ButtonPress)
        );
        assert_eq!(common_key("space", false, false, false, none()), None);
        assert_eq!(
            common_key("escape", false, false, false, on_button()),
            Some(CommonKey::Unfocus)
        );
        let notice = CommonCtx {
            notice: true,
            on_button: true,
            ..none()
        };
        assert_eq!(
            common_key("escape", false, false, false, notice),
            Some(CommonKey::CloseNotice)
        );
        assert_eq!(common_key("escape", false, false, false, none()), None);
    }

    /// 編集中に開けないファイルを開いても、資料は捨てずに知らせで伝える。
    #[test]
    fn open_failure_keeps_ready_document() {
        let doc = super::Doc {
            path: PathBuf::from("/a/編集中.pptx"),
            presentation: Arc::new(Presentation::default()),
            package: None,
            base: Arc::new(Presentation::default()),
            legacy: false,
            autosave: Autosave::new(false),
            watcher: Watcher::new(None),
            fonts: Arc::new(Mutex::new(FontSystem::new())),
            slides: Vec::new(),
            next_id: 0,
            current: 0,
            missing: MissingFonts::default(),
            history: History::new(),
            effects: Effects::default(),
            selection: Selection::default(),
            gesture: None,
            text: None,
            text_drag: false,
            text_cache: None,
            cells: None,
            notes_view: None,
        };
        let mut phase = Phase::Ready(Box::new(doc));
        assert_eq!(
            open_failed(&mut phase, "開けません".into()).as_deref(),
            Some("開けません")
        );
        assert!(matches!(&phase, Phase::Ready(d) if d.path == Path::new("/a/編集中.pptx")));
        // 起動画面・読み込み中なら、起動画面に理由を出す。
        let mut phase = Phase::Loading;
        assert_eq!(open_failed(&mut phase, "開けません".into()), None);
        assert!(matches!(&phase, Phase::Start { error: Some(e) } if e == "開けません"));
    }

    #[test]
    fn step_stays_in_range() {
        assert_eq!(step("right", 0, 3), 1);
        assert_eq!(step("right", 2, 3), 2);
        assert_eq!(step("left", 0, 3), 0);
        assert_eq!(step("left", 2, 3), 1);
        assert_eq!(step("end", 0, 3), 2);
        assert_eq!(step("home", 2, 3), 0);
        assert_eq!(step("a", 1, 3), 1);
        assert_eq!(step("right", 0, 0), 0);
    }
}
