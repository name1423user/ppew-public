//! 1つの資料のウィンドウの中身。起動画面（最近開いたファイルと「開く」）と、
//! 編集画面の骨組み（レイアウト A: 道具バー・スライド一覧・中央・右パネル。SPEC 5章・9章、PLAN M2-T03）。
//!
//! 状態（`Phase`、ページ移動、右パネルの開閉 `ui::layout::RightPanel`）は描画と分けてあり、ウィンドウなしでテストできる。

use std::borrow::Cow;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyView, App, BorderStyle, Bounds, Context, Entity, FocusHandle, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions, Pixels, ScrollHandle,
    ScrollStrategy, SharedString, StyleRefinement, Subscription, Task, UniformListScrollHandle,
    Window, canvas, div, point, prelude::*, px, size,
};
use ppew_core::edit::{CellRange, History, Op};
use ppew_core::layout::{FontSystem, layout_slide};
use ppew_core::model::{Presentation, Rect as EmuRect, Slide};
use ppew_core::package::{Package, open_package_bytes};
use ppew_slides::autosave::{self, Autosave};
use ppew_slides::canvas::paint::{
    FontRegistry, MARGIN, PreparedSlide, paint_slide, prepare_fonts, slide_rect,
};
use ppew_slides::command_palette::{Entry, is_palette_key};
use ppew_slides::comments_panel;
use ppew_slides::connector;
use ppew_slides::external::{Stamp, Watcher};
use ppew_slides::link;
use ppew_slides::open::{Opened, open_first};
use ppew_slides::reader::{self as rd, Mode, Search, WheelPager};
use ppew_slides::selection_transform::{self as st, Align, Gesture, Selection};
use ppew_slides::slide_ops::{self, Effect, Effects, SlideMenu};
use ppew_slides::slideshow::presenter::Presenter;
use ppew_slides::slideshow::view::{Exit, Slideshow};
use ppew_slides::slideshow::{NO_SECOND_SCREEN, Show, audience_display};
use ppew_slides::text_editing as te;
use ppew_slides::ui::layout::{self as ly, Panels};
use ppew_slides::ui::missing_fonts::MissingFonts;
use ppew_slides::ui::recent;

use crate::theme;
use ppew_ui::button::{button, button_as};

#[path = "screen/mod.rs"]
mod screen;

mod animation;
mod clipboard;
mod close;
pub(crate) use close::set_app_menus;
mod comments;
mod find;
#[cfg(test)]
mod flow_tests;
#[cfg(test)]
mod keep_tests;
mod line;
mod linked;
mod menus;
mod notes;
mod palette;
mod panel;
mod practice;
mod preflight;
mod reading;
mod save;
mod text;
mod tidy;
mod versions;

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
    /// 一度も保存していない新しい資料の控え（`path` はその場所）。保存先を選ぶと `None`。
    draft: Option<ppew_ui::drafts::Draft>,
    /// 元のファイルに書けない間の編集の下書きと、書いた時の編集の回数。
    side: Option<(ppew_ui::drafts::Draft, u64)>,
    /// 編集は `history` を通して `Arc::make_mut` で行う（PDF・発表が持っている間は写しができる）。
    presentation: Arc<Presentation>,
    /// 開いた時のパッケージと、読み込み直後の資料モデル（保存で比べる元。D-015）。保存後も差し替えない。
    /// `base` は開いた時は `presentation` と同じ `Arc` で、最初の編集で写しが分かれる。
    package: Option<Arc<Package>>,
    /// つながった数字（D-167）と、読み込んだ時の一覧、直前に確かめた古い数字。
    links: Vec<ppew_core::links::Link>,
    loaded_links: Vec<ppew_core::links::Link>,
    stale: Option<Vec<ppew_slides::linked::Stale>>,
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
    /// 一覧で複数選んだスライド（昇順）。空なら今のスライドだけ。
    marked: Vec<usize>,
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
    /// この資料でコピーした図形・スライドと、その時のクリップボードの印。
    clip: Option<(String, clipboard::Clip)>,
}

impl Doc {
    /// 線を1本だけ選んでいれば、その番号と図形。
    fn single_line(&self) -> Option<(usize, &ppew_core::model::Shape)> {
        let &[i] = self.selection.shapes.as_slice() else {
            return None;
        };
        let s = self.slide()?.shapes.get(i)?;
        connector::is_connector(s).then_some((i, s))
    }

    /// 一覧で選んでいるスライド（昇順）。複数選んでいなければ今のスライドだけ。
    fn marked_slides(&self) -> Vec<usize> {
        if self.marked.len() > 1 && self.marked.contains(&self.current) {
            self.marked
                .iter()
                .copied()
                .filter(|&i| i < self.presentation.slides.len())
                .collect()
        } else {
            vec![self.current]
        }
    }

    /// 下書きを消す（本体に書けた・捨てると決めた時）。
    fn drop_side(&mut self) {
        if let Some((side, _)) = self.side.take() {
            side.remove();
        }
    }

    /// 名前を見せる・書き出し先を決める時の場所。保存前の新しい資料はホームの「無題.pptx」。
    fn shown_path(&self) -> PathBuf {
        if self.draft.is_none() {
            return self.path.clone();
        }
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        home.map_or_else(PathBuf::new, PathBuf::from)
            .join("無題.pptx")
    }

