//! 表の上のグラフ（SH-M4-1f、D-051）。GPUI に依存しない決まりだけを置く。
//!
//! - 位置: アンカー（EMU・行列は 1 始まり）→ 並びの上の矩形（px）→ 画面の矩形と切り抜き。
//!   スクロール・枠の固定・行列の幅高さ・非表示（幅 0）に従い、表の外へはみ出す分は切る。
//! - 中身: `ppew_core::chart::chart_display_list`（ポイント）。描けない・壊れたグラフは枠と文言。
//! - 控え: `Workbook::charts` は呼ぶたびに範囲を読み直すので、表示中のシートの分を控えて、
//!   値・構造が変わったとき（`Book::refresh_active` で写しを作り直したとき）だけ取り直す。

use std::sync::atomic::{AtomicU64, Ordering};

use ppew_core::chart::chart_display_list_with_axis_titles;
use ppew_core::display_list::{DisplayItem, DisplayList, ImageId, Paint, Point, Size};
use ppew_core::layout::{FontSystem, UNSUPPORTED_CHART};
use ppew_core::model::Color;
use ppew_sml::{CellAnchor, ChartAnchor, ChartContent, SheetChart};

use crate::grid::{Axis, COL_W, CellSource, Frozen, GridState, HDR_H, HDR_W, ROW_H};
use crate::sheet_view::Book;

static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// 1 論理 px の EMU（96 dpi）。
pub const EMU_PER_PX: f64 = 9525.0;
/// px → ポイント（グラフの文字は Excel と同じポイントで描く）。
pub const PT_PER_PX: f32 = 0.75;

/// `ppew_core::chart` が目盛り線に使う色と太さ。`Chart` に目盛り線の有無の欄が無いので、消すときは
/// 描画命令から抜く（core 側を変えたらこの2つも直す。`gridlines_off_drops_only_the_gridlines` が気づく）。
const GRID: Color = Color::rgb(0xD9, 0xD9, 0xD9);
const GRID_W: f32 = 0.75;

fn drop_gridlines(list: &mut DisplayList) {
    list.items.retain(|i| {
        !matches!(i, DisplayItem::Stroke { paint: Paint::Solid(c), width, .. } if *c == GRID && *width == GRID_W)
    });
}

/// 軸に沿った矩形（px）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// 画面に置く1つのグラフ: グラフの枠（表の左上から）と、描いてよい範囲（同じ座標）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub rect: Rect,
    pub clip: Rect,
}

impl Placed {
    /// 画面の拡大率を掛ける（中身は枠の大きさに合わせて描くので一緒に拡大する）。
    pub fn scaled(self, z: f32) -> Self {
        let r = |r: Rect| Rect {
            x: r.x * z,
            y: r.y * z,
            w: r.w * z,
            h: r.h * z,
        };
        Self {
            rect: r(self.rect),
            clip: r(self.clip),
        }
    }
}

/// グラフの中身の描き方。
#[derive(Clone, Debug)]
pub enum Body {
    /// 描画命令（原点は枠の左上・ポイント）。
    List(DisplayList),
    /// 未対応・壊れたグラフの枠に出す文言。
    Frame(String),
}

#[derive(Clone, Debug)]
pub struct ChartView {
    pub anchor: ChartAnchor,
    pub body: Body,
    /// 写真（白地を敷かず、大きさは縦横比を保って変える）。
    pub picture: bool,
}

/// 表示中のシートのグラフの控え。
#[derive(Debug, Default)]
pub struct ChartCache {
    /// 控えのシート（None は取り直しが要る）。
    sheet: Option<usize>,
    pub views: Vec<ChartView>,
    /// 取り直すたびに変わる（画面側のフォントの準備をやり直す印。0 はまだ取っていない）。
    pub generation: u64,
}

impl ChartCache {
    /// 次に読むときに取り直す。
    pub fn invalidate(&mut self) {
        self.sheet = None;
    }
}

/// 描けない写真の枠の文言。
pub const BROKEN_PICTURE: &str = "この画像は表示できません";

