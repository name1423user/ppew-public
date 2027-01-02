//! 編集画面の外枠（題名の帯・道具バー・数式バー・表・右の欄・下の帯）の組み立て。寸法は docs/UI-DESIGN.md。
//! 高さは `ui_layout` の定数と同じにする（クリックと IME の位置の元）。
// mutants: untested — GPUI の要素の組み立て（決まりは各モジュールでテスト済み）

mod side;
mod title;
mod toolbar;

use gpui::{
    Context, ElementInputHandler, MouseButton, MouseDownEvent, Pixels, Point, Window, anchored,
    canvas, deferred, div, point, prelude::*, px,
};
use ppew_sml::PasteKind;
use ppew_ui::button::button;
use ppew_ui::menu::{menu_bar, menu_row, menu_row_off, menu_sep};
use ppew_ui::{icon, notice, panel, shell};

use crate::chart_edit::{ChartField, NewKind};
use crate::command_palette::{self, Command};
use crate::editor;
use crate::grid::HDR_W;
use crate::sheet_view::{self, Book, Pane};
use crate::structure::StructCmd;
use crate::ui_layout::{self, FORMULA_H, Layout, NAME_BOX_W, READER_BAR_H};
use crate::{
    DraggedTab, Phase, SheetsApp, chart_outline, disabled, grid_cells, input_children, list_menu,
    popup, sheet_tabs, theme,
};

const APP: theme::AppColor = theme::SHEETS;

/// グラフのメニューの、種類を変える行の名前。
fn kind_row(k: NewKind) -> &'static str {
    match k {
        NewKind::Bar => "棒グラフにする",
        NewKind::Line => "折れ線グラフにする",
        NewKind::Pie => "円グラフにする",
        NewKind::Scatter => "散布図にする",
        NewKind::Area => "面グラフにする",
    }
}

/// 開いているメニュー。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Menu {
    /// 題名の帯の文書名。
    File,
    Font,
    TextColor,
    Fill,
    Border,
    Align,
    NumFmt,
    Insert,
    Data,
    ChartKind,
    Export,
    /// 表を右クリックした所（ウィンドウの座標）。
    Cell {
        x: f32,
        y: f32,
    },
    /// シートタブを右クリックした所（そのシートを表示中にしてから出す）。
    Tab {
        x: f32,
        y: f32,
    },
    /// グラフを右クリックした所（そのグラフを選んでから出す）。
    Chart {
        x: f32,
        y: f32,
    },
}

impl SheetsApp {
    /// 下の帯の − ・ 100% ・ ＋（Writer・Slides と同じ並び）。
    fn zoom_controls(&self, cx: &mut Context<Self>) -> gpui::Div {
        let run = |c: Command| {
            cx.listener(move |v: &mut Self, _: &gpui::ClickEvent, w, cx| v.run_command(c, w, cx))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .child(
                shell::zoom_button("zoom-out", icon::MINUS, "縮小", APP)
                    .on_click(run(Command::Zoom(false))),
            )
            .child(
                button(
                    "zoom-reset",
                    format!("100% に戻す（{}%）", (self.zoom * 100.0).round()),
                )
                .rounded(px(5.))
                .hover(|s| s.bg(theme::HOVER))
                .w(px(46.))
                .flex()
                .justify_center()
                .tooltip(shell::tip("100% に戻す"))
                .child(shell::text(
                    format!("{}%", (self.zoom * 100.0).round()),
                    12.,
                    theme::TEXT_MUTED,
                ))
                .on_click(run(Command::ZoomReset)),
            )
            .child(
                shell::zoom_button("zoom-in", icon::PLUS, "拡大", APP)
                    .on_click(run(Command::Zoom(true))),
            )
    }

    /// 閲覧の帯: 読むだけであることと、検索。
    fn reader_bar(&self, cx: &mut Context<Self>) -> gpui::Div {
        menu_bar(div())
            .h(px(READER_BAR_H))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER)
            .child(icon::icon(icon::EYE, 16., APP.accent))
            .child(shell::text("閲覧モード（読み取り専用）", 12., theme::TEXT).mr(px(6.)))
            .child(
                shell::tool("reader-find", icon::SEARCH, "検索", false, APP)
                    .on_click(cx.listener(|v, _, w, cx| v.run_command(Command::Find, w, cx))),
            )
    }

