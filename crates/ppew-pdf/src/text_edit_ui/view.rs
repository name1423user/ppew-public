//! 文字の編集の画面と配線（PD-M4-4b）。決まりは親モジュール。ここは GPUI の窓・非同期の結線だけ。
// mutants: untested — GPUI の Window・Context が要る配線（決まりは親モジュールでテスト済み）。手動確認待ち

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    Context, ElementInputHandler, KeyDownEvent, MouseButton, MouseDownEvent, SharedString, Window,
    canvas, div, prelude::*, px,
};
use ppew_pdfcore::text_edit::{
    EditUnit, FontChoice, SINGLE_LINE_NOTICE, TextBlock, TextStyle, block_text, font_choices,
};
use ppew_ui::line_input::LineInput;
use ppew_ui::{panel, theme};

use ppew_pdfcore::text_edit::RESIDUE_NOTICE;

use super::{
    Applied, BUSY_TEXT, DONE_TEXT, NO_PATH_TEXT, NO_TEXT_HINT, OVERFLOW_TEXT, PICK_HINT,
    SAVE_FIRST_TEXT, UNAPPLIED_HINT, apply, done_text, hit, load, step_size,
};
use crate::page_list::{SIGNED_DETAIL, SIGNED_TITLE, commit};
use crate::{Field, PdfApp, State, annotate_ui, marked, page_view, view_mode};

#[derive(Default)]
pub struct Ui {
    /// 道具バーの「文字」が入っている。
    pub on: bool,
    pub edit: Option<Edit>,
    notice: Option<&'static str>,
    /// 保存できたときの知らせ（使ったフォント入り）。
    done: Option<String>,
    /// 古い読み込みの結果を捨てる番号。
    generation: u64,
}

pub struct Edit {
    page: usize,
    block: TextBlock,
    /// `block` を読み取ったときのファイルの中身。
    data: Arc<Vec<u8>>,
    pub input: LineInput,
    style: TextStyle,
    font: FontChoice,
}

impl Edit {
    fn changed(&self) -> bool {
        self.input.committed() != block_text(&self.block)
            || self.style != TextStyle::default()
            || self.font != FontChoice::Auto
    }
}

impl PdfApp {
    pub(crate) fn text_toggle(&mut self, cx: &mut Context<Self>) {
        if self.saving || self.text_keep(cx) {
            return;
        }
        let on = !self.text.on && !self.panels.reader && matches!(self.state, State::Ready(_));
        self.text_off();
        self.text.on = on;
        if on {
            self.annot.menu = false;
            self.annot.tool = None;
            self.annot.selected = None;
        }
        cx.notify();
    }

    /// 適用していない段落の変更があれば、知らせて `true`（呼んだ側は捨てる操作をやめる）。
    pub(crate) fn text_keep(&mut self, cx: &mut Context<Self>) -> bool {
        let keep = self.text.edit.as_ref().is_some_and(Edit::changed);
        if keep {
            self.text.notice = Some(UNAPPLIED_HINT);
            cx.notify();
        }
        keep
    }

    pub(crate) fn text_off(&mut self) {
        self.text.on = false;
        self.text.notice = None;
        self.text.done = None;
        self.text_close();
    }

    pub(crate) fn text_close(&mut self) {
        self.text.generation += 1;
        self.text.edit = None;
        if self.field == Field::Text {
            self.field = Field::None;
        }
    }

    /// 編集してよいか。だめなら理由を出す。
    fn text_ready(&mut self, cx: &mut Context<Self>) -> Option<PathBuf> {
        if !self.form_commit() {
            return None;
        }
        if !matches!(self.state, State::Ready(_)) || self.panels.reader || self.external_now(cx) {
            return None;
        }
        let why = if self.saving || self.sign.is_some() {
            BUSY_TEXT
        } else if self.unsaved() {
            // 開き直すと、未保存の注釈と記入が消える。
            SAVE_FIRST_TEXT
        } else if let Some(path) = self.path.clone() {
            return Some(path);
        } else {
            NO_PATH_TEXT
        };
        self.error = Some(why);
        cx.notify();
        None
    }

