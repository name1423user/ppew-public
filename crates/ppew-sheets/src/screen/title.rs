//! 題名の帯（文書名のメニュー・保存の状態・元に戻す・編集／閲覧）。
// mutants: untested — GPUI の要素の組み立て（使えるかどうかは command_palette でテスト済み）

use std::path::Path;

use gpui::{ClickEvent, Context, FontWeight, MouseButton, div, prelude::*, px};
use ppew_ui::button::button;
use ppew_ui::menu::{menu, menu_anchor, menu_bar, menu_row, menu_scroll, menu_sep};
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::{icon, theme};

use super::{APP, Menu};
use crate::autosave::{self, Status};
use crate::command_palette::Command;
use crate::{Phase, SheetsApp, recent};

const MAC: bool = cfg!(target_os = "macos");

fn file_name(p: &Path) -> String {
    p.file_name()
        .map_or_else(|| p.to_string_lossy(), |n| n.to_string_lossy())
        .into_owned()
}

impl SheetsApp {
    /// 題名の帯。空いた所をつかむと窓が動き、2回押すと OS の設定どおりに広がる。
    pub(crate) fn title_bar(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        // ボタンの上の操作は、帯（窓の移動・2回押し）に渡さない。
        let group = || {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        let Phase::Ready(b) = &self.phase else {
            return self.movable(shell::title_bar(&icon::SHEETS_MARK, "PPEW Sheets"), cx);
        };
        let name = b
            .file
            .as_ref()
            .map_or_else(|| autosave::UNTITLED.to_string(), |f| file_name(&f.path));
        let file = self
            .file_menu(name, cx)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let mut bar = menu_bar(shell::title_bar_with(&icon::SHEETS_MARK, file));
        let status = match &b.file {
            Some(f) => Some(f.autosave.status()),
            None => b.saving_new.then_some(Status::Saving),
        };
        if let Some(status) = status {
            let glyph = match status {
                Status::Saved => icon::CHECK,
                Status::Dirty | Status::Saving => icon::SAVING,
                Status::Failed => icon::SAVE_FAILED,
                Status::NoOverwrite => icon::LOCK,
            };
            // 保存の表示は押すと保存する。
            let state = button("tb-save", "いま保存する")
                .rounded(px(5.))
                .px(px(5.))
                .hover(|s| s.bg(theme::HOVER))
                .tooltip(shell::tip("いま保存する"))
                .child(shell::save_state(
                    glyph,
                    status.label(),
                    status == Status::Failed,
                ))
                .on_click(cx.listener(|v, _, w, cx| v.run_command(Command::Save, w, cx)));
            bar = bar.child(group().child(state));
        }
        bar = bar.child(spacer());
        let reading = b.reader;
        let mut right = group();
        if !reading {
            let (undo, redo) = if MAC {
                ("元に戻す（⌘Z）", "やり直す（⇧⌘Z）")
            } else {
                ("元に戻す（Ctrl+Z）", "やり直す（Ctrl+Y）")
            };
            right = right
                .child(
                    shell::icon_button("tb-undo", icon::UNDO, undo, false, APP)
                        .on_click(cx.listener(|v, _, w, cx| v.run_command(Command::Undo, w, cx))),
                )
                .child(
                    shell::icon_button("tb-redo", icon::REDO, redo, false, APP)
                        .on_click(cx.listener(|v, _, w, cx| v.run_command(Command::Redo, w, cx))),
                );
        }
        let switch = |to: bool| {
            cx.listener(move |v: &mut Self, _: &ClickEvent, w, cx| {
                if matches!(&v.phase, Phase::Ready(b) if b.reader != to) {
                    v.toggle_reader(w, cx);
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
        self.movable(bar, cx)
    }

    fn movable(&self, bar: gpui::Div, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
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
                .child(self.command_row(("fl", 0), "新しい表", Command::NewBook, cx))
                .child(self.command_row(("fl", 1), "開く…", Command::Open, cx))
                .child(menu_sep())
                .child(
                    text("最近使ったファイル", 11., theme::TEXT_MUTED)
                        .px(px(10.))
                        .py(px(3.)),
                );
            let mut list = menu_scroll("file-recent", 300.);
            for (i, p) in self.recent.iter().enumerate() {
                let path = p.clone();
                list = list.child(menu_row(("fr", i), file_name(p), "").on_click(cx.listener(
                    move |v, _, w, cx| {
                        v.close_menu(w, cx);
                        v.open(path.clone(), w, cx);
                    },
                )));
            }
            if self.recent.is_empty() {
                list = list.child(
                    text("まだありません", 12., theme::TEXT_MUTED)
                        .px(px(10.))
                        .py(px(5.)),
                );
            }
            m = m.child(list).child(menu_sep());
            m.child(self.command_row(("fl", 2), "別の名前で保存…", Command::SaveAs, cx))
                .child(self.command_row(("fl", 4), "印刷", Command::Print, cx))
                .child(self.command_row(("fl", 3), "前の版をのぞく…", Command::Versions, cx))
        });
        div().flex().min_w_0().child(menu_anchor(trigger, list))
    }

    /// 文書名のメニューを開くときに、最近の一覧を読み直す。
    pub(super) fn reload_recent(&mut self) {
        self.recent = recent::load();
    }
}
