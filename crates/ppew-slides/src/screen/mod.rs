//! 編集画面の外枠（題名の帯・道具バー・左右の欄・状態の帯）の組み立て。並べ方と寸法は docs/UI-DESIGN.md。
//! 押した後の動きは `viewer/` の各モジュール。
// mutants: untested — GPUI の要素の組み立て（決まりは lib の各モジュールでテスト済み）

mod context;
mod side;
mod slides;
mod title;
mod toolbar;

use std::sync::Arc;

use gpui::{
    AnyElement, Context, ElementInputHandler, MouseButton, Window, canvas, div, prelude::*, px,
    relative,
};
use ppew_core::model::Rect as EmuRect;
use ppew_slides::autosave as au;
use ppew_slides::canvas::paint::{MARGIN, PreparedSlide, paint_layer, paint_slide, slide_rect};
use ppew_slides::command_palette::{self as cp, Command};
use ppew_slides::comments_panel;
use ppew_slides::ui::layout::{self as ly, SideTab};
use ppew_ui::button::{normal, primary};
use ppew_ui::menu::{menu_row, menu_row_off};
use ppew_ui::notice;
use ppew_ui::start::{recent_row, start_screen};
use ppew_ui::{icon, shell, theme};

use super::{EMPTY_HINT, OPEN_LABEL, Overlay, Phase, Viewer, file_name, message, parent_dir};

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
    SlideSize,
    /// 「動き」の欄の「効果を足す」。
    Effect,
    /// 中央の右クリック。
    Context,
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
                self.drafts = au::drafts();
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

    fn start_view(&self, error: Option<&str>, cx: &mut Context<Self>) -> gpui::Div {
        let new = primary("new", "新しく作る", APP)
            .on_click(cx.listener(|v, _, w, cx| v.new_deck(w, cx)));
        let open = normal("open", OPEN_LABEL, APP)
            .on_click(cx.listener(|v, _, w, cx| v.prompt_open(w, cx)));
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        // 保存していないまま残った新しい資料を先に出す。
        let now = ppew_ui::files::millis(std::time::SystemTime::now());
        let drafts = self.drafts.iter().enumerate().map(|(i, (path, at))| {
            let p = path.clone();
            let when = ppew_ui::versions::ago(now, *at);
            recent_row(("draft", i), "保存していない資料".to_string(), when, APP)
                .on_click(cx.listener(move |v, _, w, cx| v.open(p.clone(), w, cx)))
        });
        let mut rows: Vec<_> = drafts.collect();
        let recent = self
            .recent
            .iter()
            .enumerate()
            .map(|(i, path)| {
                let place = home
                    .as_deref()
                    .and_then(|h| path.parent()?.strip_prefix(h).ok())
                    .map_or_else(|| parent_dir(path), |d| format!("~/{}", d.display()));
                let p = path.clone();
                recent_row(("recent", i), file_name(path), place, APP)
                    .on_click(cx.listener(move |v, _, w, cx| v.open(p.clone(), w, cx)))
            })
            .collect::<Vec<_>>();
        rows.extend(recent);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .children(error.map(|e| {
                notice::message(notice::Kind::Error, e.to_string()).text_color(theme::ERROR)
            }))
            .children(self.result_bar(cx))
            .child(start_screen(
                &icon::SLIDES_MARK,
                "PPEW Slides",
                new,
                open,
                rows,
            ))
    }

    /// 結果の知らせ（起動画面でも出す）。
    fn result_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (text, error) = self.notice.as_ref()?;
        let kind = if *error {
            notice::Kind::Error
        } else {
            notice::Kind::Info
        };
        Some(
            notice::message(kind, notice::text(text, *error))
                .when(*error, |b| b.text_color(theme::ERROR))
                .child(
                    notice::close_button("notice-close", "閉じる（Esc）").on_click(cx.listener(
                        |v, _, _, cx| {
                            v.notice = None;
                            cx.notify();
                        },
                    )),
                )
                .into_any_element(),
        )
    }

    /// 上の知らせの帯（外での変更・結果の知らせ）。無いフォントは状態の帯（紙を隠さない）。
    fn notice_bars(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut bars = Vec::new();
        if let Some(bar) = self.external_bar(cx) {
            bars.push(bar.into_any_element());
        }
        bars.extend(self.result_bar(cx));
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
        let typable = self.type_target().is_some();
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
        let viewport = self.viewport.clone();
        let (w, h) = zoomed_view(
            viewport.get(),
            (slide.list.size.width, slide.list.size.height),
            zoom,
        );
        // 倍率が変わったら、選んでいる物（無ければ見ている所）が中央に来るようにスクロールする（33）。
        let old = self.shown_zoom.replace(zoom);
        if old != zoom {
            let anchor = doc.slide().and_then(|s| {
                let size = doc.size();
                selection_center(&doc.selection.rects(s), (size.0 as f32, size.1 as f32))
            });
            let at = self.center_scroll.offset();
            let (x, y) = zoom_offset(
                viewport.get(),
                (slide.list.size.width, slide.list.size.height),
                (old, zoom),
                (at.x.into(), at.y.into()),
                anchor,
            );
            self.center_scroll.set_offset(gpui::point(px(x), px(y)));
        }
        let view = div()
            .debug_selector(|| "slide-view".into())
            .relative()
            .map(|d| {
                if zoom > 1.0 {
                    d.w(px(w)).h(px(h))
                } else {
                    d.w(relative(zoom)).h(relative(zoom))
                }
            })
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
                        if let Some(t) = &text_overlay
                            && let Some((a, _)) = slide_rect(&slide.list, bounds, MARGIN)
                        {
                            t.paint(a, window);
                        }
                        // 文字の編集中か、打てば編集に入れる図形を選んでいる間だけ、打った文字と IME を受け取る。
                        if typable || text_overlay.is_some() {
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
        let scroll = div()
            .id("center")
            .size_full()
            .flex()
            .when(zoom <= 1.0, |d| d.justify_center().items_center())
            .overflow_scroll()
            .track_scroll(&self.center_scroll)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::center_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::open_canvas_menu))
            .on_drop(cx.listener(Self::drop_files))
            .when(reading, |d| d.on_scroll(cx.listener(Self::reader_scroll)))
            .on_pinch(cx.listener(|v, e: &gpui::PinchEvent, _, cx| {
                v.zoom = ppew_slides::reader::pinch_zoom(v.zoom, e.delta);
                cx.notify();
            }))
            .child(view);
        div()
            .relative()
            .size_full()
            .child(
                canvas(
                    move |b, window, _| {
                        let size = (b.size.width.into(), b.size.height.into());
                        if viewport.replace(size) != size {
                            window.request_animation_frame();
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(scroll)
            .into_any_element()
    }
}

/// 拡大したときの、紙を中央に置く枠の大きさ。縦横それぞれ、紙（中央の欄に合わせた大きさ×倍率）が
/// 欄より小さければ欄の大きさ、大きければ紙と余白の大きさ（スクロールする）。
fn zoomed_view(pane: (f32, f32), slide: (f32, f32), zoom: f32) -> (f32, f32) {
    let m = 2. * MARGIN;
    let fit = ((pane.0 - m) / slide.0).min((pane.1 - m) / slide.1);
    if !fit.is_finite() || fit <= 0.0 {
        return pane;
    }
    (
        pane.0.max(slide.0 * fit * zoom + m),
        pane.1.max(slide.1 * fit * zoom + m),
    )
}

/// 選んだ図形を囲む枠の中心（スライドの幅・高さを1とした位置）。
fn selection_center(rects: &[EmuRect], size: (f32, f32)) -> Option<(f32, f32)> {
    let x0 = rects.iter().map(|r| r.x.0).min()?;
    let y0 = rects.iter().map(|r| r.y.0).min()?;
    let x1 = rects.iter().map(|r| r.x.0 + r.width.0).max()?;
    let y1 = rects.iter().map(|r| r.y.0 + r.height.0).max()?;
    Some((
        (x0 + x1) as f32 / 2. / size.0,
        (y0 + y1) as f32 / 2. / size.1,
    ))
}

/// 倍率を `zoom.0` から `zoom.1` にした後のスクロール位置（0 以下）。`anchor`（紙の上の位置。無ければ
/// 今欄の中央にある所）が欄の中央に来るようにし、端では紙の外を見せない。
fn zoom_offset(
    pane: (f32, f32),
    slide: (f32, f32),
    zoom: (f32, f32),
    offset: (f32, f32),
    anchor: Option<(f32, f32)>,
) -> (f32, f32) {
    let m = 2. * MARGIN;
    let fit = ((pane.0 - m) / slide.0).min((pane.1 - m) / slide.1);
    if !fit.is_finite() || fit <= 0.0 {
        return offset;
    }
    let (old, new) = (
        zoomed_view(pane, slide, zoom.0),
        zoomed_view(pane, slide, zoom.1),
    );
    let axis = |pane: f32, len: f32, old: f32, new: f32, offset: f32, anchor: Option<f32>| {
        let paper = len * fit * zoom.0;
        let at = anchor.unwrap_or((pane / 2. - offset - (old - paper) / 2.) / paper);
        let paper = len * fit * zoom.1;
        (pane / 2. - (new - paper) / 2. - at * paper).clamp(pane - new, 0.)
    };
    (
        axis(pane.0, slide.0, old.0, new.0, offset.0, anchor.map(|a| a.0)),
        axis(pane.1, slide.1, old.1, new.1, offset.1, anchor.map(|a| a.1)),
    )
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.present_on_open && matches!(self.phase, Phase::Ready(_)) {
            self.present_on_open = false;
            self.start_show(0, window, cx);
        }
        self.release_photos(window, cx);
        self.palette_preview(cx);
        if let Some(s) = &self.show {
            return match &s.presenter {
                Some(p) => div().size_full().child(p.clone()),
                None => div().size_full().child(s.show.clone()),
            };
        }
        if let (Phase::Ready(_), Some(v)) = (&self.phase, &self.versions) {
            return div().size_full().child(self.versions_view(v, cx));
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
            Phase::Start { error } => Some(self.start_view(error.as_deref(), cx)),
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
            .notice_bars(cx)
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
            .children(self.context_menu_view(cx))
            .children(self.palette_view(cx))
            .children(self.report_view(cx))
            .children(self.practice_ask_view(cx))
            .children(self.tidy_view(cx))
            .children(self.preflight_view(cx))
            .children(self.close_dialog(cx))
            .children(self.reload_dialog(cx));
        div().size_full().child(root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooming_keeps_the_anchor_in_the_middle() {
        let m = 2. * MARGIN;
        // 紙が欄の内側にちょうど収まる大きさ（倍率 1 で fit = 1）。
        let (pane, slide) = ((800. + m, 400. + m), (800., 400.));
        // 右下の隅を選んで 4 倍: 端で止まる。
        let got = zoom_offset(pane, slide, (1., 4.), (0., 0.), Some((1., 1.)));
        assert_eq!(got, (-2400., -1200.));
        // 中央を選べば中央。
        let got = zoom_offset(pane, slide, (1., 4.), (0., 0.), Some((0.5, 0.5)));
        assert_eq!(got, (-1200., -600.));
        // 選んでいなければ、今中央にある所を保つ（戻せば元の位置）。
        let back = zoom_offset(pane, slide, (4., 2.), got, None);
        assert_eq!(back, (-400., -200.));
    }
}
