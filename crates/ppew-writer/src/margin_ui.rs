//! 余白の吹き出し（変更履歴・コメント・脚注）の欄と、コメント・目次・脚注・変更履歴の表示のコマンド
//! （WR-M4-1b・3b・4b・5b）。GPUI の要素の組み立てと配線だけ。決まりは `revisions_ui`・`comments_ui`・`toc_ui`・
//! `footnotes_ui` に書いてテスト済み。閲覧モードでは表示だけ（操作のボタンを出さない）。
// mutants: untested — GPUI の要素の組み立て（決まりは各モジュールでテスト済み）

use gpui::{Context, div, prelude::*, px};
use ppew_ui::line_input::LineInput;
use ppew_ui::{button, panel, theme};

use crate::command_palette::Command;
use crate::sections_ui::PromptKind;
use crate::{WriterApp, comments_ui, footnotes_ui, outline, revisions_ui, toc_ui};

const PANE_W: f32 = 240.0;

impl WriterApp {
    /// この章のコマンドを実行する（該当しなければ false）。
    pub(crate) fn run_review_command(&mut self, c: Command, cx: &mut Context<Self>) -> bool {
        match c {
            Command::AddComment => {
                if let Some(o) = self.open.as_ref() {
                    let (a, b) = o.input.selection();
                    self.open_prompt(PromptKind::NewComment(a, b), cx);
                }
            }
            Command::ToggleMargin => self.margin_open = !self.margin_open,
            Command::ToggleResolved => self.show_resolved = !self.show_resolved,
            Command::CycleRevisionView => {
                self.rev_view = revisions_ui::next_view(self.rev_view);
                let v = self.rev_view;
                if let Some(o) = self.open.as_mut() {
                    o.refresh(v);
                }
            }
            Command::ToggleTracking => {
                let author = self.author_name();
                if let Some(o) = self.open.as_mut() {
                    let on = o.input.is_tracking();
                    o.input.set_tracking((!on).then_some(author.as_str()));
                }
            }
            Command::SetAuthor => {
                self.open_prompt(PromptKind::Author, cx);
                if let Some(p) = self.prompt.as_mut() {
                    p.input = LineInput::new(self.author.clone());
                    p.input.end();
                }
            }
            Command::AcceptAllRevisions => {
                self.act(cx, |t| {
                    t.edit_selection(|e, _, _| e.accept_all_revisions());
                });
            }
            Command::RejectAllRevisions => {
                self.act(cx, |t| {
                    t.edit_selection(|e, _, _| e.reject_all_revisions());
                });
            }
            Command::InsertToc => {
                let pages = self.page_table();
                self.act(cx, |t| {
                    let at = t.head().block;
                    t.edit_selection(|e, _, _| toc_ui::insert(e, at, &pages).map(|_| ()));
                });
            }
            Command::UpdateToc => {
                let pages = self.page_table();
                self.act(cx, |t| {
                    t.edit_selection(|e, _, _| toc_ui::update(e, &pages).map(|_| ()));
                });
            }
            Command::InsertFootnote | Command::InsertEndnote => {
                if let Some(o) = self.open.as_ref() {
                    let pos = o.input.head();
                    self.open_prompt(PromptKind::Note(pos, c == Command::InsertEndnote), cx);
                }
            }
            _ => return false,
        }
        true
    }

    /// 作成者名を決める。記録中なら以後の記録にも使う。
    pub(crate) fn set_author(&mut self, name: String, cx: &mut Context<Self>) {
        self.author = name.trim().to_string();
        let author = self.author_name();
        if let Some(o) = self.open.as_mut().filter(|o| o.input.is_tracking()) {
            o.input.set_tracking(Some(author.as_str()));
        }
        cx.notify();
    }

    /// 本文のブロックの位置 → ページ番号（1 始まり）。
    fn page_table(&self) -> Vec<u32> {
        let Some(o) = self.open.as_ref() else {
            return vec![];
        };
        let doc = o.input.editor().document();
        (0..doc.body.len())
            .map(|b| {
                o.view
                    .page_of_block(outline::page_block(doc, b))
                    .map_or(1, |p| u32::try_from(p + 1).unwrap_or(u32::MAX))
            })
            .collect()
    }

    /// 吹き出しがあるか（欄を出すかどうか）。
    pub(crate) fn has_margin(&self) -> bool {
        let Some(o) = self.open.as_ref() else {
            return false;
        };
        let doc = o.input.editor().document();
        self.margin_open
            && (!revisions_ui::balloons(doc, self.rev_view).is_empty()
                || !comments_ui::cards(doc, self.show_resolved).is_empty()
                || !footnotes_ui::items(doc).is_empty())
    }

