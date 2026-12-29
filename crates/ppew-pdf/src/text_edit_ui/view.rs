//! 文字の編集の画面と配線（PD-M4-4b）。決まりは親モジュール。ここは GPUI の窓・非同期の結線だけ。
// mutants: untested — GPUI の Window・Context が要る配線（決まりは親モジュールでテスト済み）。手動確認待ち

use crate::screen::{self, APP};
use ppew_ui::line_input::with_caret;
use ppew_ui::{button, notice};
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    Context, Div, ElementInputHandler, KeyDownEvent, MouseButton, MouseDownEvent, SharedString,
    Stateful, Window, canvas, div, prelude::*, px,
};
use ppew_pdfcore::text_edit::{
    Align, EditUnit, FontChoice, SINGLE_LINE_NOTICE, TextBlock, TextStyle, block_text, font_choices,
};
use ppew_ui::line_input::LineInput;
use ppew_ui::shell::{stepper_with, zoom_button};
use ppew_ui::{icon, side};

use ppew_pdfcore::text_edit::RESIDUE_NOTICE;

use super::{
    Applied, BUSY_TEXT, COLLIDE_TEXT, DONE_TEXT, NO_PATH_TEXT, NO_TEXT_HINT, OVERFLOW_TEXT,
    PICK_HINT, SAVE_FIRST_TEXT, UNAPPLIED_HINT, apply, done_text, open_block, step_size,
};
use crate::page_list::{SIGNED_DETAIL, commit};
use crate::{Field, PdfApp, State, annotate_ui, page_view, view_mode};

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
    /// 大きさの数字を打っている間の欄（打った字はこちらに入る）。
    pub size_input: Option<LineInput>,
    pub style: TextStyle,
    font: FontChoice,
    /// 開いたときの（太字, 揃え）。同じ値に戻した指定は「変えない」にする。
    found: (bool, Align),
}

impl Edit {
    /// 打った字が入る欄。
    pub(crate) fn active_input(&mut self) -> &mut LineInput {
        self.size_input.as_mut().unwrap_or(&mut self.input)
    }

    /// いまの文字の大きさ（pt）。
    fn size(&self) -> f64 {
        self.style
            .font_size
            .or(self.block.lines.first().map(|l| l.font_size))
            .unwrap_or(12.0)
    }

