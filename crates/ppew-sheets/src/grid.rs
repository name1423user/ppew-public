//! 表の状態の決まり（可視範囲・スクロール・選択・当たり判定）。GPUI に依存しない純関数。
//! 寸法は 1x の論理 px。Excel 既定: 列 64px（8.43 文字）・行 20px。

use std::ops::Range;

use crate::render_format::{Borders, HAlign, Merge};

pub const COL_W: f32 = 64.0;
pub const ROW_H: f32 = 20.0;
/// 行番号の列の幅と、列記号の行の高さ。
pub const HDR_W: f32 = 48.0;
pub const HDR_H: f32 = 20.0;

/// セルの文字の飾り（基本の書式）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellStyle {
    /// 描くフォントのファミリー名（代わりを決めたあと）。None は既定。
    pub font: Option<std::sync::Arc<str>>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// 0xRRGGBB。None は既定色。
    pub color: Option<u32>,
    /// 背景色 0xRRGGBB。None は既定。
    pub bg: Option<u32>,
    /// 文字の大きさ（px）。None は既定。
    pub size: Option<f32>,
    pub halign: HAlign,
    /// 表示形式が「標準」でない（狭いとき指数にせず `###` にする）。
    pub fixed_fmt: bool,
    /// 縦の配置（既定は下揃え。Excel と同じ）。
    pub valign: ppew_sml::VAlign,
    pub wrap: bool,
    pub borders: Borders,
    /// 条件付き書式のデータバー・アイコン。
    pub data_bar: Option<ppew_sml::DataBarFmt>,
    pub icon: Option<ppew_sml::IconFmt>,
}

/// 列幅・行高の累積位置（二分探索で座標 ↔ 番号を引く）。幅 0 は非表示。
#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    /// `pos[i]` は i 番目の左（上）端。長さ count+1、最後は全体の大きさ。
    pos: Vec<f32>,
}

impl Axis {
    /// `overrides` は既定と違う `(番号, 大きさ)`。範囲外は無視。
    pub fn new(count: usize, default: f32, overrides: &[(u32, f64)]) -> Self {
        let mut sizes = vec![default; count];
        for &(i, s) in overrides {
            if let Some(x) = sizes.get_mut(i as usize) {
                *x = (s as f32).max(0.0);
            }
        }
        let mut pos = Vec::with_capacity(count + 1);
        let mut acc = 0.0;
        pos.push(acc);
        for s in sizes {
            acc += s;
            pos.push(acc);
        }
        Self { pos }
    }

    pub fn count(&self) -> usize {
        self.pos.len() - 1
    }

    pub fn total(&self) -> f32 {
        self.pos.last().copied().unwrap_or(0.0)
    }

    /// i 番目の始まり。範囲外は全体の大きさ。
    pub fn start(&self, i: usize) -> f32 {
        self.pos.get(i).copied().unwrap_or_else(|| self.total())
    }

    pub fn size(&self, i: usize) -> f32 {
        self.start(i + 1) - self.start(i)
    }

    /// 座標 x を含む番号（幅 0 は飛ばす）。範囲外は None。
    pub fn at(&self, x: f32) -> Option<usize> {
        if x < 0.0 || x >= self.total() {
            return None;
        }
        Some(self.pos.partition_point(|p| *p <= x) - 1)
    }

    /// 見えている範囲（半端に見えるものを含む）。`scroll` は左上からの px。
    pub fn range(&self, scroll: f32, viewport: f32) -> Range<usize> {
        let (s, n) = (scroll.max(0.0), self.count());
        let first = self.at(s).unwrap_or(n);
        let limit = s + viewport.max(0.0);
        let end = self.pos[..n].partition_point(|p| *p < limit);
        first.min(end)..end
    }
}

