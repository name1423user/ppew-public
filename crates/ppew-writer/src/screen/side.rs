//! 右の欄（「段落」と「ページ」）。道具バーにある操作はここに置かない。
// mutants: untested — GPUI の要素の組み立て（決まりは text_input・sections_ui でテスト済み）

use gpui::{ClickEvent, Context, div, prelude::*, px};
use ppew_ui::menu::{menu, menu_anchor, menu_bar, menu_row};
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::{button, icon, side, theme};

use super::{APP, Menu};
use crate::command_palette::Command;
use crate::sections_ui::{self, PageCmd, PromptKind};
use crate::styles_ui;
use crate::text_input::{PARA_ITEMS, Para};
use crate::toolbar_state::Val;
use crate::ui_layout::SideTab;
use crate::{WriterApp, value_ui};

/// 二つ・三つ並ぶ小さなボタンの折り返しの行。
fn wrap_row() -> gpui::Div {
    div().flex().flex_wrap().gap(px(6.))
}

fn small(id: (&'static str, usize), label: &'static str) -> gpui::Stateful<gpui::Div> {
    ppew_ui::button::normal(id, label, APP)
}

fn mm(twip: u32) -> String {
    value_ui::mm(twip.into())
}

impl WriterApp {
    pub(super) fn side_panel(&self, tab: SideTab, cx: &mut Context<Self>) -> gpui::Div {
        let go = |to: SideTab| {
            cx.listener(move |v: &mut Self, _: &ClickEvent, _, cx| {
                v.side = Some(to);
                v.save_panels();
                cx.notify();
            })
        };
        let head = side::tabs()
            .child(
                side::tab("tab-para", "段落", tab == SideTab::Para, APP)
                    .on_click(go(SideTab::Para)),
            )
            .child(
                side::tab("tab-page", "ページ", tab == SideTab::Page, APP)
                    .on_click(go(SideTab::Page)),
            )
            .child(spacer())
            .child(
                shell::icon_button("side-close", icon::CLOSE, "右の欄を閉じる", false, APP)
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.side = None;
                        v.save_panels();
                        cx.notify();
                    })),
            );
        let body = div()
            .id("side-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(self.preflight_section(cx))
            .children(self.linked_section(cx))
            .children(self.tidy_section(cx))
            .children(self.fields_section(cx))
            .children(match tab {
                SideTab::Para => self.para_sections(cx),
                SideTab::Page => self.page_sections(cx),
            });
        menu_bar(side::panel()).h_full().child(head).child(body)
    }

    /// 段落の書式の1つのボタンを押す。
    fn para_pick(
        &self,
        i: usize,
        label: &'static str,
        on: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        side::pick_item(("para", i), label, on, APP).on_click(cx.listener(move |v, _, w, cx| {
            v.run_command(Command::Para(i), w, cx);
        }))
    }

    /// 数値の欄（押すと入力の帯を開く。`i` は `VALUE_ITEMS` の番号）。
    pub(super) fn value_drop(
        &self,
        i: usize,
        shown: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let name = crate::command_palette::VALUE_ITEMS
            .get(i)
            .map_or("数値", |v| v.trim_end_matches("を数値で指定"));
        side::drop(("num", i), name, shown, APP).on_click(cx.listener(move |v, _, w, cx| {
            // 入力の帯に文字が届くように焦点を戻す。
            v.close_menu(w, cx);
            v.run_command(Command::Value(i), w, cx);
        }))
    }

    fn para_sections(&self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let s = self.sel_state();
        let p = &s.para;
        let line = p.line.map(|l| l.0);
        let is = |i: usize| match PARA_ITEMS.get(i).map(|x| x.1) {
            Some(Para::Line(v)) => line == Some(v),
            Some(Para::Before(v)) => p.before == Some(v),
            Some(Para::After(v)) => p.after == Some(v),
            _ => false,
        };
        let mut lines = side::pick();
        for (i, label) in [(0, "1.0"), (1, "1.5"), (2, "2.0")] {
            lines = lines.child(self.para_pick(i, label, is(i), cx));
        }
        let before = side::pick()
            .child(self.para_pick(3, "0pt", is(3), cx))
            .child(self.para_pick(4, "12pt", is(4), cx));
        let after = side::pick()
            .child(self.para_pick(5, "0pt", is(5), cx))
            .child(self.para_pick(6, "12pt", is(6), cx));
        let first = p.first_line;
        let firsts = side::pick()
            .child(self.para_pick(11, "なし", first == Some(0), cx))
            .child(self.para_pick(10, "1字", first == Some(210), cx));
        let indent = side::pick()
            .child(self.para_pick(8, "浅く", false, cx))
            .child(self.para_pick(7, "深く", false, cx));
        let mut out = vec![
            side::section("段落")
                .child(side::row("行間", lines))
                .child(side::row(
                    "",
                    self.value_drop(0, value_ui::line_text(p), cx),
                ))
                .child(side::row("前の間", before))
                .child(side::row(
                    "",
                    self.value_drop(1, value_ui::gap_text(p.before), cx),
                ))
                .child(side::row("後の間", after))
                .child(side::row(
                    "",
                    self.value_drop(2, value_ui::gap_text(p.after), cx),
                ))
                .child(side::row("字下げ", indent))
                .child(side::row("1行目", firsts))
                .child(side::row(
                    "",
                    self.value_drop(
                        3,
                        format!("{} mm", value_ui::mm(first.unwrap_or(0).into())),
                        cx,
                    ),
                )),
        ];

        let effect = |i: usize, label: &'static str, on: bool, cx: &mut Context<Self>| {
            side::pick_item(("effect", i), label, on, APP)
                .on_click(cx.listener(move |v, _, w, cx| v.run_command(Command::Effect(i), w, cx)))
        };
        out.push(
            side::section("文字の飾り").child(
                side::pick()
                    .flex_none()
                    .child(effect(1, "取り消し線", s.strike, cx))
                    .child(effect(2, "上付き", s.sup, cx))
                    .child(effect(3, "下付き", s.sub, cx)),
            ),
        );

        let name = self.open.as_ref().and_then(|o| {
            let choices = styles_ui::choices(o.input.editor().document());
            match &s.style {
                Val::One(Some(id)) => choices
                    .iter()
                    .position(|c| &c.0 == id)
                    .map(|i| styles_ui::label(&choices, i)),
                _ => None,
            }
        });
        if let Some(name) = name {
            let mut defs = wrap_row();
            for (i, label) in ["太字", "斜体", "大きく", "小さく", "スタイルに反映"]
                .into_iter()
                .enumerate()
            {
                defs = defs.child(small(("style-def", i), label).on_click(
                    cx.listener(move |v, _, w, cx| v.run_command(Command::StyleDef(i), w, cx)),
                ));
            }
            out.push(
                side::section("スタイルの定義を変える")
                    .child(text(format!("対象: {name}"), 12., theme::TEXT_MUTED))
                    .child(defs)
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme::TEXT_MUTED)
                            .child("同じスタイルの段落すべてに効きます。"),
                    ),
            );
        }
        let new = styles_ui::DEF_ITEMS.len() - 1;
        out.push(side::section("新しいスタイル").child(
            small(("style-def", new), "この段落から作る…").on_click(
                cx.listener(move |v, _, w, cx| v.run_command(Command::StyleDef(new), w, cx)),
            ),
        ));
        out
    }

    /// ページ設定の切り替え1つ。
    fn page_pick(
        &self,
        i: usize,
        label: &'static str,
        on: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        side::pick_item(("page", i), label, on, APP).on_click(cx.listener(move |v, _, w, cx| {
            v.run_command(Command::Page(i), w, cx);
        }))
    }

    fn page_sections(&self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let Some(o) = self.open.as_ref() else {
            return vec![];
        };
        let doc = o.input.editor().document();
        let sec = sections_ui::clamp_section(doc, self.section);
        let Some(info) = sections_ui::info(doc, sec) else {
            let why = "このファイルにはページの設定がありません";
            return vec![side::section("ページ").child(text(why, 12., theme::TEXT_MUTED))];
        };
        let n = doc.sections.len();
        let mut out = vec![];
        if n > 1 {
            let go = |to: usize| {
                cx.listener(move |v: &mut Self, _: &ClickEvent, _, cx| {
                    v.section = to;
                    cx.notify();
                })
            };
            out.push(
                side::section("セクション").child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            shell::zoom_button("sec-prev", icon::LEFT, "前のセクション", APP)
                                .on_click(go(sec.saturating_sub(1))),
                        )
                        .child(text(format!("{} / {n}", sec + 1), 12., theme::TEXT))
                        .child(
                            shell::zoom_button("sec-next", icon::RIGHT, "次のセクション", APP)
                                .on_click(go((sec + 1).min(n - 1))),
                        ),
                ),
            );
        }
        // `sections_ui::ITEMS` の番号: 用紙 0〜3、余白 4〜6、向き 7、段組み 8〜10、区切り 11〜15、先頭だけ別 16、見開き 17。
        let mut papers = wrap_row();
        for (i, (name, _)) in sections_ui::PAPERS.into_iter().enumerate() {
            let on = info.paper == Some(i);
            papers = papers.child(
                button::button(("paper", i), name)
                    .aria_toggled(on.into())
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(28.))
                    .w(px(76.))
                    .rounded(px(5.))
                    .bg(if on { APP.tint } else { theme::BACKGROUND })
                    .hover(|s| s.bg(theme::HOVER))
                    .child(text(name, 12., if on { APP.accent } else { theme::TEXT }))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.run_command(Command::Page(i), w, cx);
                    })),
            );
        }
        let section = doc.sections.get(sec);
        let (w, h) = section
            .and_then(|s| s.page_size)
            .unwrap_or(ppew_wml::new_document::A4_TWIP);
        let margins = section
            .and_then(|s| s.margins)
            .unwrap_or(sections_ui::MARGINS[0].1);
        // 縦・横は、いまと違う方を押したときだけ切り替える。
        let orient = |i: usize, label: &'static str, on: bool, cx: &mut Context<Self>| {
            side::pick_item(("orient", i), label, on, APP).on_click(cx.listener(
                move |v, _, w, cx| {
                    if !on {
                        v.run_command(Command::Page(7), w, cx);
                    }
                },
            ))
        };
        out.push(
            side::section("紙")
                .child(papers)
                .child(side::row(
                    "幅×高さ",
                    self.value_drop(4, format!("{} × {} mm", mm(w), mm(h)), cx),
                ))
                .child(side::row(
                    "向き",
                    side::pick()
                        .child(orient(0, "縦", !info.landscape, cx))
                        .child(orient(1, "横", info.landscape, cx)),
                )),
        );

        let spread = |i: usize, label: &'static str, to: bool, cx: &mut Context<Self>| {
            side::pick_item(("spread", i), label, self.spread == to, APP).on_click(cx.listener(
                move |v, _, _, cx| {
                    v.spread = to;
                    v.follow = true;
                    cx.notify();
                },
            ))
        };
        let mut columns = side::pick();
        for (i, label) in [(8, "1段"), (9, "2段"), (10, "3段")] {
            let on = sections_ui::is_on(&info, sections_ui::ITEMS[i].1);
            columns = columns.child(self.page_pick(i, label, on, cx));
        }
        let break_name = info
            .break_kind
            .and_then(|i| sections_ui::BREAKS.get(i))
            .map_or("", |b| b.0);
        let break_menu = (self.menu == Some(Menu::Break)).then(|| {
            let close = cx.listener(|v: &mut Self, _: &(), w, cx| v.close_menu(w, cx));
            let mut m = menu(&self.over, 200., close);
            for (i, (name, _)) in sections_ui::BREAKS.iter().enumerate() {
                let on = info.break_kind == Some(i);
                m = m.child(
                    menu_row(("br", i), *name, if on { "✓" } else { "" }).on_click(
                        cx.listener(move |v, _, w, cx| v.pick(Command::Page(11 + i), w, cx)),
                    ),
                );
            }
            m
        });
        out.push(
            side::section("見せ方と段組み")
                .child(side::row(
                    "並べ方",
                    side::pick()
                        .child(spread(0, "1ページ", false, cx))
                        .child(spread(1, "見開き", true, cx)),
                ))
                .child(side::row("段組み", columns))
                .child(side::row(
                    "区切り",
                    menu_anchor(
                        side::drop("break", "区切り", break_name, APP)
                            .w(px(160.))
                            .on_click(cx.listener(|v, _, w, cx| v.toggle_menu(Menu::Break, w, cx))),
                        break_menu,
                    ),
                )),
        );

        let mut presets = side::pick();
        for (i, label) in [(4, "標準"), (5, "狭い"), (6, "広い")] {
            let on =
                matches!(sections_ui::ITEMS[i].1, PageCmd::Margins(m) if info.margins == Some(m));
            presets = presets.child(self.page_pick(i, label, on, cx));
        }
        let [top, right, bottom, left] = margins;
        out.push(
            side::section("余白")
                .child(side::row("大きさ", presets))
                .child(side::row(
                    "上下",
                    self.value_drop(5, format!("{} / {} mm", mm(top), mm(bottom)), cx),
                ))
                .child(side::row(
                    "左右",
                    self.value_drop(6, format!("{} / {} mm", mm(left), mm(right)), cx),
                ))
                .child(
                    side::toggle(
                        "mirror",
                        "見開きで左右対称（左がとじる側）",
                        info.mirror,
                        APP,
                    )
                    .on_click(cx.listener(|v, _, w, cx| v.run_command(Command::Page(17), w, cx))),
                ),
        );

        let edit = |i: usize, label: &'static str, kind: PromptKind, cx: &mut Context<Self>| {
            small(("hf", i), label).on_click(cx.listener(move |v, _, w, cx| {
                // 入力の帯に文字が届くように焦点を戻す。
                v.close_menu(w, cx);
                v.open_prompt(kind, cx);
            }))
        };
        let mut fields = wrap_row();
        for (i, label) in [
            (2, "上に番号"),
            (3, "上に総数"),
            (4, "下に番号"),
            (5, "下に総数"),
        ] {
            fields =
                fields.child(small(("field", i), label).on_click(
                    cx.listener(move |v, _, w, cx| v.run_command(Command::Field(i), w, cx)),
                ));
        }
        out.push(
            side::section("ヘッダーとフッター")
                .child(
                    wrap_row()
                        .child(edit(0, "ヘッダーを編集…", PromptKind::Header(sec), cx))
                        .child(edit(1, "フッターを編集…", PromptKind::Footer(sec), cx)),
                )
                .child(
                    side::toggle("title-pg", "先頭ページだけ別にする", info.title_pg, APP)
                        .on_click(
                            cx.listener(|v, _, w, cx| v.run_command(Command::Page(16), w, cx)),
                        ),
                )
                .child(text("ページ番号を入れる", 12., theme::TEXT_MUTED))
                .child(fields),
        );
        out
    }
}
