//! 発表者ツールの画面（PLAN M7-T04、AC-039、D-020 の TBD-006）。
//!
//! 今のスライド・次のスライド（次の枚）・ノート・経過時間・現在時刻を出す。進み方は観客の画面と同じ
//! `Slideshow` を共有し、キーはそちらへ渡す（Esc で終わる）。ノートはこの画面だけで描き、観客の画面
//! （`Slideshow` の層）には入れない。ノートの文字は `notes_pane::layout_page` の描画命令を描くだけ。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    Context, Entity, FocusHandle, KeyDownEvent, Subscription, Task, Window, black, canvas, div,
    prelude::*, px, relative, rgb,
};
use ppew_core::layout::FontSystem;

use super::clock::{clock_text, local_hm};
use super::elapsed_text;
use super::view::Slideshow;
use crate::canvas::paint::{FontRegistry, PreparedSlide, paint_layer};
use crate::notes_pane::layout_page;

/// ノートの紙の幅（ポイント）。欄の幅に合わせて拡大して描く（窓が広いほど大きな文字になる）。
const NOTES_W_PT: f32 = 360.0;
/// 右の列の幅（窓の幅に対する割合）。
const SIDE: f32 = 0.38;
/// ノートの紙の最小の高さ（幅に対する割合）。
const NOTES_MIN_H: f32 = 0.3;

/// ノートの紙の最小の高さ（ポイント）。
fn notes_min_height() -> f32 {
    NOTES_W_PT * NOTES_MIN_H
}

/// 右の列の中身の幅（窓の幅から割合を取り、左右の余白 32 を引く）。
fn side_width(viewport_w: f32) -> f32 {
    viewport_w * SIDE - 32.0
}

/// 幅 `w` に合わせて拡大したノートの紙の高さ。
fn notes_height(w: f32, page_w: f32, page_h: f32) -> f32 {
    w * page_h / page_w.max(1.0)
}

pub struct Presenter {
    show: Entity<Slideshow>,
    fonts: Arc<Mutex<FontSystem>>,
    registry: FontRegistry,
    /// スライドごとのノートの紙。`None` は配置中か、ノートが無い。
    notes: HashMap<usize, Option<Arc<PreparedSlide>>>,
    started: Instant,
    focus: FocusHandle,
    /// 2つ目の画面が無いときの知らせ（1ウィンドウ内に出している）。
    message: Option<&'static str>,
    _observe: Subscription,
    _tick: Task<()>,
}

impl Presenter {
    pub fn new(
        show: Entity<Slideshow>,
        fonts: Arc<Mutex<FontSystem>>,
        message: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let observe = cx.observe(&show, |_, _, cx| cx.notify());
        // 経過時間と時計を1秒ごとに進める。
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        Self {
            show,
            fonts,
            registry: FontRegistry::default(),
            notes: HashMap::new(),
            started: Instant::now(),
            focus,
            message,
            _observe: observe,
            _tick: tick,
        }
    }

    /// スライド `i` のノートの紙を裏で配置する（まだなら）。
    fn ensure_notes(&mut self, i: usize, cx: &mut Context<Self>) {
        // mutants: untested — GPUI の Context が要り、ウィンドウなしで動かせない（手動確認待ち）
        if self.notes.contains_key(&i) {
            return;
        }
        self.notes.insert(i, None);
        let notes = self.show.read(cx).show().notes().cloned();
        let Some(notes) = notes else {
            return;
        };
        let fonts = self.fonts.clone();
        cx.spawn(async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async move {
                    let mut fonts = fonts.lock().unwrap_or_else(|e| e.into_inner());
                    layout_page(Some(&notes), NOTES_W_PT, notes_min_height(), &mut fonts).list
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let p = PreparedSlide::new(list, &mut v.registry, cx.text_system());
                v.notes.insert(i, Some(Arc::new(p)));
                cx.notify();
            });
        })
        .detach();
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // mutants: untested — GPUI の Window・KeyDownEvent が要る。1行の転送で、`Slideshow::key` は別にテスト済み
        let key = event.keystroke.key.clone();
        self.show.update(cx, |s, cx| s.key(&key, cx));
    }
}

fn label(text: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .flex_none()
        .text_sm()
        .text_color(rgb(0x9aa0a6))
        .child(text.into())
}

impl Render for Presenter {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let (current, next, ended, (n, total), busy) = {
            let s = self.show.read(cx).show();
            (
                s.slide(),
                s.next_slide(),
                s.ended(),
                s.position(),
                s.busy(now),
            )
        };
        if busy {
            window.request_animation_frame();
        }
        // mutants: untested — render は GPUI の Window が要る
        if !ended {
            self.ensure_notes(current, cx);
        }
        let (stage, still) = {
            let view = self.show.read(cx);
            (view.stage(now), next.map(|i| view.still(i, now)))
        };
        let side_w = side_width(f32::from(window.viewport_size().width));
        let notes = if ended {
            None
        } else {
            self.notes.get(&current).cloned().flatten()
        };
        let notes_view = match notes {
            Some(page) => {
                let h = notes_height(side_w, page.list.size.width, page.list.size.height);
                div().child(
                    canvas(
                        |_, _, _| (),
                        move |b, (), window, cx| paint_layer(&page, b, 0.0, false, window, cx),
                    )
                    .w(px(side_w))
                    .h(px(h)),
                )
            }
            None => label(if ended {
                ""
            } else {
                "このスライドにノートはありません"
            }),
        };
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_6()
            .px_4()
            .py_2()
            .bg(rgb(0x2b2d31))
            .text_color(rgb(0xe8eaed))
            .child(div().text_xl().child(elapsed_text(now - self.started)))
            .child(div().text_xl().child(clock_text(local_hm())))
            .child(label(if ended {
                "終わり".to_string()
            } else {
                format!("{n} / {total}")
            }))
            .children(self.message.map(|m| label(m).text_color(rgb(0xf2c94c))))
            .child(div().flex_1())
            .child(
                div()
                    .id("presenter-exit")
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0x3a3d42)))
                    .on_click(
                        cx.listener(|v, _, _, cx| v.show.update(cx, |s, cx| s.key("escape", cx))),
                    )
                    .child("発表を終了（Esc）"),
            );
        let main = div()
            .id("presenter-current")
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .bg(black())
            .on_click(cx.listener(|v, _, _, cx| v.show.update(cx, |s, cx| s.advance(cx))))
            .child(stage);
        let side = div()
            .w(relative(SIDE))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .child(label("次のスライド"))
            .child(
                div()
                    .flex_none()
                    .h(relative(0.4))
                    .relative()
                    .bg(black())
                    .child(match still {
                        Some(d) => d,
                        None => div()
                            .size_full()
                            .flex()
                            .justify_center()
                            .items_center()
                            .text_color(rgb(0x9aa0a6))
                            .child("最後のスライドです"),
                    }),
            )
            .child(label("ノート"))
            .child(
                div()
                    .id("presenter-notes")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(notes_view),
            );
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x151413))
            .text_color(rgb(0xe8eaed))
            .child(header)
            .child(div().flex_1().min_h_0().flex().child(main).child(side))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presenter_view_sizes() {
        assert!((notes_min_height() - 108.0).abs() < 1e-3);
        assert!((side_width(1000.0) - 348.0).abs() < 1e-3);
        assert!((side_width(0.0) + 32.0).abs() < 1e-6);
        assert_eq!(notes_height(300.0, 360.0, 108.0), 90.0);
        // 幅 0 の紙は 1 で割る。
        assert_eq!(notes_height(10.0, 0.0, 5.0), 50.0);
    }
}
