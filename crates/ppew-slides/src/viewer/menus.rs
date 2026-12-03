//! スライド一覧の右クリックメニュー（PLAN M5-T01）と、道具バーの挿入（M5-T02）の画面側。
//!
//! 決まり（メニューの項目とキー、足す図形の形と置き場所、画像の判定）は
//! `ppew_slides::slide_ops::SlideMenu` と `ppew_slides::insert`。ここは画面に出して操作を渡すだけ。
//! 閲覧モードではどちらも出さない（編集の入口 `edit` も閲覧モードでは何もしない。AC-032）。

use gpui::{
    Context, MouseButton, MouseDownEvent, PathPromptOptions, Pixels, Point, Window, anchored,
    deferred, div, point, prelude::*, px,
};
use ppew_core::edit::{ShapeAddr, TextTarget};
use ppew_slides::command_palette::InsertCmd;
use ppew_slides::insert::{self as ins, ChartPreset, Insert, ShapePreset, TABLE_MAX};
use ppew_slides::slide_ops::{MenuItem, MenuKey, SlideMenu};

use super::{Phase, Viewer, button};
use crate::theme;

/// 道具バーから開く選び方（図形の種類・表の大きさ・グラフの種類）と、開いた位置（ウィンドウの座標）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum InsertMenu {
    Shape(Point<Pixels>),
    Table(Point<Pixels>),
    Chart(Point<Pixels>),
}

impl InsertMenu {
    fn same_kind(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }
}

