//! フォームの画面（ページの上の入力部品・上部の帯・キー）。決まりは親の純関数。

use crate::screen::APP;
use gpui::{
    AnyElement, Context, ElementInputHandler, FontWeight, MouseButton, SharedString, Window,
    anchored, canvas, deferred, div, prelude::*, px,
};
use ppew_pdfcore::load::{OpenError, PasswordError};
use ppew_pdfcore::model::FieldKind;
use ppew_ui::line_input::LineInput;
use ppew_ui::line_input::{halves, with_caret};
use ppew_ui::notice;
use ppew_ui::theme;

use super::Reject;
use crate::{Field, PdfApp, State, page_geom, reader_mode, view_mode};

/// カーソルの行が見えるように送る量。`top` はいま見えている欄の上から行の上まで。
fn follow(scroll: f32, top: f32, line: f32, view: f32) -> f32 {
    // 下へはみ出たら下の端に、上へ隠れたら上の端に合わせる。行が欄より高いときは上を優先する。
    let by = if top < 0.0 {
        top
    } else {
        (top + line - view).max(0.0).min(top)
    };
    (scroll + by).max(0.0)
}

/// 欄の中の1行の高さ。1行の欄は枠の内側いっぱい（保存の見た目と同じ上下の中央）、複数行は字の 1.2 倍。
fn line_px(multiline: bool, font: f32, box_h: f32) -> f32 {
    if multiline {
        font * 1.2
    } else {
        (box_h - 2.0).max(0.0)
    }
}

impl PdfApp {
    fn form_mode(&self) -> reader_mode::Mode {
        self.edit_mode()
    }

