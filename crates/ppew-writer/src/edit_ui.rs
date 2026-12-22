//! 表・画像・ページ設定・検索と置換の画面（WR-M3-5b・6b・7b・8b）。GPUI の要素の組み立てと配線だけ。
//! 決まりは `table_ui`・`image_ui`・`sections_ui`・`find_replace` に書いてテスト済み。
// mutants: untested — GPUI の要素の組み立て（決まりは各モジュールでテスト済み）

use std::path::PathBuf;

use gpui::{Context, PathPromptOptions, Window, div, prelude::*, px};
use ppew_ui::line_input::LineInput;
use ppew_ui::{button, panel, theme};
use ppew_wml::edit::Pos;

use crate::find_replace::{FindBar, Match};
use crate::image_ui;
use crate::sections_ui::{self, Prompt, PromptKind};
use crate::table_ui::{self, Dir, TableSel};
use crate::{WriterApp, outline, styles_ui};

/// 文字を入れる1行の欄（キャレット付き）。
fn line_box(
    id: &'static str,
    input: &LineInput,
    active: bool,
    w: f32,
    hint: &'static str,
) -> gpui::Stateful<gpui::Div> {
    let text = input.text();
    let (before, after) = text.split_at(input.cursor().min(text.len()));
    let mut b = div()
        .id(id)
        .flex()
        .items_center()
        .w(px(w))
        .px_1()
        .border_1()
        .border_color(if active { theme::ACCENT } else { theme::BORDER })
        .child(before.to_string());
    if active {
        b = b.child(div().flex_none().w(px(1.)).h(px(14.)).bg(theme::TEXT));
    }
    b = b.child(after.to_string());
    if text.is_empty() && !active {
        b = b.child(div().text_color(theme::TEXT_MUTED).child(hint));
    }
    b
}

fn on(b: gpui::Stateful<gpui::Div>, yes: bool) -> gpui::Stateful<gpui::Div> {
    if yes { b.bg(theme::ACCENT) } else { b }
}

impl WriterApp {
    /// 選んでいる本文のブロック範囲。
    pub(crate) fn sel_blocks(&self) -> Option<(usize, usize)> {
        let (a, b) = self.open.as_ref()?.input.selection();
        Some((a.block, b.block))
    }

    /// 選んだ所の最初の表の本文の番号。
    pub(crate) fn table_target(&self) -> Option<usize> {
        let (a, b) = self.sel_blocks()?;
        table_ui::table_block(self.open.as_ref()?.input.editor().document(), a, b)
    }

    /// 選んだ所の最初の画像（段落の番号・ランの番号）。
    pub(crate) fn image_target(&self) -> Option<(usize, usize)> {
        let (a, b) = self.sel_blocks()?;
        let doc = self.open.as_ref()?.input.editor().document();
        (a..=b.min(doc.body.len().saturating_sub(1))).find_map(|blk| {
            let runs = image_ui::images_in(doc, blk);
            let run = self
                .image_run
                .filter(|r| runs.contains(r))
                .or(runs.first().copied())?;
            Some((blk, run))
        })
    }

    // ---- 表 ----

    pub(crate) fn insert_table(&mut self, cx: &mut Context<Self>) {
        self.act(cx, |t| {
            t.edit_selection(|e, _, to| {
                table_ui::insert_at(e, to + 1, table_ui::DEFAULT_ROWS, table_ui::DEFAULT_COLS)
                    .map(|_| ())
            });
        });
        self.table_sel = TableSel::default();
    }

    pub(crate) fn run_table(&mut self, i: usize, cx: &mut Context<Self>) {
        let (Some(block), Some((_, cmd))) = (self.table_target(), table_ui::ITEMS.get(i).copied())
        else {
            return;
        };
        let sel = self.table_sel;
        let mut next = None;
        self.act(cx, |t| {
            t.edit_selection(|e, _, _| {
                next = Some(table_ui::apply(e, block, sel, cmd)?);
                Ok(())
            });
        });
        if let Some(n) = next {
            self.table_sel = n;
        }
    }

    fn move_cell(&mut self, d: Dir, cx: &mut Context<Self>) {
        if let (Some(b), Some(o)) = (self.table_target(), self.open.as_ref()) {
            self.table_sel = table_ui::step(o.input.editor().document(), b, self.table_sel, d);
            cx.notify();
        }
    }

