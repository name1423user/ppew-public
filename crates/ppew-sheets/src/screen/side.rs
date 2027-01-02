//! 右の欄の中身（選んだ物の設定だけ）。道具バーにある操作はここに置かない。
// mutants: untested — GPUI の要素の組み立て（各欄の決まりはそれぞれのモジュールでテスト済み）

use gpui::{Context, ListSizingBehavior, MouseButton, div, prelude::*, px, uniform_list};

use crate::*;

impl SheetsApp {
    /// 数式バーの左の番地。押すと打てる欄になる。
    // mutants: untested — GPUI の要素の組み立て（移動は Book::address_key でテスト済み）
    pub(crate) fn name_box(
        &self,
        b: &Book,
        rect: &crate::ui_layout::Rect,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let shown = match &b.field {
            Some(f) if f.field == format_panel::Field::Address => f.input.text().to_string(),
            _ => crate::ui_layout::name_box(rect),
        };
        let el = ppew_ui::button::button_as("name-box", gpui::Role::TextInput, "名前ボックス")
            .aria_value(shown)
            .flex()
            .items_center()
            .size_full()
            .px_2()
            .overflow_hidden()
            .whitespace_nowrap();
        match b
            .field
            .as_ref()
            .filter(|f| f.field == format_panel::Field::Address)
        {
            Some(open) => input_children(
                el.border_color(theme::SELECT_BORDER),
                &open.input,
                self.field_bounds.clone(),
            ),
            None => el.child(crate::ui_layout::name_box(rect)).on_click(
                cx.listener(|v, _, w, cx| v.open_field(format_panel::Field::Address, w, cx)),
            ),
        }
    }

    /// 右パネルの入力欄（押すと開く。開いていれば打っている文字とカーソル）。
    // mutants: untested — GPUI の要素とクリックの配線（出す値・混在は Inspect::field_text、開き方は Book::open_field でテスト済み）
    pub(crate) fn field_box(
        &self,
        f: format_panel::Field,
        b: &Book,
        ins: Option<&Inspect>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let name = match f {
            format_panel::Field::Rule(_) => "field-rule",
            format_panel::Field::Chart(_) => "field-chart",
            format_panel::Field::NumFmt => "field-numfmt",
            format_panel::Field::FontName => "field-font",
            format_panel::Field::FontSize => "field-size",
            format_panel::Field::BarSize => "tb-size",
            format_panel::Field::Address => "name-box",
            format_panel::Field::ColWidth => "field-col-width",
            format_panel::Field::RowHeight => "field-row-height",
            format_panel::Field::SheetName => "field-sheet-name",
            format_panel::Field::FilterNum1 => "field-filter-num1",
            format_panel::Field::FilterNum2 => "field-filter-num2",
            format_panel::Field::FilterText => "field-filter-text",
            format_panel::Field::FindText => "field-find-text",
            format_panel::Field::FindWith => "field-find-with",
            format_panel::Field::WhatIf(_) => "field-whatif",
        };
        let id: gpui::ElementId = match f {
            format_panel::Field::Rule(r) => (name, r as usize).into(),
            format_panel::Field::Chart(c) => (name, c as usize).into(),
            format_panel::Field::WhatIf(i) => (name, i as usize).into(),
            _ => name.into(),
        };
        let value = match &b.field {
            Some(o) if o.field == f => o.input.text().to_string(),
            _ => ins.and_then(|i| b.field_text(f, i)).unwrap_or_default(),
        };
        let el = ppew_ui::button::button_as(id, gpui::Role::TextInput, field_name(f))
            .aria_value(value)
            .flex()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .h(px(24.))
            .px_1()
            .rounded_sm()
            .bg(theme::BACKGROUND)
            .border_color(theme::BORDER)
            .text_xs();
        let Some(ins) = ins.filter(|_| b.field_enabled(f)) else {
            return disabled(el);
        };
        if let Some(open) = b.field.as_ref().filter(|o| o.field == f) {
            return input_children(
                el.border_color(theme::SELECT_BORDER),
                &open.input,
                self.field_bounds.clone(),
            );
        }
        let el = el.on_click(cx.listener(move |v, _, window, cx| v.open_field(f, window, cx)));
        match b.field_text(f, ins) {
            Some(t) if !t.is_empty() => el.child(t),
            Some(_) => el.text_color(theme::TEXT_MUTED).child(match f {
                // 検索と置換の空欄に「既定の値」は無い（置換後が空なら消す置換になる）。
                format_panel::Field::FindText | format_panel::Field::FindWith => "（空欄）",
                _ => "既定",
            }),
            None => el.text_color(theme::TEXT_MUTED).child("混在"),
        }
    }

