//! 署名の画面と配線（PD-M4-1b）。決まりは親モジュール。ここは GPUI の窓・非同期の結線だけ。
// mutants: untested — GPUI の Window・Context が要る配線（決まりと保存は親モジュールでテスト済み）。手動確認待ち

use crate::screen::{self, APP};
use ppew_ui::{button, notice, side};
use std::path::PathBuf;

use gpui::{
    Context, ElementInputHandler, KeyDownEvent, MouseButton, PathPromptOptions, SharedString,
    Window, canvas, div, prelude::*, px,
};
use ppew_ui::theme;
use zeroize::Zeroizing;

use super::{
    Focus, Look, SignFlow, Stage, Target, can_start, day_of, keychain_url, sign_and_write,
    sign_time_from_unix, unix_now,
};
use crate::password_dialog::MASK_MAX;
use crate::screen::caret;
use crate::signature_ui::{default_dir, list};
use crate::{Field, PdfApp, State, annotate_ui, page_geom, page_view};

const KEYCHAIN_USER: &str = "ppew-pdf";
const KEYCHAIN_FAILED: &str = "署名しました（パスワードはキーチェーンに保存できませんでした）";
const REOPEN_FAILED: &str = "署名しましたが、開き直せませんでした。開き直してください";

impl PdfApp {
    /// 署名を始める（コマンド検索の「署名」）。
    pub(crate) fn sign_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.form_commit() || self.sign.is_some() || self.text_keep(cx) || self.external_now(cx)
        {
            return;
        }
        if let Err(t) = can_start(self.unsaved(), self.saving, self.path.is_some()) {
            self.error = Some(t);
            cx.notify();
            return;
        }
        if let Some(t) = self.lock {
            self.error = Some(t);
            cx.notify();
            return;
        }
        self.error = None;
        self.annot.tool = None;
        let mut flow = SignFlow::new();
        flow.offer_ink(default_dir().map(|d| list(&d)).unwrap_or_default());
        self.sign = Some(flow);
        self.field = Field::Sign;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// 置き場所を選ぶ間に入れた記入・注釈は、署名の後の開き直しで消えるので、先に保存させる。
    pub(crate) fn saved_before_signing(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.form_commit() {
            return false;
        }
        let r = can_start(self.unsaved(), self.saving, self.path.is_some());
        if let Err(t) = r {
            self.error = Some(t);
            cx.notify();
        }
        r.is_ok()
    }

    pub(crate) fn sign_cancel(&mut self, cx: &mut Context<Self>) {
        if self
            .sign
            .as_ref()
            .is_some_and(|f| f.stage != Stage::Running)
        {
            self.sign = None;
            self.field = Field::None;
            cx.notify();
        }
    }