    /// 新しい資料が白紙の初期資料のまま（閉じる時に黙って控えを消してよい）。
    /// 控えは書いて読み戻した姿なので、白紙も同じ道を通して比べる。比べられなければ偽（消さない）。
    fn blank(&self) -> bool {
        let fresh = ppew_ooxml::save_presentation_new_to_vec(&slide_ops::blank_deck())
            .ok()
            .and_then(|(bytes, _)| open_package_bytes(bytes, &Default::default()).ok())
            .and_then(|pkg| ppew_ooxml::load_presentation(&pkg).ok());
        fresh.is_some_and(|f| {
            f.slide_size == self.presentation.slide_size && f.slides == self.presentation.slides
        })
    }

    /// 写真1枚だけを選んでいるか。
    fn picture_only(&self) -> bool {
        let [i] = self.selection.shapes[..] else {
            return false;
        };
        self.slide()
            .and_then(|s| s.shapes.get(i))
            .is_some_and(|s| matches!(s.kind, ppew_core::model::ShapeKind::Picture(_)))
    }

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

    /// 今の版の配置が済んだ絵（発表がそのまま使う）。
    fn ready(&self) -> Vec<Option<Arc<PreparedSlide>>> {
        self.slides
            .iter()
            .map(|s| s.prepared.clone().filter(|_| s.laid == Some(s.version)))
            .collect()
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

/// 線の端を (start→now) だけ動かす操作。
fn line_end_op(doc: &Doc, end: usize, start: (i64, i64), now: (i64, i64)) -> Option<Op> {
    let (i, line) = doc.single_line().filter(|_| start != now)?;
    let at = connector::endpoints(line).get(end).copied()?;
    let to = (at.0 + now.0 - start.0, at.1 + now.1 - start.1);
    let new = connector::moved_end(doc.slide()?, line, end, to);
    (new != *line).then(|| Op::ReplaceShape {
        shape: ppew_core::edit::ShapeAddr::top(doc.current, i),
        new: Box::new(new),
    })
}

impl Render for DraggedSlide {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_sm()
            .bg(theme::SLIDES.tint)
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
    /// 写真の元の大きさの復号を捨てた時に開いていた1枚（`PreparedSlide` の場所）。
    released_for: usize,
    recent: Vec<PathBuf>,
    /// 保存していないまま残った新しい資料（起動画面に出す）。
    drafts: Vec<(PathBuf, u128)>,
    panels: Panels,
    list_scroll: UniformListScrollHandle,
    /// スライドをつかんで一覧の端にいる間の、1回に送る量（0 は送らない）と、その繰り返し。
    list_autoscroll: f32,
    list_autoscroll_task: Option<Task<()>>,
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
    /// 中央の欄の大きさ（拡大したときの紙の置き方に使う）。
    viewport: Rc<Cell<(f32, f32)>>,
    /// 中央のスクロールと、前に描いたときの倍率（変わったら見ている所が動かないように直す）。
    center_scroll: ScrollHandle,
    shown_zoom: Cell<f32>,
    /// ノート欄（M7-T03）の開け閉めと、ノートの紙を描いた場所。
    notes: ppew_slides::notes_pane::NotesPane,
    /// ノートの欄の高さ（論理ピクセル。この起動の間だけ覚える）。
    notes_h: f32,
    /// 境目を引いている間の、押した所の y と、その時の高さ。
    notes_drag: Option<(f32, f32)>,
    notes_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// ノート欄のスクロールと、最後に見えるようにしたカーソルの位置。
    notes_scroll: gpui::ScrollHandle,
    /// コメントの一覧の送り。
    comment_scroll: ScrollHandle,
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
    /// 編集モード・閲覧モード（AC-032）と、閲覧モードのズーム・スクロール・検索。
    mode: Mode,
    zoom: f32,
    wheel: WheelPager,
    search: Search,
    /// 編集モードの検索と置換の欄（出している間だけ `Some`）と、今のスライドの当たりの強調の層。
    find: Option<ppew_slides::find_replace::FindReplace>,
    find_layer: Option<(find::LayerKey, Option<Arc<PreparedSlide>>)>,
    /// スライド一覧の右クリックメニュー（M5-T01）。
    slide_menu: Option<SlideMenu>,
    /// 中央の右クリックメニューの場所（開いている間は `menu` が `Context`）。
    context: menus::CanvasMenu,
    /// 「挿入」の表のマス目で選んでいる大きさ（行, 列。(0, 0) は未選択）と、マス目の焦点。
    table_pick: (usize, usize),
    grid: FocusHandle,
    /// 開いているプルダウンと、その間の焦点。
    menu: Option<screen::Menu>,
    over: FocusHandle,
    /// 題名の帯をつかんでいる（動かしたら窓を動かす）。
    moving: bool,
    /// 最後に触ったのがスライド一覧（Delete・⌘D がスライドに効く）。
    list_active: bool,
    /// 「動き」の欄で中身を開いている効果の番号。
    anim_open: Option<usize>,
    /// 閉じる前の問い（中は保存できない理由）。`closing` は問いと「別名で保存」の間。
    close_ask: Option<Option<String>>,
    closing: bool,
    /// 「読み直す」で未保存の編集を捨ててよいか聞いている。
    reload_ask: bool,
    /// 「捨てて閉じる」を選んだ（終了の直前にも書かない）。
    discarded: bool,
    /// コマンド検索で行き先を試している間の、元のスライドと選択。
    preview: Option<(usize, Selection)>,
    /// 開いている「前の版をのぞく」。
    versions: Option<versions::Versions>,
    /// 開いている「練習の記録」と「ばらつきをそろえる」。
    report: Option<practice::Report>,
    /// 練習中の計測と、途中でやめた時に残すか聞いている記録。
    practice_run: Option<Rc<std::cell::RefCell<ppew_slides::practice::Recorder>>>,
    practice_ask: Option<Vec<(usize, u32)>>,
    tidy: Option<tidy::Tidy>,
    /// 開いている「出す前の点検」の一覧（UX-02）。
    preflight: Option<Vec<ppew_slides::preflight::Finding>>,
    /// 自分が最後に書いた形。裏の保存と閉じる前の保存が同時に書かないための鍵も兼ねる。
    written: Arc<Mutex<Option<Stamp>>>,
    /// 予約した自動保存（予約し直すと前のものは捨てる）。
    autosave_task: Option<Task<()>>,
    /// 予約した下書き（書く編集の回数ごと）。
    draft_task: Option<(u64, Task<()>)>,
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

/// 発表を始めるキー（F5 / ⌘Enter、Ctrl+Enter）。Shift を足すと今のスライドから（値は真）。
fn show_key(key: &str, secondary: bool, shift: bool, alt: bool) -> Option<bool> {
    let hit = match key {
        "f5" => !secondary,
        "enter" => secondary,
        _ => false,
    };
    (hit && !alt).then_some(shift)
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
            released_for: 0,
            recent: recent::load(),
            drafts: ppew_slides::autosave::drafts(),
            panels: ly::load(),
            list_scroll: UniformListScrollHandle::new(),
            list_autoscroll: 0.,
            list_autoscroll_task: None,
            show: None,
            present_on_open: present,
            notice: None,
            exporting: false,
            center: Rc::default(),
            viewport: Rc::default(),
            center_scroll: ScrollHandle::new(),
            shown_zoom: Cell::new(1.0),
            notes: Default::default(),
            notes_h: ppew_slides::notes_pane::PANE_H,
            notes_drag: None,
            notes_bounds: Rc::default(),
            notes_scroll: gpui::ScrollHandle::new(),
            comment_scroll: ScrollHandle::new(),
            notes_caret: None,
            comment_focus: Default::default(),
            started: Instant::now(),
            blink_epoch: Instant::now(),
            blink: None,
            line: None,
            commands: Vec::new(),
            mode: Mode::Edit,
            zoom: 1.0,
            wheel: WheelPager::default(),
            search: Search::default(),
            find: None,
            find_layer: None,
            slide_menu: None,
            context: Default::default(),
            table_pick: (0, 0),
            grid: cx.focus_handle().tab_stop(true),
            menu: None,
            over: cx.focus_handle(),
            moving: false,
            list_active: false,
            anim_open: None,
            close_ask: None,
            closing: false,
            reload_ask: false,
            discarded: false,
            versions: None,
            report: None,
            practice_run: None,
            practice_ask: None,
            tidy: None,
            preflight: None,
            preview: None,
            written: Arc::default(),
            autosave_task: None,
            draft_task: None,
            watch_task: None,
        };
        v.notes = ppew_slides::notes_pane::NotesPane::new(v.panels.notes);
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
        let before = self.edits_now(cx);
        let ts = cx.text_system().clone();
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
                        && !autosave::is_draft(&path)
                        && let Err(e) = recent::record(&path)
                    {
                        eprintln!("最近開いたファイルを記録できませんでした: {e}");
                    }
                    // フォント名の一覧がまだなら、UI スレッドではなくここで待つ。
                    prepare_fonts(&ts);
                    (opened, path)
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                // 読み込み中の編集は入れ替えで捨てない。
                if opened.is_ok() && v.edits_now(cx) != before {
                    v.notify(autosave::MSG_NOT_REOPENED, true, cx);
                } else {
                    v.opened(path, opened, window, cx);
                }
            });
        })
        .detach();
    }

    /// 打ちかけを当てた後の、今の資料の編集の回数。
    fn edits_now(&mut self, cx: &mut Context<Self>) -> Option<u64> {
        self.settle_input(cx);
        match &self.phase {
            Phase::Ready(d) => Some(d.autosave.edits()),
            _ => None,
        }
    }

    /// 画面から開く（⌘O・文書名のメニュー）。資料を開いている窓はそのままにして、新しい窓で開く
    /// （予約中の自動保存と元に戻すの履歴を捨てないため）。
    fn open_from_menu(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            self.open(path, window, cx);
            return;
        };
        if ppew_slides::external::same_file(&doc.path, &path) {
            self.notify("このファイルはこの窓で開いています", false, cx);
            return;
        }
        cx.defer(move |cx| crate::open_window(Some(path), false, cx));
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
                let _ = this.update_in(cx, |v, window, cx| v.open_from_menu(path, window, cx));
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
                self.drafts = autosave::drafts();
                if let Some(error) = open_failed(&mut self.phase, e) {
                    self.notify(error, true, cx);
                }
                cx.notify();
                return;
            }
        };
        // 控えは、ほかの窓が持っていたら開かない（二重に書かない）。
        let draft = if autosave::is_draft(&path) {
            match ppew_ui::drafts::Draft::claim(path.clone()) {
                Ok(d) => Some(d),
                Err(e) => {
                    self.notify(e.to_string(), true, cx);
                    return;
                }
            }
        } else {
            None
        };
        match (&draft, path.file_name()) {
            (Some(_), _) => window.set_window_title("無題"),
            (None, Some(name)) => window.set_window_title(&name.to_string_lossy()),
            (None, None) => {}
        }
        window.focus(&self.focus, cx);
        self.line = None;
        self.versions = None;
        self.report = None;
        self.practice_run = None;
        self.practice_ask = None;
        self.tidy = None;
        self.preflight = None;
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
        let links = opened
            .package
            .as_ref()
            .map(ppew_ooxml::load_links)
            .unwrap_or_default();
        let mut doc = Doc {
            loaded_links: links.clone(),
            links,
            stale: None,
            path,
            draft,
            side: None,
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
            marked: Vec::new(),
            gesture: None,
            text: None,
            text_drag: false,
            text_cache: None,
            cells: None,
            notes_view: None,
            clip: None,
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
    /// 開いている1枚が変わったら、ほかの写真の元の大きさの復号を捨てる。一覧で見えていない写しは圧縮だけにする。
    /// 発表の間は次の枚の先読みがあるので捨てない。
    // mutants: untested — GPUI の Window が要る。手動確認待ち
    fn release_photos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let Some(slide) = doc.prepared(doc.current) else {
            return;
        };
        let key = Arc::as_ptr(&slide) as usize;
        if self.show.is_none() && self.released_for != key {
            self.released_for = key;
            self.registry.release_full(&slide, window, cx);
        }
        // 一覧で見えている行（前後1行の余裕）と、開いている1枚の写しだけを広げておく。
        let scroll = self.list_scroll.0.borrow().base_handle.clone();
        let row = ppew_slides::ui::layout::THUMB_ROW_H;
        let first = (-f32::from(scroll.offset().y) / row).max(0.0) as usize;
        let count = (f32::from(scroll.bounds().size.height) / row).ceil() as usize + 1;
        let mut keep: Vec<_> = (first.saturating_sub(1)..=first + count)
            .filter_map(|i| doc.prepared(i))
            .collect();
        keep.push(slide);
        if self.show.is_none() {
            self.registry.release_thumbs(&keep, window, cx);
        }
    }

    /// `i` 枚目の配置を裏で始める（今の版が済み・作業中なら何もしない）。
    fn ensure(&mut self, i: usize, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let (Some(slot), Some(slide)) = (doc.slides.get_mut(i), doc.presentation.shown_slide(i))
        else {
            return;
        };
        if slot.laid == Some(slot.version) || slot.pending == Some(slot.version) {
            return;
        }
        let (id, version) = (slot.id, slot.version);
        slot.pending = Some(version);
        // 番号は裏の作業中に変わりうるので、その時点の1枚を写して渡す（画像は Arc なので軽い）。
        let slide = slide.into_owned();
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
        self.list_active = false;
        let touched = connector::touched(&doc.presentation.slides, &ops);
        let result = doc
            .history
            .apply_group(Arc::make_mut(&mut doc.presentation), ops.clone());
        match result {
            Ok(()) => {
                let effects = doc.effects.applied(&ops);
                self.after_edit(effects, false, cx);
                self.follow_lines(&touched, cx);
            }
            Err(e) => self.notify(e.to_string(), true, cx),
        }
    }

    /// 動かした・消した図形につないだ線を合わせる。直前の変更と同じ1回の「元に戻す」に入れる。
    fn follow_lines(&mut self, touched: &[(usize, u32, bool)], cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let ops = connector::follow_touched(&doc.presentation.slides, touched);
        if ops.is_empty() {
            return;
        }
        let pres = Arc::make_mut(&mut doc.presentation);
        match doc.history.apply_merged(pres, ops.clone()) {
            Ok(()) => {
                let effects = doc.effects.merged(&ops);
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
        // 重ね順を戻すと番号が入れ替わるので、選んでいる図形は ID で追いかける。
        let ids: Vec<Option<u32>> = doc
            .selection
            .shapes
            .iter()
            .map(|&i| doc.slide().and_then(|s| s.shapes.get(i)).map(|s| s.id))
            .collect();
        let at = doc.current;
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
                if let Some(slide) = doc.presentation.slides.get(at) {
                    for (i, id) in doc.selection.shapes.iter_mut().zip(ids) {
                        if slide.shapes.get(*i).map(|s| s.id) != id
                            && let Some(j) = slide.shapes.iter().position(|s| Some(s.id) == id)
                        {
                            *i = j;
                        }
                    }
                }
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
            doc.marked.clear();
            doc.text = None;
            doc.cells = None;
        }
        doc.text_cache = None;
        let reordered = effects
            .iter()
            .any(|e| !matches!(e, Effect::Dirty(_) | Effect::Notes(_)));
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
                Effect::All => None,
            };
        }
        let count = doc.slides.len();
        // 並びが変わると番号がずれるので、番号の欄のある枚は描き直す。
        if reordered {
            for (i, slot) in doc.slides.iter_mut().enumerate() {
                if matches!(doc.presentation.shown_slide(i), Some(Cow::Owned(_))) {
                    slot.version += 1;
                }
            }
        }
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
        doc.marked.clear();
        if next != doc.current && next < doc.slides.len() {
            // 打っていない新しい枠は、移る前に消す。
            self.drop_fresh_box(cx);
            let Phase::Ready(doc) = &mut self.phase else {
                return;
            };
            doc.current = next;
            doc.selection = Selection::default();
            doc.gesture = None;
            doc.text = None;
            doc.text_cache = None;
            doc.cells = None;
            self.anim_open = None;
            // 右パネルの欄は前のスライドの図形を指しているので閉じる（閲覧モードの検索は残す）。
            if matches!(
                &self.line,
                Some(line::Line {
                    target: line::LineTarget::Field { .. } | line::LineTarget::Size { .. },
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
        if self.close_ask.is_some() || self.reload_ask {
            // 問いの間は資料に渡さない。ボタンに焦点が無い Enter は、失う物の無い「別名で保存」。
            if ks.key == "enter" && self.over.is_focused(window) {
                if self.close_ask.is_some() {
                    self.close_save_as(window, cx);
                } else {
                    self.reload_answer(ppew_slides::external::ReloadChoice::SaveAs, window, cx);
                }
            }
            cx.stop_propagation();
            return;
        }
        if self.practice_ask.is_some() {
            if ks.key == "escape" {
                self.answer_partial_practice(false, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.report.is_some() || self.tidy.is_some() || self.preflight.is_some() {
            // 出ている間は資料に渡さない（Esc は発表を閉じた直後でも効く）。
            if ks.key == "escape" {
                self.close_report(window, cx);
                self.close_tidy(window, cx);
                self.close_preflight(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.versions.is_some() {
            self.versions_key(event, window, cx);
            return;
        }
        if self.menu.is_some() {
            // プルダウンが Esc・↑↓・Tab を受ける。ほかのキーは資料に渡さない（⌘K はメニューを閉じて開く）。
            if !is_palette_key(&ks.key, m.secondary(cx), m.shift) {
                return;
            }
            self.close_menu(window, cx);
        }
        if self.menu_key(&ks.key, m.secondary(cx), cx) {
            cx.stop_propagation();
            return;
        }
        let editing_text = matches!(&self.phase, Phase::Ready(d) if d.text.is_some());
        // 紙に焦点がある時の Tab / Shift+Tab は、図形を順に選ぶ（PowerPoint と同じ）。
        if ks.key == "tab"
            && !m.secondary(cx)
            && !m.control
            && !m.alt
            && self.line.is_none()
            && !editing_text
            && self.focus.is_focused(window)
            && self.select_next_shape(m.shift, cx)
        {
            cx.stop_propagation();
            return;
        }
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
        if ks.key == "p" && m.secondary(cx) && !m.shift {
            self.run_command(ppew_slides::command_palette::Command::Print, window, cx);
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
        if let Some(from_current) = show_key(&ks.key, m.secondary(cx), m.shift, m.alt) {
            let from = match &self.phase {
                Phase::Ready(doc) if from_current => doc.current,
                _ => 0,
            };
            self.start_show(from, window, cx);
            cx.stop_propagation();
            return;
        }
        // 図形を選んで打った文字は、入力の経路へ流す（空白でページを送らない）。
        if !m.secondary(cx)
            && !m.control
            && ks
                .key_char
                .as_ref()
                .is_some_and(|c| !c.chars().any(char::is_control))
            && self.type_target().is_some()
        {
            return;
        }
        if self.clipboard_key(&ks.key, m.secondary(cx), m.shift || m.alt, cx) {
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
        if ks.key == "s" && m.secondary(cx) && m.shift && !m.alt {
            self.run_command(ppew_slides::command_palette::Command::SaveAs, window, cx);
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
        // Ctrl+M: 新しいスライド（PowerPoint と同じ。Mac でも Control。⌘M は窓をしまうキー）
        if ks.key == "m"
            && m.control
            && !m.platform
            && !m.shift
            && !m.alt
            && self.mode.allows_edit()
        {
            if editing {
                self.exit_text(cx);
            }
            self.add_slide(None, cx);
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
        // 一覧を選んでいて図形を選んでいなければ、⌘A はスライドをすべて選ぶ
        if ks.key == "a"
            && m.secondary(cx)
            && !m.shift
            && !m.alt
            && self.list_active
            && doc.selection.is_empty()
        {
            doc.marked = (0..doc.slides.len()).collect();
            cx.notify();
            cx.stop_propagation();
            return;
        }
        // ⌘A / Ctrl+A: このスライドの図形をすべて選ぶ（飾りは除く）
        if ks.key == "a" && m.secondary(cx) && !m.shift && !m.alt {
            if let Some(slide) = doc.slide() {
                doc.selection.shapes = slide
                    .shapes
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| !s.inherited)
                    .map(|(i, _)| i)
                    .collect();
                doc.cells = None;
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        if ks.key == "escape" {
            doc.selection = Selection::default();
            doc.marked.clear();
            doc.gesture = None;
            doc.cells = None;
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

    /// 「複製」: 選んでいるスライドを、その次に写す。
    fn duplicate_slide(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let at = doc.marked_slides();
        let (ops, picked) = slide_ops::duplicate_ops(&doc.presentation.slides, &at);
        self.edit(ops, cx);
        self.mark(picked, cx);
    }

    /// 「削除」: 選んでいるスライドを消す（元に戻せる）。
    fn delete_slide(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        if doc.slides.is_empty() {
            return;
        }
        let at = doc.marked_slides();
        self.edit(slide_ops::delete_ops(&at), cx);
        if let Some(&first) = at.first()
            && let Phase::Ready(doc) = &self.phase
        {
            let next = slide_ops::after_delete(first, doc.slides.len());
            self.go(next, cx);
        }
    }

    /// 一覧のドラッグで `from` を `to` の行へ動かし、動かした枚を表示する。選んだスライドをつかんだら
    /// まとめて動かす。
    fn drop_slide(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let at = doc.marked_slides();
        if at.len() > 1 && at.contains(&from) {
            if let Some((ops, picked)) = slide_ops::move_many_ops(doc.slides.len(), &at, from, to) {
                self.edit(ops, cx);
                self.mark(picked, cx);
            }
        } else if let Some(op) = slide_ops::move_op(from, to, doc.slides.len()) {
            self.edit(vec![op], cx);
            self.go(to, cx);
        }
    }

    /// スライド `picked`（昇順）を選んで、その先頭を表示する。
    fn mark(&mut self, picked: Vec<usize>, cx: &mut Context<Self>) {
        let Some(&first) = picked.first() else {
            return;
        };
        self.go(first, cx);
        if let Phase::Ready(doc) = &mut self.phase {
            doc.marked = if picked.len() > 1 { picked } else { Vec::new() };
        }
        cx.notify();
    }

    /// 一覧の行を押した。⌘ / Ctrl は1枚ずつ足し外し、Shift は今のスライドからその行まで。
    fn click_slide(&mut self, i: usize, secondary: bool, shift: bool, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        if i >= doc.slides.len() {
            return;
        }
        if shift {
            let now = doc.current;
            doc.marked = (now.min(i)..=now.max(i)).collect();
        } else if secondary {
            let mut set = doc.marked_slides();
            match set.binary_search(&i) {
                Ok(at) if set.len() > 1 => {
                    set.remove(at);
                }
                Ok(_) => {}
                Err(at) => set.insert(at, i),
            }
            if set.contains(&doc.current) {
                doc.marked = set;
            } else if let Some(&next) = set.first() {
                self.go(next, cx);
                if let Phase::Ready(doc) = &mut self.phase {
                    doc.marked = set;
                }
            }
        } else {
            doc.marked.clear();
            self.go(i, cx);
        }
        cx.notify();
    }

    /// Tab で次の図形（`back` なら前）を選ぶ。端まで来たら選択を外して偽を返し、焦点の移動に任せる
    /// （キーボードで道具へ行けなくならないように）。
    fn select_next_shape(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        if self.reading() {
            return false;
        }
        let Phase::Ready(doc) = &mut self.phase else {
            return false;
        };
        let Some(slide) = doc.presentation.slides.get(doc.current) else {
            return false;
        };
        let all: Vec<usize> = (0..slide.shapes.len())
            .filter(|&i| !slide.shapes[i].inherited)
            .collect();
        let now = doc
            .selection
            .shapes
            .last()
            .and_then(|s| all.iter().position(|i| i == s));
        let next = match now {
            None if back => return false,
            None => all.first(),
            Some(at) if back => at.checked_sub(1).and_then(|at| all.get(at)),
            Some(at) => all.get(at + 1),
        };
        doc.cells = None;
        doc.selection.shapes = next.copied().into_iter().collect();
        self.list_active = false;
        cx.notify();
        next.is_some()
    }

    /// 中央のスライドの白地の位置（論理ピクセルの 左, 上, 右, 下）。
    fn slide_area(&self, doc: &Doc) -> Option<(f32, f32, f32, f32)> {
        let bounds = self.center.get()?;
        let prepared = doc.prepared(doc.current)?;
        let (_, a) = slide_rect(&prepared.list, bounds, MARGIN)?;
        Some((a.x0, a.y0, a.x1, a.y1))
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((from, height)) = self.notes_drag {
            if event.pressed_button == Some(MouseButton::Left) {
                let max = f32::from(window.viewport_size().height) * 0.6;
                self.notes_h = (height + from - f32::from(event.position.y))
                    .min(max)
                    .max(ppew_slides::notes_pane::PANE_H);
                cx.notify();
                return;
            }
            self.notes_drag = None;
        }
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
        if let Phase::Ready(doc) = &mut self.phase {
            let shift = event.modifiers.shift != doc.picture_only();
            if let Some(g) = &mut doc.gesture {
                g.update(p, shift);
            }
            cx.notify();
        }
    }

    /// ボタンを離した: 囲んだ図形を選ぶか、動かした結果を1回分として適用する。
    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.notes_drag = None;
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
        if let Gesture::End { end, start, now } = g {
            let ops = line_end_op(doc, end, start, now);
            cx.notify();
            self.edit(ops.into_iter().collect(), cx);
            return;
        }
        let ops = g
            .preview(&doc.selection.rects(slide))
            .map(|rects| st::transform_ops(slide, doc.current, &doc.selection, &rects))
            .unwrap_or_default();
        cx.notify();
        self.edit(ops, cx);
    }

    /// 印刷（⌘P）: 一時フォルダに書き出して閲覧ソフトで開く。
    fn print(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let name = pdf_name(&doc.shown_path());
        match ppew_ui::print::temp_pdf(name.trim_end_matches(".pdf")) {
            Ok(path) => self.write_pdf(path, true, cx),
            Err(e) => self.notify(e, true, cx),
        }
    }

    /// 全スライドを裏で `path` に書き出す。`open` なら続けて閲覧ソフトで開く。
    fn write_pdf(&mut self, path: PathBuf, open: bool, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        if self.exporting {
            return;
        }
        let (pres, fonts) = (doc.presentation.clone(), doc.fonts.clone());
        self.exporting = true;
        self.notify("PDF に書き出しています…", false, cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    ppew_ui::files::keep_before_overwrite(
                        autosave::backup_dir().as_deref(),
                        &path,
                        "slides",
                        "pdf",
                    )?;
                    {
                        let mut fonts = fonts.lock().unwrap_or_else(|e| e.into_inner());
                        ppew_core::pdf::export_presentation(
                            &pres,
                            &mut fonts,
                            &path,
                            ppew_ui::files::Existing::BackedUp,
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    if open {
                        ppew_ui::print::open(&path)?;
                    }
                    Ok::<(), String>(())
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.exporting = false;
                match result {
                    Ok(()) if open => v.notify(ppew_ui::print::MSG_OPENED, false, cx),
                    Ok(()) => v.notify("PDF に書き出しました", false, cx),
                    Err(e) => v.notify(e, true, cx),
                }
            });
        })
        .detach();
    }

    /// 「PDF」: 保存先を選んで、全スライドを裏で PDF に書き出す（AC-014）。
    fn export_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        if self.exporting {
            return;
        }
        let shown = doc.shown_path();
        let dir = shown.parent().map(Path::to_path_buf).unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&pdf_name(&shown)));
        cx.spawn_in(window, async move |this, cx| {
            let typed = match rx.await {
                Ok(Ok(Some(path))) => path,
                Ok(Err(e)) => {
                    eprintln!("保存先の選択画面を出せませんでした: {e:#}");
                    let _ = this.update(cx, |v, cx| {
                        v.notify("保存先の選択画面を出せませんでした", true, cx)
                    });
                    return;
                }
                _ => return, // 取り消した
            };
            let path = ppew_ui::files::pdf_path(&typed);
            let _ = this.update(cx, |v, cx| {
                if ppew_ui::files::renamed_onto_existing(&typed, &path) {
                    v.notify(ppew_ui::files::msg_renamed_exists(&path), true, cx);
                } else {
                    v.write_pdf(path, false, cx);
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
        self.close_menus();
        self.list_active = false;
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
                .and_then(|(x, y)| link::link_at(slide, x, y))
                // 発表の中の移動は発表でだけ効く。
                .filter(|u| !u.starts_with("ppaction:"));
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
        // 線を1本だけ選んでいれば、8つのつまみの代わりに両端を動かす
        let line = doc.single_line();
        let end = line.and_then(|(_, s)| {
            connector::endpoints(s)
                .iter()
                .position(|e| (e.0 - p.0).abs() <= tol && (e.1 - p.1).abs() <= tol)
        });
        let handle = st::bounds(&doc.selection.rects(slide))
            .filter(|_| line.is_none())
            .and_then(|b| st::handle_at(&b, p.0, p.1, tol));
        let hit = st::hit(slide, p.0, p.1);
        // 表を押したら、そのマスを覚える（行・列の削除などの対象）。
        let cell = te::text_target_at(&doc.presentation, doc.current, p)
            .filter(|t| t.shape.path.len() == 1)
            .and_then(|t| Some((t.shape.path[0], t.cell?)));
        if let Some(end) = end
            && let Phase::Ready(doc) = &mut self.phase
        {
            doc.gesture = Some(Gesture::End {
                end,
                start: p,
                now: p,
            });
            cx.notify();
            return;
        }
        if handle.is_none() && self.text_mouse_down(p, (x, y), m.shift, event.click_count, cx) {
            return;
        }
        // 何も無い所のダブルクリック: その場にテキストボックスを作る。
        let on_paper = (area.0..=area.2).contains(&x) && (area.1..=area.3).contains(&y);
        if event.click_count == 2 && hit.is_none() && handle.is_none() && !m.shift && on_paper {
            self.text_box_at(p, cx);
            return;
        }
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        // Shift+クリック: 選んでいる表の覚えたマスから、押したマスまでを範囲にする。
        if m.shift
            && handle.is_none()
            && let (Some((i, last)), Some((j, r))) = (cell, &mut doc.cells)
            && (*j == i && hit == Some(i) && doc.selection.shapes == [i])
        {
            r.last = last;
            cx.notify();
            return;
        }
        if handle.is_none() {
            doc.cells = None;
        }
        // 写真は PowerPoint と同じく、角のつまみで縦横比を保つ（Shift で自由に）
        let photo = doc.picture_only();
        doc.gesture = Some(if let Some(handle) = handle {
            Gesture::Resize {
                handle,
                start: p,
                now: p,
                keep_ratio: m.shift != photo,
            }
        } else {
            doc.selection.click(hit, m.shift);
            if let Some((i, c)) = cell
                && hit == Some(i)
                && doc.selection.shapes == [i]
            {
                doc.cells = Some((i, CellRange { first: c, last: c }));
            }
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

    /// 「発表」: `from` 枚目からスライドショーを全画面で始める。Esc で編集画面に戻る。
    fn start_show(&mut self, from: usize, window: &mut Window, cx: &mut Context<Self>) {
        // mutants: untested — GPUI の Window・Context の配線（Show::new と begin_show は別にテスト済み）
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let (pres, fonts) = (doc.presentation.clone(), doc.fonts.clone());
        let package = doc.package.clone();
        let ready = doc.ready();
        let Some(show) = Show::new_at(pres, Instant::now(), from) else {
            return; // 発表するスライドが無い（すべて非表示）
        };
        let show = cx.new(|cx| Slideshow::new(show, fonts, package, ready, window, cx));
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
        let ready = doc.ready();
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
                let e = cx.new(|cx| Slideshow::new(show, f, package.clone(), ready.clone(), w, cx));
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
                let e = cx.new(|cx| Slideshow::new(show, f, package.clone(), ready, window, cx));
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
        // 発表で復号した写真も、次の描き直しで捨てる。
        self.released_for = 0;
        window.focus(&self.focus, cx);
        self.ask_partial_practice(window, cx);
        cx.notify();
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
    /// 何も打っていないタイトル・本文の枠。
    empty: Vec<EmuRect>,
    marquee: Option<EmuRect>,
    /// 表の選んだセルの範囲。
    cells: Option<EmuRect>,
    /// 線を1本だけ選んでいるときの両端（枠とつまみの代わりに出す）。
    line: Option<[(i64, i64); 2]>,
}

impl Overlay {
    fn new(doc: &Doc) -> Self {
        let size = doc.size();
        let Some(slide) = doc.slide() else {
            return Self {
                size,
                shapes: Vec::new(),
                empty: Vec::new(),
                marquee: None,
                cells: None,
                line: None,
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
        let line = doc.single_line().map(|(_, s)| {
            let moved = match doc.gesture {
                Some(Gesture::End { end, start, now }) => match line_end_op(doc, end, start, now) {
                    Some(Op::ReplaceShape { new, .. }) => Some(connector::endpoints(&new)),
                    _ => None,
                },
                Some(Gesture::Move { start, now }) => Some(
                    connector::endpoints(s).map(|p| (p.0 + now.0 - start.0, p.1 + now.1 - start.1)),
                ),
                _ => None,
            };
            moved.unwrap_or_else(|| connector::endpoints(s))
        });
        Self {
            size,
            line,
            shapes: if line.is_some() { Vec::new() } else { shapes },
            empty: st::empty_placeholders(slide),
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
        for r in &self.empty {
            window.paint_quad(gpui::outline(
                to_bounds(r),
                theme::TEXT_MUTED,
                BorderStyle::Dashed,
            ));
        }
        for r in &self.shapes {
            window.paint_quad(gpui::outline(
                to_bounds(r),
                theme::SLIDES.accent,
                BorderStyle::Solid,
            ));
        }
        let knobs: Vec<(i64, i64)> = match (self.line, st::bounds(&self.shapes)) {
            (Some(ends), _) => ends.to_vec(),
            (None, Some(b)) => st::Handle::ALL.iter().map(|h| h.point(&b)).collect(),
            (None, None) => Vec::new(),
        };
        for (hx, hy) in knobs {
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
                theme::SLIDES.accent,
                BorderStyle::Solid,
            ));
        }
        if let Some(c) = &self.cells {
            let mut fill = theme::SLIDES.accent;
            fill.a = 0.25;
            window.paint_quad(gpui::fill(to_bounds(c), fill));
        }
        if let Some(m) = &self.marquee {
            window.paint_quad(gpui::outline(
                to_bounds(m),
                theme::SLIDES.accent,
                BorderStyle::Dashed,
            ));
        }
    }
}

/// 一覧の1枚の絵。中身が同じ間は前の回の描画を使い回す（ドラッグや入力のたびに塗り直さない）。
fn slide_view(slide: Arc<PreparedSlide>, margin: f32) -> impl IntoElement {
    Thumb { slide, margin }
}

/// 絵を覚えておくビュー。`slide` を持っている間は同じ場所に別の絵が来ないので、場所を鍵にできる。
#[derive(IntoElement)]
struct Thumb {
    slide: Arc<PreparedSlide>,
    margin: f32,
}

impl RenderOnce for Thumb {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = Arc::as_ptr(&self.slide) as usize;
        let view = window.use_keyed_state(("thumb", key), cx, |_, _| self);
        AnyView::from(view).cached(StyleRefinement::default().size_full())
    }
}

impl Render for Thumb {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (slide, margin) = (self.slide.clone(), self.margin);
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| paint_slide(&slide, bounds, margin, window, cx),
        )
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Autosave, CommonCtx, CommonKey, Effects, FontSystem, History, MissingFonts, Phase,
        Presentation, Selection, UndoKey, Watcher, common_key, open_failed, pdf_name, step,
        undo_key,
    };
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    #[test]
    fn pdf_save_names() {
        assert_eq!(pdf_name(Path::new("/a/資料 A.pptx")), "資料 A.pdf");
        assert_eq!(
            ppew_ui::files::pdf_path(&PathBuf::from("/a/x")),
            PathBuf::from("/a/x.pdf")
        );
        // 資料のファイルを選んでも、PDF で上書きしない。
        for name in ["x.pptx", "x.ppt", "報告2026.12"] {
            let got = ppew_ui::files::pdf_path(&PathBuf::from(format!("/a/{name}")));
            assert_eq!(got, PathBuf::from(format!("/a/{name}.pdf")));
        }
        assert_eq!(
            ppew_ui::files::pdf_path(&PathBuf::from("/a/x.PDF")),
            PathBuf::from("/a/x.PDF")
        );
        assert_eq!(
            ppew_ui::files::pdf_path(&PathBuf::from("/a/x.PDF")),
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
            draft: None,
            side: None,
            presentation: Arc::new(Presentation::default()),
            package: None,
            links: Vec::new(),
            loaded_links: Vec::new(),
            stale: None,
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
            marked: Vec::new(),
            gesture: None,
            text: None,
            text_drag: false,
            text_cache: None,
            cells: None,
            notes_view: None,
            clip: None,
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
