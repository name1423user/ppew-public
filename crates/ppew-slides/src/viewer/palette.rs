//! コマンド検索（⌘K / Ctrl+K、PLAN M3-T05、AC-017）の画面と、コマンドの実行。
//!
//! 一覧・使えるかどうかは `ppew_slides::command_palette`、検索と一覧の描画は `ppew_ui::command_palette`。実行は道具バー・右パネルのボタンと同じ関数を呼ぶ。

use gpui::{ClipboardItem, Context, Deferred, Window, div, prelude::*};
use ppew_core::edit::Format;
use ppew_core::model::Color;
use ppew_core::search;
use ppew_slides::command_palette::{self as cp, Command, Ctx, Palette, TextCmd};
use ppew_slides::inspector::{self as ins, COLORS, FONTS};
use ppew_slides::ui::layout::{self as ly, SideTab};
use ppew_ui::icon;
use ppew_ui::quick::{self, Quick};

use super::line::{Line, LineTarget};
use super::text::{TextAction, text_targets};
use super::{Doc, Phase, Viewer};

fn has_text(doc: &Doc) -> bool {
    doc.text.is_some() || !text_targets(doc).is_empty()
}

impl Viewer {
    pub(super) fn palette_open(&self) -> bool {
        matches!(
            &self.line,
            Some(Line {
                target: LineTarget::Palette(_),
                ..
            })
        )
    }

