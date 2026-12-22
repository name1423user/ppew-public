//! 編集画面の外枠（題名の帯・道具バー・左右の欄・状態の帯）の組み立て。並べ方と寸法は docs/UI-DESIGN.md。
//! 押した後の動きは `viewer/` の各モジュール。
// mutants: untested — GPUI の要素の組み立て（決まりは lib の各モジュールでテスト済み）

mod side;
mod slides;
mod title;
mod toolbar;

use std::sync::Arc;

use gpui::{
    AnyElement, Context, ElementInputHandler, MouseButton, Window, canvas, div, prelude::*, px,
    relative,
};
use ppew_slides::canvas::paint::{MARGIN, PreparedSlide, paint_layer, paint_slide, slide_rect};
use ppew_slides::command_palette::{self as cp, Command};
use ppew_slides::comments_panel;
use ppew_slides::ui::layout::{self as ly, SideTab};
use ppew_ui::button::{button, primary};
use ppew_ui::menu::{menu_row, menu_row_off};
use ppew_ui::notice;
use ppew_ui::{shell, theme};

use super::{Doc, EMPTY_HINT, OPEN_LABEL, Overlay, Phase, Viewer, file_name, message, parent_dir};

const APP: theme::AppColor = theme::SLIDES;

/// 開いているプルダウン。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Menu {
    /// 題名の帯の文書名。
    File,
    AddSlide,
    Insert,
    Font,
    Color,
    Align,
    Show,
    Export,
    Fill,
    Line,
    Arrange,
    Rows,
    CellFill,
    Layout,
    /// 「動き」の欄の「効果を足す」。
    Effect,
}

impl Viewer {
    pub(super) fn toggle_menu(&mut self, m: Menu, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.menu != Some(m);
        self.close_menu(window, cx);
        if open {
            // 打ちかけの数値は当ててから閉じる。
            self.commit_field(cx);
            self.close_line(cx);
            if m == Menu::File {
                self.recent = ppew_slides::ui::recent::load();
            }
            self.slide_menu = None;
            self.table_pick = (0, 0);
            self.menu = Some(m);
            window.focus(&self.over, cx);
        }
    }

    /// プルダウンを閉じて、文字の入力（IME）を受ける焦点に戻す。
    pub(super) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// プルダウンの項目: 先に閉じて焦点を戻してから実行する（実行で開く入力欄に文字が届くように）。
    fn pick(&mut self, c: Command, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(window, cx);
        self.run_command(c, window, cx);
    }

