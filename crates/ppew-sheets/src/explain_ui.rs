//! 「この数字はどこから」の画面（UX-07、AC-037〜039）。右の欄の状態・もとのセルへの移動・表の明暗。
//! 中身は `ppew_sml` の `Workbook::explain`（本は変えない）。

use std::collections::HashSet;

use gpui::{Context, FontWeight, SharedString, div, prelude::*, px};
use ppew_sml::{Area, CellAnchor, ChartAnchor, Workbook};
use ppew_ui::button::button;
use ppew_ui::{notice, panel};

use crate::chart_edit::ChartSel;
use crate::formula_input::REF_COLORS;
use crate::grid::col_name;
use crate::sheet_view::{Book, GridPlan};
use crate::{SheetsApp, theme};

/// 欄に並べる参照の数・1つの参照の中のセルの数・使っている所の数の上限。
const SOURCES_SHOWN: usize = 30;
const CELLS_SHOWN: usize = 8;
const USED_SHOWN: usize = 30;
/// 1つの範囲で中身のあるセルを探す上限。
const LOOK_MAX: usize = 10_000;
/// もとでないセルに重ねる暗さ（10 分のいくつ）。黒い文字が読める濃さにする。
const DIM: u32 = 4;

/// シート・行・列（0 始まり）。
pub type At = (usize, usize, usize);
/// 0 始まり・両端を含む (行, 列, 行, 列)。
type Bounds = (usize, usize, usize, usize);

/// 欄に出す1つのセル。`at` が None（非表示のシート）なら移れない。
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub at: Option<At>,
    pub name: String,
    pub value: String,
}

/// もとになった参照1つ。
#[derive(Debug, Clone, PartialEq)]
pub struct SourceView {
    pub name: String,
    pub color: u32,
    pub sheet: usize,
    pub bounds: Bounds,
    /// 条件に合ったセルの数（条件つき集計だけ）。
    pub matched: Option<usize>,
    pub cells: Vec<Link>,
    /// `cells` に出していないセルがある。
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChartLink {
    pub sheet: usize,
    pub index: usize,
    pub name: String,
    pub hidden: bool,
}

/// 1つのセルについて欄に出すもの。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    pub name: String,
    pub value: String,
    pub formula: Option<String>,
    pub sentence: Option<String>,
    pub spilled_from: Option<String>,
    pub sources: Vec<SourceView>,
    pub sources_more: bool,
    pub used_by: Vec<Link>,
    pub used_by_more: usize,
    pub charts: Vec<ChartLink>,
    pub sources_incomplete: bool,
    pub used_by_incomplete: bool,
    /// 条件に合ったセル（(シート, 行, 列)）。
    hits: HashSet<At>,
}

impl View {
    /// もとになったセル（条件つきなら合ったセル）か。
    fn is_source(&self, (s, r, c): At) -> bool {
        self.sources.iter().any(|x| {
            let (r0, c0, r1, c1) = x.bounds;
            x.sheet == s
                && (r0..=r1).contains(&r)
                && (c0..=c1).contains(&c)
                && (x.matched.is_none() || self.hits.contains(&(s, r, c)))
        })
    }
}

/// 開いている欄。
#[derive(Debug, Clone, PartialEq)]
pub struct ExplainPanel {
    pub at: At,
    /// 「戻る」の行き先（新しいものが後ろ）。
    pub back: Vec<At>,
    pub view: View,
}

/// 1 始まりの番号を 0 始まりに。
fn zero(v: i32) -> usize {
    usize::try_from(v - 1).unwrap_or(0)
}

fn one(v: usize) -> i32 {
    i32::try_from(v + 1).unwrap_or(i32::MAX)
}

fn cell_name(row: usize, col: usize) -> String {
    format!("{}{}", col_name(col), row + 1)
}

/// 別のシートなら名前を前に付ける。
fn on_sheet(names: &[String], here: usize, s: usize, text: String) -> String {
    match names.get(s) {
        Some(n) if s != here => format!("{n}!{text}"),
        _ => text,
    }
}

fn area_name(a: &Area) -> String {
    let (r0, c0, r1, c1) = (zero(a.row1), zero(a.col1), zero(a.row2), zero(a.col2));
    if a.row1 == 1 && a.row2 >= 1_048_576 {
        format!("{}:{}", col_name(c0), col_name(c1))
    } else if a.col1 == 1 && a.col2 >= 16_384 {
        format!("{}:{}", r0 + 1, r1 + 1)
    } else if (r0, c0) == (r1, c1) {
        cell_name(r0, c0)
    } else {
        format!("{}:{}", cell_name(r0, c0), cell_name(r1, c1))
    }
}

