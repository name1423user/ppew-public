//! コマンド検索の画面と実行。実行は道具バー・右パネルのボタンと同じ関数を呼ぶ。

use gpui::{
    Context, ElementInputHandler, KeyDownEvent, SharedString, Window, canvas, div, prelude::*, px,
};
use ppew_ui::line_input::LineInput;
use ppew_ui::theme;

use super::{Command, Ctx, Palette, available, entries};
use crate::view_mode::{zoom_in, zoom_out};
use crate::{Field, PdfApp, State, annotate_ui, ui_layout::LeftTab};

impl PdfApp {
    pub(crate) fn palette_ctx(&self) -> Ctx {
        let a = &self.annot;
        let State::Ready(v) = &self.state else {
            return Ctx::default();
        };
        Ctx {
            ready: true,
            reading: self.panels.reader,
            tool: a.tool.is_some(),
            selected: a.selected.is_some(),
            can_undo: a.history.can_undo() || self.file_hist.can_undo(),
            can_redo: a.history.can_redo() || self.file_hist.can_redo(),
            form_fields: self.form.fillable() && !self.form.info.fields.is_empty(),
            pages: v.page_count(),
            current: v.current,
        }
    }

    /// ⌘K: 開く（開いていれば閉じる）。
    pub(crate) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form_commit();
        if self.palette.take().is_some() {
            self.field = Field::None;
        } else {
            let mut p = Palette::default();
            self.palette_input = LineInput::default();
            self.palette_query = String::new();
            self.commands = entries();
            p.update(&self.commands, "");
            self.palette = Some(p);
            self.field = Field::Palette;
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    pub(crate) fn close_palette(&mut self, cx: &mut Context<Self>) {
        self.palette = None;
        self.field = Field::None;
        cx.notify();
    }

    /// 開いている間のキー。扱ったら true（文字の入力と消去は入力欄の経路）。
    pub(crate) fn palette_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // 変換中の Enter・Esc は IME に任せる。
        if self.palette_input.is_composing() {
            return false;
        }
        match e.keystroke.key.as_str() {
            "escape" => self.close_palette(cx),
            "enter" => {
                let chosen = self
                    .palette
                    .as_ref()
                    .and_then(|p| p.chosen())
                    .and_then(|i| self.commands.get(i))
                    .map(|e| e.command);
                self.close_palette(cx);
                if let Some(c) = chosen {
                    self.run_command(c, window, cx);
                }
            }
            "up" | "down" => {
                let down = e.keystroke.key == "down";
                if let Some(p) = &mut self.palette {
                    p.step(down);
                }
                cx.notify();
            }
            _ => return false,
        }
        true
    }

    /// 描く前に、打った文字に合わせて候補を更新する。
    pub(crate) fn palette_sync(&mut self) {
        let Some(p) = &mut self.palette else {
            return;
        };
        let text = self.palette_input.text();
        if text != self.palette_query {
            self.palette_query = text.to_string();
            p.update(&self.commands, text);
        }
    }

