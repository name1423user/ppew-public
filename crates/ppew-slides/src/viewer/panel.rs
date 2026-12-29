//! 右の欄とコマンド検索の操作（PLAN M3-T04、AC-018）。決まりと操作の作り方は `ppew_slides::inspector`。
//! ここは操作を `Viewer::edit` に渡すだけ。見た目は `screen/`。

use gpui::{Context, Rgba};
use ppew_core::edit::{CellRange, ShapeAddr};
use ppew_core::layout::table_cell_rect;
use ppew_core::model::{Color, Dash, Direction, Emu, Rect as EmuRect, ShapeKind};
use ppew_slides::inspector::{
    self as ins, COLORS, Field, PanelKind, TableAction, TransitionChoice, chart_grid, chart_of,
};
use ppew_slides::ui::layout::SideTab;

use super::line::LineTarget;
use super::{Doc, Phase, Viewer};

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
    if !doc.selection.shapes.contains(index) {
        return None;
    }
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

impl Viewer {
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

    /// 資料全体のスライドの大きさを変える（右の欄・コマンド検索）。
    pub(super) fn set_slide_size(&mut self, choice: usize, cx: &mut Context<Self>) {
        if self.editing() {
            self.exit_text(cx);
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let ops = ppew_slides::slide_ops::slide_size_op(&doc.presentation, choice)
            .into_iter()
            .collect();
        self.edit(ops, cx);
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
            self.notify("方向はプッシュかワイプで選べます", false, cx);
            return;
        }
        let ops = ins::transition_direction_op(&doc.presentation, doc.current, dir)
            .into_iter()
            .collect();
        self.edit(ops, cx);
    }

    /// 凡例・目盛線の切り替え（右パネル）。
    pub(super) fn set_chart_options(
        &mut self,
        index: usize,
        legend: bool,
        gridlines: bool,
        cx: &mut Context<Self>,
    ) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let addr = ShapeAddr::top(doc.current, index);
        let ops = ins::chart_options_op(&doc.presentation, &addr, legend, gridlines)
            .into_iter()
            .collect();
        self.edit(ops, cx);
    }

    /// 今のスライドの画面切り替えをすべてのスライドに使う。
    pub(super) fn transition_to_all(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        match ins::transition_all_ops(&doc.presentation, doc.current) {
            Ok(ops) => {
                self.edit(ops, cx);
                self.notify("画面切り替えをすべてのスライドに使いました", false, cx);
            }
            Err(why) => self.notify(why, true, cx),
        }
    }

    /// 塗り（右パネル・コマンド検索）。
    pub(super) fn set_fill(&mut self, color: Option<usize>, cx: &mut Context<Self>) {
        self.geometry_edit(color, ins::fill_op, cx);
    }

    pub(super) fn set_line(&mut self, color: Option<usize>, cx: &mut Context<Self>) {
        self.geometry_edit(color, ins::line_op, cx);
    }

    /// 右の欄の線種。
    pub(super) fn set_dash(&mut self, dash: Dash, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let Some(index) = single(ins::panel_kind(doc.slide(), &doc.selection)) else {
            return;
        };
        let ops = ins::dash_op(&doc.presentation, doc.current, index, dash)
            .into_iter()
            .collect();
        self.edit(ops, cx);
    }

    /// 右の欄の表の見出し・縞。
    pub(super) fn set_table_style(
        &mut self,
        first_row: bool,
        band_row: bool,
        cx: &mut Context<Self>,
    ) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let PanelKind::Table(index) = ins::panel_kind(doc.slide(), &doc.selection) else {
            return;
        };
        let ops = ins::table_style_op(&doc.presentation, doc.current, index, first_row, band_row)
            .into_iter()
            .collect();
        self.edit(ops, cx);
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
                // 行・列の数が変わると範囲がずれるので、文字の編集は抜け、左上の1マスだけを覚え直す。
                if self.editing() {
                    self.exit_text(cx);
                }
                self.edit(ops, cx);
                if let Phase::Ready(doc) = &mut self.phase
                    && !matches!(action, TableAction::Fill(_) | TableAction::Merge)
                {
                    // 続けて削除しても右下に飛ばないように、同じ位置（表の大きさに収める）を残す。
                    let first = range.first;
                    doc.cells = Some((index, CellRange { first, last: first }));
                    doc.cells = table_range(doc, index).map(|r| (index, r));
                }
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
        self.show_tab(
            if field == Field::TransitionDuration {
                SideTab::Motion
            } else {
                SideTab::Format
            },
            cx,
        );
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
pub(super) fn single(kind: PanelKind) -> Option<usize> {
    match kind {
        PanelKind::Shape(i)
        | PanelKind::Text(i)
        | PanelKind::Table(i)
        | PanelKind::Chart(i)
        | PanelKind::Object(i) => Some(i),
        PanelKind::Slide | PanelKind::Multi => None,
    }
}
