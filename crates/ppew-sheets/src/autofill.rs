//! オートフィル（PLAN sheets M3-T05、AC-014）の画面側の決まり。
//!
//! - 選択範囲の右下につまみ（フィルハンドル）を出す。編集中・右パネルの入力中・デモの本（計算のモデルが無い）・
//!   列全体や行全体の選択では出さない。
//! - つまみのドラッグ: 範囲の外へ出た量（px）の大きい1方向へ伸ばす。範囲の内側へ戻すと左上をそのままに縮め、
//!   離したときに外れたセルを消す（Excel と同じ）。当てるのは離したとき（`Edit::AutoFill`）。
//! - ⌘D・⌘R（Windows は Ctrl）: 下・右へコピー（`Edit::fill_down`・`fill_right`）。
//! - 断られたら ppew-sml の文言をそのまま通知に出す。埋めたら埋めた範囲を選ぶ。

use ppew_sml::Edit;

use crate::grid::{Axis, HDR_H, HDR_W};
use crate::sheet_view::{Book, Piece};
use crate::theme;
use crate::ui_layout::Rect;

/// つまみの一辺（px）。
pub const HANDLE: f32 = 6.0;
/// つまみの当たり判定（中心からの距離、px。小さいつまみを掴みやすく）。
pub const HANDLE_SLOP: f32 = 5.0;

/// つまみのドラッグの途中。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FillDrag {
    pub from: Rect,
    /// 離したときに埋める範囲の全体（`from` を1方向へ伸ばすか、左上をそのままに縮める）。
    pub to: Rect,
}

/// 軸の上の位置 `p`（表の左上からの px）のセル。表の外は端のセルに収める。
fn at_clamped(a: &Axis, p: f32) -> usize {
    let last = a.count().saturating_sub(1);
    if p < 0.0 { 0 } else { a.at(p).unwrap_or(last) }
}

/// 範囲 `[lo, hi)`（px）から `p` がどれだけ外へ出ているか（中なら None、先は 0 以上、手前は負）。
fn overshoot(p: f32, lo: f32, hi: f32) -> Option<f32> {
    if p >= hi {
        Some(p - hi)
    } else if p < lo {
        Some(p - lo)
    } else {
        None
    }
}

/// つまみをドラッグした先（表の中の px、スクロール込み）→ 埋める範囲の全体。
/// 外へ出た量の大きい方向へ伸ばす（同じなら縦）。中なら指したセルまで左上をそのままに縮める
/// （残す行数と列数のうち、減る px の大きい方だけ）。
pub fn fill_target(from: Rect, (px, py): (f32, f32), ca: &Axis, ra: &Axis) -> Rect {
    let (top, bottom) = (ra.start(from.r0), ra.start(from.r1) + ra.size(from.r1));
    let (left, right) = (ca.start(from.c0), ca.start(from.c1) + ca.size(from.c1));
    let (dy, dx) = (overshoot(py, top, bottom), overshoot(px, left, right));
    let (r, c) = (at_clamped(ra, py), at_clamped(ca, px));
    let mut to = from;
    let (ay, ax) = (dy.map_or(0.0, f32::abs), dx.map_or(0.0, f32::abs));
    if dy.is_none() && dx.is_none() {
        // 内側: 縮める
        if bottom - py >= right - px {
            to.r1 = r.clamp(from.r0, from.r1);
        } else {
            to.c1 = c.clamp(from.c0, from.c1);
        }
    } else if dy.is_some() && ay >= ax {
        if dy >= Some(0.0) {
            to.r1 = r.max(from.r1);
        } else {
            to.r0 = r.min(from.r0);
        }
    } else if dx >= Some(0.0) {
        to.c1 = c.max(from.c1);
    } else {
        to.c0 = c.min(from.c0);
    }
    to
}

impl Book {
    /// つまみを出すか（編集中・右パネルの入力中・デモの本・列全体や行全体の選択では出さない）。
    fn fill_allowed(&self) -> bool {
        self.doc.is_some()
            && !self.reader
            && self.cells_in_reach()
            && self.edit.is_none()
            && self.field.is_none()
            && self.sel.whole.is_none()
    }

