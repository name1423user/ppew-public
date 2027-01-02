//! 本文ページの右クリックのメニューとダブルクリック。ページの点は表示の pt。
//! 操作はどれも他の道（道具バー・右の欄・キー）と同じ処理を呼ぶ。

use gpui::{
    Context, Deferred, MouseDownEvent, Pixels, Point, Window, anchored, deferred, prelude::*, px,
};
use ppew_pdfcore::save::{Annotation, AnnotationKind};
use ppew_ui::menu::{menu, menu_row, menu_sep};

use crate::annotate_ui::{self, Tool};
use crate::command_palette::Command;
use crate::{Field, PdfApp, State, link_confirm, page_geom, ui_layout};

/// 押した場所にあるもの。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    /// 選んでいる文字の上。
    Selection,
    /// 注釈の上（`model.annotations` の番号）。
    Annotation(usize),
    /// その他。
    Page,
}

pub struct Menu {
    at: Point<Pixels>,
    page: usize,
    p: [f32; 2],
    spot: Spot,
    /// 開いたときのクリップボードの文字（編集できて、文字があるときだけ）。
    paste: Option<String>,
}

#[derive(Debug, Clone, Copy)]
enum Action {
    Copy,
    Mark(Tool),
    Edit(usize),
    Delete(usize),
    Add(Tool),
    Paste,
    SelectAll,
    CopyTable,
    Run(Command),
}

impl PdfApp {
    /// 窓の点を（ページ, 表示の pt）にする。ページの外は `None`。
    fn page_point(&self, at: Point<Pixels>) -> Option<(usize, [f32; 2])> {
        let State::Ready(v) = &self.state else {
            return None;
        };
        let at = at - self.canvas_bounds.get()?.origin;
        let pos = (f32::from(at.x), f32::from(at.y));
        let layout = v.layout();
        let off_x = ((self.view_px.0 - layout.width) / 2.0).max(0.0) - v.scroll.0;
        let b = annotate_ui::box_at(&layout.boxes, off_x, v.scroll.1, pos)?;
        let p = annotate_ui::to_display(b, v.doc.sizes[b.page], off_x, v.scroll.1, pos);
        Some((b.page, p))
    }

    /// 注釈の左上の、窓の中の位置（本文の入力欄を出す場所）。
    pub(crate) fn annot_window_point(&self, a: &Annotation) -> Point<Pixels> {
        let origin = self.canvas_bounds.get().map_or_default(|b| b.origin);
        let State::Ready(v) = &self.state else {
            return origin;
        };
        let layout = v.layout();
        let Some(b) = layout.boxes.iter().find(|b| b.page == a.page) else {
            return origin;
        };
        let [x, y, ..] = page_geom(v, a.page).rect_to_display(a.rect);
        let scale = b.w / v.doc.sizes[a.page].0.max(1.0);
        let off_x = ((self.view_px.0 - layout.width) / 2.0).max(0.0) - v.scroll.0;
        origin
            + gpui::point(
                px(off_x + b.x + x * scale),
                px(b.y - v.scroll.1 + y * scale),
            )
    }

