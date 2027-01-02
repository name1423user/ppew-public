//! ページ一覧の画面と配線（PD-M4-3c）。決まりは親モジュール。ここは GPUI の窓・非同期の結線だけ。
// mutants: untested — GPUI の Window・Context が要る配線（決まりと保存は親モジュールでテスト済み）。手動確認待ち

use crate::screen::{self, APP};
use ppew_ui::menu::{menu, menu_row};
use ppew_ui::{button, side};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, ClickEvent, Context, ExternalPaths, KeyDownEvent, MouseButton, MouseDownEvent,
    ObjectFit, PathPromptOptions, Pixels, Point, ScrollStrategy, SharedString, Stateful,
    UniformListScrollHandle, Window, div, img, prelude::*, px, uniform_list,
};
use ppew_ui::theme;

use super::{
    BUSY_TEXT, DONE_TEXT, EXTRACTED_TEXT, ITEMS, Item, NO_PATH_TEXT, Op, SAVE_FIRST_TEXT,
    SIGNED_DETAIL, build_with, columns, commit, confirm_text, drop_at, extract_name, read_pdf,
    select, step, targets, thumbs, write_new,
};
use crate::screen::ToolTab;
use crate::{
    Field, PdfApp, State, annotate_ui, form_ui, page_view, render_cache, ui_layout, viewer,
};

const REOPEN_TEXT: &str = "ページを操作した結果を開けなかったので、保存しませんでした";
const MENU_W: f32 = 220.0;
const MENU_H: f32 = 260.0;
const FIRST_TEXT: &str = "先頭のページです";
const LAST_TEXT: &str = "最後のページです";

const ROW_H: f32 = 140.0;
const ROW_THUMB: (f32, f32) = (90.0, 128.0);
const CARD_W: f32 = 196.0;
const CARD_H: f32 = 258.0;
const GRID_GAP: f32 = 28.0;
const GRID_PAD: f32 = 32.0;

#[derive(Default)]
pub struct Ui {
    /// 選んだページ（⌘/Ctrl で付け外し、Shift で範囲）。
    pub(crate) selected: BTreeSet<usize>,
    anchor: usize,
    /// 右クリックのメニュー（ページ, 出した位置）。
    menu: Option<(usize, Point<Pixels>)>,
    pub(crate) thumbs: thumbs::Thumbs,
    list_scroll: UniformListScrollHandle,
    grid_scroll: UniformListScrollHandle,
    /// 左の一覧を最後に合わせたページ。
    shown: Option<usize>,
}

impl Ui {
    pub(crate) fn clear_selection(&mut self) {
        self.selected.clear();
        self.menu = None;
    }
}

#[derive(Clone, Copy)]
struct DraggedPage(usize);

impl Render for DraggedPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(theme::PANEL)
            .border_1()
            .border_color(APP.accent)
            .text_xs()
            .text_color(theme::TEXT)
            .child(format!("{} ページ", self.0 + 1))
    }
}

impl PdfApp {
    /// 中央をページの整理の格子にする。
    pub(crate) fn page_grid_shown(&self) -> bool {
        matches!(self.state, State::Ready(_))
            && self.tool_tab == ToolTab::Page
            && !self.panels.reader
            && self.lock.is_none()
    }

    /// 描画の始めに、サムネイルの持ち物を今の文書に合わせ、左の一覧を今のページへ送る。
    pub(crate) fn pages_frame(&mut self) {
        let State::Ready(v) = &self.state else {
            return;
        };
        self.pages.thumbs.frame(&v.doc.render);
        let n = v.page_count();
        self.pages.selected.retain(|&p| p < n);
        if self.pages.shown != Some(v.current) {
            self.pages.shown = Some(v.current);
            self.pages
                .list_scroll
                .scroll_to_item(v.current, ScrollStrategy::Nearest);
        }
    }

