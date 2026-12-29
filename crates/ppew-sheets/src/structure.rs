//! 行・列の構造の操作（挿入・削除・非表示・幅・高さ）と、見出しの境目のドラッグで幅・高さを変える決まり。
//! GPUI に依存しない。main.rs はここの名前つきの操作（`StructCmd`）をボタンに写し、マウスを渡すだけ。

use ppew_sml::{COL_WIDTH_MAX, Edit, ROW_HEIGHT_MAX};

use crate::format_panel::{Field, INSPECT_MAX_CELLS, Mixed};
use crate::grid::{Axis, CellSource, Frozen, GridState, HDR_H, HDR_W, Head};
use crate::render_format::{CELL_PAD, number_width, text_width};
use crate::sheet_view::{Book, Piece};
use crate::ui_layout::{Rect, Whole};

/// 見出しの境目とみなす幅（境目からこの px 以内）。
pub const BORDER_SLOP: f32 = 3.0;
/// ドラッグ中の目安の線の色。
const GUIDE_COLOR: u32 = 0x2F6FEB;

/// 行・列の名前つきの操作（右パネル。コマンド検索に同じ名前で登録する）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StructCmd {
    InsertCols,
    DeleteCols,
    HideCols,
    UnhideCols,
    InsertRows,
    DeleteRows,
    HideRows,
    UnhideRows,
    /// 列の幅（文字数）。
    ColWidth(f64),
    /// 行の高さ（pt）。
    RowHeight(f64),
}

impl StructCmd {
    /// 右パネルに並べるボタン（列全体・行全体を選んだときに使える）。
    pub const BUTTONS: [StructCmd; 8] = [
        StructCmd::InsertCols,
        StructCmd::DeleteCols,
        StructCmd::HideCols,
        StructCmd::UnhideCols,
        StructCmd::InsertRows,
        StructCmd::DeleteRows,
        StructCmd::HideRows,
        StructCmd::UnhideRows,
    ];

