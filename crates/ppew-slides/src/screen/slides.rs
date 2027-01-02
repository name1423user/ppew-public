//! 左のスライド一覧と、その右クリックメニュー。
// mutants: untested — GPUI の要素の組み立て（並べ替えとメニューの決まりは slide_ops でテスト済み）

use std::cmp::Ordering;
use std::time::Duration;

use gpui::{
    Bounds, ClickEvent, Context, DragMoveEvent, MouseButton, MouseDownEvent, Pixels, Point,
    anchored, deferred, div, point, prelude::*, px, uniform_list,
};
use ppew_slides::slide_ops::MenuItem;
use ppew_slides::ui::layout as ly;
use ppew_ui::menu::{menu_row, menu_row_off};
use ppew_ui::theme;

use super::APP;
use super::toolbar::layout_name;
use crate::viewer::{Doc, DraggedSlide, Phase, Viewer, message, slide_view};

impl Viewer {
    pub(super) fn slide_list(&self, doc: &Doc, cx: &mut Context<Self>) -> impl IntoElement {
        let count = doc.slides.len();
        div()
            .w(px(ly::SLIDE_LIST_W))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::BORDER)
            // つかんだまま端に寄せたら一覧を送る。
            .on_drag_move(cx.listener(|v, e: &DragMoveEvent<DraggedSlide>, _, cx| {
                v.drag_over_list(e.event.position, e.bounds, cx)
            }))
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
                                let selected = i == doc.current || doc.marked.contains(&i);
                                let thumb = match doc.prepared(i) {
                                    Some(s) => div().size_full().child(slide_view(s, 2.0)),
                                    None => message("…"),
                                };
                                let row = ppew_ui::a11y::named(
                                    div().id(("slide", i)),
                                    gpui::Role::ListBoxOption,
                                    format!("スライド {}", i + 1),
                                )
                                .aria_selected(selected)
                                .debug_selector(move || format!("slide-row-{i}"))
                                .h(px(ly::THUMB_ROW_H))
                                .flex()
                                .gap_1()
                                .p_1()
                                .cursor_pointer()
                                .on_click(cx.listener(move |v, e: &ClickEvent, window, cx| {
                                    // ボタンに残った焦点を外し、キーを資料に向ける。
                                    window.focus(&v.focus, cx);
                                    let m = e.modifiers();
                                    v.click_slide(i, m.secondary(cx), m.shift, cx);
                                    v.list_active = true;
                                }))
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
                                        // 入る場所の線: 上から来たら下、下から来たら上。
                                        .drag_over::<DraggedSlide>(move |s, d, _, _| {
                                            let s = s.bg(theme::HOVER).border_color(APP.accent);
                                            match d.0.cmp(&i) {
                                                Ordering::Greater => s.border_t_2(),
                                                Ordering::Less => s.border_b_2(),
                                                Ordering::Equal => s,
                                            }
                                        })
                                        .on_drop(cx.listener(move |v, d: &DraggedSlide, _, cx| {
                                            v.drop_slide(d.0, i, cx)
                                        }))
                                };
                                row.child(
                                    div()
                                        .w(px(20.))
                                        .text_size(px(11.))
                                        .text_color(if selected {
                                            APP.accent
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
                                            APP.accent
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

    /// スライドをつかんだまま一覧の上下の端にいる間、その向きへ送り続ける。
    fn drag_over_list(&mut self, at: Point<Pixels>, list: Bounds<Pixels>, cx: &mut Context<Self>) {
        const EDGE: f32 = 40.;
        const STEP: f32 = 16.;
        let inside = at.x >= list.left() && at.x <= list.right();
        self.list_autoscroll = if !inside {
            0.
        } else if at.y < list.top() + px(EDGE) {
            STEP
        } else if at.y > list.bottom() - px(EDGE) {
            -STEP
        } else {
            0.
        };
        if self.list_autoscroll == 0. || self.list_autoscroll_task.is_some() {
            return;
        }
        self.list_autoscroll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let go = this.update(cx, |v, cx| {
                    let go = cx.has_active_drag() && v.list_autoscroll != 0.;
                    if go {
                        let handle = v.list_scroll.0.borrow().base_handle.clone();
                        let mut to = handle.offset();
                        to.y = (to.y + px(v.list_autoscroll))
                            .min(px(0.))
                            .max(-handle.max_offset().y);
                        handle.set_offset(to);
                        cx.notify();
                    } else {
                        v.list_autoscroll_task = None;
                    }
                    go
                });
                if !go.unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    pub(super) fn slide_menu_view(
        &self,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let menu = self.slide_menu.as_ref().filter(|_| !self.reading())?;
        let Phase::Ready(doc) = &self.phase else {
            return None;
        };
        let rows = menu.items.iter().enumerate().map(|(i, &item)| {
            let label = match item {
                MenuItem::New(None) => "新しいスライド".to_string(),
                MenuItem::New(Some(l)) => format!("新しいスライド: {}", layout_name(doc, l)),
                MenuItem::Duplicate => "複製".to_string(),
                MenuItem::Delete => "削除".to_string(),
            };
            if doc.slides.is_empty() && matches!(item, MenuItem::Duplicate | MenuItem::Delete) {
                return menu_row_off(label, "スライドがありません").into_any_element();
            }
            menu_row(("slide-menu", i), label, "")
                .when(i == menu.selected, |d| d.bg(theme::HOVER))
                .on_click(cx.listener(move |v, _, _, cx| v.run_menu_item(item, cx)))
                .into_any_element()
        });
        let at = point(px(menu.at.0), px(menu.at.1));
        Some(
            deferred(
                anchored()
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        div()
                            .id("slide-menu")
                            .occlude()
                            .flex()
                            .flex_col()
                            .w(px(260.))
                            .max_h(px((height - 16.).max(120.)))
                            .overflow_y_scroll()
                            .p(px(6.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(theme::BORDER)
                            .bg(theme::RAISE)
                            .shadow_lg()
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
}
