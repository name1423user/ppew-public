//! 題名の帯・道具バー・知らせの帯・状態の帯。
// mutants: untested — GPUI の要素の組み立て（道は window_tests でテスト済み）

use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, MouseButton, Stateful, div, prelude::*, px,
};
use ppew_ui::button::{self, button};
use ppew_ui::menu::{menu, menu_anchor, menu_bar, menu_row, menu_sep};
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::{icon, notice, theme};

use super::{APP, ToolTab};
use crate::annotate_ui::{self, Tool};
use crate::page_list::{ITEMS, NO_SELECTION_TEXT};
use crate::password_dialog;
use crate::ui_layout::LeftTab;
use crate::view_mode::{ViewMode, zoom_in, zoom_out};
use crate::{Field, PdfApp, State, autosave};

const MAC: bool = cfg!(target_os = "macos");
/// この幅より狭い窓では、道具バーをアイコンだけにする。
const LABELS_MIN: f32 = 1100.0;

pub(crate) fn tool_icon(t: Tool) -> &'static str {
    match t {
        Tool::Marker => icon::MARKER,
        Tool::Underline => icon::UNDERLINE,
        Tool::StrikeOut => icon::STRIKE,
        Tool::Ink => icon::HAND,
        Tool::Note => icon::STICKY,
        Tool::Text => icon::TEXT,
        Tool::Square => icon::SQUARE,
        Tool::Circle => icon::CIRCLE,
        Tool::Line => icon::LINE_SEGMENT,
        Tool::Arrow => icon::ARROW,
        Tool::Stamp => icon::STAMP,
    }
}

const ANNOT_TOOLS: [Tool; 11] = [
    Tool::Marker,
    Tool::Underline,
    Tool::StrikeOut,
    Tool::Ink,
    Tool::Note,
    Tool::Text,
    Tool::Square,
    Tool::Circle,
    Tool::Line,
    Tool::Arrow,
    Tool::Stamp,
];

const TABS: [(ToolTab, &str, &str, &str); 6] = [
    (ToolTab::Annot, "tab-annot", icon::MARKER, "注釈"),
    (ToolTab::Form, "tab-form", icon::FORM, "フォーム"),
    (ToolTab::Sign, "tab-sign", icon::SIGN, "署名"),
    (ToolTab::Page, "tab-page", icon::PAGES, "ページ"),
    (ToolTab::Text, "tab-text", icon::FORMAT, "文字"),
    (ToolTab::Ocr, "tab-ocr", icon::OCR, "OCR"),
];

fn tool(
    id: impl Into<gpui::ElementId>,
    glyph: &'static str,
    label: &'static str,
    on: bool,
    labelled: bool,
) -> Stateful<Div> {
    if labelled {
        shell::tool(id, glyph, label, on, APP)
    } else {
        shell::icon_button(id, glyph, label, on, APP)
    }
}

