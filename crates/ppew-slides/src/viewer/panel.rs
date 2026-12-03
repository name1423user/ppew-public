//! 右パネル（PLAN M3-T04、AC-018）。選んだ物の種類ごとの設定を並べる。
//!
//! 出す区切りと操作の作り方は `ppew_slides::inspector`。ここは並べて、押されたら操作を `Viewer::edit` に渡すだけ。

use gpui::{Context, Rgba, div, prelude::*, px};
use ppew_core::edit::{CellRange, ShapeAddr};
use ppew_core::layout::table_cell_rect;
use ppew_core::model::{Color, Direction, Emu, Fill, Rect as EmuRect, ShapeKind, TransitionKind};
use ppew_slides::inspector::{
    self as ins, COLORS, Field, PanelKind, Section, TableAction, TransitionChoice, chart_grid,
    chart_of,
};
use ppew_slides::selection_transform::Align;

use super::line::LineTarget;
use super::{Doc, Phase, Viewer};
use crate::theme;
use ppew_slides::ui::layout as ly;
use ppew_ui::panel::{button, heading, hint, row};

pub(super) fn rgba(c: Color) -> Rgba {
    Rgba {
        r: f32::from(c.r) / 255.0,
        g: f32::from(c.g) / 255.0,
        b: f32::from(c.b) / 255.0,
        a: 1.0,
    }
}

/// 表 `index` の選んだセルの範囲。Shift+クリックで選んだ範囲、文字を編集中のセル、
/// どちらも無ければ右下のセル（「下に行を挿入」が末尾に足すように）。表の大きさに収める。
pub(super) fn table_range(doc: &Doc, index: usize) -> Option<CellRange> {
    let ShapeKind::Table(t) = &doc.slide()?.shapes.get(index)?.kind else {
        return None;
    };
    let (nr, nc) = (t.rows.len(), t.column_widths.len());
    if nr == 0 || nc == 0 {
        return None;
    }
    let addr = ShapeAddr::top(doc.current, index);
    let r = match (&doc.cells, &doc.text) {
        (Some((i, r)), _) if *i == index => *r,
        (_, Some(ed)) if ed.target.shape == addr && ed.target.cell.is_some() => {
            let c = ed.target.cell?;
            CellRange { first: c, last: c }
        }
        _ => CellRange {
            first: (nr - 1, nc - 1),
            last: (nr - 1, nc - 1),
        },
    };
    let clamp = |(r, c): (usize, usize)| (r.min(nr - 1), c.min(nc - 1));
    Some(CellRange {
        first: clamp(r.first),
        last: clamp(r.last),
    })
}

/// 選んだセルの範囲の枠（スライドの EMU。回転は見ない）。中央に重ねて描く。
pub(super) fn table_range_rect(doc: &Doc) -> Option<EmuRect> {
    let (index, _) = doc.cells.as_ref()?;
    let shape = doc.slide()?.shapes.get(*index)?;
    let ShapeKind::Table(t) = &shape.kind else {
        return None;
    };
    let (r0, c0, r1, c1) = ins::bounds(table_range(doc, *index)?);
    let (a, b) = (table_cell_rect(t, r0, c0)?, table_cell_rect(t, r1, c1)?);
    let emu = |v: f32| Emu((v * 12_700.0).round() as i64);
    let o = shape.transform.rect;
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    let (x1, y1) = (
        (a.x + a.width).max(b.x + b.width),
        (a.y + a.height).max(b.y + b.height),
    );
    Some(EmuRect {
        x: Emu(o.x.0 + emu(x0).0),
        y: Emu(o.y.0 + emu(y0).0),
        width: emu(x1 - x0),
        height: emu(y1 - y0),
    })
}

/// 並びの後ろに足す節（アニメーション・コメント）を出すか。ノートの編集中はどちらも出さない。
fn extra_sections(notes: bool, kind: PanelKind) -> (bool, bool) {
    (
        !notes && kind != PanelKind::Multi,
        !notes && kind == PanelKind::Slide,
    )
}

