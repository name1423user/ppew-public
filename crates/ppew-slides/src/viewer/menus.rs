//! スライド一覧（PLAN M5-T01）と中央の右クリックメニューの操作、挿入（M5-T02）。
//!
//! 決まり（メニューの項目とキー、足す図形の形と置き場所、画像の判定）は
//! `ppew_slides::slide_ops::SlideMenu` と `ppew_slides::insert`。見た目は `screen/`。
//! 閲覧モードではどちらもしない（編集の入口 `edit` も閲覧モードでは何もしない。AC-032）。

use std::path::PathBuf;

use gpui::{Context, ExternalPaths, MouseDownEvent, PathPromptOptions, Pixels, Point, Window};
use ppew_core::edit::{ShapeAddr, TextTarget};
use ppew_slides::command_palette::InsertCmd;
use ppew_slides::insert::{self as ins, Insert};
use ppew_slides::selection_transform as st;
use ppew_slides::slide_ops::{MenuItem, MenuKey, SlideMenu};
use ppew_slides::text_editing as te;

use super::screen::Menu;
use super::{Phase, Viewer};

/// 中央の右クリックメニューを開いた場所（画面の点と EMU）。
#[derive(Clone, Copy, Default)]
pub(super) struct CanvasMenu {
    pub(super) at: Point<Pixels>,
    point: (i64, i64),
    pub(super) can_paste: bool,
}

#[derive(Clone, Copy)]
pub(super) enum CanvasCmd {
    Cut,
    Copy,
    Paste,
    Duplicate,
    Delete,
    SelectAll,
    EditText,
    TextBox,
    NewSlide,
    Order(st::ZOrder),
}