    /// 操作の名前（ボタンとコマンド検索に出す名前）。
    pub fn name(&self) -> &'static str {
        match self {
            StructCmd::InsertCols => "列を挿入",
            StructCmd::DeleteCols => "列を削除",
            StructCmd::HideCols => "列を非表示",
            StructCmd::UnhideCols => "列を再表示",
            StructCmd::InsertRows => "行を挿入",
            StructCmd::DeleteRows => "行を削除",
            StructCmd::HideRows => "行を非表示",
            StructCmd::UnhideRows => "行を再表示",
            StructCmd::ColWidth(_) => "列の幅",
            StructCmd::RowHeight(_) => "行の高さ",
        }
    }

    /// 使えるか。挿入・削除は列全体（行全体）の選択か、セルの選択（Excel と同じく、選んだ行・列の数だけ）。
    /// 非表示は見出しで選んだときだけ。全体の選択ではどれも使えない（百万行の挿入などを起こさないため）。再表示は全体の選択でも使える（見出しを押せない
    /// 非表示の A 列・1 行目を戻す。再表示は行・列を新しく作らないので軽い）。
    /// 幅は行全体・全体の選択以外、高さは列全体・全体の選択以外。
    pub fn enabled(&self, whole: Option<Whole>) -> bool {
        use StructCmd::*;
        match self {
            UnhideCols => matches!(whole, Some(Whole::Cols | Whole::All)),
            UnhideRows => matches!(whole, Some(Whole::Rows | Whole::All)),
            InsertCols | DeleteCols => matches!(whole, None | Some(Whole::Cols)),
            InsertRows | DeleteRows => matches!(whole, None | Some(Whole::Rows)),
            HideCols => whole == Some(Whole::Cols),
            HideRows => whole == Some(Whole::Rows),
            ColWidth(_) => !matches!(whole, Some(Whole::Rows | Whole::All)),
            RowHeight(_) => !matches!(whole, Some(Whole::Cols | Whole::All)),
        }
    }

    /// 選んだ範囲（0 始まり）に当てる操作。挿入は選んだ数だけ左（上）に。
    pub fn edit(&self, sheet: usize, r: &Rect) -> Edit {
        let sheet = sheet as u32;
        let n = |v: usize| i32::try_from(v + 1).unwrap_or(i32::MAX);
        let (c0, c1, r0, r1) = (n(r.c0), n(r.c1), n(r.r0), n(r.r1));
        let (cn, rn) = (c1 - c0 + 1, r1 - r0 + 1);
        let hide_c = |hidden| Edit::HideColumns {
            sheet,
            first: c0,
            last: c1,
            hidden,
        };
        let hide_r = |hidden| Edit::HideRows {
            sheet,
            first: r0,
            last: r1,
            hidden,
        };
        match *self {
            StructCmd::InsertCols => Edit::InsertColumns {
                sheet,
                at: c0,
                count: cn,
            },
            StructCmd::DeleteCols => Edit::DeleteColumns {
                sheet,
                at: c0,
                count: cn,
            },
            StructCmd::HideCols => hide_c(true),
            StructCmd::UnhideCols => hide_c(false),
            StructCmd::InsertRows => Edit::InsertRows {
                sheet,
                at: r0,
                count: rn,
            },
            StructCmd::DeleteRows => Edit::DeleteRows {
                sheet,
                at: r0,
                count: rn,
            },
            StructCmd::HideRows => hide_r(true),
            StructCmd::UnhideRows => hide_r(false),
            StructCmd::ColWidth(width) => Edit::SetColumnWidth {
                sheet,
                first: c0,
                last: c1,
                width,
            },
            StructCmd::RowHeight(height) => Edit::SetRowHeight {
                sheet,
                first: r0,
                last: r1,
                height,
            },
        }
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// 列の幅 px → 文字数（`px = width * 7 + 5` の逆。小数 2 桁）。非表示（0px）は 0。
pub fn px_to_chars(px: f32) -> f64 {
    round2(((f64::from(px) - 5.0) / 7.0).max(0.0))
}

/// 行の高さ px → pt（小数 2 桁）。
pub fn px_to_pt(px: f32) -> f64 {
    round2(f64::from(px.max(0.0)) * 72.0 / 96.0)
}

/// 入力欄に出す幅・高さ（`first..=last` が全部同じならその値、違えば None）。
pub fn size_text(a: &Axis, first: usize, last: usize, conv: fn(f32) -> f64) -> Option<String> {
    let last = last.min(a.count().checked_sub(1)?);
    let it = (first..=last)
        .take(INSPECT_MAX_CELLS)
        .map(|i| conv(a.size(i)).to_bits());
    match Mixed::of(it) {
        Mixed::Same(v) => Some(format!("{}", f64::from_bits(v))),
        Mixed::Mixed => None,
    }
}

/// 幅・高さの入力欄の文字 → 操作。空なら None。値の範囲は ppew-sml が確かめて断る。
pub fn field_cmd(field: Field, text: &str) -> Result<Option<StructCmd>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let cols = field == Field::ColWidth;
    let v: f64 = t.parse().map_err(|_| {
        if cols {
            "列の幅は数値（文字数）で入れてください".to_string()
        } else {
            "行の高さは数値（ポイント）で入れてください".to_string()
        }
    })?;
    Ok(Some(if cols {
        StructCmd::ColWidth(v)
    } else {
        StructCmd::RowHeight(v)
    }))
}

/// 見出しの境目（その列の右端・その行の下端）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Border {
    Col(usize),
    Row(usize),
}

/// 見出しの上で、列の右端（行の下端）から `BORDER_SLOP` 以内なら、その境目。座標は表の左上から。
pub fn hit_border(
    st: &GridState,
    x: f32,
    y: f32,
    src: &dyn CellSource,
    fz: Frozen,
) -> Option<Border> {
    if (0.0..HDR_H).contains(&y) && x >= HDR_W {
        edge_at(src.col_axis(), st.content_x(src, fz, x)).map(Border::Col)
    } else if (0.0..HDR_W).contains(&x) && y >= HDR_H {
        edge_at(src.row_axis(), st.content_y(src, fz, y)).map(Border::Row)
    } else {
        None
    }
}

/// 位置 `p` の近くで終わる見えている番号（非表示の 0 幅は選ばない）。
fn edge_at(a: &Axis, p: f32) -> Option<usize> {
    let i = a.at(p)?;
    if a.start(i + 1) - p <= BORDER_SLOP {
        return Some(i);
    }
    if p - a.start(i) <= BORDER_SLOP {
        return (0..i).rev().find(|&j| a.size(j) > 0.0);
    }
    None
}