fn popup() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .p_1()
        .rounded_md()
        .border_1()
        .border_color(theme::BORDER)
        .bg(theme::PANEL)
        .shadow_lg()
        .text_sm()
        .text_color(theme::TEXT)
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
        self.go(index, cx);
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        self.insert_menu = None;
        self.layout_menu = false;
        let at = (event.position.x.into(), event.position.y.into());
        self.slide_menu = Some(SlideMenu::new(
            at,
            doc.presentation.layouts.len(),
            doc.slides.len(),
        ));
        cx.notify();
    }

    /// メニューを開いている間のキー。扱ったら真。
    /// ⌘ / Ctrl つきのキー（⌘K など）はメニューを閉じて、ふだんのキーとして通す。
    pub(super) fn menu_key(&mut self, key: &str, secondary: bool, cx: &mut Context<Self>) -> bool {
        self.menu_dismissed = None;
        if secondary {
            if self.slide_menu.is_some() || self.insert_menu.is_some() {
                self.close_menus();
                cx.notify();
            }
            return false;
        }
        if self.insert_menu.is_some() && key == "escape" {
            self.insert_menu = None;
            cx.notify();
            return true;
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

    fn run_menu_item(&mut self, item: MenuItem, cx: &mut Context<Self>) {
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
        self.insert_menu = None;
    }

    pub(super) fn slide_menu_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let menu = self.slide_menu.as_ref().filter(|_| !self.reading())?;
        let Phase::Ready(doc) = &self.phase else {
            return None;
        };
        let rows = menu.items.iter().enumerate().map(|(i, &item)| {
            let label = match item {
                MenuItem::New(None) => "新しいスライド".to_string(),
                MenuItem::New(Some(l)) => match doc.presentation.layouts.get(l) {
                    Some(info) if !info.name.is_empty() => format!("新しいスライド: {}", info.name),
                    _ => format!("新しいスライド: レイアウト {}", l + 1),
                },
                MenuItem::Duplicate => "複製".to_string(),
                MenuItem::Delete => "削除".to_string(),
            };
            button(("slide-menu", i))
                .px_2()
                .py_1()
                .rounded_sm()
                .when(i == menu.selected, |d| d.bg(theme::HOVER))
                .hover(|s| s.bg(theme::HOVER))
                .on_click(cx.listener(move |v, _, _, cx| v.run_menu_item(item, cx)))
                .child(label)
        });
        let at = point(px(menu.at.0), px(menu.at.1));
        Some(
            deferred(
                anchored()
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        popup()
                            .id("slide-menu")
                            .occlude()
                            .w(px(240.))
                            .max_h(px(360.))
                            .overflow_y_scroll()
                            // 右クリックは別の行のメニューを開く操作なので、ここでは左ボタンだけで閉じる。
                            .on_mouse_down_out(cx.listener(|v, e: &MouseDownEvent, _, cx| {
                                if e.button == MouseButton::Left {
                                    v.slide_menu = None;
                                    cx.notify();
                                }
                            }))
                            .children(rows),
                    ),
            )
            .priority(1),
        )
    }

    /// 道具バーの挿入ボタン・コマンド検索から。図形と表は選び方を開く（コマンド検索からは直接足す）。
    pub(super) fn run_insert(
        &mut self,
        cmd: InsertCmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert_menu = None;
        match cmd {
            InsertCmd::Text => self.insert(Insert::Text, cx),
            InsertCmd::Shape(p) => self.insert(Insert::Shape(p), cx),
            InsertCmd::Table(rows, cols) => self.insert(Insert::Table { rows, cols }, cx),
            InsertCmd::Image => self.prompt_image(window, cx),
            InsertCmd::Chart(p) => self.insert(Insert::Chart(p), cx),
        }
    }

    /// 道具バーの図形・表・グラフ。同じボタンをもう一度押したら閉じる。
    /// 押した瞬間（マウスを下ろしたとき）にメニューの外として閉じた分は `menu_dismissed` に残っている。
    pub(super) fn open_insert_menu(&mut self, menu: InsertMenu, cx: &mut Context<Self>) {
        let was = self.menu_dismissed.take().or(self.insert_menu.take());
        if self.reading() {
            return;
        }
        self.slide_menu = None;
        if !was.is_some_and(|w| w.same_kind(menu)) {
            self.insert_menu = Some(menu);
        }
        cx.notify();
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
        let text = what == Insert::Text;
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
        if text {
            let target = TextTarget {
                shape: ShapeAddr::top(slide, index),
                cell: None,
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

    pub(super) fn insert_menu_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let menu = self.insert_menu.filter(|_| !self.reading())?;
        let (at, body) = match menu {
            InsertMenu::Shape(at) => (
                at,
                popup().w(px(160.)).children(ShapePreset::ALL.map(|p| {
                    button(p.prst())
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .hover(|s| s.bg(theme::HOVER))
                        .on_click(cx.listener(move |v, _, window, cx| {
                            v.run_insert(InsertCmd::Shape(p), window, cx)
                        }))
                        .child(p.label())
                })),
            ),
            InsertMenu::Table(at) => {
                let mut grid = popup().gap_1().child(
                    div()
                        .px_1()
                        .text_xs()
                        .text_color(theme::TEXT_MUTED)
                        .child("行×列を選んで表を挿入"),
                );
                for r in 1..=TABLE_MAX {
                    let mut row = div().flex().gap_1();
                    for c in 1..=TABLE_MAX {
                        row = row.child(
                            button(("table-size", r * 100 + c))
                                .w(px(40.))
                                .py_1()
                                .flex()
                                .justify_center()
                                .rounded_sm()
                                .bg(theme::BACKGROUND)
                                .text_xs()
                                .hover(|s| s.bg(theme::ACCENT))
                                .on_click(cx.listener(move |v, _, window, cx| {
                                    v.run_insert(InsertCmd::Table(r, c), window, cx)
                                }))
                                .child(format!("{r}×{c}")),
                        );
                    }
                    grid = grid.child(row);
                }
                (at, grid)
            }
            InsertMenu::Chart(at) => (
                at,
                popup().w(px(160.)).children(ChartPreset::ALL.map(|p| {
                    button(("chart-kind", p as usize))
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .hover(|s| s.bg(theme::HOVER))
                        .on_click(cx.listener(move |v, _, window, cx| {
                            v.run_insert(InsertCmd::Chart(p), window, cx)
                        }))
                        .child(p.label())
                })),
            ),
        };
        Some(
            deferred(
                anchored()
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        body.id("insert-menu")
                            .occlude()
                            .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                                v.menu_dismissed = v.insert_menu.take();
                                cx.notify();
                            })),
                    ),
            )
            .priority(1),
        )
    }
}
