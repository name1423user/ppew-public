//! 閲覧モード（Reader、PLAN M3-T09、AC-032）の画面。
//!
//! 道具バーと右パネルを隠し、スライド一覧と大きなスライドだけを出す。入力は編集に渡さない
//! （`Viewer::edit` と `undo_redo` が `Mode::allows_edit` で断る）。決まりは `ppew_slides::reader`。

use gpui::{Context, KeyDownEvent, ScrollEvent, Window, div, prelude::*, px};
use ppew_slides::reader::{self, Mode, ReaderKey};
use ppew_ui::menu::menu_bar;
use ppew_ui::{icon, shell};

use super::line::{Line, LineTarget};
use super::{Phase, Viewer};
use crate::theme;

impl Viewer {
    pub(super) fn reading(&self) -> bool {
        !self.mode.allows_edit()
    }

    /// ⌘⇧R / Ctrl+Shift+R・題名の帯の「閲覧」・コマンド検索: 編集モードと閲覧モードを切り替える。
    pub(super) fn toggle_reader(&mut self, cx: &mut Context<Self>) {
        if self.editing() {
            self.exit_text(cx);
        }
        self.close_line(cx);
        self.close_menus();
        self.mode = self.mode.toggled();
        // 編集モードの検索と置換の欄は閉じる（閲覧モードには置換を出さない、AC-042）。
        self.find = None;
        self.find_layer = None;
        self.zoom = 1.0;
        if let Phase::Ready(doc) = &mut self.phase {
            doc.gesture = None;
            doc.text_drag = false;
            if self.mode == Mode::Read {
                doc.selection = Default::default();
                doc.cells = None;
            }
        }
        // 閲覧モードでは自動保存しない。編集モードに戻ったら、残っていれば予約し直す。
        self.schedule_autosave(cx);
        cx.notify();
    }

    /// 閲覧モードのキー（ページ移動・ズーム・検索）。文字のキーは何もしない。
    pub(super) fn reader_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let ks = &event.keystroke;
        let m = ks.modifiers;
        match reader::reader_key(&ks.key, m.secondary(cx), m.shift, self.zoom) {
            ReaderKey::Page => {
                let next = super::step(&ks.key, doc.current, doc.slides.len());
                self.go(next, cx);
            }
            ReaderKey::Zoom(z) => {
                self.zoom = z;
                cx.notify();
            }
            ReaderKey::Find => {
                let q = self.search.query.clone();
                self.open_line(LineTarget::Search, &q, cx);
            }
            ReaderKey::FindNext(forward) => self.reader_next(forward, cx),
            ReaderKey::None => {}
        }
    }

    /// 検索語が変わった: 今の枚以降の最初の当たりを出す。
    pub(super) fn reader_search(&mut self, query: &str, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        if let Some(i) = self.search.run(&doc.presentation, query, doc.current) {
            self.go(i, cx);
        }
        cx.notify();
    }

    pub(super) fn reader_next(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(i) = self.search.next(forward) {
            self.go(i, cx);
        }
        cx.notify();
    }

    /// スクロール: 大きく表示していないときはページを送る（大きいときは中をスクロールする）。
    pub(super) fn reader_scroll(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.zoom > 1.0 {
            return;
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let dy: f32 = event.delta.pixel_delta(px(20.)).y.into();
        let pages = self.wheel.scroll(dy);
        if pages != 0 {
            let last = doc.slides.len().saturating_sub(1);
            let next = (doc.current as i64 + i64::from(pages)).clamp(0, last as i64) as usize;
            self.go(next, cx);
        }
    }

    /// 閲覧モードの上の細い帯: 文字の検索・ズーム。
    pub(super) fn reader_bar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let searching = matches!(
            &self.line,
            Some(Line {
                target: LineTarget::Search,
                ..
            })
        );
        let app = theme::SLIDES;
        let value = match &self.line {
            Some(line) if searching => line.input.text().to_string(),
            _ => self.search.query.clone(),
        };
        let search_box = super::button_as(
            "reader-search",
            gpui::Role::TextInput,
            "資料の中の文字を検索",
        )
        .aria_value(value)
        .w(px(260.))
        .h(px(26.))
        .px_2()
        .flex()
        .items_center()
        .rounded_md()
        .border_1()
        .border_color(if searching {
            theme::SLIDES.accent
        } else {
            theme::BORDER
        })
        .text_sm()
        .cursor_text();
        let search_box = if searching {
            search_box.child(self.line_view("資料の中の文字を検索", cx))
        } else {
            let q = self.search.query.clone();
            search_box
                .text_color(theme::TEXT_MUTED)
                .child(if q.is_empty() {
                    "資料の中の文字を検索".to_string()
                } else {
                    q.clone()
                })
                .on_click(cx.listener(move |v, _, _, cx| v.open_line(LineTarget::Search, &q, cx)))
        };
        menu_bar(div())
            .h(px(40.))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER)
            .child(icon::icon(icon::EYE, 16., app.accent))
            .child(shell::text("閲覧モード（読み取り専用）", 12., theme::TEXT).mr(px(6.)))
            .child(icon::icon(icon::SEARCH, 16., theme::TEXT_MUTED))
            .child(search_box)
            .child(
                div()
                    .text_xs()
                    .text_color(theme::TEXT_MUTED)
                    .child(self.search.status()),
            )
            .child(div().flex_1())
            .child(
                shell::zoom_button("zoom-out", icon::MINUS, "縮小", app).on_click(cx.listener(
                    |v, _, _, cx| {
                        v.zoom = reader::zoom_step(v.zoom, false);
                        cx.notify();
                    },
                )),
            )
            .child(
                div()
                    .w(px(48.))
                    .flex()
                    .justify_center()
                    .text_sm()
                    .child(format!("{}%", (self.zoom * 100.0).round())),
            )
            .child(
                shell::zoom_button("zoom-in", icon::PLUS, "拡大", app).on_click(cx.listener(
                    |v, _, _, cx| {
                        v.zoom = reader::zoom_step(v.zoom, true);
                        cx.notify();
                    },
                )),
            )
    }
}