impl Viewer {
    pub(super) fn right_panel(&self, doc: &Doc, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = ins::panel_kind(doc.slide(), &doc.selection);
        let has_text = self.text_panel(doc, cx).is_some();
        // ノートの編集中は、ノートの文字の書式だけを出す（M7-T03）。
        let notes = doc.text.as_ref().is_some_and(|e| e.target.is_notes());
        let mut panel = div()
            .id("right-panel")
            .w(px(ly::RIGHT_PANEL_W))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .bg(theme::PANEL)
            .border_l_1()
            .border_color(theme::BORDER)
            .child(
                div()
                    .text_color(theme::TEXT_MUTED)
                    .text_xs()
                    .child(match kind {
                        _ if notes => "ノート",
                        PanelKind::Slide => "スライド設定",
                        PanelKind::Shape(_) => "図形",
                        PanelKind::Text(_) => "テキストボックス",
                        PanelKind::Table(_) => "表",
                        PanelKind::Chart(_) => "グラフ",
                        PanelKind::Object(_) => "選んだ物",
                        PanelKind::Multi => "複数選択",
                    }),
            );
        let sections = if notes {
            vec![Section::Text]
        } else {
            ins::sections(kind, has_text)
        };
        for section in sections {
            panel = match section {
                Section::Arrange => panel.child(self.arrange_section(cx)),
                Section::Position => panel.children(self.position_section(doc, kind, cx)),
                Section::FillLine => panel.children(self.fill_line_section(doc, kind, cx)),
                Section::Text => panel.children(self.text_panel(doc, cx)),
                Section::Table => panel.children(self.table_section(doc, kind, cx)),
                Section::Chart => panel.children(self.chart_section(doc, kind, cx)),
                Section::Background => panel.child(self.background_section(doc, cx)),
                Section::Layout => panel.child(self.layout_section(doc, cx)),
                Section::Transition => panel.child(self.transition_section(doc, cx)),
            };
        }
        let (animation, comments) = extra_sections(notes, kind);
        if animation {
            panel = panel.child(self.animation_section(doc, kind, cx));
        }
        // 何も選んでいないとき、スライド設定の後にこのスライドのコメントの一覧（M8-T03b）。
        if comments {
            panel = panel.child(self.comments_section(doc, cx));
        }
        panel
    }

    fn arrange_section(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(heading(Section::Arrange.title()))
            .child(row().children(Align::ALL.map(|how| {
                button(how.label(), how.label())
                    .on_click(cx.listener(move |v, _, _, cx| v.align(how, cx)))
            })))
    }

    /// 数値の欄。押すと入力欄になり、Enter で当てる（Esc で取り消し）。
    fn field_box(
        &self,
        id: String,
        field: Field,
        slide: usize,
        shape: usize,
        value: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let active = self.field_active(field, shape);
        let b = super::button(id)
            .px_1()
            .h(px(22.))
            .min_w(px(48.))
            .flex()
            .items_center()
            .rounded_sm()
            .border_1()
            .border_color(if active { theme::ACCENT } else { theme::BORDER })
            .bg(theme::BACKGROUND)
            .text_xs()
            .cursor_text();
        if active {
            return b.child(self.line_view(&value, cx));
        }
        b.child(value).on_click(cx.listener(move |v, _, _, cx| {
            v.open_line(
                LineTarget::Field {
                    field,
                    slide,
                    shape,
                },
                "",
                cx,
            )
        }))
    }

