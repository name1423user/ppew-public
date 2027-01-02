//! ノート欄の画面（PLAN M7-T03、AC-040・042）。決まりは `ppew_slides::notes_pane`。
//!
//! 中央のスライドの下に、ノートの紙（`notes_pane::layout_page` の描画命令）を描く。文字の編集は図形と同じ
//! `text.rs` の仕組みに `TextTarget::notes(slide)` を渡すだけ（カーソル・選択・IME・書式を使い回す）。

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Context, ElementInputHandler, MouseButton, MouseDownEvent, Window, canvas, div, prelude::*, px,
};
use ppew_core::display_list::{Affine, DisplayList, Size as DSize};
use ppew_core::edit::{TextPos, TextTarget};
use ppew_core::model::TextBody;
use ppew_slides::canvas::paint::{PreparedSlide, paint_layer, slide_rect};
use ppew_slides::notes_pane::{self as np, PAD_PT, PANE_H, PX_PER_PT};
use ppew_slides::text_editing as te;
use ppew_slides::ui::layout as ly;

use super::text::{TextGeom, TextOverlay};
use super::{Doc, Phase, Viewer};
use crate::theme;

/// 欄の見出しの行の高さ（論理ピクセル）。
const HEADER_H: f32 = 22.0;

/// 配置したときの状態（スライド・ノート・欄の幅・欄の高さ）。
type NotesKey = (usize, Option<TextBody>, u32, u32);

/// 今のスライドのノートの紙。`list` は描く前に `prepared` へ移す。
pub(super) struct NotesView {
    key: NotesKey,
    size: DSize,
    list: Option<DisplayList>,
    prepared: Option<Arc<PreparedSlide>>,
    geom: Rc<TextGeom>,
}

/// 今のスライドのノートの紙を配置する（ノート・大きさが変わったときだけ）。`size_px` が `None` なら前の大きさのまま。
fn sync(doc: &mut Doc, size_px: Option<(f32, f32)>) -> Option<&mut NotesView> {
    let notes = doc.slide()?.notes.clone();
    let (width, height) = size_px
        .map(|(w, h)| (w.max(1.0).round() as u32, h.round() as u32))
        .or_else(|| doc.notes_view.as_ref().map(|v| (v.key.2, v.key.3)))?;
    let key = (doc.current, notes, width, height);
    if doc.notes_view.as_ref().is_none_or(|v| v.key != key) {
        let page = {
            let mut fonts = doc.fonts.lock().unwrap_or_else(|e| e.into_inner());
            np::layout_page(
                key.1.as_ref(),
                width as f32 / PX_PER_PT,
                (height as f32 - HEADER_H) / PX_PER_PT,
                &mut fonts,
            )
        };
        doc.notes_view = Some(NotesView {
            key,
            size: page.list.size,
            list: Some(page.list),
            prepared: None,
            geom: Rc::new(TextGeom {
                layout: page.text,
                to_slide: Affine::translate(PAD_PT, PAD_PT),
            }),
        });
    }
    doc.notes_view.as_mut()
}

/// ノートの文字の枠（文字の編集の当たり判定・カーソルに使う）。
pub(super) fn notes_geom(doc: &mut Doc) -> Option<Rc<TextGeom>> {
    sync(doc, None).map(|v| v.geom.clone())
}

impl Viewer {
    /// ノートの紙の座標（ポイント）→ 画面の座標。
    pub(super) fn notes_px(&self, doc: &Doc) -> Option<Affine> {
        let bounds = self.notes_bounds.get()?;
        let size = doc.notes_view.as_ref()?.size;
        let list = DisplayList {
            size,
            ..DisplayList::default()
        };
        slide_rect(&list, bounds, 0.0).map(|(a, _)| a)
    }

    /// ⌘K「ノートを表示/隠す」・欄のボタン。隠すときはノートの編集を抜ける。
    pub(super) fn toggle_notes(&mut self, cx: &mut Context<Self>) {
        if self.editing_notes() {
            self.exit_text(cx);
        }
        self.notes.toggle();
        self.panels.notes = self.notes.is_open();
        ly::save(self.panels);
        cx.notify();
    }

    pub(super) fn editing_notes(&self) -> bool {
        matches!(&self.phase, Phase::Ready(doc) if doc.text.as_ref().is_some_and(|e| e.target.is_notes()))
    }

    /// 欄の中でボタンを押した: ノートの編集に入る（入っていればカーソルを置く。Shift で選択を広げる）。
    fn notes_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.list_active = false;
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        if self.reading() || doc.slide().is_none() {
            return;
        }
        let target = TextTarget::notes(doc.current);
        let at = (event.position.x.into(), event.position.y.into());
        if doc.text.as_ref().is_some_and(|e| e.target == target) {
            self.text_do(|e, c, now| e.commit(c, None, now), cx);
            let pos = self.text_hit(at.0, at.1);
            if let Phase::Ready(doc) = &mut self.phase
                && let (Some(ed), Some(pos)) = (&mut doc.text, pos)
            {
                ed.click(pos, event.modifiers.shift);
                doc.text_drag = true;
            }
            self.blink_epoch = std::time::Instant::now();
            cx.notify();
            return;
        }
        if self.editing() {
            self.exit_text(cx);
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        if np::writable(&doc.base, &doc.presentation, doc.current) {
            self.enter_text(0, target, Some(at), cx);
            self.set_text_drag();
        }
    }