    pub(crate) fn run_command(
        &mut self,
        cmd: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // mutants: untested — GPUI の Window・Context が要る配線（可否は `available`、各操作は個別にテスト済み）。手動確認待ち
        if let Err(why) = available(cmd, &self.palette_ctx()) {
            self.annot.status = Some(why);
            cx.notify();
            return;
        }
        // OCR の間も、表示と検索は止めない。
        if self.saving && (!self.ocr_running() || super::is_edit(cmd)) {
            self.annot.status = Some("保存しています…");
            cx.notify();
            return;
        }
        let width: f32 = window.viewport_size().width.into();
        match cmd {
            Command::Tool(t) => {
                self.annot.menu = true;
                self.annot.tool = annotate_ui::toggle(self.annot.tool, t);
                cx.notify();
            }
            Command::TextEdit => self.text_toggle(cx),
            Command::Ocr => self.ocr_toggle(cx),
            Command::AnnotMenu => {
                if self.text_keep(cx) {
                    return;
                }
                self.text_off();
                self.annot.menu = !self.annot.menu;
                if !self.annot.menu {
                    self.annot.tool = None;
                }
                cx.notify();
            }
            Command::ClearSelection => {
                self.annot.tool = None;
                self.annot.selected = None;
                cx.notify();
            }
            Command::SelectNext => self.select_step(true, cx),
            Command::SelectPrev => self.select_step(false, cx),
            Command::Delete => self.delete_selection(cx),
            Command::Undo => self.history_step(false, window, cx),
            Command::Redo => self.history_step(true, window, cx),
            Command::Save => self.save_annotations(window, cx),
            Command::Sign => self.sign_start(window, cx),
            Command::SignatureRegister => self.sig_open_register(window, cx),
            Command::SignaturePlace => self.sig_open_menu(cx),
            Command::Merge => self.merge_open(window, cx),
            Command::Split => self.split_open(window, cx),
            Command::Page(item) => {
                if let State::Ready(v) = &self.state {
                    let page = v.current;
                    self.page_pick(item, page, window, cx);
                }
            }
            Command::ZoomIn => self.with_viewer(cx, |v, _| v.set_zoom(zoom_in(v.zoom))),
            Command::ZoomOut => self.with_viewer(cx, |v, _| v.set_zoom(zoom_out(v.zoom))),
            Command::ZoomReset => self.with_viewer(cx, |v, _| v.set_zoom(1.0)),
            Command::FitWidth => self.with_viewer(cx, |v, p| v.fit_width(p.0)),
            Command::FitPage => self.with_viewer(cx, |v, p| v.fit_page(p.0, p.1)),
            Command::View(m) => self.with_viewer(cx, |v, _| v.set_mode(m)),
            Command::Find => self.open_search(width, window, cx),
            Command::FindNext => self.search_step(true, cx),
            Command::FindPrev => self.search_step(false, cx),
            Command::OpenPages => self.open_left(LeftTab::Pages, width, cx),
            Command::OpenOutline => self.open_left(LeftTab::Outline, width, cx),
            Command::OpenAttachments => self.open_left(LeftTab::Attachments, width, cx),
            Command::ToggleReader => self.toggle_reader(cx),
            Command::Versions => self.open_versions(window, cx),
            Command::ToggleLeft => {
                self.panels.toggle_left();
                cx.notify();
            }
            Command::ToggleRight => {
                self.panels.toggle_right();
                cx.notify();
            }
            Command::FirstPage => self.go_to(0, cx),
            Command::LastPage => self.go_to(usize::MAX, cx),
            Command::NextPage => self.with_viewer(cx, |v, _| v.step_page(true)),
            Command::PrevPage => self.with_viewer(cx, |v, _| v.step_page(false)),
            Command::GotoPage => self.open_page_field(window, cx),
            Command::FormNext => {
                let _ = self.form_tab(false, cx);
            }
            Command::FormPrev => {
                let _ = self.form_tab(true, cx);
            }
            Command::Color(i) => {
                if let Some((_, c)) = annotate_ui::PALETTE.get(i) {
                    let c = *c;
                    self.annot_edit(cx, |a, m| {
                        a.set_color(m, c);
                    });
                }
            }
            Command::WidthUp => self.annot_edit(cx, |a, m| {
                a.nudge_width(m, annotate_ui::WIDTH_STEP);
            }),
            Command::WidthDown => self.annot_edit(cx, |a, m| {
                a.nudge_width(m, -annotate_ui::WIDTH_STEP);
            }),
            Command::OpacityUp => self.annot_edit(cx, |a, m| {
                a.nudge_opacity(m, annotate_ui::OPACITY_STEP);
            }),
            Command::OpacityDown => self.annot_edit(cx, |a, m| {
                a.nudge_opacity(m, -annotate_ui::OPACITY_STEP);
            }),
        }
    }

    fn open_left(&mut self, tab: LeftTab, width: f32, cx: &mut Context<Self>) {
        self.tab = tab;
        if !self.panels.left_visible(width) {
            self.panels.toggle_left();
        }
        cx.notify();
    }

    /// 画面の上に重ねるコマンド検索。外を押すと閉じる。
    pub(crate) fn palette_view(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let p = self.palette.as_ref()?;
        let ctx = self.palette_ctx();
        let (entity, focus, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        let input = &self.palette_input;
        let text = input.text();
        let (before, after) = text.split_at(input.cursor().min(text.len()));
        let shown = div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .when(text.is_empty(), |d| {
                d.child(
                    div()
                        .text_color(theme::TEXT_MUTED)
                        .child("機能を検索（例: マーカー、保存）"),
                )
            })
            .child(SharedString::from(before.to_string()))
            .child(div().flex_none().w(px(1.0)).h(px(14.0)).bg(theme::ACCENT))
            .child(SharedString::from(after.to_string()))
            .child(
                canvas(
                    move |b, _, _| cell.set(Some(b)),
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                    },
                )
                .absolute()
                .size_full(),
            );
        Some(ppew_ui::command_palette::view(
            p,
            &self.commands,
            |c| available(c, &ctx).err(),
            shown,
            |app: &mut Self, cmd, window, cx| {
                app.close_palette(cx);
                app.run_command(cmd, window, cx);
            },
            |app: &mut Self, cx| app.close_palette(cx),
            cx,
        ))
    }
}