    fn position_section(
        &self,
        doc: &Doc,
        kind: PanelKind,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let index = single(kind)?;
        let mut grid = div().flex().flex_wrap().gap_1();
        for (n, f) in Field::POSITION.into_iter().enumerate() {
            let value = ins::field_value(&doc.presentation, doc.current, index, f);
            grid = grid.child(
                div()
                    .w(px(118.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .w(px(40.))
                            .text_xs()
                            .text_color(theme::TEXT_MUTED)
                            .child(f.label()),
                    )
                    .child(self.field_box(format!("pos-{n}"), f, doc.current, index, value, cx))
                    .child(hint("cm")),
            );
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(heading(Section::Position.title()))
                .child(grid),
        )
    }

    /// 色見本の並び（`None` を押すと「なし」）。`now` は今の色。
    fn swatches(
        &self,
        prefix: &'static str,
        now: Option<Color>,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Viewer, Option<usize>, &mut Context<Self>) + Clone + 'static,
    ) -> gpui::Div {
        let none = on.clone();
        row()
            .children(COLORS.iter().enumerate().map(|(i, (_, c))| {
                let on = on.clone();
                super::button((prefix, i))
                    .size(px(20.))
                    .rounded_sm()
                    .border_1()
                    .border_color(if now == Some(*c) {
                        theme::ACCENT
                    } else {
                        theme::BORDER
                    })
                    .bg(rgba(*c))
                    .hover(|s| s.border_color(theme::TEXT))
                    .on_click(cx.listener(move |v, _, _, cx| on(v, Some(i), cx)))
            }))
            .child(
                button((prefix, COLORS.len()), "なし")
                    .on_click(cx.listener(move |v, _, _, cx| none(v, None, cx))),
            )
    }

    fn fill_line_section(
        &self,
        doc: &Doc,
        kind: PanelKind,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let index = single(kind)?;
        let ShapeKind::Geometry(g) = &doc.slide()?.shapes.get(index)?.kind else {
            return None;
        };
        let fill_note = match &g.fill {
            Some(Fill::LinearGradient { .. }) => "今の塗り: グラデーション",
            Some(Fill::Image(_)) => "今の塗り: 画像",
            _ => "",
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(heading(Section::FillLine.title()))
                .child(hint("塗り"))
                .child(
                    self.swatches("fill", ins::solid(g.fill.as_ref()), cx, |v, c, cx| {
                        v.set_fill(c, cx)
                    }),
                )
                .when(!fill_note.is_empty(), |d| d.child(hint(fill_note)))
                .child(hint("線"))
                .child(
                    self.swatches("line", g.line.as_ref().map(|l| l.color), cx, |v, c, cx| {
                        v.set_line(c, cx)
                    }),
                ),
        )
    }

    fn table_section(
        &self,
        doc: &Doc,
        kind: PanelKind,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let PanelKind::Table(index) = kind else {
            return None;
        };
        let range = table_range(doc, index)?;
        let (r0, c0, r1, c1) = ins::bounds(range);
        let span = |a: usize, b: usize| {
            if a == b {
                format!("{}", a + 1)
            } else {
                format!("{}〜{}", a + 1, b + 1)
            }
        };
        let addr = ShapeAddr::top(doc.current, index);
        let mut lens = div().flex().flex_col().gap_1();
        for (n, f) in [Field::ColumnWidth, Field::RowHeight]
            .into_iter()
            .enumerate()
        {
            let value = ins::table_len_value(&doc.presentation, &addr, range, f);
            lens = lens.child(
                row()
                    .child(
                        div()
                            .w(px(56.))
                            .text_xs()
                            .text_color(theme::TEXT_MUTED)
                            .child(f.label()),
                    )
                    .child(self.field_box(format!("tlen-{n}"), f, doc.current, index, value, cx))
                    .child(hint("cm")),
            );
        }
        let fill_now = match &doc.slide()?.shapes.get(index)?.kind {
            ShapeKind::Table(t) => t
                .rows
                .get(r0)
                .and_then(|r| r.cells.get(c0))
                .and_then(|c| ins::solid(c.fill.as_ref())),
            _ => None,
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(heading(Section::Table.title()))
                .child(hint(format!(
                    "選んだセル: {}行目・{}列目",
                    span(r0, r1),
                    span(c0, c1)
                )))
                .child(hint("Shift+クリックでセルの範囲を選べます"))
                .child(
                    row().children(TableAction::BUTTONS.iter().enumerate().map(|(i, &a)| {
                        button(("table", i), a.label())
                            .on_click(cx.listener(move |v, _, _, cx| v.table_action(a, cx)))
                    })),
                )
                .child(lens)
                .child(hint("セルの塗り"))
                .child(self.swatches("cellfill", fill_now, cx, |v, c, cx| {
                    v.table_action(TableAction::Fill(c), cx)
                })),
        )
    }