    // ---- 画像 ----

    pub(crate) fn insert_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |v, cx| v.insert_image_from(path, cx));
            }
        })
        .detach();
    }

    fn insert_image_from(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        // 大きなファイルは読む前に断る。
        let big =
            std::fs::metadata(&path).is_ok_and(|m| m.len() > image_ui::IMAGE_MAX_BYTES as u64);
        let loaded = if big {
            Err("画像が大きすぎます".to_string())
        } else {
            std::fs::read(&path)
                .map_err(|_| "画像を読めませんでした".to_string())
                .and_then(|b| image_ui::prepare(&path, &b).map(|(ext, cx, cy)| (ext, b, cx, cy)))
        };
        let Some(o) = self.open.as_mut() else { return };
        match loaded {
            Ok((ext, bytes, w, h)) => {
                let at = o.input.head();
                self.act(cx, |t| {
                    t.edit_selection(|e, _, _| e.insert_image(at, ext, bytes, w, h));
                });
            }
            Err(m) => {
                o.message = Some(m);
                cx.notify();
            }
        }
    }

    pub(crate) fn run_image(&mut self, i: usize, cx: &mut Context<Self>) {
        let (Some((block, run)), Some((_, cmd))) =
            (self.image_target(), image_ui::ITEMS.get(i).copied())
        else {
            return;
        };
        self.act(cx, |t| {
            t.edit_selection(|e, _, _| image_ui::apply(e, block, run, cmd));
        });
    }

    // ---- ページ設定・ヘッダーフッター・セルの文字 ----

    pub(crate) fn run_page(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((_, cmd)) = sections_ui::ITEMS.get(i).copied() else {
            return;
        };
        let s = self.section;
        self.act(cx, |t| {
            t.edit_selection(|e, _, _| sections_ui::apply(e, s, cmd));
        });
    }

    pub(crate) fn run_field(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((_, target, field)) = sections_ui::FIELD_ITEMS.get(i).copied() else {
            return;
        };
        let s = self.section;
        self.act(cx, |t| {
            let at = t.head();
            let ok = t.edit_selection(|e, _, _| sections_ui::insert_field(e, s, at, target, field));
            // 本文ではキャレットを入れた番号の後ろへ。
            if ok && target == sections_ui::FieldTarget::Body {
                t.click(
                    Pos {
                        offset: at.offset + 1,
                        ..at
                    },
                    false,
                );
            }
        });
    }

    pub(crate) fn redefine_style(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((_, what)) = styles_ui::DEF_ITEMS.get(i).copied() else {
            return;
        };
        self.act(cx, |t| {
            let at = t.head().block;
            t.edit_selection(|e, _, _| styles_ui::redefine(e, at, what));
        });
    }

    pub(crate) fn open_prompt(&mut self, kind: PromptKind, cx: &mut Context<Self>) {
        if self.reader.on {
            return;
        }
        if let Some(o) = self.open.as_ref() {
            self.palette = None;
            self.find = None;
            self.prompt = Some(Prompt::open(o.input.editor().document(), kind));
            cx.notify();
        }
    }

    pub(crate) fn open_cell_prompt(&mut self, cx: &mut Context<Self>) {
        if let Some(b) = self.table_target() {
            let TableSel { row, col } = self.table_sel;
            self.open_prompt(PromptKind::CellText(b, row, col), cx);
        }
    }

    /// 入力欄つきの編集のキー。受け取ったら true。
    pub(crate) fn prompt_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.prompt.as_mut() else {
            return false;
        };
        if p.input.is_composing() {
            return false;
        }
        match key {
            "escape" => self.prompt = None,
            "enter" => {
                if let Some(p) = self.prompt.take() {
                    if p.kind == PromptKind::Author {
                        self.set_author(p.input.committed().to_string(), cx);
                    } else {
                        let author = self.author_name();
                        self.act(cx, |t| {
                            t.edit_selection(|e, _, _| p.commit(e, &author));
                        });
                    }
                }
            }
            "backspace" => p.input.backspace(),
            "delete" => p.input.delete(),
            "left" => p.input.move_left(),
            "right" => p.input.move_right(),
            "home" => p.input.home(),
            "end" => p.input.end(),
            _ => return false,
        }
        cx.notify();
        true
    }

    // ---- 検索と置換 ----

    pub(crate) fn open_find(&mut self, replace: bool, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_ref() else { return };
        self.palette = None;
        self.prompt = None;
        let mut bar = self.find.take().unwrap_or_else(|| FindBar::new(replace));
        bar.show_replace = replace || bar.show_replace;
        bar.on_replace = false;
        bar.active = true;
        bar.refresh(o.input.editor(), o.input.head());
        self.find = Some(bar);
        cx.notify();
    }

    fn goto_match(&mut self, m: Match, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_mut() else { return };
        o.input.select(m.from, m.to);
        // キャレットの位置が分かればそこまで、分からなければ（表の中など）ページの頭へ。
        if o.head_caret().is_some() {
            self.follow = true;
        } else {
            let page = outline::page_block(o.input.editor().document(), m.from.block);
            self.jump_to_heading(page, cx);
        }
    }

    /// 検索の欄の文字が変わった: 引き直して最初の該当を選ぶ。
    pub(crate) fn find_changed(&mut self, cx: &mut Context<Self>) {
        let (Some(o), Some(bar)) = (self.open.as_ref(), self.find.as_mut()) else {
            return;
        };
        let near = Pos {
            block: o.input.selection().0.block,
            offset: o.input.selection().0.offset,
        };
        bar.refresh(o.input.editor(), near);
        if let Some(m) = bar.current() {
            self.goto_match(m, cx);
        }
        cx.notify();
    }

    fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(m) = self.find.as_mut().and_then(|b| b.step(forward)) {
            self.goto_match(m, cx);
        }
        cx.notify();
    }

    fn find_replace(&mut self, all: bool, cx: &mut Context<Self>) {
        let Some(mut bar) = self.find.take() else {
            return;
        };
        self.act(cx, |t| {
            t.edit_selection(|e, _, _| {
                if all {
                    bar.replace_all(e)
                } else {
                    bar.replace_current(e)
                }
                .map(|_| ())
            });
        });
        let cur = bar.current();
        self.find = Some(bar);
        if let Some(m) = cur {
            self.goto_match(m, cx);
        }
        cx.notify();
    }

    /// 検索の欄のキー。受け取ったら true。
    pub(crate) fn find_key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) -> bool {
        let Some(bar) = self.find.as_mut() else {
            return false;
        };
        if bar.input().is_composing() || (!bar.active && key != "escape") {
            return false;
        }
        match key {
            "escape" => self.find = None,
            "enter" => self.find_step(!shift, cx),
            "tab" => bar.switch_field(),
            "backspace" | "delete" | "left" | "right" | "home" | "end" => {
                let on_find = !(bar.on_replace && bar.show_replace);
                let i = bar.input_mut();
                match key {
                    "backspace" => i.backspace(),
                    "delete" => i.delete(),
                    "left" => i.move_left(),
                    "right" => i.move_right(),
                    "home" => i.home(),
                    _ => i.end(),
                }
                if on_find && matches!(key, "backspace" | "delete") {
                    self.find_changed(cx);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// 検索・置換の帯。
    pub(crate) fn find_bar_view(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let bar = self.find.as_ref()?;
        let focus_field = |replace: bool| {
            cx.listener(move |v: &mut Self, _: &gpui::ClickEvent, _, cx| {
                if let Some(b) = v.find.as_mut() {
                    b.active = true;
                    b.on_replace = replace;
                    cx.notify();
                }
            })
        };
        let mut row = panel::row()
            .flex_none()
            .px_2()
            .py_1()
            .bg(theme::PANEL)
            .child(
                line_box(
                    "fb-find",
                    &bar.find,
                    bar.active && !bar.on_replace,
                    200.,
                    "検索",
                )
                .on_click(focus_field(false)),
            );
        if bar.show_replace {
            row = row.child(
                line_box(
                    "fb-repl",
                    &bar.replace,
                    bar.active && bar.on_replace,
                    200.,
                    "置換後",
                )
                .on_click(focus_field(true)),
            );
        }
        row = row
            .child(
                panel::button("fb-prev", "前へ")
                    .on_click(cx.listener(|v, _, _, cx| v.find_step(false, cx))),
            )
            .child(
                panel::button("fb-next", "次へ")
                    .on_click(cx.listener(|v, _, _, cx| v.find_step(true, cx))),
            )
            .child(on(
                panel::button("fb-case", "Aa").on_click(cx.listener(|v, _, _, cx| {
                    if let Some(b) = v.find.as_mut() {
                        b.toggle_case();
                    }
                    v.find_changed(cx);
                })),
                bar.opts.case_sensitive,
            ))
            .child(on(
                panel::button("fb-word", "単語").on_click(cx.listener(|v, _, _, cx| {
                    if let Some(b) = v.find.as_mut() {
                        b.toggle_word();
                    }
                    v.find_changed(cx);
                })),
                bar.opts.whole_word,
            ))
            .child(on(
                panel::button("fb-bold", "太字のみ").on_click(cx.listener(|v, _, _, cx| {
                    if let Some(b) = v.find.as_mut() {
                        b.toggle_bold();
                    }
                    v.find_changed(cx);
                })),
                bar.opts.bold.is_some(),
            ))
            .child(on(
                panel::button("fb-italic", "斜体のみ").on_click(cx.listener(|v, _, _, cx| {
                    if let Some(b) = v.find.as_mut() {
                        b.toggle_italic();
                    }
                    v.find_changed(cx);
                })),
                bar.opts.italic.is_some(),
            ));
        if bar.show_replace && !self.reader.on {
            row = row
                .child(
                    panel::button("fb-one", "置換")
                        .on_click(cx.listener(|v, _, _, cx| v.find_replace(false, cx))),
                )
                .child(
                    panel::button("fb-all", "すべて置換")
                        .on_click(cx.listener(|v, _, _, cx| v.find_replace(true, cx))),
                );
        }
        Some(
            row.child(
                div()
                    .text_sm()
                    .text_color(theme::TEXT_MUTED)
                    .child(bar.status()),
            )
            .child(
                panel::button("fb-close", "閉じる").on_click(cx.listener(|v, _, _, cx| {
                    v.find = None;
                    cx.notify();
                })),
            ),
        )
    }

    /// ヘッダー・フッター・セルの文字の入力の帯。
    pub(crate) fn prompt_view(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let p = self.prompt.as_ref()?;
        Some(
            panel::row()
                .flex_none()
                .px_2()
                .py_1()
                .bg(theme::PANEL)
                .child(div().text_sm().child(p.label()))
                .child(line_box("pr-in", &p.input, true, 320., ""))
                .child(
                    panel::button("pr-ok", "決定").on_click(cx.listener(|v, _, _, cx| {
                        v.prompt_key("enter", cx);
                    })),
                )
                .child(panel::button("pr-cancel", "やめる").on_click(cx.listener(
                    |v, _, _, cx| {
                        v.prompt = None;
                        cx.notify();
                    },
                ))),
        )
    }

    // ---- 右パネルの欄 ----

    pub(crate) fn table_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut col = div().flex().flex_col().gap_1().child(panel::heading("表"));
        let (Some(b), Some(o)) = (self.table_target(), self.open.as_ref()) else {
            return col;
        };
        let doc = o.input.editor().document();
        let sel = table_ui::clamp(doc, b, self.table_sel);
        let (rows, cols) = table_ui::dims(doc, b).unwrap_or((0, 0));
        let arrow = |id: &'static str, label: &'static str, d: Dir, cx: &mut Context<Self>| {
            panel::button(id, label).on_click(cx.listener(move |v, _, _, cx| v.move_cell(d, cx)))
        };
        col = col
            .child(panel::hint(format!(
                "選んだセル: {} 行 {} 列（全 {rows} 行 {cols} 列）",
                sel.row + 1,
                sel.col + 1
            )))
            .child(
                panel::row()
                    .child(arrow("tc-up", "↑", Dir::Up, cx))
                    .child(arrow("tc-down", "↓", Dir::Down, cx))
                    .child(arrow("tc-left", "←", Dir::Left, cx))
                    .child(arrow("tc-right", "→", Dir::Right, cx)),
            )
            .child(panel::hint(format!(
                "文字: {}",
                table_ui::cell_text(doc, b, sel)
            )))
            .child(
                panel::button("tc-edit", "セルの文字を編集")
                    .on_click(cx.listener(|v, _, _, cx| v.open_cell_prompt(cx))),
            );
        for (i, (name, _)) in table_ui::ITEMS.iter().enumerate() {
            col = col.child(
                panel::button(("tbl", i), name)
                    .on_click(cx.listener(move |v, _, _, cx| v.run_table(i, cx))),
            );
        }
        col
    }

    pub(crate) fn image_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut col = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading("画像"));
        let (Some((b, r)), Some(o)) = (self.image_target(), self.open.as_ref()) else {
            return col;
        };
        let doc = o.input.editor().document();
        let runs = image_ui::images_in(doc, b);
        if let Some((cx_, cy, wrap)) = image_ui::info(doc, b, r) {
            let cm = |e: u64| e as f64 / 360_000.0;
            col = col.child(panel::hint(format!(
                "{:.1} × {:.1} cm ・ {}",
                cm(cx_),
                cm(cy),
                image_ui::WRAPS
                    .iter()
                    .find(|w| w.1 == wrap)
                    .map_or("", |w| w.0)
            )));
        }
        if runs.len() > 1 {
            let (p, n) = (
                image_ui::cycle(&runs, Some(r), false),
                image_ui::cycle(&runs, Some(r), true),
            );
            col = col.child(
                panel::row()
                    .child(panel::button("im-prev", "前の画像").on_click(cx.listener(
                        move |v, _, _, cx| {
                            v.image_run = p;
                            cx.notify();
                        },
                    )))
                    .child(panel::button("im-next", "次の画像").on_click(cx.listener(
                        move |v, _, _, cx| {
                            v.image_run = n;
                            cx.notify();
                        },
                    ))),
            );
        }
        for (i, (name, _)) in image_ui::ITEMS.iter().enumerate() {
            col = col.child(
                panel::button(("img", i), name)
                    .on_click(cx.listener(move |v, _, _, cx| v.run_image(i, cx))),
            );
        }
        col
    }

    pub(crate) fn page_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut col = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading("ページ設定"));
        let Some(o) = self.open.as_ref() else {
            return col;
        };
        let doc = o.input.editor().document();
        let sec = sections_ui::clamp_section(doc, self.section);
        let n = doc.sections.len();
        col = col.child(
            panel::row()
                .child(
                    panel::button("pg-prev", "‹").on_click(cx.listener(|v, _, _, cx| {
                        v.section = v.section.saturating_sub(1);
                        cx.notify();
                    })),
                )
                .child(
                    div()
                        .text_sm()
                        .child(format!("セクション {} / {n}", sec + 1)),
                )
                .child(
                    panel::button("pg-next", "›").on_click(cx.listener(move |v, _, _, cx| {
                        v.section = (v.section + 1).min(n.saturating_sub(1));
                        cx.notify();
                    })),
                ),
        );
        if let Some(info) = sections_ui::info(doc, sec) {
            for (i, (name, cmd)) in sections_ui::ITEMS.iter().enumerate() {
                let b = button::button(("page", i))
                    .hover(|s| s.bg(theme::HOVER))
                    .px_2()
                    .text_xs()
                    .child(*name)
                    .on_click(cx.listener(move |v, _, _, cx| v.run_page(i, cx)));
                col = col.child(if sections_ui::is_on(&info, *cmd) {
                    b.bg(theme::ACCENT)
                } else {
                    b
                });
            }
        }
        col.child(
            panel::button("pg-head", "ヘッダーを編集").on_click(cx.listener(move |v, _, _, cx| {
                let s = v.section;
                v.open_prompt(PromptKind::Header(s), cx);
            })),
        )
        .child(
            panel::button("pg-foot", "フッターを編集").on_click(cx.listener(move |v, _, _, cx| {
                let s = v.section;
                v.open_prompt(PromptKind::Footer(s), cx);
            })),
        )
    }

    /// 見出し一覧の行をドロップした: 節を動かす（動かせない落とし先は何もしない）。
    pub(crate) fn drop_heading(&mut self, from: usize, onto: usize, cx: &mut Context<Self>) {
        let Some(heads) = self.open.as_ref().map(|o| o.headings.clone()) else {
            return;
        };
        let movable = self.open.as_ref().is_some_and(|o| {
            crate::outline_drag::drop_target(o.input.editor(), &heads, from, onto).is_some()
        });
        if !movable {
            return;
        }
        self.act(cx, |t| {
            t.edit_selection(|e, _, _| {
                crate::outline_drag::drop_on(e, &heads, from, onto).map(|_| ())
            });
        });
    }
}
