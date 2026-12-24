//! その場でのぞく（UX-13）: 文書内リンクの行き先を横の枠に出す。「そこへ移る」と「読んでいた所へ戻る」。
//! 対象は文書の中のリンクだけ。URL・ほかのファイル・アクションは `link_confirm` の確認のまま。
// shortcut: リンクの無い「図1」などは文字から探さない。探すなら text_lines の見出しとの対応を足す。
// mutants: untested — GPUI の要素の組み立てと裏の読み込み（道は window テストで見る）

use std::sync::Arc;

use gpui::{Context, Div, Image, ImageFormat, ObjectFit, div, img, prelude::*, px};
use ppew_pdfcore::load::{Limits, open_lopdf, open_lopdf_with_password};
use ppew_ui::{button, theme};

use crate::screen::{self, APP, note};
use crate::{PdfApp, State, page_view};

/// 枠の中の紙の幅と高さ（px）。
const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 260.0;
/// 行き先の上に残す余白（px）。
const MARGIN: f32 = 16.0;
const FAILED: &str = "行き先を読めませんでした";

#[derive(Default)]
pub struct Peek {
    pub(crate) card: Option<Card>,
    /// 移る前に読んでいた所（ページ・スクロール）。
    pub(crate) back: Option<(usize, (f32, f32))>,
    generation: u64,
}

pub(crate) struct Card {
    /// 行き先のページと、その上からの位置（表示の pt）。読めるまで None。
    pub(crate) at: Option<(usize, f32)>,
    image: Option<Arc<Image>>,
    failed: bool,
}

impl Peek {
    pub(crate) fn image(&self) -> Option<&Arc<Image>> {
        self.card.as_ref()?.image.as_ref()
    }
}

/// 枠の中で紙を上へずらす量（px）。紙の下の端より先は出さない。
fn offset(top: f32, scale: f32, page_height: f32) -> f32 {
    (top * scale - MARGIN).clamp(0.0, (page_height * scale - HEIGHT).max(0.0))
}

impl PdfApp {
    /// `actions[index]` のリンクの行き先を読んで、枠に出す。
    pub(crate) fn peek_open(&mut self, index: usize, cx: &mut Context<Self>) {
        let State::Ready(v) = &self.state else {
            return;
        };
        let Some((Some(page), Some(rect))) = self.actions.get(index).map(|a| (a.page, a.rect))
        else {
            return;
        };
        let (bytes, password) = (Arc::clone(&v.doc.bytes), self.password.clone());
        self.peek.generation += 1;
        let generation = self.peek.generation;
        self.peek.card = Some(Card {
            at: None,
            image: None,
            failed: false,
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            // shortcut: 押すたびに文書を読み直す。大きい文書で遅ければ、行き先を控える。
            let dest = cx
                .background_executor()
                .spawn(async move {
                    let limits = Limits::default();
                    let doc = match password {
                        Some(p) => open_lopdf_with_password(&bytes, p, &limits).ok()?,
                        None => open_lopdf(&bytes, "", &limits).ok()?,
                    };
                    ppew_pdfcore::link_dest::link_dest(&doc, page, rect).ok()?
                })
                .await;
            let _ = this.update(cx, |app, cx| app.peek_found(generation, dest, cx));
        })
        .detach();
    }