/// セルの説明を、欄に出す形にする（本は変えない）。
fn view_of(wb: &Workbook, hidden: &[bool], (sheet, row, col): At) -> View {
    let names = wb.sheet_names();
    let is_hidden = |s: usize| hidden.get(s).copied().unwrap_or(false);
    let ex = wb.explain(sheet as u32, one(row), one(col));
    let link = |s: usize, r: usize, c: usize| Link {
        at: (!is_hidden(s)).then_some((s, r, c)),
        name: on_sheet(&names, sheet, s, cell_name(r, c)),
        value: wb.cell_text(s as u32, one(r), one(c)),
    };
    let mut v = View {
        name: format!(
            "{} の {}",
            names.get(sheet).map_or("", String::as_str),
            cell_name(row, col)
        ),
        value: wb.cell_text(sheet as u32, one(row), one(col)),
        spilled_from: ex.spilled_from.map(|(r, c)| cell_name(zero(r), zero(c))),
        formula: ex.formula,
        sentence: ex.sentence,
        sources_incomplete: ex.sources_incomplete,
        used_by_incomplete: ex.used_by_incomplete,
        sources_more: ex.sources.len() > SOURCES_SHOWN,
        used_by_more: ex.used_by.len().saturating_sub(USED_SHOWN),
        ..View::default()
    };
    // 表の明暗は欄に出し切れない参照にも当てる。
    for (i, src) in ex.sources.iter().enumerate() {
        let a = src.area;
        let s = a.sheet as usize;
        let bounds = (zero(a.row1), zero(a.col1), zero(a.row2), zero(a.col2));
        if let Some(m) = &src.matched {
            v.hits.extend(m.iter().map(|&(r, c)| (s, zero(r), zero(c))));
        }
        let listed = i < SOURCES_SHOWN;
        let mut cells = Vec::new();
        let mut more = false;
        if listed {
            if let Some(m) = &src.matched {
                cells = m
                    .iter()
                    .take(CELLS_SHOWN)
                    .map(|&(r, c)| link(s, zero(r), zero(c)))
                    .collect();
                more = m.len() > CELLS_SHOWN;
            } else if (bounds.0, bounds.1) == (bounds.2, bounds.3) {
                cells.push(link(s, bounds.0, bounds.1));
            } else {
                let (rows, cols) = wb.sheet_dims(a.sheet);
                let (r1, c1) = (a.row2.min(rows), a.col2.min(cols));
                let all = (a.row1..=r1).flat_map(|r| (a.col1..=c1).map(move |c| (r, c)));
                for (looked, (r, c)) in all.enumerate() {
                    let empty = looked < LOOK_MAX && wb.cell_text(a.sheet, r, c).is_empty();
                    if empty {
                        continue;
                    }
                    if looked >= LOOK_MAX || cells.len() == CELLS_SHOWN {
                        more = true;
                        break;
                    }
                    cells.push(link(s, zero(r), zero(c)));
                }
            }
        }
        v.sources.push(SourceView {
            name: on_sheet(&names, sheet, s, area_name(&a)),
            color: REF_COLORS[i % REF_COLORS.len()],
            sheet: s,
            bounds,
            matched: src.matched.as_ref().map(Vec::len),
            cells,
            more,
        });
    }
    v.used_by = ex
        .used_by
        .iter()
        .take(USED_SHOWN)
        .map(|&(s, r, c)| link(s as usize, zero(r), zero(c)))
        .collect();
    v.charts = ex
        .charts
        .iter()
        .map(|c| {
            let s = c.sheet as usize;
            let title = wb.chart_spec(c.sheet, c.index).and_then(|x| x.title);
            let title = title.map_or_else(
                || format!("グラフ {}", c.index + 1),
                |t| format!("グラフ「{t}」"),
            );
            ChartLink {
                sheet: s,
                index: c.index,
                name: on_sheet(&names, sheet, s, title),
                hidden: is_hidden(s),
            }
        })
        .collect();
    v
}

/// 地の色を少し暗くする。
fn dim(c: u32) -> u32 {
    let ch = |shift: u32| {
        let (a, b) = ((c >> shift) & 0xff, (theme::BACKGROUND_HEX >> shift) & 0xff);
        ((a * (10 - DIM) + b * DIM) / 10) << shift
    };
    ch(16) | ch(8) | ch(0)
}