    /// 右パネルの「グラフ」の欄（グラフを選んでいる間だけ）。種類・タイトル・凡例・軸のタイトル・データ範囲・
    /// 系列の色・削除。未対応の種類は変更を断る文言と削除だけ。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（出す値・使えるか・当て方は chart_edit の chart_edit_* でテスト済み）
    fn chart_section(
        &self,
        b: &Book,
        ins: Option<&Inspect>,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        use chart_edit::ChartField;
        use format_panel::Field;
        b.chart_index()?;
        // 写真には設定する物が無い。
        if b.picture_selected() {
            return None;
        }
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .pb_2()
            .child(panel::heading("グラフ"));
        let Some(spec) = b.selected_spec() else {
            return Some(sec.child(panel::hint(chart_edit::UNSUPPORTED)));
        };
        sec = sec
            .child(panel::hint("タイトル"))
            .child(self.field_box(Field::Chart(ChartField::Title), b, ins, cx))
            .child(check_button(
                "chart-legend",
                "凡例を出す".into(),
                spec.legend,
                |b| {
                    b.toggle_chart_legend();
                },
                cx,
            ))
            .when(spec.kind != ppew_core::model::ChartKind::Pie, |d| {
                d.child(check_button(
                    "chart-gridlines",
                    "目盛り線を出す".into(),
                    spec.gridlines,
                    |b| {
                        b.toggle_chart_gridlines();
                    },
                    cx,
                ))
            })
            .child(panel::hint("横軸のタイトル"))
            .child(self.field_box(Field::Chart(ChartField::XTitle), b, ins, cx))
            .child(panel::hint("縦軸のタイトル"))
            .child(self.field_box(Field::Chart(ChartField::YTitle), b, ins, cx))
            .child(panel::hint("データ範囲（1行目が系列名、1列目が分類）"))
            .child(self.field_box(Field::Chart(ChartField::Data), b, ins, cx));
        for (i, c) in spec.colors.iter().enumerate() {
            sec = sec
                .child(panel::hint(format!("系列 {} の色", i + 1)))
                .child(swatch_row(
                    ("chart-color", i),
                    c.map(chart_edit::from_color),
                    true,
                    cx,
                    move |b, c| {
                        b.set_series_color(i, c);
                    },
                ));
        }
        Some(sec)
    }

