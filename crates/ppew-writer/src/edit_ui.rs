//! 表・画像・ページ設定・検索と置換の操作の配線（WR-M3-5b・6b・7b・8b）。帯の見た目は `screen/bars.rs`。
//! 決まりは `table_ui`・`image_ui`・`sections_ui`・`find_replace` に書いてテスト済み。
// mutants: untested — 配線（決まりは各モジュールでテスト済み）

use std::path::PathBuf;

use gpui::{Context, PathPromptOptions, Pixels, Point, Window};
use ppew_wml::edit::{Editor, Pos, linked_runs};
use ppew_wml::header_text::HF_BREAK;
use ppew_wml::image_edit::is_image;
use ppew_wml::model::Block;

use crate::command_palette::{Command, OpenPalette};
use crate::find_replace::{FindBar, Match};
use crate::image_ui;
use crate::run_style_ui::{self, Choice};
use crate::sections_ui::{self, Prompt, PromptKind};
use crate::table_ui::{self, Dir, TableSel};
use crate::text_input::TextInput;
use crate::toolbar_state::{Val, points};
use crate::{WriterApp, outline, styles_ui, value_ui};

impl WriterApp {
    /// 選んだ所の最初の表の本文の番号と、操作の相手のセル（本文から選んでいるときは先頭のセル）。
    pub(crate) fn table_target(&self) -> Option<(usize, TableSel)> {
        let input = &self.open.as_ref()?.input;
        if let Some(at) = input.cell() {
            let (row, col) = (at.row, at.cell);
            return Some((at.block, TableSel { row, col }));
        }
        let (a, b) = input.selection();
        let block = table_ui::table_block(input.editor().document(), a.block, b.block)?;
        Some((block, TableSel::default()))
    }

    /// 選んだ所の最初の画像（段落の番号・ランの番号）。
    pub(crate) fn image_target(&self) -> Option<(usize, usize)> {
        let input = &self.open.as_ref()?.input;
        if input.cell().is_some() {
            return None;
        }
        let (a, b) = input.selection();
        let (a, b) = (a.block, b.block);
        let doc = input.editor().document();
        (a..=b.min(doc.body.len().saturating_sub(1))).find_map(|blk| {
            let runs = image_ui::images_in(doc, blk);
            let run = self
                .image_run
                .filter(|r| runs.contains(r))
                .or(runs.first().copied())?;
            Some((blk, run))
        })
    }

    /// 消せる画像（段落の番号・ランの番号）。選んだ最初の段落から、キャレットに一番近い物。
    pub(crate) fn picture_target(&self) -> Option<(usize, usize)> {
        if let Some(picked) = self.open.as_ref()?.input.picked_picture() {
            return Some(picked);
        }
        let (blocks, from, to) = self.caret_blocks()?;
        (from.block..=to.block).find_map(|b| {
            let Some(Block::Paragraph(p)) = blocks.get(b) else {
                return None;
            };
            let caret = if b == from.block { from.offset } else { 0 };
            let mut at = 0;
            let images = p.runs.iter().enumerate().filter_map(|(i, r)| {
                let start = at;
                at += r.text.chars().count();
                is_image(r).then_some((start.abs_diff(caret), i))
            });
            images.min().map(|(_, i)| (b, i))
        })
    }

    /// いまの行き先（本文かセル）のブロックと選択。
    fn caret_blocks(&self) -> Option<(&[Block], Pos, Pos)> {
        let input = &self.open.as_ref()?.input;
        let doc = input.editor().document();
        let blocks = match input.cell() {
            Some(at) => at.blocks(doc)?,
            None => &doc.body,
        };
        let (from, to) = input.selection();
        Some((blocks, from, to))
    }

    pub(crate) fn has_link(&self) -> bool {
        self.caret_blocks().is_some_and(|(blocks, from, to)| {
            (from.block..=to.block).any(|b| {
                let Some(Block::Paragraph(p)) = blocks.get(b) else {
                    return false;
                };
                let s = if b == from.block { from.offset } else { 0 };
                let e = if b == to.block { to.offset } else { usize::MAX };
                !linked_runs(&p.runs, s, e).is_empty()
            })
        })
    }