    fn chart_section(
        &self,
        doc: &Doc,
        kind: PanelKind,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let PanelKind::Chart(index) = kind else {
            return None;
        };
        let addr = ShapeAddr::top(doc.current, index);
        let section = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(heading(Section::Chart.title()));
        let chart = match chart_of(&doc.presentation, &addr) {
            Ok(c) => c,
            Err(why) => return Some(section.child(hint(why))),
        };
        let grid = chart_grid(chart);
        let cell_w = px(64.);
        let mut table = div().flex().flex_col().gap_0p5().child(
            div()
                .flex()
                .gap_0p5()
                .child(div().w(px(56.)).flex_none())
                .children(grid.headers.iter().map(|h| {
                    div()
                        .w(cell_w)
                        .flex_none()
                        .overflow_hidden()
                        .text_xs()
                        .text_color(theme::TEXT_MUTED)
                        .child(h.clone())
                })),
        );
        for (r, (label, cells)) in grid.rows.into_iter().enumerate() {
            let mut line = div().flex().gap_0p5().child(
                div()
                    .w(px(56.))
                    .flex_none()
                    .overflow_hidden()
                    .text_xs()
                    .text_color(theme::TEXT_MUTED)
                    .child(label),
            );
            for (c, cell) in cells.into_iter().enumerate() {
                let value = cell.value.map(ins::format_num).unwrap_or_default();
                line = line.child(div().w(cell_w).flex_none().child(self.field_box(
                    format!("chart-{r}-{c}"),
                    cell.field,
                    doc.current,
                    index,
                    value,
                    cx,
                )));
            }
            table = table.child(line);
        }
        Some(
            section
                .child(hint("セルを押して値を入れ、Enter で反映します"))
                .child(div().id("chart-grid").overflow_x_scroll().child(table)),
        )
    }

