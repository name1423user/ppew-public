//! 1行の入力欄（コマンド検索・右パネルの数値・閲覧モードの検索）を画面につなぐ。
//!
//! 入力欄は1つだけ同時に開く（`Viewer::line`）。打った文字と IME は `Viewer` の入力の経路
//! （`EntityInputHandler`、`text.rs`）から、開いている入力欄へ回す。中身の決まりは `ui::line_input`。

use ppew_ui::line_input::{halves, with_caret};
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Bounds, Context, ElementInputHandler, KeyDownEvent, Pixels, Window, canvas, div, prelude::*, px,
};
use ppew_core::edit::{Format, Op, ShapeAddr};
use ppew_slides::command_palette::{self, Command, Palette, TextCmd};
use ppew_slides::find_replace::FindKey;
use ppew_slides::inspector::{self, Field};
use ppew_slides::ui::line_input::LineInput;

use super::text::TextAction;
use super::{Phase, Viewer, panel};
use crate::theme;
use ppew_slides::text_editing::Toggle;

/// 開いている入力欄の用途。
pub(super) enum LineTarget {
    Palette(Palette),
    /// 道具の帯の文字の大きさ（pt）。文字の編集は抜けずに開き、選んだ文字に当てる。
    Size {
        now: String,
    },
    /// 右パネルの数値の欄。開いたときの図形（スライドと番号）に当てる。
    Field {
        field: Field,
        slide: usize,
        shape: usize,
    },
    /// 閲覧モードの文字の検索。
    Search,
    /// 編集モードの検索語・置換語の欄（`find.rs`）。
    Find,
    Replace,
    /// 右パネルのコメントの本文（今のスライドに足す。`comments.rs`）。
    Comment,
    /// 作者名が未設定のとき、足す前に聞く（本文は `body` に持つ）。
    CommentAuthor {
        body: String,
        /// 返信のとき `(スライド, コメントの番号)`。
        reply: Option<(usize, usize)>,
    },
    /// コメントへの返信の本文（スライドとコメントの番号）。
    Reply {
        slide: usize,
        comment: usize,
    },
}

pub(super) struct Line {
    pub target: LineTarget,
    pub input: LineInput,
    /// 入力欄を描いた場所（IME の候補の窓の位置に使う）。
    pub bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Viewer {
    /// 入力欄を開く（文字の編集中なら抜ける）。
    pub(super) fn open_line(&mut self, target: LineTarget, text: &str, cx: &mut Context<Self>) {
        // 大きさの欄とコマンド検索は、選んだ文字に当てるので編集を抜けない。
        if self.editing() && !matches!(target, LineTarget::Size { .. } | LineTarget::Palette(_)) {
            self.exit_text(cx);
        }
        // 別の欄に移るときは、打ちかけの数値を当ててから。
        if matches!(
            &self.line,
            Some(Line {
                target: LineTarget::Field { .. },
                ..
            })
        ) {
            self.commit_field(cx);
        }
        // 開いた時は全部を選ぶ（打てばそのまま置き換わる）。
        let mut input = LineInput::new(text);
        input.select_all();
        self.line = Some(Line {
            target,
            input,
            bounds: Rc::default(),
        });
        self.line_changed(cx);
    }

    /// 大きさの欄を開く。文字を選んでいないときは理由を出す（大きくする・小さくするボタンと同じ）。
    pub(super) fn open_size(&mut self, now: String, cx: &mut Context<Self>) {
        let bold = Command::Text(TextCmd::Toggle(Toggle::Bold));
        let why = self
            .command_ctx()
            .and_then(|c| command_palette::available(bold, &c).err());
        if let Some(why) = why {
            self.notify(why, false, cx);
            return;
        }
        self.open_line(LineTarget::Size { now: now.clone() }, &now, cx);
    }

    pub(super) fn close_line(&mut self, cx: &mut Context<Self>) {
        if self.line.take().is_some() {
            cx.notify();
        }
    }

    /// 入力欄の文字が変わった: 候補・検索をやり直す。
    pub(super) fn line_changed(&mut self, cx: &mut Context<Self>) {
        let Some(line) = &mut self.line else {
            return;
        };
        match &mut line.target {
            LineTarget::Palette(_) => self.palette_refresh(),
            LineTarget::Search => {
                let q = line.input.text().to_string();
                self.reader_search(&q, cx);
            }
            LineTarget::Find => {
                let q = line.input.text().to_string();
                self.find_changed(&q, cx);
            }
            LineTarget::Replace => {
                if let Some(f) = &mut self.find {
                    f.with = line.input.text().to_string();
                }
            }
            LineTarget::Field { .. }
            | LineTarget::Size { .. }
            | LineTarget::Comment
            | LineTarget::Reply { .. }
            | LineTarget::CommentAuthor { .. } => {}
        }
        cx.notify();
    }

    /// 入力欄が開いているときのキー。扱ったら真。文字そのものは入力の経路へ流す（偽）。
    pub(super) fn line_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(line) = &mut self.line else {
            return false;
        };
        // 変換中のキー（Enter での確定・Esc での取り消しを含む）は IME に任せる。
        if line.input.is_composing() {
            return false;
        }
        match event.keystroke.key.as_str() {
            "escape" if matches!(line.target, LineTarget::Find | LineTarget::Replace) => {
                self.close_find(cx)
            }
            "escape" => self.close_line(cx),
            "enter" => self.commit_line(event.keystroke.modifiers.shift, window, cx),
            "tab" if matches!(line.target, LineTarget::Field { .. }) => {
                self.commit_field_and_step(false, event.keystroke.modifiers.shift, cx)
            }
            // 置換の帯では、Tab / Shift+Tab で検索の欄と置換の欄を行き来する。
            "tab" if matches!(line.target, LineTarget::Find | LineTarget::Replace) => {
                let to_with = matches!(line.target, LineTarget::Find);
                if let Some(f) = self.find.as_ref().filter(|f| f.replacing) {
                    let (target, text) = if to_with {
                        (LineTarget::Replace, f.with.clone())
                    } else {
                        (LineTarget::Find, f.query.clone())
                    };
                    self.open_line(target, &text, cx);
                }
            }
            "backspace" => {
                line.input.backspace();
                self.line_changed(cx);
            }
            "delete" => {
                line.input.delete();
                self.line_changed(cx);
            }
            "left" | "right" | "home" | "end" => {
                let k = &event.keystroke;
                line.input.move_key(&k.key, k.modifiers.shift);
                cx.notify();
            }
            "up" | "down" => {
                if let LineTarget::Palette(p) = &mut line.target {
                    p.step(event.keystroke.key == "down");
                    cx.notify();
                }
            }
            _ => return false,
        }
        true
    }

