//! コマンド検索の画面と実行。実行は道具バー・右パネルのボタンと同じ関数を呼ぶ。

use gpui::{
    ClipboardItem, Context, Div, ElementInputHandler, KeyDownEvent, MouseButton, Stateful, Window,
    canvas, deferred, div, prelude::*, px,
};
use ppew_ui::icon::icon;
use ppew_ui::line_input::LineInput;
use ppew_ui::line_input::halves;
use ppew_ui::quick::{self, Quick};
use ppew_ui::theme;

use super::{Command, Ctx, Entry, Palette, available, category, entries, quick_entries};
use crate::screen::float_shadow;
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
            saved_password: self.saved_password,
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
            if let Some(dir) = &self.settings_dir {
                self.recent = crate::settings::recent(dir);
            }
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

    /// 描く前に、打った文字に合わせて候補を更新し、行き先を試す。
    pub(crate) fn palette_sync(&mut self) {
        let ctx = self.palette_ctx();
        if let Some(p) = &mut self.palette {
            let text = self.palette_input.text();
            if text != self.palette_query {
                self.palette_query = text.to_string();
                let (top, bottom) = quick_entries(text, &ctx, &self.recent);
                p.update_quick(&mut self.commands, top, bottom, text);
            }
        }
        self.palette_preview();
    }

    /// 選んでいる候補が行き先なら、そのページを見せる。そうでなければ（閉じた後も）元に戻す。
    /// 表示の位置だけを変える。
    pub(crate) fn palette_preview(&mut self) {
        let target = self
            .palette
            .as_ref()
            .and_then(Palette::chosen)
            .and_then(|i| self.commands.get(i))
            .and_then(|e| match e.command {
                Command::Quick(Quick::Nth(i)) => Some(i),
                _ => None,
            });
        let State::Ready(v) = &mut self.state else {
            self.preview = None;
            return;
        };
        match target {
            Some(page) => {
                self.preview.get_or_insert((v.current, v.scroll));
                if v.current != page {
                    v.goto_page(page);
                }
            }
            None => {
                if let Some((current, scroll)) = self.preview.take() {
                    v.current = current;
                    v.scroll = scroll;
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
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.annot.status = Some("計算の結果をコピーしました");
                cx.notify();
            }
            Quick::Nth(page) => self.go_to(page, cx),
            Quick::Find => {
                let word = self.palette_query.trim().to_string();
                self.search.input = LineInput::new(&word);
                self.open_search(window, cx);
                self.run_search(cx);
            }
            Quick::Recent(i) => {
                if let Some(path) = self.recent.get(i).cloned() {
                    self.open_recent(path, window, cx);
                }
            }
            Quick::Cell(..) | Quick::Size(_) | Quick::Color(_) => {}
        }
    }

    pub(crate) fn run_command(
        &mut self,
        cmd: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // mutants: untested — GPUI の Window・Context が要る配線（可否は `available`、各操作は個別にテスト済み）。手動確認待ち
        // 試していた行き先から戻ってから実行する。
        self.palette_preview();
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
        match cmd {
            Command::About => ppew_ui::about::open(&super::ABOUT, cx),
            Command::Mirror => ppew_ui::mirror::open(cx),
            Command::Quick(q) => self.run_quick(q, window, cx),
            Command::Tool(t) => self.pick_tool(Some(t), cx),
            Command::TextEdit => self.text_toggle(cx),
            Command::Ocr => self.ocr_toggle(cx),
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
            Command::Print => self.print(cx),
            Command::ForgetPassword => self.forget_password(true, cx),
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
            Command::Find => self.open_search(window, cx),
            Command::FindNext => self.search_step(true, cx),
            Command::FindPrev => self.search_step(false, cx),
            Command::OpenPages => self.open_left(LeftTab::Pages, cx),
            Command::OpenOutline => self.open_left(LeftTab::Outline, cx),
            Command::OpenAttachments => self.open_left(LeftTab::Attachments, cx),
            Command::ToggleReader => self.toggle_reader(cx),
            Command::Versions => self.open_versions(window, cx),
            Command::AnnotSummary => self.summary_open(cx),
            Command::Preflight => self.preflight_open(cx),
            Command::ToggleLeft => self.toggle_side(true, cx),
            Command::ToggleRight => self.toggle_side(false, cx),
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

    pub(crate) fn open_left(&mut self, tab: LeftTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.panels.left = true;
        cx.notify();
    }

    /// 画面の上に重ねるコマンド検索。外を押すと閉じる。
    pub(crate) fn palette_view(&self, cx: &mut Context<Self>) -> Option<gpui::Deferred> {
        let p = self.palette.as_ref()?;
        let ctx = self.palette_ctx();
        let (entity, focus, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        let input = &self.palette_input;
        let text = input.text();
        let (before, after) = halves(input, theme::PDF.tint);
        let shown = div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .child(before)
            .child(
                div()
                    .flex_none()
                    .w(px(1.0))
                    .h(px(14.0))
                    .bg(theme::PDF.accent),
            )
            .child(after)
            .when(text.is_empty(), |d| {
                d.child(
                    div()
                        .text_color(theme::TEXT_MUTED)
                        .child("機能を検索（例: マーカー、3ページ、420-372.9）"),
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
            );
        let mut list =
            ppew_ui::a11y::named(div().id("palette-list"), gpui::Role::ListBox, "機能の候補")
                .flex()
                .flex_col()
                .p(px(6.));
        if p.results.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(11.))
                    .text_size(px(12.))
                    .text_color(theme::TEXT_MUTED)
                    .child("該当する機能がありません。別の言葉で探してください。"),
            );
        }
        let start = p.selected.saturating_sub(MAX_ROWS - 1);
        for (row, &i) in p.results.iter().enumerate().skip(start).take(MAX_ROWS) {
            let Some(e) = self.commands.get(i) else {
                continue;
            };
            let cmd = e.command;
            list = list.child(
                palette_row(row, e, available(cmd, &ctx).err(), row == p.selected).on_click(
                    cx.listener(move |app, _, window, cx| {
                        app.close_palette(cx);
                        app.run_command(cmd, window, cx);
                    }),
                ),
            );
        }
        let panel = ppew_ui::a11y::named(div().id("palette"), gpui::Role::Dialog, "機能を検索")
            .mt(px(96.))
            .w(px(600.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(theme::BORDER)
            .bg(theme::PANEL)
            .shadow(float_shadow())
            .font_family(theme::UI_FONT)
            .text_color(theme::TEXT)
            .overflow_hidden()
            // 中を押しても閉じない
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(
                div()
                    .px(px(16.))
                    .h(px(48.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(theme::BORDER)
                    .text_size(px(13.))
                    .child(icon(ppew_ui::icon::SEARCH, 16., theme::TEXT_MUTED))
                    .child(
                        ppew_ui::a11y::named(
                            div().id("palette-input"),
                            gpui::Role::TextInput,
                            "機能を検索",
                        )
                        .aria_value(text.to_string())
                        .flex_1()
                        .min_w_0()
                        .child(shown),
                    ),
            )
            .child(list);
        let backdrop = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, window, cx| {
                    window.prevent_default();
                    app.close_palette(cx);
                }),
            )
            .child(panel);
        Some(deferred(backdrop).with_priority(2))
    }
}

/// 候補を何件まで並べるか（`ppew_ui::command_palette` と同じ）。
const MAX_ROWS: usize = 10;

/// 候補の1行。右に分類と、キー（使えないときは理由）。
// shortcut: `ppew_ui::command_palette::window_view` に分類の列が無いので、この画面だけ自前で描く。
// 共有の部品が列を持ったら、こちらは消して呼ぶだけに戻す。
fn palette_row(row: usize, e: &Entry, why: Option<&'static str>, selected: bool) -> Stateful<Div> {
    let glyph = match e.command {
        Command::Tool(t) => Some(crate::screen::tool_icon(t)),
        _ => None,
    };
    let muted = theme::muted_on(selected);
    let side = |text: &'static str| {
        div()
            .flex_none()
            .text_size(px(12.))
            .text_color(muted)
            .group_hover("palette-row", |s| s.text_color(theme::TEXT))
            .child(text)
    };
    let id = format!("palette-row-{row}");
    ppew_ui::a11y::named(
        div().id(("palette-row", row)),
        gpui::Role::ListBoxOption,
        e.name.clone(),
    )
    .aria_selected(selected)
    .aria_description(why.unwrap_or(e.shortcut))
    .debug_selector(move || id)
    .group("palette-row")
    .h(px(40.))
    .px(px(10.))
    .flex()
    .flex_none()
    .items_center()
    .gap(px(12.))
    .rounded(px(6.))
    .cursor_pointer()
    .when(selected, |d| d.bg(theme::PDF.tint))
    .hover(|s| s.bg(theme::HOVER))
    .child(div().flex_none().size(px(16.)).when_some(glyph, |d, g| {
        let color = if selected {
            theme::PDF.accent
        } else {
            theme::TEXT_MUTED
        };
        d.child(icon(g, 16., color))
    }))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(13.))
            .text_color(if why.is_some() { muted } else { theme::TEXT })
            .group_hover("palette-row", |s| s.text_color(theme::TEXT))
            .child(e.name.clone()),
    )
    .child(side(category(e.command)))
    .child(
        side(why.unwrap_or(e.shortcut))
            .min_w(px(52.))
            .flex()
            .justify_end(),
    )
}
