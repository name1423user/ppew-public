//! 編集画面の外枠（題名の帯・道具バー・表と画像の帯・左右の欄・状態の帯）。並べ方と寸法は docs/UI-DESIGN.md。
// mutants: untested — GPUI の要素の組み立て（決まりは各モジュールでテスト済み）

mod bars;
mod context;
mod dialogs;
mod marks;
mod pages;
mod side;
mod start;
mod toolbar;

use gpui::{
    AnyElement, ClickEvent, Context, ElementInputHandler, MouseButton, Pixels, Point, ScrollHandle,
    Window, canvas, div, prelude::*, px,
};
use ppew_ui::menu::{menu_bar, menu_row, menu_row_off};
use ppew_ui::shell::{self, spacer, text};
use ppew_ui::{icon, theme};

use crate::autosave::{self, Status};
use crate::command_palette::{self, Command};
use crate::marks::Item;
use crate::page_view::PAGE_GAP;
use crate::reader_mode::{ZOOM_MAX, ZOOM_MIN};
use crate::ui_layout::{self, Panels, SideTab};
use crate::{WriterApp, outline, screen_text, styles_ui};

pub(crate) const APP: theme::AppColor = theme::WRITER;
const EDIT_ZOOM_STEP: u32 = 10;

/// 開いているプルダウン。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Menu {
    Style,
    Font,
    Size,
    Color,
    List,
    Align,
    Insert,
    Export,
    TableRows,
    TableLook,
    Wrap,
    Break,
    /// 余白の印の吹き出し（開いている1件）。
    Mark(Item),
    /// 状態の帯の「変更履歴」。
    Review,
    /// 題名の帯の文書名。
    File,
    /// 本文の右クリックのメニュー（押した位置）。
    Context(Point<Pixels>),
}

impl WriterApp {
    /// 1行に並べるページ数。
    pub(crate) fn columns(&self) -> usize {
        if self.reader.on {
            self.reader.columns()
        } else if self.spread {
            2
        } else {
            1
        }
    }

    /// 紙の倍率を決め直す（描く前に呼ぶ）。利用者が決めた倍率が無ければ、空いた幅に合わせる。
    pub(crate) fn update_layout(&mut self, width: f32) {
        let before = (self.page_scale, self.shown_columns);
        self.shown_columns = self.columns();
        self.page_scale = if self.reader.on {
            self.reader.scale()
        } else if let Some(pct) = self.zoom {
            pct as f32 / 100.0
        } else {
            let Some(o) = self.open.as_ref() else { return };
            let mut room = width;
            if self.outline_open {
                room -= ui_layout::OUTLINE_W;
            }
            if self.source.is_open() {
                room -= crate::source_ui::SOURCE_W;
            }
            if self.side.is_some() {
                room -= ui_layout::RIGHT_W;
            }
            ui_layout::fit_scale(room, o.view.max_width_px(), self.columns(), PAGE_GAP)
        };
        self.relayout = before != (self.page_scale, self.shown_columns);
    }

    pub(crate) fn pinch(&mut self, delta: f32, cx: &mut Context<Self>) {
        if self.reader.on {
            self.reader.zoom_pct = pinch_percent(self.reader.zoom_pct, delta);
        } else {
            let now = (self.page_scale * 100.0).round() as u32;
            self.zoom = Some(pinch_percent(now, delta));
            self.follow = true;
        }
        cx.notify();
    }

    /// ⌘+ / ⌘- / ⌘0（`None`）。閲覧モードは閲覧の拡大率。
    pub(crate) fn zoom_key(&mut self, bigger: Option<bool>, cx: &mut Context<Self>) {
        match (bigger, self.reader.on) {
            (Some(b), false) => return self.zoom_step(b, cx),
            (Some(b), true) => self.reader.zoom(b),
            (None, false) => (self.zoom, self.follow) = (Some(100), true),
            (None, true) => self.reader.zoom_pct = 100,
        }
        cx.notify();
    }

    fn zoom_step(&mut self, bigger: bool, cx: &mut Context<Self>) {
        let now = (self.page_scale * 100.0).round() as u32;
        // 10% きざみの次の段へ。
        let next = if bigger {
            now / EDIT_ZOOM_STEP * EDIT_ZOOM_STEP + EDIT_ZOOM_STEP
        } else {
            now.saturating_sub(1) / EDIT_ZOOM_STEP * EDIT_ZOOM_STEP
        };
        self.zoom = Some(next.clamp(ZOOM_MIN, ZOOM_MAX));
        self.follow = true;
        cx.notify();
    }

    pub(crate) fn save_panels(&self) {
        ui_layout::save(Panels {
            outline: self.outline_open,
            side: self.side,
        });
    }

    /// 右の欄を開く（同じ見出しなら閉じる）。
    pub(crate) fn toggle_side(&mut self, tab: SideTab, cx: &mut Context<Self>) {
        self.side = (self.side != Some(tab)).then_some(tab);
        self.save_panels();
        cx.notify();
    }