/// 未対応・壊れたグラフの枠の文言（未対応なら種類名を添える）。
pub fn frame_text(content: &ChartContent) -> Option<String> {
    match content {
        ChartContent::Chart(_) => None,
        ChartContent::Unsupported(kind) => Some(format!("{UNSUPPORTED_CHART}（{kind}）")),
        ChartContent::Broken => Some(UNSUPPORTED_CHART.to_string()),
        ChartContent::Picture(p) => p.format.is_none().then(|| BROKEN_PICTURE.to_string()),
    }
}

/// 軸の上の i 番目（0 始まり）の始まり。表より先は既定の大きさで延ばす。
fn start(axis: &Axis, i: usize, default: f32) -> f32 {
    let n = axis.count();
    if i <= n {
        axis.start(i)
    } else {
        axis.total() + (i - n) as f32 * default
    }
}

fn size(axis: &Axis, i: usize, default: f32) -> f32 {
    if i < axis.count() {
        axis.size(i)
    } else {
        default
    }
}

fn emu_px(e: i64) -> f32 {
    (e.max(0) as f64 / EMU_PER_PX) as f32
}

/// セルの上の位置（行または列の 1 つの軸）。オフセットはそのセルの大きさまで（非表示なら 0）。
fn at(axis: &Axis, one_based: i32, off: i64, default: f32) -> f32 {
    let i = usize::try_from(one_based.saturating_sub(1)).unwrap_or(0);
    start(axis, i, default) + emu_px(off).min(size(axis, i, default))
}

fn cell_xy(a: &CellAnchor, ca: &Axis, ra: &Axis) -> (f32, f32) {
    (
        at(ca, a.col, a.col_off, COL_W),
        at(ra, a.row, a.row_off, ROW_H),
    )
}

/// アンカー → 並びの上の矩形（px。表の見出しを除いた左上が原点）。
pub fn content_rect(anchor: &ChartAnchor, ca: &Axis, ra: &Axis) -> Rect {
    match anchor {
        ChartAnchor::TwoCell { from, to } => {
            let (x, y) = cell_xy(from, ca, ra);
            let (x1, y1) = cell_xy(to, ca, ra);
            Rect {
                x,
                y,
                w: (x1 - x).max(0.0),
                h: (y1 - y).max(0.0),
            }
        }
        ChartAnchor::OneCell { from, cx, cy } => {
            let (x, y) = cell_xy(from, ca, ra);
            Rect {
                x,
                y,
                w: emu_px(*cx),
                h: emu_px(*cy),
            }
        }
        ChartAnchor::Absolute { x, y, cx, cy } => Rect {
            x: emu_px(*x),
            y: emu_px(*y),
            w: emu_px(*cx),
            h: emu_px(*cy),
        },
    }
}

/// シートの最大の行数・列数（グラフで表を延ばす上限）。
pub const SHEET_MAX_ROWS: usize = 1_048_576;
pub const SHEET_MAX_COLS: usize = 16_384;

/// 軸の終わり `end`（px）まで届くのに要る数。表の中に収まれば 0、先は既定の大きさで数える。
fn count_to(axis: &Axis, end: f32, default: f32) -> usize {
    let over = end - axis.total();
    if over <= 0.0 {
        return 0;
    }
    // f32 → usize は飽和する（巨大な EMU でも上限で止める）
    axis.count()
        .saturating_add((over / default).ceil() as usize)
}

/// グラフがすべて見えるのに要る表の大きさ（行数, 列数）。上限はシートの最大。
/// TwoCell は終わりのセルまで、OneCell・Absolute は EMU の大きさを px にして数える。
pub fn charts_extent(anchors: &[ChartAnchor], ca: &Axis, ra: &Axis) -> (usize, usize) {
    let (mut rows, mut cols) = (0, 0);
    for a in anchors {
        let (r, c) = match a {
            ChartAnchor::TwoCell { to, .. } => (
                usize::try_from(to.row).unwrap_or(0),
                usize::try_from(to.col).unwrap_or(0),
            ),
            _ => {
                let rc = content_rect(a, ca, ra);
                (
                    count_to(ra, rc.y + rc.h, ROW_H),
                    count_to(ca, rc.x + rc.w, COL_W),
                )
            }
        };
        (rows, cols) = (rows.max(r), cols.max(c));
    }
    (rows.min(SHEET_MAX_ROWS), cols.min(SHEET_MAX_COLS))
}