    /// `w`×`h` に収めたサムネイル。無ければ裏で描き、白い紙を出しておく。
    fn thumb(
        &mut self,
        page: usize,
        (w, h): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let State::Ready(v) = &self.state else {
            return div();
        };
        let size = v.doc.sizes.get(page).copied().unwrap_or((595.0, 842.0));
        let render = Arc::clone(&v.doc.render);
        let scale = thumbs::scale(size, window.scale_factor());
        let (image, job) = self.pages.thumbs.request(page, scale);
        if let Some(key) = job {
            cx.spawn(async move |this, cx| {
                let r = Arc::clone(&render);
                let result = cx
                    .background_executor()
                    .spawn(async move { r(page, scale).map(|p| render_cache::image_of(&p)) })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.pages.thumbs.done(&render, key, result) {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        let (w, h) = thumbs::fit(size, w, h);
        div()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .bg(gpui::white())
            .children(image.map(|i| img(i).size_full().object_fit(ObjectFit::Fill)))
    }

    /// クリックの選び・右クリックのメニュー・ドラッグの並べ替えを付ける（左の一覧と格子で共通）。
    fn page_cell(&self, cell: Stateful<gpui::Div>, p: usize, cx: &mut Context<Self>) -> AnyElement {
        let cell = cell.on_click(cx.listener(move |app, e: &ClickEvent, _, cx| {
            let m = e.modifiers();
            app.page_click(p, m.shift, m.secondary(cx), cx)
        }));
        if !self.edit_mode().allows_edit() {
            return cell.into_any_element();
        }
        cell.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |app, e: &MouseDownEvent, _, cx| {
                app.pages.menu = Some((p, e.position));
                cx.notify();
            }),
        )
        .on_drag(DraggedPage(p), |d, _, _, cx| cx.new(|_| *d))
        .drag_over::<DraggedPage>(|s, _, _, _| s.bg(theme::HOVER))
        .on_drop(cx.listener(move |app, d: &DraggedPage, window, cx| {
            // 選んだページをつかんだら、選んだ全部を動かす。
            let from = targets(&app.pages.selected, d.0);
            if !from.contains(&p) {
                app.page_run(drop_at(&from, p), None, window, cx);
            }
        }))
        // 外から落とした PDF は、そのページの前に入れる。
        .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(theme::HOVER))
        .on_drop(cx.listener(move |app, d: &ExternalPaths, window, cx| {
            let others = crate::pdf_files(d);
            if others.is_empty() {
                app.open_dropped(d, window, cx);
            } else {
                app.page_run(Op::Insert { at: p, others }, None, window, cx);
            }
        }))
        .into_any_element()
    }

    pub(crate) fn pages_list(&self, body: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        let State::Ready(v) = &self.state else {
            return body.child(screen::note("ページがここに並びます"));
        };
        let list = uniform_list(
            "page-rows",
            v.page_count(),
            cx.processor(|app, range: std::ops::Range<usize>, window, cx| {
                range
                    .map(|p| {
                        let State::Ready(v) = &app.state else {
                            return div().into_any_element();
                        };
                        let on = p == v.current || app.pages.selected.contains(&p);
                        let thumb = app.thumb(p, ROW_THUMB, window, cx);
                        let row = button::button(("page-row", p), format!("{}ページ", p + 1))
                            .aria_selected(on)
                            // uniform_list の行は中身の幅で測られるので、幅を決めて渡す。
                            .w(px(ui_layout::LEFT_W - 17.0))
                            .h(px(ROW_H))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(10.0))
                            .rounded(px(5.0))
                            .text_size(px(12.0))
                            .hover(|s| s.bg(theme::HOVER))
                            .when(on, |b| b.bg(APP.tint).text_color(APP.accent))
                            .child(div().w(px(32.0)).child(format!("{}", p + 1)))
                            .child(thumb);
                        app.page_cell(row, p, cx)
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.pages.list_scroll)
        .flex_1()
        .min_h_0();
        body.child(list)
    }

    /// 中央の格子（ページの整理）。
    pub(crate) fn page_grid(&self, cx: &mut Context<Self>) -> gpui::Div {
        let base = div().flex_1().min_w_0().min_h_0().flex().flex_col();
        let State::Ready(v) = &self.state else {
            return base;
        };
        let count = v.page_count();
        let cols = columns(self.view_px.0, CARD_W, GRID_GAP, GRID_PAD);
        let rows = uniform_list(
            "page-grid",
            count.div_ceil(cols),
            cx.processor(move |app, range: std::ops::Range<usize>, window, cx| {
                range
                    .map(|r| {
                        let mut row = div()
                            .flex()
                            .gap(px(GRID_GAP))
                            .px(px(GRID_PAD))
                            .pt(px(GRID_GAP));
                        for p in r * cols..count.min((r + 1) * cols) {
                            row = row.child(app.page_card(p, window, cx));
                        }
                        row
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.pages.grid_scroll)
        .flex_1()
        .min_h_0();
        base.child(rows)
    }

    fn page_card(&mut self, p: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let on = self.pages.selected.contains(&p);
        let thumb = self.thumb(p, (thumbs::BOX_W, thumbs::BOX_H), window, cx);
        let card = button::button(("page-card", p), format!("{}ページ", p + 1))
            .aria_selected(on)
            .w(px(CARD_W))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .w(px(CARD_W - 2.0))
                    .h(px(CARD_H))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.0))
                    .border_2()
                    .border_color(if on {
                        APP.accent
                    } else {
                        gpui::transparent_black().into()
                    })
                    .when(on, |d| d.bg(APP.tint))
                    .child(thumb),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(if on { APP.accent } else { theme::TEXT })
                    .child(format!("{}", p + 1)),
            );
        self.page_cell(card, p, cx)
    }

    /// 右の欄の「選んだページ」。
    pub(crate) fn page_selection_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        let chosen: Vec<usize> = self.pages.selected.iter().copied().collect();
        let title = match chosen.as_slice() {
            [] => "選んでいません".to_string(),
            [p] => format!("{} ページ", p + 1),
            _ => format!("{}ページを選択", chosen.len()),
        };
        let mut body = side::section("選んだページ").child(
            div()
                .text_size(px(14.0))
                .font_weight(gpui::FontWeight::BOLD)
                .child(SharedString::from(title)),
        );
        if let Some(&first) = chosen.first() {
            let op = |id: &'static str, label: &'static str, item: Item| {
                button::normal(id, label, APP)
                    .flex_1()
                    .on_click(cx.listener(move |app, _, w, cx| app.page_pick(item, first, w, cx)))
            };
            let pair = |a, b| div().flex().gap(px(6.0)).child(a).child(b);
            body = body
                .child(side::row(
                    "移動",
                    pair(
                        op("sel-earlier", "前へ", Item::Earlier),
                        op("sel-later", "後ろへ", Item::Later),
                    ),
                ))
                .child(side::row(
                    "回転",
                    pair(
                        op("sel-left", "左へ90°", Item::Left),
                        op("sel-right", "右へ90°", Item::Right),
                    ),
                ))
                .child(
                    div()
                        .flex()
                        .child(op("sel-delete", "ページを削除", Item::Delete)),
                );
        }
        div()
            .flex()
            .flex_col()
            .child(body)
            .child(side::section("保存のしかた").child(screen::note(
                "ページの操作は、PDF を書き直して保存します。元のファイルは控えに残ります。",
            )))
    }

    /// 格子のキー: 矢印で選びを動かし（Shift で範囲）、Delete で削除。扱ったら `true`。
    pub(crate) fn page_grid_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let State::Ready(v) = &self.state else {
            return false;
        };
        let (count, current) = (v.page_count(), v.current);
        let cols = columns(self.view_px.0, CARD_W, GRID_GAP, GRID_PAD);
        let step = match event.keystroke.key.as_str() {
            "left" => -1,
            "right" => 1,
            "up" => -(cols as isize),
            "down" => cols as isize,
            "delete" | "backspace" => {
                if let Some(&first) = self.pages.selected.iter().next() {
                    self.page_pick(Item::Delete, first, window, cx);
                }
                return true;
            }
            _ => return false,
        };
        let to = current
            .saturating_add_signed(step)
            .min(count.saturating_sub(1));
        self.page_click(to, event.keystroke.modifiers.shift, false, cx);
        self.pages
            .grid_scroll
            .scroll_to_item(to / cols, ScrollStrategy::Nearest);
        true
    }

    fn page_click(&mut self, page: usize, shift: bool, toggle: bool, cx: &mut Context<Self>) {
        let State::Ready(v) = &self.state else {
            return;
        };
        if self.pages.selected.is_empty() {
            self.pages.anchor = v.current;
        }
        select(
            &mut self.pages.selected,
            &mut self.pages.anchor,
            page,
            shift,
            toggle,
        );
        self.go_to(page, cx);
        cx.notify();
    }

    /// 右クリックのメニューを閉じる。開いていたら `true`。
    pub(crate) fn page_menu_close(&mut self, cx: &mut Context<Self>) -> bool {
        let was = self.pages.menu.take().is_some();
        if was {
            cx.notify();
        }
        was
    }

    pub(crate) fn page_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let (page, at) = self.pages.menu?;
        let size = window.viewport_size();
        let x = at.x.min(size.width - px(MENU_W)).max(px(0.0));
        let y = at.y.min(size.height - px(MENU_H)).max(px(0.0));
        let n = targets(&self.pages.selected, page).len();
        let title = if n > 1 {
            format!("{n} ページ")
        } else {
            format!("{} ページ", page + 1)
        };
        let close = cx.listener(|app: &mut Self, _: &(), _, cx| {
            app.page_menu_close(cx);
        });
        let mut rows = menu(&self.over, MENU_W, close).child(
            div()
                .px(px(10.0))
                .py(px(3.0))
                .text_color(theme::TEXT_MUTED)
                .child(SharedString::from(title)),
        );
        for (i, (item, label)) in ITEMS.into_iter().enumerate() {
            rows = rows.child(menu_row(("page-menu-item", i), label, "").on_click(
                cx.listener(move |app, _, window, cx| app.page_pick(item, page, window, cx)),
            ));
        }
        let menu = div().absolute().left(x).top(y).child(rows);
        Some(menu)
    }

    /// 何も変えなかった理由を状態の帯に出す。
    pub(crate) fn page_note(&mut self, text: &'static str, cx: &mut Context<Self>) {
        self.annot.status = Some(text);
        cx.notify();
    }

    pub(crate) fn page_pick(
        &mut self,
        item: Item,
        page: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pages.menu = None;
        cx.notify();
        let State::Ready(v) = &self.state else {
            return;
        };
        let pages = targets(&self.pages.selected, page);
        let after = pages.last().copied().unwrap_or(page);
        let (width, height) = v.doc.sizes.get(after).copied().unwrap_or((595.0, 842.0));
        let op = match item {
            Item::Right => Op::Rotate { pages, degrees: 90 },
            Item::Left => Op::Rotate {
                pages,
                degrees: -90,
            },
            Item::Delete => return self.page_confirm_run(Op::Delete(pages), window, cx),
            Item::Earlier => match step(v.page_count(), &pages, false) {
                Some(op) => op,
                None => return self.page_note(FIRST_TEXT, cx),
            },
            Item::Later => match step(v.page_count(), &pages, true) {
                Some(op) => op,
                None => return self.page_note(LAST_TEXT, cx),
            },
            Item::Blank => Op::Blank {
                at: after + 1,
                width,
                height,
            },
            Item::Insert => return self.page_insert(after + 1, window, cx),
            Item::Extract => return self.page_extract(pages, window, cx),
        };
        self.page_run(op, None, window, cx);
    }

    /// 確認が要る操作は、聞いてから実行する。
    fn page_confirm_run(&mut self, op: Op, window: &mut Window, cx: &mut Context<Self>) {
        let Some((title, detail)) = confirm_text(&op) else {
            return self.page_run(op, None, window, cx);
        };
        if self.page_ready(cx).is_none() {
            return;
        }
        let mark = self.page_mark();
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            title,
            Some(detail),
            &[
                gpui::PromptButton::ok("削除"),
                gpui::PromptButton::cancel("キャンセル"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.page_same(mark.as_ref()) {
                        app.page_run(op, None, window, cx);
                    }
                });
            }
        })
        .detach();
    }

    /// ダイアログを出している間に文書が入れ替わっていないかを見る目印。
    fn page_mark(&self) -> Option<Arc<page_view::RenderFn>> {
        match &self.state {
            State::Ready(v) => Some(Arc::clone(&v.doc.render)),
            _ => None,
        }
    }

    fn page_same(&self, mark: Option<&Arc<page_view::RenderFn>>) -> bool {
        matches!((&self.state, mark), (State::Ready(v), Some(m)) if Arc::ptr_eq(&v.doc.render, m))
    }

    /// ページを操作してよいか。だめなら理由を出す。
    pub(crate) fn page_ready(&mut self, cx: &mut Context<Self>) -> Option<PathBuf> {
        if !self.form_commit() {
            return None;
        }
        if !matches!(self.state, State::Ready(_))
            || self.panels.reader
            || self.text_keep(cx)
            || self.external_now(cx)
        {
            return None;
        }
        let busy = self.saving || self.sign.is_some() || self.sig_placing();
        let why = if busy {
            BUSY_TEXT
        } else if self.unsaved() {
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

    fn page_insert(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.page_ready(cx).is_none() {
            return;
        }
        let mark = self.page_mark();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(others))) = rx.await
                && !others.is_empty()
            {
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.page_same(mark.as_ref()) {
                        app.page_run(Op::Insert { at, others }, None, window, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn page_extract(&mut self, pages: Vec<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.page_ready(cx) else {
            return;
        };
        let mark = self.page_mark();
        let dir = self.base_dir.clone().unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&extract_name(&path)));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(dest))) = rx.await {
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.page_same(mark.as_ref()) {
                        app.page_run(Op::Extract(pages), Some(dest), window, cx);
                    }
                });
            }
        })
        .detach();
    }

    /// 裏で組み直し → 署名があれば確認 → 書き込み。`dest` は抽出の保存先。
    fn page_run(
        &mut self,
        op: Op,
        dest: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.page_ready(cx) else {
            return;
        };
        // 全体の書き換えは、前に控えを取っていても毎回取る。
        let backup = true;
        let focus = op.focus();
        let keep = op.selected_after();
        let rewrites = op.rewrites_original();
        self.saving = true;
        self.error = None;
        self.annot.status = Some("保存しています…");
        let pw = self.password.clone();
        cx.spawn_in(window, async move |this, cx| {
            let source = path.clone();
            let built = cx
                .background_executor()
                .spawn(async move {
                    let data = read_pdf(&source)?;
                    let built = build_with(&data, &op, pw.as_ref().map(|p| p.as_str()))?;
                    // 開けない結果は書かない。
                    let doc = if rewrites {
                        let bytes = Arc::new(built.bytes.clone());
                        let d = match pw {
                            Some(p) => page_view::document_with_password(bytes, p).ok(),
                            None => page_view::document(bytes).ok(),
                        };
                        Some(d.ok_or(REOPEN_TEXT)?)
                    } else {
                        None
                    };
                    Ok::<_, &'static str>((data, built, doc))
                })
                .await;
            let (data, built, doc) = match built {
                Ok(x) => x,
                Err(t) => {
                    let _ = this.update(cx, |app, cx| app.page_done(Err(t), focus, cx));
                    return;
                }
            };
            let (path, backup) = if built.breaks_signature {
                let go = crate::sign_ui::ask_signed(
                    &this,
                    cx,
                    SIGNED_DETAIL,
                    path.clone(),
                    std::sync::Arc::new(data.clone()),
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
                .spawn(async move {
                    match dest {
                        Some(dest) => write_new(&dest, &built.bytes),
                        None => commit(&path, &data, &built.bytes, backup),
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let done = r.is_ok();
                app.page_done(r.map(|()| doc), focus, cx);
                if done {
                    app.pages.selected = keep.into_iter().collect();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// `Ok(None)` は抽出（表示中の文書は変わらない）。
    pub(crate) fn page_done(
        &mut self,
        r: Result<Option<page_view::Doc>, &'static str>,
        focus: usize,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        self.annot.status = None;
        match r {
            Err(t) => self.error = Some(t),
            Ok(None) => self.annot.status = Some(EXTRACTED_TEXT),
            Ok(Some(doc)) => {
                let bytes = Some(Arc::clone(&doc.bytes));
                // ページ番号が変わるので、番号に結びつく状態はすべて作り直す。
                self.annot = annotate_ui::AnnotState::default();
                self.annot.init_pages(&doc.sizes);
                self.annot.status = Some(DONE_TEXT);
                if let State::Ready(old) = &mut self.state {
                    let mut v = viewer::Viewer::new(doc);
                    (v.mode, v.zoom) = (old.mode, old.zoom);
                    v.goto_page(focus);
                    **old = v;
                }
                self.form = form_ui::FormState::default();
                self.text_close();
                if self.field == Field::Form {
                    self.field = Field::None;
                }
                self.search.invalidate();
                self.actions.clear();
                self.attachments = None;
                self.outline = Default::default();
                self.pages.clear_selection();
                self.pages.thumbs = Default::default();
                self.pages.shown = None;
                self.backed_up = true;
                self.rebase(bytes);
                self.load_outline(cx);
            }
        }
        cx.notify();
    }
}