    pub(crate) fn toggle_menu(&mut self, m: Menu, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.menu != Some(m);
        self.close_menu(window, cx);
        if open {
            self.menu = Some(m);
            if let Some(b) = self.find.as_mut() {
                b.active = false;
            }
            window.focus(&self.over, cx);
        }
        if open && m == Menu::Style {
            let doc = self.open.as_ref().map(|o| o.input.editor().document());
            let n = doc.map_or(0, |d| styles_ui::choices(d).len());
            let row = |_| cx.focus_handle().tab_stop(true);
            self.menu_rows = (0..n).map(row).collect();
            self.menu_list = ScrollHandle::new();
            self.menu_row_at = None;
        }
    }

    /// ↑↓・Tab で焦点が隠れた行へ移ったら、その行までスクロールする（ホイールでの移動は戻さない）。
    pub(crate) fn follow_menu_focus(&mut self, window: &Window) {
        if self.menu != Some(Menu::Style) {
            return;
        }
        let at = self.menu_rows.iter().position(|h| h.is_focused(window));
        if at != self.menu_row_at {
            self.menu_row_at = at;
            if let Some(i) = at {
                self.menu_list.scroll_to_item(i);
            }
        }
    }

    /// プルダウンを閉じて、文字の入力（IME）を受ける焦点に戻す。
    pub(crate) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        window.focus(&self.focus, cx);
        cx.notify();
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
        label: &'static str,
        on: bool,
        c: Command,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match command_palette::available(c, &self.ctx()) {
            Ok(()) => menu_row(id, label, if on { "✓" } else { "" })
                .on_click(cx.listener(move |v, _, w, cx| v.pick(c, w, cx)))
                .into_any_element(),
            Err(why) => menu_row_off(label, why).into_any_element(),
        }
    }

    /// 題名の帯。空いた所をつかむと窓が動き、2回押すと OS の設定どおりに広がる。
    pub(crate) fn title_bar(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let name = self.open.as_ref().map_or_else(
            || "PPEW Writer".to_string(),
            |o| {
                o.save.path().and_then(|p| p.file_name()).map_or_else(
                    || "無題".to_string(),
                    |n| screen_text::short_name(&n.to_string_lossy()),
                )
            },
        );
        // ボタンの上の操作は、帯（窓の移動・2回押し）に渡さない。
        let group = || {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        let mut bar = if self.open.is_some() {
            // 文書名のメニュー。押す操作は帯（窓の移動）に渡さない。
            let menu = self
                .file_menu(name, cx)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
            shell::title_bar_with(&icon::WRITER_MARK, menu)
        } else {
            shell::title_bar(&icon::WRITER_MARK, name)
        };
        if let Some(o) = self.open.as_ref() {
            let status = o.save.status(o.input.rev);
            let (glyph, failed) = match status {
                Status::Saved => (icon::CHECK, false),
                Status::Dirty | Status::Saving => (icon::SAVING, false),
                Status::Failed => (icon::SAVE_FAILED, true),
                Status::NoOverwrite => (icon::LOCK, false),
            };
            // 保存の表示は押すと保存する（新しい文書は保存先を選ぶ）。
            let state = ppew_ui::button::button("tb-save", "いま保存する")
                .rounded(px(5.))
                .px(px(5.))
                .hover(|s| s.bg(theme::HOVER))
                .tooltip(shell::tip("いま保存する"))
                .child(shell::save_state(
                    glyph,
                    // 一度も保存していない書類を「保存済み」とは言わない。
                    if status == Status::Saved && o.save.path().is_none() {
                        "まだ保存していません"
                    } else {
                        status.label()
                    },
                    failed,
                ))
                .on_click(cx.listener(|v, _, w, cx| v.save(w, cx)));
            bar = bar.child(group().child(state)).child(spacer());
            let mut right = group();
            if !self.reader.on {
                right = right
                    .child(
                        shell::icon_button("tb-undo", icon::UNDO, "元に戻す（⌘Z）", false, APP)
                            .on_click(cx.listener(|v, _, w, cx| {
                                v.run_command(Command::Undo, w, cx);
                            })),
                    )
                    .child(
                        shell::icon_button("tb-redo", icon::REDO, "やり直す（⇧⌘Z）", false, APP)
                            .on_click(cx.listener(|v, _, w, cx| {
                                v.run_command(Command::Redo, w, cx);
                            })),
                    );
            }
            let reading = self.reader.on;
            let switch = |to: bool| {
                cx.listener(move |v: &mut Self, _: &ClickEvent, w, cx| {
                    if v.reader.on != to {
                        v.run_command(Command::ReaderMode, w, cx);
                    }
                })
            };
            bar = bar.child(
                right.child(
                    shell::mode_switch()
                        .child(
                            shell::mode("mode-edit", icon::PEN, "編集", !reading, APP)
                                .on_click(switch(false)),
                        )
                        .child(
                            shell::mode("mode-read", icon::EYE, "閲覧", reading, APP)
                                .on_click(switch(true)),
                        ),
                ),
            );
        }
        menu_bar(bar)
            .id("titlebar")
            .on_mouse_down(MouseButton::Left, cx.listener(|v, _, _, _| v.moving = true))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.moving = false),
            )
            .on_mouse_down_out(cx.listener(|v, _, _, _| v.moving = false))
            .on_mouse_move(cx.listener(|v, _, window, _| {
                if std::mem::take(&mut v.moving) {
                    window.start_window_move();
                }
            }))
            .on_click(|e, window, _| {
                if e.click_count() == 2 {
                    window.titlebar_double_click();
                }
            })
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut bar = menu_bar(shell::status_bar());
        let Some(o) = self.open.as_ref() else {
            return bar;
        };
        let at = outline::page_block(o.input.editor().document(), o.input.body_block());
        let page = o.view.page_of_block(at).unwrap_or(0);
        let mut notes = vec![];
        if let Some(why) = o.save.stopped().filter(|w| *w != autosave::MSG_NO_PATH) {
            notes.push(why.to_string());
        }
        if let Some(n) = &o.input.notice {
            notes.push(n.clone());
        }
        bar = bar
            .child(screen_text::page_and_chars(
                page,
                o.view.page_count(),
                o.info.chars,
            ))
            .child(self.review_button(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(notes.join(" ・ ")),
            );
        // 閲覧モードの拡大率は閲覧の帯にある。
        if !self.reader.on {
            let pct = (self.page_scale * 100.0).round();
            bar = bar.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        shell::zoom_button("zoom-out", icon::MINUS, "縮小", APP)
                            .on_click(cx.listener(|v, _, _, cx| v.zoom_step(false, cx))),
                    )
                    .child(
                        ppew_ui::button::button("zoom-fit", format!("幅に合わせる（{pct}%）"))
                            .rounded(px(5.))
                            .hover(|s| s.bg(theme::HOVER))
                            .w(px(46.))
                            .flex()
                            .justify_center()
                            .tooltip(shell::tip("幅に合わせる"))
                            .child(text(format!("{pct}%"), 12., theme::TEXT_MUTED))
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.zoom = None;
                                v.follow = true;
                                cx.notify();
                            })),
                    )
                    .child(
                        shell::zoom_button("zoom-in", icon::PLUS, "拡大", APP)
                            .on_click(cx.listener(|v, _, _, cx| v.zoom_step(true, cx))),
                    ),
            );
        }
        bar
    }

    pub(crate) fn editor(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let height = f32::from(window.viewport_size().height);
        let width = f32::from(window.viewport_size().width);
        let shown = ui_layout::visible(
            Panels {
                outline: self.outline_open,
                side: self.side,
            },
            self.reader.on,
        );
        let (outline, side) = (shown.outline, shown.side);
        let mut body = div().flex().flex_1().min_h_0();
        if !self.reader.on {
            body = body.children(self.source_pane(cx));
        }
        if outline {
            body = body.child(self.outline_pane(cx));
        }
        body = body.child(self.pages(cx));
        if let Some(tab) = side {
            body = body.child(self.side_panel(tab, cx));
        }
        let (entity, focus) = (cx.entity(), self.focus.clone());
        shell::root()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .child(self.title_bar(cx))
            .when(!self.reader.on, |d| {
                d.child(self.tool_bar(width, height, cx))
                    .children(self.object_bar(cx))
            })
            .children(self.reader_bar(cx))
            .children(self.find_bar_view(cx))
            .children(self.prompt_view(cx))
            .children(self.bars(cx))
            .child(body)
            .child(self.status_bar(cx))
            .children(self.context_menu_view(window, cx))
            .children(self.dialog_view(cx))
            .child(
                // 打った文字と IME をこのビューへ回す。
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                    },
                )
                .absolute()
                .size_0(),
            )
            .children(self.palette_view(cx))
    }
}

/// ピンチの後の倍率（%）。小さな動きでも 1% は進む（四捨五入で止まらないように）。
fn pinch_percent(now: u32, delta: f32) -> u32 {
    let want = (now as f32 * (1.0 + delta)).round().max(0.0) as u32;
    let next = match delta {
        d if d > 0.0 => want.max(now + 1),
        d if d < 0.0 => want.min(now.saturating_sub(1)),
        _ => now,
    };
    next.clamp(ZOOM_MIN, ZOOM_MAX)
}

#[cfg(test)]
mod pinch_tests {
    #[test]
    fn small_pinches_move_and_ends_stop() {
        use super::pinch_percent;
        assert_eq!(pinch_percent(100, 0.001), 101);
        assert_eq!(pinch_percent(100, -0.001), 99);
        assert_eq!(pinch_percent(100, 0.0), 100);
        assert_eq!(pinch_percent(300, 0.5), 300);
    }
}
