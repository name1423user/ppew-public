//! 編集画面の検索と置換の欄（PLAN M6-T03、AC-033・034・042）。
//!
//! 決まりは `ppew_slides::find_replace`。ここは欄を並べ、作った操作を `Viewer::edit` に渡し、
//! 今のスライドの当たりの強調（`layout::highlight_hits`）を裏で作って中央に重ねるだけ。

use std::sync::Arc;

use gpui::{Context, div, prelude::*, px};
use ppew_core::display_list::DisplayList;
use ppew_core::layout::highlight_hits;
use ppew_core::search::Hit;
use ppew_slides::canvas::paint::PreparedSlide;
use ppew_slides::find_replace::{FindKey, FindReplace};
use ppew_slides::selection_transform::Selection;
use ppew_ui::menu::menu_bar;
use ppew_ui::{button, icon, shell};

use super::line::{Line, LineTarget};
use super::{Phase, Viewer};
use crate::theme;

/// 強調の層を作ったときの状態（スライド・その版・当たり・今の当たり）。
pub(super) type LayerKey = (usize, u64, Vec<Hit>, Option<usize>);

impl Viewer {
    /// ⌘F・コマンド検索の「検索」「置換」: 欄を出して検索語の欄に移る。
    pub(super) fn open_find(&mut self, replacing: bool, cx: &mut Context<Self>) {
        let f = self.find.get_or_insert_with(FindReplace::default);
        f.replacing |= replacing;
        let q = f.query.clone();
        self.open_line(LineTarget::Find, &q, cx);
    }

    pub(super) fn close_find(&mut self, cx: &mut Context<Self>) {
        if matches!(
            &self.line,
            Some(Line {
                target: LineTarget::Find | LineTarget::Replace,
                ..
            })
        ) {
            self.line = None;
        }
        self.find = None;
        self.find_layer = None;
        cx.notify();
    }

    /// 編集モードの検索のキー（⌘F・⌘G・⇧⌘G、F3・Shift+F3）。
    pub(super) fn find_key(&mut self, key: FindKey, cx: &mut Context<Self>) {
        match key {
            FindKey::Find => self.open_find(false, cx),
            FindKey::Next(forward) => match &mut self.find {
                Some(f) if f.at.is_some() => {
                    f.next(forward);
                    self.show_hit(cx);
                }
                Some(_) => cx.notify(),
                None => self.open_find(false, cx),
            },
        }
    }

    /// 検索語が変わった: 今の枚以降の最初の当たりを出す。
    pub(super) fn find_changed(&mut self, query: &str, cx: &mut Context<Self>) {
        let (Phase::Ready(doc), Some(f)) = (&self.phase, &mut self.find) else {
            return;
        };
        f.run(&doc.presentation, query, doc.current);
        self.show_hit(cx);
    }

    /// 今の当たりのスライドへ移り、その図形を選ぶ（当たりが無ければ移動しない）。
    fn show_hit(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.find.as_ref().and_then(|f| f.current()).cloned() else {
            cx.notify();
            return;
        };
        if self.editing() {
            self.exit_text(cx);
        }
        self.go(hit.slide, cx);
        let shape = match &hit.place {
            ppew_core::search::Place::Text { target, .. } => target.shape.path.first(),
            ppew_core::search::Place::ChartLabel { shape, .. } => shape.path.first(),
            ppew_core::search::Place::Notes { paragraph } => {
                // ノートの当たり: ノート欄を出して当たりの文字を選ぶ（M7-T03）。
                if let Phase::Ready(doc) = &mut self.phase {
                    doc.cells = None;
                    doc.selection = Selection::default();
                }
                self.select_in_notes(*paragraph, hit.range.clone(), cx);
                return;
            }
        };
        if let Phase::Ready(doc) = &mut self.phase {
            doc.text = None;
            doc.text_cache = None;
            doc.cells = None;
            doc.selection = Selection {
                shapes: shape.copied().into_iter().collect(),
            };
        }
        cx.notify();
    }

