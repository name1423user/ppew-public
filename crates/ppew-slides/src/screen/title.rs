//! 題名の帯（文書名のメニュー・保存の状態・元に戻す・編集／閲覧）と状態の帯。
// mutants: untested — GPUI の要素の組み立て（使えるかどうかは command_palette でテスト済み）

use gpui::{ClickEvent, Context, FontWeight, MouseButton, div, prelude::*, px};
use ppew_slides::autosave::Status;
use ppew_slides::command_palette::Command;
use ppew_ui::button::button;
use ppew_ui::menu::{menu, menu_anchor, menu_bar, menu_scroll, menu_sep};
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::{icon, notice, theme};

use super::{APP, Menu};
use crate::viewer::{Doc, Phase, Viewer, file_name};

const MAC: bool = cfg!(target_os = "macos");

impl Viewer {
    /// 題名の帯。空いた所をつかむと窓が動き、2回押すと OS の設定どおりに広がる。
    pub(super) fn title_bar(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        // ボタンの上の操作は、帯（窓の移動・2回押し）に渡さない。
        let group = || {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        let mut bar = match &self.phase {
            Phase::Ready(doc) => {
                let menu = self
                    .file_menu(
                        if doc.draft.is_some() {
                            "無題".into()
                        } else {
                            file_name(&doc.path)
                        },
                        cx,
                    )
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                menu_bar(shell::title_bar_with(&icon::SLIDES_MARK, menu))
            }
            _ => menu_bar(shell::title_bar(&icon::SLIDES_MARK, "PPEW Slides")),
        };
        if let Phase::Ready(doc) = &self.phase {
            let status = doc.autosave.status();
            let (glyph, failed) = match status {
                Status::Saved => (icon::CHECK, false),
                Status::Dirty | Status::Saving => (icon::SAVING, false),
                Status::Failed => (icon::SAVE_FAILED, true),
                Status::NoOverwrite => (icon::LOCK, false),
            };
            // 保存の表示は押すと保存する。
            let state = button("tb-save", "いま保存する")
                .rounded(px(5.))
                .px(px(5.))
                .hover(|s| s.bg(theme::HOVER))
                .tooltip(shell::tip("いま保存する"))
                .child(shell::save_state(
                    if doc.draft.is_some() && !failed {
                        icon::SAVING
                    } else {
                        glyph
                    },
                    // 控えに書けていても、保存先はまだ無い。
                    if doc.draft.is_some() && !failed {
                        "まだ保存していません"
                    } else {
                        status.label()
                    },
                    failed,
                ))
                .on_click(cx.listener(|v, _, w, cx| v.run_command(Command::Save, w, cx)));
            bar = bar.child(group().child(state)).child(spacer());
            let reading = self.reading();
            let mut right = group();
            if !reading {
                let (undo, redo) = if MAC {
                    ("元に戻す（⌘Z）", "やり直す（⇧⌘Z）")
                } else {
                    ("元に戻す（Ctrl+Z）", "やり直す（Ctrl+Y）")
                };
                right = right
                    .child(
                        shell::icon_button("tb-undo", icon::UNDO, undo, false, APP).on_click(
                            cx.listener(|v, _, w, cx| v.run_command(Command::Undo, w, cx)),
                        ),
                    )
                    .child(
                        shell::icon_button("tb-redo", icon::REDO, redo, false, APP).on_click(
                            cx.listener(|v, _, w, cx| v.run_command(Command::Redo, w, cx)),
                        ),
                    );
            }
            let switch = |to: bool| {
                cx.listener(move |v: &mut Self, _: &ClickEvent, _, cx| {
                    if v.reading() != to {
                        v.toggle_reader(cx);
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
            .on_mouse_down(MouseButton::Left, cx.listener(|v, _, _, _| v.moving = true))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.moving = false),
            )
            .on_mouse_down_out(cx.listener(|v, _, _, _| v.moving = false))
            .on_mouse_move(cx.listener(|v, _, window, _| {
                if std::mem::take(&mut v.moving) {
                    window.start_window_move();
                }
            }))
            .on_click(|e, window, _| {
                if e.click_count() == 2 {
                    window.titlebar_double_click();
                }
            })
    }

    /// 文書名。押すと新規・開く・最近使ったファイル・別名で保存。
    fn file_menu(&self, name: String, cx: &mut Context<Self>) -> gpui::Div {
        // 長い長いファイル名は幅で切る。
        let trigger = button("tb-file", format!("{name}（新規・開く・別名で保存）"))
            .flex()
            .items_center()
            .gap(px(5.))
            .max_w(px(360.))
            .min_w_0()
            .px(px(5.))
            .rounded(px(5.))
            .hover(|s| s.bg(theme::HOVER))
            .tooltip(shell::tip("新規・開く・別名で保存"))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(name),
            )
            .child(icon::icon(icon::DOWN, 12., theme::TEXT_MUTED))
            .on_click(cx.listener(|v, _, w, cx| v.toggle_menu(Menu::File, w, cx)));
        let list = (self.menu == Some(Menu::File)).then(|| {
            let close = cx.listener(|v: &mut Self, _: &(), w, cx| v.close_menu(w, cx));
            let mut m = menu(&self.over, 340., close)
                .child(self.command_row(("fl", 0), "新しい資料…", false, Command::New, cx))
                .child(self.command_row(("fl", 1), "開く…", false, Command::Open, cx))
                .child(self.command_row(("fl", 9), "前の版をのぞく", false, Command::Versions, cx))
                .child(menu_sep())
                .child(
                    text("最近使ったファイル", 11., theme::TEXT_MUTED)
                        .px(px(10.))
                        .py(px(3.)),
                );
            let mut recent = menu_scroll("file-recent", 300.);
            for (i, p) in self.recent.iter().enumerate() {
                let path = p.clone();
                let row = button(("fr", i), file_name(p))
                    .flex_none()
                    .h(px(30.))
                    .px(px(9.))
                    .rounded(px(5.))
                    .hover(|s| s.bg(theme::HOVER))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .line_height(px(28.))
                            .child(file_name(p)),
                    );
                recent = recent.child(row.on_click(cx.listener(move |v, _, w, cx| {
                    v.close_menu(w, cx);
                    v.open_from_menu(path.clone(), w, cx);
                })));
            }
            if self.recent.is_empty() {
                recent = recent.child(
                    text("まだありません", 12., theme::TEXT_MUTED)
                        .px(px(10.))
                        .py(px(5.)),
                );
            }
            m = m.child(recent).child(menu_sep());
            m.child(self.command_row(("fl", 2), "別の名前で保存…", false, Command::SaveAs, cx))
                .child(self.command_row(("fl", 4), "印刷", false, Command::Print, cx))
        });
        div().flex().min_w_0().child(menu_anchor(trigger, list))
    }

    /// 状態の帯: 何枚目か・ノート・拡大率。
    pub(super) fn status_bar(&self, doc: &Doc, cx: &mut Context<Self>) -> gpui::Div {
        let count = doc.slides.len();
        let at = if count == 0 { 0 } else { doc.current + 1 };
        let mut bar = menu_bar(shell::status_bar()).child(format!("スライド {at} / {count}"));
        // 無いフォントは紙に重ねず、ここに出す（出し続ける知らせなので）。
        if let Some(missing) = doc.missing.text() {
            bar = bar.child(
                div()
                    .id("missing-fonts")
                    .debug_selector(|| "missing-fonts".into())
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(px(5.))
                    .child(icon::icon(icon::WARNING, 13., theme::WARN))
                    .child(div().min_w_0().truncate().child(missing))
                    .child(
                        notice::close_button("missing-fonts-close", "閉じる").on_click(
                            cx.listener(|v, _, _, cx| {
                                if let Phase::Ready(doc) = &mut v.phase {
                                    doc.missing.dismiss();
                                    cx.notify();
                                }
                            }),
                        ),
                    ),
            );
        }
        // 閲覧モードの拡大率は閲覧の帯にある。
        if self.reading() {
            return bar;
        }
        let on = self.notes.shown(self.mode);
        bar = bar.child(
            button("status-notes", "ノート")
                .aria_toggled(on.into())
                .flex()
                .items_center()
                .h(px(22.))
                .px(px(7.))
                .gap(px(5.))
                .rounded(px(5.))
                .when(on, |b| b.bg(APP.tint))
                .hover(|s| s.bg(theme::HOVER))
                .child(icon::icon(
                    icon::NOTE,
                    13.,
                    if on { APP.accent } else { theme::TEXT_MUTED },
                ))
                .child(text(
                    "ノート",
                    12.,
                    if on { APP.accent } else { theme::TEXT_MUTED },
                ))
                .on_click(cx.listener(|v, _, _, cx| v.toggle_notes(cx))),
        );
        let pct = (self.zoom * 100.0).round();
        bar.child(spacer()).child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(2.))
                .child(
                    shell::zoom_button("zoom-out", icon::MINUS, "縮小", APP).on_click(
                        cx.listener(|v, _, w, cx| v.run_command(Command::Zoom(false), w, cx)),
                    ),
                )
                .child(
                    button("zoom-fit", format!("画面に合わせる（{pct}%）"))
                        .rounded(px(5.))
                        .hover(|s| s.bg(theme::HOVER))
                        .w(px(46.))
                        .flex()
                        .justify_center()
                        .tooltip(shell::tip("画面に合わせる"))
                        .child(text(format!("{pct}%"), 12., theme::TEXT_MUTED))
                        .on_click(
                            cx.listener(|v, _, w, cx| v.run_command(Command::ZoomFit, w, cx)),
                        ),
                )
                .child(
                    shell::zoom_button("zoom-in", icon::PLUS, "拡大", APP).on_click(
                        cx.listener(|v, _, w, cx| v.run_command(Command::Zoom(true), w, cx)),
                    ),
                ),
        )
    }
}
