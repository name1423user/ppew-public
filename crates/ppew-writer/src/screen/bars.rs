//! 道具バーの下の帯（検索と置換・文字の入力・閲覧）。
// mutants: untested — GPUI の要素の組み立て（決まりは find_replace・sections_ui でテスト済み）

use gpui::{Context, ElementId, Stateful, Window, div, prelude::*, px};
use ppew_ui::line_input::LineInput;
use ppew_ui::menu::menu_bar;
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::{button, icon, side, theme};

use super::APP;
use crate::WriterApp;
use crate::command_palette::Command;

/// 帯の地。幅が足りなければ折り返す。
pub(super) fn strip() -> gpui::Div {
    menu_bar(div())
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .min_h(px(42.))
        .px(px(10.))
        .py(px(6.))
        .gap(px(6.))
        .bg(theme::PANEL)
        .border_b_1()
        .border_color(theme::BORDER)
        .text_size(px(12.))
}

/// 文字を入れる1行の欄（キャレット付き）。
pub(super) fn line_box(
    id: impl Into<ElementId>,
    input: &LineInput,
    active: bool,
    w: f32,
    hint: &'static str,
) -> Stateful<gpui::Div> {
    let text = input.text();
    let (before, after) = text.split_at(input.cursor().min(text.len()));
    let mut b = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .w(px(w))
        .h(px(28.))
        .px(px(8.))
        .overflow_hidden()
        .whitespace_nowrap()
        .rounded(px(5.))
        .border_1()
        .border_color(if active { APP.accent } else { theme::BORDER })
        .bg(theme::BACKGROUND)
        .cursor_text()
        .child(before.to_string());
    if active {
        b = b.child(div().flex_none().w(px(1.)).h(px(14.)).bg(theme::TEXT));
    }
    b = b.child(after.to_string());
    if text.is_empty() {
        b = b.child(div().text_color(theme::TEXT_MUTED).child(hint));
    }
    b
}

impl WriterApp {
    /// 帯のボタン。押したら文字の入力を受ける焦点へ戻す。
    fn bar_button(
        &self,
        b: Stateful<gpui::Div>,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<gpui::Div> {
        b.on_click(cx.listener(move |v, _, w, cx| {
            w.focus(&v.focus, cx);
            f(v, w, cx);
            cx.notify();
        }))
    }

    /// 検索の帯の欄を押したら、文字の入力をその欄へ向ける。
    fn focus_field(
        &self,
        replace: bool,
        cx: &mut Context<Self>,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |v, _: &gpui::ClickEvent, w, cx| {
            if let Some(b) = v.find.as_mut() {
                b.active = true;
                b.on_replace = replace;
                w.focus(&v.focus, cx);
                cx.notify();
            }
        })
    }

    /// 検索・置換の帯。
    pub(super) fn find_bar_view(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let bar = self.find.as_ref()?;
        let mut row = strip()
            .child(icon::icon(icon::SEARCH, 16., theme::TEXT_MUTED))
            .child(
                line_box(
                    "fb-find",
                    &bar.find,
                    bar.active && !bar.on_replace,
                    200.,
                    "検索",
                )
                .on_click(self.focus_field(false, cx)),
            )
            .child(text(bar.status(), 11., theme::TEXT_MUTED).min_w(px(72.)));
        for (i, glyph, name, forward) in [
            (0usize, icon::UP, "前へ（⇧Enter）", false),
            (1, icon::DOWN, "次へ（Enter）", true),
        ] {
            row = row.child(self.bar_button(
                shell::icon_button(("fb-step", i), glyph, name, false, APP),
                cx,
                move |v, _, cx| v.find_step(forward, cx),
            ));
        }
        let toggles = [
            ("大/小を区別", bar.opts.case_sensitive),
            ("単語のみ", bar.opts.whole_word),
            ("太字のみ", bar.opts.bold.is_some()),
            ("斜体のみ", bar.opts.italic.is_some()),
        ];
        for (i, (label, on)) in toggles.into_iter().enumerate() {
            let b = button::normal(("fb-opt", i), label, APP)
                .when(on, |b| b.bg(APP.tint).text_color(APP.accent));
            row = row.child(self.bar_button(b, cx, move |v, _, cx| {
                if let Some(b) = v.find.as_mut() {
                    match i {
                        0 => b.toggle_case(),
                        1 => b.toggle_word(),
                        2 => b.toggle_bold(),
                        _ => b.toggle_italic(),
                    }
                }
                v.find_changed(cx);
            }));
        }
        if bar.show_replace && !self.reader.on {
            row = row.child(shell::sep()).child(
                line_box(
                    "fb-repl",
                    &bar.replace,
                    bar.active && bar.on_replace,
                    200.,
                    "置換後の文字",
                )
                .on_click(self.focus_field(true, cx)),
            );
            for (i, label, all) in [(0usize, "置換", false), (1, "すべて置換", true)] {
                row = row.child(self.bar_button(
                    button::normal(("fb-repl-go", i), label, APP),
                    cx,
                    move |v, _, cx| v.find_replace(all, cx),
                ));
            }
        }
        Some(row.child(spacer()).child(self.bar_button(
            shell::icon_button("fb-close", icon::CLOSE, "検索を閉じる（Esc）", false, APP),
            cx,
            |v, _, _| v.find = None,
        )))
    }