    /// 右パネル（選んだ物の設定だけ。グラフ・ピボット・セル）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（出す欄は Book::panel_plan、押された状態・混在・操作は format_panel でテスト済み）
    pub(crate) fn format_panel(
        &self,
        b: &Book,
        ins: Option<&Inspect>,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        use format_panel::Field;
        let rect = b.sel.rect(b.state.sel);
        let mut col = div()
            .id("format-panel")
            .w(px(RIGHT_W))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .overflow_y_scroll()
            .track_scroll(&self.panel_scroll)
            .bg(theme::PANEL)
            .border_l_1()
            .border_color(theme::BORDER)
            .track_focus(&self.panel_focus)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when(focused, |d| d.border_1().border_color(theme::FOCUS))
            .text_sm()
            .text_color(theme::TEXT);
        // 選んだ物の欄だけを出す（AC-027。決まりは Book::panel_plan）。閲覧モードは検索とピボット（見るだけ）。
        let plan = b.panel_plan();
        if plan.find {
            col = col.child(self.find_section(b, ins, cx));
        }
        if let (true, Some(p)) = (plan.filter, &b.filter) {
            col = col.child(self.filter_section(b, p, ins, cx));
        }
        if plan.cond {
            col = col.child(self.cond_section(b, ins, cx));
        }
        if plan.valid {
            col = col.child(self.valid_section(b, ins, cx));
        }
        if let Some(i) = b.exact_info().filter(|_| b.exact_open) {
            return col.child(self.exact_section(&i, b.reader, cx));
        }
        if self.print_open && b.print_panel_free() {
            return col.child(self.print_section(b, cx));
        }
        if let Some(p) = b.whatif.as_ref().filter(|_| b.whatif_visible()) {
            return col.child(self.whatif_section(b, p, ins, cx));
        }
        if let (false, Some(p)) = (b.reader, &b.clean) {
            return col.child(self.clean_section(b, p, cx));
        }
        if let (false, Some(p)) = (b.reader, &b.preflight) {
            return col.child(self.preflight_section(p, cx));
        }
        if let Some(p) = b.explain.as_ref().filter(|_| b.explain_visible()) {
            return col.child(self.explain_section(b, p, cx));
        }
        match plan.kind {
            None => return col,
            Some(format_panel::PanelKind::Chart) => {
                return col.children(self.chart_section(b, ins, cx));
            }
            Some(format_panel::PanelKind::Pivot) => {
                return col.children(Self::pivot_section(b, cx));
            }
            Some(format_panel::PanelKind::Cell) => {}
        }
        col = col
            .child(panel::heading("セルの書式"))
            .child(panel::hint(ui_layout::name_box(&rect)));
        if ins.is_none() {
            col = col.child(panel::hint("この表は書式を変えられません"));
        }

        col = col
            .child(panel::heading("ユーザー定義の書式コード"))
            .child(self.field_box(Field::NumFmt, b, ins, cx))
            .child(panel::heading("書体と大きさを入力"))
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(self.field_box(
                        Field::FontName,
                        b,
                        ins,
                        cx,
                    )))
                    .child(
                        div()
                            .w(px(56.))
                            .child(self.field_box(Field::FontSize, b, ins, cx)),
                    ),
            );

        // 行と列（列全体・行全体を見出しで選んで使う）。
        let whole = b.sel.whole;
        let editable = ins.is_some();
        let [_, dc, hc, uc, _, dr, hr, ur] = structure::StructCmd::BUTTONS;
        let mut row = |id, cmds: [structure::StructCmd; 3]| {
            panel::row().flex_wrap().children(
                cmds.into_iter()
                    .enumerate()
                    .map(|(i, c)| struct_button((id, i), c, whole, editable, cx)),
            )
        };
        let cols_row = row("p-col", [dc, hc, uc]);
        let rows_row = row("p-row", [dr, hr, ur]);
        col.child(panel::heading("行と列"))
            .child(panel::hint(
                "非表示と再表示は、列・行の見出しを押して選ぶと使えます",
            ))
            .child(cols_row)
            .child(
                panel::row()
                    .child(div().child("列の幅"))
                    .child(self.field_box(Field::ColWidth, b, ins, cx)),
            )
            .child(rows_row)
            .child(
                panel::row()
                    .child(div().child("行の高さ"))
                    .child(self.field_box(Field::RowHeight, b, ins, cx)),
            )
            .child(Self::sort_section(b, editable, cx))
    }

    /// 右パネルのピボットの欄（選んだセルがピボットの中のとき）: 更新・フィールドの一覧・4つの箱。
    /// フィールドは箱へドラッグするか一覧のボタンで置く。箱の札は ↑↓ で並べ替え・× で外す（一覧へ
    /// ドラッグしても外れる）。閲覧モードは見るだけ。
    // mutants: untested — GPUI の要素の組み立てとドラッグ・クリックの配線（当たり・箱の中身・落とし先・操作は pivot_ui でテスト済み）
    fn pivot_section(b: &Book, cx: &mut Context<Self>) -> Option<gpui::Div> {
        use pivot_ui::{Area, Boxes, DraggedField, DropAt, PAGE_ITEMS_SHOWN};
        let t = b.current_pivot()?;
        let on = b.can_edit_pivot();
        let x = Boxes::of(t);
        let name = |f: u32| pivot_ui::field_name(t, f);
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading("ピボット"))
            .child(panel::hint(t.name.clone()));
        if b.reader {
            sec = sec.child(panel::hint("閲覧モードでは変更・更新できません"));
        }
        if on {
            sec = sec.child(check_button(
                "pv-grand",
                "合計の行と列を出す".into(),
                Book::pivot_grand_totals(t),
                |b| {
                    b.toggle_pivot_grand_totals();
                },
                cx,
            ));
        }
        // フィールドの一覧（箱からここへ落とすと外す）
        sec = sec.child(panel::hint(
            "フィールド（箱へドラッグするか、ボタンで置く）",
        ));
        let mut list = div()
            .id("pv-fields")
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .border_1()
            .border_color(theme::BORDER)
            .rounded_sm();
        if on {
            list = list
                .drag_over::<DraggedField>(|s, _, _, _| s.bg(theme::HOVER))
                .on_drop(cx.listener(|v, d: &DraggedField, _, cx| {
                    let d = d.clone();
                    v.book_op(
                        move |b| {
                            b.pivot_change(|x, t| x.drop_field(t, &d, DropAt::List));
                        },
                        cx,
                    )
                }));
        }
        let n = t.cache.fields.len();
        for f in (0..n).take(PAGE_ITEMS_SHOWN) {
            let f = f as u32;
            let drag = on.then(|| DraggedField {
                field: f,
                from: None,
                name: name(f),
            });
            let mut r =
                panel::row().child(pivot_chip(("pv-f", f as usize), name(f), drag, None, cx));
            for a in [Area::Rows, Area::Cols, Area::Values, Area::Filters] {
                let pressed = match a {
                    Area::Values => x.data.iter().any(|d| d.field == f),
                    _ => x.on_axis(f) == Some(a),
                };
                r = r.child(op_button(
                    (a.label(), f as usize),
                    a.label(),
                    on,
                    pressed,
                    move |b| {
                        b.pivot_change(|x, t| x.place(t, f, None, a, None));
                    },
                    cx,
                ));
            }
            list = list.child(r);
        }
        if n > PAGE_ITEMS_SHOWN {
            list = list.child(panel::hint(format!("ほか {} 件", n - PAGE_ITEMS_SHOWN)));
        }
        sec = sec.child(list);
        // 4つの箱
        for a in Area::ALL {
            let mut bx = div()
                .id(("pv-box", a as usize))
                .flex()
                .flex_col()
                .gap_1()
                .p_1()
                .min_h(px(28.))
                .border_1()
                .border_color(theme::BORDER)
                .rounded_sm();
            if on {
                bx = bx
                    .drag_over::<DraggedField>(|s, _, _, _| s.bg(theme::HOVER))
                    .on_drop(cx.listener(move |v, d: &DraggedField, _, cx| {
                        let d = d.clone();
                        v.book_op(
                            move |b| {
                                b.pivot_change(|x, t| x.drop_field(t, &d, DropAt::Box(a)));
                            },
                            cx,
                        )
                    }));
            }
            if x.len(a) == 0 {
                bx = bx.child(panel::hint("（ここへドラッグ）"));
            }
            for i in 0..x.len(a) {
                let Some(f) = x.field_at(a, i) else {
                    continue;
                };
                let label = match a {
                    Area::Values => x.data.get(i).map_or_else(String::new, |d| d.name.clone()),
                    _ => name(f),
                };
                let drag = on.then(|| DraggedField {
                    field: f,
                    from: Some((a, i)),
                    name: label.clone(),
                });
                let id = (a as usize) * 100_000 + i;
                let r = panel::row()
                    .child(pivot_chip(
                        ("pv-chip", id),
                        label,
                        drag,
                        on.then_some(DropAt::Chip(a, i)),
                        cx,
                    ))
                    .child(op_button(
                        ("pv-up", id),
                        "↑",
                        on && i > 0,
                        false,
                        move |b| {
                            b.pivot_change(|x, _| x.shift(a, i, true));
                        },
                        cx,
                    ))
                    .child(op_button(
                        ("pv-down", id),
                        "↓",
                        on && i + 1 < x.len(a),
                        false,
                        move |b| {
                            b.pivot_change(|x, _| x.shift(a, i, false));
                        },
                        cx,
                    ))
                    .child(op_button(
                        ("pv-remove", id),
                        "×",
                        on,
                        false,
                        move |b| {
                            b.pivot_change(|x, _| x.remove(a, i));
                        },
                        cx,
                    ));
                // 値は集計の種類、フィルターは選ぶ項目
                let sub = match a {
                    Area::Values => {
                        let now = x.data.get(i).map(|d| d.subtotal.clone());
                        let mut row = panel::row();
                        for (k, (s, label)) in pivot_ui::subtotals().into_iter().enumerate() {
                            let pressed = now.as_ref() == Some(&s);
                            row = row.child(op_button(
                                ("pv-sub", id * 8 + k),
                                label,
                                on,
                                pressed,
                                move |b| {
                                    let s = s.clone();
                                    b.pivot_change(move |x, t| x.set_subtotal(t, i, s));
                                },
                                cx,
                            ));
                        }
                        Some(row)
                    }
                    Area::Filters => {
                        let now = x.pages.get(i).and_then(|p| p.item);
                        Some(match pivot_ui::page_items(t, f) {
                            Err(why) => panel::hint(why),
                            Ok(items) => {
                                let more = items.len().saturating_sub(PAGE_ITEMS_SHOWN);
                                let mut l = div()
                                    .id(("pv-items", id))
                                    .flex()
                                    .flex_col()
                                    .max_h(px(160.))
                                    .overflow_y_scroll()
                                    .child(pivot_pick(
                                        ("pv-all", id),
                                        "(すべて)".into(),
                                        now.is_none(),
                                        on,
                                        move |b| {
                                            b.pivot_change(|x, _| x.set_page_item(i, None));
                                        },
                                        cx,
                                    ));
                                for (k, label) in items.into_iter().take(PAGE_ITEMS_SHOWN) {
                                    l = l.child(pivot_pick(
                                        ("pv-item", id * PAGE_ITEMS_SHOWN + k as usize),
                                        label,
                                        now == Some(k),
                                        on,
                                        move |b| {
                                            b.pivot_change(|x, _| x.set_page_item(i, Some(k)));
                                        },
                                        cx,
                                    ));
                                }
                                if more > 0 {
                                    l = l.child(panel::hint(format!("ほか {more} 件")));
                                }
                                div().child(l)
                            }
                        })
                    }
                    _ => None,
                };
                bx = bx.child(r).children(sub);
            }
            sec = sec.child(panel::hint(a.label())).child(bx);
        }
        Some(sec)
    }

    /// 右パネルの条件付き書式の欄（優先順位の順の一覧・追加・変更・削除・上へ/下へ）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（規則の作り方・押せるか・当て方は conditional_format でテスト済み）
    fn cond_section(&self, b: &Book, ins: Option<&Inspect>, cx: &mut Context<Self>) -> gpui::Div {
        use conditional_format::{can_move, rule_colors, rule_label};
        let editable = ins.is_some();
        let rules = b.cond_rules();
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading("条件付き書式"))
            .child(panel::hint("表示中のシートの規則（上ほど先に当たる）"));
        if rules.is_empty() {
            sec = sec.child(panel::hint("このシートに条件付き書式はありません"));
        }
        let len = rules.len();
        for (pos, info) in rules.iter().enumerate() {
            let i = info.index;
            let swatches = rule_colors(info).into_iter().map(|(fill, text)| {
                div()
                    .px_1()
                    .border_1()
                    .border_color(theme::BORDER)
                    .when_some(fill, |d, c| d.bg(theme::rgb(c)))
                    .text_color(text.map_or(theme::TEXT, theme::rgb))
                    // 塗りだけの見本は空白（字の色があるときだけ字を出す）。
                    .child(if text.is_some() { "字" } else { "　" })
            });
            sec = sec.child(div().text_xs().child(rule_label(info)));
            sec = sec
                .child(div().flex().gap_1().text_xs().children(swatches))
                .child(
                    panel::row()
                        .child(op_button(
                            ("cf-edit", pos),
                            "変更",
                            editable && info.rule.is_some(),
                            false,
                            move |b| b.cf_edit(i),
                            cx,
                        ))
                        .child(op_button(
                            ("cf-up", pos),
                            "上へ",
                            editable && can_move(len, pos, true),
                            false,
                            move |b| {
                                b.cf_move(i, true);
                            },
                            cx,
                        ))
                        .child(op_button(
                            ("cf-down", pos),
                            "下へ",
                            editable && can_move(len, pos, false),
                            false,
                            move |b| {
                                b.cf_move(i, false);
                            },
                            cx,
                        ))
                        .child(op_button(
                            ("cf-del", pos),
                            "削除",
                            editable,
                            false,
                            move |b| {
                                b.cf_delete(i);
                            },
                            cx,
                        )),
                );
        }
        if rules.iter().any(|r| r.rule.is_none()) {
            sec = sec.child(panel::hint(
                "変更できない種類は、削除と順番の入れ替えだけできます",
            ));
        }
        sec = sec.child(
            panel::row()
                .child(op_button(
                    "cf-add",
                    "選択範囲に追加",
                    editable,
                    false,
                    Book::cf_new,
                    cx,
                ))
                .child(op_button(
                    "cf-close",
                    "閉じる",
                    true,
                    false,
                    Book::close_cond,
                    cx,
                )),
        );
        match &b.cond.form {
            Some(f) => sec.child(self.cf_form(b, f, ins, cx)),
            None => sec,
        }
    }

    /// 条件付き書式の規則を足す・変える欄（種類・条件・書式）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（欄の状態から規則を作る計算は CfForm でテスト済み）
    fn cf_form(
        &self,
        b: &Book,
        f: &conditional_format::CfForm,
        ins: Option<&Inspect>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        use conditional_format::{CF_OPS, CfFlag, CfKind, ranges_text, rank_max, two_values};
        use format_panel::{Field, RuleField};
        use ppew_sml::CfRuleSpec;
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .border_1()
            .border_color(theme::BORDER)
            .rounded_sm()
            .child(panel::hint(format!(
                "{}: {}",
                if f.index.is_some() {
                    "規則を変える"
                } else {
                    "規則を追加"
                },
                ranges_text(&f.ranges)
            )))
            .child(
                panel::row().children(CfKind::ALL.into_iter().enumerate().map(|(i, k)| {
                    op_button(
                        ("cf-kind", i),
                        k.label(),
                        true,
                        f.kind() == k,
                        move |b| b.with_cf(|f| f.set_kind(k)),
                        cx,
                    )
                })),
            );
        match &f.spec {
            CfRuleSpec::CellValue { op, .. } => {
                let now = *op;
                sec = sec
                    .child(panel::row().children(CF_OPS.into_iter().enumerate().map(
                        |(i, (o, label))| {
                            op_button(
                                ("cf-op", i),
                                label,
                                true,
                                now == o,
                                move |b| b.with_cf(|f| f.set_op(o)),
                                cx,
                            )
                        },
                    )))
                    .child(self.field_box(Field::Rule(RuleField::CfValue1), b, ins, cx));
                if two_values(now) {
                    sec = sec.child(panel::hint("から")).child(self.field_box(
                        Field::Rule(RuleField::CfValue2),
                        b,
                        ins,
                        cx,
                    ));
                }
                sec = sec.child(panel::hint("数値・文字・= で始まる数式"));
            }
            CfRuleSpec::TopBottom {
                bottom, percent, ..
            } => {
                let (bottom, percent) = (*bottom, *percent);
                sec = sec
                    .child(
                        panel::row()
                            .child(op_button(
                                "cf-top",
                                "上位",
                                true,
                                !bottom,
                                |b| b.with_cf(|f| f.set_top(Some(false), None)),
                                cx,
                            ))
                            .child(op_button(
                                "cf-bottom",
                                "下位",
                                true,
                                bottom,
                                |b| b.with_cf(|f| f.set_top(Some(true), None)),
                                cx,
                            ))
                            .child(op_button(
                                "cf-count",
                                "件",
                                true,
                                !percent,
                                |b| b.with_cf(|f| f.set_top(None, Some(false))),
                                cx,
                            ))
                            .child(op_button(
                                "cf-percent",
                                "%",
                                true,
                                percent,
                                |b| b.with_cf(|f| f.set_top(None, Some(true))),
                                cx,
                            )),
                    )
                    .child(self.field_box(Field::Rule(RuleField::CfRank), b, ins, cx))
                    .child(panel::hint(format!("1〜{}", rank_max(percent))));
            }
            CfRuleSpec::DataBar { color, show_value } => {
                sec = sec
                    .child(panel::hint("バーの色"))
                    .child(swatch_row("cf-bar", Some(*color), false, cx, |b, c| {
                        b.with_cf(|f| f.set_color(0, c.unwrap_or(0)))
                    }))
                    .child(panel::row().child(op_button(
                        "cf-bar-value",
                        "値も出す",
                        true,
                        *show_value,
                        |b| b.with_cf(|f| f.toggle_show_value()),
                        cx,
                    )));
            }
            CfRuleSpec::ColorScale { colors } => {
                let three = colors.len() == 3;
                sec = sec.child(
                    panel::row()
                        .child(op_button(
                            "cf-2",
                            "2色",
                            true,
                            !three,
                            |b| b.with_cf(|f| f.set_scale(false)),
                            cx,
                        ))
                        .child(op_button(
                            "cf-3",
                            "3色",
                            true,
                            three,
                            |b| b.with_cf(|f| f.set_scale(true)),
                            cx,
                        )),
                );
                let names: &[&'static str] = if three {
                    &["最小", "中間", "最大"]
                } else {
                    &["最小", "最大"]
                };
                for (i, (name, c)) in names.iter().zip(colors).enumerate() {
                    sec = sec.child(panel::hint(*name)).child(swatch_row(
                        ("cf-scale", i),
                        Some(*c),
                        false,
                        cx,
                        move |b, c| b.with_cf(|f| f.set_color(i, c.unwrap_or(0))),
                    ));
                }
            }
            CfRuleSpec::Formula { .. } => {
                sec = sec
                    .child(self.field_box(Field::Rule(RuleField::CfFormula), b, ins, cx))
                    .child(panel::hint(
                        "真になるセルに書式を付けます（参照は範囲の左上のセルから見た位置）",
                    ));
            }
        }
        if let Some(st) = f.style() {
            sec = sec
                .child(panel::hint("塗り"))
                .child(swatch_row("cf-fill", st.fill, true, cx, |b, c| {
                    b.with_cf(|f| f.set_fill(c))
                }))
                .child(panel::hint("文字色（黒は付けられません）"))
                .child(swatch_row("cf-color", st.text_color, true, cx, |b, c| {
                    b.with_cf(|f| f.set_text_color(c))
                }))
                .child(
                    panel::row().children(
                        [
                            (CfFlag::Bold, "太字"),
                            (CfFlag::Italic, "斜体"),
                            (CfFlag::Underline, "下線"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, (fl, label))| {
                            op_button(
                                ("cf-flag", i),
                                label,
                                true,
                                f.flag(fl),
                                move |b| b.with_cf(|f| f.toggle_flag(fl)),
                                cx,
                            )
                        }),
                    ),
                );
        }
        sec.child(
            panel::row()
                .child(op_button(
                    "cf-save",
                    if f.index.is_some() {
                        "変更"
                    } else {
                        "追加"
                    },
                    ins.is_some(),
                    false,
                    |b| {
                        b.cf_save();
                    },
                    cx,
                ))
                .child(op_button(
                    "cf-cancel",
                    "やめる",
                    true,
                    false,
                    |b| b.cond.form = None,
                    cx,
                )),
        )
    }

    /// 右パネルの入力規則の欄（選んだセルの規則の表示・作る・変更・削除）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（欄の状態・重なりの誘導・当て方は validation でテスト済み）
    fn valid_section(&self, b: &Book, ins: Option<&Inspect>, cx: &mut Context<Self>) -> gpui::Div {
        use conditional_format::ranges_text;
        let editable = ins.is_some();
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading("入力規則"));
        match b.active_validation() {
            None => {
                sec = sec
                    .child(panel::hint("選んだセルに入力規則はありません"))
                    .child(panel::row().child(op_button(
                        "dv-new",
                        "選択範囲に作る",
                        editable,
                        false,
                        Book::dv_new,
                        cx,
                    )));
            }
            Some((_, v)) => {
                sec = sec
                    .child(panel::hint(format!("範囲: {}", ranges_text(&v.ranges))))
                    .child(div().text_xs().child(validation::summary(&v)));
                if v.show_input && !(v.prompt_title.is_empty() && v.prompt.is_empty()) {
                    sec = sec.child(panel::hint(format!("{} {}", v.prompt_title, v.prompt)));
                }
                sec = sec.child(
                    panel::row()
                        .child(op_button(
                            "dv-edit",
                            "変更",
                            editable,
                            false,
                            Book::dv_edit,
                            cx,
                        ))
                        .child(op_button(
                            "dv-del",
                            "削除",
                            editable,
                            false,
                            |b| {
                                b.dv_delete();
                            },
                            cx,
                        )),
                );
            }
        }
        sec = sec.child(panel::row().child(op_button(
            "dv-close",
            "閉じる",
            true,
            false,
            Book::close_valid,
            cx,
        )));
        match &b.valid.form {
            Some(f) => sec.child(self.dv_form(b, f, ins, cx)),
            None => sec,
        }
    }

    /// 入力規則を作る・変える欄（種類・比べ方・値・空白・プルダウン・メッセージ・エラー）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（欄の状態から規則を作る計算は DvForm でテスト済み）
    fn dv_form(
        &self,
        b: &Book,
        f: &validation::DvForm,
        ins: Option<&Inspect>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        use conditional_format::ranges_text;
        use format_panel::{Field, RuleField};
        use ppew_sml::ValidationKind;
        use validation::{KINDS, OPS, STYLES, two_values, uses_op, value1_label};
        let v = &f.rule;
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .border_1()
            .border_color(theme::BORDER)
            .rounded_sm()
            .child(panel::hint(format!(
                "{}: {}",
                if f.index.is_some() {
                    "規則を変える"
                } else {
                    "規則を作る"
                },
                ranges_text(&v.ranges)
            )))
            .child(
                panel::row().children(KINDS.into_iter().enumerate().map(|(i, (k, label))| {
                    op_button(
                        ("dv-kind", i),
                        label,
                        true,
                        v.kind == k,
                        move |b| b.with_dv(|f| f.set_kind(k)),
                        cx,
                    )
                })),
            );
        if uses_op(v.kind) {
            sec = sec.child(panel::row().children(OPS.into_iter().enumerate().map(
                |(i, (o, label))| {
                    op_button(
                        ("dv-op", i),
                        label,
                        true,
                        v.op == o,
                        move |b| b.with_dv(|f| f.rule.op = o),
                        cx,
                    )
                },
            )));
        }
        if v.kind != ValidationKind::Any {
            sec = sec
                .child(panel::hint(value1_label(v.kind, v.op)))
                .child(self.field_box(Field::Rule(RuleField::DvValue1), b, ins, cx));
            if v.kind == ValidationKind::List {
                sec = sec.child(panel::hint("a,b,c のように区切るか、=$A$1:$A$5"));
            }
        }
        if uses_op(v.kind) && two_values(v.op) {
            sec = sec.child(panel::hint("最大値")).child(self.field_box(
                Field::Rule(RuleField::DvValue2),
                b,
                ins,
                cx,
            ));
        }
        sec = sec.child(check_button(
            "dv-blank",
            "空白を無視する".into(),
            v.allow_blank,
            |b| b.with_dv(|f| f.rule.allow_blank = !f.rule.allow_blank),
            cx,
        ));
        if v.kind == ValidationKind::List {
            sec = sec.child(check_button(
                "dv-dropdown",
                "セルにプルダウンを出す".into(),
                v.in_cell_dropdown,
                |b| b.with_dv(|f| f.rule.in_cell_dropdown = !f.rule.in_cell_dropdown),
                cx,
            ));
        }
        sec.child(check_button(
            "dv-show-input",
            "入力時のメッセージを出す".into(),
            v.show_input,
            |b| b.with_dv(|f| f.rule.show_input = !f.rule.show_input),
            cx,
        ))
        .child(panel::hint("メッセージの題"))
        .child(self.field_box(Field::Rule(RuleField::DvPromptTitle), b, ins, cx))
        .child(panel::hint("メッセージ"))
        .child(self.field_box(Field::Rule(RuleField::DvPrompt), b, ins, cx))
        .child(check_button(
            "dv-show-error",
            "合わない入力にエラーを出す".into(),
            v.show_error,
            |b| b.with_dv(|f| f.rule.show_error = !f.rule.show_error),
            cx,
        ))
        .child(
            panel::row().children(STYLES.into_iter().enumerate().map(|(i, (s, label))| {
                op_button(
                    ("dv-style", i),
                    label,
                    true,
                    v.error_style == s,
                    move |b| b.with_dv(|f| f.rule.error_style = s),
                    cx,
                )
            })),
        )
        .child(panel::hint("エラーの題"))
        .child(self.field_box(Field::Rule(RuleField::DvErrorTitle), b, ins, cx))
        .child(panel::hint("エラーの文"))
        .child(self.field_box(Field::Rule(RuleField::DvError), b, ins, cx))
        .child(
            panel::row()
                .child(op_button(
                    "dv-save",
                    if f.index.is_some() {
                        "変更"
                    } else {
                        "作る"
                    },
                    ins.is_some(),
                    false,
                    |b| {
                        b.dv_save();
                    },
                    cx,
                ))
                .child(op_button(
                    "dv-cancel",
                    "やめる",
                    true,
                    false,
                    |b| b.valid.form = None,
                    cx,
                )),
        )
    }

    /// 右パネルの並べ替えの欄（キーを足す・消す・向き、見出し行、実行）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（キーの上限・見出し行・実行は sort_filter でテスト済み）
    fn sort_section(b: &Book, editable: bool, cx: &mut Context<Self>) -> gpui::Div {
        let keys = &b.sort.keys;
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading("並べ替え"))
            .child(panel::hint(
                "選んだ範囲（1つのセルなら周りの表）を、上のキーから順に並べ替えます",
            ));
        if keys.is_empty() {
            sec = sec.child(panel::hint("キーがありません"));
        }
        for (i, k) in keys.iter().enumerate() {
            sec = sec.child(
                panel::row()
                    .child(
                        div()
                            .w(px(56.))
                            .child(format!("{} 列", sort_filter::col_label(k.col))),
                    )
                    .child(op_button(
                        ("s-dir", i),
                        sort_filter::dir_label(k),
                        editable,
                        false,
                        move |b| b.sort.flip(i),
                        cx,
                    ))
                    .child(op_button(
                        ("s-del", i),
                        "消す",
                        editable,
                        false,
                        move |b| b.sort.remove(i),
                        cx,
                    )),
            );
        }
        sec.child(
            panel::row()
                .child(op_button(
                    "s-add",
                    "選択中の列を足す",
                    editable && b.sort.can_add(),
                    false,
                    Book::add_sort_key,
                    cx,
                ))
                .child(op_button(
                    "s-header",
                    b.sort.header_label(),
                    editable,
                    false,
                    |b| b.sort.cycle_header(),
                    cx,
                )),
        )
        .child(panel::row().child(op_button(
            "s-run",
            "並べ替え",
            editable && !keys.is_empty(),
            false,
            |b| {
                b.sort_from_panel();
            },
            cx,
        )))
    }

    /// 右パネルのフィルターの欄（▼で開いた列の条件）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（条件の作り方・開き方・当て方は sort_filter でテスト済み）
    /// 右パネルの検索と置換の欄（⌘F・⌘H で開く）。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（キー・欄の状態・次へ・置換・条件・押せるかは find_replace でテスト済み）
    fn find_section(&self, b: &Book, ins: Option<&Inspect>, cx: &mut Context<Self>) -> gpui::Div {
        use find_replace::FindOpt;
        use format_panel::Field;
        let f = &b.find;
        let has = b.find_has_query();
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading(if b.reader {
                "検索"
            } else {
                "検索と置換"
            }))
            .child(
                panel::row()
                    .child(div().w(px(56.)).child("検索"))
                    .child(self.field_box(Field::FindText, b, ins, cx).flex_1()),
            );
        if f.replace {
            sec = sec.child(
                panel::row()
                    .child(div().w(px(56.)).child("置換後"))
                    .child(self.field_box(Field::FindWith, b, ins, cx).flex_1()),
            );
        }
        sec = sec.child(
            panel::row()
                .child(grid_button(
                    "find-prev",
                    "前へ",
                    has,
                    |b, vp| {
                        b.find_step(false, vp);
                    },
                    cx,
                ))
                .child(grid_button(
                    "find-next",
                    "次へ",
                    has,
                    |b, vp| {
                        b.find_step(true, vp);
                    },
                    cx,
                )),
        );
        if f.replace {
            let can = has && f.can_replace();
            sec = sec.child(
                panel::row()
                    .child(grid_button(
                        "find-replace",
                        "置換",
                        can,
                        |b, vp| {
                            b.replace_one(vp);
                        },
                        cx,
                    ))
                    .child(grid_button(
                        "find-replace-all",
                        "すべて置換",
                        can,
                        |b, _| {
                            b.replace_all();
                        },
                        cx,
                    )),
            );
            if !f.can_replace() {
                sec = sec.child(panel::hint(
                    "置換は数式が対象です（値を対象を切ると使えます）",
                ));
            }
        }
        for (i, o) in FindOpt::ALL.into_iter().enumerate() {
            sec = sec.child(check_button(
                ("find-opt", i),
                o.label().to_string(),
                f.is_on(o),
                move |b| b.toggle_find_opt(o),
                cx,
            ));
        }
        let mut close = panel::row().child(op_button(
            "find-close",
            "閉じる",
            true,
            false,
            Book::close_find,
            cx,
        ));
        if !f.replace && !b.reader {
            close = close.child(op_button(
                "find-show-replace",
                "置換も出す",
                true,
                false,
                |b| b.find.replace = true,
                cx,
            ));
        }
        sec.child(close).child(panel::hint(
            "Enter で次へ・Shift+Enter で前へ・Esc で閉じる",
        ))
    }

    fn filter_section(
        &self,
        b: &Book,
        p: &sort_filter::FilterPanel,
        ins: Option<&Inspect>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        use format_panel::Field;
        use sort_filter::{FilterMode, NumOp, TextOp};
        let kind = |b: &mut Book, m: FilterMode| b.with_filter(|p| p.set_kind(m));
        let mut sec = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(panel::heading("フィルター"))
            .child(panel::hint(format!(
                "{} 列の条件",
                sort_filter::col_label(p.col)
            )))
            .child(
                panel::row()
                    .child(op_button(
                        "f-values",
                        "値の選択",
                        true,
                        p.mode == FilterMode::Values,
                        move |b| kind(b, FilterMode::Values),
                        cx,
                    ))
                    .child(op_button(
                        "f-number",
                        "数値の条件",
                        true,
                        matches!(p.mode, FilterMode::Number(_)),
                        move |b| kind(b, FilterMode::Number(NumOp::Eq)),
                        cx,
                    ))
                    .child(op_button(
                        "f-text",
                        "文字の条件",
                        true,
                        matches!(p.mode, FilterMode::Text(_)),
                        move |b| kind(b, FilterMode::Text(TextOp::Contains)),
                        cx,
                    )),
            );
        match p.mode {
            FilterMode::Values => {
                sec = sec.child(
                    panel::row()
                        .child(op_button(
                            "f-all",
                            "すべて選ぶ",
                            true,
                            false,
                            |b| b.with_filter(|p| p.set_all(true)),
                            cx,
                        ))
                        .child(op_button(
                            "f-none",
                            "すべて外す",
                            true,
                            false,
                            |b| b.with_filter(|p| p.set_all(false)),
                            cx,
                        )),
                );
                // 値が多くても読めて送れるよう、見えている行だけを作る一覧にする。
                let rows = p.values.len() + usize::from(p.has_blanks);
                sec = sec.child(if rows == 0 {
                    panel::hint("値がありません").into_any_element()
                } else {
                    uniform_list(
                        "f-list",
                        rows,
                        cx.processor(|v: &mut Self, range: std::ops::Range<usize>, _, cx| {
                            let Phase::Ready(b) = &v.phase else {
                                return Vec::new();
                            };
                            let Some(p) = &b.filter else {
                                return Vec::new();
                            };
                            let rows: Vec<_> = range
                                .map(|i| (i, p.values.get(i).cloned(), p.blanks))
                                .collect();
                            rows.into_iter()
                                .map(|(i, value, blanks)| match value {
                                    Some((value, on)) => check_button(
                                        ("f-val", i),
                                        value,
                                        on,
                                        move |b| b.with_filter(|p| p.toggle(i)),
                                        cx,
                                    )
                                    .debug_selector(move || format!("f-val-{i}")),
                                    None => check_button(
                                        "f-blanks",
                                        "（空白）".into(),
                                        blanks,
                                        |b| b.with_filter(sort_filter::FilterPanel::toggle_blanks),
                                        cx,
                                    ),
                                })
                                .collect()
                        }),
                    )
                    .with_sizing_behavior(ListSizingBehavior::Infer)
                    .debug_selector(|| "f-list".into())
                    .flex_none()
                    .max_h(px(240.))
                    .border_1()
                    .border_color(theme::BORDER)
                    .rounded_sm()
                    .into_any_element()
                });
            }
            FilterMode::Number(now) => {
                sec = sec
                    .child(
                        panel::row().children(NumOp::ALL.into_iter().enumerate().map(|(i, op)| {
                            op_button(
                                ("f-num-op", i),
                                op.label(),
                                true,
                                now == op,
                                move |b| b.with_filter(|p| p.mode = FilterMode::Number(op)),
                                cx,
                            )
                        })),
                    )
                    .child(self.field_box(Field::FilterNum1, b, ins, cx));
                if now == NumOp::Between {
                    sec = sec.child(panel::hint("から")).child(self.field_box(
                        Field::FilterNum2,
                        b,
                        ins,
                        cx,
                    ));
                }
            }
            FilterMode::Text(now) => {
                sec = sec
                    .child(
                        panel::row().children(TextOp::ALL.into_iter().enumerate().map(
                            |(i, op)| {
                                op_button(
                                    ("f-text-op", i),
                                    op.label(),
                                    true,
                                    now == op,
                                    move |b| b.with_filter(|p| p.mode = FilterMode::Text(op)),
                                    cx,
                                )
                            },
                        )),
                    )
                    .child(op_button(
                        "f-not",
                        "否定（〜でない）",
                        true,
                        p.not,
                        |b| b.with_filter(sort_filter::FilterPanel::toggle_not),
                        cx,
                    ))
                    .child(self.field_box(Field::FilterText, b, ins, cx));
            }
        }
        sec.child(
            panel::row()
                .child(op_button(
                    "f-apply",
                    "適用",
                    true,
                    false,
                    |b| {
                        b.apply_filter(false);
                    },
                    cx,
                ))
                .child(op_button(
                    "f-clear",
                    "条件を外す",
                    true,
                    false,
                    |b| {
                        b.apply_filter(true);
                    },
                    cx,
                ))
                .child(op_button(
                    "f-close",
                    "閉じる",
                    true,
                    false,
                    |b| b.filter = None,
                    cx,
                )),
        )
    }
}