    /// Enter: コマンドを実行する・数値を当てる・次の当たりへ（Shift で前）。
    pub(super) fn commit_line(&mut self, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = &self.line else {
            return;
        };
        match &line.target {
            LineTarget::Palette(p) => {
                let chosen = p.chosen().and_then(|i| self.commands.get(i)).cloned();
                self.close_line(cx);
                if let Some(entry) = chosen {
                    self.run_from_palette(entry.command, window, cx);
                }
            }
            LineTarget::Size { .. } => self.commit_size(cx),
            LineTarget::Search => self.reader_next(!shift, cx),
            LineTarget::Find => self.find_key(FindKey::Next(!shift), cx),
            LineTarget::Replace => self.replace_one(cx),
            LineTarget::Field { .. } => self.commit_field_and_step(true, false, cx),
            LineTarget::Comment => self.add_comment(cx),
            LineTarget::Reply { slide, comment } => {
                let (slide, comment) = (*slide, *comment);
                self.add_reply(slide, comment, cx)
            }
            LineTarget::CommentAuthor { .. } => self.confirm_comment_author(cx),
        }
    }

    /// 大きさの欄を当てて閉じる。空か変えていなければ何もしない。読めない値は理由を出して開いたまま。
    fn commit_size(&mut self, cx: &mut Context<Self>) {
        let Some(Line {
            target: LineTarget::Size { now },
            input,
            ..
        }) = &self.line
        else {
            return;
        };
        let text = input.committed();
        if text.trim().is_empty() || text == *now {
            self.close_line(cx);
            return;
        }
        match inspector::parse_number(text.trim()).filter(|v| (1.0..=4000.0).contains(v)) {
            Some(v) => {
                self.close_line(cx);
                let size = (v * 100.0).round() as u32;
                self.text_action(TextAction::Set(Format::Size(size)), cx);
            }
            None => self.notify("文字の大きさは 1〜4000 の数にしてください", true, cx),
        }
    }

