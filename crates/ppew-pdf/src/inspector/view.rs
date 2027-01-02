//! 右パネルの画面。選んだ物の設定だけを出す（決まりは親の純関数）。

use gpui::{
    Context, Div, ElementInputHandler, FontWeight, SharedString, Stateful, div, prelude::*, px,
    relative,
};
use ppew_ui::line_input::with_caret;
use ppew_ui::shell::{spacer, stepper, text, zoom_button};
use ppew_ui::{button, icon, side, theme};

use super::{Action, EMPTY_HINT, Kind, READER_HINT, Row};
use crate::annotate_ui::{self, Prop};
use crate::screen::{self, APP, ToolTab, note, tool_icon};
use crate::{Field, PdfApp, State, ui_layout, view_mode};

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

pub(crate) fn rows<E: ParentElement>(mut p: E, rows: Vec<Row>) -> E {
    for r in rows {
        p = match r {
            Row::Item(k, v) => p.child(note(format!("{k}: {v}"))),
            Row::Note(t) => p.child(note(t)),
        };
    }
    p
}

impl PdfApp {
    /// 打ち込み中のメモ・数値を確定する。長すぎて入らなければ `false`。
    pub(crate) fn prop_commit(&mut self) -> bool {
        if self.annot.edit.is_none() {
            return true;
        }
        if self.saving {
            return false;
        }
        let mode = self.edit_mode();
        let edits = self.annot.edits;
        let r = self.annot.commit_prop(mode);
        if self.annot.edit.is_none() && self.field == Field::AnnotProp {
            self.field = Field::None;
        }
        match r {
            Err(t) => self.annot.status = Some(t),
            Ok(()) if self.annot.edits != edits => self.annot.status = None,
            Ok(()) => {}
        }
        self.annot.edit.is_none()
    }

