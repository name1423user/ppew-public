//! 枠の固定（PLAN sheets M3-T06、AC-018）。GPUI に依存しない決まり。
//! 固定の数は描くたび・押すたびに ppew-sml の `freeze_panes` から読む（画面に控えない。元に戻すで
//! 変わっても `Applied` に出ないため）。固定のある座標の換算と当たり判定は grid.rs の GridState。

use ppew_sml::Edit;

use crate::grid::{Frozen, HDR_H, HDR_W};
use crate::sheet_view::Book;
use crate::ui_layout::Whole;

const TOO_BIG: &str = "固定する行・列が画面に収まりません。固定は1行目・A列から数えるので、上の方のセルを選んでください";

impl Book {
    /// 表示中のシートで固定した行・列の数（表の大きさに収める）。計算のモデルが無ければ (0, 0)。
    pub fn panes(&self) -> Frozen {
        let Some(doc) = &self.doc else {
            return (0, 0);
        };
        let (r, c) = doc.wb.freeze_panes(self.active as u32);
        let src = self.src();
        let n = |v: i32, max: usize| usize::try_from(v).unwrap_or(0).min(max);
        (n(r, src.rows()), n(c, src.cols()))
    }

    /// 「枠を固定」で固定する行・列の数（選択セルの上と左）。列全体の選択なら行は固定せず、
    /// 行全体なら列は固定しない（見出しで選ぶと、もう片方は見えている先頭なので）。
    pub fn freeze_target(&self) -> Frozen {
        let (r, c) = self.state.sel;
        match self.sel.whole {
            Some(Whole::Cols) => (0, c),
            Some(Whole::Rows) => (r, 0),
            Some(Whole::All) => (0, 0),
            None => (r, c),
        }
    }

    /// 「枠を固定」を押せるか（A1 を選んでいる・今と同じ・編集できない本では押せない）。
    pub fn can_freeze(&self) -> bool {
        let t = self.freeze_target();
        self.doc.is_some() && t != (0, 0) && t != self.panes()
    }

    /// 「固定を解除」を押せるか。
    pub fn can_unfreeze(&self) -> bool {
        self.panes() != (0, 0)
    }

    /// 選択セルの上と左を固定する。固定したら true。
    pub fn freeze_here(&mut self, vp: (f32, f32)) -> bool {
        let t = self.freeze_target();
        // 固定は1行目・A 列から数える（途中からの固定は持たない）。固定した分で窓が埋まると下や右が
        // 見えなくなるので、固定の外に1行・1列が残らないときは断る。
        let src = self.src();
        let (ra, ca) = (src.row_axis(), src.col_axis());
        let too_tall = t.0 > 0 && HDR_H + ra.start(t.0) + ra.size(t.0) > vp.1;
        let too_wide = t.1 > 0 && HDR_W + ca.start(t.1) + ca.size(t.1) > vp.0;
        if too_tall || too_wide {
            self.notice = Some(TOO_BIG.to_string());
            return false;
        }
        self.set_freeze(t, vp)
    }

    /// 固定を解除する。
    pub fn unfreeze(&mut self, vp: (f32, f32)) -> bool {
        self.set_freeze((0, 0), vp)
    }