    /// 開いた PDF のフォームを裏で読む（読めなければフォームなし）。
    pub(crate) fn load_form(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let password = self.password.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let data = std::fs::read(&path).map_err(|_| false)?;
                    let limits = ppew_pdfcore::load::Limits::default();
                    let too_large = |e| matches!(e, OpenError::TooLarge(_));
                    match password {
                        Some(p) => ppew_pdfcore::form::read_form_with_password(&data, p, &limits)
                            .map_err(|e| matches!(e, PasswordError::Open(e) if too_large(e))),
                        None => ppew_pdfcore::form::read_form(&data, &limits).map_err(too_large),
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let annots = matches!(&app.state, State::Ready(v) if v.doc.annots_too_large);
                let fields = r.as_ref().err() == Some(&true);
                if let Ok(info) = r {
                    let closed = app.form.banner_closed;
                    app.form = super::FormState::new(info);
                    app.form.banner_closed = closed;
                    app.annot.model.fields = app.form.model_fields();
                }
                app.form.too_large = annots || fields;
                app.form.annots_cut = matches!(&app.state, State::Ready(v) if v.doc.annots_cut);
                cx.notify();
            });
        })
        .detach();
    }

    /// 編集中の文字欄を確定する（欄の外を押した・Tab・Enter・Esc）。
    /// 受け付けられない値は、打った文字を残したまま編集を続け、理由を状態行に出して false
    /// （呼んだ側は続きの操作をやめる。Esc なら取り消せる）。
    pub(crate) fn form_commit(&mut self) -> bool {
        if !self.prop_commit() {
            return false;
        }
        if self.field != Field::Form {
            return true;
        }
        if let Some(i) = self.form.active {
            let t = self.form.edit.committed();
            let mode = self.form_mode();
            let before = self.form.value(i).to_string();
            if let Err(r) = self.form.set_text(i, mode, &t) {
                self.annot.status = Some(r.text());
                return false;
            }
            self.field = Field::None;
            // 「保存しました」などが残ると、未保存の案内が隠れる。
            self.form_flush();
            if self.form.value(i) != before {
                self.annot.status = self.form.glyph_note(i);
            }
        }
        self.field = Field::None;
        true
    }

    fn form_start(&mut self, i: usize) {
        // 欄に入ったら注釈の選びは外す（矢印・Delete が注釈に効かないように）。
        self.annot.selected = None;
        self.form.edit = LineInput::new(self.form.shown(i));
        self.form.scroll.set(0.0);
        self.form.edit.max_chars = self.form.info.fields.get(i).and_then(|f| f.max_len);
        self.field = Field::Form;
    }

    /// 画面に反映した記入を履歴に入れる。入らなかった分は履歴の側の値に戻す。
    pub(crate) fn form_flush(&mut self) {
        let mode = self.form_mode();
        let queued = std::mem::take(&mut self.form.queued);
        if !queued.is_empty() {
            self.annot.set_fields(mode, queued);
        }
        self.form.sync_from(&self.annot.model.fields);
    }

    /// 「記入を消す」。元に戻す1回で全部戻る。
    pub(crate) fn form_clear(&mut self, cx: &mut Context<Self>) {
        // 打ちかけの文字は先に確定する（消した後に書き戻さない）。
        if self.form_commit() {
            self.form.open_choice = None;
            let mode = self.form_mode();
            let r = self.form.clear(mode);
            self.form_report(r);
        }
        cx.notify();
    }

    pub(crate) fn form_nudge_size(&mut self, delta: f32, cx: &mut Context<Self>) {
        if self.form_commit()
            && let Some(i) = self.form.active
        {
            let mode = self.form_mode();
            self.annot.status = self.form.nudge_size(i, mode, delta).err().map(Reject::text);
        }
        cx.notify();
    }

    fn form_report(&mut self, r: Result<(), Reject>) {
        self.form_flush();
        self.annot.status = r.err().map(Reject::text);
    }

    fn form_click(&mut self, i: usize, wi: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.form_commit() {
            cx.notify();
            return;
        }
        self.form.active = Some(i);
        self.annot.selected = None;
        let reopen = self.form.open_choice != Some(i);
        self.form.open_choice = None;
        let mode = self.form_mode();
        let Some(kind) = self.form.info.fields.get(i).map(|f| f.kind) else {
            return;
        };
        match self.form.can_edit(i, mode).map(|_| kind) {
            Err(r) => self.annot.status = Some(r.text()),
            Ok(FieldKind::Text) => {
                self.annot.status = None;
                self.form_start(i);
                window.focus(&self.focus, cx);
            }
            Ok(FieldKind::Check) => {
                let r = self.form.toggle_check(i, mode);
                self.form_report(r);
            }
            Ok(FieldKind::Choice) => {
                self.annot.status = None;
                self.form.open_choice = reopen.then_some(i);
            }
            Ok(FieldKind::Radio) => {
                let r = self.form.pick_radio_widget(i, wi, mode);
                self.form_report(r);
            }
            Ok(_) => {}
        }
        cx.notify();
    }

    fn form_pick(&mut self, i: usize, export: &str, cx: &mut Context<Self>) {
        let mode = self.form_mode();
        let r = self.form.pick_choice(i, export, mode);
        self.form_report(r);
        if r.is_ok() {
            self.annot.status = self.form.glyph_note(i);
        }
        self.form.open_choice = None;
        cx.notify();
    }

    /// 矢印キーでラジオ・選択欄の値を前後へ。扱ったら true（見えていないページの欄は変えない）。
    pub(crate) fn form_arrow(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let (Some(i), State::Ready(v)) = (self.form.active, &self.state) else {
            return false;
        };
        let reach = usize::from(v.mode == view_mode::ViewMode::Spread);
        let here = self.form.info.fields.get(i).is_some_and(|f| {
            f.widgets
                .iter()
                .any(|w| w.page.is_some_and(|p| p.abs_diff(v.current) <= reach))
        });
        let mode = self.form_mode();
        if !here
            || !self
                .form
                .step_value(i, matches!(key, "right" | "down"), mode)
        {
            return false;
        }
        self.form_flush();
        self.annot.status = self.form.glyph_note(i);
        cx.notify();
        true
    }

    /// Tab / ⇧Tab で次・前の欄へ。欄の列の端を出るときは false（キーを握りつぶさず、窓の標準の焦点移動に渡す）。
    pub(crate) fn form_tab(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        if !self.form_commit() {
            cx.notify();
            return true;
        }
        let mode = self.form_mode();
        if let Some(i) = self.form.tab(back) {
            let page = self.form.info.fields[i]
                .widgets
                .first()
                .and_then(|w| w.page);
            if let (Some(p), State::Ready(v)) = (page, &self.state)
                && p != v.current
            {
                self.go_to(p, cx);
            }
            let text = self.form.can_edit(i, mode).map(|f| f.kind) == Ok(FieldKind::Text);
            if text {
                self.form_start(i);
            }
        }
        let moved = self.form.active.is_some();
        cx.notify();
        moved
    }

    /// 文字欄でないときの Space / Enter（チェックの切り替え・一覧を開く）。
    pub(crate) fn form_activate_key(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.form.active else {
            return;
        };
        let mode = self.form_mode();
        match self.form.info.fields.get(i).map(|f| f.kind) {
            Some(FieldKind::Check) => {
                let r = self.form.toggle_check(i, mode);
                self.form_report(r);
            }
            // まだ何も選んでいないラジオは、Space で先頭を選べるように（その後は矢印）。
            Some(FieldKind::Radio) if matches!(self.form.value(i), "" | "Off") => {
                if self.form.step_value(i, true, mode) {
                    self.form_flush();
                    self.annot.status = None;
                }
            }
            Some(FieldKind::Choice) if self.form.can_edit(i, mode).is_ok() => {
                self.form.open_choice = (self.form.open_choice != Some(i)).then_some(i);
            }
            _ => {}
        }
        cx.notify();
    }

    /// 文字欄の編集中のキー。扱ったら true。
    pub(crate) fn form_key(&mut self, e: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.form.edit.is_composing() {
            return false;
        }
        match e.keystroke.key.as_str() {
            "escape" => {
                if !self.form_commit() {
                    self.field = Field::None;
                    self.annot.status = None;
                }
                cx.notify();
            }
            "enter" => {
                let multi = self
                    .form
                    .active
                    .and_then(|i| self.form.info.fields.get(i))
                    .is_some_and(|f| f.multiline);
                if multi {
                    self.form.edit.replace_multiline(None, "\n");
                } else {
                    self.form_commit();
                }
                cx.notify();
            }
            _ => return false,
        }
        true
    }

    /// ページの上の入力部品。`scale` はページの pt から画面の px への倍率。
    pub(crate) fn form_overlay(
        &self,
        v: &crate::Viewer,
        b: &view_mode::PageBox,
        scale: f32,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if !self.form.fillable() {
            return out;
        }
        let geom = page_geom(v, b.page);
        let mode = self.form_mode();
        for (i, f) in self.form.info.fields.iter().enumerate() {
            if f.kind == FieldKind::Button {
                continue;
            }
            for (wi, w) in f.widgets.iter().enumerate() {
                let (Some(page), Some(rect)) = (w.page, w.rect) else {
                    continue;
                };
                if page != b.page {
                    continue;
                }
                let r = geom.rect_to_display(rect);
                let (l, t) = (r[0] * scale, r[1] * scale);
                let (bw, bh) = ((r[2] - r[0]) * scale, (r[3] - r[1]) * scale);
                let editable = self.form.can_edit(i, mode).is_ok();
                let active = self.form.active == Some(i);
                let value = self.form.value(i);
                // 記入した欄・変えた欄は下の見た目を隠す（保存前の古い見た目が重ならないように）。
                let editing = active && self.field == Field::Form && f.kind == FieldKind::Text;
                let original = !editing && self
                        .form
                        .keeps_appearance(i, wi, geom.rotation, editable);
                let solid = !original
                    && (super::is_filled(value) || self.form.values.contains_key(&f.name));
                let tint = !self.form.plain;
                let bg = gpui::rgba(match (tint, editable, solid) {
                    (true, false, _) => 0xbbbbbb55,
                    (true, true, true) => 0xece4f7ff,
                    (true, true, false) => 0xcba0ee40,
                    (false, _, true) => 0xffffffff,
                    (false, _, false) => 0x00000000,
                });
                // 指定や /DA の大きさがあれば、ページの倍率に合わせて見せる。
                let font = self
                    .form
                    .text_size(i)
                    .map_or((bh * 0.7).clamp(8.0, 16.0), |pt| pt * scale);
                let (role, state) = match f.kind {
                    FieldKind::Text => (gpui::Role::TextInput, None),
                    FieldKind::Check => (gpui::Role::CheckBox, Some(!matches!(value, "" | "Off"))),
                    FieldKind::Radio => (
                        gpui::Role::RadioButton,
                        Some(w.on.as_deref() == Some(value)),
                    ),
                    FieldKind::Choice => (gpui::Role::ComboBox, None),
                    FieldKind::Button => (gpui::Role::Button, None),
                };
                let spoken = match f.kind {
                    FieldKind::Text if editing => Some(self.form.edit.text().to_string()),
                    FieldKind::Text => Some(self.form.shown(i)),
                    FieldKind::Choice => Some(value.to_string()),
                    _ => None,
                };
                let mut cell =
                    ppew_ui::a11y::named(div().id(("form", i * 1024 + wi)), role, f.name.clone())
                        .when_some(spoken, |d, v| d.aria_value(v))
                        .when_some(state, |d, on| d.aria_toggled(on.into()))
                        .absolute()
                        .left(px(l))
                        .top(px(t))
                        .w(px(bw))
                        .h(px(bh))
                        .overflow_hidden()
                        .border_1()
                        .border_color(if active {
                            APP.accent
                        } else if tint || solid {
                            // 記入した欄は白で下の見た目を隠すので、枠を描き直す。
                            gpui::rgba(0x00000033)
                        } else {
                            gpui::rgba(0x00000000)
                        })
                        .bg(bg)
                        .text_color(gpui::black())
                        .text_size(px(font))
                        // 行の高さを欄に合わせる（既定のままだと低い欄で字が下にずれて切れる）。
                        .line_height(px(line_px(f.multiline, font, bh)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |app, _, window, cx| {
                                app.form_click(i, wi, window, cx);
                                cx.stop_propagation();
                            }),
                        );
                cell = match f.kind {
                    FieldKind::Text if editing => cell.child(self.form_edit_view(cx)),
                    _ if original => cell,
                    FieldKind::Text => cell.px_1().child(SharedString::from(self.form.shown(i))),
                    FieldKind::Check => cell
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_weight(FontWeight::BOLD)
                        .child(if matches!(value, "" | "Off") {
                            ""
                        } else {
                            "✓"
                        }),
                    FieldKind::Choice => {
                        let label = f
                            .options
                            .iter()
                            .find(|o| o.export == value)
                            .map_or(value, |o| o.label.as_str());
                        cell.px_1().child(SharedString::from(label.to_string()))
                    }
                    FieldKind::Radio => cell.flex().items_center().justify_center().child(
                        if w.on.as_deref() == Some(value) {
                            "●"
                        } else if solid {
                            // 下の丸を隠すので、選んでいないボタンにも丸を描く。
                            "○"
                        } else {
                            ""
                        },
                    ),
                    FieldKind::Button => cell,
                };
                if self.form.open_choice == Some(i) && wi == 0 && f.kind == FieldKind::Choice {
                    out.push(cell.into_any_element());
                    out.push(self.form_options(i, l, t + bh, bw, cx).into_any_element());
                } else {
                    out.push(cell.into_any_element());
                }
            }
        }
        out
    }

    /// 開いた選択欄の一覧。下の欄より手前に描き、長いときは中でスクロールする。
    fn form_options(&self, i: usize, l: f32, t: f32, w: f32, cx: &mut Context<Self>) -> gpui::Div {
        let mut list = div()
            .id("form-options")
            .occlude()
            .max_h(px(240.0))
            .overflow_y_scroll()
            .min_w(px(w))
            .bg(gpui::white())
            .border_1()
            .border_color(theme::BORDER)
            .text_color(gpui::black())
            .text_sm();
        for (k, o) in self.form.info.fields[i].options.iter().enumerate() {
            let export = o.export.clone();
            list = list.child(
                ppew_ui::a11y::named(
                    div().id(("form-opt", i * 1024 + k)),
                    gpui::Role::ListBoxOption,
                    o.label.clone(),
                )
                .debug_selector(move || format!("form-opt-{k}"))
                .px_1()
                .hover(|d| d.bg(gpui::rgba(0xdde8ffff)))
                .child(SharedString::from(o.label.clone()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, _, cx| {
                        app.form_pick(i, &export, cx);
                        cx.stop_propagation();
                    }),
                ),
            );
        }
        div()
            .absolute()
            .left(px(l))
            .top(px(t))
            .child(deferred(anchored().snap_to_window().child(list)).with_priority(1))
    }

    /// 編集中の文字欄の中身（カーソルと IME の受け口）。
    fn form_edit_view(&self, cx: &mut Context<Self>) -> gpui::Div {
        let (entity, focus, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        let input = &self.form.edit;
        let multi = self
            .form
            .active
            .and_then(|i| self.form.info.fields.get(i))
            .is_some_and(|f| f.multiline);
        // 複数行は横並びにすると行が崩れるので、カーソルの印を文に差し込む。
        let mut caret = None;
        let field = if multi {
            let text = with_caret(input, APP.tint);
            caret = Some((
                text.layout().clone(),
                input.cursor(),
                self.form.scroll.clone(),
            ));
            let scroll = self.form.scroll.get();
            div().child(div().relative().top(px(-scroll)).child(text))
        } else {
            let (before, after) = halves(input, APP.tint);
            div()
                .flex()
                .child(before)
                .child(div().flex_none().w(px(1.0)).h_full().bg(APP.accent))
                .child(after)
        };
        field.relative().size_full().px_1().child(
            canvas(
                move |b, _, _| cell.set(Some(b)),
                move |bounds, (), window, cx| {
                    let app = entity.clone();
                    window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    // 文字の配置が決まった後なので、次の描画でカーソルの行まで送る。
                    if let Some((layout, at, scroll)) = &caret
                        && let Some(pos) = layout.position_for_index(*at)
                    {
                        let next = follow(
                            scroll.get(),
                            f32::from(pos.y - bounds.top()),
                            f32::from(layout.line_height()),
                            f32::from(bounds.size.height),
                        );
                        if (next - scroll.get()).abs() > 0.5 {
                            scroll.set(next);
                            // 描画中は描き直しを頼めないので、後で知らせる。
                            cx.defer(move |cx| app.update(cx, |_, cx| cx.notify()));
                        }
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }

    /// 上部の帯（計算・検証は動かない／XFA は記入できない）。
    pub(crate) fn form_banner(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if self.field == Field::Form
            && self.form.edit.clipped
            && let Some(max) = self.form.edit.max_chars
        {
            let text = format!("この欄は {max} 文字までです。超えた分は入れていません");
            return Some(notice::message(notice::Kind::Info, text));
        }
        let b = self.form.banner()?;
        Some(
            notice::message(notice::Kind::Info, b.text).when(b.closable, |d| {
                d.child(
                    notice::close_button("form-banner-close", "閉じる").on_click(cx.listener(
                        |app, _, _, cx| {
                            app.form.close_banner();
                            cx.notify();
                        },
                    )),
                )
            }),
        )
    }
}

#[cfg(test)]
mod line_tests {
    #[test]
    fn the_caret_line_is_scrolled_into_view() {
        assert_eq!(super::follow(0.0, 10.0, 12.0, 50.0), 0.0);
        assert_eq!(super::follow(0.0, 60.0, 12.0, 50.0), 22.0);
        assert_eq!(super::follow(22.0, -12.0, 12.0, 50.0), 10.0);
        assert_eq!(super::follow(0.0, 5.0, 12.0, 8.0), 5.0);
    }

    #[test]
    fn line_height_follows_the_box() {
        assert_eq!(super::line_px(false, 6.6, 11.0), 9.0);
        assert_eq!(super::line_px(true, 10.0, 80.0), 12.0);
    }
}