    /// 右パネルの入力欄の Enter・Esc。メモの Enter は改行。Esc はどの欄も確定。
    pub(crate) fn prop_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(e) = &mut self.annot.edit else {
            return false;
        };
        if e.input.is_composing() {
            return false;
        }
        match (key, e.prop) {
            ("enter", Prop::Memo) => e.input.replace_multiline(None, "\n"),
            ("enter" | "escape", _) => {
                self.prop_commit();
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn prop_start(&mut self, prop: Prop, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self
            .annot
            .edit
            .as_ref()
            .is_none_or(|e| e.prop != prop || self.field != Field::AnnotProp)
        {
            if !self.form_commit() {
                return;
            }
            self.form.active = None;
            let mode = self.edit_mode();
            if !self.annot.edit_prop(mode, prop) {
                return;
            }
            self.field = Field::AnnotProp;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// 一覧の行を押した: その注釈を選んで、見える所まで動かす。
    pub(crate) fn annot_go(&mut self, i: usize, cx: &mut Context<Self>) {
        if !self.form_commit() {
            return;
        }
        let Some(a) = self.annot.model.annotations.get(i).map(|e| &e.value) else {
            return;
        };
        let (page, rect) = (a.page, a.rect);
        self.form.active = None;
        self.annot.tool = None;
        self.annot.moving = None;
        self.annot.selected = Some(i);
        if let State::Ready(v) = &mut self.state {
            v.goto_page(page);
            let top = crate::page_geom(v, page).rect_to_display(rect)[1];
            let layout: view_mode::Layout = v.layout();
            if let Some(b) = layout.boxes.iter().find(|b| b.page == page) {
                let scale = b.w / v.doc.sizes[page].0.max(1.0);
                v.scroll_by(0.0, (top * scale - 200.0).max(0.0));
            }
        }
        cx.notify();
    }

    /// 打ち込める欄の中身（カーソルと IME の受け口つき）。
    fn prop_input(&self, prop: Prop, shown: &str, cx: &mut Context<Self>) -> Div {
        let editing = self
            .annot
            .edit
            .as_ref()
            .filter(|e| e.prop == prop && self.field == Field::AnnotProp);
        let Some(e) = editing else {
            return div().child(SharedString::from(shown.to_string()));
        };
        let (entity, focus, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        div()
            .relative()
            .when(e.input.is_composing(), |d| d.underline())
            .child(with_caret(&e.input, APP.tint))
            .child(
                gpui::canvas(
                    move |b, _, _| cell.set(Some(b)),
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                    },
                )
                .absolute()
                .size_full(),
            )
    }

    fn memo_box(&self, a: &ppew_pdfcore::save::Annotation, cx: &mut Context<Self>) -> Div {
        let label = if a.kind == ppew_pdfcore::save::AnnotationKind::FreeText {
            "本文（Esc で確定）"
        } else {
            "メモ（Esc で確定）"
        };
        let editing = self
            .annot
            .edit
            .as_ref()
            .is_some_and(|e| e.prop == Prop::Memo);
        let empty = a.contents.is_empty() && !editing;
        let shown = if empty {
            "メモを書く"
        } else {
            &a.contents
        };
        let field = button::button_as("ann-memo", gpui::Role::TextInput, "メモ")
            .aria_value(a.contents.clone())
            .w_full()
            .min_h(px(64.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(5.))
            .border_color(theme::BORDER)
            .bg(theme::BACKGROUND)
            .cursor_text()
            .text_size(px(12.))
            .when(empty, |d| d.text_color(theme::TEXT_MUTED))
            .on_click(cx.listener(|app, _, w, cx| app.prop_start(Prop::Memo, w, cx)))
            .child(self.prop_input(Prop::Memo, shown, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(text(label, 12., theme::TEXT_MUTED))
            .child(field)
    }

    /// 「注釈 N件」の一覧。
    fn annot_list(&self, cx: &mut Context<Self>) -> Div {
        let ids = self.annot.listed();
        let mut list = div()
            .flex()
            .flex_col()
            .pt(px(14.))
            .pb(px(16.))
            .px(px(8.))
            .gap(px(2.))
            .child(
                text(format!("注釈 {}件", ids.len()), 12., theme::TEXT)
                    .px(px(8.))
                    .font_weight(FontWeight::BOLD),
            );
        let total = ids.len();
        let limit = ui_layout::LIST_STEP * (self.annots_more + 1);
        for i in ids.into_iter().take(limit) {
            let a = &self.annot.model.annotations[i].value;
            let on = self.annot.selected == Some(i);
            let row: Stateful<Div> = button::button(
                ("ann-row", i),
                format!("{}（{}ページ）", annotate_ui::title_of(a), a.page + 1),
            )
            .aria_selected(on)
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(7.))
            .py(px(6.))
            .rounded(px(5.))
            .when(on, |d| d.bg(theme::HOVER))
            .hover(|d| d.bg(theme::HOVER))
            .child(icon::icon(
                tool_icon(annotate_ui::kind_tool(a)),
                16.,
                annotate_ui::to_rgba(a.color),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .child(SharedString::from(annotate_ui::title_of(a))),
            )
            .child(text(
                format!("{}ページ", a.page + 1),
                11.,
                theme::TEXT_MUTED,
            ))
            .on_click(cx.listener(move |app, _, _, cx| app.annot_go(i, cx)));
            list = list.child(row);
        }
        list.children((total > 0).then(|| {
            button::normal("ann-summary", "まとめる", APP)
                .on_click(cx.listener(|app, _, _, cx| app.summary_open(cx)))
        }))
        .children(ui_layout::more_note(total, limit).map(note))
        .children((total > limit).then(|| {
            button::normal("ann-show-more", "さらに表示", APP).on_click(cx.listener(
                |app, _, _, cx| {
                    app.annots_more += 1;
                    cx.notify();
                },
            ))
        }))
    }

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
        if self.ocr.open {
            return panel.child(self.ocr_panel(cx));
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
        let mut top = div()
            .id("panel-body")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .child(body.flex_none());
        let (done, all) = self.form.progress();
        if all > 0 && (kind == Kind::Field || self.tool_tab == screen::ToolTab::Form) {
            top = top.child(progress_section(done, all).flex_none());
        }
        // 注釈があるときは一覧を下の決まった場所に置く。上の設定の高さが変わっても、押した行が動かない。
        let listed = kind == Kind::Annotation || self.tool_tab == ToolTab::Annot;
        let panel = if listed && !self.annot.listed().is_empty() {
            panel.child(top.h(px(320.))).child(
                div()
                    .id("panel-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.annot_list(cx)),
            )
        } else if listed {
            panel.child(top.child(self.annot_list(cx).flex_none()))
        } else {
            panel.child(top)
        };
        if self.signatures.is_empty() {
            return panel;
        }
        panel.child(self.signature_section(cx))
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
        let number = |id: &'static str, prop: Prop, value: String, unit, cx: &mut Context<Self>| {
            let name = if prop == Prop::Width {
                "線の太さ"
            } else {
                "不透明度"
            };
            let shown = value.clone();
            let value = self.prop_input(prop, &value, cx);
            side::number(id, name, "", value, unit, APP)
                .aria_value(shown)
                .on_click(cx.listener(move |app, _, w, cx| app.prop_start(prop, w, cx)))
        };
        let width_num = number("ann-w-num", Prop::Width, format!("{w:.1}"), "pt", cx);
        let opacity_num = number(
            "ann-o-num",
            Prop::Opacity,
            format!("{:.0}", o * 100.0),
            "%",
            cx,
        );
        let width_step = |id: &'static str, glyph, name, delta: f32| {
            zoom_button(id, glyph, name, APP).on_click(cx.listener(move |app, _, _, cx| {
                app.annot_edit(cx, |a, m| {
                    a.nudge_width(m, delta);
                })
            }))
        };
        let width = screen::row()
            .flex_nowrap()
            .w_full()
            .child(width_step(
                "ann-w-",
                icon::MINUS,
                "細く",
                -annotate_ui::WIDTH_STEP,
            ))
            .child(width_num)
            .child(width_step(
                "ann-w+",
                icon::PLUS,
                "太く",
                annotate_ui::WIDTH_STEP,
            ));
        let opacity_step = |id: &'static str, glyph, name, delta: f32| {
            zoom_button(id, glyph, name, APP).on_click(cx.listener(move |app, _, _, cx| {
                app.annot_edit(cx, |a, m| {
                    a.nudge_opacity(m, delta);
                })
            }))
        };
        let opacity = screen::row()
            .flex_nowrap()
            .w_full()
            .child(opacity_step(
                "ann-o-",
                icon::MINUS,
                "薄く",
                -annotate_ui::OPACITY_STEP,
            ))
            .child(opacity_num)
            .child(opacity_step(
                "ann-o+",
                icon::PLUS,
                "濃く",
                annotate_ui::OPACITY_STEP,
            ));
        let Some(a) = chosen.map(|e| &e.value) else {
            return p;
        };
        let by = [Some(a.author.clone()), annotate_ui::date_label(&a.modified)];
        let by: Vec<String> = by.into_iter().flatten().filter(|s| !s.is_empty()).collect();
        let head = screen::row()
            .child(text(annotate_ui::kind_label(a), 14., theme::TEXT).font_weight(FontWeight::BOLD))
            .child(spacer())
            .child(text(by.join("　"), 12., theme::TEXT_MUTED));
        let p = p.child(head);
        p.when(acts.contains(&Action::Color), |p| {
            p.child(side::row("色", colors))
        })
        .child(side::row("太さ", width))
        .child(side::row("濃さ", opacity))
        .child(self.memo_box(a, cx))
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
