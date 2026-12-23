//! 中央の右クリックメニュー。
// mutants: untested — GPUI の要素の組み立て（項目の動きは flow_tests で確かめる）

use gpui::{Context, Deferred, anchored, deferred, prelude::*, px};
use ppew_ui::menu::{menu, menu_row, menu_row_off, menu_sep};

use super::Menu;
use crate::viewer::menus::CanvasCmd;
use crate::viewer::{Phase, Viewer};
use ppew_slides::selection_transform::{ZOrder, z_order_ops};

impl Viewer {
    pub(super) fn context_menu_view(&self, cx: &mut Context<Self>) -> Option<Deferred> {
        if self.menu != Some(Menu::Context) || self.reading() {
            return None;
        }
        let Phase::Ready(doc) = &self.phase else {
            return None;
        };
        let key = |k: &str| {
            if cfg!(target_os = "macos") {
                format!("⌘{k}")
            } else {
                format!("Ctrl+{k}")
            }
        };
        let paste_off = (!self.context.can_paste).then_some("コピーしたものがありません");
        let paste = (CanvasCmd::Paste, "貼り付け", key("V"), paste_off);
        // `None` は区切り線。
        let rows = if let Some(ed) = &doc.text {
            let off = (!ed.has_selection()).then_some("文字を選んでいません");
            vec![
                Some((CanvasCmd::Cut, "切り取り", key("X"), off)),
                Some((CanvasCmd::Copy, "コピー", key("C"), off)),
                Some(paste),
                None,
                Some((CanvasCmd::SelectAll, "すべて選択", key("A"), None)),
            ]
        } else if !doc.selection.is_empty() {
            let mut rows = vec![
                Some((CanvasCmd::Cut, "切り取り", key("X"), None)),
                Some((CanvasCmd::Copy, "コピー", key("C"), None)),
                Some(paste),
                Some((CanvasCmd::Duplicate, "複製", key("D"), None)),
                Some((CanvasCmd::Delete, "削除", "Delete".into(), None)),
                None,
            ];
            for (to, label) in [
                (ZOrder::Front, "最前面へ移動"),
                (ZOrder::Forward, "前面へ移動"),
                (ZOrder::Backward, "背面へ移動"),
                (ZOrder::Back, "最背面へ移動"),
            ] {
                let stuck = doc.slide().is_none_or(|s| {
                    z_order_ops(doc.current, &s.shapes, &doc.selection.shapes, to)
                        .0
                        .is_empty()
                });
                let off = stuck.then_some(match to {
                    ZOrder::Front | ZOrder::Forward => "これより前面へは動かせません",
                    ZOrder::Backward | ZOrder::Back => "これより背面へは動かせません",
                });
                rows.push(Some((CanvasCmd::Order(to), label, String::new(), off)));
            }
            if self.selected_text_target().is_some() {
                rows.push(None);
                rows.push(Some((
                    CanvasCmd::EditText,
                    "文字を編集",
                    "Enter".into(),
                    None,
                )));
            }
            rows
        } else {
            vec![
                Some(paste),
                Some((
                    CanvasCmd::TextBox,
                    "テキストボックスを追加",
                    String::new(),
                    None,
                )),
                None,
                Some((CanvasCmd::NewSlide, "スライドを追加", String::new(), None)),
            ]
        };
        let close = cx.listener(|v: &mut Self, _: &(), w, cx| v.close_menu(w, cx));
        let mut m = menu(&self.over, 260., close);
        for row in rows {
            let Some((cmd, label, note, off)) = row else {
                m = m.child(menu_sep());
                continue;
            };
            m = match off {
                Some(why) => m.child(menu_row_off(label, why)),
                None => m.child(
                    menu_row(label, label, note)
                        .on_click(cx.listener(move |v, _, w, cx| v.run_canvas_cmd(cmd, w, cx))),
                ),
            };
        }
        Some(
            deferred(
                anchored()
                    .position(self.context.at)
                    .snap_to_window_with_margin(px(8.))
                    .child(m),
            )
            .with_priority(3),
        )
    }
}
