//! 画面の署名の登録・選択・配置の画面と配線（PD-M4-2b）。決まりは親モジュール。ここは GPUI の窓・非同期の結線だけ。
// mutants: untested — GPUI の Window・Context が要る配線（決まりと保存は親モジュールでテスト済み）。手動確認待ち

use crate::screen::{self, APP};
use gpui::{
    Context, ElementInputHandler, KeyDownEvent, MouseButton, PathPromptOptions, SharedString,
    Window, canvas, div, point, prelude::*, px,
};
use ppew_pdfcore::sign::SignatureStatus;
use ppew_ui::line_input::LineInput;
use ppew_ui::theme;
use ppew_ui::{button, icon, notice, side};

use super::verify::{cert_rows, status_text};
use super::{
    Kind, PLACED_TEXT, Pad, Placing, Register, Registered, click_rect, click_size, default_dir,
    delete, list, place_and_write,
};
use crate::inspector::rows;
use crate::screen::caret;
use crate::{Field, PdfApp, State, annotate_ui, page_geom, page_view};

const REOPEN_FAILED: &str = "署名を置きましたが、開き直せませんでした。開き直してください";
const NO_SIGNATURE: &str = "この PDF に電子署名はありません";
const RECHECKED: &str = "署名を確かめ直しました";
const PAD_W: f32 = 360.0;
const PAD_H: f32 = 140.0;

impl PdfApp {
    fn sig_busy(&self) -> bool {
        self.sign.is_some() || self.sigui.register.is_some() || self.sigui.placing.is_some()
    }

    /// 署名の画面が出ている（キーを受ける）。
    pub(crate) fn sig_open(&self) -> bool {
        self.sigui.register.is_some()
            || self.sigui.menu.is_some()
            || self.sigui.placing.is_some()
            || self.sigui.cert_view.is_some()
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
        self.sigui.cert_view = None;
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
            return self.sig_open();
        };
        if reg.name.is_composing() {
            return false;
        }
        match key {
            "enter" => self.sig_submit(cx),
            "backspace" => reg.name.backspace(),
            "delete" => reg.name.delete(),
            k @ ("left" | "right" | "home" | "end") => {
                reg.name.move_key(k, event.keystroke.modifiers.shift)
            }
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
        let Some((page, mut rect)) = pl.release() else {
            cx.notify();
            return;
        };
        let sig = pl.sig.clone();
        if rect[0] == rect[2]
            && let State::Ready(v) = &self.state
        {
            let size = click_size(default_dir().as_deref(), &sig);
            let shown = page_geom(v, page).display_size();
            rect = click_rect([rect[0], rect[1]], size, shown);
        }
        self.sig_run(sig, page, rect, cx);
    }