impl PdfApp {
    /// 題名の帯。空いた所をつかむと窓が動き、2回押すと OS の設定どおりに広がる。
    pub(super) fn title_bar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        // ボタンの上の操作は、帯（窓の移動・2回押し）に渡さない。
        let group = || {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        let ready = matches!(self.state, State::Ready(_));
        let name = self
            .path
            .as_deref()
            .and_then(|p| p.file_name())
            .map_or_else(|| "PPEW PDF".into(), |n| n.to_string_lossy().into_owned());
        let mut bar = if ready {
            let menu = self
                .file_menu(name, cx)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
            menu_bar(shell::title_bar_with(&icon::PDF_MARK, menu))
        } else {
            menu_bar(shell::title_bar(&icon::PDF_MARK, name))
        };
        if ready {
            let (glyph, label, failed) = if self.lock.is_some() {
                (icon::LOCK, "編集できません", false)
            } else if self.writing || self.saving {
                (icon::SAVING, "保存中…", false)
            } else if self.save_failed {
                (icon::SAVE_FAILED, "保存に失敗", true)
            } else if self.changed() {
                (icon::SAVING, "未保存", false)
            } else {
                (icon::CHECK, "保存済み", false)
            };
            let state = button("tb-save", "いま保存する")
                .rounded(px(5.))
                .px(px(5.))
                .hover(|s| s.bg(theme::HOVER))
                .tooltip(shell::tip("いま保存する"))
                .child(shell::save_state(glyph, label, failed))
                .on_click(cx.listener(|app, _, window, cx| app.save_annotations(window, cx)));
            bar = bar.child(group().child(state)).child(spacer());
            let reading = self.panels.reader;
            let mut right = group();
            if !reading {
                let (undo, redo) = if MAC {
                    ("元に戻す（⌘Z）", "やり直す（⇧⌘Z）")
                } else {
                    ("元に戻す（Ctrl+Z）", "やり直す（Ctrl+Shift+Z）")
                };
                right = right
                    .child(
                        shell::icon_button("tb-undo", icon::UNDO, undo, false, APP).on_click(
                            cx.listener(|app, _, window, cx| app.history_step(false, window, cx)),
                        ),
                    )
                    .child(
                        shell::icon_button("tb-redo", icon::REDO, redo, false, APP).on_click(
                            cx.listener(|app, _, window, cx| app.history_step(true, window, cx)),
                        ),
                    );
            }
            let switch = |to: bool| {
                cx.listener(move |app: &mut Self, _: &ClickEvent, _, cx| {
                    if app.panels.reader != to {
                        app.toggle_reader(cx);
                    }
                })
            };
            bar = bar.child(
                right.child(
                    shell::mode_switch()
                        .child(
                            shell::mode("mode-edit", icon::PEN, "編集", !reading, APP)
                                .on_click(switch(false)),
                        )
                        .child(
                            shell::mode("mode-read", icon::EYE, "閲覧", reading, APP)
                                .on_click(switch(true)),
                        ),
                ),
            );
        }
        bar.id("titlebar")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, _| app.moving_window = true),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, _, _, _| app.moving_window = false),
            )
            .on_mouse_down_out(cx.listener(|app, _, _, _| app.moving_window = false))
            .on_mouse_move(cx.listener(|app, _, window, _| {
                if std::mem::take(&mut app.moving_window) {
                    window.start_window_move();
                }
            }))
            .on_click(|e, window, _| {
                if e.click_count() == 2 {
                    window.titlebar_double_click();
                }
            })
    }

    /// 閲覧モードの帯: 表示の切り替え・検索・「読み取り専用」。
    pub(super) fn reader_bar(&self, cx: &mut Context<Self>) -> Div {
        let find = shell::tool("read-find", icon::SEARCH, "検索", self.search.open, APP)
            .on_click(cx.listener(|app, _, w, cx| app.open_search(w, cx)));
        menu_bar(
            shell::tool_bar()
                .h(px(43.))
                .px(px(14.))
                .child(self.view_modes(cx))
                .child(shell::sep())
                .child(find)
                .child(spacer())
                .child(text("読み取り専用", 12., theme::TEXT_MUTED)),
        )
    }

    /// 単ページ・連続・見開きの切り替え（編集中は状態の帯、閲覧中は閲覧の帯）。
    fn view_modes(&self, cx: &mut Context<Self>) -> Div {
        let current = match &self.state {
            State::Ready(v) => Some(v.mode),
            _ => None,
        };
        let mut modes = div().flex().flex_none().items_center().gap(px(2.));
        for (i, mode) in [ViewMode::Single, ViewMode::Continuous, ViewMode::Spread]
            .into_iter()
            .enumerate()
        {
            let on = current == Some(mode);
            modes = modes.child(
                button(("mode", i), mode.label())
                    .aria_toggled(on.into())
                    .px(px(7.))
                    .rounded(px(5.))
                    .hover(|s| s.bg(theme::HOVER))
                    .when(on, |b| b.bg(APP.tint))
                    .child(text(
                        mode.label(),
                        12.,
                        if on { APP.accent } else { theme::TEXT_MUTED },
                    ))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.with_viewer(cx, |v, _| v.set_mode(mode));
                    })),
            );
        }
        modes
    }

    /// プルダウンの1行: 先に閉じて焦点を戻してから実行する。
    fn pick_row(
        &self,
        id: (&'static str, usize),
        label: impl Into<gpui::SharedString>,
        cx: &mut Context<Self>,
        run: impl Fn(&mut Self, &mut gpui::Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        menu_row(id, label, "").on_click(cx.listener(move |app, _, window, cx| {
            app.close_file_menu(window, cx);
            run(app, window, cx);
        }))
    }

    /// 文書名。押すと開く・最近使ったファイル・別名で保存。
    fn file_menu(&self, name: String, cx: &mut Context<Self>) -> Div {
        let trigger = button("tb-file", format!("{name}（開く・別名で保存）"))
            .flex()
            .items_center()
            .gap(px(5.))
            .max_w(px(360.))
            .min_w_0()
            .px(px(5.))
            .rounded(px(5.))
            .hover(|s| s.bg(theme::HOVER))
            .tooltip(shell::tip("開く・別名で保存"))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(name),
            )
            .child(icon::icon(icon::DOWN, 12., theme::TEXT_MUTED))
            .on_click(cx.listener(|app, _, w, cx| app.toggle_file_menu(w, cx)));
        let list = self.file_menu.then(|| {
            let close = cx.listener(|app: &mut Self, _: &(), w, cx| app.close_file_menu(w, cx));
            let mut m = menu(&self.over, 340., close)
                .child(self.pick_row(("fl", 0), "開く…", cx, |a, w, cx| {
                    a.pick_and_open(w, cx)
                }))
                .child(menu_sep());
            for (i, p) in self.recent.iter().enumerate() {
                let path = p.clone();
                let label = p
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                m = m.child(self.pick_row(("fr", i), label, cx, move |a, w, cx| {
                    a.open_recent(path.clone(), w, cx)
                }));
            }
            if !self.recent.is_empty() {
                m = m.child(menu_sep());
            }
            m.child(self.pick_row(("fl", 1), "別の名前で保存…", cx, |a, w, cx| {
                a.save_as(false, w, cx)
            }))
            .child(self.pick_row(("fl", 2), "印刷", cx, |a, w, cx| {
                a.run_command(crate::command_palette::Command::Print, w, cx)
            }))
            // 控えから戻す道が検索だけだと見つからない。
            .child(self.pick_row(
                ("fl", 3),
                "前の版をのぞく…",
                cx,
                |a, w, cx| a.open_versions(w, cx),
            ))
        });
        div().flex().min_w_0().child(menu_anchor(trigger, list))
    }

    /// 1段目: 道具の種類と機能の検索。
    pub(super) fn tool_bar(&self, cx: &mut Context<Self>) -> Div {
        let mut bar = shell::tool_bar()
            .child(
                shell::icon_button(
                    "toggle-left",
                    icon::PANEL_LEFT,
                    "ページ一覧・しおり",
                    self.panels.left_visible(),
                    APP,
                )
                .on_click(cx.listener(|app, _, _, cx| app.toggle_side(true, cx))),
            )
            .child(shell::sep());
        for (t, id, glyph, label) in TABS {
            bar = bar.child(
                shell::tool(id, glyph, label, self.tool_tab == t, APP)
                    .on_click(cx.listener(move |app, _, _, cx| app.pick_tab(t, cx))),
            );
        }
        menu_bar(
            bar.child(spacer())
                .child(
                    shell::search_box("search-hint", APP)
                        .on_click(cx.listener(|app, _, window, cx| app.toggle_palette(window, cx))),
                )
                .child(
                    shell::icon_button(
                        "toggle-right",
                        icon::PANEL_RIGHT,
                        "設定の欄",
                        self.panels.right_visible(),
                        APP,
                    )
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_side(false, cx))),
                ),
        )
    }

    /// 2段目: 選んだ種類の道具。
    pub(super) fn sub_bar(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let bar = shell::tool_bar();
        let labelled = width >= LABELS_MIN;
        let plain =
            |id: &'static str, label: &'static str| button::normal(id, label, APP).flex_none();
        menu_bar(match self.tool_tab {
            // 編集できないときは、押せない道具を並べずに理由を出す（署名は確かめ直し、フォームは欄の移動が残る）。
            ToolTab::Annot | ToolTab::Text | ToolTab::Ocr if !self.edit_mode().allows_edit() => {
                bar.child(text(self.cannot_edit_text(), 12., theme::TEXT_MUTED))
            }
            ToolTab::Annot => self.annot_bar(bar, labelled, cx),
            ToolTab::Form => bar
                .child(
                    plain("form-prev", "前の欄")
                        .on_click(cx.listener(|app, _, w, cx| app.open_form(true, w, cx))),
                )
                .child(
                    plain("tool-form", "次の欄").on_click(
                        cx.listener(|app, _, window, cx| app.open_form(false, window, cx)),
                    ),
                )
                .child(
                    tool(
                        "form-tint",
                        icon::EYE,
                        "欄に色をつける",
                        !self.form.plain,
                        true,
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.form.plain = !app.form.plain;
                        cx.notify();
                    })),
                )
                .children(self.edit_mode().allows_edit().then(|| {
                    plain("form-clear", "記入を消す")
                        .on_click(cx.listener(|app, _, _, cx| app.form_clear(cx)))
                })),
            ToolTab::Sign if !self.edit_mode().allows_edit() => bar
                .child(text(self.cannot_edit_text(), 12., theme::TEXT_MUTED))
                .child(
                    plain("sig-recheck", "署名を確かめ直す")
                        .on_click(cx.listener(|app, _, _, cx| app.sig_recheck(cx))),
                ),
            ToolTab::Sign => bar
                .child(
                    plain("sign-cert-start", "電子署名…")
                        .on_click(cx.listener(|app, _, w, cx| app.sign_start(w, cx))),
                )
                .child(
                    plain("sign-place", "画面の署名を置く…")
                        .on_click(cx.listener(|app, _, _, cx| app.sig_open_menu(cx))),
                )
                .child(
                    plain("sign-register", "署名を登録…")
                        .on_click(cx.listener(|app, _, w, cx| app.sig_open_register(w, cx))),
                )
                .child(
                    plain("sig-recheck", "署名を確かめ直す")
                        .on_click(cx.listener(|app, _, _, cx| app.sig_recheck(cx))),
                ),
            ToolTab::Page => self.page_bar(bar, cx),
            ToolTab::Text => bar.child(
                tool("tool-text", icon::FORMAT, "文字を直す", self.text.on, true)
                    .on_click(cx.listener(|app, _, _, cx| app.text_toggle(cx))),
            ),
            ToolTab::Ocr => bar.child(
                tool("tool-ocr", icon::OCR, "文字の読み取り", self.ocr.open, true)
                    .on_click(cx.listener(|app, _, _, cx| app.ocr_toggle(cx))),
            ),
        })
    }

    fn annot_bar(&self, bar: Div, labelled: bool, cx: &mut Context<Self>) -> Div {
        let chosen = self.annot.tool;
        let mut bar = bar.child(
            tool(
                "tool-select",
                icon::CURSOR,
                "選ぶ",
                chosen.is_none(),
                labelled,
            )
            .on_click(cx.listener(|app, _, _, cx| app.pick_tool(None, cx))),
        );
        for t in ANNOT_TOOLS {
            let id = gpui::ElementId::from(("annot-tool", t as usize));
            bar = bar.child(
                tool(id, tool_icon(t), t.label(), chosen == Some(t), labelled)
                    .on_click(cx.listener(move |app, _, _, cx| app.pick_tool(Some(t), cx))),
            );
        }
        if chosen == Some(Tool::Stamp) {
            // スタンプの名前は14個あり1行に収まらないので、折り返す。
            bar = bar.flex_wrap().h_auto().py(px(6.)).child(shell::sep());
            for (i, (_, label)) in ppew_pdfcore::save::STAMP_NAMES.into_iter().enumerate() {
                bar = bar.child(
                    super::chip(("annot-stamp", i), label, self.annot.stamp == i)
                        .flex_none()
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.annot.stamp = i;
                            cx.notify();
                        })),
                );
            }
        }
        bar
    }

    /// 道具の代わりに出す理由。保存中（署名の確認を出している間を含む）は一時的なもの。
    fn cannot_edit_text(&self) -> &'static str {
        if self.saving {
            "保存が終わるまで、編集はできません"
        } else {
            "この PDF は編集できません"
        }
    }

    fn page_bar(&self, mut bar: Div, cx: &mut Context<Self>) -> Div {
        if !self.edit_mode().allows_edit() {
            return bar.child(text(self.cannot_edit_text(), 12., theme::TEXT_MUTED));
        }
        // 狭い窓では折り返して、分割と結合まで出す。
        bar = bar.flex_wrap().h_auto().py(px(6.));
        for (i, (item, label)) in ITEMS.into_iter().enumerate() {
            bar = bar.child(
                button::normal(("page-op", i), label, APP)
                    .flex_none()
                    .on_click(
                        cx.listener(move |app, _, w, cx| match app.pages.selected.first() {
                            Some(&first) => app.page_pick(item, first, w, cx),
                            None => app.page_note(NO_SELECTION_TEXT, cx),
                        }),
                    ),
            );
        }
        bar.child(shell::sep())
            .child(
                button::normal("page-split", "分割…", APP)
                    .flex_none()
                    .on_click(cx.listener(|app, _, w, cx| app.split_open(w, cx))),
            )
            .child(
                button::normal("page-merge", "結合…", APP)
                    .flex_none()
                    .on_click(cx.listener(|app, _, w, cx| app.merge_open(w, cx))),
            )
    }

    /// 道具バーの1段目を選ぶ。文字の編集の帯と OCR の欄は、その種類を選んでいる間だけ。
    pub(crate) fn pick_tab(&mut self, t: ToolTab, cx: &mut Context<Self>) {
        if self.tool_tab == t || self.text_keep(cx) {
            return;
        }
        self.text_off();
        if self.ocr.open && !self.ocr_running() {
            self.ocr.open = false;
        }
        self.annot.tool = None;
        self.tool_tab = t;
        match t {
            ToolTab::Text => self.text_toggle(cx),
            ToolTab::Ocr if !self.ocr.open => self.ocr_toggle(cx),
            ToolTab::Page => {
                // ページの操作は一覧を見ながら行う。
                self.tab = LeftTab::Pages;
                self.panels.left = true;
                self.panels.right = true;
            }
            _ => {}
        }
        cx.notify();
    }

    /// 道具バーの下の帯（失敗・外での変更・制限・フォーム・文字の編集・署名の場所）。
    pub(super) fn notice_bars(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        out.extend(self.error_bar(cx).map(IntoElement::into_any_element));
        out.extend(self.external_bar(cx).map(IntoElement::into_any_element));
        out.extend(self.lock.map(|t| {
            // 壊れた索引が理由のときだけ、作り直す逃げ道を出す。
            let rebuild =
                (t == password_dialog::NO_APPEND_TEXT && self.password.is_none()).then(|| {
                    notice::action("lock-rebuild", password_dialog::REBUILD, APP)
                        .on_click(cx.listener(|app, _, window, cx| app.rebuild_as(window, cx)))
                });
            notice::message(notice::Kind::Info, t)
                .children(rebuild)
                .into_any_element()
        }));
        out.extend(self.form_banner(cx).map(IntoElement::into_any_element));
        out.extend(self.text_bar().map(IntoElement::into_any_element));
        out.extend(self.sign_place_bar(cx).map(IntoElement::into_any_element));
        out.extend(self.sig_place_bar(cx).map(IntoElement::into_any_element));
        out
    }

    /// 失敗の帯。次の操作か「閉じる」まで残す。
    pub(super) fn error_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let t = bar_text(self.error, self.print_error.as_deref())?;
        Some(
            notice::message(notice::Kind::Error, notice::text(t, true))
                .text_color(theme::ERROR)
                .child(
                    notice::close_button("error-close", "閉じる").on_click(cx.listener(
                        |app, _, _, cx| {
                            app.error = None;
                            app.print_error = None;
                            cx.notify();
                        },
                    )),
                ),
        )
    }

    /// 外での変更の通知の帯。
    fn external_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.watcher.state();
        let t = state.message()?;
        Some(
            notice::message(notice::Kind::Warn, t)
                .children(state.can_reload().then(|| {
                    notice::action("external-reload", autosave::RELOAD, APP)
                        .on_click(cx.listener(|app, _, window, cx| app.reload(window, cx)))
                }))
                .children(autosave::can_overwrite(state, self.panels.reader).then(|| {
                    notice::action("external-overwrite", autosave::OVERWRITE, APP)
                        .on_click(cx.listener(|app, _, window, cx| app.overwrite(window, cx)))
                }))
                .child(
                    notice::action("external-save-as", autosave::SAVE_AS, APP)
                        .on_click(cx.listener(|app, _, window, cx| app.save_as(false, window, cx))),
                ),
        )
    }

    /// 状態の帯: ページ番号・表示の形・知らせ・拡大率。
    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> Div {
        let State::Ready(v) = &self.state else {
            return shell::status_bar();
        };
        let mut bar = menu_bar(shell::status_bar());
        // 閲覧モードは道具バーが無いので、一覧の開閉はここに置く。
        if self.panels.reader {
            bar = bar.child(
                shell::icon_button(
                    "toggle-left",
                    icon::PANEL_LEFT,
                    "ページ一覧・しおり",
                    self.panels.left_visible(),
                    APP,
                )
                .on_click(cx.listener(|app, _, _, cx| app.toggle_side(true, cx))),
            );
        }
        bar = bar.child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .child("ページ")
                .child(
                    self.text_box(Field::Page, v.current + 1, cx)
                        .w(px(48.))
                        .h(px(22.)),
                )
                .child(format!("/ {}", v.page_count())),
        );
        let status = match (self.annot.status, self.changed()) {
            (Some(t), _) => t,
            (None, true) if MAC => "未保存の変更があります（⌘S で保存）",
            (None, true) => "未保存の変更があります（Ctrl+S で保存）",
            _ => "",
        };
        let link = |id: &'static str, label: &'static str| {
            button(id, label)
                .px(px(7.))
                .rounded(px(5.))
                .hover(|s| s.bg(theme::HOVER))
                .child(text(label, 12., theme::TEXT_MUTED))
        };
        if crate::signature_ui::verify::is_signed(&self.signatures) {
            let color = if crate::signature_ui::verify::has_problem(&self.signatures) {
                theme::WARN
            } else {
                theme::OK
            };
            bar = bar.child(
                button("signed-badge", "署名あり")
                    .debug_selector(|| "signed-badge".into())
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(5.))
                    .px(px(5.))
                    .rounded(px(5.))
                    .hover(|s| s.bg(theme::HOVER))
                    .child(icon::icon(icon::SHIELD, 14., color))
                    .child(text("署名あり", 12., color))
                    // 押すと右の欄に署名の確かめた結果を出す。
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.panels.right = true;
                        cx.notify();
                    })),
            );
        }
        // 閲覧モードの切り替えは上の帯にある。
        bar.children((!self.panels.reader).then(|| self.view_modes(cx)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .child(div().min_w_0().truncate().child(status))
                    .children(
                        self.merged
                            .clone()
                            .filter(|_| status == crate::merge_dialog::MERGED_TEXT)
                            .map(|path| {
                                link("open-merged", "開く")
                                    .debug_selector(|| "open-merged".into())
                                    .on_click(move |_, _, cx| {
                                        crate::open_window(Some(path.clone()), cx);
                                    })
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        link("fit-w", "幅に合わせる").on_click(cx.listener(|app, _, _, cx| {
                            app.with_viewer(cx, |v, p| v.fit_width(p.0));
                        })),
                    )
                    .child(link("fit-p", "ページに合わせる").on_click(cx.listener(
                        |app, _, _, cx| {
                            app.with_viewer(cx, |v, p| v.fit_page(p.0, p.1));
                        },
                    )))
                    .child(
                        shell::zoom_button("zoom-out", icon::MINUS, "縮小", APP).on_click(
                            cx.listener(|app, _, _, cx| {
                                app.with_viewer(cx, |v, _| v.set_zoom(zoom_out(v.zoom)));
                            }),
                        ),
                    )
                    .child(
                        button(
                            "zoom-reset",
                            format!("100% にする（{:.0}%）", v.zoom * 100.0),
                        )
                        .rounded(px(5.))
                        .hover(|s| s.bg(theme::HOVER))
                        .w(px(46.))
                        .flex()
                        .justify_center()
                        .tooltip(shell::tip("100% にする"))
                        .child(text(
                            format!("{:.0}%", v.zoom * 100.0),
                            12.,
                            theme::TEXT_MUTED,
                        ))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.with_viewer(cx, |v, _| v.set_zoom(1.0));
                        })),
                    )
                    .child(
                        shell::zoom_button("zoom-in", icon::PLUS, "拡大", APP).on_click(
                            cx.listener(|app, _, _, cx| {
                                app.with_viewer(cx, |v, _| v.set_zoom(zoom_in(v.zoom)));
                            }),
                        ),
                    ),
            )
    }

    /// 道具を選ぶ。`None` は選択に戻る。同じ道具をもう一度押すと外す。
    pub(crate) fn pick_tool(&mut self, t: Option<Tool>, cx: &mut Context<Self>) {
        if self.text_keep(cx) {
            return;
        }
        self.text_off();
        self.tool_tab = ToolTab::Annot;
        self.annot.tool = t.and_then(|t| annotate_ui::toggle(self.annot.tool, t));
        // 描く道具に切り替えたら、前の注釈の設定を右に残さない。
        if self.annot.tool.is_some() && self.prop_commit() {
            self.annot.selected = None;
        }
        cx.notify();
    }
}

/// 失敗の帯に出す文。保存などの失敗を、前の印刷の失敗より先に出す（印刷は始めるときに両方消す）。
fn bar_text<'a>(error: Option<&'a str>, print_error: Option<&'a str>) -> Option<&'a str> {
    error.or(print_error)
}

#[cfg(test)]
mod bar_tests {
    #[test]
    fn a_new_save_failure_is_not_hidden_by_an_old_print_failure() {
        assert_eq!(super::bar_text(Some("save"), Some("print")), Some("save"));
        assert_eq!(super::bar_text(None, Some("print")), Some("print"));
    }
}
