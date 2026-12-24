//! UX-11「見出しを整える」の右の欄。決まり（見つけ方・当て方）は `ppew_wml::tidy_headings`。
// mutants: untested — GPUI の配線（決まりは ppew_wml::tidy_headings、流れは window_tests）

use gpui::{Context, SharedString, prelude::*};
use ppew_ui::{button, panel, side};
use ppew_wml::edit::Pos;
use ppew_wml::find_replace::Match;
use ppew_wml::tidy_headings::{self, Candidate, Level};

use crate::WriterApp;
use crate::command_palette::Command;
use crate::screen::APP;
use crate::ui_layout::SideTab;

pub const NONE_FOUND: &str = "見出しらしい行は見つかりませんでした";

pub struct Tidy {
    /// 調べたときの本文の版。変わったら位置が当てにならない。
    rev: u64,
    /// 候補と、選んだか。初めはどれも選ばない（黙って見出しにしない）。
    pub(crate) rows: Vec<(Candidate, bool)>,
    number: bool,
}

impl WriterApp {
    pub(crate) fn tidy_scan(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_mut() else { return };
        let found = tidy_headings::find(o.input.editor().document());
        if found.is_empty() {
            o.tidy = None;
            o.input.notice = Some(NONE_FOUND.into());
        } else {
            o.tidy = Some(Tidy {
                rev: o.input.rev,
                rows: found.into_iter().map(|c| (c, false)).collect(),
                number: false,
            });
            if self.side.is_none() {
                self.side = Some(SideTab::Para);
                self.save_panels();
            }
        }
        cx.notify();
    }

    fn tidy_change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Tidy)) {
        if let Some(t) = self.open.as_mut().and_then(|o| o.tidy.as_mut()) {
            f(t);
        }
        cx.notify();
    }

    /// 選んだ行をまとめて見出しにする（元に戻す1回で戻る）。
    pub(crate) fn tidy_apply(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_ref() else { return };
        let Some(t) = o.tidy.as_ref().filter(|t| t.rev == o.input.rev) else {
            return;
        };
        let picks: Vec<(usize, Level)> = t
            .rows
            .iter()
            .filter(|r| r.1)
            .map(|r| (r.0.block, r.0.level))
            .collect();
        let number = t.number;
        let mut done = false;
        self.act(cx, |t| {
            done = t.edit_document(|e| e.apply_headings(&picks, number).map(|_| ()));
        });
        // 残りを続けて選べるように調べ直す。
        if done {
            self.tidy_scan(cx);
        }
    }

    pub(crate) fn tidy_section(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let o = self.open.as_ref().filter(|_| !self.reader.on)?;
        let t = o.tidy.as_ref()?;
        let mut section = side::section("見出しを整える");
        if t.rev != o.input.rev {
            section = section.child(panel::hint("文書が変わりました。調べ直してください"));
        } else {
            for (i, (c, on)) in t.rows.iter().enumerate() {
                let block = c.block;
                let id = |what: &str| SharedString::from(format!("tidy-{what}-{i}"));
                section = section
                    .child(panel::hint(format!("{}（{}）", c.text, c.reason)))
                    .child(
                        side::pick()
                            .child(side::pick_item(("tidy-on", i), "選ぶ", *on, APP).on_click(
                                cx.listener(move |v, _, _, cx| {
                                    v.tidy_change(cx, |t| {
                                        if let Some(r) = t.rows.get_mut(i) {
                                            r.1 = !r.1;
                                        }
                                    });
                                }),
                            ))
                            .child(button::normal(id("level"), c.level.label(), APP).on_click(
                                cx.listener(move |v, _, _, cx| {
                                    v.tidy_change(cx, |t| {
                                        if let Some(r) = t.rows.get_mut(i) {
                                            r.0.level = r.0.level.next();
                                        }
                                    });
                                }),
                            ))
                            .child(button::normal(id("show"), "本文で見る", APP).on_click(
                                cx.listener(move |v, _, _, cx| {
                                    let at = Pos { block, offset: 0 };
                                    v.goto_match(
                                        Match {
                                            cell: None,
                                            from: at,
                                            to: at,
                                        },
                                        cx,
                                    );
                                    cx.notify();
                                }),
                            )),
                    );
            }
            section = section
                .child(side::pick().child(
                    side::pick_item(("tidy-number", 0usize), "番号も振る", t.number, APP).on_click(
                        cx.listener(|v, _, _, cx| v.tidy_change(cx, |t| t.number = !t.number)),
                    ),
                ))
                .child(
                    button::primary("tidy-apply", "選んだ行を見出しにする", APP)
                        .on_click(cx.listener(|v, _, _, cx| v.tidy_apply(cx))),
                );
        }
        Some(
            section
                .child(
                    button::normal("tidy-again", "調べ直す", APP)
                        .on_click(cx.listener(|v, _, _, cx| v.tidy_scan(cx))),
                )
                .child(
                    button::normal("tidy-toc", "目次を挿入", APP).on_click(cx.listener(
                        |v, _, w, cx| {
                            v.run_command(Command::InsertToc, w, cx);
                        },
                    )),
                )
                .child(
                    button::normal("tidy-close", "閉じる", APP).on_click(cx.listener(
                        |v, _, _, cx| {
                            if let Some(o) = v.open.as_mut() {
                                o.tidy = None;
                            }
                            cx.notify();
                        },
                    )),
                ),
        )
    }
}
