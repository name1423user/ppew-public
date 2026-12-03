//! 右パネルのコメントの一覧と、追加・削除の入口（PLAN M8-T03b・T03c-a）。
//! 並べる中身と決まりは `ppew_slides::comments_panel`。編集は `Op::InsertComment`・`Op::DeleteComment` を `edit` に通す
//! （元に戻す・やり直しが効く。閲覧モードでは入口を出さず、`edit` も何もしない。AC-042）。

use std::time::SystemTime;

use gpui::{Context, div, prelude::*, px};
use ppew_slides::comments_panel as cm;
use ppew_slides::ui::{layout as ly, settings};

use super::line::LineTarget;
use super::{Doc, Phase, Viewer};
use crate::theme;

impl Viewer {
    /// 一覧の区切り（見出し・空の表示・各行・追加の欄）。編集モードの右パネルと閲覧モードのパネルで共用する。
    pub(super) fn comments_section(&self, doc: &Doc, cx: &mut Context<Self>) -> gpui::Div {
        let rows = cm::rows(doc.slide());
        let entry = cm::entry_shown(self.mode);
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().pt_2().text_color(theme::TEXT).child(cm::HEADING));
        if rows.is_empty() {
            sec = sec.child(
                div()
                    .text_xs()
                    .text_color(theme::TEXT_MUTED)
                    .child(cm::EMPTY),
            );
        }
        let slide = doc.current;
        for (n, r) in rows.into_iter().enumerate() {
            let mut meta = div()
                .flex()
                .flex_wrap()
                .gap_1()
                .text_xs()
                .text_color(theme::TEXT_MUTED)
                .child(div().text_color(theme::TEXT).child(r.author))
                .child(r.created);
            if r.resolved && r.depth == 0 {
                meta = meta.child(format!("・{}", cm::RESOLVED));
            }
            let mut item = div()
                .flex()
                .flex_col()
                .gap_1()
                .text_sm()
                .child(meta)
                .child(div().whitespace_normal().child(r.body));
            if r.legacy {
                item = item.child(
                    div()
                        .text_xs()
                        .text_color(theme::TEXT_MUTED)
                        .child(cm::LEGACY),
                );
            }
            if entry && r.depth == 0 {
                let index = r.index;
                item = item.child(
                    super::button(("comment-delete", n))
                        .px_2()
                        .rounded_sm()
                        .text_xs()
                        .text_color(theme::TEXT_MUTED)
                        .hover(|s| s.bg(theme::HOVER))
                        .child(cm::DELETE)
                        .on_click(
                            cx.listener(move |v, _, _, cx| v.delete_comment(slide, index, cx)),
                        ),
                );
            }
            if entry && r.depth == 0 && !r.legacy {
                let index = r.index;
                let (label, id) = if r.resolved {
                    (cm::UNRESOLVE, "comment-unresolve")
                } else {
                    (cm::RESOLVE, "comment-resolve")
                };
                let btn = |id: (&'static str, usize), label: &'static str| {
                    super::button(id)
                        .px_2()
                        .rounded_sm()
                        .text_xs()
                        .text_color(theme::TEXT_MUTED)
                        .hover(|s| s.bg(theme::HOVER))
                        .child(label)
                };
                item = item.child(
                    div()
                        .flex()
                        .gap_1()
                        .child(btn(("comment-reply", n), cm::REPLY).on_click(cx.listener(
                            move |v, _, _, cx| {
                                v.open_line(
                                    LineTarget::Reply {
                                        slide,
                                        comment: index,
                                    },
                                    "",
                                    cx,
                                )
                            },
                        )))
                        .child(btn((id, n), label).on_click(
                            cx.listener(move |v, _, _, cx| v.toggle_resolved(slide, index, cx)),
                        )),
                );
                let open = matches!(&self.line, Some(l)
                    if matches!(l.target, LineTarget::Reply { slide: s, comment: c } if s == slide && c == index));
                if open {
                    item = item.child(self.find_input(
                        "comment-reply-input",
                        true,
                        "",
                        cm::REPLY_PLACEHOLDER,
                        cx,
                    ));
                }
            }
            if r.depth > 0 {
                item = item.pl_4().border_l_1().border_color(theme::BORDER);
            }
            if r.depth == 0 && self.comment_focus.is(slide, r.index) {
                item = item.border_1().border_color(theme::ACCENT).rounded_sm();
            }
            sec = sec.child(item);
        }
        if entry && doc.slide().is_some() {
            let on = matches!(&self.line, Some(l) if matches!(l.target, LineTarget::Comment));
            sec = sec
                .child(
                    self.find_input("comment-input", on, "", cm::PLACEHOLDER, cx)
                        .on_click(cx.listener(|v, _, _, cx| {
                            let on =
                                matches!(&v.line, Some(l) if matches!(l.target, LineTarget::Comment));
                            if !on {
                                v.open_line(LineTarget::Comment, "", cx);
                            }
                        })),
                )
                .child(
                    super::button("comment-add")
                        .px_2()
                        .rounded_sm()
                        .text_xs()
                        .hover(|s| s.bg(theme::HOVER))
                        .child(cm::ADD)
                        .on_click(cx.listener(|v, _, _, cx| v.add_comment(cx))),
                );
        }
        // 作者名が未設定: 足す前に聞く。
        if let Some(l) = &self.line
            && matches!(l.target, LineTarget::CommentAuthor { .. })
        {
            sec = sec
                .child(div().text_xs().child(settings::ASK_AUTHOR))
                .child(self.find_input("comment-author", true, "", "作者名", cx));
        }
        sec
    }