/// 境目のドラッグの途中。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resize {
    pub border: Border,
    /// 押した位置（列なら x、行なら y。表の左上から）。
    start: f32,
    /// 押したときの大きさ（px）。
    size: f32,
    /// 今の大きさ（px）。
    pub now: f32,
}

impl Resize {
    /// 離したときの操作。選んだ列全体（行全体）の中の境目なら選んだ全部に、そうでなければその1つに。
    /// 0 まで縮めたら非表示（Excel と同じ）。
    pub fn edit(&self, sheet: usize, rect: &Rect, whole: Option<Whole>) -> Edit {
        let sheet = sheet as u32;
        let n = |v: usize| i32::try_from(v + 1).unwrap_or(i32::MAX);
        match self.border {
            Border::Col(i) => {
                let (first, last) =
                    if whole == Some(Whole::Cols) && (rect.c0..=rect.c1).contains(&i) {
                        (n(rect.c0), n(rect.c1))
                    } else {
                        (n(i), n(i))
                    };
                match px_to_chars(self.now) {
                    w if w <= 0.0 => Edit::HideColumns {
                        sheet,
                        first,
                        last,
                        hidden: true,
                    },
                    w => Edit::SetColumnWidth {
                        sheet,
                        first,
                        last,
                        width: w.min(COL_WIDTH_MAX),
                    },
                }
            }
            Border::Row(i) => {
                let (first, last) =
                    if whole == Some(Whole::Rows) && (rect.r0..=rect.r1).contains(&i) {
                        (n(rect.r0), n(rect.r1))
                    } else {
                        (n(i), n(i))
                    };
                match px_to_pt(self.now) {
                    h if h <= 0.0 => Edit::HideRows {
                        sheet,
                        first,
                        last,
                        hidden: true,
                    },
                    h => Edit::SetRowHeight {
                        sheet,
                        first,
                        last,
                        height: h.min(ROW_HEIGHT_MAX),
                    },
                }
            }
        }
    }
}

impl Book {
    /// 見出しの右クリック: 選んである行・列の中ならそのまま、外ならその行・列だけを選ぶ。
    pub(crate) fn right_click_head(&mut self, head: Head) {
        let r = self.sel.rect(self.state.sel);
        let kept = match head {
            Head::Row(i) => self.sel.whole == Some(Whole::Rows) && (r.r0..=r.r1).contains(&i),
            Head::Col(i) => self.sel.whole == Some(Whole::Cols) && (r.c0..=r.c1).contains(&i),
            Head::Corner => self.sel.whole == Some(Whole::All),
        };
        if !kept {
            self.click_head(head, false);
        }
    }

    /// 操作を当てる。断られたら文言をそのまま通知に出して false。当てたら全シートを描き直す
    /// （表示中を作り直し、選択は新しい大きさに収める）。
    pub(crate) fn apply_structure(&mut self, edit: Edit) -> bool {
        if !self.cells_in_reach() {
            self.notice = Some(crate::command_palette::OBJECT_SELECTED.into());
            return false;
        }
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.apply(edit) {
            Ok(a) => {
                self.note_applied(&a);
                self.changed(&a.warnings);
                true
            }
            Err(msg) => {
                self.notice = Some(msg);
                false
            }
        }
    }

    /// 行・列の操作を選んだ範囲に当てる。編集中なら先に確定する（確定できなければ当てない）。
    pub fn run_structure(&mut self, cmd: &StructCmd) -> bool {
        if self.doc.is_none() || !cmd.enabled(self.sel.whole) || !self.commit_edit() {
            return false;
        }
        let rect = self.sel.rect(self.state.sel);
        let mut edit = cmd.edit(self.active, &rect);
        // 絞り込み中の行の削除は見えている行だけ（1歩で元に戻す）。
        if *cmd == StructCmd::DeleteRows && self.has_filtered(rect.r0, rect.r1) {
            let rows: Vec<i32> = self
                .unfiltered_runs(rect.r0, rect.r1)
                .into_iter()
                .flat_map(|(a, z)| a..=z)
                .filter_map(|r| i32::try_from(r + 1).ok())
                .collect();
            if rows.is_empty() {
                return false;
            }
            edit = Edit::Clean {
                sheet: self.active as u32,
                cells: Vec::new(),
                delete_rows: rows,
            };
        }
        self.apply_structure(edit)
    }