    fn set_freeze(&mut self, (rows, cols): Frozen, vp: (f32, f32)) -> bool {
        self.leave_field();
        if !self.commit_edit() {
            return false;
        }
        let sheet = self.active as u32;
        let Some(doc) = &mut self.doc else {
            return false;
        };
        let n = |v: usize| i32::try_from(v).unwrap_or(i32::MAX);
        match doc.apply(Edit::SetFreeze {
            sheet,
            rows: n(rows),
            cols: n(cols),
        }) {
            Ok(a) => {
                self.note_applied(&a);
                // 固定した行・列が全部見えるよう初めから。選択は見える所へ。
                // shortcut: Excel はスクロールした位置の上・左を固定する（先頭の行は隠れる）。ここでは
                // 先頭から固定する。見えている左上を覚える欄（topLeftCell）を扱うときに合わせる。
                self.state.scroll = (0.0, 0.0);
                let (r, c) = self.state.sel;
                let fz = self.panes();
                let mut st = self.state;
                st.select(r, c, self.src(), vp, fz);
                self.state = st;
                true
            }
            Err(msg) => {
                self.notice = Some(msg);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{Axis, COL_W, CellSource, CellStyle, GridState, Head, ROW_H};
    use crate::sheet_view::{load, plan_grid};
    use crate::ui_layout::Rect;
    use std::path::Path;

    const VP: (f32, f32) = (HDR_W + 640.0, HDR_H + 200.0);

    fn book(name: &str) -> Book {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) =
            load(&dir.join("../../tests/fixtures").join(name)).unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        let mut b = Book::from_parts(sheets, &w, f, prints, Some(doc))
            .unwrap_or_else(|| panic!("開けるはず"));
        b.notice = None;
        b
    }

    /// 行高 20・列幅 64 の表。
    struct T(Axis, Axis);

    impl CellSource for T {
        fn rows(&self) -> usize {
            self.1.count()
        }
        fn cols(&self) -> usize {
            self.0.count()
        }
        fn col_axis(&self) -> &Axis {
            &self.0
        }
        fn row_axis(&self) -> &Axis {
            &self.1
        }
        fn value(&self, r: usize, c: usize) -> String {
            format!("{r},{c}")
        }
        fn style(&self, _: usize, _: usize) -> CellStyle {
            CellStyle::default()
        }
    }

    fn t() -> T {
        T(Axis::new(50, COL_W, &[]), Axis::new(1000, ROW_H, &[]))
    }

    fn scrolled(sx: f32, sy: f32) -> GridState {
        GridState {
            sel: (0, 0),
            scroll: (sx, sy),
        }
    }

    #[test]
    fn freeze_geometry_rows_and_cols() {
        let s = t();
        let fz = (2, 1);
        let g = scrolled(128.0, 100.0);
        // 固定の行・列はスクロールしない。
        assert_eq!(g.row_y(&s, fz, 0), HDR_H);
        assert_eq!(g.row_y(&s, fz, 1), HDR_H + 20.0);
        assert_eq!(g.row_y(&s, fz, 2), HDR_H + 40.0 - 100.0);
        assert_eq!(g.row_y(&s, fz, 7), HDR_H + 40.0, "行 8 が境目の直下");
        assert_eq!(g.col_x(&s, fz, 0), HDR_W);
        assert_eq!(g.col_x(&s, fz, 3), HDR_W + 64.0, "D 列が境目の直後");
        // 見えている範囲（固定, 動く部分）。
        let (rf, rs) = g.visible_rows(&s, fz, HDR_H + 200.0);
        assert_eq!((rf, rs), (0..2, 7..15));
        let (cf, cs) = g.visible_cols(&s, fz, HDR_W + 640.0);
        assert_eq!((cf, cs), (0..1, 3..12));
        // 固定なしは今までどおり。
        assert_eq!(g.visible_rows(&s, (0, 0), HDR_H + 200.0), (0..0, 5..15));
        assert_eq!(g.row_y(&s, (0, 0), 0), HDR_H - 100.0);
    }

    #[test]
    fn freeze_hit_test_at_the_split() {
        let s = t();
        let fz = (2, 1);
        let g = scrolled(128.0, 100.0);
        // 境目の 1 つ手前は固定の行、ちょうどからは動く部分。
        assert_eq!(g.hit_test(HDR_W + 5.0, HDR_H + 39.9, &s, fz), Some((1, 0)));
        assert_eq!(g.hit_test(HDR_W + 5.0, HDR_H + 40.0, &s, fz), Some((7, 0)));
        assert_eq!(g.hit_test(HDR_W + 63.9, HDR_H, &s, fz), Some((0, 0)));
        assert_eq!(g.hit_test(HDR_W + 64.0, HDR_H, &s, fz), Some((0, 3)));
        // 見出しも同じ。
        assert_eq!(g.hit_head(HDR_W + 63.9, 1.0, &s, fz), Some(Head::Col(0)));
        assert_eq!(g.hit_head(HDR_W + 64.0, 1.0, &s, fz), Some(Head::Col(3)));
        assert_eq!(g.hit_head(1.0, HDR_H + 39.9, &s, fz), Some(Head::Row(1)));
        assert_eq!(g.hit_head(1.0, HDR_H + 40.0, &s, fz), Some(Head::Row(7)));
        // 固定なし: スクロール量を足す。
        assert_eq!(
            g.hit_test(HDR_W + 5.0, HDR_H + 5.0, &s, (0, 0)),
            Some((5, 2))
        );
        // 見出しの左（負の位置）は固定ありでも外。
        assert_eq!(g.content_x(&s, fz, HDR_W - 10.0), -10.0);
        assert_eq!(g.content_x(&s, (0, 0), HDR_W - 10.0), 118.0);
    }

    #[test]
    fn freeze_select_scrolls_only_the_moving_part() {
        let s = t();
        let fz = (2, 1);
        let vp = (HDR_W + 640.0, HDR_H + 200.0);
        let mut g = scrolled(128.0, 100.0);
        g.select(0, 0, &s, vp, fz);
        assert_eq!(g.scroll, (128.0, 100.0), "固定のセルではスクロールしない");
        // 行 8（上端 140）は境目の直下: 動かない。行 7 は隠れているので上へ。
        g.select(7, 3, &s, vp, fz);
        assert_eq!(g.scroll, (128.0, 100.0));
        g.select(6, 2, &s, vp, fz);
        assert_eq!(g.scroll, (64.0, 80.0), "行 7・C 列が境目のすぐ先に出る");
        // 下へはみ出す: 下端を窓の下に合わせる（今までと同じ）。
        g.select(20, 2, &s, vp, fz);
        assert_eq!(g.scroll.1, 21.0 * 20.0 - 200.0);
        // 固定の範囲が表示の領域より大きくても落ちない。
        let big = (100, 20);
        let mut g = scrolled(0.0, 0.0);
        g.select(500, 30, &s, vp, big);
        assert!(g.scroll.0 >= 0.0 && g.scroll.1 >= 0.0);
        let (rf, rs) = g.visible_rows(&s, big, vp.1);
        assert_eq!(rf, 0..10);
        assert!(rs.len() <= 1, "動く部分はほぼ見えない");
    }

    #[test]
    fn freeze_plan_keeps_frozen_cells_on_top() {
        let s = t();
        let fz = (2, 1);
        let g = scrolled(128.0, 100.0);
        let rect = Rect {
            r0: 0,
            c0: 0,
            r1: 0,
            c1: 0,
        };
        let p = plan_grid(&s, &g, fz, rect, (HDR_W + 640.0, HDR_H + 200.0));
        // 角（A1）は最後に描く。上の帯・左の帯もその前に。
        let last = p.cells.last().map(|c| c.text.as_str());
        assert_eq!(last, Some("1,0"));
        let a1 = p
            .cells
            .iter()
            .find(|c| c.text == "0,0")
            .map(|c| (c.left, c.top));
        assert_eq!(a1, Some((HDR_W, HDR_H)));
        let pos = |t: &str| p.cells.iter().position(|c| c.text == t);
        assert!(pos("7,3") < pos("0,3"), "動く部分 → 上の帯");
        assert!(pos("0,3") < pos("7,0"), "上の帯 → 左の帯");
        assert!(pos("7,0") < pos("0,0"), "左の帯 → 角");
        // 隠れている行 2〜6 は描かない。
        assert_eq!(pos("3,0"), None);
        // 見出しの番号も合わせる（固定の分を後に描く）。
        let rows: Vec<_> = p.row_heads.iter().map(|h| h.label.as_str()).collect();
        assert_eq!(rows.first(), Some(&"8"));
        assert_eq!(rows[rows.len() - 2..], ["1", "2"]);
        let c1 = p.col_heads.iter().find(|h| h.label == "A").map(|h| h.left);
        assert_eq!(c1, Some(HDR_W));
        let d = p.col_heads.iter().find(|h| h.label == "D").map(|h| h.left);
        assert_eq!(d, Some(HDR_W + 64.0));
        // 境目の線。
        assert_eq!(p.freeze_x, Some(HDR_W + 64.0));
        assert_eq!(p.freeze_y, Some(HDR_H + 40.0));
        let none = plan_grid(&s, &g, (0, 0), rect, (HDR_W + 640.0, HDR_H + 200.0));
        assert_eq!((none.freeze_x, none.freeze_y), (None, None));
    }

    #[test]
    fn freeze_reads_the_file_and_each_sheet() {
        let mut b = book("freeze_panes.xlsx");
        assert_eq!(b.panes(), (2, 1));
        assert!(b.can_unfreeze());
        assert!(b.switch(1));
        assert_eq!(b.panes(), (3, 0));
        assert!(b.switch(2));
        assert_eq!(b.panes(), (0, 0));
        assert!(!b.can_unfreeze());
        let demo = Book::new(vec![(
            "S".into(),
            Box::new(crate::grid::DemoSource::new(10, 10)) as Box<dyn CellSource>,
        )]);
        assert_eq!(demo.panes(), (0, 0));
        assert!(!demo.can_freeze());
    }

    #[test]
    fn freeze_ctrl_home_goes_to_split_and_scrolls_back() {
        use crate::sheet_view::{CellKey, Goto};
        let mut b = book("calc_basic.xlsx");
        b.state.sel = (1, 1);
        assert!(b.freeze_here(VP));
        b.state.scroll = (b.src().col_axis().size(1), b.src().row_axis().size(1) * 3.0);
        let to = |to| CellKey::Goto { to, extend: false };
        b.state.sel = (5, 2);
        b.key(to(Goto::RowStart), VP);
        assert_eq!((b.state.sel, b.state.scroll.0), ((5, 1), 0.0));
        b.key(to(Goto::First), VP);
        assert_eq!((b.state.sel, b.state.scroll), ((1, 1), (0.0, 0.0)));
    }

    #[test]
    fn freeze_here_unfreeze_and_undo() {
        let mut b = book("print_setup.xlsx");
        assert!(!b.can_freeze(), "A1 では押せない");
        b.state.sel = (3, 2);
        b.state.scroll = (500.0, 500.0);
        assert!(b.can_freeze());
        assert!(b.freeze_here(VP));
        assert_eq!(b.panes(), (3, 2));
        assert_eq!(
            b.state.scroll,
            (0.0, 0.0),
            "固定した行・列が見えるよう初めから"
        );
        assert_eq!(b.state.sel, (3, 2));
        assert!(!b.can_freeze(), "同じ固定");
        // 列全体の選択は列だけ、行全体は行だけ。
        b.sel.whole = Some(Whole::Cols);
        assert_eq!(b.freeze_target(), (0, 2));
        b.sel.whole = Some(Whole::Rows);
        assert_eq!(b.freeze_target(), (3, 0));
        b.sel.whole = Some(Whole::All);
        assert_eq!(b.freeze_target(), (0, 0));
        b.sel.whole = None;
        // 元に戻すで固定も戻る（描くたびに読む）。
        b.undo_redo(false, VP);
        assert_eq!(b.panes(), (0, 0));
        b.undo_redo(true, VP);
        assert_eq!(b.panes(), (3, 2));
        assert!(b.unfreeze(VP));
        assert_eq!(b.panes(), (0, 0));
        assert_eq!(b.notice, None);
    }

    #[test]
    fn freeze_book_hit_and_boxes_follow_the_split() {
        let mut b = book("freeze_panes.xlsx"); // 2 行・1 列を固定
        let (ra, ca) = (b.src().row_axis().clone(), b.src().col_axis().clone());
        b.state.scroll = (ca.start(5) - ca.start(1), ra.start(30) - ra.start(2));
        b.state.sel = (0, 0);
        let fh = ra.start(2);
        // 境目の直下は行 31（0 始まり 30）。
        assert_eq!(b.state.row_y(b.src(), b.panes(), 30), HDR_H + fh);
        // 選択の枠（A1）は固定の位置に。
        let p = b.plan(VP);
        let a1 = p.cells.iter().find(|c| c.active).map(|c| (c.left, c.top));
        assert_eq!(a1, Some((HDR_W, HDR_H)));
        // range_box も固定の位置。
        let bx = b.range_box((0, 0, 0, 0), 0, VP).map(|p| (p.x, p.y));
        assert_eq!(bx, Some((HDR_W, HDR_H)));
        // 見出しで列を選ぶと、動く側の端は見えている先頭の行（固定があれば 1 行目）。
        b.click_head(Head::Col(6), false);
        assert_eq!(b.state.sel, (0, 6));
    }

    #[test]
    fn freeze_refuses_what_would_fill_the_window() {
        let mut b = book("calc_basic.xlsx");
        b.state.sel = (40, 0);
        assert!(!b.freeze_here(VP));
        assert!(
            b.notice
                .as_deref()
                .is_some_and(|m| m.contains("収まりません"))
        );
        assert_eq!(b.panes(), (0, 0));
        b.state.sel = (2, 0);
        assert!(b.freeze_here(VP), "{:?}", b.notice);
        assert_eq!(b.panes(), (2, 0));
    }
}