/// 値の元。ppew-sml の読み込みが入るまでメモリ上の実装で代用する。
pub trait CellSource {
    fn rows(&self) -> usize;
    fn cols(&self) -> usize;
    fn col_axis(&self) -> &Axis;
    fn row_axis(&self) -> &Axis;
    fn value(&self, row: usize, col: usize) -> String;
    /// 数値のセルの値（表示の文字ではなく元の値。合計・右寄せ・幅に収める表示に使う）。
    fn number(&self, row: usize, col: usize) -> Option<f64> {
        let v = self.value(row, col);
        is_numeric(&v).then(|| v.trim().parse().ok()).flatten()
    }
    fn style(&self, row: usize, col: usize) -> CellStyle;
    /// 使用範囲（行数, 列数）。既定は全体。空のシートは (0, 0)。
    fn used(&self) -> (usize, usize) {
        (self.rows(), self.cols())
    }
    /// 結合セルの範囲。
    fn merges(&self) -> &[Merge] {
        // mutants: equivalent — `Vec::leak(Vec::new())` も同じ空のスライス
        &[]
    }
    /// セルを含む結合範囲。既定は一覧をなめる（小さい元だけ）。ブックの写しは索引で引く（SH-M5-5s10）。
    fn merge_at(&self, row: usize, col: usize) -> Option<Merge> {
        crate::render_format::merge_at(self.merges(), row, col)
    }
    /// `c` 以降で見る必要のある最初の列（幅のある列か、文字か結合の掛かる幅 0 の列）。間の列は幅 0・空・結合なし。
    /// 既定は `c`（全部の列を見る）。ブックの写しは幅 0 の列のまとまりを飛ばす（SH-M5-5s17）。
    fn next_drawn_col(&self, c: usize) -> usize {
        c
    }
    /// 数式バーに出す入力（数式なら `=…`）。既定は表示値と同じ。
    fn input(&self, row: usize, col: usize) -> String {
        self.value(row, col)
    }
    /// `rows`×`cols` の中で中身か書式のあるセル（行, 列の昇順・重複なし）。`limit` 個を超えたら None。
    /// 既定は全マスを見る（小さい元だけ）。ブックの写しは持っているセルだけを回す（PDF 書き出し用）。
    fn marked(
        &self,
        rows: Range<usize>,
        cols: Range<usize>,
        limit: usize,
    ) -> Option<Vec<(usize, usize)>> {
        let mut v = Vec::new();
        for r in rows {
            for c in cols.clone() {
                if !self.value(r, c).is_empty() || self.style(r, c) != CellStyle::default() {
                    if v.len() == limit {
                        return None;
                    }
                    v.push((r, c));
                }
            }
        }
        Some(v)
    }
    /// `rows`・`cols`（両端を含む）の中で値か入力のあるセル（行, 列の昇順）。列全体・全体の選択の
    /// 合計・消去で全マスを回さないため。既定は全マスを見る（小さい元だけ）。
    fn filled(&self, rows: (usize, usize), cols: (usize, usize)) -> Vec<(usize, usize)> {
        let mut v = Vec::new();
        for r in rows.0..(rows.1.saturating_add(1)).min(self.rows()) {
            for c in cols.0..(cols.1.saturating_add(1)).min(self.cols()) {
                if !self.value(r, c).is_empty() || !self.input(r, c).is_empty() {
                    v.push((r, c));
                }
            }
        }
        v
    }
    /// 写しを作り直さずに直すときの入口（ブックの写しだけが自分を返す）。
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        None
    }
}

/// 数値として読める値は右寄せ、それ以外は左寄せ。
pub fn is_numeric(value: &str) -> bool {
    !value.is_empty() && value.trim().parse::<f64>().is_ok_and(f64::is_finite)
}

/// 0 始まりの列番号 → A, B, …, Z, AA, …
pub fn col_name(mut col: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (col % 26) as u8);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    out.reverse();
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridState {
    pub sel: (usize, usize),
    pub scroll: (f32, f32),
}

impl GridState {
    pub fn new() -> Self {
        Self {
            sel: (0, 0),
            scroll: (0.0, 0.0),
        }
    }

    /// セルを描く領域（見出しを除く）の大きさ。
    fn body(viewport: (f32, f32)) -> (f32, f32) {
        ((viewport.0 - HDR_W).max(0.0), (viewport.1 - HDR_H).max(0.0))
    }

    pub fn scroll_by(&mut self, dx: f32, dy: f32, src: &dyn CellSource, viewport: (f32, f32)) {
        let (bw, bh) = Self::body(viewport);
        let max_x = (src.col_axis().total() - bw).max(0.0);
        let max_y = (src.row_axis().total() - bh).max(0.0);
        self.scroll = (
            (self.scroll.0 + dx).clamp(0.0, max_x),
            (self.scroll.1 + dy).clamp(0.0, max_y),
        );
    }