    /// 幅・高さの入力欄に出す今の値（違う値が混ざれば None）。
    pub fn size_field_text(&self, field: Field) -> Option<String> {
        let r = self.sel.rect(self.state.sel);
        let src = self.src();
        match field {
            Field::ColWidth => size_text(src.col_axis(), r.c0, r.c1, px_to_chars),
            _ => size_text(src.row_axis(), r.r0, r.r1, px_to_pt),
        }
    }

    /// 見出しの境目を押した（`x`・`y` は表の左上から）: ドラッグを始める。始めたら true。
    /// 編集できない本・境目でないところでは何もしない。編集中なら先に確定する。
    pub fn begin_resize(&mut self, x: f32, y: f32) -> bool {
        if self.doc.is_none() || self.reader {
            return false;
        }
        let Some(border) = hit_border(&self.state, x, y, self.src(), self.panes()) else {
            return false;
        };
        let active = self.active;
        if !self.commit_edit() || self.active != active {
            return false;
        }
        let src = self.src();
        let (start, size) = match border {
            Border::Col(i) => (x, src.col_axis().size(i)),
            Border::Row(i) => (y, src.row_axis().size(i)),
        };
        self.resize = Some(Resize {
            border,
            start,
            size,
            now: size,
        });
        true
    }

    /// 列の境目のダブルクリック: 中身が全部見える幅にする（1歩の操作）。境目でなければ false。
    pub fn autofit_column(&mut self, x: f32, y: f32) -> bool {
        if !self.begin_resize(x, y) {
            return false;
        }
        let Some(mut r) = self.resize.take() else {
            return false;
        };
        let Border::Col(col) = r.border else {
            return true;
        };
        let src = self.src();
        let need = (0..src.used().0)
            .filter(|&row| src.merge_at(row, col).is_none() && !src.style(row, col).wrap)
            .map(|row| {
                let text = src.value(row, col);
                let size = src.style(row, col).size.unwrap_or(12.0);
                if src.number(row, col).is_some() {
                    number_width(&text, size)
                } else {
                    text_width(&text, size)
                }
            })
            .fold(0.0, f32::max);
        if need > 0.0 {
            // px と文字数の換算の端数で切れないように少し足す。
            r.now = need + CELL_PAD + 2.0;
            let rect = self.sel.rect(self.state.sel);
            self.apply_structure(r.edit(self.active, &rect, None));
        }
        true
    }

    /// ドラッグ中: 大きさを動かす（当てるのは離したとき）。動いたら true。
    pub fn drag_resize(&mut self, x: f32, y: f32) -> bool {
        let Some(r) = &mut self.resize else {
            return false;
        };
        let p = match r.border {
            Border::Col(_) => x,
            Border::Row(_) => y,
        };
        let now = (r.size + p - r.start).max(0.0);
        let moved = now != r.now;
        r.now = now;
        moved
    }

    /// 離した: 大きさが変わっていれば1歩の操作で当てる。当てたら true。
    pub fn end_resize(&mut self) -> bool {
        let Some(r) = self.resize.take() else {
            return false;
        };
        if r.now == r.size {
            return false;
        }
        let edit = r.edit(self.active, &self.sel.rect(self.state.sel), self.sel.whole);
        self.apply_structure(edit)
    }

    /// ドラッグ中の目安の線（表の左上から。列なら縦線、行なら横線）。
    pub fn resize_guide(&self, view: (f32, f32)) -> Option<Piece> {
        let r = self.resize?;
        let (src, fz) = (self.src(), self.panes());
        Some(match r.border {
            Border::Col(i) => Piece {
                x: self.state.col_x(src, fz, i) + r.now - 1.0,
                y: 0.0,
                w: 2.0,
                h: view.1,
                color: GUIDE_COLOR,
            },
            Border::Row(i) => Piece {
                x: 0.0,
                y: self.state.row_y(src, fz, i) + r.now - 1.0,
                w: view.0,
                h: 2.0,
                color: GUIDE_COLOR,
            },
        })
    }
}

#[cfg(test)]
mod structure_edit {
    use super::*;
    use crate::sheet_view::load;
    use crate::ui_layout::{LAST_COLS, LAST_ROWS, Selection};
    use ppew_ui::line_input::LineInput;
    use std::path::Path;