impl Viewer {
    /// サムネイルの右クリック: そのスライドを表示して、メニューを開く。
    pub(super) fn open_slide_menu(
        &mut self,
        index: usize,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        if self.reading() {
            return;
        }
        // 複数選んだスライドの上なら、選んだままメニューを開く。
        if !matches!(&self.phase, Phase::Ready(d) if d.marked.contains(&index)) {
            self.go(index, cx);
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let at = (event.position.x.into(), event.position.y.into());
        self.slide_menu = Some(SlideMenu::new(
            at,
            doc.presentation.layouts.len(),
            doc.slides.len(),
        ));
        cx.notify();
    }

    /// 右クリックのメニューを開いている間のキー。扱ったら真。
    /// ⌘ / Ctrl つきのキー（⌘K など）はメニューを閉じて、ふだんのキーとして通す。
    pub(super) fn menu_key(&mut self, key: &str, secondary: bool, cx: &mut Context<Self>) -> bool {
        if secondary {
            if self.slide_menu.is_some() {
                self.close_menus();
                cx.notify();
            }
            return false;
        }
        let Some(menu) = &mut self.slide_menu else {
            return false;
        };
        match menu.key(key) {
            MenuKey::Stay => {}
            MenuKey::Close => self.slide_menu = None,
            MenuKey::Run(item) => self.run_menu_item(item, cx),
        }
        cx.notify();
        true
    }

    pub(super) fn run_menu_item(&mut self, item: MenuItem, cx: &mut Context<Self>) {
        self.slide_menu = None;
        match item {
            MenuItem::New(layout) => self.add_slide(layout, cx),
            MenuItem::Duplicate => self.duplicate_slide(cx),
            MenuItem::Delete => self.delete_slide(cx),
        }
        cx.notify();
    }

    pub(super) fn close_menus(&mut self) {
        self.slide_menu = None;
    }

    /// 「挿入」のメニュー・コマンド検索から。
    pub(super) fn run_insert(
        &mut self,
        cmd: InsertCmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match cmd {
            InsertCmd::Text => self.insert(Insert::Text, cx),
            InsertCmd::Shape(p) => self.insert(Insert::Shape(p), cx),
            InsertCmd::Table(rows, cols) => self.insert(Insert::Table { rows, cols }, cx),
            InsertCmd::Image => self.prompt_image(window, cx),
            InsertCmd::Chart(p) => self.insert(Insert::Chart(p), cx),
        }
    }

    /// 今のスライドの中央に足して選ぶ。文字はそのまま入力を始める。
    pub(super) fn insert(&mut self, what: Insert, cx: &mut Context<Self>) {
        self.insert_at(what, None, cx);
    }

    /// 点 `at`（EMU）にテキストボックスを作り、すぐ打てるようにする。何も打たずに抜けたら残さない。
    pub(super) fn text_box_at(&mut self, at: (i64, i64), cx: &mut Context<Self>) {
        self.insert_at(Insert::Text, Some(at), cx);
    }

    fn insert_at(&mut self, what: Insert, at: Option<(i64, i64)>, cx: &mut Context<Self>) {
        if self.reading() {
            return;
        }
        if self.editing() {
            self.exit_text(cx);
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        // 文字の枠と表は、足したらすぐ打てる（表は左上のセルから）。
        let text = what == Insert::Text;
        let image = matches!(what, Insert::Image(_));
        let table = matches!(what, Insert::Table { .. });
        let pkg = doc.package.clone();
        let taken = |name: &str| pkg.as_ref().is_some_and(|p| p.contains(name));
        let (mut op, index) = match ins::insert_op(&doc.presentation, doc.current, what, taken) {
            Ok(x) => x,
            Err(why) => {
                self.notify(why, true, cx);
                return;
            }
        };
        let slide = doc.current;
        if let Some(at) = at {
            if image {
                ins::center_at(&mut op, at, doc.size());
            } else {
                ins::place_at(&mut op, at, doc.size());
            }
        }
        self.edit(vec![op], cx);
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        if doc.current != slide || doc.slide().is_none_or(|s| s.shapes.len() <= index) {
            return; // 足せなかった（知らせは edit が出す）
        }
        doc.selection.shapes = vec![index];
        if text || table {
            let target = TextTarget {
                shape: ShapeAddr::top(slide, index),
                cell: table.then_some((0, 0)),
            };
            self.enter_text(index, target, None, cx);
            if let Phase::Ready(doc) = &mut self.phase
                && let Some(ed) = &mut doc.text
            {
                ed.fresh = at.is_some();
            }
        }
        cx.notify();
    }

    /// 中央の右クリック: 押した物を選んでメニューを開く。文字の編集中の枠の上なら文字のメニュー。
    pub(super) fn open_canvas_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menus();
        self.close_menu(window, cx);
        self.list_active = false;
        if self.reading() {
            return;
        }
        let (x, y): (f32, f32) = (event.position.x.into(), event.position.y.into());
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let (Some(area), Some(_)) = (self.slide_area(doc), doc.slide()) else {
            return;
        };
        let p = st::to_emu(area, doc.size(), x, y);
        let inside = doc.text.as_ref().is_some_and(|ed| {
            te::text_target_at(&doc.presentation, doc.current, p).as_ref() == Some(&ed.target)
        });
        if inside {
            self.text_do(|e, c, now| e.commit(c, None, now), cx);
            let pos = self.text_hit(x, y);
            if let Phase::Ready(doc) = &mut self.phase
                && let (Some(ed), Some(pos)) = (&mut doc.text, pos)
            {
                // 選んだ範囲の上なら選択を残す。
                let (a, b) = ed.selection();
                if a == b || pos < a || pos > b {
                    ed.click(pos, false);
                }
            }
        } else {
            if self.editing() {
                self.exit_text(cx);
            }
            let Phase::Ready(doc) = &mut self.phase else {
                return;
            };
            // 抜けたときに空の枠が消えることがあるので、当たりを取り直す。
            let hit = doc.slide().and_then(|s| st::hit(s, p.0, p.1));
            doc.gesture = None;
            doc.cells = None;
            if hit.is_none_or(|i| !doc.selection.contains(i)) {
                doc.selection.click(hit, false);
            }
        }
        self.context = CanvasMenu {
            at: event.position,
            point: p,
            can_paste: cx.read_from_clipboard().is_some(),
        };
        self.toggle_menu(Menu::Context, window, cx);
        // 押し下げの既定の動きが焦点を資料に戻すと、メニューが Esc もほかのキーも受けられない（209）。
        window.prevent_default();
        cx.notify();
    }

    pub(super) fn run_canvas_cmd(
        &mut self,
        cmd: CanvasCmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(window, cx);
        match cmd {
            CanvasCmd::Cut => {
                self.clipboard_key("x", true, false, cx);
            }
            CanvasCmd::Copy => {
                self.clipboard_key("c", true, false, cx);
            }
            CanvasCmd::Paste => {
                self.clipboard_key("v", true, false, cx);
            }
            CanvasCmd::Duplicate => {
                self.clipboard_key("d", true, false, cx);
            }
            CanvasCmd::Delete => {
                self.delete_shapes(cx);
            }
            CanvasCmd::SelectAll => {
                if let Phase::Ready(doc) = &mut self.phase
                    && let Some(ed) = &mut doc.text
                {
                    ed.select_all(&doc.presentation);
                }
            }
            CanvasCmd::EditText => {
                if let Some((index, target)) = self.selected_text_target() {
                    self.enter_text(index, target, None, cx);
                }
            }
            CanvasCmd::TextBox => self.text_box_at(self.context.point, cx),
            CanvasCmd::NewSlide => self.add_slide(None, cx),
            CanvasCmd::Order(to) => self.reorder_shapes(to, cx),
        }
        cx.notify();
    }

    /// 選んでいる図形の重ね順を変える。
    fn reorder_shapes(&mut self, to: st::ZOrder, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let Some(slide) = doc.slide() else {
            return;
        };
        let (ops, now) = st::z_order_ops(doc.current, &slide.shapes, &doc.selection.shapes, to);
        if ops.is_empty() {
            return;
        }
        self.edit(ops, cx);
        if let Phase::Ready(doc) = &mut self.phase {
            doc.selection.shapes = now;
            doc.cells = None;
        }
    }

    /// 「画像」: ファイルを選んで（何枚でも）足す（外部からは取らない）。
    fn prompt_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading() || !matches!(self.phase, Phase::Ready(_)) {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match rx.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Err(e)) => {
                    eprintln!("ファイルの選択画面を出せませんでした: {e:#}");
                    let _ = this.update(cx, |v, cx| {
                        v.notify("ファイルの選択画面を出せませんでした", true, cx)
                    });
                    return;
                }
                _ => return,
            };
            let _ = this.update(cx, |v, cx| v.add_images(paths, None, cx));
        })
        .detach();
    }

    /// ファイルを画面に落とす: 画像だけを、落とした所に足す。
    pub(crate) fn drop_files(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let at = self.slide_area(doc).map(|area| {
            let p = window.mouse_position();
            st::to_emu(area, doc.size(), p.x.into(), p.y.into())
        });
        self.add_images(paths.paths().to_vec(), at, cx);
    }

    /// 画像を裏で読んで確かめてから、`at`（中心。無ければスライドの中央）に少しずつずらして足し、
    /// まとめて選ぶ。読めないファイルは理由を出して飛ばす。
    pub(super) fn add_images(
        &mut self,
        paths: Vec<PathBuf>,
        at: Option<(i64, i64)>,
        cx: &mut Context<Self>,
    ) {
        if self.reading() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let images = cx
                .background_executor()
                .spawn(async move { paths.iter().map(|p| ins::read_image(p)).collect::<Vec<_>>() })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Phase::Ready(doc) = &v.phase else {
                    return;
                };
                let size = doc.size();
                let base = at.unwrap_or((size.0 / 2, size.1 / 2));
                let slide = doc.current;
                let mut added = Vec::new();
                let mut failed = None;
                for image in images {
                    match image {
                        Ok(img) => {
                            let off = added.len() as i64 * IMAGE_STEP;
                            v.insert_at(Insert::Image(img), Some((base.0 + off, base.1 + off)), cx);
                            if let Phase::Ready(doc) = &v.phase
                                && doc.current == slide
                                && let [i] = doc.selection.shapes[..]
                                && !added.contains(&i)
                            {
                                added.push(i);
                            }
                        }
                        Err(why) => failed = Some(why),
                    }
                }
                if let Phase::Ready(doc) = &mut v.phase
                    && !added.is_empty()
                {
                    doc.selection.shapes = added;
                }
                if let Some(why) = failed {
                    v.notify(why, true, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// まとめて足す画像のずらし幅（0.25 インチ）。
const IMAGE_STEP: i64 = 228_600;
