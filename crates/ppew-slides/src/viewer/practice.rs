//! 練習の記録（UX-06）の画面。練習は発表者ツールで行い（経過時間は AC-039 のもの）、「終わり」の画面まで
//! 進んだら記録して、発表を閉じた後に予定との差を出す。決まりと保存は `ppew_slides::practice`。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use gpui::{Context, Deferred, Window, div, prelude::*, px, relative};
use ppew_slides::practice::{self as pr, Log, Recorder, Times};
use ppew_slides::reader::slide_text;
use ppew_slides::ui::recent;
use ppew_ui::{button, dialog::dialog, theme};

use super::{Phase, Viewer};

const APP: theme::AppColor = theme::SLIDES;
const NO_RECORD: &str = "練習の記録はまだありません。「練習を始める」で記録できます。";

pub(super) struct Report {
    doc: String,
    /// 発表するスライドの (番号, 鍵, 見出し)。
    rows: Vec<(usize, String, String)>,
    log: Log,
}

fn doc_key(path: &std::path::Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string()
}

impl Viewer {
    /// 発表者ツールを開き、1枚ごとの時間を計る。
    pub(super) fn start_practice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // mutants: untested — GPUI の Window・Context の配線（計測は `ppew_slides::practice` でテスト）
        self.start_presenter(window, cx);
        let Some(showing) = &mut self.show else {
            return;
        };
        let first = showing.show.read(cx).show().slide();
        let recorder = Rc::new(RefCell::new(Recorder::new(first, Instant::now())));
        self.practice_run = Some(recorder.clone());
        let sub = cx.observe(&showing.show, move |v: &mut Self, show, cx| {
            let show = show.read(cx).show();
            let record = recorder
                .borrow_mut()
                .tick(show.slide(), show.ended(), Instant::now());
            if let Some(record) = record {
                v.save_practice(record, cx);
            }
        });
        showing._subs.push(sub);
    }

    /// 練習を途中でやめて発表を閉じた: そこまでの時間を残すか聞く（PowerPoint と同じ）。
    pub(super) fn ask_partial_practice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(recorder) = self.practice_run.take() else {
            return;
        };
        self.practice_ask = recorder.borrow_mut().partial(Instant::now());
        if self.practice_ask.is_some() {
            window.focus(&self.over, cx);
        }
    }

    pub(super) fn answer_partial_practice(
        &mut self,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(record) = self.practice_ask.take().filter(|_| keep)
            && let Some(mut report) = self.load_report()
            && let Phase::Ready(doc) = &self.phase
        {
            // 通らなかった枚の前の記録は残す。
            for (i, secs) in record {
                if let Some(s) = doc.presentation.slides.get(i) {
                    report.log.entry(pr::key(s, i)).or_default().actual = Some(secs);
                }
            }
            self.write_log(&report, cx);
            self.report = Some(report);
        }
        let to = if self.report.is_some() {
            &self.over
        } else {
            &self.focus
        };
        window.focus(to, cx);
        cx.notify();
    }

    // mutants: untested — GPUI の要素の組み立て
    pub(super) fn practice_ask_view(&self, cx: &mut Context<Self>) -> Option<Deferred> {
        self.practice_ask.as_ref()?;
        let button = |v: &mut Self, keep: bool, w: &mut Window, cx: &mut Context<Self>| {
            v.answer_partial_practice(keep, w, cx)
        };
        let buttons = [
            button::normal("practice-discard", "残さない", APP)
                .on_click(cx.listener(move |v, _, w, cx| button(v, false, w, cx))),
            button::primary("practice-keep", "記録を残す", APP)
                .on_click(cx.listener(move |v, _, w, cx| button(v, true, w, cx))),
        ];
        let esc = cx.listener(move |v: &mut Self, _: &(), w, cx| button(v, false, w, cx));
        Some(dialog(
            &self.over,
            "練習を途中でやめました",
            div().child("ここまでの時間を記録に残しますか。"),
            buttons,
            esc,
        ))
    }

    fn save_practice(&mut self, record: Vec<(usize, u32)>, cx: &mut Context<Self>) {
        let Some(mut report) = self.load_report() else {
            return;
        };
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let slides = &doc.presentation.slides;
        let record = record
            .into_iter()
            .filter_map(|(i, secs)| Some((pr::key(slides.get(i)?, i), secs)));
        pr::set_record(&mut report.log, record);
        self.write_log(&report, cx);
        // 発表を閉じると出る。
        self.report = Some(report);
    }

    fn load_report(&self) -> Option<Report> {
        let Phase::Ready(d) = &self.phase else {
            return None;
        };
        let doc = doc_key(&d.path);
        let rows = d
            .presentation
            .slides
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.hidden)
            .map(|(i, s)| {
                let text = slide_text(s);
                let head: String = text
                    .trim()
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(18)
                    .collect();
                (i, pr::key(s, i), head)
            })
            .collect();
        let log = recent::app_dir().map_or_else(Log::new, |dir| pr::load_from(&dir, &doc));
        Some(Report { doc, rows, log })
    }

    fn write_log(&mut self, report: &Report, cx: &mut Context<Self>) {
        let saved = match recent::app_dir() {
            Some(dir) => pr::save_in(&dir, &report.doc, &report.log),
            None => Err(std::io::ErrorKind::NotFound.into()),
        };
        if let Err(e) = saved {
            self.notify(format!("練習の記録を保存できません: {e}"), true, cx);
        }
    }

    /// 「練習の記録を見る」。
    pub(super) fn open_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.report = self.load_report();
        window.focus(&self.over, cx);
        cx.notify();
    }

    pub(super) fn close_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.report = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// 予定を変えて、すぐ保存する。
    fn change_plan(&mut self, change: impl FnOnce(&mut Log), cx: &mut Context<Self>) {
        let Some(mut report) = self.report.take() else {
            return;
        };
        change(&mut report.log);
        self.write_log(&report, cx);
        self.report = Some(report);
        cx.notify();
    }

    // mutants: untested — GPUI の要素の組み立て（操作は `ppew_slides::practice` のテスト）
    pub(super) fn report_view(&self, cx: &mut Context<Self>) -> Option<Deferred> {
        let report = self.report.as_ref()?;
        let times = |key: &str| report.log.get(key).copied().unwrap_or_default();
        let longest = report
            .rows
            .iter()
            .map(|(_, k, _)| times(k))
            .flat_map(|t| [t.plan, t.actual])
            .flatten()
            .max()
            .unwrap_or(1)
            .max(1);
        let total = |f: fn(Times) -> Option<u32>| -> u32 {
            report.rows.iter().filter_map(|(_, k, _)| f(times(k))).sum()
        };
        let recorded = report
            .rows
            .iter()
            .any(|(_, k, _)| times(k).actual.is_some());
        let bar = |secs: Option<u32>, color| {
            div()
                .h(px(5.))
                .w(relative(secs.unwrap_or(0) as f32 / longest as f32))
                .bg(color)
        };
        let mut list = div()
            .id("practice-rows")
            .max_h(px(340.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2();
        for (i, key, head) in &report.rows {
            let t = times(key);
            let over = matches!((t.plan, t.actual), (Some(p), Some(a)) if a > p);
            let show = |v: Option<u32>| v.map_or_else(|| "なし".into(), pr::mmss);
            let diff = match (t.plan, t.actual) {
                (Some(p), Some(a)) => format!("（{}）", pr::diff_text(p, a)),
                _ => String::new(),
            };
            let nudge = |id: &'static str, label: &'static str, up: bool| {
                let key = key.clone();
                button::normal((id, *i), label, APP).on_click(cx.listener(move |v, _, _, cx| {
                    v.change_plan(
                        |log| pr::nudge_plan(log.entry(key.clone()).or_default(), up),
                        cx,
                    );
                }))
            };
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(format!("{}. {head}", i + 1))
                            .child(bar(t.plan, theme::BORDER))
                            .child(bar(t.actual, if over { theme::WARN } else { APP.accent }))
                            .child(div().text_color(theme::TEXT_MUTED).child(format!(
                                "練習 {} ／ 予定 {}{diff}",
                                show(t.actual),
                                show(t.plan)
                            ))),
                    )
                    .child(nudge("practice-less", "−15秒", false))
                    .child(nudge("practice-more", "＋15秒", true)),
            );
        }
        let summary = if recorded {
            format!(
                "合計 練習 {} ／ 予定 {}（上の細い棒が予定、下が練習）",
                pr::mmss(total(|t| t.actual)),
                pr::mmss(total(|t| t.plan))
            )
        } else {
            NO_RECORD.into()
        };
        let body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().child(summary))
            .child(list);
        let fit = button::normal("practice-fit", "予定を練習に合わせる", APP)
            .on_click(cx.listener(|v, _, _, cx| v.change_plan(pr::plan_from_record, cx)));
        let close = button::primary("practice-close", "閉じる", APP)
            .on_click(cx.listener(|v, _, w, cx| v.close_report(w, cx)));
        let esc = cx.listener(|v: &mut Self, _: &(), w, cx| v.close_report(w, cx));
        let mut buttons = vec![close];
        if recorded {
            buttons.insert(0, fit);
        }
        Some(dialog(&self.over, "練習の記録", body, buttons, esc))
    }
}
