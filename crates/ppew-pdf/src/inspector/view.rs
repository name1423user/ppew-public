//! 右パネルの画面。選んだ物の設定だけを出す（決まりは親の純関数）。

use gpui::{Context, div, prelude::*, px};
use ppew_ui::{panel, theme};

use super::{Action, EMPTY_HINT, Kind, READER_HINT, Row};
use crate::{PdfApp, State, annotate_ui, ui_layout};

fn rows<E: ParentElement>(mut p: E, rows: Vec<Row>) -> E {
    for r in rows {
        p = match r {
            Row::Item(k, v) => p.child(panel::hint(format!("{k}: {v}"))),
            Row::Note(t) => p.child(panel::hint(t)),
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

    pub(crate) fn right_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut p = div()
            .w(px(ui_layout::RIGHT_W))
            .flex_none()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .bg(theme::PANEL)
            .border_l_1()
            .border_color(theme::BORDER)
            .child(panel::heading("設定"));
        if self.panels.reader {
            return p.child(panel::hint(READER_HINT));
        }
        let kind = self.inspector_kind();
        let a = &self.annot;
        match kind {
            Kind::Annotation => {
                if let Some(e) = a.selected.and_then(|i| a.model.annotations.get(i)) {
                    let (w, o) = annotate_ui::style_of(&e.value);
                    p = self.annotation_controls(p, w, o, cx);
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
                    p = rows(p, super::field_rows(f.0, f.1));
                }
            }
            Kind::Page => {
                if let State::Ready(v) = &self.state
                    && let Some(&size) = v.doc.sizes.get(v.current)
                {
                    p = rows(p, super::page_rows(v.current, size, 0));
                } else {
                    p = p.child(panel::hint(EMPTY_HINT));
                }
            }
            Kind::Signature | Kind::TextBlock => {}
        }
        let p = self.footer(p, kind, cx);
        if self.signatures.is_empty() {
            return p;
        }
        p.child(panel::heading("署名")).child(rows(
            div()
                .id("sig-check")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1(),
            self.signatures.clone(),
        ))
    }

    fn annotation_controls(
        &self,
        p: gpui::Div,
        w: f32,
        o: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut colors = panel::row();
        for (i, (name, c)) in annotate_ui::PALETTE.into_iter().enumerate() {
            colors = colors.child(panel::button(("ann-color", i), name).on_click(cx.listener(
                move |app, _, _, cx| {
                    app.annot_edit(cx, |a, m| {
                        a.set_color(m, c);
                    })
                },
            )));
        }
        p.child(panel::hint("色"))
            .child(colors)
            .child(panel::hint(format!("太さ {w:.1}")))
            .child(
                panel::row()
                    .child(panel::button("ann-w-", "細く").on_click(cx.listener(
                        |app, _, _, cx| {
                            app.annot_edit(cx, |a, m| {
                                a.nudge_width(m, -annotate_ui::WIDTH_STEP);
                            })
                        },
                    )))
                    .child(panel::button("ann-w+", "太く").on_click(cx.listener(
                        |app, _, _, cx| {
                            app.annot_edit(cx, |a, m| {
                                a.nudge_width(m, annotate_ui::WIDTH_STEP);
                            })
                        },
                    ))),
            )
            .child(panel::hint(format!("透明度 {:.0}%", o * 100.0)))
            .child(
                panel::row()
                    .child(panel::button("ann-o-", "薄く").on_click(cx.listener(
                        |app, _, _, cx| {
                            app.annot_edit(cx, |a, m| {
                                a.nudge_opacity(m, -annotate_ui::OPACITY_STEP);
                            })
                        },
                    )))
                    .child(panel::button("ann-o+", "濃く").on_click(cx.listener(
                        |app, _, _, cx| {
                            app.annot_edit(cx, |a, m| {
                                a.nudge_opacity(m, annotate_ui::OPACITY_STEP);
                            })
                        },
                    ))),
            )
            .child(
                panel::button("ann-del", "削除").on_click(cx.listener(|app, _, _, cx| {
                    app.annot_edit(cx, |a, m| {
                        a.delete_selected(m);
                    })
                })),
            )
    }

    /// 戻す・やり直す・保存と、その結果（`super::actions` が出す種類だけ）。
    fn footer(&self, p: gpui::Div, kind: Kind, cx: &mut Context<Self>) -> gpui::Div {
        let acts = super::actions(kind);
        if !acts.contains(&Action::Undo) {
            return p;
        }
        let p =
            p.child(
                panel::row()
                    .child(panel::button("ann-undo", "戻す").on_click(cx.listener(
                        |app, _, _, cx| {
                            app.annot_edit(cx, |a, m| {
                                a.undo(m);
                            })
                        },
                    )))
                    .child(panel::button("ann-redo", "やり直す").on_click(cx.listener(
                        |app, _, _, cx| {
                            app.annot_edit(cx, |a, m| {
                                a.redo(m);
                            })
                        },
                    )))
                    .child(panel::button("ann-save", "保存").on_click(
                        cx.listener(|app, _, window, cx| app.save_annotations(window, cx)),
                    )),
            );
        match (self.annot.status, self.annot.dirty) {
            (Some(t), _) => p.child(panel::hint(t)),
            (None, true) => p.child(panel::hint("未保存の変更があります（⌘S で保存）")),
            _ => p,
        }
    }
}