    /// 機能を呼ぶプルダウンの1行。使えないときは理由を出す。
    fn command_row(
        &self,
        id: (&'static str, usize),
        label: impl Into<gpui::SharedString>,
        on: bool,
        c: Command,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let why = self.command_ctx().and_then(|x| cp::available(c, &x).err());
        match why {
            None => menu_row(id, label, if on { "✓" } else { "" })
                .on_click(cx.listener(move |v, _, w, cx| v.pick(c, w, cx)))
                .into_any_element(),
            Some(why) => menu_row_off(label, why).into_any_element(),
        }
    }

    /// 右の欄を `tab` にする（狭い幅でも出す）。
    pub(super) fn show_tab(&mut self, tab: SideTab, cx: &mut Context<Self>) {
        self.commit_field(cx);
        self.close_line(cx);
        self.panels.open(tab);
        ly::save(self.panels);
        cx.notify();
    }

    /// 右の欄の開け閉め。
    pub(super) fn toggle_side(&mut self, width: f32, cx: &mut Context<Self>) {
        self.commit_field(cx);
        self.close_line(cx);
        self.panels.toggle(width);
        ly::save(self.panels);
        cx.notify();
    }

    fn start_screen(&self, error: Option<&str>, cx: &mut Context<Self>) -> gpui::Div {
        let mut col = div().w(px(560.)).flex().flex_col().gap_3().child(
            div()
                .text_size(px(22.))
                .line_height(px(30.))
                .child("PPEW Slides"),
        );
        if let Some(e) = error {
            col = col.child(div().text_color(theme::ERROR).child(e.to_string()));
        }
        col = col.child(
            div().flex().child(
                primary("open", OPEN_LABEL, APP)
                    .on_click(cx.listener(|v, _, window, cx| v.prompt_open(window, cx))),
            ),
        );
        col = col.child(
            div()
                .pt_4()
                .text_color(theme::TEXT_MUTED)
                .child("最近開いたファイル"),
        );
        if self.recent.is_empty() {
            col = col.child(div().text_color(theme::TEXT_MUTED).child("まだありません"));
        }
        for (i, path) in self.recent.iter().enumerate() {
            let p = path.clone();
            col = col.child(
                button(("recent", i))
                    .hover(|s| s.bg(theme::HOVER))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .on_click(cx.listener(move |v, _, window, cx| v.open(p.clone(), window, cx)))
                    .child(div().child(file_name(path)))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme::TEXT_MUTED)
                            .child(parent_dir(path)),
                    ),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .justify_center()
            .pt(px(80.))
            .child(col)
    }

    /// 上の知らせの帯（無いフォント・外での変更・結果の知らせ）。
    fn notice_bars(&self, doc: &Doc, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut bars = Vec::new();
        if let Some(text) = doc.missing.text() {
            bars.push(
                notice::bar()
                    .id("missing-fonts")
                    .child(notice::body(text))
                    .child(
                        notice::close_button("missing-fonts-close", "閉じる").on_click(
                            cx.listener(|v, _, _, cx| {
                                if let Phase::Ready(doc) = &mut v.phase {
                                    doc.missing.dismiss();
                                    cx.notify();
                                }
                            }),
                        ),
                    )
                    .into_any_element(),
            );
        }
        if let Some(bar) = self.external_bar(cx) {
            bars.push(bar.into_any_element());
        }
        if let Some((text, error)) = &self.notice {
            bars.push(
                notice::bar()
                    .text_color(if *error { theme::ERROR } else { theme::TEXT })
                    .child(notice::body(notice::text(text, *error)))
                    .child(
                        notice::close_button("notice-close", "閉じる（Esc）").on_click(
                            cx.listener(|v, _, _, cx| {
                                v.notice = None;
                                cx.notify();
                            }),
                        ),
                    )
                    .into_any_element(),
            );
        }
        bars
    }

    /// 中央のスライド。拡大するとはみ出た分はスクロールする。
    fn center(
        &mut self,
        marked: Option<gpui::Div>,
        text_overlay: Option<super::text::TextOverlay>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entity = cx.entity();
        let focus = self.focus.clone();
        let reading = self.reading();
        let zoom = self.zoom;
        let Phase::Ready(doc) = &self.phase else {
            return message("").into_any_element();
        };
        if doc.slides.is_empty() {
            // 空の資料（SPEC 5章のエッジケース）: 追加を促す。
            return message("")
                .flex_col()
                .gap_3()
                .child(EMPTY_HINT)
                .child(
                    primary("add-first-slide", "スライドを追加", APP)
                        .on_click(cx.listener(|v, _, _, cx| v.add_slide(None, cx))),
                )
                .into_any_element();
        }
        let Some(slide) = doc.prepared(doc.current) else {
            return message("読み込み中…").into_any_element();
        };
        let center = self.center.clone();
        // 閲覧モードでは選択の印も文字の入力も出さない。
        let overlay = (!reading).then(|| Overlay::new(doc));
        let found: Option<Arc<PreparedSlide>> =
            self.find_layer_for(doc.current).filter(|_| !reading);
        let view = div()
            .debug_selector(|| "slide-view".into())
            .relative()
            .w(relative(zoom))
            .h(relative(zoom))
            .flex_none()
            .child(
                canvas(
                    move |bounds, window, _| {
                        // コメントの印は前の回の位置から置くので、位置が変わったらもう一度描く。
                        if center.replace(Some(bounds)) != Some(bounds) {
                            window.request_animation_frame();
                        }
                    },
                    move |bounds, (), window, cx| {
                        paint_slide(&slide, bounds, MARGIN, window, cx);
                        if let Some(f) = &found {
                            paint_layer(f, bounds, MARGIN, false, window, cx);
                        }
                        if let Some(o) = &overlay {
                            o.paint(&slide, bounds, window);
                        }
                        if let Some(t) = &text_overlay {
                            if let Some((a, _)) = slide_rect(&slide.list, bounds, MARGIN) {
                                t.paint(a, window);
                            }
                            // 文字の編集中だけ、打った文字と IME を受け取る。
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, entity.clone()),
                                cx,
                            );
                        }
                    },
                )
                .size_full(),
            )
            .children(marked.filter(|_| !reading))
            .children(self.comment_markers(doc, cx));
        div()
            .id("center")
            .size_full()
            .flex()
            .when(zoom <= 1.0, |d| d.justify_center().items_center())
            .overflow_scroll()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::center_down))
            .when(reading, |d| d.on_scroll(cx.listener(Self::reader_scroll)))
            .child(view)
            .into_any_element()
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.present_on_open && matches!(self.phase, Phase::Ready(_)) {
            self.present_on_open = false;
            self.start_show(0, window, cx);
        }
        if let Some(s) = &self.show {
            return match &s.presenter {
                Some(p) => div().size_full().child(p.clone()),
                None => div().size_full().child(s.show.clone()),
            };
        }
        self.sync_find_layer(cx);
        let (text_overlay, notes_overlay) = match self.text_overlay() {
            Some(t) if t.notes => (None, Some(t)),
            t => (t, None),
        };
        let marked = self.marked_element(false);
        let width = f32::from(window.viewport_size().width);
        let height = f32::from(window.viewport_size().height);
        let reading = self.reading();
        let side = self.panels.shown(width);
        // 閲覧モードの右の欄はコメントの一覧だけ（AC-042）。
        let reader_comments = reading
            && width >= ly::WIDE_MIN
            && matches!(&self.phase, Phase::Ready(d)
                if comments_panel::shown_in_reader(&d.presentation, self.mode));
        let list = self.panels.list;
        let used = if list { ly::SLIDE_LIST_W } else { 0.0 }
            + if (side.is_some() && !reading) || reader_comments {
                ly::RIGHT_PANEL_W
            } else {
                0.0
            };
        let notes = self.notes_pane(width, used, notes_overlay, cx);

        let mut root = shell::root()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            // ドラッグは中央の外に出ても続ける（ウィンドウ全体で受ける）。
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .child(self.title_bar(cx));
        let body = match &self.phase {
            Phase::Start { error } => Some(self.start_screen(error.as_deref(), cx)),
            Phase::Loading => Some(message("読み込み中…")),
            Phase::Ready(_) => None,
        };
        if let Some(body) = body {
            return div().size_full().child(root.child(body));
        }
        let center = self.center(marked, text_overlay, cx);
        let Phase::Ready(doc) = &self.phase else {
            return div().size_full().child(root);
        };
        if reading {
            root = root.child(self.reader_bar(cx));
        } else {
            // 検索は選んだ物の帯と同じ場所に出す（紙の位置も、紙の上の物も隠さない）。
            root = root
                .child(self.tool_bar(doc, width, height, side.is_some(), cx))
                .child(
                    self.find_bar(cx)
                        .unwrap_or_else(|| self.object_bar(doc, cx)),
                );
        }
        // 知らせは中央の上に重ねる（出入りで紙の位置と大きさを変えない）。
        let bars = self
            .notice_bars(doc, cx)
            .into_iter()
            .map(|b| div().occlude().child(b));
        let mut row = div().flex_1().min_h_0().flex();
        if list {
            row = row.child(self.slide_list(doc, cx));
        }
        row = row.child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .child(
                    div().flex_1().min_h_0().relative().child(center).child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .flex()
                            .flex_col()
                            .children(bars),
                    ),
                )
                .children(notes),
        );
        if let Some(tab) = side.filter(|_| !reading) {
            row = row.child(self.side_panel(doc, tab, cx));
        } else if reader_comments {
            row = row.child(self.reader_side(doc, cx));
        }
        root = root
            .child(row)
            .child(self.status_bar(doc, cx))
            .children(self.slide_menu_view(height, cx))
            .children(self.palette_view(cx))
            .children(self.close_dialog(cx));
        div().size_full().child(root)
    }
}