impl Book {
    /// 選んでいるセルの欄を開く（本は変えない）。ほかの道具の欄は閉じる。
    pub fn open_explain(&mut self) {
        if self.doc.is_none() {
            return;
        }
        self.leave_field();
        if !self.commit_edit() {
            return;
        }
        self.close_find();
        self.filter = None;
        self.cond.open = false;
        self.valid.open = false;
        self.clean = None;
        self.preflight = None;
        self.whatif = None;
        self.chart_sel = None;
        let at = (self.active, self.state.sel.0, self.state.sel.1);
        // 開いたままもう一度呼んだら、今の所へは「戻る」で帰れる。
        let back = match self.explain.take() {
            Some(mut p) => {
                if p.at != at {
                    p.back.push(p.at);
                }
                p.back
            }
            None => Vec::new(),
        };
        self.explain = self.explain_of(at, back);
    }

    fn explain_of(&mut self, at: At, back: Vec<At>) -> Option<ExplainPanel> {
        let hidden = self.hidden.clone();
        match self.doc.as_mut()?.read(|wb, _| view_of(wb, &hidden, at)) {
            Ok(view) => Some(ExplainPanel { at, back, view }),
            Err(e) => {
                self.notice = Some(e);
                None
            }
        }
    }

    /// 表が変わった後に調べ直す（戻り道は残す）。
    pub(crate) fn refresh_explain(&mut self) {
        if let Some(p) = self.explain.take() {
            self.explain = self.explain_of(p.at, p.back);
        }
    }

    /// 右の欄に出ているか（ほかの道具の欄を開いている間は隠れる）。
    pub fn explain_visible(&self) -> bool {
        self.explain.is_some()
            && !self.find.open
            && self.filter.is_none()
            && !self.cond.open
            && !self.valid.open
            && self.clean.is_none()
    }

    /// 表の選択を `at` にして見える位置まで送る。
    pub(crate) fn show_cell(&mut self, (s, r, c): At, view: (f32, f32)) -> bool {
        if !self.switch(s) {
            return false;
        }
        self.chart_sel = None;
        let fz = self.panes();
        let src = &*self.sheets[self.active].1;
        self.state.select(r, c, src, view, fz);
        self.sel.collapse();
        true
    }

    /// 欄のセルを押した: そこへ移って、そのセルを調べる。
    pub fn explain_go(&mut self, to: At, view: (f32, f32)) {
        if self.explain.is_none() || !self.show_cell(to, view) {
            return;
        }
        if let Some(mut p) = self.explain.take() {
            if p.at != to {
                p.back.push(p.at);
            }
            self.explain = self.explain_of(to, p.back);
        }
    }

    pub fn explain_back(&mut self, view: (f32, f32)) {
        let Some(&to) = self.explain.as_ref().and_then(|p| p.back.last()) else {
            return;
        };
        if !self.show_cell(to, view) {
            return;
        }
        if let Some(mut p) = self.explain.take() {
            p.back.pop();
            self.explain = self.explain_of(to, p.back);
        }
    }

    /// 使っているグラフを押した: そのグラフを選んで見える位置へ送る（欄はそのまま）。
    pub fn explain_chart(&mut self, sheet: usize, index: usize, view: (f32, f32)) {
        if !self.switch(sheet) {
            return;
        }
        let anchor = self
            .doc
            .as_ref()
            .and_then(|d| d.wb.chart_anchors(sheet as u32).get(index).copied());
        let Some(anchor) = anchor else {
            return;
        };
        if let ChartAnchor::TwoCell { from, .. } | ChartAnchor::OneCell { from, .. } = anchor {
            let CellAnchor { row, col, .. } = from;
            self.show_cell((sheet, zero(row), zero(col)), view);
        }
        self.chart_sel = Some(ChartSel { index, drag: None });
    }

    /// もとになったセルだけを明るく残し、参照ごとの色の枠を付ける。
    pub(crate) fn explain_marks(&self, plan: &mut GridPlan, view: (f32, f32)) {
        let Some(p) = self.explain.as_ref().filter(|_| self.explain_visible()) else {
            return;
        };
        let s = self.active;
        // もとが無いセルや、関係のないシートは暗くしない。
        if p.view.sources.is_empty() || (s != p.at.0 && p.view.sources.iter().all(|x| x.sheet != s))
        {
            return;
        }
        for cell in &mut plan.cells {
            let at = (s, cell.at.0, cell.at.1);
            if at != p.at && !p.view.is_source(at) {
                cell.bg = dim(cell.bg);
            }
        }
        for x in p.view.sources.iter().filter(|x| x.sheet == s) {
            if let Some(b) = self.range_box(x.bounds, x.color, view) {
                plan.ref_boxes.push(b);
            }
        }
    }
}

