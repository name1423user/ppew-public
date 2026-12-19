//! OCR の画面と配線。決まりは親モジュール。ここは GPUI の窓・非同期の結線だけ。
// mutants: untested — GPUI の Window・Context が要る配線（決まりは親モジュールでテスト済み）。手動確認待ち

use std::sync::Arc;

use gpui::{Context, Window, div, prelude::*, px};
use ppew_pdfcore::load::Limits;
use ppew_pdfcore::save::has_signatures;
use ppew_ui::{panel, theme};

use super::{
    BROKEN_TEXT, BUSY_TEXT, LANGUAGE_TEXT, NO_PATH_TEXT, PREPARING_TEXT, Page, SAVE_FIRST_TEXT,
    SIGNED_DETAIL, is_warm, layered_pages, process, summary,
};
use crate::page_list::{SIGNED_TITLE, commit, read_pdf};
use crate::{PdfApp, State, page_view};

#[derive(Default)]
pub struct Ui {
    /// 道具バーの「OCR」が入っている。
    pub open: bool,
    /// 実行中の（済んだページ数, 全ページ数）。
    job: Option<(usize, usize)>,
    notice: Option<String>,
    /// やめたあとの結果を捨てる番号。
    generation: u64,
}

impl PdfApp {
    pub(crate) fn ocr_toggle(&mut self, cx: &mut Context<Self>) {
        // 実行中は進み具合と「やめる」を隠さない。
        if self.ocr.job.is_some() || self.text_keep(cx) {
            return;
        }
        let open = !self.ocr.open && !self.panels.reader && matches!(self.state, State::Ready(_));
        self.text_off();
        self.ocr.open = open;
        self.ocr.notice = None;
        cx.notify();
    }

    pub(crate) fn ocr_running(&self) -> bool {
        self.ocr.job.is_some()
    }

    /// 実行中ならやめる（何も書かない）。
    pub(crate) fn ocr_cancel(&mut self, cx: &mut Context<Self>) {
        if self.ocr.job.take().is_some() {
            self.ocr.generation += 1;
            self.saving = false;
            self.annot.status = None;
            self.ocr.notice = Some("文字認識をやめました。ファイルは変えていません".into());
            cx.notify();
        }
    }

    fn ocr_end(&mut self, notice: Option<String>, cx: &mut Context<Self>) {
        self.ocr.job = None;
        self.ocr.notice = notice;
        self.saving = false;
        self.annot.status = None;
        cx.notify();
    }