/// 1 軸の置き場所: (画面の始まり, 切り抜きの始まり)。固定の部分に始まるグラフはスクロールしない。
/// `hdr` は見出しの大きさ、`fw` は固定の部分の大きさ。
fn pane(p: f32, frozen: usize, fw: f32, scroll: f32, hdr: f32) -> (f32, f32) {
    if frozen > 0 && p < fw {
        (hdr + p, hdr)
    } else {
        (hdr + p - scroll, hdr + fw)
    }
}

/// グラフを画面に置く（表の左上から）。見えなければ None。`view` は表の領域（見出し込み）の大きさ。
pub fn place(
    anchor: &ChartAnchor,
    src: &dyn CellSource,
    st: &GridState,
    fz: Frozen,
    view: (f32, f32),
) -> Option<Placed> {
    let (ca, ra) = (src.col_axis(), src.row_axis());
    let r = content_rect(anchor, ca, ra);
    let (x, cx0) = pane(r.x, fz.1, ca.start(fz.1), st.scroll.0, HDR_W);
    let (y, cy0) = pane(r.y, fz.0, ra.start(fz.0), st.scroll.1, HDR_H);
    let rect = Rect { x, y, ..r };
    // 枠と、見出し・固定の部分を除いた表の領域の重なり。
    let x0 = x.max(cx0);
    let y0 = y.max(cy0);
    let x1 = (x + r.w).min(view.0);
    let y1 = (y + r.h).min(view.1);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(Placed {
        rect,
        clip: Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        },
    })
}

/// 1つのグラフの描き方を作る（大きさは今の列幅・行高で決まる）。
pub fn build_view(c: SheetChart, ca: &Axis, ra: &Axis, fonts: &mut FontSystem) -> ChartView {
    let body = match &c.content {
        ChartContent::Chart(chart) => {
            let r = content_rect(&c.anchor, ca, ra);
            let size = Size {
                width: r.w * PT_PER_PX,
                height: r.h * PT_PER_PX,
            };
            let titles = c.axis_titles.each_ref().map(Option::as_deref);
            match chart_display_list_with_axis_titles(chart, size, fonts, titles) {
                Some(mut list) => {
                    if !c.gridlines {
                        drop_gridlines(&mut list);
                    }
                    Body::List(list)
                }
                None => Body::Frame(UNSUPPORTED_CHART.to_string()),
            }
        }
        ChartContent::Picture(p) if p.format.is_some() => {
            let r = content_rect(&c.anchor, ca, ra);
            let size = Size {
                width: r.w * PT_PER_PX,
                height: r.h * PT_PER_PX,
            };
            Body::List(DisplayList {
                size,
                items: vec![DisplayItem::Image {
                    image: ImageId(0),
                    origin: Point { x: 0.0, y: 0.0 },
                    size,
                }],
                fonts: Vec::new(),
                images: vec![p.data.clone()],
            })
        }
        other => Body::Frame(frame_text(other).unwrap_or_default()),
    };
    ChartView {
        picture: matches!(c.content, ChartContent::Picture(_)),
        anchor: c.anchor,
        body,
    }
}

