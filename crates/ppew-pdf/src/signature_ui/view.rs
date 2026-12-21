//! 画面の署名の登録・選択・配置の画面と配線（PD-M4-2b）。決まりは親モジュール。ここは GPUI の窓・非同期の結線だけ。
// mutants: untested — GPUI の Window・Context が要る配線（決まりと保存は親モジュールでテスト済み）。手動確認待ち

use gpui::{
    Context, ElementInputHandler, KeyDownEvent, MouseButton, PathPromptOptions, SharedString,
    Window, canvas, div, point, prelude::*, px,
};
use ppew_ui::line_input::LineInput;
use ppew_ui::{panel, theme};

use super::{
    Kind, PLACED_TEXT, Placing, Register, Registered, default_dir, delete, list, place_and_write,
};
use crate::password_dialog::split_at_cursor;
use crate::{Field, PdfApp, State, annotate_ui, caret, marked, page_geom, page_view};

const REOPEN_FAILED: &str = "署名を置きましたが、開き直せませんでした。開き直してください";
const PAD_W: f32 = 360.0;
const PAD_H: f32 = 140.0;

impl PdfApp {
    fn sig_busy(&self) -> bool {
        self.sign.is_some() || self.sigui.register.is_some() || self.sigui.placing.is_some()
    }

    /// 署名の画面が出ている（キーを受ける）。
    pub(crate) fn sig_open(&self) -> bool {
        self.sigui.register.is_some() || self.sigui.menu.is_some() || self.sigui.placing.is_some()
    }

