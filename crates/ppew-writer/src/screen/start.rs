//! 起動画面・⌘K の窓・題名の帯の文書名のメニュー。
// mutants: untested — GPUI の要素の組み立て（候補・並べ方は command_palette と ppew_ui::command_palette でテスト済み）

use ppew_ui::line_input::halves;
use std::path::Path;

use gpui::{Context, Deferred, FontWeight, div, prelude::*, px};
use ppew_ui::menu::{menu, menu_anchor, menu_scroll, menu_sep};
use ppew_ui::shell::text;
use ppew_ui::start::{recent_row, start_screen};
use ppew_ui::{button, command_palette as palette_ui, icon, theme};

use super::{APP, Menu};
use crate::command_palette::{self, Command};
use crate::{WriterApp, screen_text};

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(String::new, |n| {
        screen_text::short_name(&n.to_string_lossy())
    })
}

/// ⌘K の行のアイコン（分かる物だけ）。
fn glyph(c: Command) -> Option<&'static str> {
    use Command as C;
    Some(match c {
        C::Open => icon::OPEN,
        C::Save | C::SaveAs => icon::SAVE,
        C::ExportPdf | C::Print => icon::PDF,
        C::ExportPng => icon::IMAGE,
        C::Undo => icon::UNDO,
        C::Redo => icon::REDO,
        C::Bold => icon::BOLD,
        C::Italic => icon::ITALIC,
        C::Find | C::ReaderFind => icon::SEARCH,
        C::Replace => icon::REPLACE,
        C::InsertTable | C::Table(_) => icon::TABLE,
        C::InsertImage | C::Image(_) => icon::IMAGE,
        C::AddComment => icon::COMMENT,
        C::ToggleTracking => icon::HISTORY,
        C::ReaderMode => icon::EYE,
        C::PageSetup | C::Page(_) => icon::PAGES,
        _ => return None,
    })
}

impl WriterApp {
    /// 起動画面（ファイルなしで開いたとき）。
    pub(crate) fn start_view(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let new = button::primary("new", "新しく作る", APP)
            .on_click(cx.listener(|v, _, _, cx| v.new_here(cx)));
        let open = button::normal("open", "開く", APP)
            .on_click(cx.listener(|v, _, w, cx| v.prompt_open(w, cx)));
        let home = crate::home_dir();
        let now = ppew_ui::files::millis(std::time::SystemTime::now());
        // 保存していないまま残った書類を先に出す。
        let drafts = self.drafts.iter().enumerate().map(|(i, (p, at))| {
            let path = p.clone();
            let when = ppew_ui::versions::ago(now, *at);
            recent_row(("draft", i), "保存していない書類".to_string(), when, APP)
                .on_click(cx.listener(move |v, _, _, cx| v.open_path(path.clone(), cx)))
        });
        let mut rows: Vec<_> = drafts.collect();
        let recent = self
            .recent
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let dir = p.parent().unwrap_or(p);
                let place = dir.strip_prefix(&home).map_or_else(
                    |_| dir.display().to_string(),
                    |d| format!("~/{}", d.display()),
                );
                let path = p.clone();
                recent_row(("recent", i), file_name(p), place, APP)
                    .on_click(cx.listener(move |v, _, _, cx| v.open_path(path.clone(), cx)))
            })
            .collect::<Vec<_>>();
        rows.extend(recent);
        start_screen(&icon::WRITER_MARK, "PPEW Writer", new, open, rows)
    }

    /// 題名の帯の文書名。押すと新規・開く・最近使ったファイル・別名で保存。
    pub(super) fn file_menu(&self, name: String, cx: &mut Context<Self>) -> gpui::Div {
        let trigger = button::button("tb-file", format!("{name}（新規・開く・別名で保存）"))
            .flex()
            .items_center()
            .gap(px(5.))
            .min_w_0()
            .px(px(5.))
            .rounded(px(5.))
            .hover(|s| s.bg(theme::HOVER))
            .tooltip(ppew_ui::shell::tip("新規・開く・別名で保存"))
            .child(text(name, 13., theme::TEXT).font_weight(FontWeight::MEDIUM))
            .child(icon::icon(icon::DOWN, 12., theme::TEXT_MUTED))
            .on_click(cx.listener(|v, _, w, cx| v.toggle_menu(Menu::File, w, cx)));
        let list = (self.menu == Some(Menu::File)).then(|| {
            let close = cx.listener(|v: &mut Self, _: &(), w, cx| v.close_menu(w, cx));
            let mut m = menu(&self.over, 340., close)
                .child(self.command_row(("fl", 0), "新しい文書", false, Command::New, cx))
                .child(self.command_row(("fl", 1), "開く…", false, Command::Open, cx))
                .child(menu_sep())
                .child(
                    text("最近使ったファイル", 11., theme::TEXT_MUTED)
                        .px(px(10.))
                        .py(px(3.)),
                );
            let mut recent = menu_scroll("file-recent", 300.);
            for (i, p) in self.recent.iter().enumerate() {
                let path = p.clone();
                // 長い名前は「…」で切る（`menu_row` は切らない）。
                let row = button::button(("fr", i), file_name(p))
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
                    v.open_path(path.clone(), cx);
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
                .child(self.command_row(("fl", 3), "前の版をのぞく", false, Command::Versions, cx))
        });
        div().flex().min_w_0().child(menu_anchor(trigger, list))
    }

    /// コマンド検索（⌘K）の窓。文字は本文と同じ IME の経路で受ける（`line_input`）。
    pub(crate) fn palette_view(&self, cx: &mut Context<Self>) -> Option<Deferred> {
        let open = self.palette.as_ref()?;
        let ctx = self.ctx();
        let typed = open.input.text();
        let (before, after) = halves(&open.input, APP.tint);
        let mut input = ppew_ui::a11y::named(
            div().id("palette-input"),
            gpui::Role::TextInput,
            "機能を検索",
        )
        .aria_value(typed.to_string())
        .flex()
        .items_center()
        .whitespace_nowrap()
        .child(before)
        .child(div().flex_none().w(px(1.)).h(px(14.)).bg(theme::TEXT))
        .child(after);
        if typed.is_empty() {
            input = input.child(text(
                "機能を検索（例: 太字、行間、3ページ、朱）",
                13.,
                theme::TEXT_MUTED,
            ));
        }
        Some(palette_ui::window_view(
            &open.palette,
            &open.entries,
            APP,
            glyph,
            move |c| command_palette::available(c, &ctx).err(),
            input,
            |v: &mut Self, c, window, cx| {
                v.palette = None;
                v.run_command(c, window, cx);
                cx.notify();
            },
            |v: &mut Self, _, cx| {
                v.palette = None;
                cx.notify();
            },
            cx,
        ))
    }
}