    /// 置くのを裏で実行する。終わったら開き直す。
    pub(crate) fn sig_run(
        &mut self,
        sig: Registered,
        page: usize,
        rect: [f32; 4],
        cx: &mut Context<Self>,
    ) {
        if self.external_now(cx) || !self.saved_before_signing(cx) {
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

    fn sig_name_box(&self, name: &LineInput, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let (entity, handle, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        let empty = name.text().is_empty();
        ppew_ui::a11y::named(
            screen::input_frame(true).id("sig-name"),
            gpui::Role::TextInput,
            "署名の名前",
        )
        .aria_value(name.text().to_string())
        .w(px(PAD_W))
        .child(caret(name))
        .when(empty, |d| {
            d.child(
                div()
                    .text_color(theme::TEXT_MUTED)
                    .child("署名の名前（例: 自分用）"),
            )
        })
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

    /// 手書きの欄。`pad` は書いた線の置き場（登録の画面か署名の設定）。
    pub(crate) fn ink_pad(
        &self,
        strokes: Vec<Vec<[f32; 2]>>,
        pad: fn(&mut PdfApp) -> Option<&mut Pad>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let cell = self.sigui.pad_bounds.clone();
        let local = |app: &PdfApp, p: gpui::Point<gpui::Pixels>| -> Option<[f32; 2]> {
            let b = app.sigui.pad_bounds.get()?;
            Some([
                (f32::from(p.x) - f32::from(b.origin.x)).clamp(0.0, PAD_W),
                (f32::from(p.y) - f32::from(b.origin.y)).clamp(0.0, PAD_H),
            ])
        };
        ppew_ui::a11y::named(div().id("sig-pad"), gpui::Role::Canvas, "手書きの署名欄")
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
                        && let Some(q) = pad(app)
                    {
                        q.begin(p);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |app, e: &gpui::MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left)
                    && let Some(p) = local(app, e.position)
                    && let Some(q) = pad(app)
                {
                    q.add(p);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |app, e: &gpui::MouseUpEvent, _, cx| {
                    if let Some(p) = local(app, e.position)
                        && let Some(q) = pad(app)
                    {
                        q.end(p);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |app, _, _, cx| {
                    if let Some(q) = pad(app) {
                        q.end_here();
                        cx.notify();
                    }
                }),
            )
    }

    /// 署名を置く範囲を引く間の帯。
    pub(crate) fn sig_place_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let pl = self.sigui.placing.as_ref()?;
        Some(
            notice::message(notice::Kind::Info, super::PLACE_HINT)
                .child(screen::error_line(SharedString::from(
                    pl.notice.unwrap_or_default(),
                )))
                .child(
                    notice::action("sig-stop", "中止", APP)
                        .on_click(cx.listener(|app, _, _, cx| app.sig_close(cx))),
                ),
        )
    }

    /// 「署名を確かめ直す」: ファイルを読み直して検証し、右の欄に出す。
    pub(crate) fn sig_recheck(&mut self, cx: &mut Context<Self>) {
        if self.path.is_none() {
            return;
        }
        self.panels.right = true;
        self.sigui.recheck = true;
        self.load_signatures(cx);
        cx.notify();
    }

    /// 検証が終わった。確かめ直したのなら、結果を知らせる。
    pub(crate) fn sig_checked(&mut self, cx: &mut Context<Self>) {
        self.sigui.selected = self
            .sigui
            .selected
            .min(self.signatures.signed.len().saturating_sub(1));
        if std::mem::take(&mut self.sigui.recheck) {
            self.annot.status = Some(if self.signatures.signed.is_empty() {
                NO_SIGNATURE
            } else {
                RECHECKED
            });
        }
        cx.notify();
    }

    /// 右の欄の署名の一覧と、選んだ署名の説明。
    pub(crate) fn signature_section(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let report = &self.signatures;
        let mut list = side::section("署名");
        for (i, e) in report.signed.iter().enumerate() {
            let (glyph, color) = match e.status {
                SignatureStatus::Valid => (icon::CHECK, theme::OK),
                SignatureStatus::ValidUntrusted => (icon::WARNING, theme::WARN),
                SignatureStatus::ValidWeak => (icon::WARNING, theme::WARN),
                SignatureStatus::Modified => (icon::WARNING, theme::ERROR),
                SignatureStatus::Appended => (icon::WARNING, theme::WARN),
                SignatureStatus::Unverifiable => (icon::INFO, theme::ERROR),
            };
            let on = i == self.sigui.selected;
            list = list.child(
                button::button(
                    ("sig-row", i),
                    format!("{} {}", e.signer, status_text(e.status)),
                )
                .aria_selected(on)
                .flex()
                .items_start()
                .gap(px(8.0))
                .p(px(8.0))
                .rounded(px(6.0))
                .text_size(px(12.0))
                .when(on, |d| d.bg(APP.tint))
                .hover(|s| s.bg(theme::HOVER))
                .child(icon::icon(glyph, 16.0, color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(SharedString::from(e.signer.clone()))
                        .child(div().text_color(color).child(status_text(e.status))),
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.sigui.selected = i;
                    cx.notify();
                })),
            );
        }
        list = rows(list, report.notes.clone());
        let mut out = div()
            .id("sig-check")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(list);
        if let Some(e) = report.signed.get(self.sigui.selected) {
            let mut one = side::section("選んだ署名").child(
                div()
                    .text_size(px(12.0))
                    .child(SharedString::from(e.explanation())),
            );
            one = rows(one, e.rows());
            if let Some(c) = &e.cert {
                let c = c.clone();
                one = one.child(
                    div().flex().child(
                        button::normal("sig-cert-view", "証明書を見る", APP)
                            .flex_1()
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.sigui.cert_view = Some(c.clone());
                                window.focus(&app.focus, cx);
                                cx.notify();
                            })),
                    ),
                );
            }
            out = out.child(one);
        }
        out
    }