    /// 打ちかけの大きさを決める。数でない・0 以下なら変えない。
    fn commit_size(&mut self) {
        let Some(typed) = self.size_input.take() else {
            return;
        };
        // 全角の数字でも打てるようにする。
        let typed: String = typed
            .committed()
            .trim()
            .chars()
            .map(|c| match c {
                '０'..='９' => char::from(b'0' + (u32::from(c) - u32::from('０')) as u8),
                '．' => '.',
                c => c,
            })
            .collect();
        match typed.parse::<f64>() {
            Ok(v)
                if v > 0.0
                    && v.is_finite()
                    && format!("{v:.1}") != format!("{:.1}", self.size()) =>
            {
                self.style.font_size = Some(step_size(v, 0.0));
            }
            _ => {}
        }
    }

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
        let on = !self.text.on
            && !self.panels.reader
            && self.lock.is_none()
            && matches!(self.state, State::Ready(_));
        self.text_off();
        self.text.on = on;
        if on {
            // 編集の道具は右の欄にある。
            self.panels.right = true;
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

    /// 適用していない段落の打ちかけ（終了のときに退避する）。
    pub(crate) fn text_typed(&self) -> Option<String> {
        let edit = self.text.edit.as_ref().filter(|e| e.changed())?;
        Some(edit.input.committed())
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
                .spawn(async move { open_block(&path, page, at) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                if app.text.generation != generation {
                    return;
                }
                match r {
                    Err(t) => app.error = Some(t),
                    Ok(None) => app.text.notice = Some(NO_TEXT_HINT),
                    Ok(Some((data, block, found))) => {
                        app.text.edit = Some(Edit {
                            page,
                            input: LineInput::new(block_text(&block)),
                            size_input: None,
                            block,
                            data,
                            style: TextStyle::default(),
                            font: FontChoice::Auto,
                            found,
                        });
                        app.field = Field::Text;
                        app.panels.right = true;
                        window.focus(&app.focus, cx);
                    }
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
            .is_none_or(|e| e.size_input.as_ref().unwrap_or(&e.input).is_composing())
        {
            return false;
        }
        // 大きさを打っている間の Enter は大きさを決め、Esc は打つ前に戻る（段落は閉じない）。
        if let Some(e) = &mut self.text.edit
            && e.size_input.is_some()
        {
            match event.keystroke.key.as_str() {
                "enter" => e.commit_size(),
                "escape" => e.size_input = None,
                _ => return false,
            }
            cx.notify();
            return true;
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
        let Some(e) = &mut self.text.edit else {
            return;
        };
        e.commit_size();
        let (page, block, data) = (e.page, e.block.clone(), Arc::clone(&e.data));
        let (style, font) = (e.style, e.font);
        let text = e.input.committed();
        let overflow = if block.lines.len() == 1 {
            COLLIDE_TEXT
        } else {
            OVERFLOW_TEXT
        };
        // 全体の書き換えは、前に控えを取っていても毎回取る。
        let backup = true;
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
                            Ok(Err(Applied::Overflow)) => app.text.notice = Some(overflow),
                            _ => app.text_close(),
                        }
                        cx.notify();
                    });
                    return;
                }
            };
            let (path, backup) = if signed {
                let go = crate::sign_ui::ask_signed(
                    &this,
                    cx,
                    SIGNED_DETAIL,
                    path.clone(),
                    Arc::clone(&data),
                    backup,
                )
                .await;
                let Some(go) = go else {
                    let _ = this.update(cx, |app, cx| {
                        app.saving = false;
                        app.annot.status = None;
                        cx.notify();
                    });
                    return;
                };
                go
            } else {
                (path, backup)
            };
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
            e.commit_size();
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
            let text = match (&self.text.done, self.text.notice) {
                (_, Some(n)) => SharedString::from(n),
                (Some(d), None) => SharedString::from(d.clone()),
                _ => SharedString::from(PICK_HINT),
            };
            notice::message(notice::Kind::Info, text)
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
        let [x0, top, x1, bottom] = first
            .display_rect([x0, top, x1, bottom].map(f64::from))
            .map(|v| v as f32);
        Some(
            div()
                .absolute()
                .left(px(x0 * scale))
                .top(px(top * scale))
                .w(px((x1 - x0) * scale))
                .h(px((bottom - top) * scale))
                .border_1()
                .border_color(APP.accent),
        )
    }

    /// 右の欄の「文字を直す」。
    pub(crate) fn text_panel(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let section = side::section("文字を直す");
        let body = match &self.text.edit {
            None => section.child(screen::note("直したい段落を押してください")),
            Some(e) => self.text_controls(section, e, cx),
        };
        self.modal_card(
            div()
                .id("text-panel")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(body),
            cx,
        )
    }