    /// 欄を当てる。グラフのデータの表では、続けて Enter で下の、Tab / Shift+Tab で隣の値へ移る。
    fn commit_field_and_step(&mut self, down: bool, back: bool, cx: &mut Context<Self>) {
        let Some(Line {
            target:
                LineTarget::Field {
                    field,
                    slide,
                    shape,
                },
            ..
        }) = &self.line
        else {
            return;
        };
        let (field, slide, shape) = (*field, *slide, *shape);
        self.commit_field(cx);
        if self.line.is_some() || !matches!(field, Field::Chart { .. }) {
            return;
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let addr = ShapeAddr::top(slide, shape);
        let Ok(chart) = inspector::chart_of(&doc.presentation, &addr) else {
            return;
        };
        let rows = inspector::chart_grid(chart).rows;
        let width = rows.first().map_or(0, |(_, c)| c.len());
        let cells: Vec<Field> = rows
            .iter()
            .flat_map(|(_, c)| c.iter().map(|c| c.field))
            .collect();
        let step = if down { width } else { 1 };
        let next = cells.iter().position(|f| *f == field).and_then(|i| {
            if back {
                i.checked_sub(step)
            } else {
                i.checked_add(step)
            }
        });
        if let Some(&field) = next.and_then(|i| cells.get(i)) {
            self.open_line(
                LineTarget::Field {
                    field,
                    slide,
                    shape,
                },
                "",
                cx,
            );
        }
    }

    /// 数値の欄を当てて閉じる。空なら何もせず閉じる。読めない値なら理由を出して開いたまま。
    pub(super) fn commit_field(&mut self, cx: &mut Context<Self>) {
        let Some(Line {
            target:
                LineTarget::Field {
                    field,
                    slide,
                    shape,
                },
            input,
            ..
        }) = &self.line
        else {
            return;
        };
        let (field, slide, shape) = (*field, *slide, *shape);
        let text = input.committed();
        // 代わりの文は、空で確定すると消す。
        if text.trim().is_empty() && field != Field::AltText {
            self.close_line(cx);
            return;
        }
        match self.field_ops(field, slide, shape, &text) {
            Ok(ops) => {
                self.close_line(cx);
                self.edit(ops, cx);
            }
            Err(why) => self.notify(why, true, cx),
        }
    }

    /// 数値の欄に入れた文字から操作を作る。
    fn field_ops(
        &self,
        field: Field,
        slide: usize,
        shape: usize,
        text: &str,
    ) -> Result<Vec<Op>, &'static str> {
        let Phase::Ready(doc) = &self.phase else {
            return Err("資料が開かれていません");
        };
        let pres = &doc.presentation;
        let addr = ShapeAddr::top(slide, shape);
        match field {
            Field::X | Field::Y | Field::Width | Field::Height => {
                inspector::position_op(pres, slide, shape, field, text)
                    .map(|op| op.into_iter().collect())
            }
            Field::ColumnWidth | Field::RowHeight => {
                let range = panel::table_range(doc, shape).ok_or("表が見つかりません")?;
                inspector::table_len_ops(pres, &addr, range, field, text)
            }
            Field::AltText => Ok(inspector::alt_text_op(pres, slide, shape, text)
                .into_iter()
                .collect()),
            Field::Chart { .. } => inspector::chart_value_op(pres, &addr, field, text)
                .map(|op| op.into_iter().collect()),
            Field::TransitionDuration => {
                // 欄の値は今の1枚のもの。一覧で複数選んでいれば、切り替えのある残りにも当てる。
                let first = inspector::transition_duration_op(pres, slide, text)?;
                let rest = doc
                    .marked_slides()
                    .into_iter()
                    .filter(|&i| i != slide)
                    .filter_map(|i| inspector::transition_duration_op(pres, i, text).ok()?);
                Ok(first.into_iter().chain(rest).collect())
            }
        }
    }

    /// 開いている入力欄が `field`（図形 `shape`）か。
    pub(super) fn field_active(&self, field: Field, shape: usize) -> bool {
        matches!(&self.line, Some(Line { target: LineTarget::Field { field: f, shape: s, .. }, .. }) if *f == field && *s == shape)
    }

    /// 入力欄の中身（文字とカーソル）。開いている欄の中に置き、打った文字をここで受ける。
    pub(super) fn line_view(&self, placeholder: &str, cx: &mut Context<Self>) -> gpui::Div {
        let Some(line) = &self.line else {
            return div();
        };
        let entity = cx.entity();
        let focus = self.focus.clone();
        let cell = line.bounds.clone();
        let text = line.input.text();
        let (before, after) = halves(&line.input, theme::SLIDES.tint);
        let shown = if text.is_empty() {
            placeholder.to_string().into_any_element()
        } else {
            before.into_any_element()
        };
        let composing = line.input.is_composing();
        div()
            .relative()
            .flex()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .child(
                div()
                    .text_color(if text.is_empty() {
                        theme::TEXT_MUTED
                    } else {
                        theme::TEXT
                    })
                    .when(composing, |d| d.underline())
                    .child(shown),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(1.))
                    .h(px(14.))
                    .bg(theme::SLIDES.accent),
            )
            .when(line.input.cursor() < text.len(), |d| {
                d.child(
                    div()
                        .text_color(theme::TEXT)
                        .when(composing, |d| d.underline())
                        .child(after),
                )
            })
            .child(
                canvas(
                    move |b, _, _| cell.set(Some(b)),
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                    },
                )
                .absolute()
                .size_full(),
            )
    }

    /// `line_view` の折り返す版（カーソルは文字 │ で挟む）。
    pub(super) fn wrapped_line_view(&self, placeholder: &str, cx: &mut Context<Self>) -> gpui::Div {
        let Some(line) = &self.line else {
            return div();
        };
        let entity = cx.entity();
        let focus = self.focus.clone();
        let cell = line.bounds.clone();
        let shown = if line.input.text().is_empty() {
            div()
                .text_color(theme::TEXT_MUTED)
                .child(format!("\u{2502}{placeholder}"))
        } else {
            div()
                .text_color(theme::TEXT)
                .child(with_caret(&line.input, theme::SLIDES.tint))
        };
        div()
            .relative()
            .w_full()
            .min_w_0()
            .whitespace_normal()
            .child(shown)
            .child(
                canvas(
                    move |b, _, _| cell.set(Some(b)),
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}