    /// 「登録した署名を置く」（一覧）。閲覧モード・文書なしでは開かない。
    pub(crate) fn sig_open_menu(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Ready(_))
            || !self.edit_mode().allows_edit()
            || self.sig_busy()
        {
            return;
        }
        self.sigui.menu = Some(default_dir().map(|d| list(&d)).unwrap_or_default());
        self.sigui.menu_notice = None;
        self.error = None;
        cx.notify();
    }

    /// 「署名を登録」。
    pub(crate) fn sig_open_register(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Ready(_))
            || !self.edit_mode().allows_edit()
            || self.sign.is_some()
        {
            return;
        }
        self.form_commit();
        self.sigui.menu = None;
        self.sigui.register = Some(Register::default());
        self.field = Field::SigName;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn sig_close(&mut self, cx: &mut Context<Self>) {
        self.sigui.menu = None;
        self.sigui.register = None;
        if self.field == Field::SigName {
            self.field = Field::None;
        }
        if !self.saving {
            self.sigui.placing = None;
        }
        cx.notify();
    }

    pub(crate) fn sig_placing(&self) -> bool {
        self.sigui.placing.is_some()
    }

    fn sig_composing(&mut self) -> bool {
        self.sigui
            .register
            .as_mut()
            .is_some_and(|r| r.name.is_composing())
    }

    /// 署名の画面のキー。扱ったら `true`。Esc は閉じる、Enter は登録。
    pub(crate) fn sig_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let key = event.keystroke.key.as_str();
        if key == "escape" && !self.sig_composing() {
            self.sig_close(cx);
            return true;
        }
        let Some(reg) = &mut self.sigui.register else {
            return self.sigui.menu.is_some() || self.sigui.placing.is_some();
        };
        if reg.name.is_composing() {
            return false;
        }
        match key {
            "enter" => self.sig_submit(cx),
            "backspace" => reg.name.backspace(),
            "delete" => reg.name.delete(),
            "left" => reg.name.move_left(),
            "right" => reg.name.move_right(),
            "home" => reg.name.home(),
            "end" => reg.name.end(),
            _ => return false,
        }
        cx.notify();
        true
    }

    fn sig_submit(&mut self, cx: &mut Context<Self>) {
        let Some(reg) = &mut self.sigui.register else {
            return;
        };
        if reg.submit(default_dir().as_deref()).is_some() {
            self.sigui.register = None;
            self.field = Field::None;
            self.annot.status = Some("署名を登録しました");
        }
        cx.notify();
    }

    fn sig_pick_image(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut v))) = rx.await
                && let Some(p) = v.pop()
            {
                let _ = this.update(cx, |app, cx| {
                    if let Some(r) = &mut app.sigui.register {
                        r.select_image(p);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 一覧から選んだ。保存済みでなければ置けない（直接ファイルに追記するため）。
    fn sig_choose(&mut self, sig: Registered, cx: &mut Context<Self>) {
        if !self.form_commit() || self.text_keep(cx) || self.external_now(cx) {
            return;
        }
        if let Err(t) = crate::sign_ui::can_start(self.unsaved(), self.saving, self.path.is_some())
        {
            self.sigui.menu_notice = Some(t);
            cx.notify();
            return;
        }
        self.sigui.menu = None;
        self.annot.tool = None;
        self.sigui.placing = Some(Placing::new(sig));
        cx.notify();
    }

    fn sig_point(
        &self,
        pos: gpui::Point<gpui::Pixels>,
        page: Option<usize>,
    ) -> Option<(usize, [f32; 2])> {
        let (State::Ready(v), Some(cb)) = (&self.state, self.canvas_bounds.get()) else {
            return None;
        };
        let (ox, oy): (f32, f32) = (cb.origin.x.into(), cb.origin.y.into());
        let pos = (f32::from(pos.x) - ox, f32::from(pos.y) - oy);
        let layout = v.layout();
        let off_x = ((self.view_px.0 - layout.width) / 2.0).max(0.0) - v.scroll.0;
        let b = match page {
            Some(p) => layout.boxes.iter().find(|b| b.page == p)?,
            None => annotate_ui::box_at(&layout.boxes, off_x, v.scroll.1, pos)?,
        };
        let p = annotate_ui::to_display(b, v.doc.sizes[b.page], off_x, v.scroll.1, pos);
        Some((b.page, p))
    }

    pub(crate) fn sig_down(&mut self, e: &gpui::MouseDownEvent, cx: &mut Context<Self>) {
        if let Some((page, p)) = self.sig_point(e.position, None)
            && let Some(pl) = &mut self.sigui.placing
        {
            pl.press(page, p);
            cx.notify();
        }
    }

    pub(crate) fn sig_move(&mut self, e: &gpui::MouseMoveEvent, cx: &mut Context<Self>) {
        if e.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let Some(page) = self
            .sigui
            .placing
            .as_ref()
            .and_then(|p| p.drag)
            .map(|d| d.page)
        else {
            return;
        };
        if let Some((_, p)) = self.sig_point(e.position, Some(page))
            && let Some(pl) = &mut self.sigui.placing
        {
            pl.moved(p);
            cx.notify();
        }
    }

    pub(crate) fn sig_up(&mut self, cx: &mut Context<Self>) {
        let Some(pl) = &mut self.sigui.placing else {
            return;
        };
        let Some((page, rect)) = pl.release() else {
            cx.notify();
            return;
        };
        let sig = pl.sig.clone();
        self.sig_run(sig, page, rect, cx);
    }

    /// 置くのを裏で実行する。終わったら開き直す。
    fn sig_run(&mut self, sig: Registered, page: usize, rect: [f32; 4], cx: &mut Context<Self>) {
        if self.external_now(cx) {
            return;
        }
        let (Some(file), Some(dir), State::Ready(v)) =
            (self.path.clone(), default_dir(), &self.state)
        else {
            return;
        };
        let job = super::PlaceJob {
            file: file.clone(),
            backup: !self.backed_up,
            dir,
            sig,
            page,
            geom: page_geom(v, page),
            rect,
            password: self.password.clone(),
        };
        self.saving = true;
        let pw = self.password.clone();
        cx.spawn(async move |this, cx| {
            let (r, doc) = cx
                .background_executor()
                .spawn(async move {
                    let r = place_and_write(job);
                    let doc = r.is_ok().then(|| page_view::open_document_with(&file, pw));
                    (
                        r,
                        doc.and_then(|d| match d {
                            Ok(page_view::Opened::Doc(d)) => Some(d),
                            _ => None,
                        }),
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| app.sig_done(r, doc, cx));
        })
        .detach();
        cx.notify();
    }

    fn sig_done(
        &mut self,
        r: Result<(), &'static str>,
        doc: Option<page_view::Doc>,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        if let Err(t) = r {
            if let Some(p) = &mut self.sigui.placing {
                p.notice = Some(t);
            }
            cx.notify();
            return;
        }
        self.sigui.placing = None;
        self.backed_up = true;
        match (doc, &mut self.state) {
            (Some(doc), State::Ready(old)) => {
                let bytes = Some(std::sync::Arc::clone(&doc.bytes));
                let mut v = crate::Viewer::new(doc);
                (v.mode, v.zoom, v.scroll, v.current) =
                    (old.mode, old.zoom, old.scroll, old.current);
                **old = v;
                self.rebase(bytes);
                self.annot.status = Some(PLACED_TEXT);
                self.load_outline(cx);
            }
            _ => {
                self.rebase(None);
                self.error = Some(REOPEN_FAILED);
            }
        }
        cx.notify();
    }

    /// 登録した署名の削除は、確かめてから（元に戻せない）。
    fn sig_delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "登録した署名を削除しますか？",
            Some("削除した署名は元に戻せません。"),
            &[
                gpui::PromptButton::ok("削除"),
                gpui::PromptButton::cancel("キャンセル"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, |app, cx| {
                    if let Some(d) = default_dir() {
                        let error = delete(&d, &id).err();
                        // 聞いている間に一覧を閉じていたら、開き直さない。
                        if app.sigui.menu.is_some() {
                            app.sigui.menu_notice = error;
                            app.sigui.menu = Some(list(&d));
                        }
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn sig_name_box(&self, name: &LineInput, cx: &mut Context<Self>) -> gpui::Div {
        let (entity, handle, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        let empty = name.text().is_empty();
        let (before, after) = split_at_cursor(name);
        let (before, after) = (before.to_string(), after.to_string());
        div()
            .relative()
            .w(px(PAD_W))
            .h(px(24.0))
            .px_1()
            .flex()
            .items_center()
            .border_1()
            .border_color(theme::ACCENT)
            .when(empty, |d| {
                d.child(
                    div()
                        .text_color(theme::TEXT_MUTED)
                        .child("署名の名前（例: 自分用）"),
                )
            })
            .child(caret(before, after))
            .child(
                canvas(
                    move |b, _, _| cell.set(Some(b)),
                    move |bounds, (), window, cx| {
                        window.handle_input(&handle, ElementInputHandler::new(bounds, entity), cx)
                    },
                )
                .absolute()
                .size_full(),
            )
    }

    fn sig_pad(&self, reg: &Register, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let cell = self.sigui.pad_bounds.clone();
        let strokes = reg.pad.strokes().to_vec();
        let local = |app: &PdfApp, p: gpui::Point<gpui::Pixels>| -> Option<[f32; 2]> {
            let b = app.sigui.pad_bounds.get()?;
            Some([
                (f32::from(p.x) - f32::from(b.origin.x)).clamp(0.0, PAD_W),
                (f32::from(p.y) - f32::from(b.origin.y)).clamp(0.0, PAD_H),
            ])
        };
        div()
            .id("sig-pad")
            .relative()
            .w(px(PAD_W))
            .h(px(PAD_H))
            .bg(gpui::white())
            .border_1()
            .border_color(theme::BORDER)
            .child(
                canvas(
                    move |b, _, _| cell.set(Some(b)),
                    move |bounds, (), window, _| {
                        for s in &strokes {
                            let mut pb = gpui::PathBuilder::stroke(px(2.0));
                            for (i, p) in s.iter().enumerate() {
                                let q =
                                    point(bounds.origin.x + px(p[0]), bounds.origin.y + px(p[1]));
                                if i == 0 { pb.move_to(q) } else { pb.line_to(q) }
                            }
                            if let Ok(path) = pb.build() {
                                window.paint_path(path, gpui::black());
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &gpui::MouseDownEvent, _, cx| {
                    if let Some(p) = local(app, e.position)
                        && let Some(r) = &mut app.sigui.register
                    {
                        r.pad.begin(p);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |app, e: &gpui::MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left)
                    && let Some(p) = local(app, e.position)
                    && let Some(r) = &mut app.sigui.register
                {
                    r.pad.add(p);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |app, e: &gpui::MouseUpEvent, _, cx| {
                    if let Some(p) = local(app, e.position)
                        && let Some(r) = &mut app.sigui.register
                    {
                        r.pad.end(p);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    if let Some(r) = &mut app.sigui.register {
                        r.pad.end_here();
                        cx.notify();
                    }
                }),
            )
    }

    fn sig_modal(card: gpui::Div) -> gpui::Div {
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::hsla(0.0, 0.0, 0.0, 0.5))
            .flex()
            .items_center()
            .justify_center()
            .child(card)
    }

    fn sig_card() -> gpui::Div {
        div()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .bg(theme::PANEL)
            .border_1()
            .border_color(theme::BORDER)
            .text_color(theme::TEXT)
    }

    /// 署名の画面（登録・一覧・置く範囲の案内）。
    pub(crate) fn sig_view(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if let Some(reg) = &self.sigui.register {
            let notice = SharedString::from(reg.notice.unwrap_or_default());
            let mode_btn =
                |id: &'static str, label: &'static str, image: bool, cx: &mut Context<Self>| {
                    panel::button(id, label)
                        .when(reg.image_mode == image, marked)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(r) = &mut app.sigui.register {
                                r.image_mode = image;
                                r.notice = None;
                            }
                            cx.notify();
                        }))
                };
            let body: gpui::AnyElement = if reg.image_mode {
                let label = reg
                    .image
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map_or("未選択".to_string(), |n| {
                        n.to_string_lossy().into_owned()
                    });
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        panel::row()
                            .child(
                                panel::button("sig-image", "画像を選ぶ…")
                                    .on_click(cx.listener(|app, _, _, cx| app.sig_pick_image(cx))),
                            )
                            .child(div().child(SharedString::from(label))),
                    )
                    .child(
                        panel::row()
                            .child(
                                panel::button(
                                    "sig-transparent",
                                    if reg.transparent { "[x]" } else { "[ ]" },
                                )
                                .on_click(cx.listener(
                                    |app, _, _, cx| {
                                        if let Some(r) = &mut app.sigui.register {
                                            r.transparent = !r.transparent;
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(div().child("白い背景を透明にする")),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.sig_pad(reg, cx))
                    .child(
                        panel::row()
                            .child(panel::button("sig-undo", "1本戻す").on_click(cx.listener(
                                |app, _, _, cx| {
                                    if let Some(r) = &mut app.sigui.register {
                                        r.pad.undo();
                                    }
                                    cx.notify();
                                },
                            )))
                            .child(panel::button("sig-clear", "クリア").on_click(cx.listener(
                                |app, _, _, cx| {
                                    if let Some(r) = &mut app.sigui.register {
                                        r.pad.clear();
                                    }
                                    cx.notify();
                                },
                            ))),
                    )
                    .into_any_element()
            };
            let card = Self::sig_card()
                .w(px(PAD_W + 40.0))
                .child(panel::heading("署名を登録"))
                .child(
                    panel::row()
                        .child(mode_btn("sig-mode-ink", "手書き", false, cx))
                        .child(mode_btn("sig-mode-image", "画像", true, cx)),
                )
                .child(body)
                .child(panel::hint("署名の名前"))
                .child(self.sig_name_box(&reg.name, cx))
                .child(
                    div()
                        .min_h(px(18.0))
                        .text_sm()
                        .text_color(theme::ERROR)
                        .child(notice),
                )
                .child(
                    panel::row()
                        .child(
                            panel::button("sig-save", "登録")
                                .on_click(cx.listener(|app, _, _, cx| app.sig_submit(cx))),
                        )
                        .child(
                            panel::button("sig-cancel", "キャンセル")
                                .on_click(cx.listener(|app, _, _, cx| app.sig_close(cx))),
                        ),
                );
            return Some(Self::sig_modal(self.modal_card(card, cx)));
        }
        if let Some(items) = &self.sigui.menu {
            let mut rows = div().flex().flex_col().gap_1();
            if items.is_empty() {
                rows = rows.child(
                    div()
                        .text_color(theme::TEXT_MUTED)
                        .child("登録した署名はまだありません"),
                );
            }
            for (i, r) in items.iter().enumerate() {
                let (r1, id) = (r.clone(), r.id.clone());
                let kind = if matches!(r.kind, Kind::Ink(_)) {
                    "手書き"
                } else {
                    "画像"
                };
                rows = rows.child(
                    panel::row()
                        .child(div().w(px(220.0)).child(SharedString::from(r.name.clone())))
                        .child(div().w(px(50.0)).text_xs().child(kind))
                        .child(panel::button(("sig-place", i), "置く").on_click(
                            cx.listener(move |app, _, _, cx| app.sig_choose(r1.clone(), cx)),
                        ))
                        .child(panel::button(("sig-del", i), "削除").on_click(cx.listener(
                            move |app, _, window, cx| app.sig_delete(id.clone(), window, cx),
                        ))),
                );
            }
            let card = Self::sig_card()
                .w(px(420.0))
                .child(panel::heading("登録した署名"))
                .child(rows)
                .child(
                    div()
                        .min_h(px(18.0))
                        .text_sm()
                        .text_color(theme::ERROR)
                        .child(SharedString::from(
                            self.sigui.menu_notice.unwrap_or_default(),
                        )),
                )
                .child(
                    panel::row()
                        .child(panel::button("sig-new", "新しく登録…").on_click(
                            cx.listener(|app, _, window, cx| app.sig_open_register(window, cx)),
                        ))
                        .child(
                            panel::button("sig-close", "閉じる")
                                .on_click(cx.listener(|app, _, _, cx| app.sig_close(cx))),
                        ),
                );
            return Some(Self::sig_modal(self.modal_card(card, cx)));
        }
        let pl = self.sigui.placing.as_ref()?;
        Some(
            div().absolute().top_0().left_0().right_0().child(
                div()
                    .px_2()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .bg(theme::PANEL)
                    .border_b_1()
                    .border_color(theme::ACCENT)
                    .occlude()
                    .child(div().flex_1().child(super::PLACE_HINT))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme::ERROR)
                            .child(SharedString::from(pl.notice.unwrap_or_default())),
                    )
                    .child(
                        panel::button("sig-stop", "中止")
                            .on_click(cx.listener(|app, _, _, cx| app.sig_close(cx))),
                    ),
            ),
        )
    }
}