// mutants: untested — GPUI の要素を作るだけ
fn line(text: impl Into<SharedString>, color: gpui::Rgba) -> gpui::Div {
    div()
        .text_size(px(11.))
        .text_color(color)
        .child(text.into())
}

// mutants: untested — GPUI の要素を作るだけ
fn section(title: &'static str) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .pt(px(10.))
        .border_t_1()
        .border_color(theme::BORDER)
        .child(panel::heading(title))
}

/// セル1つの行の見た目（名前と値）。
// mutants: untested — GPUI の要素を作るだけ
fn link_row(el: gpui::Stateful<gpui::Div>, name: &str, value: &str) -> gpui::Stateful<gpui::Div> {
    let empty = value.is_empty();
    el.flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .h(px(24.))
        .px(px(6.))
        .rounded(px(4.))
        .child(
            line(name.to_string(), theme::SHEETS.accent)
                .flex_none()
                .min_w(px(44.)),
        )
        .child(
            line(
                if empty { "（空）" } else { value }.to_string(),
                if empty {
                    theme::TEXT_MUTED
                } else {
                    theme::TEXT
                },
            )
            .flex_1()
            .truncate(),
        )
}

impl SheetsApp {
    // mutants: untested — GPUI の要素とクリックの配線（移り方は explain_go、window_tests でテスト済み）
    fn explain_link(
        &self,
        id: (&'static str, usize),
        l: &Link,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        match l.at {
            // 非表示のシートへは移れないので、押せる形にしない。
            None => link_row(
                div().id(id),
                &l.name,
                &format!("{}（非表示のシート）", l.value),
            )
            .into_any_element(),
            Some(to) => link_row(
                button(id, format!("{}: {}", l.name, l.value)),
                &l.name,
                &l.value,
            )
            .hover(|s| s.bg(theme::HOVER))
            .child(line("›", theme::TEXT_MUTED).flex_none())
            .on_click(
                cx.listener(move |v, _, w, cx| v.grid_op(|b, vp| b.explain_go(to, vp), w, cx)),
            )
            .into_any_element(),
        }
    }

    /// 右の欄の「この数字はどこから」。
    // mutants: untested — GPUI の要素の組み立てとクリックの配線（中身は view_of、操作は window_tests でテスト済み）
    pub(crate) fn explain_section(
        &self,
        b: &Book,
        p: &ExplainPanel,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let v = &p.view;
        let mut sec = div().flex().flex_col().flex_none().gap(px(10.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .child("この数字はどこから"),
                )
                .child(
                    notice::close_button("explain-close", "✕")
                        .on_click(cx.listener(|v, _, _, cx| v.book_op(|b| b.explain = None, cx))),
                ),
        );
        if let Some(&(s, r, c)) = p.back.last() {
            let names: Vec<String> = b.sheets.iter().map(|x| x.0.clone()).collect();
            let to = on_sheet(&names, p.at.0, s, cell_name(r, c));
            sec = sec.child(
                div().flex().child(
                    ppew_ui::button::normal(
                        "explain-back",
                        format!("‹ {to} に戻る"),
                        theme::SHEETS,
                    )
                    .on_click(
                        cx.listener(|v, _, w, cx| v.grid_op(|b, vp| b.explain_back(vp), w, cx)),
                    ),
                ),
            );
        }
        let now = (b.active, b.state.sel.0, b.state.sel.1);
        if now != p.at {
            sec = sec.child(
                div().flex().child(
                    ppew_ui::button::primary(
                        "explain-here",
                        format!("選んだセル {} を調べる", cell_name(now.1, now.2)),
                        theme::SHEETS,
                    )
                    .on_click(cx.listener(|v, _, _, cx| v.book_op(Book::open_explain, cx))),
                ),
            );
        }
        let mut head = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(line(v.name.clone(), theme::TEXT_MUTED))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::BOLD)
                    .truncate()
                    .child(if v.value.is_empty() {
                        "（空）".to_string()
                    } else {
                        v.value.clone()
                    }),
            );
        if let Some(s) = &v.sentence {
            head = head.child(
                div()
                    .debug_selector(|| "explain-sentence".into())
                    .pt(px(4.))
                    .text_size(px(13.))
                    .child(s.clone()),
            );
        }
        match &v.formula {
            Some(f) => {
                if let Some(from) = &v.spilled_from {
                    head = head.child(line(
                        format!("{from} の式の結果が、このセルまで広がっています。"),
                        theme::TEXT,
                    ));
                } else if v.sentence.is_none() {
                    head = head.child(line(
                        "この式は日本語の文にできないので、式ともとのセルを出します。",
                        theme::TEXT_MUTED,
                    ));
                }
                head = head.child(
                    div()
                        .mt(px(4.))
                        .p(px(6.))
                        .rounded(px(4.))
                        .bg(theme::BACKGROUND)
                        .text_size(px(11.))
                        .child(f.clone()),
                );
            }
            None => {
                head = head.child(line(
                    if v.value.is_empty() {
                        "このセルには何も入っていません。"
                    } else {
                        "式はありません。打ち込まれた値です。"
                    },
                    theme::TEXT_MUTED,
                ));
            }
        }
        sec = sec.child(head);