    /// つまみの四角（表の左上から）。出さないとき・選択の右下が見えていないときは None。
    pub fn fill_handle(&self, view: (f32, f32)) -> Option<Piece> {
        if !self.fill_allowed() {
            return None;
        }
        let r = self.sel.rect(self.state.sel);
        let b = self.range_box((r.r0, r.c0, r.r1, r.c1), 0, view)?;
        let (x, y) = (b.x + b.w, b.y + b.h);
        if x < HDR_W || y < HDR_H || x > view.0 || y > view.1 {
            return None;
        }
        Some(Piece {
            x: x - HANDLE / 2.0,
            y: y - HANDLE / 2.0,
            w: HANDLE,
            h: HANDLE,
            color: theme::FILL_HANDLE,
        })
    }

    /// 押した（`x`・`y` は表の左上から）: つまみの上ならドラッグを始めて true。
    pub fn begin_fill(&mut self, x: f32, y: f32, view: (f32, f32)) -> bool {
        let Some(h) = self.fill_handle(view) else {
            return false;
        };
        let (cx, cy) = (h.x + HANDLE / 2.0, h.y + HANDLE / 2.0);
        if (x - cx).abs() > HANDLE_SLOP || (y - cy).abs() > HANDLE_SLOP {
            return false;
        }
        let from = self.sel.rect(self.state.sel);
        self.fill = Some(FillDrag { from, to: from });
        true
    }

    /// つまみのダブルクリック: 隣の列（左、無ければ右）の続きの終わりまで下へ埋める。
    /// つまみの上なら true（埋めるものが無くても、セルの編集は始めない）。
    pub fn fill_to_data(&mut self, x: f32, y: f32, view: (f32, f32)) -> bool {
        if !self.begin_fill(x, y, view) {
            return false;
        }
        let Some(mut f) = self.fill else {
            return true;
        };
        let src = self.src();
        let filled = |r: usize, c: usize| c < src.cols() && !src.input(r, c).is_empty();
        let beside = [f.from.c0.checked_sub(1), Some(f.from.c1 + 1)]
            .into_iter()
            .flatten()
            .find(|&c| filled(f.from.r1 + 1, c));
        if let Some(beside) = beside {
            // 埋める先に中身があれば、その手前で止める。
            f.to.r1 = (f.from.r1 + 1..src.rows())
                .take_while(|&r| {
                    filled(r, beside) && !(f.from.c0..=f.from.c1).any(|c| filled(r, c))
                })
                .last()
                .unwrap_or(f.from.r1);
        }
        self.fill = Some(f);
        self.end_fill();
        true
    }

    /// ドラッグ中（`x`・`y` は表の左上から）: 埋める範囲を動かす。変わったら true。
    pub fn drag_fill(&mut self, x: f32, y: f32) -> bool {
        let (src, fz) = (self.src(), self.panes());
        let p = (
            self.state.content_x(src, fz, x),
            self.state.content_y(src, fz, y),
        );
        let Some(f) = self.fill else {
            return false;
        };
        let to = fill_target(f.from, p, src.col_axis(), src.row_axis());
        self.fill = Some(FillDrag { to, ..f });
        to != f.to
    }

    /// 離した: 範囲が変わっていれば1歩の操作で埋め、埋めた範囲を選ぶ。埋めたら true。
    pub fn end_fill(&mut self) -> bool {
        let Some(f) = self.fill.take() else {
            return false;
        };
        if f.from == f.to {
            return false;
        }
        // 縮める（消す）ときも、隠れた行にはかけない
        if self.has_filtered(f.from.r0.min(f.to.r0), f.from.r1.max(f.to.r1)) {
            self.notice = Some(crate::clipboard::INTO_FILTERED.into());
            return false;
        }
        if self.in_pivot(self.active, &f.to) || self.in_pivot(self.active, &f.from) {
            self.notice = Some(crate::pivot_ui::INTO_PIVOT.into());
            return false;
        }
        let edit = Edit::AutoFill {
            sheet: self.active as u32,
            from: crate::clipboard::cell_range(&f.from),
            to: crate::clipboard::cell_range(&f.to),
        };
        if !self.apply_fill(edit) {
            return false;
        }
        self.sel.collapse();
        self.state.sel = (f.to.r0, f.to.c0);
        self.sel.extend_from((f.to.r1, f.to.c1));
        true
    }