    /// ⌘K: 開く（開いていれば閉じる）。
    pub(super) fn toggle_palette(&mut self, cx: &mut Context<Self>) {
        if self.palette_open() {
            self.close_line(cx);
            return;
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        self.recent = ppew_slides::ui::recent::load();
        let layouts: Vec<String> = doc
            .presentation
            .layouts
            .iter()
            .enumerate()
            .map(|(i, l)| ppew_slides::slide_ops::layout_label(&l.name, i))
            .collect();
        self.commands = cp::entries(&layouts);
        self.open_line(LineTarget::Palette(Palette::default()), "", cx);
    }

    pub(super) fn command_ctx(&self) -> Option<Ctx> {
        let Phase::Ready(doc) = &self.phase else {
            return None;
        };
        Some(Ctx {
            kind: ins::panel_kind(doc.slide(), &doc.selection),
            has_text: has_text(doc),
            reading: !self.mode.allows_edit(),
            can_undo: doc.history.can_undo(),
            can_redo: doc.history.can_redo(),
            slides: doc.slides.len(),
            external: doc.watcher.state(),
            can_overwrite: self.can_overwrite(),
        })
    }

    /// 検索語が変わった: 打った文字から作る候補を足して、候補を引き直す（UX-04）。
    pub(super) fn palette_refresh(&mut self) {
        let Some(ctx) = self.command_ctx() else {
            return;
        };
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let Some(Line {
            target: LineTarget::Palette(p),
            input,
            ..
        }) = &mut self.line
        else {
            return;
        };
        let q = input.text();
        let hits = if q.trim().is_empty() {
            Vec::new()
        } else {
            search::hit_slides(&search::find(&doc.presentation, q.trim()))
        };
        let (top, bottom) = cp::quick_entries(q, &ctx, &hits, &self.recent);
        p.update_quick(&mut self.commands, top, bottom, q);
    }

    /// 選んでいる候補が行き先なら、そのスライドを見せる。そうでなければ（閉じた後も）元に戻す。
    /// 資料は変えない。
    pub(super) fn palette_preview(&mut self, cx: &mut Context<Self>) {
        let target = match &self.line {
            Some(Line {
                target: LineTarget::Palette(p),
                ..
            }) => p
                .chosen()
                .and_then(|i| self.commands.get(i))
                .and_then(|e| match e.command {
                    Command::Quick(Quick::Nth(i)) => Some(i),
                    _ => None,
                }),
            _ => None,
        };
        let Phase::Ready(doc) = &self.phase else {
            self.preview = None;
            return;
        };
        match target {
            Some(to) => {
                if self.preview.is_none() {
                    self.preview = Some((doc.current, doc.selection.clone()));
                }
                self.go(to, cx);
            }
            None => {
                if let Some((from, selection)) = self.preview.take() {
                    self.go(from, cx);
                    if let Phase::Ready(doc) = &mut self.phase {
                        doc.selection = selection;
                    }
                }
            }
        }
    }

    /// 打った文字から作った候補を実行する。
    fn run_quick(&mut self, q: Quick, window: &mut Window, cx: &mut Context<Self>) {
        // mutants: untested — クリップボード・window の配線。候補は quick_entries_* でテスト済み
        match q {
            Quick::Calc(v) => {
                let text = quick::number(v);
                self.notify(format!("{} をコピーしました", quick::grouped(v)), false, cx);
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            Quick::Nth(i) => self.go(i, cx),
            Quick::Size(s) => self.text_action(TextAction::Set(Format::Size(s)), cx),
            Quick::Color(c) => {
                let [_, r, g, b] = c.to_be_bytes();
                let color = Color::rgb(r, g, b);
                self.text_action(TextAction::Set(Format::Color(color)), cx);
            }
            Quick::Recent(i) => {
                if let Some(path) = self.recent.get(i).cloned() {
                    self.open_from_menu(path, window, cx);
                }
            }
            Quick::Cell(..) | Quick::Find => {}
        }
    }

    /// コマンド検索で選んだコマンド。開く時に文字の編集を抜けていないので、
    /// 選んだ文字に効くもの以外はここで抜ける。
    pub(super) fn run_from_palette(
        &mut self,
        cmd: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on_text = matches!(
            cmd,
            Command::Text(_)
                | Command::Quick(Quick::Size(_) | Quick::Color(_))
                | Command::Copy
                | Command::Cut
                | Command::Paste
                | Command::PasteLinked
        );
        // 試していた行き先から戻るのは run_command の最初。
        if self.editing() && !on_text {
            self.exit_text(cx);
        }
        self.run_command(cmd, window, cx);
    }

    /// コマンドを実行する。使えないときは理由を知らせる。
    pub(super) fn run_command(
        &mut self,
        cmd: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // mutants: untested — GPUI の Window・Context が要る配線（可否は `cp::available`、各操作は個別にテスト済み）。手動確認待ち
        // 試していた行き先から戻ってから実行する。
        self.palette_preview(cx);
        let Some(ctx) = self.command_ctx() else {
            return;
        };
        if let Err(why) = cp::available(cmd, &ctx) {
            // 使い方の案内で、失敗ではない。
            self.notify(why, false, cx);
            return;
        }
        match cmd {
            Command::Quick(q) => self.run_quick(q, window, cx),
            Command::About => ppew_ui::about::open(&cp::ABOUT, cx),
            Command::Mirror => ppew_ui::mirror::open(cx),
            Command::New => self.new_deck(window, cx),
            Command::Versions => self.open_versions(window, cx),
            Command::PasteLinked => self.paste_linked(cx),
            Command::CheckLinks => self.check_links(cx),
            Command::Save => self.save_manual(window, cx),
            Command::ExportCopy => self.export_copy(window, cx),
            Command::SaveAs => self.save_as(window, cx),
            Command::Reload => self.reload(window, cx),
            Command::Overwrite => self.overwrite(cx),
            Command::ExportPdf => self.export_pdf(window, cx),
            Command::Print => self.print(cx),
            Command::StartShow => self.start_show(0, window, cx),
            Command::StartShowHere => {
                if let Phase::Ready(doc) = &self.phase {
                    self.start_show(doc.current, window, cx);
                }
            }
            Command::ToggleReader => self.toggle_reader(cx),
            Command::Open => self.prompt_open(window, cx),
            Command::Find if self.reading() => {
                let q = self.search.query.clone();
                self.open_line(LineTarget::Search, &q, cx);
            }
            Command::Find => self.open_find(false, cx),
            Command::Replace => self.open_find(true, cx),
            Command::TogglePanel => {
                self.toggle_side(f32::from(window.viewport_size().width), cx);
            }
            Command::ToggleList => {
                self.panels.list = !self.panels.list;
                ly::save(self.panels);
                cx.notify();
            }
            Command::ShowMotion => self.show_tab(SideTab::Motion, cx),
            Command::Zoom(up) => {
                self.zoom = ppew_slides::reader::zoom_step(self.zoom, up);
                cx.notify();
            }
            Command::ZoomFit => {
                self.zoom = 1.0;
                cx.notify();
            }
            Command::Undo => self.undo_redo(false, cx),
            Command::Redo => self.undo_redo(true, cx),
            Command::AddSlide(layout) => self.add_slide(layout, cx),
            Command::DuplicateSlide => self.duplicate_slide(cx),
            Command::DeleteSlide => self.delete_slide(cx),
            Command::Copy => {
                self.clipboard_key("c", true, false, cx);
            }
            Command::Cut => {
                self.clipboard_key("x", true, false, cx);
            }
            Command::Paste => {
                self.clipboard_key("v", true, false, cx);
            }
            Command::DuplicateShapes => {
                self.exit_text(cx);
                let shapes = self.selected_shapes();
                self.paste_shapes(&shapes, cx);
            }
            Command::DeleteShapes => {
                self.exit_text(cx);
                self.delete_shapes(cx);
            }
            Command::NextSlide | Command::PrevSlide => {
                if let Phase::Ready(doc) = &self.phase {
                    let key = if cmd == Command::NextSlide {
                        "right"
                    } else {
                        "left"
                    };
                    let next = super::step(key, doc.current, doc.slides.len());
                    self.go(next, cx);
                }
            }
            Command::Align(a) => self.align(a, cx),
            Command::Text(t) => {
                let action = match t {
                    TextCmd::Toggle(w) => TextAction::Toggle(w),
                    TextCmd::Bullet => TextAction::Bullet,
                    TextCmd::Grow(up) => TextAction::Grow(up),
                    TextCmd::Align(a) => TextAction::Align(a),
                    TextCmd::Font(i) => match FONTS.get(i) {
                        Some(f) => TextAction::Set(Format::Font((*f).into())),
                        None => return,
                    },
                    TextCmd::Color(i) => match COLORS.get(i) {
                        Some((_, c)) => TextAction::Set(Format::Color(*c)),
                        None => return,
                    },
                };
                self.text_action(action, cx);
            }
            Command::Fill(c) => self.set_fill(c, cx),
            Command::Line(c) => self.set_line(c, cx),
            Command::Table(a) => self.table_action(a, cx),
            Command::Focus(f) => self.focus_field(f, cx),
            Command::EditChart => self.edit_chart(cx),
            Command::Background(c) => self.set_background(c, cx),
            Command::SetLayout(i) => self.set_layout(i, cx),
            Command::SlideSize(i) => self.set_slide_size(i, cx),
            Command::AnimationAdd(i) => self.add_animation_selected(i, cx),
            Command::AnimationDelete => self.delete_animation_selected(cx),
            Command::AnimationTweak(t) => self.tweak_animation_selected(t, cx),
            Command::Insert(c) => self.run_insert(c, window, cx),
            Command::Transition(c) => self.set_transition(c, cx),
            Command::TransitionDirection(d) => self.set_transition_direction(d, cx),
            Command::ToggleNotes => self.toggle_notes(cx),
            Command::StartPresenter => self.start_presenter(window, cx),
            Command::Practice => self.start_practice(window, cx),
            Command::PracticeLog => self.open_report(window, cx),
            Command::Tidy => self.open_tidy(window, cx),
            Command::Preflight => self.open_preflight(window, cx),
            Command::ShowComments => self.show_comments(cx),
            Command::AddComment => {
                self.show_comments(cx);
                self.open_line(LineTarget::Comment, "", cx);
            }
        }
    }

    /// 画面の上に重ねるコマンド検索。外を押すと閉じる。
    pub(super) fn palette_view(&self, cx: &mut Context<Self>) -> Option<Deferred> {
        let Some(Line {
            target: LineTarget::Palette(p),
            ..
        }) = &self.line
        else {
            return None;
        };
        let ctx = self.command_ctx()?;
        let input = ppew_ui::a11y::named(
            div().id("palette-input"),
            gpui::Role::TextInput,
            "機能を検索",
        )
        .aria_value(match &self.line {
            Some(line) => line.input.text().to_string(),
            None => String::new(),
        })
        .child(self.line_view("機能を検索（例: 左揃え、6枚目、420-372.9）", cx));
        Some(ppew_ui::command_palette::window_view(
            p,
            &self.commands,
            ppew_ui::theme::SLIDES,
            glyph,
            |c| cp::available(c, &ctx).err(),
            input,
            |v: &mut Self, cmd, window, cx| {
                v.close_line(cx);
                v.run_from_palette(cmd, window, cx);
            },
            |v: &mut Self, _, cx| v.close_line(cx),
            cx,
        ))
    }
}

/// ⌘K の行のアイコン（分かる物だけ）。
fn glyph(c: Command) -> Option<&'static str> {
    use Command as C;
    Some(match c {
        C::Open => icon::OPEN,
        C::Save | C::SaveAs => icon::SAVE,
        C::ExportPdf | C::Print => icon::PDF,
        C::StartShow | C::StartShowHere => icon::PLAY,
        C::ToggleReader => icon::EYE,
        C::Undo => icon::UNDO,
        C::Redo => icon::REDO,
        C::AddSlide(_) => icon::PLUS,
        C::DeleteSlide => icon::TRASH,
        C::DuplicateSlide => icon::COPY,
        _ => return None,
    })
}