    /// 選択を動かし、見える位置までスクロールする。
    pub fn move_sel(
        &mut self,
        dr: isize,
        dc: isize,
        src: &dyn CellSource,
        viewport: (f32, f32),
        fz: Frozen,
    ) {
        if src.rows() == 0 || src.cols() == 0 {
            return;
        }
        // 結合のマスからは、結合の端の次へ出る
        let (mut row, mut col) = self.sel;
        if let Some(m) = src.merge_at(row, col) {
            (row, col) = (
                if dr > 0 { m.r1 } else { row },
                if dc > 0 { m.c1 } else { col },
            );
        }
        let r = step_shown(src.row_axis(), row, dr, src.rows());
        let c = step_shown(src.col_axis(), col, dc, src.cols());
        self.select(r, c, src, viewport, fz);
    }

    /// セルを選び、見える位置までスクロールする（固定した行・列はスクロールしない）。
    pub fn select(
        &mut self,
        r: usize,
        c: usize,
        src: &dyn CellSource,
        viewport: (f32, f32),
        fz: Frozen,
    ) {
        if r >= src.rows() || c >= src.cols() {
            return;
        }
        // 結合の中は、左上のマスを選ぶ（中身はそこにだけ入る）
        let (r, c) = src.merge_at(r, c).map_or((r, c), |m| (m.r0, m.c0));
        self.sel = (r, c);
        let (bw, bh) = Self::body(viewport);
        let (ra, ca) = (src.row_axis(), src.col_axis());
        let y = if r < fz.0 {
            self.scroll.1
        } else {
            follow(
                ra.start(r) - ra.start(fz.0),
                ra.size(r),
                ra.start(r),
                self.scroll.1,
                bh,
            )
        };
        let x = if c < fz.1 {
            self.scroll.0
        } else {
            follow(
                ca.start(c) - ca.start(fz.1),
                ca.size(c),
                ca.start(c),
                self.scroll.0,
                bw,
            )
        };
        self.scroll = (x.max(0.0), y.max(0.0));
    }

    /// 列 `c` の左端（表の左上から）。固定した列はスクロールしない。
    pub fn col_x(&self, src: &dyn CellSource, fz: Frozen, c: usize) -> f32 {
        let s = if c < fz.1 { 0.0 } else { self.scroll.0 };
        HDR_W + src.col_axis().start(c) - s
    }

    /// 行 `r` の上端（表の左上から）。固定した行はスクロールしない。
    pub fn row_y(&self, src: &dyn CellSource, fz: Frozen, r: usize) -> f32 {
        let s = if r < fz.0 { 0.0 } else { self.scroll.1 };
        HDR_H + src.row_axis().start(r) - s
    }

    /// 表の左上からの x → 列の並びの上の位置（固定の部分の上ならスクロールを足さない）。
    pub fn content_x(&self, src: &dyn CellSource, fz: Frozen, x: f32) -> f32 {
        unfreeze(x - HDR_W, fz.1, src.col_axis(), self.scroll.0)
    }

    /// 表の左上からの y → 行の並びの上の位置。
    pub fn content_y(&self, src: &dyn CellSource, fz: Frozen, y: f32) -> f32 {
        unfreeze(y - HDR_H, fz.0, src.row_axis(), self.scroll.1)
    }

    /// 見えている列（固定の列, スクロールする列）。`vw` は表の領域の幅（見出し込み）。
    pub fn visible_cols(
        &self,
        src: &dyn CellSource,
        fz: Frozen,
        vw: f32,
    ) -> (Range<usize>, Range<usize>) {
        split_range(src.col_axis(), fz.1, self.scroll.0, vw - HDR_W)
    }

    /// 見えている行（固定の行, スクロールする行）。
    pub fn visible_rows(
        &self,
        src: &dyn CellSource,
        fz: Frozen,
        vh: f32,
    ) -> (Range<usize>, Range<usize>) {
        split_range(src.row_axis(), fz.0, self.scroll.1, vh - HDR_H)
    }

    /// ウィンドウ内の座標 → セル。見出しの上・表の外は None。
    pub fn hit_test(
        &self,
        x: f32,
        y: f32,
        src: &dyn CellSource,
        fz: Frozen,
    ) -> Option<(usize, usize)> {
        if x < HDR_W || y < HDR_H {
            return None;
        }
        let c = src.col_axis().at(self.content_x(src, fz, x))?;
        let r = src.row_axis().at(self.content_y(src, fz, y))?;
        Some((r, c))
    }