    /// ページを押した: その位置の段落を裏で読んで、入力欄を開く。
    pub(crate) fn text_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let State::Ready(v) = &self.state else {
            return;
        };
        let Some(cb) = self.canvas_bounds.get() else {
            return;
        };
        let (ox, oy): (f32, f32) = (cb.origin.x.into(), cb.origin.y.into());
        let pos = (f32::from(e.position.x) - ox, f32::from(e.position.y) - oy);
        let layout = v.layout();
        let off_x = ((self.view_px.0 - layout.width) / 2.0).max(0.0) - v.scroll.0;
        let Some(b) = annotate_ui::box_at(&layout.boxes, off_x, v.scroll.1, pos) else {
            return;
        };
        let page = b.page;
        let at = annotate_ui::to_display(b, v.doc.sizes[page], off_x, v.scroll.1, pos);
        // 打ちかけの変更を、ほかを押しただけで捨てない。
        if self.text_keep(cx) {
            return;
        }
        let Some(path) = self.text_ready(cx) else {
            return;
        };
        self.text_close();
        self.error = None;
        self.text.notice = None;
        self.text.done = None;
        let generation = self.text.generation;
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { load(&path, page) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                if app.text.generation != generation {
                    return;
                }
                match r {
                    Err(t) => app.error = Some(t),
                    Ok((data, mut blocks)) => match hit(&blocks, at) {
                        None => app.text.notice = Some(NO_TEXT_HINT),
                        Some(i) => {
                            let block = blocks.swap_remove(i);
                            app.text.edit = Some(Edit {
                                page,
                                input: LineInput::new(block_text(&block)),
                                block,
                                data,
                                style: TextStyle::default(),
                                font: FontChoice::Auto,
                            });
                            app.field = Field::Text;
                            window.focus(&app.focus, cx);
                        }
                    },
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// 入力欄の Enter と Esc。扱ったら true（ほかのキーは `field_key`）。
    pub(crate) fn text_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .text
            .edit
            .as_ref()
            .is_none_or(|e| e.input.is_composing())
        {
            return false;
        }
        match event.keystroke.key.as_str() {
            "enter" => self.text_apply(window, cx),
            "escape" => {
                if !self.saving {
                    self.text_close();
                    self.text.notice = None;
                    self.text.done = None;
                    cx.notify();
                }
            }
            _ => return false,
        }
        true
    }

    /// 裏で書き直し → 署名があれば確認 → 書き込み。
    fn text_apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.text_ready(cx) else {
            return;
        };
        let Some(e) = &self.text.edit else {
            return;
        };
        let (page, block, data) = (e.page, e.block.clone(), Arc::clone(&e.data));
        let (style, font) = (e.style, e.font);
        let text = e.input.committed();
        let backup = !self.backed_up;
        self.saving = true;
        self.error = None;
        self.text.notice = None;
        self.text.done = None;
        self.annot.status = Some("保存しています…");
        cx.spawn_in(window, async move |this, cx| {
            let source = Arc::clone(&data);
            let built = cx
                .background_executor()
                .spawn(async move {
                    Ok::<_, &'static str>(match apply(&source, page, &block, &text, style, font)? {
                        Applied::Built {
                            bytes,
                            signed,
                            notice,
                            font,
                        } => {
                            // 開けない結果は書かない。
                            let doc = page_view::document(Arc::new(bytes.clone()))
                                .map_err(|_| super::UNSUPPORTED_TEXT)?;
                            Ok((bytes, signed, notice, font, doc))
                        }
                        other => Err(other),
                    })
                })
                .await;
            let (bytes, signed, notice, font, doc) = match built {
                Ok(Ok(x)) => x,
                other => {
                    let _ = this.update(cx, |app, cx| {
                        app.saving = false;
                        app.annot.status = None;
                        match other {
                            Err(t) => app.error = Some(t),
                            Ok(Err(Applied::Overflow)) => app.text.notice = Some(OVERFLOW_TEXT),
                            _ => app.text_close(),
                        }
                        cx.notify();
                    });
                    return;
                }
            };
            if signed {
                let answer = this.update_in(cx, |_, window, cx| {
                    window.prompt(
                        gpui::PromptLevel::Warning,
                        SIGNED_TITLE,
                        Some(SIGNED_DETAIL),
                        &[
                            gpui::PromptButton::ok("続ける"),
                            gpui::PromptButton::cancel("キャンセル"),
                        ],
                        cx,
                    )
                });
                let go = match answer {
                    Ok(a) => a.await == Ok(0),
                    Err(_) => false,
                };
                if !go {
                    let _ = this.update(cx, |app, cx| {
                        app.saving = false;
                        app.annot.status = None;
                        cx.notify();
                    });
                    return;
                }
            }
            let r = cx
                .background_executor()
                .spawn(async move { commit(&path, &data, &bytes, backup) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let ok = r.is_ok();
                app.page_done(r.map(|()| Some(doc)), page, cx);
                if ok {
                    app.annot.status = Some(DONE_TEXT);
                    app.text.notice = notice;
                    app.text.done = Some(done_text(&font));
                    // 消した文字が残るのは見落とせないので、幅に関係なく出る帯にも出す。
                    if notice == Some(RESIDUE_NOTICE) {
                        app.error = notice;
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn text_style(&mut self, window: &mut Window, cx: &mut Context<Self>, f: impl Fn(&mut Edit)) {
        if let Some(e) = &mut self.text.edit {
            f(e);
            self.text.notice = None;
            self.text.done = None;
            self.field = Field::Text;
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// 道具バーの下の帯（案内と結果の通知）。
    pub(crate) fn text_bar(&self) -> Option<gpui::Div> {
        self.text.on.then(|| {
            div()
                .flex_none()
                .min_h(px(28.0))
                .px_2()
                .flex()
                .items_center()
                .bg(theme::PANEL)
                .border_b_1()
                .border_color(theme::BORDER)
                .text_sm()
                .child(match (&self.text.done, self.text.notice) {
                    (_, Some(n)) => SharedString::from(n),
                    (Some(d), None) => SharedString::from(d.clone()),
                    _ => SharedString::from(PICK_HINT),
                })
        })
    }

    /// 編集中の段落の枠（ページの中の位置。`scale` は pt から画面の px）。
    pub(crate) fn text_outline(&self, b: &view_mode::PageBox, scale: f32) -> Option<gpui::Div> {
        let e = self.text.edit.as_ref().filter(|e| e.page == b.page)?;
        let lines = &e.block.lines;
        let (first, last) = (lines.first()?, lines.last()?);
        let x0 = lines.iter().map(|l| l.x0).fold(f64::INFINITY, f64::min) as f32;
        let x1 = lines.iter().map(|l| l.x1).fold(f64::NEG_INFINITY, f64::max) as f32;
        let top = (first.baseline - first.font_size) as f32;
        let bottom = (last.baseline + 0.35 * last.font_size) as f32;
        Some(
            div()
                .absolute()
                .left(px(x0 * scale))
                .top(px(top * scale))
                .w(px((x1 - x0) * scale))
                .h(px((bottom - top) * scale))
                .border_1()
                .border_color(theme::ACCENT),
        )
    }

    /// 段落の入力欄（画面の下に重ねる）。
    pub(crate) fn text_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let e = self.text.edit.as_ref()?;
        let (entity, focus, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        let text = e.input.text();
        let (before, after) = text.split_at(e.input.cursor().min(text.len()));
        // 段落は長いので、カーソルを文字として挟んで折り返して出す。
        let shown = format!("{before}\u{2502}{after}");
        let field = div()
            .id("text-field")
            .relative()
            .max_h(px(160.0))
            .overflow_y_scroll()
            .p_1()
            .border_1()
            .border_color(theme::ACCENT)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, window, cx| app.text_style(window, cx, |_| {})),
            )
            .child(
                div()
                    .when(e.input.is_composing(), |d| d.underline())
                    .child(SharedString::from(shown)),
            )
            .child(
                canvas(
                    move |b, _, _| cell.set(Some(b)),
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                    },
                )
                .absolute()
                .size_full(),
            );
        let size = e
            .style
            .font_size
            .or(e.block.lines.first().map(|l| l.font_size))
            .unwrap_or(12.0);
        let mut tools = panel::row()
            .flex_wrap()
            .child(panel::hint(format!("大きさ {size:.1}")));
        for (id, label, delta) in [
            ("text-smaller", "小さく", -1.0),
            ("text-larger", "大きく", 1.0),
        ] {
            tools = tools.child(panel::button(id, label).on_click(cx.listener(
                move |app, _, window, cx| {
                    app.text_style(window, cx, |e| {
                        e.style.font_size = Some(step_size(size, delta));
                    })
                },
            )));
        }
        for (i, (name, c)) in annotate_ui::PALETTE.into_iter().enumerate() {
            let color = c.map(f64::from);
            tools = tools.child(
                panel::button(("text-color", i), name)
                    .when(e.style.color == Some(color), marked)
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.text_style(window, cx, |e| e.style.color = Some(color))
                    })),
            );
        }
        let mut fonts = panel::row().flex_wrap();
        for (i, (font, name)) in font_choices().into_iter().enumerate() {
            fonts = fonts.child(
                panel::button(("text-font", i), name)
                    .when(e.font == font, marked)
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.text_style(window, cx, |e| e.font = font)
                    })),
            );
        }
        let card = div()
            .absolute()
            .bottom(px(8.0))
            .left(px(8.0))
            .right(px(8.0))
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .bg(theme::PANEL)
            .border_1()
            .border_color(theme::BORDER)
            .rounded_md()
            .occlude()
            .when(e.block.unit == EditUnit::SingleLine, |d| {
                d.child(panel::hint(SINGLE_LINE_NOTICE))
            })
            .child(field)
            .child(tools)
            .child(fonts)
            .child(panel::hint(
                "文字は Noto Sans JP で入ります（元が明朝などのときは、見つかった OS の書体を使います）。色は指定しなければ黒になります",
            ))
            .child(
                panel::row()
                    .child(
                        panel::button("text-apply", "適用（Enter）")
                            .on_click(cx.listener(|app, _, window, cx| app.text_apply(window, cx))),
                    )
                    .child(
                        panel::button("text-cancel", "やめる（Esc）").on_click(cx.listener(
                            |app, _, _, cx| {
                                if !app.saving {
                                    app.text_close();
                                    cx.notify();
                                }
                            },
                        )),
                    ),
            );
        Some(self.modal_card(card, cx))
    }
}
