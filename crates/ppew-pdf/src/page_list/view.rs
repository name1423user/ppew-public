//! ページ一覧の画面と配線（PD-M4-3c）。決まりは親モジュール。ここは GPUI の窓・非同期の結線だけ。
// mutants: untested — GPUI の Window・Context が要る配線（決まりと保存は親モジュールでテスト済み）。手動確認待ち

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    Context, MouseButton, MouseDownEvent, PathPromptOptions, Pixels, Point, SharedString, Window,
    div, prelude::*, px,
};
use ppew_ui::{panel, theme};

use super::{
    BUSY_TEXT, DONE_TEXT, EXTRACTED_TEXT, ITEMS, Item, NO_PATH_TEXT, Op, SAVE_FIRST_TEXT,
    SIGNED_DETAIL, SIGNED_TITLE, build_with, commit, confirm_text, extract_name, read_pdf, targets,
    write_new,
};
use crate::{Field, PdfApp, State, annotate_ui, form_ui, page_view, search_ui, ui_layout, viewer};

const REOPEN_TEXT: &str = "ページを操作した結果を開けなかったので、保存しませんでした";
const MENU_W: f32 = 220.0;
const MENU_H: f32 = 260.0;

#[derive(Default)]
pub struct Ui {
    /// Shift+クリックで選んだ範囲（起点, 終点）。
    selection: Option<(usize, usize)>,
    /// 右クリックのメニュー（ページ, 出した位置）。
    menu: Option<(usize, Point<Pixels>)>,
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
            .border_color(theme::ACCENT)
            .text_xs()
            .text_color(theme::TEXT)
            .child(format!("{} ページ", self.0 + 1))
    }
}

impl PdfApp {
    pub(crate) fn pages_list(&self, body: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        let State::Ready(v) = &self.state else {
            return body.child(panel::hint("ページがここに並びます"));
        };
        let range = search_ui::list_window(v.page_count(), Some(v.current), 200);
        let note = ui_layout::more_note(v.page_count(), range.len());
        let editable = self.edit_mode().allows_edit();
        let selected = self.pages.selection;
        let mut rows = div()
            .id("page-rows")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll();
        for p in range {
            let on = p == v.current
                || selected.is_some_and(|(a, b)| a != b && (a.min(b)..=a.max(b)).contains(&p));
            let mut row = Self::list_row(("page-row", p), format!("{}", p + 1), 0.0, on)
                .flex_none()
                .on_click(cx.listener(move |app, e: &gpui::ClickEvent, _, cx| {
                    app.page_click(p, e.modifiers().shift, cx)
                }));
            if editable {
                row = row
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |app, e: &MouseDownEvent, _, cx| {
                            app.pages.menu = Some((p, e.position));
                            cx.notify();
                        }),
                    )
                    .on_drag(DraggedPage(p), |d, _, _, cx| cx.new(|_| *d))
                    .drag_over::<DraggedPage>(|s, _, _, _| s.bg(theme::HOVER))
                    .on_drop(cx.listener(move |app, d: &DraggedPage, window, cx| {
                        if d.0 != p {
                            let op = Op::Move { from: d.0, to: p };
                            app.page_run(op, None, window, cx);
                        }
                    }));
            }
            rows = rows.child(row);
        }
        let body = body.child(rows);
        match note {
            Some(n) => body.child(panel::hint(n)),
            None => body,
        }
    }

    fn page_click(&mut self, page: usize, shift: bool, cx: &mut Context<Self>) {
        let State::Ready(v) = &self.state else {
            return;
        };
        if shift {
            let anchor = self.pages.selection.map_or(v.current, |s| s.0);
            self.pages.selection = Some((anchor, page));
            cx.notify();
        } else {
            self.pages.selection = Some((page, page));
            self.go_to(page, cx);
        }
    }

    /// 今のページの操作メニューを `at` に出す（道具バーの「ページ」）。
    pub(crate) fn page_menu_open(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let current = match &self.state {
            State::Ready(v) if self.edit_mode().allows_edit() => v.current,
            _ => return,
        };
        self.pages.menu = Some((current, at));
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
        let n = targets(self.pages.selection, page).len();
        let title = if n > 1 {
            format!("{n} ページ")
        } else {
            format!("{} ページ", page + 1)
        };
        let mut menu = div()
            .id("page-menu")
            .absolute()
            .left(x)
            .top(y)
            .w(px(MENU_W))
            .p_1()
            .flex()
            .flex_col()
            .bg(theme::PANEL)
            .border_1()
            .border_color(theme::BORDER)
            .rounded_md()
            .occlude()
            .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                app.page_menu_close(cx);
            }))
            .child(panel::hint(SharedString::from(title)));
        for (i, (item, label)) in ITEMS.into_iter().enumerate() {
            menu = menu.child(panel::button(("page-menu-item", i), label).on_click(
                cx.listener(move |app, _, window, cx| app.page_pick(item, page, window, cx)),
            ));
        }
        Some(menu)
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
        let pages = targets(self.pages.selection, page);
        let after = pages.last().copied().unwrap_or(page);
        let (width, height) = v.doc.sizes.get(after).copied().unwrap_or((595.0, 842.0));
        let op = match item {
            Item::Right => Op::Rotate { pages, degrees: 90 },
            Item::Left => Op::Rotate {
                pages,
                degrees: -90,
            },
            Item::Delete => return self.page_confirm_run(Op::Delete(pages), window, cx),
            Item::Earlier if page == 0 => return,
            Item::Earlier => Op::Move {
                from: page,
                to: page - 1,
            },
            Item::Later if page + 1 >= v.page_count() => return,
            Item::Later => Op::Move {
                from: page,
                to: page + 1,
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
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut v))) = rx.await
                && let Some(other) = v.pop()
            {
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.page_same(mark.as_ref()) {
                        app.page_run(Op::Insert { at, other }, None, window, cx);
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
        let backup = !self.backed_up;
        let focus = op.focus();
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
            if built.breaks_signature {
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
                    let _ = this.update(cx, |app, cx| {
                        app.saving = false;
                        app.annot.status = None;
                        cx.notify();
                    });
                    return;
                }
            }
            let r = cx
                .background_executor()
                .spawn(async move {
                    match dest {
                        Some(dest) => write_new(&dest, &built.bytes),
                        None => commit(&path, &data, &built.bytes, backup),
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| app.page_done(r.map(|()| doc), focus, cx));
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
                self.pages.selection = None;
                self.backed_up = true;
                self.rebase(bytes);
                self.load_outline(cx);
            }
        }
        cx.notify();
    }
}
