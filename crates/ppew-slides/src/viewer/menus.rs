//! スライド一覧の右クリックメニュー（PLAN M5-T01）の操作と、挿入（M5-T02）。
//!
//! 決まり（メニューの項目とキー、足す図形の形と置き場所、画像の判定）は
//! `ppew_slides::slide_ops::SlideMenu` と `ppew_slides::insert`。見た目は `screen/`。
//! 閲覧モードではどちらもしない（編集の入口 `edit` も閲覧モードでは何もしない。AC-032）。

use gpui::{Context, MouseDownEvent, PathPromptOptions, Window};
use ppew_core::edit::{ShapeAddr, TextTarget};
use ppew_slides::command_palette::InsertCmd;
use ppew_slides::insert::{self as ins, Insert};
use ppew_slides::slide_ops::{MenuItem, MenuKey, SlideMenu};

use super::{Phase, Viewer};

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
        self.go(index, cx);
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
        let table = matches!(what, Insert::Table { .. });
        let pkg = doc.package.clone();
        let taken = |name: &str| pkg.as_ref().is_some_and(|p| p.contains(name));
        let (op, index) = match ins::insert_op(&doc.presentation, doc.current, what, taken) {
            Ok(x) => x,
            Err(why) => {
                self.notify(why, true, cx);
                return;
            }
        };
        let slide = doc.current;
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
        }
        cx.notify();
    }

    /// 「画像」: ファイルを選んで、裏で読んで確かめてから足す（外部からは取らない）。
    fn prompt_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading() || !matches!(self.phase, Phase::Ready(_)) {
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
                    let _ = this.update(cx, |v, cx| {
                        v.notify("ファイルの選択画面を出せませんでした", true, cx)
                    });
                    None
                }
                _ => None,
            };
            let Some(path) = path else {
                return;
            };
            let image = cx
                .background_executor()
                .spawn(async move { ins::read_image(&path) })
                .await;
            let _ = this.update(cx, |v, cx| match image {
                Ok(img) => v.insert(Insert::Image(img), cx),
                Err(why) => v.notify(why, true, cx),
            });
        })
        .detach();
    }
}