impl Book {
    /// 表示中のシートのグラフ（控え。古ければ取り直す）。計算のモデルが無ければ空。
    pub fn chart_views(&mut self) -> &ChartCache {
        let active = self.active.min(self.sheets.len().saturating_sub(1));
        if self.charts.sheet != Some(active) {
            let views = match (&mut self.doc, self.sheets.get(active)) {
                (Some(doc), Some((_, src))) => {
                    let (ca, ra) = (src.col_axis(), src.row_axis());
                    doc.wb
                        .charts(active as u32)
                        .into_iter()
                        .map(|c| build_view(c, ca, ra, &mut doc.fonts))
                        .collect()
                }
                _ => Vec::new(),
            };
            self.charts.views = views;
            self.charts.sheet = Some(active);
            // 本を開き直しても画面側の控えと番号が重ならないよう、全体で1つの番号を使う。
            self.charts.generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
        }
        &self.charts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::DemoSource;

    fn cell(row: i32, col: i32, row_off: i64, col_off: i64) -> CellAnchor {
        CellAnchor {
            row,
            col,
            row_off,
            col_off,
        }
    }

    fn two(from: CellAnchor, to: CellAnchor) -> ChartAnchor {
        ChartAnchor::TwoCell { from, to }
    }

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    fn rect_eq(a: Rect, b: Rect) {
        assert!(
            approx(a.x, b.x) && approx(a.y, b.y) && approx(a.w, b.w) && approx(a.h, b.h),
            "{a:?} != {b:?}"
        );
    }

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn two_cell_uses_one_based_cells_and_offsets() {
        let ca = Axis::new(10, 64.0, &[(1, 100.0)]);
        let ra = Axis::new(10, 20.0, &[]);
        // B2（1 始まり）から D6 まで。B は 0 始まりで 1、幅 100。
        let a = two(cell(2, 2, 9525 * 4, 9525 * 10), cell(6, 4, 0, 0));
        rect_eq(
            content_rect(&a, &ca, &ra),
            r(
                64.0 + 10.0,
                20.0 + 4.0,
                64.0 + 100.0 + 64.0 - 74.0,
                100.0 - 24.0,
            ),
        );
    }

    #[test]
    fn offsets_stop_at_the_cell_and_hidden_cells_have_none() {
        // 列 B は非表示（幅 0）: オフセットがあっても右へずれない。
        let ca = Axis::new(10, 64.0, &[(1, 0.0)]);
        let ra = Axis::new(10, 20.0, &[]);
        let a = two(cell(1, 2, 0, 9525 * 30), cell(3, 4, 0, 0));
        let got = content_rect(&a, &ca, &ra);
        assert!(approx(got.x, 64.0) && approx(got.w, 64.0), "{got:?}");
        // ちょうどセルの大きさは端、1 つ超えてもセルの端で止まる。
        let exact = two(cell(1, 1, 9525 * 20, 9525 * 64), cell(3, 3, 0, 0));
        let over = two(cell(1, 1, 9525 * 21, 9525 * 65), cell(3, 3, 0, 0));
        let e = content_rect(&exact, &ca, &ra);
        assert_eq!(e, content_rect(&over, &ca, &ra));
        assert!(approx(e.x, 64.0) && approx(e.y, 20.0));
        let under = two(cell(1, 1, 9525 * 19, 9525 * 63), cell(3, 3, 0, 0));
        let u = content_rect(&under, &ca, &ra);
        assert!(approx(u.x, 63.0) && approx(u.y, 19.0));
    }

    #[test]
    fn one_cell_and_absolute_sizes_are_emu() {
        let ca = Axis::new(5, 64.0, &[]);
        let ra = Axis::new(5, 20.0, &[]);
        let one = ChartAnchor::OneCell {
            from: cell(3, 2, 0, 0),
            cx: 9525 * 200,
            cy: 9525 * 150,
        };
        rect_eq(content_rect(&one, &ca, &ra), r(64.0, 40.0, 200.0, 150.0));
        let abs = ChartAnchor::Absolute {
            x: 9525 * 7,
            y: 9525 * 9,
            cx: 9525 * 30,
            cy: -5,
        };
        rect_eq(content_rect(&abs, &ca, &ra), r(7.0, 9.0, 30.0, 0.0));
    }

    #[test]
    fn anchors_past_the_grid_extend_with_default_sizes() {
        let ca = Axis::new(3, 64.0, &[]);
        let ra = Axis::new(3, 20.0, &[]);
        // 3 列の表のちょうど端（D 列の始まり）と、その先の F 列。
        let a = two(cell(4, 4, 0, 0), cell(6, 6, 9525 * 5, 0));
        rect_eq(
            content_rect(&a, &ca, &ra),
            r(192.0, 60.0, COL_W * 2.0, ROW_H * 2.0 + 5.0),
        );
    }

    #[test]
    fn place_follows_scroll_and_clips_to_the_table() {
        let src = DemoSource::new(100, 30);
        let mut st = GridState::new();
        let a = two(cell(2, 2, 0, 0), cell(12, 6, 0, 0)); // B2:F12 → 64,20 から 256×200
        let view = (HDR_W + 400.0, HDR_H + 300.0);
        let p = place(&a, &src, &st, (0, 0), view).unwrap_or_else(|| panic!("見える"));
        rect_eq(p.rect, r(HDR_W + 64.0, HDR_H + 20.0, 256.0, 200.0));
        rect_eq(p.clip, p.rect);
        // スクロールで動き、見出しの下に入る分は切る。
        st.scroll = (100.0, 30.0);
        let p = place(&a, &src, &st, (0, 0), view).unwrap_or_else(|| panic!("見える"));
        rect_eq(p.rect, r(HDR_W - 36.0, HDR_H - 10.0, 256.0, 200.0));
        rect_eq(p.clip, r(HDR_W, HDR_H, 220.0, 190.0));
        // 表の右・下の端で切る。
        st.scroll = (0.0, 0.0);
        let small = (HDR_W + 200.0, HDR_H + 100.0);
        let p = place(&a, &src, &st, (0, 0), small).unwrap_or_else(|| panic!("見える"));
        rect_eq(p.clip, r(HDR_W + 64.0, HDR_H + 20.0, 136.0, 80.0));
        // ちょうど見出しの端まで外へ出たら見えない、1 px 残れば見える。
        st.scroll = (64.0 + 256.0, 0.0);
        assert_eq!(place(&a, &src, &st, (0, 0), view), None);
        st.scroll = (64.0 + 255.0, 0.0);
        let p = place(&a, &src, &st, (0, 0), view).unwrap_or_else(|| panic!("見える"));
        assert!(approx(p.clip.w, 1.0));
        // 表の右端ちょうどに始まるグラフは見えない。
        st.scroll = (0.0, 0.0);
        let at_edge = (HDR_W + 64.0, view.1);
        assert_eq!(place(&a, &src, &st, (0, 0), at_edge), None);
    }

    #[test]
    fn place_respects_frozen_panes() {
        let src = DemoSource::new(100, 30);
        let mut st = GridState::new();
        st.scroll = (500.0, 400.0);
        let view = (HDR_W + 800.0, HDR_H + 600.0);
        let fz = (3, 2); // 3 行・2 列（128×60 px）を固定
        // 固定の部分に始まるグラフはスクロールせず、見出しの端から切る。
        let fixed = two(cell(1, 1, 0, 0), cell(3, 2, 0, 0));
        let p = place(&fixed, &src, &st, fz, view).unwrap_or_else(|| panic!("見える"));
        rect_eq(p.rect, r(HDR_W, HDR_H, 64.0, 40.0));
        rect_eq(p.clip, p.rect);
        // 動く部分のグラフは固定の行・列の上に描かない。
        let moving = two(cell(10, 5, 0, 0), cell(30, 12, 0, 0)); // 256,180 から 448×400
        let p = place(&moving, &src, &st, fz, view).unwrap_or_else(|| panic!("見える"));
        rect_eq(
            p.rect,
            r(HDR_W + 256.0 - 500.0, HDR_H + 180.0 - 400.0, 448.0, 400.0),
        );
        rect_eq(
            p.clip,
            r(
                HDR_W + 128.0,
                HDR_H + 60.0,
                HDR_W + 256.0 - 500.0 + 448.0 - HDR_W - 128.0,
                HDR_H + 180.0 - 400.0 + 400.0 - HDR_H - 60.0,
            ),
        );
        // 固定の境目ちょうど（C 列・4 行目）に始まるグラフは動く部分。
        let edge = two(cell(4, 3, 0, 0), cell(40, 20, 0, 0));
        let p = place(&edge, &src, &st, fz, view).unwrap_or_else(|| panic!("見える"));
        assert!(approx(p.rect.x, HDR_W + 128.0 - 500.0));
        assert!(approx(p.clip.x, HDR_W + 128.0) && approx(p.clip.y, HDR_H + 60.0));
    }

    #[test]
    fn frame_text_names_the_kind() {
        assert_eq!(
            frame_text(&ChartContent::Unsupported("radarChart".into())),
            Some(format!("{UNSUPPORTED_CHART}（radarChart）"))
        );
        assert_eq!(
            frame_text(&ChartContent::Broken),
            Some(UNSUPPORTED_CHART.to_string())
        );
        assert_eq!(frame_text(&ChartContent::Chart(Default::default())), None);
    }

    #[test]
    fn build_view_sizes_the_list_in_points() {
        let ca = Axis::new(10, 64.0, &[]);
        let ra = Axis::new(10, 20.0, &[]);
        let chart = ppew_core::model::Chart {
            kind: ppew_core::model::ChartKind::Bar,
            series: vec![ppew_core::model::ChartSeries {
                values: vec![Some(1.0), Some(3.0)],
                ..Default::default()
            }],
            ..Default::default()
        };
        let c = SheetChart {
            anchor: two(cell(1, 1, 0, 0), cell(11, 5, 0, 0)), // 256×200 px
            part: String::new(),
            content: ChartContent::Chart(chart),
            gridlines: true,
            axis_titles: Default::default(),
        };
        let mut fonts = FontSystem::bundled_only();
        let v = build_view(c, &ca, &ra, &mut fonts);
        let Body::List(list) = v.body else {
            panic!("棒グラフは描ける");
        };
        assert!(approx(list.size.width, 192.0) && approx(list.size.height, 150.0));
        assert!(!list.items.is_empty());
        let broken = SheetChart {
            anchor: two(cell(1, 1, 0, 0), cell(2, 2, 0, 0)),
            part: String::new(),
            content: ChartContent::Broken,
            gridlines: false,
            axis_titles: Default::default(),
        };
        assert!(matches!(
            build_view(broken, &ca, &ra, &mut fonts).body,
            Body::Frame(t) if t == UNSUPPORTED_CHART
        ));
    }

    #[test]
    fn gridlines_off_drops_only_the_gridlines() {
        let ca = Axis::new(10, 64.0, &[]);
        let ra = Axis::new(10, 20.0, &[]);
        let mut fonts = FontSystem::bundled_only();
        let mut strokes = |gridlines| {
            let c = SheetChart {
                anchor: two(cell(1, 1, 0, 0), cell(11, 5, 0, 0)),
                part: String::new(),
                content: ChartContent::Chart(ppew_core::model::Chart {
                    kind: ppew_core::model::ChartKind::Bar,
                    series: vec![ppew_core::model::ChartSeries {
                        values: vec![Some(1.0), Some(3.0)],
                        ..Default::default()
                    }],
                    ..Default::default()
                }),
                gridlines,
                axis_titles: Default::default(),
            };
            let Body::List(list) = build_view(c, &ca, &ra, &mut fonts).body else {
                panic!("棒グラフは描ける");
            };
            list.items
                .iter()
                .filter(|i| matches!(i, DisplayItem::Stroke { .. }))
                .count()
        };
        // 消すと分類の軸の線だけが残る。
        assert!(strokes(true) > 1);
        assert_eq!(strokes(false), 1);
    }

    #[test]
    fn chart_list_fills_its_frame_at_px_scale() {
        // build_view と同じく、描画命令の大きさは枠をポイントにしたもの。共用の canvas が余白 0 で
        // 枠いっぱい（ポイント → px は 4/3 倍、原点は枠の左上）に描くこと。
        use gpui::{point, px, size};
        use ppew_ui::canvas::paint::slide_rect;
        let frame = r(105.0, 206.0, 300.0, 150.0);
        let list = DisplayList {
            size: Size {
                width: frame.w * PT_PER_PX,
                height: frame.h * PT_PER_PX,
            },
            ..DisplayList::default()
        };
        let area = gpui::Bounds {
            origin: point(px(frame.x), px(frame.y)),
            size: size(px(frame.w), px(frame.h)),
        };
        let (base, got) = slide_rect(&list, area, 0.0).unwrap_or_else(|| panic!("描ける"));
        let [sx, b, c, sy, ox, oy] = base.0;
        let s = 4.0 / 3.0;
        assert!(approx(sx, s) && approx(sy, s) && b == 0.0 && c == 0.0);
        assert!(approx(ox, 105.0) && approx(oy, 206.0), "{base:?}");
        assert!(approx(got.x0, 105.0) && approx(got.y0, 206.0));
        assert!(approx(got.x1, 405.0) && approx(got.y1, 356.0));
    }

    #[test]
    fn charts_extent_reaches_the_end_of_each_anchor() {
        let (ca, ra) = (Axis::new(4, COL_W, &[]), Axis::new(5, ROW_H, &[]));
        assert_eq!(charts_extent(&[], &ca, &ra), (0, 0));
        // TwoCell は終わりのセル（1 始まり）まで。
        let a = two(cell(1, 1, 0, 0), cell(38, 36, 9525, 9525));
        assert_eq!(charts_extent(&[a], &ca, &ra), (38, 36));
        // OneCell: 表（4 列 = 256px・5 行 = 100px）の先は既定の大きさで数える。
        let one = |cx: i64, cy: i64| ChartAnchor::OneCell {
            from: cell(1, 1, 0, 0),
            cx,
            cy,
        };
        // ちょうど表の端は延ばさない、1px 超えると 1 つ足す。
        assert_eq!(
            charts_extent(&[one(9525 * 256, 9525 * 100)], &ca, &ra),
            (0, 0)
        );
        assert_eq!(
            charts_extent(&[one(9525 * 257, 9525 * 101)], &ca, &ra),
            (6, 5)
        );
        // Absolute: 位置＋大きさ。表の 64px 先までで 1 列、200px 先までで 10 行。
        let abs = ChartAnchor::Absolute {
            x: 9525 * 64,
            y: 0,
            cx: 9525 * 256,
            cy: 9525 * 300,
        };
        assert_eq!(charts_extent(&[abs, a], &ca, &ra), (38, 36));
        assert_eq!(charts_extent(&[abs], &ca, &ra), (15, 5));
        // 上限はシートの最大。負の行列は 0。
        let huge = ChartAnchor::Absolute {
            x: 0,
            y: 0,
            cx: i64::MAX,
            cy: i64::MAX,
        };
        assert_eq!(
            charts_extent(&[huge], &ca, &ra),
            (SHEET_MAX_ROWS, SHEET_MAX_COLS)
        );
        let neg = two(cell(1, 1, 0, 0), cell(-3, -1, 0, 0));
        assert_eq!(charts_extent(&[neg], &ca, &ra), (0, 0));
        let over = two(cell(1, 1, 0, 0), cell(2_000_000, 20_000, 0, 0));
        assert_eq!(
            charts_extent(&[over], &ca, &ra),
            (SHEET_MAX_ROWS, SHEET_MAX_COLS)
        );
    }

    #[test]
    fn chart_render_grid_grows_to_charts_outside_the_used_range() {
        use crate::sheet_view::load;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, ..) = load(&dir.join("../../tests/fixtures/sheet_charts.xlsx"))
            .unwrap_or_else(|e| panic!("{e}"));
        let (_, g) = grids
            .iter()
            .find(|(n, _)| n == "Data")
            .unwrap_or_else(|| panic!("Data シートがあるはず"));
        // chart10 の to は行 38・列 36（chartEx1 は行 21・列 30）。
        assert!(
            g.rows() >= 38 && g.cols() >= 36,
            "{}x{}",
            g.rows(),
            g.cols()
        );
        assert_eq!(
            (g.row_axis().count(), g.col_axis().count()),
            (g.rows(), g.cols())
        );
    }