    fn card_button(
        &self,
        id: (&'static str, usize),
        label: &'static str,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        panel::button(id, label).on_click(cx.listener(move |v, _, _, cx| f(v, cx)))
    }

    pub(crate) fn margin_pane(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut col = div()
            .id("margin")
            .w(px(PANE_W))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .bg(theme::PANEL)
            .border_l_1()
            .border_color(theme::BORDER);
        let Some(o) = self.open.as_ref() else {
            return col;
        };
        let doc = o.input.editor().document();
        let editable = !self.reader.on;
        let jump = |v: &mut Self, block: usize, cx: &mut Context<Self>| {
            let b = v.open.as_ref().map_or(0, |o| {
                outline::page_block(o.input.editor().document(), block)
            });
            v.jump_to_heading(b, cx);
        };
        let revs = revisions_ui::balloons(doc, self.rev_view);
        if !revs.is_empty() {
            col = col
                .child(panel::heading("変更履歴"))
                .child(panel::hint(revisions_ui::view_label(self.rev_view)));
            if editable {
                col = col.child(
                    panel::row()
                        .child(self.card_button(
                            ("rev-acc-all", 0),
                            "すべて承諾",
                            cx,
                            |v, cx| {
                                v.run_review_command(Command::AcceptAllRevisions, cx);
                                cx.notify();
                            },
                        ))
                        .child(self.card_button(
                            ("rev-rej-all", 0),
                            "すべて却下",
                            cx,
                            |v, cx| {
                                v.run_review_command(Command::RejectAllRevisions, cx);
                                cx.notify();
                            },
                        )),
                );
            }
        }
        for (i, b) in revs.into_iter().enumerate() {
            let (block, id) = (b.block, b.id);
            col = col.child(
                button::button(("rev", i))
                    .hover(|s| s.bg(theme::HOVER))
                    .px_2()
                    .text_xs()
                    .child(format!("{} {} {}\n{}", b.label, b.author, b.date, b.text))
                    .on_click(cx.listener(move |v, _, _, cx| jump(v, block, cx))),
            );
            if editable {
                col = col.child(
                    panel::row()
                        .child(self.card_button(("rev-acc", i), "承諾", cx, move |v, cx| {
                            v.act(cx, |t| {
                                t.edit_selection(|e, _, _| e.accept_revision(id));
                            })
                        }))
                        .child(self.card_button(("rev-rej", i), "却下", cx, move |v, cx| {
                            v.act(cx, |t| {
                                t.edit_selection(|e, _, _| e.reject_revision(id));
                            })
                        })),
                );
            }
        }
        let cards = comments_ui::cards(doc, self.show_resolved);
        if !cards.is_empty() {
            col = col.child(panel::heading("コメント"));
        }
        for (i, c) in cards.into_iter().enumerate() {
            let (id, block) = (c.id, c.block);
            let mut card = div()
                .flex()
                .flex_col()
                .gap_1()
                .p_1()
                .border_1()
                .border_color(theme::BORDER)
                .text_xs()
                .child(div().text_color(theme::TEXT_MUTED).child(format!(
                    "{} {}{}",
                    c.author,
                    c.date,
                    if c.resolved { "（解決済み）" } else { "" }
                )))
                .child(div().text_color(theme::TEXT_MUTED).child(c.anchor))
                .child(div().child(c.text));
            for (author, text) in c.replies {
                card = card.child(div().pl_2().child(format!("{author}: {text}")));
            }
            let card = card.id(("cm", i)).on_click(cx.listener(move |v, _, _, cx| {
                if let Some(b) = block {
                    jump(v, b, cx);
                }
            }));
            col = col.child(if editable {
                let resolved = c.resolved;
                card.child(
                    panel::row()
                        .child(self.card_button(("cm-reply", i), "返信", cx, move |v, cx| {
                            v.open_prompt(PromptKind::Reply(id), cx)
                        }))
                        .child(self.card_button(
                            ("cm-done", i),
                            if resolved {
                                "未解決に戻す"
                            } else {
                                "解決"
                            },
                            cx,
                            move |v, cx| {
                                v.act(cx, |t| {
                                    t.edit_selection(|e, _, _| {
                                        e.set_comment_resolved(id, !resolved)
                                    });
                                })
                            },
                        ))
                        .child(self.card_button(("cm-del", i), "削除", cx, move |v, cx| {
                            v.act(cx, |t| {
                                t.edit_selection(|e, _, _| e.delete_comment(id));
                            })
                        })),
                )
            } else {
                card
            });
        }
        let notes = footnotes_ui::items(doc);
        if !notes.is_empty() {
            col = col.child(panel::heading("脚注"));
        }
        for (i, n) in notes.into_iter().enumerate() {
            let (id, endnote) = (n.id, n.endnote);
            let row = panel::row().text_xs().child(format!(
                "{}{} {}",
                if endnote { "文末" } else { "" },
                n.number,
                n.text
            ));
            col = col.child(if editable {
                row.child(self.card_button(
                    ("fn-move", i),
                    "キャレットへ移す",
                    cx,
                    move |v, cx| {
                        v.act(cx, |t| {
                            let at = t.head();
                            let mut why = None;
                            t.edit_selection(|e, _, _| {
                                why = footnotes_ui::move_to(e, id, endnote, at).err();
                                Ok(())
                            });
                            if why.is_some() {
                                t.notice = why;
                            }
                        })
                    },
                ))
                .child(self.card_button(
                    ("fn-del", i),
                    "削除",
                    cx,
                    move |v, cx| {
                        v.act(cx, |t| {
                            t.edit_selection(|e, _, _| e.remove_note(id, endnote));
                        })
                    },
                ))
            } else {
                row
            });
        }
        col
    }
}
