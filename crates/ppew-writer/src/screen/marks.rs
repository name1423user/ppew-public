//! 紙の余白の印と、押した1件の吹き出し。状態の帯の「変更履歴」のメニュー。決まりは `crate::marks`。
// mutants: untested — GPUI の要素の組み立て（決まりは marks・comments_ui・revisions_ui・footnotes_ui でテスト済み）

use ppew_wml::model::ProtectionKind;
use gpui::{Context, FontWeight, Window, div, point, prelude::*, px};
use ppew_ui::menu::{menu, menu_anchor, menu_anchor_up, menu_row, menu_sep};
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::{button, icon, theme};
use ppew_wml::revisions::RevisionView;

use super::{APP, Menu};
use crate::WriterApp;
use crate::caret_ui::follow;
use crate::command_palette::Command;
use crate::marks::{self, Anchor, Item};
use crate::page_view::PX_PER_PT;
use crate::sections_ui::PromptKind;
use crate::{comments_ui, footnotes_ui, revisions_ui};

/// 印の大きさと、紙との間（px）。
const CHIP: f32 = 28.0;
const CHIP_GAP: f32 = 8.0;
const POPOVER_W: f32 = 300.0;

/// 日時（`2026-12-22T10:00:00Z`）の日付の所。
fn day(date: &str) -> &str {
    date.get(..10).unwrap_or(date)
}

impl WriterApp {
    /// いま印を出す物（紙の順）。
    fn shown_anchors(&self) -> Vec<Anchor> {
        let Some(o) = self.open.as_ref().filter(|_| self.margin_open) else {
            return vec![];
        };
        o.anchors
            .iter()
            .filter(|a| self.show_resolved || !a.resolved)
            .copied()
            .collect()
    }