        if v.formula.is_some() {
            let mut from = section("もとになったセル");
            if !v.sources.is_empty() {
                from = from.child(line(
                    "表では、ここに出ている所だけを明るくしています。押すと、さらに元をたどります。",
                    theme::TEXT_MUTED,
                ));
            } else if !v.sources_incomplete {
                from = from.child(line("ほかのセルは使っていません。", theme::TEXT_MUTED));
            }
            let mut n = 0;
            for x in v.sources.iter().take(SOURCES_SHOWN) {
                let mut head = div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_none()
                            .size(px(10.))
                            .rounded(px(2.))
                            .bg(theme::rgb(x.color)),
                    )
                    .child(line(x.name.clone(), theme::TEXT).font_weight(FontWeight::BOLD));
                if let Some(m) = x.matched {
                    head = head.child(line(
                        if m == 0 {
                            "条件に合うセルはありません".to_string()
                        } else {
                            format!("条件に合った {m} 個")
                        },
                        theme::TEXT_MUTED,
                    ));
                } else if x.cells.is_empty() {
                    head = head.child(line("中身のあるセルはありません", theme::TEXT_MUTED));
                }
                from = from.child(head.pt(px(4.)));
                for l in &x.cells {
                    from = from.child(self.explain_link(("explain-src", n), l, cx));
                    n += 1;
                }
                if x.more {
                    from = from.child(line("ほかにもあります。", theme::TEXT_MUTED));
                }
            }
            if v.sources_more {
                from = from.child(line(
                    "参照が多いので、この先は表の明るい所で見てください。",
                    theme::TEXT_MUTED,
                ));
            }
            if v.sources_incomplete {
                from = from.child(line(
                    "これで全部ではないかもしれません（INDIRECT・OFFSET・別のファイル・多すぎる参照などは追いきれません）。",
                    theme::WARN,
                ));
            }
            sec = sec.child(from);
        }

        let mut used = section("この数を使っている所");
        for (i, l) in v.used_by.iter().enumerate() {
            used = used.child(self.explain_link(("explain-use", i), l, cx));
        }
        if v.used_by_more > 0 {
            used = used.child(line(
                format!("ほか {} 個のセル", v.used_by_more),
                theme::TEXT_MUTED,
            ));
        }
        for (i, c) in v.charts.iter().enumerate() {
            let (sheet, index) = (c.sheet, c.index);
            let id = ("explain-chart", i);
            used = used.child(if c.hidden {
                link_row(div().id(id), &c.name, "非表示のシート").into_any_element()
            } else {
                // 値の欄は空白（"" だと空のセルの「（空）」が出る）。
                link_row(button(id, c.name.clone()), &c.name, " ")
                    .hover(|s| s.bg(theme::HOVER))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.grid_op(|b, vp| b.explain_chart(sheet, index, vp), w, cx)
                    }))
                    .into_any_element()
            });
        }
        if v.used_by_incomplete {
            used = used.child(line(
                "調べきれない参照があるので、これで全部ではないかもしれません。",
                theme::WARN,
            ));
        } else if v.used_by.is_empty() && v.charts.is_empty() {
            used = used.child(line(
                "ほかのセルやグラフでは使われていません。",
                theme::TEXT_MUTED,
            ));
        }
        sec.child(used)
    }
}
