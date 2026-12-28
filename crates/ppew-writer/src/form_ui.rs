//! 入力欄の記入の右の欄。決まり（欄の見つけ方・書き方）は `ppew_wml` の `form_fill`。
// mutants: untested — GPUI の配線（決まりは ppew_wml、流れは window_tests）

use gpui::{Context, prelude::*};
use ppew_ui::{button, panel, side};

use crate::WriterApp;
use crate::screen::APP;
use crate::sections_ui::PromptKind;
use crate::ui_layout::SideTab;

const NONE_FOUND: &str = "この文書には、ここで記入できる入力欄がありません";

impl WriterApp {
    pub(crate) fn open_fields(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_mut() else { return };
        if o.input.editor().form_fields().is_empty() {
            o.input.notice = Some(NONE_FOUND.into());
        } else if self.side.is_none() {
            self.side = Some(SideTab::Para);
            self.save_panels();
        }
        cx.notify();
    }

    /// 欄のある文書だけに出す。
    pub(crate) fn fields_section(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let o = self.open.as_ref().filter(|_| !self.reader.on)?;
        let fields = o.input.editor().form_fields();
        if fields.is_empty() {
            return None;
        }
        let mut section = side::section("入力欄");
        for (i, f) in fields.iter().enumerate() {
            let name = if f.label.is_empty() {
                format!("欄 {}", i + 1)
            } else {
                f.label.clone()
            };
            let text: String = f.text.chars().take(40).collect();
            section = section.child(panel::hint(format!("{name}: {text}")));
            section = if f.fixed {
                section.child(panel::hint("まだ書き換えられない欄"))
            } else {
                section.child(button::normal(("field", i), "書き換える", APP).on_click(
                    cx.listener(move |v, _, _, cx| v.open_prompt(PromptKind::Field(i), cx)),
                ))
            };
        }
        Some(section)
    }
}