    /// 署名の画面（証明書・登録・一覧）。
    pub(crate) fn sig_view(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if let Some(c) = &self.sigui.cert_view {
            let card = rows(screen::card("証明書"), cert_rows(c)).child(
                screen::button_row().child(
                    button::normal("sig-cert-close", "閉じる", APP)
                        .on_click(cx.listener(|app, _, _, cx| app.sig_close(cx))),
                ),
            );
            return Some(screen::backdrop(self.modal_card(card, cx)));
        }
        if let Some(reg) = &self.sigui.register {
            let notice = SharedString::from(reg.notice.unwrap_or_default());
            let mode_btn =
                |id: &'static str, label: &'static str, image: bool, cx: &mut Context<Self>| {
                    screen::chip(id, label, reg.image_mode == image).on_click(cx.listener(
                        move |app, _, _, cx| {
                            if let Some(r) = &mut app.sigui.register {
                                r.image_mode = image;
                                r.notice = None;
                            }
                            cx.notify();
                        },
                    ))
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
                        screen::row()
                            .child(
                                button::normal("sig-image", "画像を選ぶ…", APP)
                                    .on_click(cx.listener(|app, _, _, cx| app.sig_pick_image(cx))),
                            )
                            .child(div().child(SharedString::from(label))),
                    )
                    .child(
                        side::toggle(
                            "sig-transparent",
                            "白い背景を透明にする",
                            reg.transparent,
                            APP,
                        )
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(r) = &mut app.sigui.register {
                                r.transparent = !r.transparent;
                            }
                            cx.notify();
                        })),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.ink_pad(
                        reg.pad.strokes().to_vec(),
                        |app| app.sigui.register.as_mut().map(|r| &mut r.pad),
                        cx,
                    ))
                    .child(
                        screen::row()
                            .child(button::normal("sig-undo", "1本戻す", APP).on_click(
                                cx.listener(|app, _, _, cx| {
                                    if let Some(r) = &mut app.sigui.register {
                                        r.pad.undo();
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(button::normal("sig-clear", "クリア", APP).on_click(
                                cx.listener(|app, _, _, cx| {
                                    if let Some(r) = &mut app.sigui.register {
                                        r.pad.clear();
                                    }
                                    cx.notify();
                                }),
                            )),
                    )
                    .into_any_element()
            };
            let card = screen::card("署名を登録")
                .w(px(PAD_W + 42.0))
                .child(
                    screen::row()
                        .child(mode_btn("sig-mode-ink", "手書き", false, cx))
                        .child(mode_btn("sig-mode-image", "画像", true, cx)),
                )
                .child(body)
                .child(screen::note("署名の名前"))
                .child(self.sig_name_box(&reg.name, cx))
                .child(screen::error_line(notice))
                .child(
                    screen::button_row()
                        .child(
                            button::normal("sig-cancel", "キャンセル", APP)
                                .on_click(cx.listener(|app, _, _, cx| app.sig_close(cx))),
                        )
                        .child(
                            button::primary("sig-save", "登録", APP)
                                .on_click(cx.listener(|app, _, _, cx| app.sig_submit(cx))),
                        ),
                );
            return Some(screen::backdrop(self.modal_card(card, cx)));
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
                    screen::row()
                        .child(div().w(px(220.0)).child(SharedString::from(r.name.clone())))
                        .child(div().w(px(50.0)).text_xs().child(kind))
                        .child(button::normal(("sig-place", i), "置く", APP).on_click(
                            cx.listener(move |app, _, _, cx| app.sig_choose(r1.clone(), cx)),
                        ))
                        .child(
                            button::normal(("sig-del", i), "削除", APP).on_click(cx.listener(
                                move |app, _, window, cx| app.sig_delete(id.clone(), window, cx),
                            )),
                        ),
                );
            }
            let card = screen::card("登録した署名")
                .child(rows)
                .child(screen::error_line(SharedString::from(
                    self.sigui.menu_notice.unwrap_or_default(),
                )))
                .child(
                    screen::button_row()
                        .child(
                            button::normal("sig-close", "閉じる", APP)
                                .on_click(cx.listener(|app, _, _, cx| app.sig_close(cx))),
                        )
                        .child(button::primary("sig-new", "新しく登録…", APP).on_click(
                            cx.listener(|app, _, window, cx| app.sig_open_register(window, cx)),
                        )),
                );
            return Some(screen::backdrop(self.modal_card(card, cx)));
        }
        None
    }
}