    fn ocr_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Ready(_))
            || self.panels.reader
            || self.ocr.job.is_some()
            || !self.form_commit()
            || self.text_keep(cx)
            || self.external_now(cx)
        {
            return;
        }
        let why = if self.saving || self.sign.is_some() || self.sig_placing() {
            BUSY_TEXT
        } else if self.unsaved() {
            // 開き直すと、未保存の注釈と記入が消える。
            SAVE_FIRST_TEXT
        } else if let Some(path) = self.path.clone() {
            self.text_off();
            self.error = None;
            self.ocr.notice = None;
            self.ocr.job = Some((0, 0));
            // 認識の間に編集すると、開き直しで消える。
            self.saving = true;
            let generation = self.ocr.generation;
            let backup = !self.backed_up;
            cx.spawn_in(window, async move |this, cx| {
                let file = path.clone();
                let loaded = cx
                    .background_executor()
                    .spawn(async move {
                        let data = Arc::new(read_pdf(&file)?);
                        let doc =
                            page_view::document(Arc::clone(&data)).map_err(|_| BROKEN_TEXT)?;
                        // 確かめられないときは、署名があるとして聞く。
                        let signed = has_signatures(&data, &Limits::default()).unwrap_or(true);
                        let layered = Arc::new(layered_pages(&data).ok_or(BROKEN_TEXT)?);
                        Ok::<_, &'static str>((data, doc, signed, layered))
                    })
                    .await;
                let (original, doc, signed, layered) = match loaded {
                    Ok(x) => x,
                    Err(t) => {
                        let _ = this.update(cx, |app, cx| {
                            if app.ocr.generation == generation {
                                app.ocr_end(Some(t.into()), cx);
                            }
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
                        let _ = this.update(cx, |app, cx| app.ocr_cancel(cx));
                        return;
                    }
                }
                let total = doc.sizes.len();
                let mut data = Arc::clone(&original);
                let (mut added, mut skipped, mut failed) = (0, 0, 0);
                for page in 0..total {
                    let go = this.update(cx, |app, cx| {
                        let go = app.ocr.generation == generation;
                        if go {
                            app.ocr.job = Some((page, total));
                            cx.notify();
                        }
                        go
                    });
                    if !matches!(go, Ok(true)) {
                        return;
                    }
                    let (d, bytes, l) = (doc.clone(), Arc::clone(&data), Arc::clone(&layered));
                    let r = cx
                        .background_executor()
                        .spawn(async move { process(&d, &bytes, page, &l) })
                        .await;
                    match r {
                        Ok(Page::Added(bytes)) => {
                            data = Arc::new(bytes);
                            added += 1;
                        }
                        Ok(Page::Skipped) => skipped += 1,
                        Ok(Page::Failed) => failed += 1,
                        Err(t) => {
                            let _ = this.update(cx, |app, cx| {
                                if app.ocr.generation == generation {
                                    app.ocr_end(Some(t), cx);
                                }
                            });
                            return;
                        }
                    }
                }
                let done = summary(added, skipped, failed);
                // ここからは書き込むので、やめられない（`job` を消して「やめる」を隠す）。
                let go = this.update(cx, |app, cx| {
                    if app.ocr.generation != generation {
                        return false;
                    }
                    if added == 0 {
                        app.ocr_end(Some(done.clone()), cx);
                        return false;
                    }
                    app.ocr.job = None;
                    app.annot.status = Some("保存しています…");
                    cx.notify();
                    true
                });
                if !matches!(go, Ok(true)) {
                    return;
                }
                let r = cx
                    .background_executor()
                    .spawn(async move {
                        // 開けない結果は書かない。
                        let doc =
                            page_view::document(Arc::clone(&data)).map_err(|_| BROKEN_TEXT)?;
                        commit(&path, &original, &data, backup)?;
                        Ok(Some(doc))
                    })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    let ok = r.is_ok();
                    let page = match &app.state {
                        State::Ready(v) => v.current,
                        _ => 0,
                    };
                    app.page_done(r, page, cx);
                    if ok {
                        app.annot.status = None;
                        app.ocr.notice = Some(done);
                    }
                });
            })
            .detach();
            cx.notify();
            return;
        } else {
            NO_PATH_TEXT
        };
        self.ocr.notice = Some(why.into());
        cx.notify();
    }

    /// 道具バーの下の帯（言語・開始・進み具合・結果）。
    pub(crate) fn ocr_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if !self.ocr.open {
            return None;
        }
        let bar = div()
            .flex_none()
            .min_h(px(28.0))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER)
            .text_sm()
            .child(LANGUAGE_TEXT);
        Some(match self.ocr.job {
            Some((done, total)) => bar
                .child(if done == 0 && !is_warm() {
                    PREPARING_TEXT.to_string()
                } else if total == 0 {
                    "読み込み中…".to_string()
                } else {
                    format!("文字認識中… {} / {total} ページ", done + 1)
                })
                .child(
                    panel::button("ocr-cancel", "やめる")
                        .on_click(cx.listener(|app, _, _, cx| app.ocr_cancel(cx))),
                ),
            None => bar
                .child(
                    panel::button("ocr-start", "文字認識を始める")
                        .on_click(cx.listener(|app, _, window, cx| app.ocr_start(window, cx))),
                )
                .children(self.ocr.notice.clone()),
        })
    }
}