    /// ヘッダー・フッター・コメント・脚注などの入力の帯。
    pub(super) fn prompt_view(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let p = self.prompt.as_ref()?;
        Some(
            strip()
                .child(text(p.label(), 12., APP.accent))
                .child(line_box("pr-in", &p.input, true, 420., ""))
                .child(
                    self.bar_button(button::primary("pr-ok", "決定", APP), cx, |v, _, cx| {
                        v.prompt_key("enter", cx);
                    }),
                )
                .child(self.bar_button(
                    button::normal("pr-cancel", "やめる", APP),
                    cx,
                    |v, _, _| v.prompt = None,
                )),
        )
    }

    /// 閲覧モードの帯（表示の切り替え・拡大縮小・文書内の検索）。
    pub(super) fn reader_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if !self.reader.on {
            return None;
        }
        let r = &self.reader;
        let count = if r.find.text().is_empty() {
            String::new()
        } else if r.hits.is_empty() {
            "見つかりません".to_string()
        } else {
            format!("{}件中 {}", r.hits.len(), r.hit + 1)
        };
        let pick = |i: usize, label: &'static str, spread: bool, cx: &mut Context<Self>| {
            self.bar_button(
                side::pick_item(("rd-spread", i), label, r.spread == spread, APP),
                cx,
                move |v, w, cx| {
                    if v.reader.spread != spread {
                        v.run_command(Command::ReaderSpread, w, cx);
                    }
                },
            )
        };
        let zoom = |id: &'static str, glyph, name, c: Command, cx: &mut Context<Self>| {
            self.bar_button(
                shell::zoom_button(id, glyph, name, APP),
                cx,
                move |v, w, cx| v.run_command(c, w, cx),
            )
        };
        let mut row = strip()
            .child(icon::icon(icon::EYE, 16., APP.accent))
            .child(text("閲覧モード（読み取り専用）", 12., theme::TEXT).mr(px(6.)))
            .child(
                side::pick()
                    .flex_none()
                    .w(px(140.))
                    .child(pick(0, "連続", false, cx))
                    .child(pick(1, "見開き", true, cx)),
            )
            .child(zoom(
                "rd-out",
                icon::MINUS,
                "縮小",
                Command::ReaderZoomOut,
                cx,
            ))
            .child(text(format!("{}%", r.zoom_pct), 12., theme::TEXT_MUTED))
            .child(zoom("rd-in", icon::PLUS, "拡大", Command::ReaderZoomIn, cx))
            .child(spacer())
            .child(icon::icon(icon::SEARCH, 16., theme::TEXT_MUTED))
            .child(
                line_box("reader-find", &r.find, r.find_active, 220., "文書内を検索").on_click(
                    cx.listener(|v, _, w, cx| {
                        v.reader.find_active = true;
                        w.focus(&v.focus, cx);
                        cx.notify();
                    }),
                ),
            )
            .child(text(count, 11., theme::TEXT_MUTED).min_w(px(72.)));
        for (i, glyph, name, forward) in [
            (0usize, icon::UP, "前へ（⇧Enter）", false),
            (1, icon::DOWN, "次へ（Enter）", true),
        ] {
            row = row.child(self.bar_button(
                shell::icon_button(("rd-step", i), glyph, name, false, APP),
                cx,
                move |v, _, cx| {
                    if let Some(block) = v.reader.step(forward) {
                        v.jump_to_heading(block, cx);
                    }
                },
            ));
        }
        Some(row)
    }
}