    pub(crate) fn toggle_menu(&mut self, m: Menu, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.menu != Some(m);
        self.close_menu(window, cx);
        if open {
            // 右の欄の打ちかけは当ててから開く。
            if let Phase::Ready(b) = &mut self.phase {
                b.leave_field();
                b.list_menu = None;
            }
            if m == Menu::File {
                self.reload_recent();
            }
            self.menu = Some(m);
            window.focus(&self.over, cx);
            cx.notify();
        }
    }

    /// 表を右クリック: グラフの上ならそのグラフのメニュー。ほかは、選んだ範囲の外ならそのセルを選んで
    /// セルのメニューを出す。
    // mutants: untested — MouseDownEvent と焦点の配線（window_tests の explain_opens_from_a_right_click で通す）
    fn right_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.layout(window);
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        let (x, y) = sheet_view::to_grid(&l, f32::from(e.position.x), f32::from(e.position.y));
        let fz = b.panes();
        let src = &*b.sheets[b.active].1;
        let head = b.state.hit_head(x, y, src, fz);
        let at = b.state.hit_test(x, y, src, fz);
        if head.is_none() && at.is_none() {
            return;
        }
        b.leave_field();
        if !b.commit_edit() {
            cx.notify();
            return;
        }
        let (px_x, px_y) = (f32::from(e.position.x), f32::from(e.position.y));
        if head.is_none() && b.chart_mouse_down(x, y, l.view()) {
            // 右ボタンではドラッグしない。閲覧モードのグラフには変える操作が無いのでメニューを出さない。
            b.chart_cancel_drag();
            let reader = b.reader;
            self.menu = None;
            if !reader {
                self.toggle_menu(Menu::Chart { x: px_x, y: px_y }, window, cx);
            }
            cx.notify();
            return;
        }
        if let Some(head) = head {
            b.right_click_head(head);
        } else if let Some(at) = at
            && !b.sel.rect(b.state.sel).contains(at.0, at.1)
        {
            let src = &*b.sheets[b.active].1;
            b.state.select(at.0, at.1, src, l.view(), fz);
            b.sel.collapse();
        }
        self.menu = None;
        self.toggle_menu(Menu::Cell { x: px_x, y: px_y }, window, cx);
    }

    /// シートタブを右クリック: そのシートに切り替えて、シートのメニューを出す（閲覧モードは出さない）。
    // mutants: untested — MouseDownEvent と焦点の配線（window_tests の right_click_on_a_sheet_tab で通す）
    fn right_tab(&mut self, i: usize, at: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        if !b.can_edit_sheets() {
            return;
        }
        b.leave_field();
        if b.commit_edit() && b.switch(i) {
            self.menu = None;
            let (x, y) = (f32::from(at.x), f32::from(at.y));
            self.toggle_menu(Menu::Tab { x, y }, w, cx);
        }
        cx.notify();
    }

    /// 機能を呼ぶ行を順に足す（id は `ctx-番号`）。
    fn command_rows(
        &self,
        mut menu: gpui::Div,
        list: &[(&'static str, Command)],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        for (i, (label, c)) in list.iter().enumerate() {
            menu = menu.child(self.command_row(("ctx", i), *label, *c, cx));
        }
        menu
    }

    /// 右クリックのメニュー（セル・シートタブ・グラフ）。
    fn context_menu(&self, b: &Book, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let m @ (Menu::Cell { x, y } | Menu::Tab { x, y } | Menu::Chart { x, y }) = self.menu?
        else {
            return None;
        };
        let menu = self.dropdown(m, 240., cx, |v, mut menu, cx| match m {
            Menu::Tab { .. } => v.command_rows(
                menu,
                &[
                    ("名前の変更", Command::RenameSheet),
                    ("シートを追加", Command::AddSheet),
                    ("シートを複製", Command::DuplicateSheet),
                    ("シートを削除", Command::DeleteSheet),
                    ("左へ移動", Command::MoveSheet(false)),
                    ("右へ移動", Command::MoveSheet(true)),
                ],
                cx,
            ),
            Menu::Chart { .. } => {
                let mut list = Vec::new();
                // 未対応の種類のグラフは削除だけ。
                if b.selected_spec().is_some() {
                    let field = |f| Command::Field(crate::format_panel::Field::Chart(f));
                    list.extend([
                        ("タイトルを編集", field(ChartField::Title)),
                        ("横軸のタイトルを編集", field(ChartField::XTitle)),
                        ("縦軸のタイトルを編集", field(ChartField::YTitle)),
                        ("データ範囲を編集", field(ChartField::Data)),
                        ("凡例の表示を切り替え", Command::ChartLegend),
                        ("目盛り線の表示を切り替え", Command::ChartGridlines),
                    ]);
                    list.extend(NewKind::ALL.map(|k| (kind_row(k), Command::ChartKind(k))));
                }
                if b.picture_selected() {
                    list.extend([
                        ("切り取り", Command::Cut),
                        ("コピー", Command::Copy),
                        ("画像を削除", Command::ChartDelete),
                    ]);
                } else {
                    list.push(("グラフを削除", Command::ChartDelete));
                }
                v.command_rows(menu, &list, cx)
            }
            _ => {
                menu = v.command_rows(
                    menu,
                    &[
                        ("切り取り", Command::Cut),
                        ("コピー", Command::Copy),
                        ("貼り付け", Command::Paste(PasteKind::All)),
                        ("値の貼り付け", Command::Paste(PasteKind::Values)),
                    ],
                    cx,
                );
                let clear = "内容を消去";
                menu = menu.child(if b.can_edit_sheets() {
                    menu_row("cell-clear", clear, "")
                        .on_click(cx.listener(|v, _, w, cx| {
                            v.close_menu(w, cx);
                            v.book_op(Book::clear_selection, cx);
                        }))
                        .into_any_element()
                } else {
                    menu_row_off(clear, command_palette::NOT_EDITABLE).into_any_element()
                });
                menu = menu.child(menu_sep());
                // 挿入・削除（セルでも使える）と、見出しで選んだときの非表示など。
                let whole = b.sel.whole;
                for (i, s) in StructCmd::BUTTONS.into_iter().enumerate() {
                    if s.enabled(whole) {
                        let row =
                            v.command_row(("cell-struct", i), s.name(), Command::Struct(s), cx);
                        menu = menu.child(row);
                    }
                }
                if whole.is_none() {
                    menu = menu.child(v.command_row(
                        ("cell", 0),
                        "この数字はどこから",
                        Command::Explain,
                        cx,
                    ));
                }
                menu
            }
        })?;
        Some(
            deferred(
                anchored()
                    .position(point(px(x), px(y)))
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    /// メニューを閉じて、文字の入力（IME）を受ける焦点に戻す。
    pub(crate) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    pub(crate) fn editor(
        &mut self,
        l: Layout,
        width: f32,
        pane: Pane,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let chart_el = self.chart_layer(l, cx);
        let panel_open = self.panel_open(width);
        let Phase::Ready(b) = &self.phase else {
            return div();
        };
        let rect = b.sel.rect(b.state.sel);
        let ins = b.inspect();
        let reader = b.reader;
        let formula = b.formula_text();
        let formula_note = b.formula_note();
        let exact_note = b.exact_info().map(|i| Self::exact_note(&i, cx));
        let editing = b.edit.is_some();
        let formula_view = b.edit_view().unwrap_or_else(|| sheet_view::EditView {
            text: formula.clone(),
            marks: Vec::new(),
            selection: None,
            caret: 0,
        });
        let popup_el = b.popup().and_then(|p| {
            let at = b.popup_place(&p, l.view(), l.zoom)?;
            Some(popup(p, at, l.grid_size.1))
        });
        let list_el = list_menu(b, l, &self.list_scroll, cx);
        let summary = ui_layout::summary_text(&rect, &ui_layout::summarize(b.src(), &rect));
        // グラフだけのシート（別のシートを参照する集計など）には「空です」を出さない。
        let blank = b.is_blank() && b.charts.views.is_empty();

        // 数式バー（表示のみ）。
        let formula_bar = div()
            .h(px(FORMULA_H))
            .flex_none()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(theme::BORDER)
            .text_size(px(12.))
            .child(
                div()
                    .w(px(NAME_BOX_W))
                    .h_full()
                    .border_r_1()
                    .border_color(theme::BORDER)
                    .child(self.name_box(b, &rect, cx)),
            )
            .child(div().px_2().text_color(theme::TEXT_MUTED).child("fx"))
            .child(
                ppew_ui::a11y::named(div().id("formula-input"), gpui::Role::TextInput, "数式バー")
                    .aria_value(formula.clone())
                    .flex_1()
                    .h_full()
                    .relative()
                    .border_1()
                    .border_color(if pane == Pane::Formula {
                        theme::FOCUS
                    } else {
                        gpui::transparent_black().into()
                    })
                    .map(|d| {
                        // 編集中は下へ伸びて、折り返した行と改行した行が全部見える。
                        let content = editor::fill_editor(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .w_full()
                                .min_h_full()
                                .flex()
                                .flex_col()
                                .justify_center()
                                .line_height(px(16.))
                                .bg(theme::PANEL),
                            &formula_view,
                            editing.then_some(theme::CARET),
                            self.bar_editor.clone(),
                        )
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|v, e: &MouseDownEvent, window, cx| {
                                window.focus(&v.focus, cx);
                                v.pane = Pane::Formula;
                                if let Phase::Ready(b) = &mut v.phase {
                                    b.click_formula_bar();
                                }
                                v.press_editor(v.bar_editor.clone(), e, cx);
                            }),
                        )
                        .on_mouse_move(cx.listener(Self::drag_editor))
                        .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up));
                        if editing {
                            d.child(deferred(content))
                        } else {
                            d.overflow_hidden().child(content)
                        }
                    }),
            )
            .children(formula_note.map(|n| {
                div()
                    .flex_none()
                    .px_2()
                    .text_color(theme::TEXT_MUTED)
                    .child(n)
            }))
            .children(exact_note);

        let mut grid = div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::scroll))
            .on_pinch(cx.listener(Self::pinch))
            .relative()
            .flex_none()
            .w(px(l.grid_size.0))
            .h(px(l.grid_size.1))
            .when(pane == Pane::Grid, |d| {
                d.focus_visible(|s| s.border_1().border_color(theme::FOCUS))
            })
            .child(grid_cells(
                b,
                l,
                Some(self.cell_editor.clone()),
                Some(&mut *cx),
            ))
            .children(chart_el)
            .children(chart_outline(b, l))
            .children(popup_el)
            .children(list_el)
            .child({
                // 打った文字と IME をこのビューへ回す（表に焦点があるときだけ）。
                let (entity, focus) = (cx.entity(), self.focus.clone());
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                    },
                )
                .absolute()
                .size_full()
            });
        if blank {
            grid = grid.child(
                div()
                    .absolute()
                    .top(px(sheet_view::BLANK_NOTE_TOP * l.zoom))
                    .left(px(HDR_W * l.zoom))
                    .right_0()
                    .flex()
                    .justify_center()
                    .text_color(theme::CELL_NOTE)
                    .child("このシートは空です"),
            );
        }
        // 外での変更（選ぶまで自動保存しない）・入力規則（注意）の問い・通知は、表の下の端に重ねて積む
        // （表の位置は動かさない。上の端は列の見出しと1行目を押せなくするので置かない）。
        let external = self
            .external_bar(cx)
            .map(|bar| bar.track_focus(&self.external_focus));
        let unsaved = self.unsaved_bar(cx);
        let ask = b.ask.as_ref().map(|a| {
            let answer = |yes: bool| {
                cx.listener(move |v: &mut Self, _: &gpui::ClickEvent, _, cx| {
                    if let Phase::Ready(b) = &mut v.phase {
                        b.answer_ask(yes);
                    }
                    cx.notify();
                })
            };
            notice::message(notice::Kind::Warn, a.message.clone())
                // キーボードは Y・Enter・N・Esc で答える（Tab で止めると Enter の意味が食い違う）。
                .child(
                    notice::action("ask-yes", "はい", APP)
                        .tab_stop(false)
                        .on_click(answer(true)),
                )
                .child(
                    notice::action("ask-no", "いいえ", APP)
                        .tab_stop(false)
                        .on_click(answer(false)),
                )
        });
        let note = b.notice.clone().map(|n| {
            // 使い方の案内は赤くしない（赤は「エラー: 」で入れた失敗だけ）。
            let kind = if ui_layout::notice_is_error(&n) {
                notice::Kind::Error
            } else {
                notice::Kind::Info
            };
            notice::message(kind, n)
                .track_focus(&self.notice_focus)
                .child(notice::close_button("notice-close", "閉じる").on_click(
                    // 帯ごとボタンが消えるので、焦点は表へ戻す。
                    cx.listener(|v, _, window, cx| {
                        if let Phase::Ready(b) = &mut v.phase {
                            b.notice = None;
                        }
                        window.focus(&v.focus, cx);
                        cx.notify();
                    }),
                ))
        });
        if unsaved.is_none() && external.is_none() && ask.is_none() && note.is_none() {
            // 表の大きさはこの描画の前に決まっているので、帯の高さが変わったらもう一度描く。
            if self.covered.replace(0.0) != 0.0 {
                cx.defer(|cx| cx.refresh_windows());
            }
        } else {
            let covered = self.covered.clone();
            grid = grid.child(
                menu_bar(div())
                    .debug_selector(|| "notices".into())
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .flex_col()
                    .occlude()
                    .children(unsaved)
                    .children(external)
                    .children(ask)
                    .children(note)
                    .child(
                        canvas(
                            move |bounds, _, cx| {
                                let h = f32::from(bounds.size.height);
                                if covered.replace(h) != h {
                                    cx.defer(|cx| cx.refresh_windows());
                                }
                            },
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    ),
            );
        }
        grid = grid.children(self.context_menu(b, cx));
        let mut middle = div().flex().flex_none().h(px(l.grid_size.1)).child(grid);
        if panel_open {
            // メニューを開いたまま右の欄を押しても1回で効くように包む。
            middle = middle.child(menu_bar(div().flex().h_full().child(self.format_panel(
                b,
                ins.as_ref(),
                pane == Pane::Panel,
                cx,
            ))));
        }

        // シートタブ（名前の変更・ドラッグで並べ替え）・シートの追加と削除・合計。
        let mut tabs = div()
            .id("sheet-tabs")
            .flex()
            .items_center()
            .gap_1()
            .px_1()
            .min_w_0()
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll);
        // 表示中のシートが変わったら、そのタブが見えるまで送る
        if self.tab_shown.replace(b.active) != b.active
            && let Some(at) = b.tabs().position(|t| t.2)
        {
            self.tab_scroll.scroll_to_item(at);
        }
        let renaming = b.renaming_tab();
        let editable = b.can_edit_sheets();
        for (i, name, active, color) in b.tabs() {
            let tab = ppew_ui::button::button_as(("sheet", i), gpui::Role::Tab, name.to_string())
                .aria_selected(active)
                .px_3()
                .py_0p5()
                .rounded_md()
                .text_sm();
            // 長い名前（ファイルからは 255 バイトまで）は幅で切って「…」。全文は名前の欄に出す。
            let label = sheet_tabs::tab_label(name, sheet_tabs::TAB_NAME_MAX_W).into_owned();
            if let (Some(_), Some(open)) = (renaming.filter(|&r| r == i), b.field.as_ref()) {
                tabs = tabs.child(input_children(
                    tab.flex()
                        .items_center()
                        .whitespace_nowrap()
                        .bg(theme::BACKGROUND)
                        .border_color(theme::SELECT_BORDER)
                        .cursor_text(),
                    &open.input,
                    self.field_bounds.clone(),
                ));
                continue;
            }
            // タブの色: 表示中は選択の地に色の枠、他は色の地に読める文字色（sheet_tabs::tab_text_on）。
            let tab = match (active, color) {
                (true, c) => tab
                    .bg(theme::SELECT_FILL)
                    .text_color(theme::TEXT)
                    .when_some(c, |s, c| s.border_color(theme::rgb(c))),
                (false, Some(c)) => tab
                    .bg(theme::rgb(c))
                    .text_color(theme::rgb(sheet_tabs::tab_text_on(c))),
                (false, None) => tab
                    .text_color(theme::TEXT_MUTED)
                    .hover(|s| s.bg(theme::HOVER)),
            };
            let tab = tab
                .on_click(cx.listener(move |v, e: &gpui::ClickEvent, window, cx| {
                    v.click_tab(i, e.click_count(), window, cx)
                }))
                .whitespace_nowrap()
                .child(label.clone());
            let tab = tab.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |v, e: &MouseDownEvent, w, cx| v.right_tab(i, e.position, w, cx)),
            );
            let tab = if editable && renaming.is_none() {
                let dragged = DraggedTab(i, label);
                tab.on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                    .drag_over::<DraggedTab>(|s, _, _, _| s.bg(theme::HOVER))
                    .on_drop(cx.listener(move |v, d: &DraggedTab, _, cx| v.drop_tab(d.0, i, cx)))
            } else {
                tab
            };
            tabs = tabs.child(tab);
        }
        let sheet_button =
            |id: &'static str, label: &'static str, enabled: bool, op: fn(&mut Book) -> bool| {
                let name = if label == "＋" {
                    "シートを追加"
                } else {
                    label
                };
                let el = panel::named_button(id, name, label);
                if enabled {
                    el.on_click(cx.listener(move |v, _, _, cx| v.sheet_op(op, cx)))
                } else {
                    disabled(el)
                }
            };
        // 追加・削除はタブが多くて隠れても押せるよう、タブの外に置く（閲覧モードは出さない）。
        // タブが多いと隠れるので、前後のシートへ送るボタンを手前に置く
        let step = |id: &'static str, name: &'static str, label: &'static str, back: bool| {
            let el = panel::named_button(id, name, label).flex_none();
            if b.next_sheet(back).is_some() {
                el.on_click(cx.listener(move |v, _, _, cx| {
                    v.book_op(
                        |b| {
                            b.step_sheet(back);
                        },
                        cx,
                    )
                }))
            } else {
                disabled(el)
            }
        };
        let steps = (b.tabs().count() > 1).then(|| {
            [
                step("sheet-prev", "前のシート", "‹", true),
                step("sheet-next", "次のシート", "›", false),
            ]
        });
        let tabs = div()
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .children(steps.into_iter().flatten())
            .child(tabs)
            .when(!reader, |d| {
                d.child(sheet_button("sheet-add", "＋", editable, Book::add_sheet).flex_none())
                    .child({
                        let el = panel::button("sheet-delete", "シートを削除").flex_none();
                        if b.can_delete_sheet() {
                            el.on_click(cx.listener(|v, _, w, cx| v.delete_sheet(w, cx)))
                        } else {
                            disabled(el)
                        }
                    })
            });
        let bottom = menu_bar(shell::status_bar())
            .pl(px(4.))
            .justify_between()
            .track_focus(&self.tabs_focus)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when(pane == Pane::Tabs, |d| {
                d.border_1().border_color(theme::FOCUS)
            })
            .child(tabs)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(summary)
                    .child(self.zoom_controls(cx)),
            );

        shell::root()
            .on_key_down(cx.listener(Self::pane_key))
            .child(
                // 題名の帯と道具バーは、キーボードでは1つの枠（F6・Tab）。
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .track_focus(&self.toolbar_focus)
                    // 地を押しても表から焦点を奪わない（文字の入力は表の焦点で受ける）。
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .child(self.title_bar(cx))
                    .when(!reader, |d| {
                        d.child(
                            self.tool_bar(b, width, panel_open, cx)
                                .when(pane == Pane::Toolbar, |d| {
                                    d.border_1().border_color(theme::FOCUS)
                                }),
                        )
                    }),
            )
            .when(reader, |d| d.child(self.reader_bar(cx)))
            .child(formula_bar)
            .child(middle)
            .child(bottom)
    }
}