    fn peek_found(
        &mut self,
        generation: u64,
        dest: Option<ppew_pdfcore::link_dest::Dest>,
        cx: &mut Context<Self>,
    ) {
        let State::Ready(v) = &self.state else {
            return;
        };
        let current = self.peek.generation == generation;
        let Some(card) = self.peek.card.as_mut().filter(|_| current) else {
            return;
        };
        let Some(dest) = dest.filter(|d| d.page < v.page_count()) else {
            card.failed = true;
            cx.notify();
            return;
        };
        let geom = crate::page_geom(v, dest.page);
        let top = dest.top.map_or(0.0, |top| {
            let left = dest.left.map_or(geom.origin[0], |l| l as f32);
            geom.point_to_display([left, top as f32])[1].max(0.0)
        });
        card.at = Some((dest.page, top));
        let (render, page) = (Arc::clone(&v.doc.render), dest.page);
        // 2倍の画素で描く（高精細の画面でもぼけない）。
        let scale = 2.0 * WIDTH / v.doc.sizes[page].0.max(1.0);
        cx.spawn(async move |this, cx| {
            let image = cx
                .background_executor()
                .spawn(async move {
                    let p = render(page, scale).ok()?;
                    let bmp = page_view::to_bmp(&p);
                    Some(Arc::new(Image::from_bytes(ImageFormat::Bmp, bmp)))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let current = app.peek.generation == generation;
                if let Some(c) = app.peek.card.as_mut().filter(|_| current) {
                    c.failed = image.is_none();
                    c.image = image;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn peek_close(&mut self, cx: &mut Context<Self>) {
        self.peek.card = None;
        cx.notify();
    }

    fn peek_jump(&mut self, cx: &mut Context<Self>) {
        let Some((page, top)) = self.peek.card.as_ref().and_then(|c| c.at) else {
            return;
        };
        let State::Ready(v) = &self.state else {
            return;
        };
        // 続けて移っても、最初に読んでいた所へ戻る。
        self.peek.back.get_or_insert((v.current, v.scroll));
        self.peek.card = None;
        self.with_viewer(cx, |v, _| {
            v.goto_page(page);
            v.scroll.1 += (top * v.zoom - MARGIN).max(0.0);
        });
    }

    fn peek_back(&mut self, cx: &mut Context<Self>) {
        if let Some((page, scroll)) = self.peek.back.take() {
            self.with_viewer(cx, |v, _| {
                v.goto_page(page);
                v.scroll = scroll;
            });
        }
    }

    /// 右下に出す枠と「戻る」。ページの上に重ねるだけで、読むのは止めない。
    pub(crate) fn peek_view(&self, cx: &mut Context<Self>) -> Option<Div> {
        let State::Ready(v) = &self.state else {
            return None;
        };
        if self.peek.card.is_none() && self.peek.back.is_none() {
            return None;
        }
        let card = self.peek.card.as_ref().map(|c| {
            let title =
                c.at.map_or_else(|| "行き先".to_string(), |(p, _)| format!("{}ページ", p + 1));
            let mut body = div()
                .w(px(WIDTH))
                .h(px(HEIGHT))
                .relative()
                .overflow_hidden()
                .bg(gpui::white());
            if let (Some(image), Some((page, top))) = (&c.image, c.at) {
                let (w, h) = v.doc.sizes[page];
                let scale = WIDTH / w.max(1.0);
                body = body.child(
                    img(Arc::clone(image))
                        .absolute()
                        .left_0()
                        .top(px(-offset(top, scale, h)))
                        .w(px(WIDTH))
                        .h(px(h * scale))
                        .object_fit(ObjectFit::Fill),
                );
            } else {
                let text = if c.failed {
                    FAILED
                } else {
                    "読み込み中…"
                };
                body = body.child(div().p_2().text_color(theme::TEXT_MUTED).child(text));
            }
            div()
                .debug_selector(|| "peek-card".into())
                .flex()
                .flex_col()
                .gap(px(6.0))
                .p(px(8.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(theme::BORDER)
                .bg(theme::PANEL)
                .occlude()
                .child(note(title))
                .child(body)
                .child(
                    screen::row()
                        .children(c.at.is_some().then(|| {
                            button::normal("peek-jump", "そこへ移る", APP)
                                .on_click(cx.listener(|app, _, _, cx| app.peek_jump(cx)))
                        }))
                        .child(
                            button::normal("peek-close", "閉じる（Esc）", APP)
                                .on_click(cx.listener(|app, _, _, cx| app.peek_close(cx))),
                        ),
                )
        });
        let back = self.peek.back.map(|_| {
            button::normal("peek-back", "読んでいた所へ戻る", APP)
                .bg(theme::PANEL)
                .occlude()
                .on_click(cx.listener(|app, _, _, cx| app.peek_back(cx)))
        });
        Some(
            div()
                .absolute()
                .right(px(12.0))
                .bottom(px(12.0))
                .flex()
                .flex_col()
                .items_end()
                .gap(px(8.0))
                .children(card)
                .children(back),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peek_offset_stays_inside_the_page() {
        assert_eq!(offset(0.0, 1.0, 1000.0), 0.0);
        assert_eq!(offset(100.0, 2.0, 1000.0), 184.0);
        assert_eq!(offset(990.0, 1.0, 1000.0), 1000.0 - HEIGHT);
        assert_eq!(offset(90.0, 1.0, 100.0), 0.0);
    }
}