    /// 検索の当たりがノートにある: 欄を出して、当たりの文字を選ぶ。
    pub(super) fn select_in_notes(
        &mut self,
        paragraph: usize,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) {
        self.notes.show();
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let target = TextTarget::notes(doc.current);
        let mut ed = te::TextEditor::new(
            target,
            TextPos {
                paragraph,
                offset: range.start,
            },
        );
        ed.click(
            TextPos {
                paragraph,
                offset: range.end,
            },
            true,
        );
        ed.clamp(&doc.presentation);
        doc.text = Some(ed);
        doc.text_cache = None;
        cx.notify();
    }

    /// 中央の列の下のノート欄（閲覧モード・スライドが無いときは出さない）。
    pub(super) fn notes_pane(
        &mut self,
        width: f32,
        // 左の一覧と右の欄が使う幅。
        used: f32,
        overlay: Option<TextOverlay>,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if self.reading() {
            return None;
        }
        let Phase::Ready(doc) = &mut self.phase else {
            return None;
        };
        doc.slide()?;
        if !self.notes.shown(self.mode) {
            return None;
        }
        let pane_w = width - used;
        let editing = doc.text.as_ref().is_some_and(|e| e.target.is_notes());
        let empty = np::is_empty(doc.slide()?.notes.as_ref());
        let unreadable = np::unreadable(&doc.base, doc.slide()?);
        let cursor = doc.text.as_ref().filter(|_| editing).map(|e| e.cursor);
        let pane_h = self.notes_h.max(PANE_H);
        let view = sync(doc, Some((pane_w, pane_h)))?;
        if let Some(list) = view.list.take() {
            view.prepared = Some(Arc::new(PreparedSlide::new(
                list,
                &mut self.registry,
                cx.text_system(),
            )));
        }
        let prepared = view.prepared.clone()?;
        let height = view.size.height * PX_PER_PT;
        // カーソルが動いたら、見える所までスクロールする（ホイールで動かした位置は、カーソルが動くまで保つ）。
        if let Some(pos) = cursor.filter(|c| self.notes_caret != Some(*c)) {
            let c = view.geom.layout.caret(pos);
            let top = (PAD_PT + c.y) * PX_PER_PT;
            let bottom = (PAD_PT + c.y + c.height) * PX_PER_PT;
            let visible = pane_h - HEADER_H - 1.0;
            let offset = self.notes_scroll.offset();
            let mut off = -f32::from(offset.y);
            if top < off {
                off = top;
            } else if bottom > off + visible {
                off = bottom - visible;
            }
            self.notes_scroll
                .set_offset(gpui::point(offset.x, px(-off)));
        }
        self.notes_caret = cursor;
        let bounds = self.notes_bounds.clone();
        let (focus, entity) = (self.focus.clone(), cx.entity());
        let marked = self.marked_element(true);
        let page = canvas(
            move |b, _, _| bounds.set(Some(b)),
            move |b, (), window, cx| {
                paint_layer(&prepared, b, 0.0, false, window, cx);
                if let Some(t) = &overlay {
                    if let Some((a, _)) = slide_rect(&prepared.list, b, 0.0) {
                        t.paint(a, window);
                    }
                    window.handle_input(&focus, ElementInputHandler::new(b, entity.clone()), cx);
                }
            },
        )
        .w_full()
        .h(px(height));
        Some(
            div()
                .flex_none()
                .h(px(pane_h))
                .relative()
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(theme::BORDER)
                .bg(theme::PANEL)
                .child(
                    div()
                        .h(px(HEADER_H))
                        .flex_none()
                        .flex()
                        .items_center()
                        .px_2()
                        .text_xs()
                        .text_color(theme::TEXT_MUTED)
                        .child("ノート"),
                )
                // 上の境目を引くと欄の高さが変わる（PowerPoint と同じ）。
                .child(
                    div()
                        .id("notes-resize")
                        .debug_selector(|| "notes-resize".into())
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(6.))
                        .cursor_row_resize()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                v.notes_drag = Some((f32::from(e.position.y), pane_h));
                            }),
                        ),
                )
                .child(
                    div()
                        .id("notes-scroll")
                        .track_scroll(&self.notes_scroll)
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .overflow_y_scroll()
                        .bg(theme::BACKGROUND)
                        .when(!unreadable, |d| d.cursor_text())
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::notes_down))
                        .child(page)
                        .when(empty && !editing, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(PAD_PT * PX_PER_PT + 4.0))
                                    .left(px(PAD_PT * PX_PER_PT + 8.0))
                                    .text_sm()
                                    .text_color(theme::TEXT_MUTED)
                                    .child(if unreadable { np::UNREADABLE } else { np::HINT }),
                            )
                        })
                        .children(marked),
                )
                .into_any_element(),
        )
    }
}