    /// ウィンドウ内の座標 → 見出し（左上の角・列記号・行番号）。表の中・見出しの外は None。
    pub fn hit_head(&self, x: f32, y: f32, src: &dyn CellSource, fz: Frozen) -> Option<Head> {
        match (x < HDR_W, y < HDR_H) {
            (true, true) if x >= 0.0 && y >= 0.0 => Some(Head::Corner),
            (false, true) if y >= 0.0 => {
                src.col_axis().at(self.content_x(src, fz, x)).map(Head::Col)
            }
            (true, false) if x >= 0.0 => {
                src.row_axis().at(self.content_y(src, fz, y)).map(Head::Row)
            }
            _ => None,
        }
    }
}

/// 固定した行・列の数（行, 列）。0 なら固定なし。
pub type Frozen = (usize, usize);

/// スクロールする部分の 1 軸: セル（スクロールする部分の始まりからの位置 `rel`・大きさ `size`・
/// 全体の位置 `abs`）が見えるスクロール量。`body` は見出しを除く領域の大きさ。
fn follow(rel: f32, size: f32, abs: f32, scroll: f32, body: f32) -> f32 {
    if rel < scroll {
        rel
        // mutants: equivalent — `>` を `>=` にしても、等しいとき abs + size - body は今の scroll と同じ
    } else if abs + size > scroll + body {
        abs + size - body
    } else {
        scroll
    }
}

/// 見出しの端からの位置 `p` → 並びの上の位置（固定の部分の上ならそのまま、先ならスクロールを足す）。
fn unfreeze(p: f32, frozen: usize, axis: &Axis, scroll: f32) -> f32 {
    if frozen > 0 && p < axis.start(frozen) {
        p
    } else {
        p + scroll
    }
}

/// 見えている範囲を固定の部分とスクロールする部分に分ける。`view` は見出しを除く領域の大きさ。
fn split_range(axis: &Axis, frozen: usize, scroll: f32, view: f32) -> (Range<usize>, Range<usize>) {
    let fw = axis.start(frozen);
    let fixed = if frozen > 0 {
        axis.range(0.0, fw.min(view))
    } else {
        0..0
    };
    (fixed, axis.range(fw + scroll, view - fw))
}

/// 押した見出し。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Head {
    Corner,
    Col(usize),
    Row(usize),
}

impl Default for GridState {
    fn default() -> Self {
        Self::new()
    }
}

/// 試験用のメモリ上の表。数値・文字・太字・色が混ざる。
pub struct DemoSource {
    pub rows: usize,
    pub cols: usize,
    ra: Axis,
    ca: Axis,
    #[cfg(test)]
    merged: Vec<crate::render_format::Merge>,
}

impl DemoSource {
    #[cfg(test)]
    fn merge(&mut self, m: crate::render_format::Merge) {
        self.merged.push(m);
    }

    pub fn new(rows: usize, cols: usize) -> Self {
        Self {
            rows,
            cols,
            ra: Axis::new(rows, ROW_H, &[]),
            ca: Axis::new(cols, COL_W, &[]),
            #[cfg(test)]
            merged: Vec::new(),
        }
    }
}

impl CellSource for DemoSource {
    #[cfg(test)]
    fn merges(&self) -> &[crate::render_format::Merge] {
        &self.merged
    }
    fn rows(&self) -> usize {
        self.rows
    }
    fn cols(&self) -> usize {
        self.cols
    }
    fn col_axis(&self) -> &Axis {
        &self.ca
    }
    fn row_axis(&self) -> &Axis {
        &self.ra
    }
    fn value(&self, row: usize, col: usize) -> String {
        if row >= self.rows || col >= self.cols {
            String::new()
        } else if row == 0 {
            format!("見出し{}", col_name(col))
        } else if col.is_multiple_of(3) {
            format!("{}", row * 7 + col)
        } else if col % 3 == 1 {
            format!("{:.2}", row as f64 * 1.5 + col as f64)
        } else {
            format!("行{row}")
        }
    }
    fn style(&self, row: usize, col: usize) -> CellStyle {
        CellStyle {
            bold: row == 0,
            color: (row > 0 && (col + 1).is_multiple_of(7)).then_some(0xe5736d),
            ..CellStyle::default()
        }
    }
}