    #[test]
    fn book_refetches_charts_only_after_changes() {
        use crate::sheet_view::load;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let (grids, w, f, prints, doc) = load(&dir.join("../../tests/fixtures/sheet_charts.xlsx"))
            .unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        let mut b = Book::from_parts(sheets, &w, f, prints, Some(doc))
            .unwrap_or_else(|| panic!("開けるはず"));
        let c = b.chart_views();
        let g0 = c.generation;
        assert_eq!(c.views.len(), 12);
        let frames: Vec<&str> = c
            .views
            .iter()
            .filter_map(|v| match &v.body {
                Body::Frame(t) => Some(t.as_str()),
                Body::List(_) => None,
            })
            .collect();
        assert_eq!(frames.len(), 7, "{frames:?}");
        assert!(frames.contains(&format!("{UNSUPPORTED_CHART}（radarChart）").as_str()));
        // 何も変えなければ取り直さない。
        assert_eq!(b.chart_views().generation, g0);
        // 値を変えると取り直す（B2 = 15）。
        b.state.sel = (1, 1);
        b.begin_edit(Some("15"));
        assert!(b.commit_edit());
        let g1 = b.chart_views().generation;
        assert_ne!(g1, g0);
        // 元に戻すでも取り直す。
        b.undo_redo(false, (HDR_W + 640.0, HDR_H + 400.0));
        assert_ne!(b.chart_views().generation, g1);
        // 別のシートに切り替えると、そのシートのグラフ。
        assert!(b.switch(1));
        assert_eq!(b.chart_views().views.len(), 1);
        assert!(b.switch(0));
        assert_eq!(b.chart_views().views.len(), 12);
    }
}