    pub(crate) fn delete_picture(&mut self, cx: &mut Context<Self>) {
        let Some((block, run)) = self.picture_target() else {
            return;
        };
        self.act(cx, |t| {
            t.edit_selection(|e, _, _| e.delete_image(block, run));
        });
    }

    pub(crate) fn unlink(&mut self, cx: &mut Context<Self>) {
        self.act(cx, |t| {
            let (from, to) = t.selection();
            t.edit_selection(|e, _, _| e.unlink(from, to));
        });
    }

    // ---- 表 ----

    pub(crate) fn insert_table(&mut self, cx: &mut Context<Self>) {
        self.act(cx, |t| {
            let mut at = None;
            t.edit_body(|e, _, to| {
                let (rows, cols) = (table_ui::DEFAULT_ROWS, table_ui::DEFAULT_COLS);
                at = Some(table_ui::insert_at(e, to.block + 1, rows, cols)?);
                Ok(())
            });
            // そのまま打てるように、最初のセルへ。
            if let Some(block) = at {
                t.enter_cell(block, TableSel::default(), false);
            }
        });
    }

    pub(crate) fn run_table(&mut self, i: usize, cx: &mut Context<Self>) {
        let (Some((block, sel)), Some((_, cmd))) =
            (self.table_target(), table_ui::ITEMS.get(i).copied())
        else {
            return;
        };
        self.act(cx, |t| table_ui::run(t, block, sel, cmd));
    }

    pub(crate) fn move_cell(&mut self, d: Dir, cx: &mut Context<Self>) {
        if let Some((b, sel)) = self.table_target() {
            self.act(cx, |t| {
                let to = table_ui::step(t.editor().document(), b, sel, d);
                t.enter_cell(b, to, true);
            });
        }
    }