    /// ページごとの印。`page_w` は紙の幅（px）。
    pub(super) fn mark_chips(&self, cx: &mut Context<Self>) -> Vec<Vec<gpui::AnyElement>> {
        let pages = self.open.as_ref().map_or(0, |o| o.view.page_count());
        let mut out: Vec<Vec<gpui::AnyElement>> = (0..pages).map(|_| vec![]).collect();
        let scale = PX_PER_PT * self.page_scale;
        let open = match self.menu {
            Some(Menu::Mark(item)) => Some(item),
            _ => None,
        };
        let groups = marks::group(&self.shown_anchors(), CHIP / scale);
        for (i, m) in groups.into_iter().enumerate() {
            let Some(page) = out.get_mut(m.page) else {
                continue;
            };
            let on = open.filter(|x| m.items.contains(x));
            let first = m.items.first().copied().unwrap_or(Item::Comment(0));
            let (glyph, name) = match first {
                Item::Comment(_) => (icon::COMMENT, "コメント"),
                Item::Revision(_) => (icon::HISTORY, "変更"),
                Item::Note(..) => (icon::NOTE, "脚注"),
            };
            let n = m.items.len();
            let color = if on.is_some() {
                APP.accent
            } else {
                theme::TEXT
            };
            let chip = button::button(("mark", i), if n > 1 { "まとめた印" } else { name })
                .flex()
                .items_center()
                .justify_center()
                .gap(px(1.))
                .size(px(CHIP))
                .rounded(px(6.))
                .bg(if on.is_some() { APP.tint } else { theme::RAISE })
                .hover(|s| s.bg(theme::HOVER))
                .child(icon::icon(glyph, 14., color))
                .when(n > 1, |d| d.child(text(n.to_string(), 10., color)))
                .tooltip(shell::tip(if n > 1 { "まとめた印" } else { name }))
                .on_click(cx.listener(move |v, _, w, cx| match v.menu {
                    Some(Menu::Mark(x)) if m.items.contains(&x) => v.close_menu(w, cx),
                    _ => v.toggle_menu(Menu::Mark(first), w, cx),
                }));
            // 見開きの左のページは左側に出す（紙の間は狭い）。
            let left = self.columns() == 2 && m.page % 2 == 0;
            let x = if left {
                -CHIP - CHIP_GAP
            } else {
                let width = self.open.as_ref().map(|o| o.view.page_size_px(m.page).0);
                width.unwrap_or_default() * self.page_scale + CHIP_GAP
            };
            page.push(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(m.y * scale - 4.0))
                    .child(menu_anchor(chip, on.map(|item| self.popover(item, cx))))
                    .into_any_element(),
            );
        }
        out
    }

    /// 開いた吹き出しの対象が無くなっていたら閉じ、次／前で開いたときは印まで送る。
    pub(crate) fn sync_marks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Menu::Mark(item)) = self.menu else {
            self.follow_mark = false;
            return;
        };
        let Some(a) = self.shown_anchors().into_iter().find(|a| a.item == item) else {
            self.close_menu(window, cx);
            return;
        };
        if !self.follow_mark {
            return;
        }
        let painted = self.page_bounds.borrow().get(a.page).copied();
        let Some(b) = painted.filter(|b| !self.relayout && b.size.width > px(0.)) else {
            window.request_animation_frame();
            return;
        };
        self.follow_mark = false;
        let view = self.scroll.bounds();
        let dy = follow(
            f32::from(view.origin.y),
            f32::from(view.size.height),
            f32::from(b.origin.y) + a.y * PX_PER_PT * self.page_scale,
            CHIP,
        );
        if dy != 0.0 {
            self.scroll
                .set_offset(self.scroll.offset() + point(px(0.), px(dy)));
            window.request_animation_frame();
        }
    }

    /// 次（前）の1件の吹き出しを開く。
    pub(crate) fn step_mark(&mut self, forward: bool) {
        self.margin_open = true;
        let now = match self.menu {
            Some(Menu::Mark(item)) => Some(item),
            _ => None,
        };
        if let Some(item) = marks::step(&self.shown_anchors(), now, forward) {
            self.menu = Some(Menu::Mark(item));
            self.follow_mark = true;
            // 焦点は描くときに吹き出しへ移す。
            self.focus_over = true;
        }
    }

    /// 文書の操作を吹き出しから行う（先に閉じる）。
    fn mark_button(
        &self,
        id: &'static str,
        label: impl Into<gpui::SharedString>,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        button::normal(id, label, APP)
            .border_color(theme::BORDER)
            .on_click(cx.listener(move |v, _, w, cx| {
                v.close_menu(w, cx);
                f(v, w, cx);
                cx.notify();
            }))
    }

    fn popover(&self, item: Item, cx: &mut Context<Self>) -> gpui::Div {
        let close = cx.listener(|v: &mut Self, _: &(), w, cx| v.close_menu(w, cx));
        let mut card = menu(&self.over, POPOVER_W, close).gap(px(6.)).p(px(10.));
        let Some(o) = self.open.as_ref() else {
            return card;
        };
        let doc = o.input.editor().document();
        let editable = !self.reader.on;
        let anchors = self.shown_anchors();
        let at = anchors.iter().position(|a| a.item == item).unwrap_or(0);
        let nav = |id: &'static str, glyph, name, forward: bool, cx: &mut Context<Self>| {
            shell::zoom_button(id, glyph, name, APP).on_click(cx.listener(move |v, _, _, cx| {
                v.step_mark(forward);
                cx.notify();
            }))
        };
        let kind = match item {
            Item::Comment(_) => "コメント",
            Item::Revision(_) => "変更",
            Item::Note(_, false) => "脚注",
            Item::Note(_, true) => "文末脚注",
        };
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(text(kind, 12., APP.accent).font_weight(FontWeight::BOLD))
                .child(spacer())
                .child(nav("mk-prev", icon::LEFT, "前の印へ", false, cx))
                .child(text(
                    format!("{}/{}", at + 1, anchors.len()),
                    11.,
                    theme::TEXT_MUTED,
                ))
                .child(nav("mk-next", icon::RIGHT, "次の印へ", true, cx)),
        );
        let mut body = div()
            .id("mk-body")
            .flex()
            .flex_col()
            .gap(px(4.))
            .max_h(px(220.))
            .overflow_y_scroll()
            .text_size(px(12.));
        let muted = |s: String| {
            div()
                .text_size(px(11.))
                .text_color(theme::TEXT_MUTED)
                .child(s)
        };
        let mut actions = div().flex().flex_wrap().gap(px(6.));
        match item {
            Item::Comment(id) => {
                let Some(c) = comments_ui::cards(doc, true)
                    .into_iter()
                    .find(|c| c.id == id)
                else {
                    return card;
                };
                let resolved = c.resolved;
                let done = if resolved { "（解決済み）" } else { "" };
                body = body.child(muted(format!("{} {}{done}", c.author, day(&c.date))));
                if !c.anchor.is_empty() {
                    body = body.child(muted(format!("対象: {}", c.anchor)));
                }
                body = body.child(div().child(c.text));
                for (author, reply) in c.replies {
                    body = body.child(div().pl(px(10.)).child(format!("{author}: {reply}")));
                }
                actions = actions
                    .child(self.mark_button("cm-reply", "返信", cx, move |v, _, cx| {
                        v.open_prompt(PromptKind::Reply(id), cx)
                    }))
                    .child(self.mark_button(
                        "cm-done",
                        if resolved {
                            "未解決に戻す"
                        } else {
                            "解決"
                        },
                        cx,
                        move |v, _, cx| {
                            v.act(cx, |t| {
                                t.permitting(ProtectionKind::Comments, |t| {
                                    t.edit_document(|e| e.set_comment_resolved(id, !resolved));
                                });
                            })
                        },
                    ))
                    .child(self.mark_button("cm-del", "削除", cx, move |v, _, cx| {
                        v.act(cx, |t| {
                            t.permitting(ProtectionKind::Comments, |t| {
                                    t.edit_document(|e| e.delete_comment(id));
                                });
                        })
                    }));
            }
            Item::Revision(id) => {
                for b in revisions_ui::balloons(doc, self.rev_view)
                    .into_iter()
                    .filter(|b| b.id == id)
                {
                    body = body
                        .child(muted(format!("{} {}", b.author, day(&b.date))))
                        .child(div().child(format!("{}　{}", b.label, b.text)));
                }
                actions = actions
                    .child(self.mark_button("rev-acc", "承諾", cx, move |v, _, cx| {
                        v.act(cx, |t| {
                            if !t.refuse_resolve() {
                                t.edit_document(|e| e.accept_revision(id));
                            }
                        })
                    }))
                    .child(self.mark_button("rev-rej", "却下", cx, move |v, _, cx| {
                        v.act(cx, |t| {
                            if !t.refuse_resolve() {
                                t.edit_document(|e| e.reject_revision(id));
                            }
                        })
                    }));
            }
            Item::Note(id, endnote) => {
                let Some(n) = footnotes_ui::items(doc)
                    .into_iter()
                    .find(|n| n.id == id && n.endnote == endnote)
                else {
                    return card;
                };
                body = body.child(div().child(format!("{}　{}", n.number, n.text)));
                if footnotes_ui::editable(doc, id, endnote) {
                    actions = actions.child(self.mark_button(
                        "fn-edit",
                        "文字を直す",
                        cx,
                        move |v, _, cx| v.open_prompt(PromptKind::NoteText(id, endnote), cx),
                    ));
                } else if editable {
                    body = body.child(muted(
                        "開いた時からある脚注や、書式・複数の段落がある脚注は、まだ文字を直せません".to_string(),
                    ));
                }
                actions = actions
                    .child(self.mark_button(
                        "fn-move",
                        "キャレットへ移す",
                        cx,
                        move |v, _, cx| {
                            v.act(cx, |t| {
                                let at = t.head();
                                let mut why = None;
                                t.edit_body(|e, _, _| {
                                    why = footnotes_ui::move_to(e, id, endnote, at).err();
                                    Ok(())
                                });
                                if why.is_some() {
                                    t.notice = why;
                                }
                            })
                        },
                    ))
                    .child(self.mark_button("fn-del", "削除", cx, move |v, _, cx| {
                        v.act(cx, |t| {
                            t.edit_document(|e| e.remove_note(id, endnote));
                        })
                    }));
            }
        }
        card = card.child(body);
        if editable {
            card = card.child(actions);
        }
        card
    }

    /// 状態の帯の「変更履歴」。押すと表示の切り替えとまとめての操作。
    pub(super) fn review_button(&self, cx: &mut Context<Self>) -> gpui::Div {
        let Some(o) = self.open.as_ref() else {
            return div();
        };
        let author = self.author_name();
        let mut label = revisions_ui::status_label(
            o.input.is_tracking().then_some(author.as_str()),
            o.info.revisions,
        );
        if self.rev_view != RevisionView::AllMarkup {
            label = format!(
                "{label} ・ {}を表示中",
                revisions_ui::view_label(self.rev_view)
            );
        }
        let trigger = button::button("st-review", format!("{label}（変更履歴とコメントの表示）"))
            .flex_none()
            .px(px(5.))
            .rounded(px(5.))
            .hover(|s| s.bg(theme::HOVER))
            .tooltip(shell::tip("変更履歴とコメントの表示"))
            .child(label)
            .on_click(cx.listener(|v, _, w, cx| v.toggle_menu(Menu::Review, w, cx)));
        let list = (self.menu == Some(Menu::Review)).then(|| {
            let close = cx.listener(|v: &mut Self, _: &(), w, cx| v.close_menu(w, cx));
            let mut m = menu(&self.over, 280., close);
            for (i, view) in [
                RevisionView::AllMarkup,
                RevisionView::Final,
                RevisionView::Original,
            ]
            .into_iter()
            .enumerate()
            {
                let mark = if self.rev_view == view { "✓" } else { "" };
                m = m.child(
                    menu_row(("rv-view", i), revisions_ui::view_label(view), mark).on_click(
                        cx.listener(move |v, _, w, cx| {
                            v.close_menu(w, cx);
                            v.rev_view = view;
                            if let Some(o) = v.open.as_mut() {
                                o.refresh(view);
                            }
                        }),
                    ),
                );
            }
            m = m.child(menu_sep());
            let items = [
                ("すべて承諾", false, Command::AcceptAllRevisions),
                ("すべて却下", false, Command::RejectAllRevisions),
                ("作成者名…", false, Command::SetAuthor),
                ("余白の印を出す", self.margin_open, Command::ToggleMargin),
                (
                    "解決済みのコメントも出す",
                    self.show_resolved,
                    Command::ToggleResolved,
                ),
                ("次のコメント・変更・脚注へ", false, Command::NextMark),
                ("前のコメント・変更・脚注へ", false, Command::PrevMark),
            ];
            for (i, (label, on, c)) in items.into_iter().enumerate() {
                m = m.child(self.command_row(("rv", i), label, on, c, cx));
            }
            m
        });
        menu_anchor_up(trigger, list)
    }
}
