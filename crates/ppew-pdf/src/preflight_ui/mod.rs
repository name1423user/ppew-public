//! 「出す前の点検」のダイアログ（UX-02）。調べるのは `ppew_pdfcore::preflight`。知らせるだけで何も直さない。
// mutants: untested — GPUI の要素の組み立て（道は window テストで見る）

use std::sync::Arc;

use gpui::{Context, Div, div, prelude::*, px};
use ppew_pdfcore::load::{Limits, open_lopdf, open_lopdf_with_password};
use ppew_pdfcore::preflight::{Finding, Place, check};
use ppew_ui::button;

use crate::screen::{self, APP, note};
use crate::{PdfApp, State, ui_layout};

const LIST_MAX: usize = 500;

#[derive(Default)]
pub struct Ui {
    /// 開いていれば中身。調べている間は None。失敗は Err。
    dialog: Option<Option<Result<Vec<Finding>, ()>>>,
    /// 閉じた後に届いた結果を捨てるための番号。
    generation: u64,
}

impl Ui {
    pub(crate) fn open(&self) -> bool {
        self.dialog.is_some()
    }
}

impl PdfApp {
    pub(crate) fn preflight_open(&mut self, cx: &mut Context<Self>) {
        if !self.form_commit() || !self.prop_commit() {
            return;
        }
        let State::Ready(v) = &self.state else {
            return;
        };
        let (bytes, password) = (Arc::clone(&v.doc.bytes), self.password.clone());
        let annotations = self.annot.model.annotations.clone();
        self.preflight.generation += 1;
        let generation = self.preflight.generation;
        self.preflight.dialog = Some(None);
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    let limits = Limits::default();
                    let doc = match password {
                        Some(p) => open_lopdf_with_password(&bytes, p, &limits).map_err(|_| ())?,
                        None => open_lopdf(&bytes, "", &limits).map_err(|_| ())?,
                    };
                    check(&doc, &annotations).map_err(|_| ())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.preflight.generation == generation && app.preflight.open() {
                    app.preflight.dialog = Some(Some(found));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn preflight_close(&mut self, cx: &mut Context<Self>) {
        self.preflight.dialog = None;
        cx.notify();
    }

    fn preflight_go(&mut self, place: Place, cx: &mut Context<Self>) {
        self.preflight_close(cx);
        match place {
            Place::Annotation(i) => self.annot_go(i, cx),
            Place::Page(p) => self.go_to(p, cx),
            Place::Attachments => self.open_left(ui_layout::LeftTab::Attachments, cx),
            Place::Document => {}
        }
    }

    pub(crate) fn preflight_view(&self, cx: &mut Context<Self>) -> Option<Div> {
        let found = self.preflight.dialog.as_ref()?;
        let mut list = div()
            .id("pre-list")
            .max_h(px(320.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(6.0));
        let mut total = 0;
        match found {
            None => list = list.child(note("調べています…")),
            Some(Err(())) => list = list.child(note("この PDF は調べられませんでした")),
            Some(Ok(v)) if v.is_empty() => {
                list = list.child(note("注釈・添付・作成者の名前は見つかりませんでした"));
            }
            Some(Ok(v)) => {
                total = v.len();
                for (i, f) in v.iter().take(LIST_MAX).enumerate() {
                    let place = f.place;
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().flex_1().min_w_0().child(f.message.clone()))
                            .children((place != Place::Document).then(|| {
                                button::normal(("pre-go", i), "そこへ", APP).on_click(
                                    cx.listener(move |app, _, _, cx| app.preflight_go(place, cx)),
                                )
                            })),
                    );
                }
            }
        }
        let card = screen::card("出す前の点検")
            .w(px(560.0))
            .child(list)
            .children(ui_layout::more_note(total, LIST_MAX).map(note))
            .child(note("知らせるだけで、PDF は変えません。"))
            .child(
                screen::button_row().child(
                    button::normal("pre-close", "閉じる（Esc）", APP)
                        .on_click(cx.listener(|app, _, _, cx| app.preflight_close(cx))),
                ),
            );
        Some(screen::backdrop(self.modal_card(card, cx)))
    }
}