    fn background_section(&self, doc: &Doc, cx: &mut Context<Self>) -> gpui::Div {
        let (swatch, label) = match doc.slide().and_then(|s| s.background.as_ref()) {
            Some(Fill::Solid(c)) => (Some(*c), "単色"),
            Some(Fill::LinearGradient { .. }) => (None, "グラデーション"),
            Some(Fill::Image(_)) => (None, "画像"),
            None => (Some(Color::WHITE), "なし（白）"),
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(heading(Section::Background.title()))
            .child(
                row()
                    .children(swatch.map(|c| {
                        div()
                            .size(px(20.))
                            .rounded_sm()
                            .border_1()
                            .border_color(theme::BORDER)
                            .bg(rgba(c))
                    }))
                    .child(div().text_xs().child(label)),
            )
            .child(self.swatches(
                "background",
                doc.slide().and_then(|s| ins::solid(s.background.as_ref())),
                cx,
                |v, c, cx| v.set_background(c, cx),
            ))
    }

    /// 今のスライドの背景（右パネル・コマンド検索）。
    pub(super) fn set_background(&mut self, color: Option<usize>, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let c = color.and_then(|i| COLORS.get(i)).map(|(_, c)| *c);
        let ops = ins::background_op(&doc.presentation, doc.current, c)
            .into_iter()
            .collect();
        self.edit(ops, cx);
    }

    /// 今のスライドのレイアウトを変える（右パネル・コマンド検索）。
    pub(super) fn set_layout(&mut self, layout: usize, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let ops = ins::layout_op(&doc.presentation, doc.current, layout)
            .into_iter()
            .collect();
        self.edit(ops, cx);
    }

    fn layout_section(&self, doc: &Doc, cx: &mut Context<Self>) -> gpui::Div {
        let pres = &doc.presentation;
        let name = doc.slide().and_then(|s| ins::layout_name(pres, s));
        let mut d = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(heading(Section::Layout.title()))
            .child(div().text_xs().child(match name {
                Some(n) => format!("このスライド: {n}"),
                None => "このスライド: （レイアウトなし）".into(),
            }));
        if pres.layouts.is_empty() {
            return d.child(hint("この資料にはレイアウトの一覧がありません"));
        }
        let now = doc.slide().and_then(|s| s.layout);
        d = d.child(hint("このスライドのレイアウトを変更"));
        d = d.children(
            self.layout_buttons(doc, "panel-set-layout", cx, |v, i, cx| v.set_layout(i, cx))
                .into_iter()
                .enumerate()
                .map(|(i, b)| b.when(now == Some(i), |b| b.bg(theme::HOVER))),
        );
        d = d.child(hint("レイアウトを選んでスライドを追加"));
        d.children(
            self.layout_buttons(doc, "panel-layout", cx, |v, i, cx| v.add_slide(Some(i), cx)),
        )
    }

    fn transition_section(&self, doc: &Doc, cx: &mut Context<Self>) -> gpui::Div {
        let now = doc.slide().and_then(|s| s.transition.as_ref());
        let mut d = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(heading(Section::Transition.title()))
            .child(
                div()
                    .text_xs()
                    .child(format!("このスライド: {}", ins::transition_name(now))),
            );
        if matches!(now.map(|t| &t.kind), Some(TransitionKind::Other(_))) {
            d = d.child(hint(ins::TRANSITION_UNSUPPORTED));
        }
        d = d.child(row().children(TransitionChoice::ALL.map(|c| {
            button(("transition", c as usize), c.label())
                .when(c.is(now), |b| b.bg(theme::HOVER).border_1())
                .on_click(cx.listener(move |v, _, _, cx| v.set_transition(c, cx)))
        })));
        if let Some(dir) = ins::transition_direction(now) {
            d = d
                .child(hint("方向"))
                .child(row().children(ins::DIRECTIONS.map(|x| {
                    button(("transition-dir", x as usize), ins::direction_label(x))
                        .when(x == dir, |b| b.bg(theme::HOVER).border_1())
                        .on_click(cx.listener(move |v, _, _, cx| v.set_transition_direction(x, cx)))
                })));
        }
        if now.is_some() {
            let f = Field::TransitionDuration;
            d = d.child(
                row()
                    .child(
                        div()
                            .w(px(40.))
                            .text_xs()
                            .text_color(theme::TEXT_MUTED)
                            .child(f.label()),
                    )
                    .child(self.field_box(
                        "transition-duration".into(),
                        f,
                        doc.current,
                        0,
                        ins::transition_duration(now),
                        cx,
                    ))
                    .child(hint("秒")),
            );
        }
        d
    }

    /// 今のスライドの画面切り替えの種類（右パネル・コマンド検索）。
    pub(super) fn set_transition(&mut self, choice: TransitionChoice, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let ops = ins::transition_op(&doc.presentation, doc.current, choice)
            .into_iter()
            .collect();
        self.edit(ops, cx);
    }

    /// 方向（プッシュ・ワイプのときだけ。ほかは理由を出す）。
    pub(super) fn set_transition_direction(&mut self, dir: Direction, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let now = doc.slide().and_then(|s| s.transition.as_ref());
        if ins::transition_direction(now).is_none() {
            self.notify("方向はプッシュかワイプで選べます", true, cx);
            return;
        }
        let ops = ins::transition_direction_op(&doc.presentation, doc.current, dir)
            .into_iter()
            .collect();
        self.edit(ops, cx);
    }

    /// レイアウトの一覧のボタン（押すと `on` にレイアウトの番号を渡す）。
    pub(super) fn layout_buttons(
        &self,
        doc: &Doc,
        prefix: &'static str,
        cx: &mut Context<Self>,
        on: fn(&mut Viewer, usize, &mut Context<Self>),
    ) -> Vec<gpui::Stateful<gpui::Div>> {
        doc.presentation
            .layouts
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let name = if l.name.is_empty() {
                    format!("レイアウト {}", i + 1)
                } else {
                    l.name.clone()
                };
                super::button((prefix, i))
                    .hover(|s| s.bg(theme::HOVER))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_xs()
                    .on_click(cx.listener(move |v, _, _, cx| on(v, i, cx)))
                    .child(name)
            })
            .collect()
    }

    /// 塗り（右パネル・コマンド検索）。
    pub(super) fn set_fill(&mut self, color: Option<usize>, cx: &mut Context<Self>) {
        self.geometry_edit(color, ins::fill_op, cx);
    }

    pub(super) fn set_line(&mut self, color: Option<usize>, cx: &mut Context<Self>) {
        self.geometry_edit(color, ins::line_op, cx);
    }

    fn geometry_edit(
        &mut self,
        color: Option<usize>,
        make: fn(
            &ppew_core::model::Presentation,
            usize,
            usize,
            Option<Color>,
        ) -> Option<ppew_core::edit::Op>,
        cx: &mut Context<Self>,
    ) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let c = color.and_then(|i| COLORS.get(i)).map(|(_, c)| *c);
        let Some(index) = single(ins::panel_kind(doc.slide(), &doc.selection)) else {
            return;
        };
        let ops = make(&doc.presentation, doc.current, index, c)
            .into_iter()
            .collect();
        self.edit(ops, cx);
    }

    /// 表の操作（右パネル・コマンド検索）。断られたら理由を出す。
    pub(super) fn table_action(&mut self, action: TableAction, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let PanelKind::Table(index) = ins::panel_kind(doc.slide(), &doc.selection) else {
            return;
        };
        let Some(range) = table_range(doc, index) else {
            return;
        };
        let addr = ShapeAddr::top(doc.current, index);
        match ins::table_ops(&doc.presentation, &addr, range, action) {
            Ok(ops) => {
                // 行・列の数が変わると範囲がずれるので、選んだ範囲は外す（文字の編集も抜ける）。
                if self.editing() {
                    self.exit_text(cx);
                }
                if let Phase::Ready(doc) = &mut self.phase
                    && !matches!(action, TableAction::Fill(_) | TableAction::Merge)
                {
                    doc.cells = None;
                }
                self.edit(ops, cx);
            }
            Err(why) => self.notify(why, true, cx),
        }
    }

    /// コマンド検索から右パネルの欄に移る。
    pub(super) fn focus_field(&mut self, field: Field, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let shape = if field == Field::TransitionDuration {
            if doc.slide().and_then(|s| s.transition.as_ref()).is_none() {
                self.notify(
                    "画面切り替えの種類を選んでから長さを入れてください",
                    true,
                    cx,
                );
                return;
            }
            0
        } else {
            let Some(shape) = single(ins::panel_kind(doc.slide(), &doc.selection)) else {
                return;
            };
            shape
        };
        let slide = doc.current;
        self.panel.open();
        self.open_line(
            LineTarget::Field {
                field,
                slide,
                shape,
            },
            "",
            cx,
        );
    }

    /// 「グラフのデータを編集」: データ表の最初の値のセルに移る。
    pub(super) fn edit_chart(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let PanelKind::Chart(index) = ins::panel_kind(doc.slide(), &doc.selection) else {
            return;
        };
        let addr = ShapeAddr::top(doc.current, index);
        let first = match chart_of(&doc.presentation, &addr) {
            Ok(c) => chart_grid(c)
                .rows
                .first()
                .and_then(|(_, cells)| cells.iter().find(|c| c.value.is_some()))
                .map(|c| c.field),
            Err(why) => {
                self.notify(why, true, cx);
                return;
            }
        };
        if let Some(f) = first {
            self.focus_field(f, cx);
        }
    }
}

/// 1つだけ選んでいるときの図形の番号。
fn single(kind: PanelKind) -> Option<usize> {
    match kind {
        PanelKind::Shape(i)
        | PanelKind::Text(i)
        | PanelKind::Table(i)
        | PanelKind::Chart(i)
        | PanelKind::Object(i) => Some(i),
        PanelKind::Slide | PanelKind::Multi => None,
    }
}

#[cfg(test)]
mod extra_sections_tests {
    use super::*;

    #[test]
    fn extra_sections_all_combinations() {
        let kinds = [
            PanelKind::Slide,
            PanelKind::Shape(0),
            PanelKind::Text(0),
            PanelKind::Table(0),
            PanelKind::Chart(0),
            PanelKind::Object(0),
            PanelKind::Multi,
        ];
        for k in kinds {
            assert_eq!(extra_sections(true, k), (false, false), "{k:?}");
            let want = (k != PanelKind::Multi, k == PanelKind::Slide);
            assert_eq!(extra_sections(false, k), want, "{k:?}");
        }
    }
}
