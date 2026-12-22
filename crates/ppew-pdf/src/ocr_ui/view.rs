//! OCR の画面と配線。決まりは親モジュール。ここは GPUI の窓・非同期の結線だけ。
// mutants: untested — GPUI の Window・Context が要る配線（決まりは親モジュールでテスト済み）。手動確認待ち

use crate::screen::APP;
use std::sync::{Arc, Weak};

use gpui::{Context, Div, Window, div, prelude::*, px, relative};
use ppew_ocr::Languages;
use ppew_pdfcore::load::Limits;
use ppew_pdfcore::save::has_signatures;
use ppew_pdfcore::search::SearchHit;
use ppew_pdfcore::text_layer::OcrLine;
use ppew_ui::{button, side, theme};

use super::{
    BROKEN_TEXT, BUSY_TEXT, LIST_MAX, NO_PATH_TEXT, PRIVACY_TEXT, Page, Progress, Range,
    SAVE_FIRST_TEXT, SIGNED_DETAIL, is_warm, layered_pages, process, summary,
};
use crate::page_list::{SIGNED_TITLE, commit, read_pdf};
use crate::screen::note;
use crate::{PdfApp, State, page_view, ui_layout, view_mode};

#[derive(Default)]
pub struct Ui {
    /// 道具バーの「OCR」が入っている。
    pub open: bool,
    pub(crate) range: Range,
    pub(crate) languages: Languages,
    /// 実行中の進み具合。
    pub(crate) job: Option<Progress>,
    pub(crate) notice: Option<String>,
    /// 最後に読み取った行（ページ, 行）。文字は画面の一覧にだけ出す。
    pub(crate) found: Vec<(usize, OcrLine)>,
    /// `found` を読み取った中身。書き換わったら一覧を出さない。
    pub(crate) found_for: Weak<Vec<u8>>,
    /// 一覧で選んだ行。
    pub(crate) selected: Option<usize>,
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
        // 設定と結果は右の欄に出す。
        self.panels.right |= open;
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
            self.ocr.job = Some(Progress::default());
            // 認識の間に編集すると、開き直しで消える。
            self.saving = true;
            let generation = self.ocr.generation;
            let (range, languages) = (self.ocr.range, self.ocr.languages);
            let current = match &self.state {
                State::Ready(v) => v.current,
                _ => 0,
            };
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
                let targets = range.pages(current, doc.sizes.len());
                let total = targets.len();
                let mut found = Vec::new();
                let mut data = Arc::clone(&original);
                let (mut added, mut skipped, mut failed) = (0, 0, 0);
                for (done, page) in targets.enumerate() {
                    let go = this.update(cx, |app, cx| {
                        let go = app.ocr.generation == generation;
                        if go {
                            app.ocr.job = Some(Progress { done, total, page });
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
                        .spawn(async move { process(&d, &bytes, page, &l, languages) })
                        .await;
                    match r {
                        Ok(Page::Added(bytes, lines)) => {
                            found.extend(lines.into_iter().map(|l| (page, l)));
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
                let found_for = Arc::downgrade(&data);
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
                        app.ocr.found = found;
                        app.ocr.found_for = found_for;
                        app.ocr.selected = None;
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

    /// 一覧に出す行。読み取ったあとに中身が書き換わっていたら空。
    fn ocr_found(&self) -> &[(usize, OcrLine)] {
        match &self.state {
            State::Ready(v) if self.ocr.found_for.ptr_eq(&Arc::downgrade(&v.doc.bytes)) => {
                &self.ocr.found
            }
            _ => &[],
        }
    }

    /// 一覧の行を選び、紙の上のその行へ移る。
    fn ocr_pick(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some((page, l)) = self.ocr_found().get(index) else {
            return;
        };
        let hit = SearchHit {
            page: *page,
            line: String::new(),
            start: 0,
            end: 0,
            x0: l.x0,
            y0: l.y0,
            x1: l.x1,
            y1: l.y1,
        };
        self.ocr.selected = Some(index);
        self.with_viewer(cx, |v, _| v.goto_hit(&hit));
        cx.notify();
    }

    /// 選んだ行の枠（紙の上）。
    pub(crate) fn ocr_outline(&self, b: &view_mode::PageBox, scale: f32) -> Option<Div> {
        let (page, l) = self.ocr_found().get(self.ocr.selected?)?;
        (self.ocr.open && *page == b.page).then(|| {
            div()
                .absolute()
                .left(px(l.x0 as f32 * scale))
                .top(px(l.y0 as f32 * scale))
                .w(px((l.x1 - l.x0) as f32 * scale))
                .h(px((l.y1 - l.y0) as f32 * scale))
                .border_2()
                .border_color(APP.accent)
        })
    }

    /// 右の欄（範囲・言語・開始・進み具合・読み取った文字）。
    pub(crate) fn ocr_panel(&self, cx: &mut Context<Self>) -> Div {
        let mut ranges = side::pick();
        for (i, (range, label)) in [(Range::Current, "このページ"), (Range::All, "すべて")]
            .into_iter()
            .enumerate()
        {
            ranges = ranges.child(
                side::pick_item(("ocr-range", i), label, self.ocr.range == range, APP).on_click(
                    cx.listener(move |app, _, _, cx| {
                        app.ocr.range = range;
                        cx.notify();
                    }),
                ),
            );
        }
        let mut languages = side::pick();
        for (i, (lang, label)) in [
            (Languages::Japanese, "日本語"),
            (Languages::English, "英語"),
            (Languages::Both, "両方"),
        ]
        .into_iter()
        .enumerate()
        {
            languages = languages.child(
                side::pick_item(("ocr-lang", i), label, self.ocr.languages == lang, APP).on_click(
                    cx.listener(move |app, _, _, cx| {
                        app.ocr.languages = lang;
                        cx.notify();
                    }),
                ),
            );
        }
        let top = side::section("文字の読み取り")
            .child(side::row("範囲", ranges))
            .child(side::row("言語", languages));
        let top = match self.ocr.job {
            Some(p) => top
                .child(note(p.label(is_warm())))
                .child(
                    div()
                        .h(px(5.0))
                        .rounded(px(3.0))
                        .bg(theme::BACKGROUND)
                        .child(
                            div()
                                .h(px(5.0))
                                .rounded(px(3.0))
                                .w(relative(p.percent() as f32 / 100.0))
                                .bg(APP.accent),
                        ),
                )
                .child(
                    button::normal("ocr-cancel", "止める", APP)
                        .on_click(cx.listener(|app, _, _, cx| app.ocr_cancel(cx))),
                ),
            None => top.child(
                button::primary("ocr-start", "読み取る", APP)
                    .on_click(cx.listener(|app, _, window, cx| app.ocr_start(window, cx))),
            ),
        };
        let top = top
            .children(self.ocr.notice.clone().map(note))
            .child(note(PRIVACY_TEXT));
        let panel = div().flex().flex_col().flex_1().min_h_0().child(top);
        let found = self.ocr_found();
        if found.is_empty() {
            return panel;
        }
        let mut list = side::section("読み取った文字").child(note(format!("{}行", found.len())));
        for (i, (_, l)) in found.iter().take(LIST_MAX).enumerate() {
            list = list.child(
                button::button(("ocr-line", i))
                    .flex_none()
                    .px(px(8.0))
                    .rounded(px(5.0))
                    .text_size(px(12.0))
                    .truncate()
                    .when(self.ocr.selected == Some(i), |s| s.bg(theme::HOVER))
                    .child(l.text.clone())
                    .on_click(cx.listener(move |app, _, _, cx| app.ocr_pick(i, cx))),
            );
        }
        panel.child(
            div()
                .id("ocr-found")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(list.children(ui_layout::more_note(found.len(), LIST_MAX).map(note))),
        )
    }
}