    fn book() -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) = load(&dir.join("../../tests/fixtures/calc_basic.xlsx"))
            .unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        Book::from_parts(sheets, &w, f, prints, Some(doc)).unwrap_or_else(|| panic!("開けるはず"))
    }

    fn put(b: &mut Book, at: (usize, usize), text: &str) {
        b.sel.collapse();
        b.state.sel = at;
        b.type_text(None, text);
        assert!(b.commit_edit());
    }

    fn undo(b: &mut Book) {
        b.undo_redo(false, (800.0, 600.0));
    }

    fn rect(r0: usize, c0: usize, r1: usize, c1: usize) -> Rect {
        Rect { r0, c0, r1, c1 }
    }

    #[test]
    fn structure_edit_enabled_by_selection() {
        use StructCmd::*;
        for (w, cols, rows, width, height) in [
            (None, false, false, true, true),
            (Some(Whole::Cols), true, false, true, false),
            (Some(Whole::Rows), false, true, false, true),
            (Some(Whole::All), false, false, false, false),
        ] {
            for c in [InsertCols, DeleteCols] {
                assert_eq!(c.enabled(w), cols || w.is_none(), "{w:?} {c:?}");
            }
            for c in [InsertRows, DeleteRows] {
                assert_eq!(c.enabled(w), rows || w.is_none(), "{w:?} {c:?}");
            }
            assert_eq!(HideCols.enabled(w), cols, "{w:?}");
            assert_eq!(HideRows.enabled(w), rows, "{w:?}");
            let all = w == Some(Whole::All);
            assert_eq!(UnhideCols.enabled(w), cols || all, "{w:?}");
            assert_eq!(UnhideRows.enabled(w), rows || all, "{w:?}");
            assert_eq!(ColWidth(1.0).enabled(w), width);
            assert_eq!(RowHeight(1.0).enabled(w), height);
        }
    }

    #[test]
    fn structure_edit_builds_one_based_edits() {
        let cols = rect(0, 2, LAST_ROWS - 1, 3);
        let rows = rect(4, 0, 6, LAST_COLS - 1);
        assert_eq!(
            StructCmd::InsertCols.edit(1, &cols),
            Edit::InsertColumns {
                sheet: 1,
                at: 3,
                count: 2
            }
        );
        assert_eq!(
            StructCmd::DeleteCols.edit(0, &cols),
            Edit::DeleteColumns {
                sheet: 0,
                at: 3,
                count: 2
            }
        );
        assert_eq!(
            StructCmd::HideCols.edit(0, &cols),
            Edit::HideColumns {
                sheet: 0,
                first: 3,
                last: 4,
                hidden: true
            }
        );
        assert_eq!(
            StructCmd::UnhideCols.edit(0, &cols),
            Edit::HideColumns {
                sheet: 0,
                first: 3,
                last: 4,
                hidden: false
            }
        );
        assert_eq!(
            StructCmd::InsertRows.edit(0, &rows),
            Edit::InsertRows {
                sheet: 0,
                at: 5,
                count: 3
            }
        );
        assert_eq!(
            StructCmd::DeleteRows.edit(0, &rows),
            Edit::DeleteRows {
                sheet: 0,
                at: 5,
                count: 3
            }
        );
        assert_eq!(
            StructCmd::HideRows.edit(0, &rows),
            Edit::HideRows {
                sheet: 0,
                first: 5,
                last: 7,
                hidden: true
            }
        );
        assert_eq!(
            StructCmd::UnhideRows.edit(0, &rows),
            Edit::HideRows {
                sheet: 0,
                first: 5,
                last: 7,
                hidden: false
            }
        );
        assert_eq!(
            StructCmd::ColWidth(12.5).edit(0, &cols),
            Edit::SetColumnWidth {
                sheet: 0,
                first: 3,
                last: 4,
                width: 12.5
            }
        );
        assert_eq!(
            StructCmd::RowHeight(30.0).edit(0, &rows),
            Edit::SetRowHeight {
                sheet: 0,
                first: 5,
                last: 7,
                height: 30.0
            }
        );
        assert_eq!(StructCmd::DeleteRows.name(), "行を削除");
        assert_eq!(StructCmd::ColWidth(1.0).name(), "列の幅");
    }

    #[test]
    fn structure_edit_unit_conversions_and_field() {
        assert_eq!(px_to_chars(64.0), 8.43);
        assert_eq!(px_to_chars(145.0), 20.0);
        assert_eq!(px_to_chars(0.0), 0.0);
        assert_eq!(px_to_pt(20.0), 15.0);
        assert_eq!(px_to_pt(40.0), 30.0);
        assert_eq!(px_to_pt(-1.0), 0.0);
        assert_eq!(field_cmd(Field::ColWidth, " "), Ok(None));
        assert_eq!(
            field_cmd(Field::ColWidth, " 12.5 "),
            Ok(Some(StructCmd::ColWidth(12.5)))
        );
        assert_eq!(
            field_cmd(Field::RowHeight, "30"),
            Ok(Some(StructCmd::RowHeight(30.0)))
        );
        assert!(field_cmd(Field::ColWidth, "abc").is_err_and(|m| m.contains("列の幅")));
        assert!(field_cmd(Field::RowHeight, "abc").is_err_and(|m| m.contains("行の高さ")));
        let a = Axis::new(4, 64.0, &[(2, 145.0)]);
        assert_eq!(size_text(&a, 0, 1, px_to_chars), Some("8.43".into()));
        assert_eq!(size_text(&a, 1, 2, px_to_chars), None);
        // 表の外は表の端で切る
        assert_eq!(size_text(&a, 3, 99, px_to_chars), Some("8.43".into()));
    }

    #[test]
    fn structure_edit_hit_border_slop() {
        let b = book();
        let (st, src) = (GridState::new(), b.src());
        let edge1 = HDR_W + src.col_axis().start(2); // 列 B（1）の右端
        assert_eq!(
            hit_border(&st, edge1, 5.0, src, (0, 0)),
            Some(Border::Col(1))
        );
        assert_eq!(
            hit_border(&st, edge1 - BORDER_SLOP, 5.0, src, (0, 0)),
            Some(Border::Col(1))
        );
        assert_eq!(
            hit_border(&st, edge1 + BORDER_SLOP, 5.0, src, (0, 0)),
            Some(Border::Col(1))
        );
        assert_eq!(
            hit_border(&st, edge1 - BORDER_SLOP - 1.0, 5.0, src, (0, 0)),
            None
        );
        assert_eq!(
            hit_border(&st, edge1 + BORDER_SLOP + 1.0, 5.0, src, (0, 0)),
            None
        );
        // 最初の列の左端は境目でない
        assert_eq!(hit_border(&st, HDR_W, 5.0, src, (0, 0)), None);
        // 表の中・角は境目でない
        assert_eq!(hit_border(&st, edge1, HDR_H + 5.0, src, (0, 0)), None);
        let row2 = HDR_H + src.row_axis().start(3);
        assert_eq!(
            hit_border(&st, 5.0, row2, src, (0, 0)),
            Some(Border::Row(2))
        );
        assert_eq!(
            hit_border(&st, 5.0, row2 + BORDER_SLOP, src, (0, 0)),
            Some(Border::Row(2))
        );
        assert_eq!(
            hit_border(&st, 5.0, row2 + BORDER_SLOP + 1.0, src, (0, 0)),
            None
        );
        // 非表示の列（幅 0）の境目は、その左の見えている列
        let a = Axis::new(5, 64.0, &[(2, 0.0)]);
        assert_eq!(edge_at(&a, 128.0 + 1.0), Some(1));
        assert_eq!(edge_at(&a, 128.0 - 1.0), Some(1));
    }

    #[test]
    fn structure_edit_insert_delete_columns_and_undo() {
        let mut b = book();
        put(&mut b, (0, 1), "mark");
        b.click_head(Head::Col(0), false);
        b.click_head(Head::Col(1), true); // A:B の 2 列
        assert!(b.run_structure(&StructCmd::InsertCols));
        assert_eq!(b.src().value(0, 3), "mark");
        assert_eq!(b.src().value(0, 1), "");
        undo(&mut b);
        assert_eq!(b.src().value(0, 1), "mark");
        // 削除
        b.click_head(Head::Col(0), false);
        assert!(b.run_structure(&StructCmd::DeleteCols));
        assert_eq!(b.src().value(0, 0), "mark");
        // 行全体の選択では使えない。セルの選択なら、選んだ列の数だけ入る
        b.sel.whole = Some(Whole::Rows);
        assert!(!b.run_structure(&StructCmd::InsertCols));
        b.sel.collapse();
        assert!(b.run_structure(&StructCmd::InsertCols));
    }

    #[test]
    fn double_click_on_a_border_fits_the_column() {
        let mut b = crate::sheet_view::new_book().unwrap_or_else(|| panic!("作れるはず"));
        put(&mut b, (0, 0), "とても長い見出しの文字が入っている列です");
        let x = HDR_W + b.src().col_axis().size(0);
        assert!(b.autofit_column(x, HDR_H / 2.0));
        assert!(b.src().col_axis().size(0) > 200.0);
        undo(&mut b);
        assert_eq!(b.src().col_axis().size(0), 64.0);
    }

    #[test]
    fn right_click_on_a_header_selects_it_but_keeps_a_wider_selection() {
        let mut b = book();
        b.right_click_head(Head::Row(1));
        assert_eq!(b.sel.whole, Some(Whole::Rows));
        b.click_head(Head::Row(3), true);
        b.right_click_head(Head::Row(2));
        assert_eq!(b.sel.rect(b.state.sel).r1, 3);
        b.right_click_head(Head::Col(1));
        assert_eq!(b.sel.whole, Some(Whole::Cols));
    }

    #[test]
    fn structure_edit_insert_rows_hide_unhide() {
        let mut b = book();
        put(&mut b, (2, 0), "mark");
        b.click_head(Head::Row(1), false);
        b.click_head(Head::Row(2), true); // 行 2〜3
        assert!(b.run_structure(&StructCmd::InsertRows));
        assert_eq!(b.src().value(4, 0), "mark");
        assert!(b.run_structure(&StructCmd::HideRows));
        assert_eq!(b.src().row_axis().size(1), 0.0);
        assert_eq!(b.src().row_axis().size(2), 0.0);
        assert!(b.run_structure(&StructCmd::UnhideRows));
        assert_eq!(b.src().row_axis().size(1), 20.0);
        // 列も
        b.click_head(Head::Col(3), false);
        assert!(b.run_structure(&StructCmd::HideCols));
        assert_eq!(b.src().col_axis().size(3), 0.0);
        undo(&mut b);
        assert_eq!(b.src().col_axis().size(3), 64.0);
    }

    #[test]
    fn structure_edit_unhide_first_column_and_row_from_corner() {
        let mut b = book();
        b.click_head(Head::Col(0), false);
        assert!(b.run_structure(&StructCmd::HideCols));
        b.click_head(Head::Row(0), false);
        assert!(b.run_structure(&StructCmd::HideRows));
        assert_eq!(b.src().col_axis().size(0), 0.0);
        assert_eq!(b.src().row_axis().size(0), 0.0);
        // 見出しを押せないので、角で全体を選んで再表示する
        b.click_head(Head::Corner, false);
        assert!(!b.run_structure(&StructCmd::HideRows));
        let t = std::time::Instant::now();
        assert!(b.run_structure(&StructCmd::UnhideCols));
        assert!(b.run_structure(&StructCmd::UnhideRows));
        assert!(t.elapsed().as_secs() < 5);
        assert_eq!(b.src().col_axis().size(0), 64.0);
        assert_eq!(b.src().row_axis().size(0), 20.0);
        undo(&mut b);
        assert_eq!(b.src().row_axis().size(0), 0.0);
        assert_eq!(b.src().col_axis().size(0), 64.0);
    }

    #[test]
    fn structure_edit_width_field_and_refusal() {
        let mut b = book();
        b.click_head(Head::Col(2), false);
        assert!(!b.field_enabled(Field::RowHeight));
        b.open_field(Field::RowHeight);
        assert_eq!(b.field, None);
        b.open_field(Field::ColWidth);
        let f = b.field.as_mut().unwrap();
        assert_eq!(f.orig, "8.43");
        f.input = LineInput::new("20".to_string());
        b.commit_field();
        assert_eq!(b.field, None);
        assert_eq!(b.src().col_axis().size(2), 145.0);
        undo(&mut b);
        assert_eq!(b.src().col_axis().size(2), 64.0);
        // 範囲外は ppew-sml の文言そのままで断る（欄は開いたまま）
        b.open_field(Field::ColWidth);
        b.field.as_mut().unwrap().input = LineInput::new("300".to_string());
        b.commit_field();
        assert!(b.field.is_some());
        assert_eq!(
            b.notice,
            Some(format!(
                "列の幅は 0 より大きく {COL_WIDTH_MAX} 以下にしてください"
            ))
        );
        // 行の高さ
        b.field = None;
        b.click_head(Head::Row(4), false);
        b.open_field(Field::RowHeight);
        assert_eq!(b.field.as_ref().map(|f| f.orig.as_str()), Some("15"));
        b.field.as_mut().unwrap().input = LineInput::new("30".to_string());
        b.commit_field();
        assert_eq!(b.src().row_axis().size(4), 40.0);
    }

    #[test]
    fn structure_edit_drag_border_is_one_step() {
        let mut b = book();
        let edge = HDR_W + b.src().col_axis().start(2);
        // 動かさずに離せば何もしない
        assert!(b.begin_resize(edge, 5.0));
        assert!(!b.drag_resize(edge, 300.0), "列は x だけ見る");
        assert!(!b.end_resize());
        assert_eq!(b.resize, None);
        // 36px 広げる
        assert!(b.begin_resize(edge, 5.0));
        assert!(b.drag_resize(edge + 10.0, 5.0));
        let g = b.resize_guide((800.0, 600.0)).unwrap();
        assert_eq!((g.x, g.h), (edge + 10.0 - 1.0, 600.0));
        b.drag_resize(edge + 36.0, 5.0);
        assert!(b.end_resize());
        assert_eq!(b.src().col_axis().size(1), 100.0);
        assert_eq!(b.resize_guide((800.0, 600.0)), None);
        undo(&mut b);
        assert_eq!(b.src().col_axis().size(1), 64.0);
        // 0 まで縮めれば非表示
        assert!(b.begin_resize(edge, 5.0));
        b.drag_resize(edge - 200.0, 5.0);
        assert!(b.end_resize());
        assert_eq!(b.src().col_axis().size(1), 0.0);
        // 行: 選んだ行全体の中の境目なら全部
        b.click_head(Head::Row(3), false);
        b.click_head(Head::Row(5), true);
        let y = HDR_H + b.src().row_axis().start(5);
        assert!(b.begin_resize(5.0, y));
        b.drag_resize(5.0, y + 20.0);
        assert!(b.end_resize());
        for r in 3..=5 {
            assert_eq!(b.src().row_axis().size(r), 40.0);
        }
        assert_eq!(b.src().row_axis().size(6), 20.0);
    }

    #[test]
    fn structure_edit_resize_edit_ranges() {
        let r = Resize {
            border: Border::Col(4),
            start: 0.0,
            size: 64.0,
            now: 5.0,
        };
        let sel = rect(0, 2, LAST_ROWS - 1, 5);
        // 選んだ列の中: 全部を非表示（5px は 0 文字）
        assert_eq!(
            r.edit(0, &sel, Some(Whole::Cols)),
            Edit::HideColumns {
                sheet: 0,
                first: 3,
                last: 6,
                hidden: true
            }
        );
        // 列全体でない選択・選択の外は 1 列だけ。上限で頭打ち
        let big = Resize { now: 99_999.0, ..r };
        assert_eq!(
            big.edit(0, &rect(0, 0, 0, 0), None),
            Edit::SetColumnWidth {
                sheet: 0,
                first: 5,
                last: 5,
                width: COL_WIDTH_MAX
            }
        );
        let tall = Resize {
            border: Border::Row(1),
            now: 99_999.0,
            ..r
        };
        assert_eq!(
            tall.edit(0, &sel, Some(Whole::Cols)),
            Edit::SetRowHeight {
                sheet: 0,
                first: 2,
                last: 2,
                height: ROW_HEIGHT_MAX
            }
        );
    }

    #[test]
    fn structure_edit_selection_clamped_after_shrink() {
        let mut s = Selection::default();
        s.start_drag((50, 40));
        s.whole = Some(Whole::Cols);
        s.clamp(10, 20);
        assert_eq!(s.rect((0, 0)), rect(0, 0, LAST_ROWS - 1, 19));
        // 表に収まっていれば動かさない
        let mut t = Selection::default();
        t.start_drag((3, 4));
        t.clamp(10, 20);
        assert_eq!(t.rect((3, 4)), rect(3, 4, 3, 4));
    }
}
