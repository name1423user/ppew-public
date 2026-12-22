//! 右パネルの画面。選んだ物の設定だけを出す（決まりは親の純関数）。

use gpui::{Context, Div, FontWeight, div, prelude::*, px, relative};
use ppew_ui::shell::{stepper, zoom_button};
use ppew_ui::{button, icon, side, theme};

use super::{Action, EMPTY_HINT, Kind, READER_HINT, Row};
use crate::screen::{self, APP, note};
use crate::{PdfApp, State, annotate_ui};

fn progress_section(done: usize, all: usize) -> Div {
    let rest = if done < all {
        format!("あと{}欄", all - done)
    } else {
        "すべて記入しました".into()
    };
    side::section("記入の進み")
        .child(note(format!("{done} / {all}欄　{rest}")))
        .child(
            div()
                .h(px(5.0))
                .rounded(px(3.0))
                .bg(theme::BACKGROUND)
                .child(
                    div()
                        .h(px(5.0))
                        .rounded(px(3.0))
                        .w(relative(done as f32 / all.max(1) as f32))
                        .bg(APP.accent),
                ),
        )
}

fn rows<E: ParentElement>(mut p: E, rows: Vec<Row>) -> E {
    for r in rows {
        p = match r {
            Row::Item(k, v) => p.child(note(format!("{k}: {v}"))),
            Row::Note(t) => p.child(note(t)),
        };
    }
    p
}

impl PdfApp {
    /// いま選んでいる物の種類（注釈 > フォームの欄 > ページ）。
    fn inspector_kind(&self) -> Kind {
        let a = &self.annot;
        if a.selected
            .and_then(|i| a.model.annotations.get(i))
            .is_some()
        {
            Kind::Annotation
        } else if self
            .form
            .active
            .and_then(|i| self.form.info.fields.get(i))
            .is_some()
        {
            Kind::Field
        } else {
            Kind::Page
        }
    }

    pub(crate) fn right_panel(&self, cx: &mut Context<Self>) -> Div {
        let panel = side::panel().min_h_0();
        if self.panels.reader {
            return panel.child(side::section("設定").child(note(READER_HINT)));
        }
        if self.page_grid_shown() {
            return panel.child(self.page_selection_panel(cx));
        }
        if self.text.on {
            return panel.child(self.text_panel(cx));
        }
        let kind = self.inspector_kind();
        let a = &self.annot;
        let title = match kind {
            Kind::Annotation => "注釈",
            Kind::Field => "フォームの欄",
            _ => "ページ",
        };
        let mut body = side::section(title);
        match kind {
            Kind::Annotation => {
                if let Some(e) = a.selected.and_then(|i| a.model.annotations.get(i)) {
                    let (w, o) = annotate_ui::style_of(&e.value);
                    body = self.annotation_controls(body, w, o, cx);
                }
            }
            Kind::Field => {
                if let Some(f) = self.form.active.and_then(|i| {
                    self.form
                        .info
                        .fields
                        .get(i)
                        .map(|f| (f, self.form.value(i)))
                }) {
                    body = rows(body, super::field_rows(f.0, f.1));
                }
                if let Some(size) = self.form.active.and_then(|i| self.form.text_size(i)) {
                    body = body.child(side::row("大きさ", self.size_stepper(size, cx)));
                }
            }
            Kind::Page => {
                if let State::Ready(v) = &self.state
                    && let Some(&size) = v.doc.sizes.get(v.current)
                {
                    body = rows(body, super::page_rows(v.current, size, 0));
                } else {
                    body = body.child(note(EMPTY_HINT));
                }
            }
            Kind::Signature | Kind::TextBlock => {}
        }
        let mut panel = panel.child(body);
        let (done, all) = self.form.progress();
        if all > 0 && (kind == Kind::Field || self.tool_tab == screen::ToolTab::Form) {
            panel = panel.child(progress_section(done, all));
        }
        if self.signatures.is_empty() {
            return panel;
        }
        panel.child(
            div()
                .id("sig-check")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(rows(side::section("署名"), self.signatures.clone())),
        )
    }

    fn size_stepper(&self, size: f32, cx: &mut Context<Self>) -> Div {
        let step = |id: &'static str, glyph, name, delta: f32| {
            zoom_button(id, glyph, name, APP)
                .on_click(cx.listener(move |app, _, _, cx| app.form_nudge_size(delta, cx)))
        };
        stepper(
            format!("{size:.0} pt"),
            step("form-size-", icon::MINUS, "文字を小さく", -1.0),
            step("form-size+", icon::PLUS, "文字を大きく", 1.0),
        )
    }

    fn annotation_controls(&self, p: Div, w: f32, o: f32, cx: &mut Context<Self>) -> Div {
        let acts = super::actions(Kind::Annotation);
        let chosen = self
            .annot
            .selected
            .and_then(|i| self.annot.model.annotations.get(i));
        let mut colors = screen::row();
        for (i, (name, c)) in annotate_ui::PALETTE.into_iter().enumerate() {
            let rgb = gpui::Rgba {
                r: c[0],
                g: c[1],
                b: c[2],
                a: 1.0,
            };
            let on = chosen.is_some_and(|e| e.value.color == c);
            colors = colors.child(side::swatch(("ann-color", i), rgb, name, on, APP).on_click(
                cx.listener(move |app, _, _, cx| {
                    app.annot_edit(cx, |a, m| {
                        a.set_color(m, c);
                    })
                }),
            ));
        }
        let width_step = |id: &'static str, glyph, name, delta: f32| {
            zoom_button(id, glyph, name, APP).on_click(cx.listener(move |app, _, _, cx| {
                app.annot_edit(cx, |a, m| {
                    a.nudge_width(m, delta);
                })
            }))
        };
        let width = stepper(
            format!("{w:.1}"),
            width_step("ann-w-", icon::MINUS, "細く", -annotate_ui::WIDTH_STEP),
            width_step("ann-w+", icon::PLUS, "太く", annotate_ui::WIDTH_STEP),
        );
        let opacity_step = |id: &'static str, glyph, name, delta: f32| {
            zoom_button(id, glyph, name, APP).on_click(cx.listener(move |app, _, _, cx| {
                app.annot_edit(cx, |a, m| {
                    a.nudge_opacity(m, delta);
                })
            }))
        };
        let opacity = stepper(
            format!("{:.0}%", o * 100.0),
            opacity_step("ann-o-", icon::MINUS, "薄く", -annotate_ui::OPACITY_STEP),
            opacity_step("ann-o+", icon::PLUS, "濃く", annotate_ui::OPACITY_STEP),
        );
        p.when(acts.contains(&Action::Color), |p| {
            p.child(side::row("色", colors))
        })
        .child(side::row("太さ", width))
        .child(side::row("不透明度", opacity))
        .child(
            div().flex().child(
                button::normal("ann-del", "削除", APP)
                    .text_color(theme::ERROR)
                    .font_weight(FontWeight::MEDIUM)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.annot_edit(cx, |a, m| {
                            a.delete_selected(m);
                        })
                    })),
            ),
        )
    }
}