    /// 編集の後: 当たりを探し直す（欄を出しているときだけ）。
    pub(super) fn refresh_find(&mut self) {
        if let (Phase::Ready(doc), Some(f)) = (&self.phase, &mut self.find) {
            f.refresh(&doc.presentation);
        }
    }

    pub(super) fn replace_one(&mut self, cx: &mut Context<Self>) {
        let (Phase::Ready(doc), Some(f)) = (&self.phase, &self.find) else {
            return;
        };
        let before = f.clone();
        match before.replace_one_op(&doc.presentation, self.reading()) {
            Ok(op) => {
                self.edit(vec![op], cx);
                if let (Phase::Ready(doc), Some(f)) = (&self.phase, &mut self.find) {
                    *f = before;
                    f.after_replace_one(&doc.presentation);
                }
                self.show_hit(cx);
            }
            Err(why) => self.notify(why, true, cx),
        }
    }

    /// すべて置換（1回の元に戻すで全部戻る、AC-034）。
    pub(super) fn replace_all(&mut self, cx: &mut Context<Self>) {
        let (Phase::Ready(doc), Some(f)) = (&self.phase, &self.find) else {
            return;
        };
        match f.replace_all_ops(&doc.presentation, self.reading()) {
            Ok(ops) => {
                let n = f.hits.iter().filter(|h| h.editable).count();
                self.edit(ops, cx);
                self.notify(format!("{n}件を置き換えました"), false, cx);
            }
            Err(why) => self.notify(why, true, cx),
        }
    }

