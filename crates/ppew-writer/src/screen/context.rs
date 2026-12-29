//! 本文の右クリックのメニュー。並べるのは、押した所で実際に動く既存の操作だけ。
// mutants: untested — GPUI の要素の組み立て（窓のテストで確かめる）

use gpui::{AnyElement, Context, Window, anchored, deferred, prelude::*, px};
use ppew_ui::menu::{menu, menu_row, menu_row_off, menu_scroll, menu_sep};

use super::Menu;
use crate::command_palette::Command;
use crate::{WriterApp, image_ui, table_ui};

impl WriterApp {
    pub(super) fn context_menu_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let Some(Menu::Context(at)) = self.menu else {
            return None;
        };
        let input = &self.open.as_ref()?.input;
        let mut rows: Vec<AnyElement> = vec![];
        if let Some(url) = self.context_link.clone() {
            rows.push(
                menu_row("cx-link", "リンクを開く", "")
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.close_menu(w, cx);
                        ppew_ui::link::confirm_open(&url, w, cx);
                    }))
                    .into_any_element(),
            );
            rows.push(menu_sep().into_any_element());
        }
        let mut items: Vec<Option<(&'static str, Command)>> = vec![];
        if self.reader.on {
            items.extend([
                Some(("文書内を検索", Command::ReaderFind)),
                Some(("閲覧モードを終了", Command::ReaderMode)),
            ]);
        } else {
            items.extend([
                Some(("切り取り", Command::Cut)),
                Some(("コピー", Command::Copy)),
                Some(("貼り付け", Command::Paste)),
                Some(("文字だけ貼り付け", Command::PasteText)),
                Some(("すべて選択", Command::SelectAll)),
            ]);
            if input.has_selection() {
                items.extend([
                    None,
                    Some(("太字", Command::Bold)),
                    Some(("斜体", Command::Italic)),
                    Some(("下線", Command::Effect(0))),
                    Some(("コメントを追加", Command::AddComment)),
                ]);
            }
            if self.has_link() {
                items.extend([None, Some(("リンクを解除", Command::Unlink))]);
            }
            if self.table_target().is_some() {
                items.push(None);
                // 先頭の7つが行と列の追加・削除と表の削除。
                items.extend(
                    table_ui::ITEMS
                        .iter()
                        .enumerate()
                        .take(7)
                        .map(|(i, (name, _))| Some((*name, Command::Table(i)))),
                );
            }
            if self.image_target().is_some() {
                items.push(None);
                items.extend(
                    image_ui::ITEMS
                        .iter()
                        .enumerate()
                        .map(|(i, (name, _))| Some((*name, Command::Image(i)))),
                );
            }
            if self.picture_target().is_some() {
                if self.image_target().is_none() {
                    items.push(None);
                }
                items.push(Some(("画像を削除", Command::DeleteImage)));
            }
        }
        for (i, item) in items.into_iter().enumerate() {
            rows.push(match item {
                None => menu_sep().into_any_element(),
                // 縦書きは読むだけ。
                Some((label, c))
                    if input.is_vertical()
                        && !self.reader.on
                        && !matches!(c, Command::Copy | Command::SelectAll) =>
                {
                    menu_row_off(label, "縦書きは編集できません").into_any_element()
                }
                Some((label, c)) => self.command_row(("cx", i), label, false, c, cx),
            });
        }
        let close = cx.listener(|v: &mut Self, _: &(), w, cx| v.close_menu(w, cx));
        let max_h = f32::from(window.viewport_size().height) - 32.0;
        let list = menu_scroll("cx-list", max_h).children(rows);
        Some(
            deferred(
                anchored()
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu(&self.over, 260., close).child(list)),
            )
            .with_priority(3),
        )
    }
}