    fn open_text_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.annot.pending.is_some() {
            self.select = None;
            self.field = Field::AnnotText;
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// 道具なしのダブルクリック。文字・付箋の注釈は本文を直し、何も無い所は文字を足す。
    /// 扱わない（文字の行・リンク・ほかの注釈の上）なら `false` で、1回押しと同じ動きになる。
    pub(crate) fn page_double_click(
        &mut self,
        page: usize,
        p: [f32; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let State::Ready(v) = &self.state else {
            return false;
        };
        let geom = page_geom(v, page);
        let mode = self.edit_mode();
        if let Some(i) = annotate_ui::hit_test(&self.annot.model.annotations, &geom, page, p) {
            let kind = self.annot.model.annotations[i].value.kind;
            if !matches!(kind, AnnotationKind::FreeText | AnnotationKind::Note) {
                return false;
            }
            self.annot.selected = Some(i);
            self.annot.moving = None;
            self.annot.edit_text(mode, i);
        } else {
            let (x, y) = (f64::from(p[0]), f64::from(p[1]));
            // 行を読み終わる前は、何も無い所とみなす（Esc で何も足さずに閉じられる）。
            let on_text = self.annot.lines.as_ref().is_some_and(|(q, lines)| {
                *q == page
                    && lines.iter().any(|l| {
                        let [x, y] = l.to_line([x, y]);
                        (l.x0..=l.x1).contains(&x)
                            && (l.baseline - 0.8 * l.font_size..=l.baseline + 0.2 * l.font_size)
                                .contains(&y)
                    })
            });
            let on_link = link_confirm::link_boxes(&self.actions, page, &geom, 1.0)
                .iter()
                .any(|l| (l.x..=l.x + l.w).contains(&p[0]) && (l.y..=l.y + l.h).contains(&p[1]));
            if on_text || on_link {
                return false;
            }
            self.annot.selected = None;
            self.annot.type_at(Tool::Text, &geom, page, p);
        }
        self.open_text_input(window, cx);
        true
    }

    pub(crate) fn context_open(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 入力中・置き場所を選ぶ間・段落を直す道具では出さない。
        if self.annot.pending.is_some()
            || self.sig_placing()
            || self.sign_placing()
            || self.text.on
            || !self.form_commit()
        {
            return;
        }
        let Some((page, p)) = self.page_point(e.position) else {
            return;
        };
        let State::Ready(v) = &self.state else {
            return;
        };
        let geom = page_geom(v, page);
        let on_selection = self.selection().is_some_and(|(q, rects, _)| {
            q == page
                && rects
                    .iter()
                    .any(|r| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3])
        });
        let hit = annotate_ui::hit_test(&self.annot.model.annotations, &geom, page, p)
            .filter(|_| self.edit_mode().allows_edit());
        // 表のマスの余白のように、字の無い所でも選んだ範囲の中なら出す（注釈の上は注釈が先）。
        let in_area = self
            .select
            .zip(self.selection())
            .is_some_and(|(s, (q, rects, _))| {
                q == page && crate::text_select::in_area(&s, &rects, p)
            });
        let spot = if on_selection {
            Spot::Selection
        } else if let Some(i) = hit {
            self.annot.selected = Some(i);
            Spot::Annotation(i)
        } else if in_area {
            Spot::Selection
        } else {
            Spot::Page
        };
        let paste = cx
            .read_from_clipboard()
            .filter(|_| self.edit_mode().allows_edit())
            .and_then(|c| c.text())
            .map(|t| ui_layout::paste_text(&t, true).replace('\t', " "))
            .map(|t| t.trim_end().to_string())
            .filter(|t| !t.is_empty());
        self.context = Some(Menu {
            paste,
            at: e.position,
            page,
            p,
            spot,
        });
        window.focus(&self.over, cx);
        // 押した根へ焦点が移ると Esc がメニューに届かない。
        window.prevent_default();
        cx.notify();
    }

    fn context_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn context_run(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.context.take() else {
            return;
        };
        window.focus(&self.focus, cx);
        cx.notify();
        let State::Ready(v) = &self.state else {
            return;
        };
        let geom = page_geom(v, m.page);
        let mode = self.edit_mode();
        match action {
            Action::Copy => self.copy_selection(cx),
            Action::CopyTable => self.copy_table(cx),
            Action::Mark(tool) => {
                if let Some((page, rects, _)) = self.selection()
                    && self.annot.mark(mode, &geom, tool, page, &rects)
                {
                    self.select = None;
                    self.annot.status = None;
                }
            }
            Action::Edit(i) => {
                self.annot.edit_text(mode, i);
                self.open_text_input(window, cx);
            }
            Action::Delete(i) => {
                self.annot.selected = Some(i);
                self.delete_selection(cx);
            }
            Action::Add(tool) => {
                if mode.allows_edit() {
                    self.annot.type_at(tool, &geom, m.page, m.p);
                    self.open_text_input(window, cx);
                }
            }
            Action::Paste => {
                let Some(text) = m.paste.filter(|_| mode.allows_edit()) else {
                    return;
                };
                if text.len() > ppew_pdfcore::model::MAX_VALUE_LEN {
                    self.error = Some("貼り付ける文字が長すぎます。短くしてください");
                    return;
                }
                // 入力欄と同じ確定を通す（枠合わせ・失敗の表示）。
                self.annot.type_at(Tool::Text, &geom, m.page, m.p);
                if let Some(q) = self.annot.pending.as_mut() {
                    q.input.replace_multiline(None, &text);
                }
                self.open_text_input(window, cx);
                self.annot_text_done(true, cx);
            }
            Action::SelectAll => {
                self.annot.selected = None;
                self.select = Some(crate::text_select::Selection::all(m.page));
                self.load_lines(m.page, cx);
            }
            Action::Run(c) => self.run_command(c, window, cx),
        }
    }

    pub(crate) fn context_view(&self, cx: &mut Context<Self>) -> Option<Deferred> {
        let m = self.context.as_ref()?;
        let edit = self.edit_mode().allows_edit();
        let mut rows: Vec<Option<(&'static str, &'static str, Action)>> = Vec::new();
        match m.spot {
            Spot::Selection => {
                rows.push(Some(("ctx-copy", "コピー", Action::Copy)));
                rows.push(Some(("ctx-table", "表としてコピー", Action::CopyTable)));
                if edit {
                    rows.push(Some(("ctx-marker", "蛍光ペン", Action::Mark(Tool::Marker))));
                    rows.push(Some(("ctx-under", "下線", Action::Mark(Tool::Underline))));
                    rows.push(Some((
                        "ctx-strike",
                        "取り消し線",
                        Action::Mark(Tool::StrikeOut),
                    )));
                }
            }
            Spot::Annotation(i) => {
                let free = self
                    .annot
                    .model
                    .annotations
                    .get(i)
                    .is_some_and(|e| e.value.kind == AnnotationKind::FreeText);
                let label = if free {
                    "文字を直す"
                } else {
                    "メモを編集"
                };
                rows.push(Some(("ctx-edit", label, Action::Edit(i))));
                rows.push(Some(("ctx-delete", "削除", Action::Delete(i))));
            }
            Spot::Page => {
                if edit {
                    rows.push(Some((
                        "ctx-text",
                        "ここに文字を追加",
                        Action::Add(Tool::Text),
                    )));
                    rows.push(Some((
                        "ctx-note",
                        "ここにメモを追加",
                        Action::Add(Tool::Note),
                    )));
                    if m.paste.is_some() {
                        rows.push(Some(("ctx-paste", "貼り付け", Action::Paste)));
                    }
                    rows.push(None);
                }
                rows.push(Some((
                    "ctx-all",
                    "このページの文字を全部選ぶ",
                    Action::SelectAll,
                )));
                rows.push(None);
                for (id, label, c) in [
                    ("ctx-in", "拡大", Command::ZoomIn),
                    ("ctx-out", "縮小", Command::ZoomOut),
                    ("ctx-width", "幅に合わせる", Command::FitWidth),
                    ("ctx-page", "ページ全体を表示", Command::FitPage),
                ] {
                    rows.push(Some((id, label, Action::Run(c))));
                }
            }
        }
        let close = cx.listener(|app: &mut Self, _: &(), window, cx| app.context_close(window, cx));
        let mut list = menu(&self.over, 220.0, close);
        for row in rows {
            list = match row {
                None => list.child(menu_sep()),
                Some((id, label, action)) => list.child(menu_row(id, label, "").on_click(
                    cx.listener(move |app, _, window, cx| app.context_run(action, window, cx)),
                )),
            };
        }
        Some(
            deferred(
                anchored()
                    .position(m.at)
                    .snap_to_window_with_margin(px(8.0))
                    .child(list),
            )
            .with_priority(3),
        )
    }
}