/// 右パネルの入力欄の読み上げの名前（画面の見出しと同じ言葉）。
fn field_name(f: format_panel::Field) -> &'static str {
    use crate::chart_edit::ChartField as C;
    use format_panel::{Field as F, RuleField as R};
    match f {
        F::NumFmt => "書式コード",
        F::FontName => "書体",
        F::FontSize | F::BarSize => "文字の大きさ",
        F::Address => "名前ボックス",
        F::ColWidth => "列の幅",
        F::RowHeight => "行の高さ",
        F::SheetName => "シートの名前",
        F::FilterNum1 => "条件の数値",
        F::FilterNum2 => "条件の上限",
        F::FilterText => "条件の文字",
        F::FindText => "検索する文字",
        F::FindWith => "置換後の文字",
        F::Rule(R::CfValue1 | R::DvValue1) => "条件の値",
        F::Rule(R::CfValue2 | R::DvValue2) => "条件の値2",
        F::Rule(R::CfRank) => "順位",
        F::Rule(R::CfFormula) => "条件の数式",
        F::Rule(R::DvPromptTitle) => "入力時のタイトル",
        F::Rule(R::DvPrompt) => "入力時のメッセージ",
        F::Rule(R::DvErrorTitle) => "エラーのタイトル",
        F::Rule(R::DvError) => "エラーのメッセージ",
        F::Chart(C::Title) => "グラフのタイトル",
        F::Chart(C::XTitle) => "横軸のタイトル",
        F::Chart(C::YTitle) => "縦軸のタイトル",
        F::Chart(C::Data) => "データ範囲",
        F::WhatIf(_) => "試し書きの数",
    }
}
