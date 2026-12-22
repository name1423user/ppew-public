//! コマンド検索（⌘K / Ctrl+K、PLAN M3-T05、AC-017）の画面と、コマンドの実行。
//!
//! 一覧・使えるかどうかは `ppew_slides::command_palette`、検索と一覧の描画は `ppew_ui::command_palette`。実行は道具バー・右パネルのボタンと同じ関数を呼ぶ。

use gpui::{Context, Deferred, Window};
use ppew_core::edit::{Format, ShapeAddr, TextTarget, text_body};
use ppew_slides::command_palette::{self as cp, Command, Ctx, Palette, TextCmd};
use ppew_slides::inspector::{self as ins, COLORS, FONTS};
use ppew_slides::ui::layout::{self as ly, SideTab};
use ppew_ui::icon;

use super::line::{Line, LineTarget};
use super::text::TextAction;
use super::{Doc, Phase, Viewer};

fn has_text(doc: &Doc) -> bool {
    doc.text.is_some()
        || doc.selection.shapes.iter().any(|&i| {
            let t = TextTarget {
                shape: ShapeAddr::top(doc.current, i),
                cell: None,
            };
            text_body(&doc.presentation, &t).is_some_and(|b| !b.paragraphs.is_empty())
        })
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
        let layouts: Vec<String> = doc
            .presentation
            .layouts
            .iter()
            .enumerate()
            .map(|(i, l)| {
                if l.name.is_empty() {
                    format!("レイアウト {}", i + 1)
                } else {
                    l.name.clone()
                }
            })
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

    /// コマンドを実行する。使えないときは理由を知らせる。
    pub(super) fn run_command(
        &mut self,
        cmd: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // mutants: untested — GPUI の Window・Context が要る配線（可否は `cp::available`、各操作は個別にテスト済み）。手動確認待ち
        let Some(ctx) = self.command_ctx() else {
            return;
        };
        if let Err(why) = cp::available(cmd, &ctx) {
            // 使い方の案内で、失敗ではない。
            self.notify(why, false, cx);
            return;
        }
        match cmd {
            Command::New => self.new_deck(window, cx),
            Command::Versions => self.open_versions(window, cx),
            Command::Save => self.save_manual(window, cx),
            Command::ExportCopy => self.export_copy(window, cx),
            Command::SaveAs => self.save_as(window, cx),
            Command::Reload => self.reload(window, cx),
            Command::Overwrite => self.overwrite(cx),
            Command::ExportPdf => self.export_pdf(window, cx),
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
        let input = self.line_view("機能を検索（例: 左揃え、PDF）", cx);
        Some(ppew_ui::command_palette::window_view(
            p,
            &self.commands,
            ppew_ui::theme::SLIDES,
            glyph,
            |c| cp::available(c, &ctx).err(),
            input,
            |v: &mut Self, cmd, window, cx| {
                v.close_line(cx);
                v.run_command(cmd, window, cx);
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
        C::ExportPdf => icon::PDF,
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