    fn text_controls(&self, section: Div, e: &Edit, cx: &mut Context<Self>) -> Div {
        let (entity, focus, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        let field = ppew_ui::a11y::named(div().id("text-field"), gpui::Role::TextInput, "直す文字")
            .aria_value(e.input.text().to_string())
            .debug_selector(|| "text-field".into())
            .relative()
            .max_h(px(200.0))
            .overflow_y_scroll()
            .p_1()
            .border_1()
            .border_color(APP.accent)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, window, cx| app.text_style(window, cx, |_| {})),
            )
            .child(
                div()
                    .when(e.input.is_composing(), |d| d.underline())
                    // 段落は長いので、カーソルを文字として挟んで折り返して出す。
                    .child(with_caret(&e.input, APP.tint)),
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
        let size = e.size();
        let size_step = |id: &'static str, glyph, name, delta: f64| {
            zoom_button(id, glyph, name, APP).on_click(cx.listener(move |app, _, window, cx| {
                app.text_style(window, cx, |e| {
                    e.style.font_size = Some(step_size(size, delta));
                })
            }))
        };
        let number =
            ppew_ui::a11y::named(div().id("text-size"), gpui::Role::TextInput, "文字の大きさ")
                .debug_selector(|| "text-size".into())
                .min_w(px(44.))
                .flex()
                .justify_center()
                .cursor_text()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, window, cx| {
                        app.text_style(window, cx, |e| {
                            let mut i = LineInput::new(format!("{:.1}", e.size()));
                            i.select_all();
                            e.size_input = Some(i);
                        })
                    }),
                );
        let number = match &e.size_input {
            Some(i) => number.child(with_caret(i, APP.tint)),
            None => number.child(format!("{size:.1}")),
        };
        let sizes = stepper_with(
            number,
            size_step("text-smaller", icon::MINUS, "小さく", -1.0),
            size_step("text-larger", icon::PLUS, "大きく", 1.0),
        );

        let bold = e.style.bold.unwrap_or(match e.font {
            FontChoice::Regular | FontChoice::Italic => false,
            FontChoice::Bold | FontChoice::BoldItalic => true,
            _ => e.found.0,
        });
        let bold_button = side::pick().child(
            side::pick_icon("text-bold", icon::BOLD, "太字", bold, APP).on_click(cx.listener(
                move |app, _, window, cx| {
                    app.text_style(window, cx, |e| {
                        // 開いたときのままの書体なら、元に戻した指定は「変えない」。
                        let same = e.font == FontChoice::Auto && e.found.0 != bold;
                        e.style.bold = (!same).then_some(!bold);
                    })
                },
            )),
        );

        let mut colors = screen::row();
        for (i, (name, c)) in annotate_ui::PALETTE.into_iter().enumerate() {
            let color = c.map(f64::from);
            let rgb = gpui::Rgba {
                r: c[0],
                g: c[1],
                b: c[2],
                a: 1.0,
            };
            let on = e.style.color == Some(color);
            colors = colors.child(
                side::swatch(("text-color", i), rgb, name, on, APP).on_click(cx.listener(
                    move |app, _, window, cx| {
                        app.text_style(window, cx, |e| e.style.color = Some(color))
                    },
                )),
            );
        }

        let single = e.block.unit == EditUnit::SingleLine;
        let align = e.style.align.unwrap_or(e.found.1);
        let mut aligns = side::pick();
        for (id, glyph, name, value) in [
            ("text-left", icon::ALIGN_LEFT, "左揃え", Align::Left),
            ("text-center", icon::ALIGN_CENTER, "中央揃え", Align::Center),
            ("text-right", icon::ALIGN_RIGHT, "右揃え", Align::Right),
        ] {
            aligns = aligns.child(
                side::pick_icon(id, glyph, name, align == value, APP).on_click(cx.listener(
                    move |app, _, window, cx| {
                        app.text_style(window, cx, |e| {
                            e.style.align = (value != e.found.1).then_some(value);
                        })
                    },
                )),
            );
        }

        let mut fonts = screen::row().flex_wrap();
        // 太字は上の切り替えで選ぶ（同じ操作を2か所に置かない）。
        let choices = font_choices()
            .into_iter()
            .filter(|(f, _)| !matches!(f, FontChoice::Bold | FontChoice::BoldItalic));
        for (i, (font, name)) in choices.enumerate() {
            fonts = fonts.child(
                screen::chip(("text-font", i), name, e.font == font).on_click(cx.listener(
                    move |app, _, window, cx| app.text_style(window, cx, |e| e.font = font),
                )),
            );
        }

        section
            .text_size(px(12.0))
            .when(single, |d| d.child(screen::note(SINGLE_LINE_NOTICE)))
            .child(field)
            .child(side::row("大きさ", sizes))
            .child(side::row("太字", bold_button))
            .child(side::row("揃え", aligns))
            .child(side::row("色", colors.flex_wrap()))
            .child(fonts)
            .when(bold && matches!(e.font, FontChoice::System(_)), |d| {
                d.child(screen::note(
                    "選んだ書体に太字が無いときは、Noto Sans JP の太字で入ります",
                ))
            })
            .child(screen::note(
                "文字は Noto Sans JP で入ります（元が明朝などのときは、見つかった OS の書体を使います）。色は指定しなければ元の色のままです",
            ))
            .child(
                screen::row()
                    .flex_wrap()
                    .child(
                        button::primary("text-apply", "適用（Enter）", APP)
                            .on_click(cx.listener(|app, _, window, cx| app.text_apply(window, cx))),
                    )
                    .child(
                        button::normal("text-cancel", "やめる（Esc）", APP).on_click(cx.listener(
                            |app, _, _, cx| {
                                if !app.saving {
                                    app.text_close();
                                    cx.notify();
                                }
                            },
                        )),
                    ),
            )
    }
}