/// `from` から `d` 動いた番号（`n` 未満）。非表示（大きさ 0）なら進む向きの次の見えている番号、無ければ動かない。
fn step_shown(a: &Axis, from: usize, d: isize, n: usize) -> usize {
    let to = from.saturating_add_signed(d).min(n - 1);
    let shown = |&i: &usize| a.size(i) > 0.0;
    let found = match d {
        0 => Some(to),
        1.. => (to..n).find(shown),
        _ => (0..=to).rev().find(shown),
    };
    found.unwrap_or(from)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VP: (f32, f32) = (HDR_W + 640.0, HDR_H + 200.0); // 10 列 × 10 行が見える

    fn src() -> DemoSource {
        DemoSource::new(5000, 50)
    }

    #[test]
    fn column_names() {
        assert_eq!(col_name(0), "A");
        assert_eq!(col_name(25), "Z");
        assert_eq!(col_name(26), "AA");
        assert_eq!(col_name(51), "AZ");
        assert_eq!(col_name(52), "BA");
        assert_eq!(col_name(701), "ZZ");
        assert_eq!(col_name(702), "AAA");
    }

    #[test]
    fn numeric_detection() {
        assert!(is_numeric("12"));
        assert!(is_numeric("-1.5"));
        assert!(!is_numeric(""));
        assert!(!is_numeric("abc"));
        assert!(!is_numeric("NaN"));
        assert!(!is_numeric("inf"));
    }

    fn uni(n: usize) -> Axis {
        Axis::new(n, 20.0, &[])
    }

    #[test]
    fn visible_range_bounds() {
        assert_eq!(uni(5000).range(0.0, 200.0), 0..10);
        assert_eq!(uni(5000).range(0.0, 201.0), 0..11);
        assert_eq!(uni(5000).range(19.0, 200.0), 0..11);
        assert_eq!(uni(5000).range(20.0, 200.0), 1..11);
        assert_eq!(uni(5000).range(10.0, 200.0), 0..11);
        assert_eq!(uni(5).range(0.0, 200.0), 0..5);
        assert_eq!(uni(5).range(500.0, 200.0), 5..5);
        assert_eq!(uni(5).range(0.0, 0.0), 0..0);
    }

    #[test]
    fn variable_axis_boundaries() {
        // 0: 20, 1: 50, 2: 0(非表示), 3: 20, 4: 20
        let a = Axis::new(5, 20.0, &[(1, 50.0), (2, 0.0), (9, 5.0)]);
        assert_eq!(a.total(), 110.0);
        assert_eq!(
            (a.start(1), a.start(2), a.start(3), a.start(9)),
            (20.0, 70.0, 70.0, 110.0)
        );
        assert_eq!((a.size(1), a.size(2)), (50.0, 0.0));
        assert_eq!(a.at(-0.1), None);
        assert_eq!(a.at(19.9), Some(0));
        assert_eq!(a.at(20.0), Some(1));
        assert_eq!(a.at(69.9), Some(1));
        assert_eq!(a.at(70.0), Some(3)); // 非表示の列は飛ばす
        assert_eq!(a.at(109.9), Some(4));
        assert_eq!(a.at(110.0), None);
        assert_eq!(a.range(0.0, 70.0), 0..2);
        assert_eq!(a.range(0.0, 70.1), 0..4);
        assert_eq!(a.range(20.0, 50.0), 1..2);
        assert_eq!(a.range(70.0, 20.0), 3..4);
        assert_eq!(a.range(200.0, 20.0), 5..5);
    }

    struct Var(Axis, Axis);
    impl CellSource for Var {
        fn rows(&self) -> usize {
            self.0.count()
        }
        fn cols(&self) -> usize {
            self.1.count()
        }
        fn col_axis(&self) -> &Axis {
            &self.1
        }
        fn row_axis(&self) -> &Axis {
            &self.0
        }
        fn value(&self, _: usize, _: usize) -> String {
            String::new()
        }
        fn style(&self, _: usize, _: usize) -> CellStyle {
            CellStyle::default()
        }
    }

    #[test]
    fn variable_axis_scroll_hit_select() {
        let s = Var(
            Axis::new(10, 20.0, &[(0, 40.0)]),
            Axis::new(4, 64.0, &[(1, 200.0)]),
        );
        let vp = (HDR_W + 100.0, HDR_H + 60.0);
        let mut g = GridState::new();
        assert_eq!(
            g.hit_test(HDR_W + 63.9, HDR_H + 39.9, &s, (0, 0)),
            Some((0, 0))
        );
        assert_eq!(
            g.hit_test(HDR_W + 64.0, HDR_H + 40.0, &s, (0, 0)),
            Some((1, 1))
        );
        assert_eq!(g.hit_test(HDR_W + 263.9, HDR_H, &s, (0, 0)), Some((0, 1)));
        assert_eq!(g.hit_test(HDR_W + 264.0, HDR_H, &s, (0, 0)), Some((0, 2)));
        g.scroll_by(1e9, 1e9, &s, vp);
        assert_eq!(g.scroll, (64.0 + 200.0 + 128.0 - 100.0, 220.0 - 60.0));
        g.select(0, 1, &s, vp, (0, 0));
        assert_eq!(g.scroll, (64.0, 0.0)); // 左端が窓の左に合う
        g.scroll = (0.0, 0.0);
        g.select(0, 1, &s, vp, (0, 0));
        assert_eq!(g.scroll.0, 64.0 + 200.0 - 100.0); // 右端が窓の右に合う
        g.select(0, 3, &s, vp, (0, 0));
        assert_eq!(g.scroll.0, 64.0 + 200.0 + 128.0 - 100.0); // 右端が窓の右に合う
    }

    #[test]
    fn scroll_is_clamped() {
        let s = src();
        let mut g = GridState::new();
        g.scroll_by(-5.0, -5.0, &s, VP);
        assert_eq!(g.scroll, (0.0, 0.0));
        g.scroll_by(1e9, 1e9, &s, VP);
        assert_eq!(g.scroll, (50.0 * 64.0 - 640.0, 5000.0 * 20.0 - 200.0));
        g.scroll_by(30.0, 30.0, &DemoSource::new(3, 3), VP);
        assert_eq!(g.scroll, (0.0, 0.0)); // 表が窓より小さい
    }

    #[test]
    fn selection_moves_and_follows() {
        let s = src();
        let mut g = GridState::new();
        g.move_sel(-1, -1, &s, VP, (0, 0));
        assert_eq!(g.sel, (0, 0));
        for _ in 0..10 {
            g.move_sel(1, 0, &s, VP, (0, 0));
        }
        assert_eq!(g.sel, (10, 0));
        assert_eq!(g.scroll.1, 11.0 * 20.0 - 200.0); // 行10 の下端が窓の下端に合う
        g.move_sel(-1, 0, &s, VP, (0, 0));
        assert_eq!(g.scroll.1, 20.0); // 行9 は見えているので動かない
        g.select(0, 0, &s, VP, (0, 0));
        assert_eq!(g.scroll, (0.0, 0.0));
        g.select(4999, 49, &s, VP, (0, 0));
        assert_eq!(g.scroll, (50.0 * 64.0 - 640.0, 5000.0 * 20.0 - 200.0));
        g.move_sel(1, 1, &s, VP, (0, 0));
        assert_eq!(g.sel, (4999, 49));
        g.select(5000, 0, &s, VP, (0, 0)); // 範囲外は無視
        assert_eq!(g.sel, (4999, 49));
    }

    #[test]
    fn hit_test_edges() {
        let s = src();
        let mut g = GridState::new();
        assert_eq!(g.hit_test(HDR_W - 0.1, 100.0, &s, (0, 0)), None);
        assert_eq!(g.hit_test(100.0, HDR_H - 0.1, &s, (0, 0)), None);
        assert_eq!(g.hit_test(HDR_W, HDR_H, &s, (0, 0)), Some((0, 0)));
        assert_eq!(
            g.hit_test(HDR_W + 63.9, HDR_H + 19.9, &s, (0, 0)),
            Some((0, 0))
        );
        assert_eq!(
            g.hit_test(HDR_W + 64.0, HDR_H + 20.0, &s, (0, 0)),
            Some((1, 1))
        );
        g.scroll = (32.0, 30.0);
        assert_eq!(
            g.hit_test(HDR_W + 32.0, HDR_H + 10.0, &s, (0, 0)),
            Some((2, 1))
        );
        let small = DemoSource::new(2, 2);
        assert_eq!(g.hit_test(HDR_W, HDR_H + 1000.0, &small, (0, 0)), None);
    }

    #[test]
    fn select_keeps_scroll_when_visible() {
        let s = src();
        let mut g = GridState::new();
        g.scroll = (0.5, 0.5);
        g.select(5, 0, &s, VP, (0, 0)); // 行5 の下端 120 は 0.5 + 200 より上
        assert_eq!(g.scroll, (0.0, 0.5));
        g.scroll = (100.0, 20.0);
        g.select(3, 3, &s, VP, (0, 0));
        assert_eq!(g.scroll, (100.0, 20.0));
        g.select(3, 8, &s, VP, (0, 0)); // 右端 576 は 100 + 640 より左
        assert_eq!(g.scroll, (100.0, 20.0));
    }

    #[test]
    fn select_cell_larger_than_body_at_scroll_start() {
        let s = Var(
            Axis::new(10, 20.0, &[(0, 40.0)]),
            Axis::new(4, 64.0, &[(1, 200.0)]),
        );
        let mut g = GridState::new();
        g.scroll = (64.0, 0.0); // 列1・行0 の始まりちょうど
        g.select(0, 1, &s, (HDR_W + 100.0, HDR_H + 30.0), (0, 0));
        assert_eq!(g.scroll, (64.0 + 200.0 - 100.0, 40.0 - 30.0)); // 右下の端に合わせる
    }

    #[test]
    fn move_sel_clamps_to_last_row_and_col() {
        let s = src();
        let mut g = GridState::new();
        g.sel = (4999, 10);
        g.move_sel(1, 1, &s, VP, (0, 0));
        assert_eq!(g.sel, (4999, 11));
        g.sel = (10, 49);
        g.move_sel(1, 1, &s, VP, (0, 0));
        assert_eq!(g.sel, (11, 49));
        for empty in [DemoSource::new(0, 5), DemoSource::new(5, 0)] {
            let mut g = GridState::new();
            g.move_sel(1, 1, &empty, VP, (0, 0));
            assert_eq!(g.sel, (0, 0));
        }
    }

    #[test]
    fn selection_skips_over_merged_cells() {
        use crate::render_format::Merge;
        let mut s = src();
        s.merge(Merge {
            r0: 1,
            c0: 1,
            r1: 3,
            c1: 2,
        });
        let mut g = GridState::new();
        g.select(2, 2, &s, VP, (0, 0));
        assert_eq!(g.sel, (1, 1));
        g.move_sel(1, 0, &s, VP, (0, 0));
        assert_eq!(g.sel, (4, 1));
        g.select(1, 1, &s, VP, (0, 0));
        g.move_sel(0, 1, &s, VP, (0, 0));
        assert_eq!(g.sel, (1, 3));
    }

    #[test]
    fn hit_test_headers_with_scroll() {
        let s = src();
        let g = GridState {
            sel: (0, 0),
            scroll: (100.0, 100.0),
        };
        assert_eq!(g.hit_test(HDR_W - 1.0, HDR_H + 5.0, &s, (0, 0)), None);
        assert_eq!(g.hit_test(HDR_W + 5.0, HDR_H - 1.0, &s, (0, 0)), None);
    }

    #[test]
    fn demo_source_colors_and_input() {
        let s = src();
        assert_eq!(s.style(1, 6).color, Some(0xe5736d));
        assert_eq!(s.style(0, 6).color, None);
        assert_eq!(s.style(1, 5).color, None);
        assert_eq!(s.style(1, 0).color, None);
        assert_eq!(s.input(0, 0), "見出しA");
        assert_eq!(s.input(1, 0), s.value(1, 0));
    }

    #[test]
    fn demo_source_shape() {
        let s = src();
        assert_eq!(s.value(0, 0), "見出しA");
        assert!(s.style(0, 0).bold);
        assert!(is_numeric(&s.value(1, 0)));
        assert!(is_numeric(&s.value(1, 1)));
        assert!(!is_numeric(&s.value(1, 2)));
        assert_eq!(s.value(5000, 0), "");
    }
}