    /// ⌘D（`down`）・⌘R: 選んだ範囲の先頭の行（列）を残りへ写す。1行（1列）なら上（左）を写す。
    pub fn fill_copy(&mut self, down: bool) -> bool {
        if !self.fill_allowed() {
            return false;
        }
        let rect = self.sel.rect(self.state.sel);
        if self.has_filtered(rect.r0, rect.r1) {
            self.notice = Some(crate::clipboard::INTO_FILTERED.into());
            return false;
        }
        if self.in_pivot(self.active, &rect) {
            self.notice = Some(crate::pivot_ui::INTO_PIVOT.into());
            return false;
        }
        let range = crate::clipboard::cell_range(&rect);
        let sheet = self.active as u32;
        let edit = if down {
            Edit::fill_down(sheet, range)
        } else {
            Edit::fill_right(sheet, range)
        };
        self.apply_fill(edit)
    }

    /// 当てる。断られたら文言をそのまま通知に出して false。書式も写るので全シートを描き直す。
    fn apply_fill(&mut self, edit: Edit) -> bool {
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

    /// ドラッグ中の埋める範囲の枠（表の左上から。見えていなければ None）。
    pub fn fill_box(&self, view: (f32, f32)) -> Option<Piece> {
        let t = self.fill?.to;
        self.range_box((t.r0, t.c0, t.r1, t.c1), theme::FILL_MARK, view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{COL_W, CellSource, DemoSource, ROW_H};
    use crate::sheet_view::{CellKey, cell_key, load};
    use crate::ui_layout::Whole;
    use ppew_sml::CellRange;
    use std::path::Path;

    const VP: (f32, f32) = (HDR_W + 640.0, HDR_H + 400.0);

    fn book() -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) = load(&dir.join("../../tests/fixtures/calc_basic.xlsx"))
            .unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        let mut b = Book::from_parts(sheets, &w, f, prints, Some(doc))
            .unwrap_or_else(|| panic!("開けるはず"));
        b.notice = None;
        b
    }

    fn select(b: &mut Book, a: (usize, usize), z: (usize, usize)) {
        b.sel.collapse();
        b.state.sel = a;
        if a != z {
            b.sel.extend_from(a);
            b.state.sel = z;
        }
    }

    fn put(b: &mut Book, at: (usize, usize), text: &str) {
        select(b, at, at);
        b.type_text(None, text);
        assert!(b.commit_edit());
    }

    fn input(b: &Book, r: usize, c: usize) -> String {
        b.src().input(r, c)
    }

    /// 空いた列（calc_basic の使用範囲より右）。
    fn blank_col(b: &Book) -> usize {
        b.src().used().1 + 2
    }

    /// セル (r, c) の中心（表の左上から。スクロールなし）。
    fn center(b: &Book, r: usize, c: usize) -> (f32, f32) {
        let s = b.src();
        (
            HDR_W + s.col_axis().start(c) + s.col_axis().size(c) / 2.0,
            HDR_H + s.row_axis().start(r) + s.row_axis().size(r) / 2.0,
        )
    }

    /// つまみを掴んで (r, c) のセルの中心まで動かして離す。
    fn drag_to(b: &mut Book, r: usize, c: usize) -> bool {
        let h = b
            .fill_handle(VP)
            .unwrap_or_else(|| panic!("つまみが出るはず"));
        assert!(b.begin_fill(h.x + HANDLE / 2.0, h.y + HANDLE / 2.0, VP));
        let (x, y) = center(b, r, c);
        b.drag_fill(x, y);
        b.end_fill()
    }

    fn rect(r0: usize, c0: usize, r1: usize, c1: usize) -> Rect {
        Rect { r0, c0, r1, c1 }
    }

    fn demo_axes() -> (Axis, Axis) {
        let s = DemoSource::new(50, 20);
        (s.col_axis().clone(), s.row_axis().clone())
    }

    #[test]
    fn autofill_target_picks_larger_direction() {
        let (ca, ra) = demo_axes();
        let from = rect(2, 2, 3, 3); // 縦 40..80・横 128..256
        let t = |p| fill_target(from, p, &ca, &ra);
        // 下へ 3 行・右へ少し: 下
        assert_eq!(t((260.0, 150.0)), rect(2, 2, 7, 3));
        // 右へ大きく・下へ少し: 右
        assert_eq!(t((450.0, 85.0)), rect(2, 2, 3, 7));
        // 上・左
        assert_eq!(t((200.0, 5.0)), rect(0, 2, 3, 3));
        assert_eq!(t((10.0, 60.0)), rect(2, 0, 3, 3));
        // 同じ量なら縦
        assert_eq!(t((256.0 + 30.0, 80.0 + 30.0)), rect(2, 2, 5, 3));
        // ちょうど下端は外（次の行）、1px 手前は中
        assert_eq!(t((200.0, 80.0)), rect(2, 2, 4, 3));
        assert_eq!(t((255.0, 79.0)), from);
    }

    #[test]
    fn autofill_target_shrinks_inside_and_clamps() {
        let (ca, ra) = demo_axes();
        let from = rect(2, 2, 5, 4); // 縦 40..120・横 128..320
        let t = |p| fill_target(from, p, &ca, &ra);
        // 上へ戻す（下端から遠い）: 行を縮める
        assert_eq!(t((300.0, 50.0)), rect(2, 2, 2, 4));
        // 左へ戻す（右端から遠い）: 列を縮める
        assert_eq!(t((130.0, 110.0)), rect(2, 2, 5, 2));
        // 右下のセルのまま: 変えない
        assert_eq!(t((310.0, 110.0)), from);
        // 表の外（下）: 最後の行で止まる
        assert_eq!(t((300.0, 1e7)).r1, ra.count() - 1);
        assert_eq!(t((1e7, 100.0)).c1, ca.count() - 1);
        assert_eq!(ROW_H, 20.0);
        assert_eq!(COL_W, 64.0);
    }

    #[test]
    fn autofill_overshoot_edges() {
        assert_eq!(overshoot(10.0, 10.0, 20.0), None);
        assert_eq!(overshoot(19.9, 10.0, 20.0), None);
        assert_eq!(overshoot(20.0, 10.0, 20.0), Some(0.0));
        assert_eq!(overshoot(25.0, 10.0, 20.0), Some(5.0));
        assert_eq!(overshoot(4.0, 10.0, 20.0), Some(-6.0));
        let (ca, _) = demo_axes();
        assert_eq!(at_clamped(&ca, -5.0), 0);
        assert_eq!(at_clamped(&ca, 1e9), ca.count() - 1);
        assert_eq!(at_clamped(&ca, 70.0), 1);
    }

    #[test]
    fn autofill_double_click_fills_down_beside_data() {
        let mut b = book();
        let c = blank_col(&b);
        for (r, t) in ["a", "b", "c", "d"].into_iter().enumerate() {
            put(&mut b, (r, c), t);
        }
        put(&mut b, (0, c + 1), "=1+1");
        put(&mut b, (3, c + 1), "止");
        select(&mut b, (0, c + 1), (0, c + 1));
        let h = b.fill_handle(VP).unwrap_or_else(|| panic!("出るはず"));
        let (x, y) = (h.x + HANDLE / 2.0, h.y + HANDLE / 2.0);
        assert!(!b.fill_to_data(x + 40.0, y, VP));
        assert!(b.fill_to_data(x, y, VP));
        assert_eq!(input(&b, 2, c + 1), "=1+1");
        assert_eq!(input(&b, 3, c + 1), "止");
        assert!(b.fill.is_none());
    }

    #[test]
    fn autofill_handle_position_and_hit() {
        let mut b = book();
        select(&mut b, (1, 1), (2, 2));
        let s = b.src();
        let x = HDR_W + s.col_axis().start(3);
        let y = HDR_H + s.row_axis().start(3);
        let h = b.fill_handle(VP).unwrap_or_else(|| panic!("出るはず"));
        assert_eq!((h.x, h.y, h.w, h.h), (x - 3.0, y - 3.0, HANDLE, HANDLE));
        assert_eq!(h.color, theme::FILL_HANDLE);
        // 当たり: ちょうど HANDLE_SLOP は当たり、それを超えると外れ
        assert!(!b.begin_fill(x + HANDLE_SLOP + 0.5, y, VP));
        assert!(!b.begin_fill(x, y - HANDLE_SLOP - 0.5, VP));
        assert!(b.fill.is_none());
        assert!(b.begin_fill(x - HANDLE_SLOP, y + HANDLE_SLOP, VP));
        assert_eq!(
            b.fill,
            Some(FillDrag {
                from: rect(1, 1, 2, 2),
                to: rect(1, 1, 2, 2)
            })
        );
        // 動かさずに離す: 何もしない
        assert!(!b.end_fill());
        assert!(b.fill.is_none());
    }

    #[test]
    fn autofill_handle_hidden_when_not_usable() {
        let mut b = book();
        select(&mut b, (0, 0), (0, 0));
        assert!(b.fill_handle(VP).is_some());
        // 右下が見えない（スクロールで上へ流れた）
        b.state.scroll = (0.0, 500.0);
        assert!(b.fill_handle(VP).is_none());
        b.state.scroll = (0.0, 0.0);
        // 表の領域より右下にはみ出す
        assert!(b.fill_handle((HDR_W + 10.0, HDR_H + 10.0)).is_none());
        // 列全体
        b.sel.whole = Some(Whole::Cols);
        assert!(b.fill_handle(VP).is_none());
        b.sel.whole = None;
        // 編集中
        b.begin_edit(Some("1"));
        assert!(b.fill_handle(VP).is_none());
        let (x, y) = center(&b, 0, 0);
        assert!(!b.begin_fill(x + 32.0, y + 10.0, VP));
        b.cancel_edit();
        assert!(b.fill_handle(VP).is_some());
        // デモの本
        let mut demo = Book::new(vec![(
            "Sheet1".into(),
            Box::new(DemoSource::new(50, 20)) as Box<dyn CellSource>,
        )]);
        assert!(demo.fill_handle(VP).is_none());
        assert!(!demo.begin_fill(HDR_W + 64.0, HDR_H + 20.0, VP));
        assert!(!demo.fill_copy(true));
        demo.key(CellKey::FillDown, VP);
        assert!(demo.notice.is_none());
    }

    #[test]
    fn autofill_drag_numbers_down_selects_filled_range() {
        let mut b = book();
        let c = blank_col(&b);
        put(&mut b, (0, c), "1");
        put(&mut b, (1, c), "2");
        select(&mut b, (0, c), (1, c));
        assert!(drag_to(&mut b, 4, c));
        let got: Vec<_> = (0..5).map(|r| input(&b, r, c)).collect();
        assert_eq!(got, ["1", "2", "3", "4", "5"]);
        assert_eq!(b.sel.rect(b.state.sel), rect(0, c, 4, c));
        assert!(b.fill.is_none());
        // 元に戻すは 1 歩
        b.key(CellKey::Undo, VP);
        assert_eq!(input(&b, 2, c), "");
        assert_eq!(input(&b, 1, c), "2");
    }

    #[test]
    fn autofill_drag_up_and_shrink_clears() {
        let mut b = book();
        let c = blank_col(&b);
        put(&mut b, (5, c), "月");
        put(&mut b, (6, c), "火");
        select(&mut b, (5, c), (6, c));
        // 上へ: 逆向きに曜日
        assert!(drag_to(&mut b, 3, c));
        assert_eq!(input(&b, 4, c), "日");
        assert_eq!(input(&b, 3, c), "土");
        assert_eq!(b.sel.rect(b.state.sel), rect(3, c, 6, c));
        // 内側へ戻す: 外れたセルを消す
        assert!(drag_to(&mut b, 4, c));
        assert_eq!(input(&b, 3, c), "土");
        assert_eq!(input(&b, 4, c), "日");
        assert_eq!(input(&b, 5, c), "");
        assert_eq!(input(&b, 6, c), "");
        assert_eq!(b.sel.rect(b.state.sel), rect(3, c, 4, c));
    }

    #[test]
    fn autofill_drag_formula_right_shifts_reference() {
        let mut b = book();
        let c = blank_col(&b);
        put(&mut b, (0, c), "5");
        put(&mut b, (0, c + 1), "6");
        let f = format!("={}1*2", crate::grid::col_name(c));
        put(&mut b, (1, c), &f);
        select(&mut b, (1, c), (1, c));
        assert!(drag_to(&mut b, 1, c + 1));
        assert_eq!(
            input(&b, 1, c + 1),
            format!("={}1*2", crate::grid::col_name(c + 1))
        );
        assert_eq!(b.src().value(1, c + 1), "12");
    }

    #[test]
    fn autofill_refusal_shows_sml_message_as_is() {
        let mut b = book();
        let c = blank_col(&b);
        put(&mut b, (0, c), "1");
        // 埋める先に結合を作る
        let sheet = b.active as u32;
        let merge: CellRange = (3, c as i32 + 1, 4, c as i32 + 2);
        let doc = b.doc.as_mut().unwrap_or_else(|| panic!("doc"));
        doc.wb
            .apply(Edit::Merge {
                sheet,
                range: merge,
            })
            .unwrap_or_else(|e| panic!("{e}"));
        b.changed(&[]);
        let edit = Edit::AutoFill {
            sheet,
            from: (1, c as i32 + 1, 1, c as i32 + 1),
            to: (1, c as i32 + 1, 5, c as i32 + 1),
        };
        let want = b
            .doc
            .as_mut()
            .map(|d| d.wb.apply(edit))
            .unwrap_or_else(|| panic!("doc"))
            .err()
            .unwrap_or_else(|| panic!("断るはず"));
        select(&mut b, (0, c), (0, c));
        assert!(!drag_to(&mut b, 4, c));
        assert_eq!(b.notice.as_deref(), Some(want.as_str()));
        assert_eq!(input(&b, 1, c), "");
        // 断られたら選択はそのまま
        assert_eq!(b.sel.rect(b.state.sel), rect(0, c, 0, c));
    }

    #[test]
    fn autofill_clears_copy_mark_under_filled_cells() {
        let mut b = book();
        let c = blank_col(&b);
        put(&mut b, (0, c), "1");
        select(&mut b, (2, c), (3, c));
        assert!(b.copy(false).is_some());
        select(&mut b, (0, c), (0, c));
        assert!(drag_to(&mut b, 3, c));
        assert!(b.clip.mark.is_none());
    }

    #[test]
    fn autofill_box_follows_drag() {
        let mut b = book();
        select(&mut b, (0, 0), (0, 0));
        assert!(b.fill_box(VP).is_none());
        let h = b.fill_handle(VP).unwrap_or_else(|| panic!("出るはず"));
        assert!(b.begin_fill(h.x + 3.0, h.y + 3.0, VP));
        let (x, y) = center(&b, 3, 0);
        assert!(b.drag_fill(x, y));
        assert!(!b.drag_fill(x, y + 1.0)); // 同じセルの中
        let s = b.src();
        let want = Piece {
            x: HDR_W,
            y: HDR_H,
            w: s.col_axis().size(0),
            h: s.row_axis().start(4),
            color: theme::FILL_MARK,
        };
        assert_eq!(b.fill_box(VP), Some(want));
        let p = b.plan(VP);
        assert_eq!(p.fill_box, Some(want));
        assert!(p.fill_handle.is_some());
    }

    #[test]
    fn autofill_keys_map_like_excel() {
        let k = |key, editing| cell_key(key, false, true, editing, false);
        assert_eq!(k("d", None), Some(CellKey::FillDown));
        assert_eq!(k("r", None), Some(CellKey::FillRight));
        let t = Some(crate::sheet_view::EditMode::Typed);
        assert_eq!(k("d", t), None);
        assert_eq!(k("r", t), None);
        assert_eq!(cell_key("d", false, false, None, false), None);
    }

    #[test]
    fn autofill_fill_down_and_right_keys() {
        let mut b = book();
        let c = blank_col(&b);
        put(&mut b, (0, c), "7");
        put(&mut b, (1, c), "x");
        // 範囲: 先頭の行を写す（連続にしない）
        select(&mut b, (0, c), (2, c));
        b.key(CellKey::FillDown, VP);
        assert_eq!(input(&b, 1, c), "7");
        assert_eq!(input(&b, 2, c), "7");
        assert_eq!(b.sel.rect(b.state.sel), rect(0, c, 2, c));
        // 1 列: 左を写す
        select(&mut b, (0, c + 1), (0, c + 1));
        b.key(CellKey::FillRight, VP);
        assert_eq!(input(&b, 0, c + 1), "7");
        // 1 行: 上を写す
        put(&mut b, (5, c), "a");
        select(&mut b, (6, c), (6, c));
        b.key(CellKey::FillDown, VP);
        assert_eq!(input(&b, 6, c), "a");
        // 編集中は何もしない
        put(&mut b, (8, c), "q");
        select(&mut b, (9, c), (9, c));
        b.begin_edit(Some("z"));
        assert!(!b.fill_copy(true));
        b.cancel_edit();
        assert_eq!(input(&b, 9, c), "");
    }
}
