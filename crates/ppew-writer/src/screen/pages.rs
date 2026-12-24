//! 紙の並びと、左の見出しの一覧。
// mutants: untested — GPUI の要素の組み立て（位置の計算は caret_ui・outline でテスト済み）

use gpui::{
    Bounds, BoxShadow, Context, FontWeight, MouseButton, Pixels, canvas, div, fill, point,
    prelude::*, px, rgb, rgba, size,
};
use ppew_core::layout::TextRect;
use ppew_ui::canvas::paint::paint_layer;
use ppew_ui::shell::text;
use ppew_ui::{button, theme};

use super::APP;
use crate::page_view::{PAGE_GAP, PX_PER_PT};
use crate::{DraggedHeading, WriterApp, outline, ui_layout};

/// 本文の選択の色（白い紙の上で文字が読める濃さ）とキャレットの幅（px）。
const SELECTION_RGBA: u32 = 0x285bbd55;
/// 検索の一致の色（いまの1件は選択の色が重なる）。
const HIT_RGBA: u32 = 0x285bbd26;
const CARET_W: f32 = 1.5;
/// 選んでいる表のセルの枠の太さ（px）。
const CELL_FRAME_W: f32 = 2.0;

impl WriterApp {
    pub(super) fn pages(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(o) = self.open.as_ref() else {
            return div().id("pages");
        };
        let mut col = div()
            .id("pages")
            .flex_1()
            .min_w_0()
            .h_full()
            // 欄を出して紙より狭くなったら横にもスクロールする。
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .on_pinch(cx.listener(|v, e: &gpui::PinchEvent, _, cx| v.pinch(e.delta, cx)))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(PAGE_GAP))
            .py(px(24.))
            .bg(theme::BACKGROUND)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::body_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::body_context_menu))
            .on_mouse_move(cx.listener(Self::body_mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.dragging = false),
            );
        let marks = if self.reader.on { vec![] } else { o.marks() };
        let mut chips = self.mark_chips(cx);
        let scale = PX_PER_PT * self.page_scale;
        self.page_bounds
            .borrow_mut()
            .resize(o.prepared.len(), Bounds::default());
        let mut pages: Vec<gpui::Div> = vec![];
        for (i, slot) in o.prepared.iter().enumerate() {
            let slot = slot.clone();
            let mark = marks.get(i).cloned().unwrap_or_default();
            let bounds = self.page_bounds.clone();
            let (w, h) = o.view.page_size_px(i);
            let (w, h) = (w * self.page_scale, h * self.page_scale);
            let page = div()
                .relative()
                .w(px(w))
                .h(px(h))
                .flex_none()
                .bg(rgb(0xffffff))
                .shadow(vec![
                    BoxShadow::new(px(0.), px(6.), rgba(0x00000066).into()).blur_radius(px(28.)),
                ]);
            pages.push(
                page.child(
                    canvas(
                        |_, _, _| (),
                        move |b: Bounds<Pixels>, (), window, cx| {
                            if let Some(slot) = bounds.borrow_mut().get_mut(i) {
                                *slot = b;
                            }
                            let quad = |r: TextRect, min_w: f32| {
                                Bounds::new(
                                    b.origin + point(px(r.x * scale), px(r.y * scale)),
                                    size(px((r.width * scale).max(min_w)), px(r.height * scale)),
                                )
                            };
                            // 画面の外の紙は描かない。準備がまだの紙が見えたら、次のコマで作る。
                            if b.intersects(&window.content_mask().bounds) {
                                match &slot {
                                    Some(p) => paint_layer(p, b, 0.0, false, window, cx),
                                    None => window.request_animation_frame(),
                                }
                            }
                            // ページの描画命令は白い下地から始まるので、選択は後に半透明で重ねる。
                            for r in &mark.hits {
                                window.paint_quad(fill(quad(*r, 0.0), rgba(HIT_RGBA)));
                            }
                            for r in &mark.selection {
                                window.paint_quad(fill(quad(*r, 0.0), rgba(SELECTION_RGBA)));
                            }
                            for r in &mark.cell {
                                let q = quad(*r, 0.0);
                                let (o, s, t) = (q.origin, q.size, px(CELL_FRAME_W));
                                for edge in [
                                    Bounds::new(o, size(s.width, t)),
                                    Bounds::new(o + point(px(0.), s.height - t), size(s.width, t)),
                                    Bounds::new(o, size(t, s.height)),
                                    Bounds::new(o + point(s.width - t, px(0.)), size(t, s.height)),
                                ] {
                                    window.paint_quad(fill(edge, APP.accent));
                                }
                            }
                            if let Some(r) = mark.caret {
                                window.paint_quad(fill(quad(r, CARET_W), rgb(0x000000)));
                            }
                        },
                    )
                    .size_full(),
                )
                .children(chips.get_mut(i).map(std::mem::take).unwrap_or_default()),
            );
        }
        // 見開きは2ページずつ横に並べる（行ごとに1つの子）。
        let n = self.columns();
        while !pages.is_empty() {
            let rest = pages.split_off(n.min(pages.len()));
            col = col.child(
                div()
                    .flex()
                    // 行は欄の幅以上にして中で中央寄せ。紙より狭い欄では左端から始まり、横に送れる。
                    .min_w_full()
                    .justify_center()
                    .flex_none()
                    // 紙の外側の印の分（`ui_layout::SIDE_GAP` の半分）。
                    .px(px(ui_layout::SIDE_GAP / 2.0))
                    .gap(px(PAGE_GAP))
                    .children(std::mem::replace(&mut pages, rest)),
            );
        }
        col
    }

    pub(super) fn outline_pane(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut col = div()
            .id("outline")
            .w(px(ui_layout::OUTLINE_W))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::BORDER)
            .p(px(8.));
        let list = self.open.as_ref().map_or(&[][..], |o| &o.headings[..]);
        if list.is_empty() {
            col = col.child(text("見出しはありません", 12., theme::TEXT_MUTED).p(px(8.)));
        }
        // 閲覧モードはキャレットが無いので色を付けない。
        let current = self
            .open
            .as_ref()
            .filter(|_| !self.reader.on)
            .and_then(|o| {
                let doc = o.input.editor().document();
                outline::current(list, outline::page_block(doc, o.input.body_block()))
            });
        for (i, h) in list.iter().enumerate() {
            let block = h.block;
            let on = current == Some(i);
            col = col.child(
                button::button(("heading", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(30.))
                    .rounded(px(5.))
                    .pl(px(f32::from(h.level.saturating_sub(1)) * 14.0 + 8.0))
                    .pr(px(8.))
                    .when(on, |d| d.bg(APP.tint))
                    .hover(|s| s.bg(theme::HOVER))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(if on { APP.accent } else { theme::TEXT })
                            .when(h.level <= 1, |d| d.font_weight(FontWeight::BOLD))
                            .child(h.text.clone()),
                    )
                    .on_click(cx.listener(move |v, _, _, cx| v.jump_to_heading(block, cx)))
                    // 閲覧モードでは並べ替えない。
                    .when(!self.reader.on, |d| {
                        d.on_drag(DraggedHeading(i, h.text.clone()), |d, _, _, cx| {
                            cx.new(|_| d.clone())
                        })
                        .drag_over::<DraggedHeading>(|s, _, _, _| s.bg(theme::HOVER))
                        .on_drop(cx.listener(
                            move |v, d: &DraggedHeading, _, cx| v.drop_heading(d.0, i, cx),
                        ))
                    }),
            );
        }
        col
    }
}
