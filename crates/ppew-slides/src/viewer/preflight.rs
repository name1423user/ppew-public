//! 出す前の点検（UX-02）の画面。一覧を出して、押した所へ移るだけ。資料は変えない。
//! 見つける決まりは `ppew_slides::preflight`。

use gpui::{Context, Deferred, Window, div, prelude::*, px};
use ppew_slides::preflight::{self, Finding, Place};
use ppew_slides::selection_transform::Selection;
use ppew_ui::{button, dialog::dialog, theme};

use super::{Phase, Viewer};

const APP: theme::AppColor = theme::SLIDES;
pub(super) const NOTHING: &str = "見直す物は見つかりませんでした";

impl Viewer {
    pub(super) fn open_preflight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let mut fonts = doc.fonts.lock().unwrap_or_else(|e| e.into_inner());
        self.preflight = Some(preflight::check(&doc.presentation, &mut fonts));
        drop(fonts);
        window.focus(&self.over, cx);
        cx.notify();
    }

    pub(super) fn close_preflight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preflight = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn goto_preflight(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(&Finding { slide, place, .. }) = self.preflight.as_ref().and_then(|f| f.get(i))
        else {
            return;
        };
        self.close_preflight(window, cx);
        if matches!(&self.phase, Phase::Ready(d) if d.text.is_some()) {
            self.exit_text(cx);
        }
        self.go(slide, cx);
        if let Phase::Ready(doc) = &mut self.phase {
            doc.text = None;
            doc.text_cache = None;
            doc.cells = None;
            doc.selection = Selection {
                shapes: match place {
                    Place::Shape(k) => vec![k],
                    Place::Comment | Place::Notes => Vec::new(),
                },
            };
        }
        match place {
            Place::Shape(_) => {}
            Place::Comment => self.show_comments(cx),
            Place::Notes => self.select_in_notes(0, 0..0, cx),
        }
        cx.notify();
    }

    // mutants: untested — GPUI の要素の組み立て（操作は flow_tests）
    pub(super) fn preflight_view(&self, cx: &mut Context<Self>) -> Option<Deferred> {
        let found = self.preflight.as_ref()?;
        let mut list = div()
            .id("preflight-rows")
            .max_h(px(320.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        for (i, f) in found.iter().enumerate() {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(f.message.clone()))
                    .child(
                        button::normal(("preflight-go", i), "移る", APP)
                            .on_click(cx.listener(move |v, _, w, cx| v.goto_preflight(i, w, cx))),
                    ),
            );
        }
        let body = if found.is_empty() {
            div().child(NOTHING)
        } else {
            div().child(list)
        };
        let close = button::normal("preflight-close", "閉じる", APP)
            .on_click(cx.listener(|v, _, w, cx| v.close_preflight(w, cx)));
        let esc = cx.listener(|v: &mut Self, _: &(), w, cx| v.close_preflight(w, cx));
        Some(dialog(&self.over, "出す前の点検", body, vec![close], esc))
    }
}
