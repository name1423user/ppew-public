//! ばらつきをそろえる（UX-05）の画面。指摘を並べ、そろえた後を見てから、選んだ物だけを
//! 1回の操作（元に戻せる）でそろえる。見つける決まりは `ppew_slides::tidy`。

use std::collections::BTreeSet;
use std::sync::Arc;

use gpui::{Context, Deferred, Window, canvas, div, prelude::*, px};
use ppew_core::edit::{self, Op};
use ppew_core::layout::layout_slide;
use ppew_core::model::Slide;
use ppew_slides::canvas::paint::{MARGIN, PreparedSlide, paint_slide};
use ppew_slides::tidy::{self, Finding, Fix};
use ppew_ui::{button, dialog::dialog, theme};

use super::{Phase, Viewer};

const APP: theme::AppColor = theme::SLIDES;
pub(super) const NOTHING: &str = "小さなずれは見つかりませんでした";

pub(super) struct Tidy {
    pub found: Vec<Finding>,
    /// そろえると決めた指摘（はじめは何も選ばない）。
    pub chosen: BTreeSet<usize>,
    /// 見ている指摘と、その中の何枚目か。
    focus: (usize, usize),
    /// 前と後の紙。裏で作る。
    pages: Option<(usize, [Arc<PreparedSlide>; 2])>,
    /// 古い配置の結果を捨てる番号。
    round: u64,
}

impl Viewer {
    pub(super) fn open_tidy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        self.tidy = Some(Tidy {
            found: tidy::find(&doc.presentation),
            chosen: BTreeSet::new(),
            focus: (0, 0),
            pages: None,
            round: 0,
        });
        window.focus(&self.over, cx);
        self.preview_tidy(cx);
    }

    pub(super) fn close_tidy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tidy = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// 選んだ指摘の操作。`also` は見ているだけの指摘（下見に混ぜる）。
    fn tidy_ops(&self, also: Option<usize>) -> Vec<Op> {
        let (Phase::Ready(doc), Some(t)) = (&self.phase, &self.tidy) else {
            return Vec::new();
        };
        let fixes: Vec<&Fix> = t
            .found
            .iter()
            .enumerate()
            .filter(|(i, _)| t.chosen.contains(i) || also == Some(*i))
            .map(|(_, f)| &f.fix)
            .collect();
        tidy::ops(&doc.presentation, &fixes)
    }

    pub(super) fn apply_tidy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ops = self.tidy_ops(None);
        self.close_tidy(window, cx);
        self.edit(ops, cx);
    }

    fn toggle_tidy(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(t) = &mut self.tidy else {
            return;
        };
        if !t.chosen.remove(&i) {
            t.chosen.insert(i);
        }
        t.focus = (i, 0);
        self.preview_tidy(cx);
    }

    /// 「見る」: 同じ指摘をもう一度押すと、次の変わるスライドへ。
    fn look_tidy(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(t) = &mut self.tidy else {
            return;
        };
        t.focus = (i, if t.focus.0 == i { t.focus.1 + 1 } else { 0 });
        self.preview_tidy(cx);
    }

    fn preview_tidy(&mut self, cx: &mut Context<Self>) {
        let focus = self.tidy.as_ref().map(|t| t.focus);
        let ops = self.tidy_ops(focus.map(|f| f.0));
        let (Phase::Ready(doc), Some(t)) = (&self.phase, &mut self.tidy) else {
            return;
        };
        t.round += 1;
        t.pages = None;
        cx.notify();
        // 見ている指摘で変わるスライド。
        let Some(finding) = t.found.get(t.focus.0) else {
            return;
        };
        let slides: BTreeSet<usize> = tidy::ops(&doc.presentation, &[&finding.fix])
            .iter()
            .filter_map(|op| match op {
                Op::SetTransform { shape, .. } => Some(shape.slide),
                Op::ReplaceParagraph { target, .. } => Some(target.shape.slide),
                _ => None,
            })
            .collect();
        let Some(&at) = slides.iter().nth(t.focus.1 % slides.len().max(1)) else {
            return;
        };
        let mut after = (*doc.presentation).clone();
        let mut changes = Vec::new();
        for op in ops {
            if let Err(e) = edit::apply(&mut after, op, &mut changes) {
                self.notify(e.to_string(), true, cx);
                return;
            }
        }
        let pair: [Option<Slide>; 2] =
            [&doc.presentation, &Arc::new(after)].map(|p| p.slides.get(at).cloned());
        let [Some(before), Some(after)] = pair else {
            return;
        };
        let (size, fonts, round) = (doc.presentation.slide_size, doc.fonts.clone(), t.round);
        cx.spawn(async move |this, cx| {
            let lists = cx
                .background_executor()
                .spawn(async move {
                    let mut fonts = fonts.lock().unwrap_or_else(|e| e.into_inner());
                    [before, after].map(|s| layout_slide(&s, size, &mut fonts))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let pages = lists
                    .map(|l| Arc::new(PreparedSlide::new(l, &mut v.registry, cx.text_system())));
                if let Some(t) = v.tidy.as_mut().filter(|t| t.round == round) {
                    t.pages = Some((at, pages));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // mutants: untested — GPUI の要素の組み立て（操作は flow_tests）
    pub(super) fn tidy_view(&self, cx: &mut Context<Self>) -> Option<Deferred> {
        let t = self.tidy.as_ref()?;
        let mut list = div()
            .id("tidy-rows")
            .max_h(px(220.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        for (i, f) in t.found.iter().enumerate() {
            let chosen = t.chosen.contains(&i);
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        button::normal(("tidy-pick", i), if chosen { "☑" } else { "☐" }, APP)
                            .on_click(cx.listener(move |v, _, _, cx| v.toggle_tidy(i, cx))),
                    )
                    .child(div().flex_1().min_w_0().child(f.label.clone()))
                    .child(
                        button::normal(("tidy-look", i), "見る", APP)
                            .on_click(cx.listener(move |v, _, _, cx| v.look_tidy(i, cx))),
                    ),
            );
        }
        let paper = |label: String, page: Option<Arc<PreparedSlide>>| {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_color(theme::TEXT_MUTED).child(label))
                .child(div().h(px(130.)).children(page.map(|p| {
                    canvas(
                        |_, _, _| {},
                        move |b, (), window, cx| paint_slide(&p, b, MARGIN, window, cx),
                    )
                    .size_full()
                })))
        };
        let body = div().flex().flex_col().gap_2();
        let body = if t.found.is_empty() {
            body.child(NOTHING)
        } else {
            let (title, before, after) = match &t.pages {
                Some((at, [a, b])) => (
                    format!("{}枚目の今", at + 1),
                    Some(a.clone()),
                    Some(b.clone()),
                ),
                None => ("今".into(), None, None),
            };
            body.child("そろえる物を選んでください（選ばなければ変わりません）")
                .child(list)
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(paper(title, before))
                        .child(paper("そろえた後".into(), after)),
                )
        };
        let close = button::normal("tidy-close", "閉じる", APP)
            .on_click(cx.listener(|v, _, w, cx| v.close_tidy(w, cx)));
        let mut buttons = vec![close];
        if !t.chosen.is_empty() {
            buttons.push(
                button::primary(
                    "tidy-apply",
                    format!("選んだ {}件をそろえる", t.chosen.len()),
                    APP,
                )
                .on_click(cx.listener(|v, _, w, cx| v.apply_tidy(w, cx))),
            );
        }
        let esc = cx.listener(|v: &mut Self, _: &(), w, cx| v.close_tidy(w, cx));
        Some(dialog(&self.over, "ばらつきをそろえる", body, buttons, esc))
    }
}
