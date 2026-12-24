//! 出す前の点検（UX-02）の右の欄。見つける決まりは `ppew_wml::check`。
//! 一覧を出して、押した所へ移るだけ。文書は変えない。
// mutants: untested — GPUI の配線（決まりは ppew_wml::check、流れは window_tests）

use gpui::{Context, SharedString, prelude::*};
use ppew_ui::{button, panel, side};
use ppew_wml::check::{self, Finding, Place};
use ppew_wml::find_replace::Match;

use crate::WriterApp;
use crate::marks::Item;
use crate::screen::{APP, Menu};
use crate::ui_layout::SideTab;

pub const NOTHING: &str = "見直す物は見つかりませんでした";
const LIST_MAX: usize = 200;

pub struct Preflight {
    /// この PC の書体（開いた時に1回だけ数える）。
    pub(crate) fonts: Vec<String>,
    pub(crate) found: Vec<Finding>,
}

impl WriterApp {
    /// 欄を開いて調べる。開いていれば書体の一覧ごと調べ直す。
    pub(crate) fn open_preflight(&mut self, cx: &mut Context<Self>) {
        let fonts = cx.text_system().all_font_names();
        let Some(o) = self.open.as_mut() else { return };
        let found = check::check(o.input.editor().document(), o.save.package(), &fonts);
        o.preflight = Some(Preflight { fonts, found });
        if self.side.is_none() {
            self.side = Some(SideTab::Para);
            self.save_panels();
        }
        cx.notify();
    }

    fn preflight_go(&mut self, place: Place, cx: &mut Context<Self>) {
        match place {
            Place::Text { cell, from, to } => self.goto_match(Match { cell, from, to }, cx),
            Place::Comment(id) => {
                self.margin_open = true;
                self.menu = Some(Menu::Mark(Item::Comment(id)));
                self.follow_mark = true;
                self.focus_over = true;
            }
            Place::Document => {}
        }
        cx.notify();
    }

    pub(crate) fn preflight_section(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let o = self.open.as_ref().filter(|_| !self.reader.on)?;
        let p = o.preflight.as_ref()?;
        let mut section = side::section("出す前の点検");
        if p.found.is_empty() {
            section = section.child(panel::hint(NOTHING));
        }
        for (i, f) in p.found.iter().take(LIST_MAX).enumerate() {
            section = section.child(panel::hint(f.message.clone()));
            let place = f.place;
            if place != Place::Document {
                let id = SharedString::from(format!("preflight-go-{i}"));
                section = section.child(
                    button::normal(id, "そこへ", APP)
                        .on_click(cx.listener(move |v, _, _, cx| v.preflight_go(place, cx))),
                );
            }
        }
        if p.found.len() > LIST_MAX {
            section = section.child(panel::hint(format!("ほか {} 件", p.found.len() - LIST_MAX)));
        }
        Some(
            section
                .child(panel::hint("知らせるだけで、文書は変えません。"))
                .child(
                    button::normal("preflight-close", "閉じる", APP).on_click(cx.listener(
                        |v, _, _, cx| {
                            if let Some(o) = v.open.as_mut() {
                                o.preflight = None;
                            }
                            cx.notify();
                        },
                    )),
                ),
        )
    }
}