    /// 今のスライドの強調の層。無い・作っている途中なら作り始める（描くたびに呼ぶ）。
    pub(super) fn sync_find_layer(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let Some(f) = self.find.as_ref().filter(|_| !self.reading()) else {
            self.find_layer = None;
            return;
        };
        let (Some(slot), Some(slide), Some(base)) = (
            doc.slides.get(doc.current),
            doc.presentation.slides.get(doc.current),
            doc.prepared(doc.current),
        ) else {
            return;
        };
        let key: LayerKey = (doc.current, slot.version, f.hits.clone(), f.at);
        if self.find_layer.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        // 前の層はできるまで出しておく（打つたびにちらつかないように）。
        let old = self.find_layer.take().and_then(|(_, p)| p);
        self.find_layer = Some((key.clone(), old));
        let (slide, fonts, size) = (slide.clone(), doc.fonts.clone(), base.list.size);
        let (index, hits, at) = (key.0, key.2.clone(), key.3);
        cx.spawn(async move |this, cx| {
            let items = cx
                .background_executor()
                .spawn(async move {
                    let mut fonts = fonts.lock().unwrap_or_else(|e| e.into_inner());
                    highlight_hits(&slide, index, &hits, at, &mut fonts)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some((k, layer)) = &mut v.find_layer
                    && *k == key
                {
                    let list = DisplayList {
                        size,
                        items,
                        ..DisplayList::default()
                    };
                    *layer = Some(Arc::new(PreparedSlide::new(
                        list,
                        &mut v.registry,
                        cx.text_system(),
                    )));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 中央に重ねる強調の層（今のスライドのものだけ）。
    pub(super) fn find_layer_for(&self, slide: usize) -> Option<Arc<PreparedSlide>> {
        let (k, layer) = self.find_layer.as_ref()?;
        (k.0 == slide).then(|| layer.clone()).flatten()
    }

    pub(super) fn find_input(
        &self,
        id: &'static str,
        focused: bool,
        text: &str,
        placeholder: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let value = match &self.line {
            Some(line) if focused => line.input.text(),
            _ => text,
        }
        .to_string();
        let mut b = super::button_as(id, gpui::Role::TextInput, placeholder)
            .aria_value(value)
            .w(px(220.))
            .min_h(px(24.))
            .px_2()
            .flex()
            .items_center()
            .rounded_md()
            .border_1()
            .border_color(if focused {
                theme::SLIDES.accent
            } else {
                theme::BORDER
            })
            .bg(theme::BACKGROUND)
            .text_sm()
            .cursor_text();
        // コメントは長くなるので、折り返して下へ伸ばす。
        let wraps = matches!(id, "comment-input" | "comment-reply-input");
        if !wraps {
            b = b.h(px(24.));
        }
        if focused && wraps {
            b.child(self.wrapped_line_view(placeholder, cx))
        } else if focused {
            b.child(self.line_view(placeholder, cx))
        } else if text.is_empty() {
            b.text_color(theme::TEXT_MUTED).child(placeholder)
        } else {
            b.child(text.to_string())
        }
    }

    /// 道具バーの下の検索と置換の欄。
    pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let f = self.find.as_ref()?;
        let active = |t: fn(&LineTarget) -> bool| self.line.as_ref().is_some_and(|l| t(&l.target));
        let app = theme::SLIDES;
        let word = |id: &'static str, label: &'static str, enabled: bool| {
            button::normal(id, label, app).when(!enabled, |b| b.text_color(theme::TEXT_MUTED))
        };
        let step = |id: &'static str, glyph, name| shell::icon_button(id, glyph, name, false, app);
        let find_on = active(|t| matches!(t, LineTarget::Find));
        let (q, w) = (f.query.clone(), f.with.clone());
        let has_hits = f.at.is_some();
        // 選んだ物の帯と同じ高さ（入れ替わっても紙が動かないように、折り返さない）。
        let mut bar = menu_bar(div())
            .flex_none()
            .flex()
            .items_center()
            .h(px(40.))
            .px(px(10.))
            .gap(px(6.))
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER)
            .child(icon::icon(icon::SEARCH, 16., theme::TEXT_MUTED))
            .child(
                self.find_input("find-query", find_on, &f.query, "検索する文字", cx)
                    .on_click(
                        cx.listener(move |v, _, _, cx| v.open_line(LineTarget::Find, &q, cx)),
                    ),
            )
            .child(
                div()
                    .min_w(px(88.))
                    .text_size(px(11.))
                    .text_color(theme::TEXT_MUTED)
                    .child(f.status()),
            )
            .child(
                step("find-prev", icon::UP, "前へ（⇧Enter）")
                    .on_click(cx.listener(|v, _, _, cx| v.find_key(FindKey::Next(false), cx))),
            )
            .child(
                step("find-next", icon::DOWN, "次へ（Enter）")
                    .on_click(cx.listener(|v, _, _, cx| v.find_key(FindKey::Next(true), cx))),
            );
        // 閲覧モードでは置換を出さない（AC-042。そもそもこの欄は編集モードだけで出す）。
        if f.replacing && !self.reading() {
            let rep_on = active(|t| matches!(t, LineTarget::Replace));
            bar = bar
                .child(
                    self.find_input("find-with", rep_on, &f.with, "置き換える文字", cx)
                        .on_click(
                            cx.listener(move |v, _, _, cx| {
                                v.open_line(LineTarget::Replace, &w, cx)
                            }),
                        ),
                )
                .child(
                    word("replace-one", "1件置換", f.can_replace_one())
                        .on_click(cx.listener(|v, _, _, cx| v.replace_one(cx))),
                )
                .child(
                    word("replace-all", "すべて置換", has_hits)
                        .on_click(cx.listener(|v, _, _, cx| v.replace_all(cx))),
                );
            if has_hits && !f.can_replace_one() {
                bar = bar.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(theme::TEXT_MUTED)
                        .child("この当たりは置き換えられません"),
                );
            }
        } else if !self.reading() {
            bar = bar.child(
                word("find-show-replace", "置換…", true)
                    .on_click(cx.listener(|v, _, _, cx| v.open_find(true, cx))),
            );
        }
        Some(
            bar.child(div().flex_1()).child(
                step("find-close", icon::CLOSE, "検索を閉じる（Esc）")
                    .on_click(cx.listener(|v, _, _, cx| v.close_find(cx))),
            ),
        )
    }
}