    /// スライド上の印（位置のあるコメントだけ。閲覧モードでも出す）。押すと右の一覧の該当コメントへ移る。
    pub(super) fn comment_markers(
        &self,
        doc: &Doc,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Stateful<gpui::Div>> {
        // 位置が無い（追加直後など）コメントは印を出さず、一覧だけ。
        let (Some(area), Some(bounds)) = (self.slide_area(doc), self.center.get()) else {
            return Vec::new();
        };
        let slide = doc.current;
        cm::markers(doc.slide())
            .into_iter()
            .map(|m| {
                let (x, y) = cm::marker_px(area, doc.size(), &m);
                let index = m.index;
                div()
                    .id(("comment-marker", index))
                    .absolute()
                    .left(px(x - f32::from(bounds.origin.x) - 8.0))
                    .top(px(y - f32::from(bounds.origin.y) - 8.0))
                    .size(px(16.0))
                    .rounded_full()
                    .bg(theme::ACCENT)
                    .border_1()
                    .border_color(theme::TEXT)
                    .when(m.resolved, |d| d.opacity(0.5))
                    .cursor_pointer()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            cx.stop_propagation();
                            v.reveal_comment(slide, index, cx);
                        }),
                    )
            })
            .collect()
    }

    /// 印を押した: 一覧（何も選んでいないときのパネル）に移り、該当を強調する。
    fn reveal_comment(&mut self, slide: usize, index: usize, cx: &mut Context<Self>) {
        self.comment_focus.reveal(slide, index);
        self.show_comments(cx);
    }

    /// ⌘K「コメント一覧を開く」: 選択を外して右パネルを出す（狭い幅でも開く）。
    pub(super) fn show_comments(&mut self, cx: &mut Context<Self>) {
        if !self.reading()
            && let Phase::Ready(doc) = &mut self.phase
        {
            doc.selection = Default::default();
        }
        self.panel.open();
        cx.notify();
    }

    /// 閲覧モードのパネル（コメントの一覧だけ。書き換えの入口は出さない。AC-042）。
    pub(super) fn reader_comments_panel(
        &self,
        doc: &Doc,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("reader-comments")
            .w(px(ly::RIGHT_PANEL_W))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .p_3()
            .bg(theme::PANEL)
            .border_l_1()
            .border_color(theme::BORDER)
            .child(self.comments_section(doc, cx))
    }

    /// 「追加」・Enter: 欄の本文を今のスライドに足す。作者名が未設定なら先に聞く。
    pub(super) fn add_comment(&mut self, cx: &mut Context<Self>) {
        if self.reading() {
            return;
        }
        let body = match &self.line {
            Some(l) if matches!(l.target, LineTarget::Comment) => l.input.committed(),
            _ => String::new(),
        };
        if body.trim().is_empty() {
            self.notify(cm::EMPTY_BODY, true, cx);
            return;
        }
        match settings::author_for_new(&settings::load()) {
            settings::Author::Ready(name) => self.insert_comment(&body, &name, cx),
            settings::Author::Ask(_) => {
                self.open_line(LineTarget::CommentAuthor { body, reply: None }, "", cx)
            }
        }
    }

    /// 作者名の欄で Enter: 保存してから足す。空なら欄を残して知らせる。
    pub(super) fn confirm_comment_author(&mut self, cx: &mut Context<Self>) {
        let Some(l) = &self.line else {
            return;
        };
        let LineTarget::CommentAuthor { body, reply } = &l.target else {
            return;
        };
        let (body, reply) = (body.clone(), *reply);
        let mut s = settings::load();
        let prompt = settings::AuthorPrompt {
            input: l.input.clone(),
        };
        match prompt.confirm(&mut s) {
            Ok(name) => {
                // 保存に失敗しても、このコメントは足す（次回また聞く）。
                let _ = settings::save(&s);
                match reply {
                    Some((slide, comment)) => self.insert_reply(slide, comment, &body, &name, cx),
                    None => self.insert_comment(&body, &name, cx),
                }
            }
            Err(why) => self.notify(why, true, cx),
        }
    }

    fn insert_comment(&mut self, body: &str, author: &str, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let op = cm::insert_op(
            &doc.presentation,
            doc.current,
            body,
            author,
            SystemTime::now(),
        );
        match op {
            Ok(op) => {
                self.close_line(cx);
                self.edit(vec![op], cx);
            }
            Err(why) => self.notify(why, true, cx),
        }
    }

    fn delete_comment(&mut self, slide: usize, index: usize, cx: &mut Context<Self>) {
        if self.reading() {
            return;
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        match cm::delete_op(&doc.presentation, slide, index) {
            Ok(op) => {
                self.comment_focus = Default::default();
                self.edit(vec![op], cx)
            }
            Err(why) => self.notify(why, true, cx),
        }
    }

    /// 「解決」「解決を取り消す」。
    fn toggle_resolved(&mut self, slide: usize, index: usize, cx: &mut Context<Self>) {
        if self.reading() {
            return;
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        match cm::toggle_resolved_op(&doc.presentation, slide, index) {
            Ok(op) => self.edit(vec![op], cx),
            Err(why) => self.notify(&why, true, cx),
        }
    }

    /// 返信欄で Enter: 作者名が未設定なら先に聞く。
    pub(super) fn add_reply(&mut self, slide: usize, comment: usize, cx: &mut Context<Self>) {
        if self.reading() {
            return;
        }
        let body = match &self.line {
            Some(l) if matches!(l.target, LineTarget::Reply { .. }) => l.input.committed(),
            _ => return,
        };
        if body.trim().is_empty() {
            self.notify(cm::EMPTY_BODY, true, cx);
            return;
        }
        match settings::author_for_new(&settings::load()) {
            settings::Author::Ready(name) => self.insert_reply(slide, comment, &body, &name, cx),
            settings::Author::Ask(_) => self.open_line(
                LineTarget::CommentAuthor {
                    body,
                    reply: Some((slide, comment)),
                },
                "",
                cx,
            ),
        }
    }

    fn insert_reply(
        &mut self,
        slide: usize,
        comment: usize,
        body: &str,
        author: &str,
        cx: &mut Context<Self>,
    ) {
        if self.reading() {
            return;
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        match cm::reply_op(
            &doc.presentation,
            slide,
            comment,
            body,
            author,
            SystemTime::now(),
        ) {
            Ok(op) => {
                self.close_line(cx);
                self.edit(vec![op], cx);
            }
            Err(why) => self.notify(&why, true, cx),
        }
    }
}