    fn sign_pick(&mut self, cert: bool, cx: &mut Context<Self>) {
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
                    if cert {
                        app.sign_cert_picked(p, cx)
                    } else if let Some(f) = &mut app.sign {
                        f.select_image(Some(p));
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 証明書を選んだ。キーチェーンに保存済みのパスワードがあれば読む。
    fn sign_cert_picked(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(f) = &mut self.sign else {
            return;
        };
        f.select_cert(path.clone());
        let task = cx.read_credentials(&keychain_url(&path));
        cx.spawn(async move |this, cx| {
            if let Ok(Some((_, bytes))) = task.await {
                let bytes = Zeroizing::new(bytes);
                if let Ok(s) = std::str::from_utf8(&bytes) {
                    let pw = Zeroizing::new(s.to_string());
                    let _ = this.update(cx, |app, cx| {
                        if let Some(f) = &mut app.sign {
                            f.set_saved(&path, pw);
                        }
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// 選んでいる証明書の、キーチェーンに保存したパスワードを消す。
    fn sign_forget_password(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self
            .sign
            .as_ref()
            .and_then(|f| f.cert.path())
            .map(PathBuf::from)
        else {
            return;
        };
        let task = cx.delete_credentials(&keychain_url(&path));
        cx.spawn(async move |this, cx| {
            let deleted = task.await.is_ok();
            let _ = this.update(cx, |app, cx| {
                if let Some(f) = &mut app.sign {
                    f.forgot_saved(&path, deleted);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sign_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = &mut self.sign {
            if f.precheck(day_of(sign_time_from_unix(unix_now()))) {
                f.next();
            }
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// 署名の設定中のキー。扱ったら `true`。Esc は中止、Enter は次へ（Tab は `on_tab`）。
    pub(crate) fn sign_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ks = &event.keystroke;
        let Some(stage) = self.sign.as_ref().map(|f| f.stage) else {
            return false;
        };
        let key = ks.key.as_str();
        if key == "escape" && !self.sign_composing() {
            self.sign_cancel(cx);
            return true;
        }
        if stage != Stage::Setup || ks.modifiers.secondary(cx) {
            return stage == Stage::Running;
        }
        match key {
            "enter" if !self.sign_composing() => self.sign_next(window, cx),
            _ => {
                let Some(input) = self.sign.as_mut().and_then(SignFlow::input_mut) else {
                    return true;
                };
                if input.is_composing() {
                    return false;
                }
                match key {
                    "backspace" => input.backspace(),
                    "delete" => input.delete(),
                    k @ ("left" | "right" | "home" | "end") => {
                        input.move_key(k, ks.modifiers.shift)
                    }
                    _ => return false,
                }
            }
        }
        cx.notify();
        true
    }

    fn sign_composing(&mut self) -> bool {
        self.sign
            .as_mut()
            .and_then(SignFlow::input_mut)
            .is_some_and(|i| i.is_composing())
    }

    /// 場所を決める段階か（ページ上のマウスを署名が受ける）。
    pub(crate) fn sign_placing(&self) -> bool {
        self.sign.as_ref().is_some_and(|f| f.stage == Stage::Place)
    }

    /// 窓の点を、押したページとそのページの表示の pt にする。`page` を指定するとそのページに丸める。
    fn sign_point(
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

    pub(crate) fn sign_down(&mut self, e: &gpui::MouseDownEvent, cx: &mut Context<Self>) {
        if let Some((page, p)) = self.sign_point(e.position, None)
            && let Some(f) = &mut self.sign
        {
            f.press(page, p);
            cx.notify();
        }
    }

    pub(crate) fn sign_move(&mut self, e: &gpui::MouseMoveEvent, cx: &mut Context<Self>) {
        if e.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let Some(page) = self.sign.as_ref().and_then(|f| f.drag).map(|d| d.page) else {
            return;
        };
        if let Some((_, p)) = self.sign_point(e.position, Some(page))
            && let Some(f) = &mut self.sign
        {
            f.moved(p);
            cx.notify();
        }
    }

    pub(crate) fn sign_up(&mut self, cx: &mut Context<Self>) {
        let (State::Ready(v), Some(f)) = (&self.state, &mut self.sign) else {
            return;
        };
        let Some(d) = f.drag else {
            return;
        };
        let target = f.release(&page_geom(v, d.page), &self.sign_fields);
        match target {
            Some(t) => self.sign_run(t, cx),
            None => cx.notify(),
        }
    }

    /// 署名を裏で実行する。終わったら `sign_done`。
    pub(crate) fn sign_run(&mut self, target: Target, cx: &mut Context<Self>) {
        if self.external_now(cx) || !self.saved_before_signing(cx) {
            return;
        }
        let (Some(path), Some(f)) = (self.path.clone(), &mut self.sign) else {
            return;
        };
        let Some(mut st) = f.start(target, path.clone(), !self.backed_up) else {
            cx.notify();
            return;
        };
        st.job.pdf_password = self.password.clone();
        let pw = self.password.clone();
        let cert = st.job.cert_path.clone();
        let keep_pw = st.keychain.then(|| st.job.password.clone());
        self.saving = true;
        cx.spawn(async move |this, cx| {
            let (r, doc) = cx
                .background_executor()
                .spawn(async move {
                    let r = sign_and_write(st.job);
                    let doc = r.is_ok().then(|| page_view::open_document_with(&path, pw));
                    (
                        r,
                        doc.and_then(|d| match d {
                            Ok(page_view::Opened::Doc(d)) => Some(d),
                            _ => None,
                        }),
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| app.sign_done(r, doc, cert, keep_pw, cx));
        })
        .detach();
        cx.notify();
    }

    fn sign_done(
        &mut self,
        r: Result<(), super::JobError>,
        doc: Option<page_view::Doc>,
        cert: PathBuf,
        keep_pw: Option<Zeroizing<String>>,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        let Some(f) = &mut self.sign else {
            return;
        };
        if !f.finish(&r) {
            self.field = Field::Sign;
            cx.notify();
            return;
        }
        self.sign = None;
        self.field = Field::None;
        self.backed_up = true;
        self.recent_certs.add(cert.clone());
        match (doc, &mut self.state) {
            (Some(doc), State::Ready(old)) => {
                let bytes = Some(std::sync::Arc::clone(&doc.bytes));
                let mut v = crate::Viewer::new(doc);
                (v.mode, v.zoom, v.scroll, v.current) =
                    (old.mode, old.zoom, old.scroll, old.current);
                **old = v;
                self.rebase(bytes);
                self.annot.status = Some(super::SIGNED_TEXT);
                self.load_outline(cx);
            }
            _ => {
                self.rebase(None);
                self.error = Some(REOPEN_FAILED);
            }
        }
        // 成功したあとだけ、選んだときだけ保存する。失敗しても署名の結果は変えない。
        if let Some(pw) = keep_pw {
            let task = cx.write_credentials(&keychain_url(&cert), KEYCHAIN_USER, pw.as_bytes());
            cx.spawn(async move |this, cx| {
                if task.await.is_err() {
                    let _ = this.update(cx, |app, cx| {
                        app.annot.status = Some(KEYCHAIN_FAILED);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        cx.notify();
    }

    /// 入力欄1つ（枠・伏せ字か文字・カーソル。打っている欄には入力の受け口を付ける）。
    fn sign_box(
        &self,
        id: &'static str,
        text: String,
        placeholder: &'static str,
        active: bool,
        focus: Focus,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let (entity, handle, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        let empty = text.is_empty();
        let input = self.sign.as_ref().filter(|_| active).map(|f| match focus {
            Focus::Name => f.name.clone(),
            Focus::Reason => f.reason.clone(),
            // 伏せ字の写しだけを持つ（パスワードは写さない）。
            Focus::Password => f.cert.input().masked(MASK_MAX),
        });
        // パスワードは読み上げにも値を渡さない。
        let role = match focus {
            Focus::Password => gpui::Role::PasswordInput,
            _ => gpui::Role::TextInput,
        };
        let value = match (&focus, &input) {
            (Focus::Password, _) => None,
            (_, Some(input)) => Some(input.text().to_string()),
            _ => Some(text.clone()),
        };
        ppew_ui::a11y::named(screen::input_frame(active).id(id), role, placeholder)
            .when_some(value, |d, v| d.aria_value(v))
            .w_full()
            .when(empty && !active, |d| {
                d.child(div().text_color(theme::TEXT_MUTED).child(placeholder))
            })
            .child(match input {
                Some(input) => caret(&input),
                None => div().child(SharedString::from(text)),
            })
            .when(active, |d| {
                d.child(
                    canvas(
                        move |b, _, _| cell.set(Some(b)),
                        move |bounds, (), window, cx| {
                            window.handle_input(
                                &handle,
                                ElementInputHandler::new(bounds, entity),
                                cx,
                            )
                        },
                    )
                    .absolute()
                    .size_full(),
                )
            })
            .on_click(cx.listener(move |app, _, window, cx| {
                if let Some(f) = &mut app.sign {
                    f.focus = focus;
                }
                window.focus(&app.focus, cx);
                cx.notify();
            }))
    }

    /// 見た目の選びと、選んだものの中身（手書きの欄・画像・見本）。
    fn sign_look(&self, f: &SignFlow, cx: &mut Context<Self>) -> gpui::Div {
        let mut chips = screen::row().child(screen::note("見た目"));
        for (id, label, look) in [
            ("sign-look-hand", "手書きと名前", Look::Hand),
            ("sign-look-name", "名前だけ", Look::Name),
            ("sign-look-image", "画像", Look::Image),
        ] {
            chips = chips.child(
                screen::chip(id, label, f.look == look).on_click(cx.listener(
                    move |app, _, _, cx| {
                        if let Some(f) = &mut app.sign {
                            f.set_look(look);
                        }
                        cx.notify();
                    },
                )),
            );
        }
        let body = match f.look {
            Look::Name => None,
            Look::Image => {
                let label = f
                    .image
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map_or("画像なし".to_string(), |n| {
                        n.to_string_lossy().into_owned()
                    });
                Some(
                    screen::row()
                        .child(
                            button::normal("sign-image", "画像を選ぶ…", APP)
                                .on_click(cx.listener(|app, _, _, cx| app.sign_pick(false, cx))),
                        )
                        .child(div().child(SharedString::from(label))),
                )
            }
            Look::Hand => {
                let mut saved = screen::row();
                for (i, r) in f.saved_ink.iter().enumerate() {
                    saved = saved.child(
                        button::normal(("sign-ink", i), SharedString::from(r.name.clone()), APP)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if let Some(f) = &mut app.sign {
                                    f.use_ink(i);
                                }
                                cx.notify();
                            })),
                    );
                }
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(self.ink_pad(
                            f.pad.strokes().to_vec(),
                            |app| app.sign.as_mut().map(|f| &mut f.pad),
                            cx,
                        ))
                        .child(saved.child(
                            button::normal("sign-ink-clear", "書き直す", APP).on_click(
                                cx.listener(|app, _, _, cx| {
                                    if let Some(f) = &mut app.sign {
                                        f.pad.clear();
                                    }
                                    cx.notify();
                                }),
                            ),
                        )),
                )
            }
        };
        let reason = f.reason.text().trim();
        let preview = format!(
            "署名の文字: 名前・日時{}",
            if reason.is_empty() { "" } else { "・理由" }
        );
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(chips)
            .children(body)
            .child(screen::note(preview))
    }

    /// 署名の場所を決める間の帯（ページはそのまま操作できる）。
    pub(crate) fn sign_place_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let f = self.sign.as_ref()?;
        (f.stage == Stage::Place).then(|| {
            notice::message(notice::Kind::Info, super::PLACE_HINT)
                .child(screen::error_line(SharedString::from(
                    f.notice().unwrap_or_default(),
                )))
                .child(
                    notice::action("sign-back", "戻る", APP).on_click(cx.listener(
                        |app, _, window, cx| {
                            if let Some(f) = &mut app.sign {
                                f.back_to_setup();
                            }
                            window.focus(&app.focus, cx);
                            cx.notify();
                        },
                    )),
                )
                .child(
                    notice::action("sign-stop", "中止", APP)
                        .on_click(cx.listener(|app, _, _, cx| app.sign_cancel(cx))),
                )
        })
    }

    /// 署名の設定のダイアログ。
    pub(crate) fn sign_view(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let f = self.sign.as_ref()?;
        let error_line = screen::error_line(SharedString::from(f.notice().unwrap_or_default()));
        if f.stage == Stage::Place {
            return None;
        }
        let busy = f.stage == Stage::Running;
        let cert_label = f.cert.shown().unwrap_or_else(|| "未選択".to_string());
        let pw_active = f.focus == Focus::Password;
        let password: gpui::AnyElement = if f.has_saved_password() {
            screen::row()
                .child(
                    div()
                        .text_color(theme::TEXT_MUTED)
                        .child("キーチェーンに保存したパスワードを使います"),
                )
                .child(
                    button::normal("sign-keychain-delete", "キーチェーンの登録を消す", APP)
                        .on_click(cx.listener(|app, _, _, cx| app.sign_forget_password(cx))),
                )
                .into_any_element()
        } else {
            self.sign_box(
                "sign-pw",
                f.cert.masked(),
                "証明書のパスワード",
                pw_active,
                Focus::Password,
                cx,
            )
            .into_any_element()
        };
        let keychain = f.cert.keychain();
        let mut recent = div().flex().flex_wrap().gap_1();
        for (i, p) in self.recent_certs.paths().iter().enumerate() {
            let label = p
                .file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into_owned());
            let p = p.clone();
            recent = recent.child(
                button::normal(("sign-recent", i), SharedString::from(label), APP).on_click(
                    cx.listener(move |app, _, _, cx| {
                        app.sign_cert_picked(p.clone(), cx);
                        cx.notify();
                    }),
                ),
            );
        }
        let card = screen::card("署名する")
            .child(
                screen::row()
                    .child(
                        button::normal("sign-cert", "証明書を選ぶ…", APP)
                            .on_click(cx.listener(|app, _, _, cx| app.sign_pick(true, cx))),
                    )
                    .child(div().child(SharedString::from(cert_label))),
            )
            .child(recent)
            .child(screen::note("証明書のパスワード"))
            .child(password)
            .child(screen::note("署名に出す名前"))
            .child(self.sign_box(
                "sign-name",
                f.name.text().to_string(),
                "署名に出す名前（空なら証明書の名前）",
                f.focus == Focus::Name,
                Focus::Name,
                cx,
            ))
            .child(screen::note(
                "署名する理由（署名に書き込みます。空でもよい）",
            ))
            .child(self.sign_box(
                "sign-reason",
                f.reason.text().to_string(),
                "例: 申請のため",
                f.focus == Focus::Reason,
                Focus::Reason,
                cx,
            ))
            .child(self.sign_look(f, cx))
            .child(
                side::toggle(
                    "sign-keychain",
                    "パスワードを OS のキーチェーンに保存する",
                    keychain,
                    APP,
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    if let Some(f) = &mut app.sign {
                        let on = !f.cert.keychain();
                        f.cert.set_keychain(on);
                    }
                    cx.notify();
                })),
            )
            .child(error_line)
            .child(
                screen::button_row()
                    .child(
                        button::normal("sign-cancel", "キャンセル", APP)
                            .on_click(cx.listener(|app, _, _, cx| app.sign_cancel(cx))),
                    )
                    .child(
                        button::primary(
                            "sign-next",
                            if busy {
                                "署名しています…"
                            } else {
                                "署名の場所を選ぶ"
                            },
                            APP,
                        )
                        .on_click(cx.listener(|app, _, window, cx| app.sign_next(window, cx))),
                    ),
            );
        Some(screen::backdrop(self.modal_card(card, cx)))
    }
}