    /// セルの中だけのキー（Tab で次のセル、Esc で表の外へ）。受け取ったら true。
    pub(crate) fn cell_key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) -> bool {
        let inside = self
            .open
            .as_ref()
            .is_some_and(|o| o.input.cell().is_some() && !o.input.is_composing());
        if self.reader.on || !inside {
            return false;
        }
        match key {
            "tab" => self.act(cx, |t| t.tab_cell(shift)),
            "escape" => self.act(cx, TextInput::leave_cell),
            _ => return false,
        }
        true
    }

    // ---- 画像 ----

    pub(crate) fn insert_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let got = rx.await;
            let _ = this.update(cx, |v, cx| {
                if let Some(paths) = crate::picked(got, &mut v.error) {
                    v.insert_images(&paths, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 窓に落とされたファイル。写真は落とした所に入れ、ほかは開く。
    pub(crate) fn drop_files(
        &mut self,
        paths: &[PathBuf],
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let (images, files): (Vec<PathBuf>, Vec<PathBuf>) = paths
            .iter()
            .cloned()
            .partition(|p| image_ui::ext_of(p).is_some());
        for p in files {
            self.open_path(p, cx);
        }
        if images.is_empty() {
            return;
        }
        if self.open.is_none() {
            self.error = Some("写真は文書を開いてから落としてください".into());
        } else if !self.reader.on && self.versions.is_none() {
            let hit = self.point_in_pages(at, true);
            if let (Some((page, x, y)), Some(o)) = (hit, self.open.as_mut()) {
                o.click_at(page, x, y, false);
            }
            self.insert_images(&images, cx);
        }
        cx.notify();
    }

    /// キャレットの所に、並んだ順で写真を入れる。
    fn insert_images(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let mut failed = None;
        let loaded: Vec<_> = paths
            .iter()
            .filter_map(|p| read_image(p).map_err(|m| failed = Some(m)).ok())
            .collect();
        if !loaded.is_empty() {
            self.act(cx, |t| {
                let at = t.head();
                t.edit_body(|e, _, _| e.insert_images(at, loaded));
            });
        }
        if let (Some(m), Some(o)) = (failed, self.open.as_mut()) {
            o.message = Some(m);
            cx.notify();
        }
    }

    pub(crate) fn run_image(&mut self, i: usize, cx: &mut Context<Self>) {
        let (Some((block, run)), Some((_, cmd))) =
            (self.image_target(), image_ui::ITEMS.get(i).copied())
        else {
            return;
        };
        let mut moved = None;
        self.act(cx, |t| {
            let picked = t.picked_picture().is_some();
            t.edit_document(|e| image_ui::apply(e, block, run, cmd).map(|m| moved = m));
            // 移した画像を選んだままにする。
            if let Some((to, _)) = moved {
                t.select(to, to);
            }
            if picked {
                t.pick_picture(moved.map_or(run, |m| m.1));
            }
        });
        if let Some((_, run)) = moved {
            self.image_run = Some(run);
        }
    }

    // ---- ページ設定・ヘッダーフッター ----

    pub(crate) fn run_page(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((_, cmd)) = sections_ui::ITEMS.get(i).copied() else {
            return;
        };
        let s = self.section;
        self.act(cx, |t| {
            t.edit_document(|e| sections_ui::apply(e, s, cmd));
        });
    }

    pub(crate) fn run_field(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((_, target, field)) = sections_ui::FIELD_ITEMS.get(i).copied() else {
            return;
        };
        let s = self.section;
        self.act(cx, |t| {
            let at = t.head();
            let body = target == sections_ui::FieldTarget::Body;
            let put = |e: &mut Editor| sections_ui::insert_field(e, s, at, target, field);
            let ok = if body {
                t.edit_body(|e, _, _| put(e))
            } else {
                t.edit_document(put)
            };
            // 本文ではキャレットを入れた番号の後ろへ。
            if ok && body {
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
        if what == styles_ui::StyleDef::New {
            return self.open_prompt(PromptKind::NewStyle, cx);
        }
        self.act(cx, |t| {
            let at = t.head().block;
            t.edit_selection(|e, _, _| styles_ui::redefine(e, at, what));
        });
    }

    pub(crate) fn open_prompt(&mut self, kind: PromptKind, cx: &mut Context<Self>) {
        if self.reader.on {
            return;
        }
        if let Some(o) = self.open.as_mut() {
            self.palette = None;
            self.find = None;
            self.prompt = Some(Prompt::open(o.input.editor().document(), kind));
            cx.notify();
        }
    }

    /// ⌘K を開いたときの中身（いまの文書のスタイルも並ぶ）。
    pub(crate) fn new_palette(&self) -> OpenPalette {
        let doc = self.open.as_ref().map(|o| o.input.editor().document());
        OpenPalette::new(&doc.map(styles_ui::choices).unwrap_or_default())
    }

    /// 書体・文字の色・スタイル（道具バーのプルダウンと ⌘K）。
    pub(crate) fn run_look(&mut self, c: Command, cx: &mut Context<Self>) {
        let pick = |i: usize, all: &[&str]| {
            let at = i.checked_sub(1);
            at.and_then(|i| all.get(i)).map(|s| s.to_string())
        };
        let choice = match c {
            Command::Font(i) => Choice::Font(pick(i, &run_style_ui::FONTS)),
            Command::Color(i) => Choice::Color(pick(i, &run_style_ui::COLORS.map(|c| c.1))),
            Command::Style(i) => {
                let doc = self.open.as_ref().map(|o| o.input.editor().document());
                let choices = doc.map(styles_ui::choices).unwrap_or_default();
                let Some((id, _)) = choices.get(i).cloned() else {
                    return;
                };
                return self.act(cx, |t| {
                    t.edit_selection(|e, a, b| e.apply_style(a, b, Some(&id)));
                });
            }
            _ => return,
        };
        self.act(cx, |t| t.set_run_style(&choice));
    }

    /// `command_palette::VALUE_ITEMS` の番号の欄。
    pub(crate) fn value_field(&self, i: usize) -> Option<value_ui::Field> {
        use value_ui::Field as F;
        let s = self.section;
        Some(match i {
            0 => F::Line,
            1 => F::Before,
            2 => F::After,
            3 => F::FirstLine,
            4 => F::Paper(s),
            5 => F::MarginsTopBottom(s),
            6 => F::MarginsLeftRight(s),
            _ => {
                let (b, r) = self.image_target()?;
                if i == 7 {
                    F::ImageWidth(b, r, self.keep_ratio)
                } else {
                    F::ImageHeight(b, r, self.keep_ratio)
                }
            }
        })
    }

    /// 数値の欄を開く（`value_ui`）。
    pub(crate) fn open_value(&mut self, field: value_ui::Field, cx: &mut Context<Self>) {
        self.open_prompt(PromptKind::Value(field), cx);
        let state = self.sel_state();
        let (para, size) = (state.para, state.size);
        if let (Some(o), Some(p)) = (self.open.as_ref(), self.prompt.as_mut()) {
            let text = match (field, size) {
                (value_ui::Field::FontSize, Val::One(h)) => points(h),
                _ => value_ui::prefill(o.input.editor().document(), &para, field),
            };
            *p = Prompt::with(p.kind, text);
            // 打てばそのまま置き換わるように。
            p.input.select_all();
        }
    }

    /// 数値の欄の決定。読めない数なら、理由を出して欄を開いたままにする。
    fn commit_value(&mut self, field: value_ui::Field, p: Prompt, cx: &mut Context<Self>) {
        let text = p.input.committed().to_string();
        if text == p.initial {
            return;
        }
        let mut refused = None;
        self.act(cx, |t| {
            let picked = t.picked_picture();
            refused = value_ui::apply(t, field, &text)
                .err()
                .or_else(|| t.notice.clone());
            if let Some((_, run)) = picked {
                t.pick_picture(run);
            }
        });
        if let Some(why) = refused {
            self.refuse_prompt(p, why);
        }
    }

    /// 断られた: 理由を帯の中と下の欄に出して、帯を開いたままにする。
    fn refuse_prompt(&mut self, mut p: Prompt, why: String) {
        if let Some(o) = self.open.as_mut() {
            o.input.notice = Some(why.clone());
        }
        p.why = Some(why);
        self.prompt = Some(p);
    }

    /// 入力欄をやめる。断られた理由は下の欄に残さない。
    pub(crate) fn cancel_prompt(&mut self) {
        if self.prompt.take().is_some_and(|p| p.why.is_some())
            && let Some(o) = self.open.as_mut()
        {
            o.input.clear_notice();
        }
    }

    /// 入力欄つきの編集のキー。受け取ったら true。
    pub(crate) fn prompt_key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.prompt.as_mut() else {
            return false;
        };
        if p.input.is_composing() {
            return false;
        }
        match key {
            "escape" => self.cancel_prompt(),
            "enter" => {
                if let Some(p) = self.prompt.take() {
                    if p.kind == PromptKind::Author {
                        self.set_author(p.input.committed().to_string(), cx);
                    } else if let PromptKind::Value(field) = p.kind {
                        self.commit_value(field, p, cx);
                    } else if matches!(p.kind, PromptKind::Header(_) | PromptKind::Footer(_))
                        && p.input.committed().matches(HF_BREAK).count()
                            != p.initial.matches(HF_BREAK).count()
                    {
                        self.refuse_prompt(p, format!("{HF_BREAK} は消したり足したりできません"));
                    } else {
                        let author = self.author_name();
                        let mut refused = None;
                        self.act(cx, |t| {
                            p.commit_into(t, &author);
                            refused = t.notice.clone();
                        });
                        if let Some(why) = refused.filter(|_| p.kind == PromptKind::NewStyle) {
                            self.refuse_prompt(p, why);
                        }
                    }
                }
            }
            "backspace" => p.input.backspace(),
            "delete" => p.input.delete(),
            k @ ("left" | "right" | "home" | "end") => p.input.move_key(k, shift),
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
        // 開き直しても、打てば検索語が置き換わる。
        bar.find.select_all();
        bar.refresh(o.input.editor(), (o.input.cell(), o.input.selection().0));
        self.find = Some(bar);
        cx.notify();
    }

    pub(crate) fn goto_match(&mut self, m: Match, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_mut() else { return };
        o.input.click_in(m.cell, m.from);
        o.input.select(m.from, m.to);
        // キャレットの位置が分かればそこまで、分からなければ（縦書きの表の中など）ページの頭へ。
        if o.head_caret().is_some() {
            self.follow = true;
        } else {
            let block = o.input.body_block();
            let page = outline::page_block(o.input.editor().document(), block);
            self.jump_to_heading(page, cx);
        }
    }

    /// 検索の条件を1つ切り替えて、引き直す（番号は `FindBar::toggles` の順）。
    pub(crate) fn toggle_find_opt(&mut self, i: usize, cx: &mut Context<Self>) {
        if let (Some(o), Some(b)) = (self.open.as_ref(), self.find.as_mut()) {
            b.toggle(i, o.input.editor().document());
        }
        self.find_changed(cx);
    }

    /// 検索の欄の文字が変わった: 引き直して最初の該当を選ぶ。
    pub(crate) fn find_changed(&mut self, cx: &mut Context<Self>) {
        let (Some(o), Some(bar)) = (self.open.as_ref(), self.find.as_mut()) else {
            return;
        };
        bar.refresh(o.input.editor(), (o.input.cell(), o.input.selection().0));
        if let Some(m) = bar.current() {
            self.goto_match(m, cx);
        }
        cx.notify();
    }

    pub(crate) fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(m) = self.find.as_mut().and_then(|b| b.step(forward)) {
            self.goto_match(m, cx);
        }
        cx.notify();
    }

    pub(crate) fn find_replace(&mut self, all: bool, cx: &mut Context<Self>) {
        let Some(mut bar) = self.find.take() else {
            return;
        };
        self.act(cx, |t| {
            t.edit_document(|e| {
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
        // 置換の欄の Enter は置換して次へ（⇧Enter は前の該当へ戻るだけ）。
        let replacing = bar.on_replace && bar.show_replace && !self.reader.on;
        match key {
            "escape" => self.find = None,
            "enter" if replacing && !shift => self.find_replace(false, cx),
            "enter" => self.find_step(!shift, cx),
            "tab" => bar.switch_field(),
            "backspace" | "delete" | "left" | "right" | "home" | "end" => {
                let on_find = !(bar.on_replace && bar.show_replace);
                let i = bar.input_mut();
                match key {
                    "backspace" => i.backspace(),
                    "delete" => i.delete(),
                    k => i.move_key(k, shift),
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
            // 節を動かすと表の番号が変わる。
            t.leave_cell();
            t.edit_document(|e| crate::outline_drag::drop_on(e, &heads, from, onto).map(|_| ()));
        });
    }
}

/// 挿入できる形で写真を読む。(拡張子, 中身, 幅, 高さ)。だめなら人に見せる理由。
fn read_image(path: &std::path::Path) -> Result<(String, Vec<u8>, u64, u64), String> {
    // 大きなファイルは読む前に断る。
    if std::fs::metadata(path).is_ok_and(|m| m.len() > image_ui::IMAGE_MAX_BYTES as u64) {
        return Err("画像が大きすぎます".to_string());
    }
    let mut bytes = std::fs::read(path).map_err(|_| "画像を読めませんでした".to_string())?;
    // 向きを EXIF で持つ写真は立ててから入れる（そのままだと横につぶれる）。
    if ppew_core::image::image_ext(&bytes) == Some("jpeg") {
        bytes = ppew_core::image::check_image(bytes)?.data.to_vec();
    }
    let (ext, cx, cy) = image_ui::prepare(path, &bytes)?;
    Ok((ext.to_string(), bytes, cx, cy))
}

#[cfg(test)]
mod read_image_tests {
    use super::*;

    #[test]
    fn a_jpeg_is_checked_before_it_is_read_and_a_broken_one_is_refused() {
        let dir = std::env::temp_dir().join(format!("ppew-writer-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let p = dir.join("a.jpg");
        std::fs::write(&p, [0xFF, 0xD8, 0xFF, 0x00]).expect("write");
        assert!(read_image(&p).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
