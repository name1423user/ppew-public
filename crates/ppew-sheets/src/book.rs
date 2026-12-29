//! 開いたブックの表示用の写し（ppew-sml の `sheet_dims`・`cell_text`・`cell_input` から作る）。

use std::collections::{BTreeMap, HashMap, HashSet};

use ppew_core::layout::FontSystem;
use ppew_sml::{
    BorderSide, CellFmt, DEFAULT_COL_PX, DEFAULT_ROW_PX, HAlign as FmtAlign, Value, Workbook,
};

use crate::chart_render::{SHEET_MAX_COLS, SHEET_MAX_ROWS};
use crate::grid::{Axis, CellSource, CellStyle};
use crate::render_format::{self, Border, Borders, HAlign, Merge, apply_diff};

/// 空のシートでも出す最小の大きさ（Excel の既定に近い）。
// 50% に縮小した 2560×1400 の表でも右と下が切れない数（足りないと表の外が黒く見える）。
const MIN_ROWS: usize = 200;
const MIN_COLS: usize = 100;
/// 使っている所の先に出す空きの行・列。最後の行・列の下や右へ動けるようにする。
const SPARE_ROWS: usize = 100;
const SPARE_COLS: usize = 26;
/// shortcut: 「正確に見せる」の文字の幅で列を広げるのは、数式セルがこの数までのシート（全部を分数で
/// 計算するので、超える表は普通の文字の幅のまま。入らなければ「…」）。
const EXACT_WIDEN_MAX: usize = 2000;

/// 前の行の高さと、文字の変わった行（昇順）。`SheetGrid::finish` を参照。
type Reuse<'a> = (&'a [(u32, f64)], &'a [usize]);

#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct SheetGrid {
    rows: usize,
    cols: usize,
    /// 使用範囲（行数, 列数）。空のシートは (0, 0)。
    used: (usize, usize),
    cells: HashMap<(usize, usize), (String, String)>,
    /// 書式（条件付き書式込み）。中身・結合の左上・塗り罫線だけのセルが対象。
    styles: HashMap<(usize, usize), CellStyle>,
    merges: Vec<Merge>,
    /// `merges` の索引（結合が変わったときだけ作り直す。確定ごとの見直しでは持ち回る。SH-M5-5s10）。
    merge_ix: render_format::MergeIndex,
    /// 幅 0 の列のうち、文字があるか結合の掛かる列（昇順。描くときに幅 0 の列のまとまりを飛ばすため。SH-M5-5s17）。
    hidden_marked: Vec<usize>,
    /// 列全体の書式 `(始め, 終わり, 書式)`（0 始まり・両端を含む・列順）。
    col_fmts: Vec<(usize, usize, CellStyle)>,
    /// 行全体の書式。
    row_fmts: HashMap<usize, CellStyle>,
    ca: Axis,
    ra: Axis,
    /// 中身のあるセル（IronCalc の sheet_data にあるセル）の値。値の入力の後に、値が変わったセルだけ
    /// 文字を読み直すため（`refresh_values`）。
    vals: BTreeMap<(usize, usize), Value>,
    /// 行の高さ（手で決めた高さと、文字に合わせて広げた高さ。`ra` の元）。
    heights: Vec<(u32, f64)>,
    /// 既定と違う列の幅（`grow` で列の並びを作り直す）。
    widths: Vec<(u32, f64)>,
    /// 既定の列の幅に収まらない数値のセルと、要る幅（列を広げる元。確定ごとに全部の数値を測り直さない）。
    wide: HashMap<(usize, usize), f32>,
    /// `wide` を「正確に見せる」の文字で測った（変わったら作り直す）。
    widened: bool,
}

/// このシートの列の幅を「正確に見せる」の文字で測るか。
fn widens_exact(wb: &Workbook, cells: &HashMap<(usize, usize), (String, String)>) -> bool {
    wb.precision() == ppew_sml::Precision::ExactView
        && cells
            .values()
            .filter(|t| t.1.starts_with('='))
            .take(EXACT_WIDEN_MAX + 1)
            .count()
            <= EXACT_WIDEN_MAX
}

/// 幅を測るのに使う正確な値の文字（測らないシート・分数で計算し直せないセルは None）。
fn exact_short(
    wb: &Workbook,
    sheet: u32,
    widened: bool,
    k: (usize, usize),
    cells: &HashMap<(usize, usize), (String, String)>,
) -> Option<String> {
    (widened && cells.get(&k)?.1.starts_with('='))
        .then(|| wb.exact_text(sheet, k.0 as i32 + 1, k.1 as i32 + 1))
        .flatten()
        .map(|e| e.short)
}

/// 数値のセルが既定の列の幅に収まらなければ、要る幅（収まる・数値でないは None。`grow_rows` は
/// 既定以下の幅では広げない）。
fn wide_width(
    k: (usize, usize),
    v: &Value,
    cells: &HashMap<(usize, usize), (String, String)>,
    styles: &HashMap<(usize, usize), CellStyle>,
    exact: Option<&str>,
) -> Option<f32> {
    if !matches!(v, Value::Number(_)) {
        return None;
    }
    let text = match exact {
        Some(t) => t,
        None => &cells.get(&k)?.0,
    };
    // 循環の点と「…」のある文字は丸めて収められないので、全体の分を広げる。
    let whole = text.contains('\u{307}') || text.ends_with('…');
    let st = styles.get(&k);
    let size = st.and_then(|s| s.size).unwrap_or(12.0);
    // 「標準」の小数は丸めて収めるので、整数の部分の分だけ広げる（指数の表示は全部）。
    let text =
        match text.split_once('.') {
            Some((int, frac)) if !whole && !st.is_some_and(|s| s.fixed_fmt) => {
                if frac.contains('E') { text } else { int }
            }
            _ => text,
        };
    let need = render_format::number_width(text, size) + render_format::CELL_PAD;
    (f64::from(need.ceil()) > DEFAULT_COL_PX).then_some(need.min(render_format::MAX_GROWN_PX))
}

/// 幅 0 の列のうち、文字があるか結合の掛かる列（昇順）。列の数＋セル＋結合の数に比例（結合の幅に比例しない）。
fn hidden_marked(
    ca: &Axis,
    cells: &HashMap<(usize, usize), (String, String)>,
    merges: &[Merge],
) -> Vec<usize> {
    let n = ca.count();
    // 列ごとの「結合の始まり − 終わりの次」（足し上げるとその列に掛かる結合の数）。
    let mut d = vec![0i64; n + 1];
    for m in merges {
        if let Some(x) = d.get_mut(m.c0) {
            *x += 1;
        }
        if let Some(x) = d.get_mut((m.c1 + 1).min(n)) {
            *x -= 1;
        }
    }
    let mut text = vec![false; n];
    for (&(_, c), t) in cells {
        if let Some(x) = text.get_mut(c)
            && !t.0.is_empty()
        {
            *x = true;
        }
    }
    let mut cover = 0;
    (0..n)
        .filter(|&c| {
            cover += d[c];
            (cover > 0 || text[c]) && ca.size(c) <= 0.0
        })
        .collect()
}

/// CellFmt（pt）→ 描画用（px）。
fn to_style(f: &CellFmt, fonts: &mut FontSystem) -> CellStyle {
    let side = |s: Option<BorderSide>| {
        s.map(|s| Border {
            width: s.width,
            color: s.color,
        })
    };
    CellStyle {
        font: f
            .font_name
            .as_deref()
            .map(|n| fonts.resolve_family(n).into()),
        bold: f.bold,
        italic: f.italic,
        underline: f.underline,
        color: f.text_color,
        bg: f.fill,
        size: Some(f.size * 96.0 / 72.0),
        fixed_fmt: !f.num_fmt.eq_ignore_ascii_case("general"),
        halign: match f.h_align {
            FmtAlign::General => HAlign::General,
            FmtAlign::Left => HAlign::Left,
            FmtAlign::Center => HAlign::Center,
            FmtAlign::Right => HAlign::Right,
        },
        valign: f.v_align,
        wrap: f.wrap,
        borders: Borders {
            top: side(f.top),
            right: side(f.right),
            bottom: side(f.bottom),
            left: side(f.left),
        },
        ..CellStyle::default()
    }
}

fn merges_of(wb: &Workbook, sheet: u32) -> Vec<Merge> {
    wb.merges(sheet)
        .into_iter()
        .map(|(r0, c0, r1, c1)| Merge {
            r0: r0 as usize,
            c0: c0 as usize,
            r1: r1 as usize,
            c1: c1 as usize,
        })
        .collect()
}

/// `keep` の行（昇順。None は全部の行）のうち `r0..=r1` に入る行。
fn rows_in(keep: Option<&[u32]>, r0: u32, r1: u32) -> impl Iterator<Item = u32> + '_ {
    let some = keep.map(|k| {
        let (a, b) = (
            k.partition_point(|&r| r < r0),
            k.partition_point(|&r| r <= r1),
        );
        k.get(a..b).unwrap_or_default().iter().copied()
    });
    let all = keep.is_none().then_some(r0..=r1);
    all.into_iter().flatten().chain(some.into_iter().flatten())
}

/// 結合の行ごとの索引（行 → その行に掛かる結合の列の範囲）。`keep` の行と `(lo, hi)`（両端を含む行の範囲）の
/// 重なりだけ作る（確定ごとの見直しで、長い結合を全行に広げない。SH-M5-5s7）。
fn merge_rows(
    merges: &[Merge],
    keep: Option<&[u32]>,
    (lo, hi): (u32, u32),
) -> HashMap<u32, Vec<(u32, u32)>> {
    let mut out: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    for m in merges {
        let (r0, r1) = ((m.r0 as u32).max(lo), (m.r1 as u32).min(hi));
        if r0 <= r1 {
            for r in rows_in(keep, r0, r1) {
                out.entry(r).or_default().push((m.c0 as u32, m.c1 as u32));
            }
        }
    }
    out
}

/// 範囲 `[c0, c1]` の中で、列の範囲 `spans`（重なってよい）が埋める列の数。
fn covered(mut spans: Vec<(u32, u32)>, c0: u32, c1: u32) -> u32 {
    spans.sort_unstable();
    let (mut n, mut next) = (0, c0);
    for (a, b) in spans {
        let (a, b) = (a.max(next), b.min(c1));
        if a <= b {
            n += b - a + 1;
            next = b + 1;
        }
    }
    n
}

/// 既定の高さより高いか（grow_rows と同じ決まり）。
fn grows(h: f32) -> bool {
    f64::from(h.ceil()) > DEFAULT_ROW_PX
}

/// 文字に合わせて広げた行の高さ（`grow_rows` の結果）。`cells` は（行, 列, 文字の大きさ px, 折り返し, 表示の文字）。
/// 結合したセルは Excel と同じく数えない。表示（`from_sheet`）と保存（`auto_heights`）で同じ決まり。
/// 範囲の書式（長方形）の空のセルも、`keep` の行（昇順。None は全部）だけ数える（D-088）。
fn grown_heights<'a>(
    wb: &Workbook,
    sheet: u32,
    merges: &[Merge],
    ca: &Axis,
    cells: impl Iterator<Item = (usize, usize, f32, bool, &'a str)>,
    keep: Option<&[u32]>,
) -> Vec<(u32, f64)> {
    // 既定の高さを超えないものは grow_rows が捨てるので、結合を引く前に外す。
    let cells: Vec<(u32, u32, f32)> = cells
        .map(|(r, c, size, wrap, text)| {
            let lines = render_format::text_lines(text, size, wrap, ca.size(c));
            (
                r as u32,
                c as u32,
                lines as f32 * render_format::line_h(size),
            )
        })
        .filter(|x| grows(x.2))
        .collect();
    let rects = wide_rects(wb, sheet);
    let rows = cells
        .iter()
        .map(|x| (x.0, x.0))
        .chain(rects.iter().map(|x| (x.0, x.2)));
    let span = rows.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
    let mrows = span.map_or_else(HashMap::new, |s| merge_rows(merges, keep, s));
    let merged = |r: u32, c: u32| {
        mrows
            .get(&r)
            .is_some_and(|v| v.iter().any(|&(a, b)| a <= c && c <= b))
    };
    let need = cells
        .into_iter()
        .filter(|&(r, c, _)| !merged(r, c))
        .map(|(r, _, h)| (r, h))
        .chain(wide_need(wb, sheet, &rects, &mrows, keep));
    render_format::grow_rows(
        &wb.row_heights(sheet),
        &wb.fixed_rows(sheet),
        DEFAULT_ROW_PX,
        need,
    )
}

/// 行を広げる大きさの範囲の書式の長方形 `(上, 左, 下, 右, 1 行の高さ px)`。
fn wide_rects(wb: &Workbook, sheet: u32) -> Vec<(u32, u32, u32, u32, f32)> {
    wb.range_formats(sheet)
        .into_iter()
        .map(|(r0, c0, r1, c1, f)| (r0, c0, r1, c1, render_format::line_h(f.size * 96.0 / 72.0)))
        .filter(|x| grows(x.4))
        .collect()
}

/// 範囲の書式（長方形）の空のセルが要る行の高さ（行, px）。空の文字は折り返しに依らず 1 行。
/// 行を広げない大きさの長方形は `rects` に入らず行をなめない（太字・塗りだけの広い範囲で速さを落とさない）。
/// 長方形の中で、セルか結合で全部埋まった行は数えない（長方形が効く空のセルが無い）。
/// なめるのは `keep` の行と長方形の重なりだけ。`mrows` は `merge_rows` の索引。
fn wide_need(
    wb: &Workbook,
    sheet: u32,
    rects: &[(u32, u32, u32, u32, f32)],
    mrows: &HashMap<u32, Vec<(u32, u32)>>,
    keep: Option<&[u32]>,
) -> Vec<(u32, f32)> {
    if rects.is_empty() {
        return Vec::new();
    }
    // `keep` の行の、セルのある列（確定ごとの見直しで長方形の全セルを集めない）。
    let mut real: HashMap<u32, Vec<u32>> = HashMap::new();
    for (r, c) in wb.non_empty_cells(sheet) {
        if keep.is_none_or(|k| k.binary_search(&r).is_ok()) {
            real.entry(r).or_default().push(c);
        }
    }
    let mut out = Vec::new();
    for &(r0, c0, r1, c1, h) in rects {
        let empty_left = |r: u32| {
            let (cs, ms) = (real.get(&r), mrows.get(&r));
            if cs.is_none() && ms.is_none() {
                return true;
            }
            let spans = cs.into_iter().flatten().map(|&c| (c, c));
            let spans = spans.chain(ms.into_iter().flatten().copied()).collect();
            covered(spans, c0, c1) < c1 - c0 + 1
        };
        out.extend(
            rows_in(keep, r0, r1)
                .filter(|&r| empty_left(r))
                .map(|r| (r, h)),
        );
    }
    out
}

/// 往復保存に渡す、表示で広げた行の高さ（シート, 0 始まりの行, px。D-064）。
/// ppew-sml が書くのは編集した行（`edited_rows`）だけなので、その行だけ測る（SH-M5-4e2）。
/// 高さを手で決めた・隠した行は渡さない。
pub fn auto_heights(wb: &Workbook) -> Vec<(u32, u32, f64)> {
    heights_where(wb, Some(&wb.edited_rows()))
}

/// `keep`（シート, 行）の行（シート・行の順。None は全部の行）だけ測る。行の高さはその行のいちばん高い
/// セルで決まるので、行の全セルを測る。
pub(crate) fn heights_where(wb: &Workbook, keep: Option<&[(u32, u32)]>) -> Vec<(u32, u32, f64)> {
    let mut out = Vec::new();
    for sheet in 0..wb.sheet_names().len() as u32 {
        let rows: Option<Vec<u32>> =
            keep.map(|k| k.iter().filter(|x| x.0 == sheet).map(|x| x.1).collect());
        if rows.as_ref().is_some_and(Vec::is_empty) {
            continue;
        }
        let rows = rows.as_deref();
        let fixed = wb.fixed_rows(sheet);
        let want = |r: u32| {
            rows.is_none_or(|k| k.binary_search(&r).is_ok()) && fixed.binary_search(&r).is_err()
        };
        // 先に行で絞ってから文字と書式を読む（全セルを読むと 5000×20 で約 83ms）。
        // 書式だけのセル（styled_cells）は non_empty_cells に入っている。長方形の空の位置は wide_need が数える
        // （styled_cells は長方形の位置を全部並べるので呼ばない。SH-M5-5s7）。
        let keys: Vec<(u32, u32)> = wb
            .non_empty_cells(sheet)
            .filter(|&(r, _)| want(r))
            .collect();
        if keys.is_empty() && wb.range_formats(sheet).is_empty() {
            continue;
        }
        let merges = merges_of(wb, sheet);
        let cells: Vec<_> = keys
            .into_iter()
            .filter_map(|(r, c)| {
                let (size, wrap, _) = wb.cell_height_style(sheet, r, c);
                let px = size * 96.0 / 72.0;
                // 折り返さない文字は文字に依らず 1 行。既定の高さを超えないなら文字を読まない（太字だけの
                // 広い範囲で 10 万セルの文字を読み直さない。SH-M5-5s7）。
                if !wrap && !grows(render_format::line_h(px)) {
                    return None;
                }
                let text = if wrap {
                    wb.cell_text(sheet, r as i32 + 1, c as i32 + 1)
                } else {
                    String::new()
                };
                Some((r as usize, c as usize, px, wrap, text))
            })
            .collect();
        // 列の数は from_sheet と同じ（使用範囲・文字のあるセル・最小の大きさの大きい方）。
        // 絞ったセルだけで求めてよい: 列の幅は列の数より手前なら数に依らず、幅を使う折り返しの文字のセルは
        // 必ず手前に入る（空の文字・折り返さない文字は幅に依らず1行）。
        let uc = cells
            .iter()
            .filter(|x| !x.4.is_empty())
            .map(|x| x.1 + 1)
            .max()
            .unwrap_or(0);
        let mc = usize::try_from(wb.sheet_dims(sheet).1).unwrap_or(0);
        let ca = Axis::new(
            (mc.max(uc) + SPARE_COLS).clamp(MIN_COLS, SHEET_MAX_COLS),
            DEFAULT_COL_PX as f32,
            &wb.col_widths(sheet),
        );
        let it = cells
            .iter()
            .map(|(r, c, s, w, t)| (*r, *c, *s, *w, t.as_str()));
        out.extend(
            grown_heights(wb, sheet, &merges, &ca, it, rows)
                .into_iter()
                .filter(|&(r, _)| want(r))
                .map(|(r, h)| (sheet, r, h)),
        );
    }
    out
}

/// セルを1つ読んで写しに入れる（文字・入力が空なら `cells` から外す。書式は条件付き書式込み）。
fn read_cell(
    wb: &Workbook,
    sheet: u32,
    fonts: &mut FontSystem,
    (r, c): (usize, usize),
    cells: &mut HashMap<(usize, usize), (String, String)>,
    styles: &mut HashMap<(usize, usize), CellStyle>,
) {
    let (r1, c1) = (r as i32 + 1, c as i32 + 1);
    let text = wb.cell_text(sheet, r1, c1);
    let input = wb.cell_input(sheet, r1, c1);
    if text.is_empty() && input.is_empty() {
        cells.remove(&(r, c));
    } else {
        cells.insert((r, c), (text, input));
    }
    let mut st = to_style(&wb.cell_style(sheet, r as u32, c as u32), fonts);
    // shortcut: 条件付き書式は読み込み時に全セル分を評価する。編集の入口ができたら見える範囲だけ再評価に変える。
    if let Some(d) = wb.conditional_format(sheet, r as u32, c as u32) {
        st = apply_diff(st, &d);
    }
    styles.insert((r, c), st);
}

impl SheetGrid {
    /// まだ作っていないシートの仮の写し（中身なし・既定の大きさ）。表示する前に `from_sheet` で作り直す。
    pub(crate) fn empty() -> Self {
        Self {
            rows: MIN_ROWS,
            cols: MIN_COLS,
            used: (0, 0),
            cells: HashMap::new(),
            styles: HashMap::new(),
            merges: Vec::new(),
            merge_ix: render_format::MergeIndex::default(),
            hidden_marked: Vec::new(),
            col_fmts: Vec::new(),
            row_fmts: HashMap::new(),
            ca: Axis::new(MIN_COLS, DEFAULT_COL_PX as f32, &[]),
            ra: Axis::new(MIN_ROWS, DEFAULT_ROW_PX as f32, &[]),
            vals: BTreeMap::new(),
            heights: Vec::new(),
            widths: Vec::new(),
            wide: HashMap::new(),
            widened: false,
        }
    }

    pub fn from_workbook(wb: &Workbook, fonts: &mut FontSystem) -> Vec<(String, SheetGrid)> {
        (0..wb.sheet_names().len())
            .zip(wb.sheet_names())
            .map(|(i, n)| (n, Self::from_sheet(wb, i as u32, fonts)))
            .collect()
    }

    pub(crate) fn from_sheet(wb: &Workbook, sheet: u32, fonts: &mut FontSystem) -> Self {
        let merges = merges_of(wb, sheet);
        let mut cells = HashMap::new();
        let mut styles = HashMap::new();
        let keys = wb
            .non_empty_cells(sheet)
            .map(|(r, c)| (r as usize, c as usize))
            .chain(merges.iter().map(|m| (m.r0, m.c0)))
            // 値の無い塗り・罫線だけのセル。
            .chain(
                wb.styled_cells(sheet)
                    .into_iter()
                    .map(|(r, c)| (r as usize, c as usize)),
            );
        for k in keys {
            read_cell(wb, sheet, fonts, k, &mut cells, &mut styles);
        }
        let vals: BTreeMap<_, _> = wb
            .non_empty_cells(sheet)
            .map(|(r, c)| {
                let k = (r as usize, c as usize);
                (k, wb.value(sheet, r as i32 + 1, c as i32 + 1))
            })
            .collect();
        let widened = widens_exact(wb, &cells);
        let wide = vals
            .iter()
            .filter_map(|(&k, v)| {
                let exact = exact_short(wb, sheet, widened, k, &cells);
                Some((k, wide_width(k, v, &cells, &styles, exact.as_deref())?))
            })
            .collect();
        Self::finish(wb, sheet, fonts, merges, cells, styles, vals, wide, None)
    }

    /// 値の入力（`SetInput`・`SetInputs`）の後に、写しを変わったところだけ直す。`edited` は入力したセル
    /// （0 始まり）。入力したセル以外は入力・書式が変わらず、数値の形式も変わらないので、表示の文字は
    /// 値が変わったときだけ変わる。条件付き書式のあるシート（値で書式が変わる）と、中身のあるセルが
    /// 入力したセルの外で増減した（スピルなど）ときは直さずに false（呼び手が `from_sheet` で作り直す）。
    pub(crate) fn refresh_values(
        &mut self,
        wb: &Workbook,
        sheet: u32,
        fonts: &mut FontSystem,
        edited: &[(usize, usize)],
    ) -> bool {
        if !wb.cond_formats(sheet).is_empty() {
            return false;
        }
        let others = self.vals.len() - edited.iter().filter(|k| self.vals.contains_key(k)).count();
        // 貼り付けなどで入力が多くても、セルの数との掛け算にしない。
        let mut typed = edited.to_vec();
        typed.sort_unstable();
        // 幅を測り直すセル（入力したセルと、値の変わったセル）。
        let mut moved = edited.to_vec();
        let (mut seen, mut present) = (0, HashSet::new());
        // 文字が変わった行（高さを計り直す）。
        let mut touched: Vec<usize> = edited.iter().map(|k| k.0).collect();
        // 本のセルも写しの値も行・列の順なので、並べて進める（1件ごとに引くと 10 万セルで数 ms。AC-032）。
        let mut olds = self.vals.iter_mut().peekable();
        for ((r, c), v) in wb.cell_values(sheet) {
            let k = (r as usize, c as usize);
            if typed.binary_search(&k).is_ok() {
                present.insert(k);
                continue;
            }
            while olds.next_if(|(o, _)| **o < k).is_some() {}
            let Some((_, old)) = olds.next_if(|(o, _)| **o == k) else {
                return false;
            };
            seen += 1;
            if *old != v {
                let (r1, c1) = (r as i32 + 1, c as i32 + 1);
                *old = v;
                touched.push(k.0);
                moved.push(k);
                let (text, input) = (wb.cell_text(sheet, r1, c1), wb.cell_input(sheet, r1, c1));
                if text.is_empty() && input.is_empty() {
                    self.cells.remove(&k);
                } else {
                    self.cells.insert(k, (text, input));
                }
            }
        }
        if seen != others {
            return false;
        }
        touched.sort_unstable();
        touched.dedup();
        for &k in edited {
            let is_key = present.contains(&k) || self.merge_ix.starts_at(k.0, k.1);
            if present.contains(&k) {
                let v = wb.value(sheet, k.0 as i32 + 1, k.1 as i32 + 1);
                self.vals.insert(k, v);
            } else {
                self.vals.remove(&k);
            }
            if is_key {
                read_cell(wb, sheet, fonts, k, &mut self.cells, &mut self.styles);
            } else {
                self.cells.remove(&k);
                self.styles.remove(&k);
            }
        }
        // 正確な値は、参照先の値が同じでも式しだいで変わる: 広げるシートは数式のセルを全部測り直す。
        if widens_exact(wb, &self.cells) != self.widened {
            return false;
        }
        if self.widened {
            let formulas = self.cells.iter().filter(|(_, t)| t.1.starts_with('='));
            moved.extend(formulas.map(|(&k, _)| k));
        }
        for k in moved {
            let need = self.vals.get(&k).and_then(|v| {
                let exact = exact_short(wb, sheet, self.widened, k, &self.cells);
                wide_width(k, v, &self.cells, &self.styles, exact.as_deref())
            });
            match need {
                Some(w) => self.wide.insert(k, w),
                None => self.wide.remove(&k),
            };
        }
        let merge_ix = std::mem::take(&mut self.merge_ix);
        *self = Self::finish(
            wb,
            sheet,
            fonts,
            std::mem::take(&mut self.merges),
            std::mem::take(&mut self.cells),
            std::mem::take(&mut self.styles),
            std::mem::take(&mut self.vals),
            std::mem::take(&mut self.wide),
            Some((&std::mem::take(&mut self.heights), &touched)),
        );
        self.merge_ix = merge_ix;
        true
    }

    /// セルを読んだ後の残り: 使用範囲・行と列の大きさ（文字に合わせて広げた行の高さ）・列と行の書式。
    /// `reuse` が `(前の行の高さ, 文字の変わった行（昇順）)` なら、それ以外の行は前の高さのまま（中身も書式も同じ）。
    #[allow(clippy::too_many_arguments)]
    fn finish(
        wb: &Workbook,
        sheet: u32,
        fonts: &mut FontSystem,
        merges: Vec<Merge>,
        cells: HashMap<(usize, usize), (String, String)>,
        styles: HashMap<(usize, usize), CellStyle>,
        vals: BTreeMap<(usize, usize), Value>,
        wide: HashMap<(usize, usize), f32>,
        reuse: Option<Reuse>,
    ) -> Self {
        let (mr, mc) = wb.sheet_dims(sheet);
        let (mr, mc) = (
            usize::try_from(mr).unwrap_or(0),
            usize::try_from(mc).unwrap_or(0),
        );
        let (ur, uc) = cells
            .keys()
            .fold((0, 0), |(ur, uc): (usize, usize), &(r, c)| {
                (ur.max(r + 1), uc.max(c + 1))
            });
        let rows = (mr.max(ur) + SPARE_ROWS).clamp(MIN_ROWS, SHEET_MAX_ROWS);
        let cols = (mc.max(uc) + SPARE_COLS).clamp(MIN_COLS, SHEET_MAX_COLS);
        // 幅を決めていない列は、数値が全部見える幅に広げる（Excel は入力で広げる。ファイルには書かない）。
        // shortcut: 結合セルは見ない。上限 MAX_GROWN_PX を超える数値は指数か `###`。
        let explicit = wb.col_widths(sheet);
        let fixed: Vec<u32> = explicit.iter().map(|w| w.0).collect();
        let widths = render_format::grow_rows(
            &explicit,
            &fixed,
            DEFAULT_COL_PX,
            wide.iter().map(|(k, &w)| (k.1 as u32, w)),
        );
        let ca = Axis::new(cols, DEFAULT_COL_PX as f32, &widths);
        // 文字の大きさ・折り返しに合わせて行を広げる。
        let keep: Option<Vec<u32>> =
            reuse.map(|(_, rows)| rows.iter().map(|&r| r as u32).collect());
        let mut heights = grown_heights(
            wb,
            sheet,
            &merges,
            &ca,
            styles
                .iter()
                .filter(|(k, _)| reuse.is_none_or(|(_, rows)| rows.binary_search(&k.0).is_ok()))
                .map(|(&(r, c), st)| {
                    let text = cells.get(&(r, c)).map_or("", |t| t.0.as_str());
                    (r, c, st.size.unwrap_or(12.0), st.wrap, text)
                }),
            keep.as_deref(),
        );
        if let Some((old, rows)) = reuse {
            let kept = |h: &&(u32, f64)| rows.binary_search(&(h.0 as usize)).is_err();
            heights.retain(|h| !kept(&h));
            heights.extend(old.iter().filter(kept));
            heights.sort_by_key(|h| h.0);
        }
        // 使用範囲の外にあるグラフも見えるよう、アンカーの終わりまで延ばす（範囲は読まない）。
        let ra = Axis::new(rows, DEFAULT_ROW_PX as f32, &heights);
        let (er, ec) = crate::chart_render::charts_extent(&wb.chart_anchors(sheet), &ca, &ra);
        let (rows, cols) = (rows.max(er), cols.max(ec));
        let ca = Axis::new(cols, DEFAULT_COL_PX as f32, &widths);
        let col_fmts = wb
            .col_formats(sheet)
            .iter()
            .map(|(a, b, f)| (*a as usize, *b as usize, to_style(f, fonts)))
            .collect();
        let row_fmts = wb
            .row_formats(sheet)
            .iter()
            .map(|(r, f)| (*r as usize, to_style(f, fonts)))
            .collect();
        let hidden_marked = hidden_marked(&ca, &cells, &merges);
        let widened = widens_exact(wb, &cells);
        Self {
            rows,
            cols,
            used: (ur, uc),
            hidden_marked,
            // 確定ごとの見直し（`reuse`）では結合は変わらないので、呼び手が前の索引を戻す。
            merge_ix: if reuse.is_none() {
                render_format::MergeIndex::new(&merges)
            } else {
                render_format::MergeIndex::default()
            },
            cells,
            styles,
            col_fmts,
            row_fmts,
            ca,
            ra: Axis::new(rows, DEFAULT_ROW_PX as f32, &heights),
            merges,
            vals,
            heights,
            wide,
            widened,
            widths,
        }
    }

    /// `at`（0 始まり）とその先の空きまで表を延ばす（番地の欄で飛ぶ・選んだ所を残す）。
    pub(crate) fn grow(&mut self, at: (usize, usize)) {
        if at.0 >= self.rows {
            self.rows = (at.0 + 1 + SPARE_ROWS).min(SHEET_MAX_ROWS).max(self.rows);
            self.ra = Axis::new(self.rows, DEFAULT_ROW_PX as f32, &self.heights);
        }
        if at.1 >= self.cols {
            self.cols = (at.1 + 1 + SPARE_COLS).min(SHEET_MAX_COLS).max(self.cols);
            self.ca = Axis::new(self.cols, DEFAULT_COL_PX as f32, &self.widths);
        }
    }
}

impl SheetGrid {
    /// PDF・印刷の書き出し用: 画面と同じく、分数で計算し直せるセルの文字を置き換える。
    /// 全部の数式セルを見る（大きい表は重いので、画面は見えるセルだけを `Book::plan` で置き換える）。
    pub(crate) fn show_exact(&mut self, wb: &Workbook, sheet: u32) {
        for (&(r, c), t) in &mut self.cells {
            if t.1.starts_with('=')
                && let Some(e) = wb.exact_text(sheet, r as i32 + 1, c as i32 + 1)
            {
                t.0 = e.short;
            }
        }
    }
}

impl CellSource for SheetGrid {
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
    fn merges(&self) -> &[Merge] {
        &self.merges
    }
    fn merge_at(&self, row: usize, col: usize) -> Option<Merge> {
        self.merge_ix.at(row, col)
    }
    fn next_drawn_col(&self, c: usize) -> usize {
        // 幅のある次の列（`at` は幅 0 の列を飛ばす）と、幅 0 で印のある次の列の早い方。
        let shown = self.ca.at(self.ca.start(c)).unwrap_or(self.ca.count());
        let i = self.hidden_marked.partition_point(|&k| k < c);
        self.hidden_marked.get(i).map_or(shown, |&k| k.min(shown))
    }
    fn value(&self, row: usize, col: usize) -> String {
        self.cells
            .get(&(row, col))
            .map(|c| c.0.clone())
            .unwrap_or_default()
    }
    fn number(&self, row: usize, col: usize) -> Option<f64> {
        match self.vals.get(&(row, col)) {
            Some(Value::Number(n)) => Some(*n),
            _ => None,
        }
    }
    fn used(&self) -> (usize, usize) {
        self.used
    }
    fn filled(&self, rows: (usize, usize), cols: (usize, usize)) -> Vec<(usize, usize)> {
        let mut v: Vec<_> = self
            .cells
            .keys()
            .filter(|k| (rows.0..=rows.1).contains(&k.0) && (cols.0..=cols.1).contains(&k.1))
            .copied()
            .collect();
        v.sort_unstable();
        v
    }
    /// セルの書式 > 行の書式 > 列の書式（Excel と同じ順）。
    fn style(&self, row: usize, col: usize) -> CellStyle {
        let col_fmt = || {
            let i = self.col_fmts.partition_point(|f| f.1 < col);
            self.col_fmts.get(i).filter(|f| f.0 <= col).map(|f| &f.2)
        };
        self.styles
            .get(&(row, col))
            .or_else(|| self.row_fmts.get(&row))
            .or_else(col_fmt)
            .cloned()
            .unwrap_or_default()
    }
    fn input(&self, row: usize, col: usize) -> String {
        self.cells
            .get(&(row, col))
            .map(|c| c.1.clone())
            .unwrap_or_default()
    }
    /// 持っているセル・書式と、行・列全体の書式×見える行・列だけを回す（全マスは回さない）。
    /// 大きさ 0 の行・列（非表示）の行・列全体の書式は印刷しない（Excel と同じ）。
    fn marked(
        &self,
        rows: std::ops::Range<usize>,
        cols: std::ops::Range<usize>,
        limit: usize,
    ) -> Option<Vec<(usize, usize)>> {
        let inside = |&(r, c): &(usize, usize)| rows.contains(&r) && cols.contains(&c);
        let mut set: HashSet<(usize, usize)> = HashSet::new();
        let mut add = |p: (usize, usize)| {
            set.insert(p);
            set.len() <= limit
        };
        for &p in self.cells.keys().chain(self.styles.keys()) {
            if inside(&p) && !add(p) {
                return None;
            }
        }
        let vis_cols: Vec<usize> = cols.clone().filter(|&c| self.ca.size(c) > 0.0).collect();
        for &r in self.row_fmts.keys() {
            if rows.contains(&r) && self.ra.size(r) > 0.0 {
                for &c in &vis_cols {
                    if !add((r, c)) {
                        return None;
                    }
                }
            }
        }
        let fmt_cols: Vec<usize> = vis_cols
            .iter()
            .copied()
            .filter(|&c| {
                let i = self.col_fmts.partition_point(|f| f.1 < c);
                self.col_fmts.get(i).is_some_and(|f| f.0 <= c)
            })
            .collect();
        if !fmt_cols.is_empty() {
            for r in rows.clone().filter(|&r| self.ra.size(r) > 0.0) {
                for &c in &fmt_cols {
                    if !add((r, c)) {
                        return None;
                    }
                }
            }
        }
        let mut v: Vec<_> = set.into_iter().collect();
        v.sort_unstable();
        Some(v)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_sheet_covers_a_wide_window_at_half_zoom() {
        let g = SheetGrid::empty();
        assert!(g.col_axis().total() * 0.5 >= 2560.0);
        assert!(g.row_axis().total() * 0.5 >= 1400.0);
    }

    #[test]
    fn marked_row_and_col_formats() {
        let fill = CellStyle {
            bg: Some(0x112233),
            ..CellStyle::default()
        };
        let mut g = SheetGrid::empty();
        // 4 行 × 5 列。列 3 は幅 0、行 2 は高さ 0（非表示）。
        g.ca = Axis::new(5, 64.0, &[(3, 0.0)]);
        g.ra = Axis::new(4, 20.0, &[(2, 0.0)]);
        g.row_fmts.insert(1, fill.clone());
        g.row_fmts.insert(2, fill.clone()); // 非表示の行
        g.col_fmts = vec![(3, 4, fill.clone())]; // 列 3 は非表示
        g.cells.insert((0, 0), ("x".into(), "x".into()));
        g.cells.insert((2, 0), ("h".into(), "h".into())); // 非表示の行でも中身は残す
        let want = vec![
            (0, 0),
            (0, 4),
            (1, 0),
            (1, 1),
            (1, 2),
            (1, 4),
            (2, 0),
            (3, 4),
        ];
        assert_eq!(g.marked(0..4, 0..5, 8), Some(want));
        assert_eq!(g.marked(0..4, 0..5, 7), None); // 列の書式の回で超える
        assert_eq!(g.marked(0..4, 0..5, 3), None); // 行の書式の回で超える
        assert_eq!(g.marked(0..1, 0..1, 1), Some(vec![(0, 0)]));
        assert_eq!(g.marked(0..1, 0..1, 0), None); // 持っているセルの回で超える
        assert_eq!(g.marked(3..4, 0..3, 0), Some(vec![]));
    }

    #[test]
    fn marked_matches_full_scan() {
        for name in ["style_basic.xlsx", "calc_basic.xlsx", "cond_basic.xlsx"] {
            let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
            let wb = ppew_sml::open_bytes(&std::fs::read(path).unwrap()).unwrap();
            for (_, g) in SheetGrid::from_workbook(&wb, &mut FontSystem::bundled_only()) {
                let (rows, cols) = (0..g.rows(), 0..g.cols());
                let want: Vec<_> = rows
                    .clone()
                    .flat_map(|r| cols.clone().map(move |c| (r, c)))
                    .filter(|&(r, c)| {
                        !g.value(r, c).is_empty() || g.style(r, c) != CellStyle::default()
                    })
                    .collect();
                let n = want.len();
                assert_eq!(
                    g.marked(rows.clone(), cols.clone(), n),
                    Some(want),
                    "{name}"
                );
                if n > 0 {
                    assert_eq!(g.marked(rows, cols, n - 1), None, "{name}");
                }
            }
        }
    }

    #[test]
    fn fixture_shows_constants_and_used_range() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/calc_basic.xlsx"
        );
        let wb = ppew_sml::open_bytes(&std::fs::read(path).unwrap()).unwrap();
        let grids = SheetGrid::from_workbook(&wb, &mut FontSystem::bundled_only());
        let (_, g) = &grids[0];
        let (mr, mc) = wb.sheet_dims(0);
        assert!(g.used().0 <= mr as usize && g.used().1 <= mc as usize);
        assert!(g.used() != (0, 0));
        let any = (0..mr)
            .flat_map(|r| (0..mc).map(move |c| (r, c)))
            .any(|(r, c)| {
                g.value(r as usize, c as usize) == wb.cell_text(0, r + 1, c + 1)
                    && !g.value(r as usize, c as usize).is_empty()
            });
        assert!(any);
    }

    fn open(name: &str) -> Workbook {
        let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        ppew_sml::open_bytes(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn to_style_maps_every_field() {
        let side = |w, c| {
            Some(BorderSide {
                width: w,
                color: c,
                style: ppew_sml::LineStyle::Thin,
            })
        };
        let f = CellFmt {
            bold: true,
            italic: true,
            underline: true,
            size: 12.0,
            font_name: Some("Arial".into()),
            text_color: Some(0x112233),
            fill: Some(0x445566),
            h_align: FmtAlign::Center,
            wrap: true,
            top: side(1.0, 1),
            right: side(2.0, 2),
            bottom: side(3.0, 3),
            left: side(4.0, 4),
            ..CellFmt::default()
        };
        let mut fonts = FontSystem::bundled_only();
        let family = fonts.resolve_family("Arial");
        let bd = |w, c| Some(Border { width: w, color: c });
        let want = CellStyle {
            font: Some(family.into()),
            bold: true,
            italic: true,
            underline: true,
            color: Some(0x112233),
            bg: Some(0x445566),
            size: Some(16.0), // 12pt = 16px
            halign: HAlign::Center,
            wrap: true,
            borders: Borders {
                top: bd(1.0, 1),
                right: bd(2.0, 2),
                bottom: bd(3.0, 3),
                left: bd(4.0, 4),
            },
            ..CellStyle::default()
        };
        assert_eq!(to_style(&f, &mut fonts), want);
    }

    #[test]
    fn sizes_and_formula_input() {
        let wb = open("calc_basic.xlsx");
        let (_, g) = &SheetGrid::from_workbook(&wb, &mut FontSystem::bundled_only())[0];
        assert_eq!((g.rows(), g.cols()), (MIN_ROWS, MIN_COLS));
        assert_eq!(g.input(1, 0), "=A1+B1");
        assert_eq!(g.value(1, 0), "13");
        assert_eq!(g.input(50, 20), "");
    }

    #[test]
    fn used_range_counts_text_or_input_only() {
        // E1 は値の無い塗り・罫線だけのセル。使用範囲に入れない。
        let mut wb = open("cond_basic.xlsx");
        let (_, g) = &SheetGrid::from_workbook(&wb, &mut FontSystem::bundled_only())[0];
        assert_eq!(g.used(), (4, 4));
        assert_ne!(g.style(0, 4), CellStyle::default());
        // 空文字を返す数式（表示は空・入力はある）は使用範囲に入る。
        wb.set_input(0, 10, 10, "=\"\"").unwrap();
        let (_, g) = &SheetGrid::from_workbook(&wb, &mut FontSystem::bundled_only())[0];
        assert_eq!(g.value(9, 9), "");
        assert_eq!(g.input(9, 9), "=\"\"");
        assert_eq!(g.used(), (10, 10));
    }

    #[test]
    fn style_fixture_imports_format_merge_and_sizes() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/style_basic.xlsx"
        );
        let wb = ppew_sml::open_bytes(&std::fs::read(path).unwrap()).unwrap();
        let (_, g) = &SheetGrid::from_workbook(&wb, &mut FontSystem::bundled_only())[0];
        assert!(g.style(0, 0).bold); // A1
        assert_eq!(
            g.merges(),
            &[Merge {
                r0: 2,
                c0: 0,
                r1: 3,
                c1: 1
            }]
        );
        assert_eq!(g.col_axis().size(1), 145.0);
        assert_eq!(g.col_axis().size(0), 64.0);
        assert_eq!(g.row_axis().size(1), 40.0);
        // 1 行目は ht が無く、B1 の 14pt（18.67px * 1.3 = 24.3）に合わせて広げる（Excel の 18.75pt）。
        assert_eq!(g.row_axis().size(0), 25.0);
        assert_eq!(g.row_axis().size(2), 20.0);
        assert_eq!(g.used(), (3, 4));
    }

    fn put(wb: &mut Workbook, row: i32, col: i32, text: &str) -> Vec<(usize, usize)> {
        let a = wb
            .apply(ppew_sml::Edit::SetInput {
                sheet: 0,
                row,
                col,
                text: text.into(),
            })
            .unwrap();
        a.cells
            .iter()
            .map(|&(_, r, c)| ((r - 1) as usize, (c - 1) as usize))
            .collect()
    }

    /// 「正確に見せる」の点が見えるように列を広げるのは、数式セルが 2000 までのシートだけ。
    #[test]
    fn exact_view_widens_columns_only_up_to_2000_formulas() {
        let seventh = |n: i32| {
            let mut wb = ppew_sml::new_workbook().unwrap();
            wb.apply(ppew_sml::Edit::SetInputs {
                sheet: 0,
                cells: (1..=n).map(|r| (r, 1, "=1/7".into())).collect(),
            })
            .unwrap();
            wb
        };
        let mut fonts = FontSystem::bundled_only();
        let width = |wb: &Workbook, fonts: &mut FontSystem| {
            SheetGrid::from_sheet(wb, 0, fonts).col_axis().size(0)
        };
        let mut wb = seventh(2000);
        assert_eq!(width(&wb, &mut fonts), 64.0);
        let mut g = SheetGrid::from_sheet(&wb, 0, &mut fonts);
        wb.set_precision(ppew_sml::Precision::ExactView).unwrap();
        assert!(width(&wb, &mut fonts) > 64.0);
        // 設定が変わった写しは直さずに作り直す。
        assert!(!g.refresh_values(&wb, 0, &mut fonts, &[]));
        // 2001 個目の数式で広げなくなる（作り直し）。
        let mut g = SheetGrid::from_sheet(&wb, 0, &mut fonts);
        let edited = put(&mut wb, 2001, 1, "=1/7");
        assert!(!g.refresh_values(&wb, 0, &mut fonts, &edited));
        assert_eq!(width(&wb, &mut fonts), 64.0);
        let mut wb = seventh(2001);
        wb.set_precision(ppew_sml::Precision::ExactView).unwrap();
        assert_eq!(width(&wb, &mut fonts), 64.0);
    }

    /// 値の入力の後に直した写しは、作り直した写しと同じ（AC-032 の速い道で正しさを落とさない）。
    #[test]
    fn refresh_values_matches_rebuild() {
        let mut wb = open("calc_basic.xlsx");
        let mut fonts = FontSystem::bundled_only();
        wb.apply(ppew_sml::Edit::SetFormat {
            sheet: 0,
            range: (12, 2, 12, 2),
            change: ppew_sml::FormatChange {
                wrap: Some(true),
                ..Default::default()
            },
        })
        .unwrap();
        let mut g = SheetGrid::from_sheet(&wb, 0, &mut fonts);
        let long = "折り返す長い文字 ".repeat(20);
        for (r, c, text) in [
            (12, 2, long.trim()), // 折り返しで行が広がる（以後の入力でも広いまま）
            (1, 1, "20"),         // 依存する数式（A2・D2・B3 など）の値が変わる
            (1, 2, "0"),          // D2 が #DIV/0! に
            (1, 2, "abc"),        // #DIV/0! → #VALUE!（値が無いまま別のエラー）
            (40, 30, "x"),        // 使用範囲の外（行・列が増える）
            (40, 30, ""),         // 最後のセルを消す（縮む）
            (4, 3, "10%"),        // 数値の形式が付く
            (4, 3, "=A1*2"),      // 定数 → 数式
            (4, 3, ""),
            (2, 5, "5"),     // 数式 → 定数
            (12, 2, "短い"), // 行が戻る
        ] {
            let edited = put(&mut wb, r, c, text);
            assert!(g.refresh_values(&wb, 0, &mut fonts, &edited), "{text}");
            assert_eq!(g, SheetGrid::from_sheet(&wb, 0, &mut fonts), "{text}");
            let wide = text != "短い";
            assert_eq!(
                g.row_axis().size(11) > DEFAULT_ROW_PX as f32,
                wide,
                "{text}"
            );
        }
        assert_eq!(g.value(1, 3), "#VALUE!");
    }

    /// 再計算で値の変わるセル（連鎖・別シート経由・スピル・揮発・INDIRECT）と、列幅が広がる・縮む入力でも、
    /// 直した写しは作り直した写しと同じ。
    #[test]
    fn refresh_values_follows_recalculation() {
        let mut wb = ppew_sml::new_workbook().unwrap();
        let mut fonts = FontSystem::bundled_only();
        wb.apply(ppew_sml::Edit::AddSheet {
            at: 1,
            name: Some("other".into()),
        })
        .unwrap();
        wb.apply(ppew_sml::Edit::SetInputs {
            sheet: 1,
            cells: vec![(1, 1, "=Sheet1!A1*1000000000".into())],
        })
        .unwrap();
        for (c, f) in [
            (1, "1"),
            (2, "=other!A1"),
            (3, "=B1*1000"),
            (4, "=INDIRECT(\"A1\")*123456789012"),
            (5, "=RAND()"),
            (6, "=SEQUENCE(3,1,A1)"),
        ] {
            put(&mut wb, 1, c, f);
        }
        let mut g = SheetGrid::from_sheet(&wb, 0, &mut fonts);
        assert!(g.col_axis().size(1) > DEFAULT_COL_PX as f32);
        for (r, c, text) in [
            (1, 1, "123456789"), // 連鎖の列が広がる
            (1, 1, "2"),         // 縮む
            (1, 1, "abc"),       // 数値が無くなる
            (1, 1, ""),
            (1, 1, "7"),
            (2, 8, "'=A1"),           // = で始まる文字
            (2, 8, "99999999999999"), // 入力したセルが広い
            (2, 8, "1"),
            (1, 3, "5"), // 数式を定数に
        ] {
            let edited = put(&mut wb, r, c, text);
            assert!(g.refresh_values(&wb, 0, &mut fonts, &edited), "{text}");
            assert_eq!(g, SheetGrid::from_sheet(&wb, 0, &mut fonts), "{text}");
        }
    }

    /// スピルで入力したセルの外に中身が増えた・条件付き書式のあるシートは直さない（作り直す）。
    #[test]
    fn refresh_values_declines_spill_and_conditional_format() {
        let mut wb = open("calc_basic.xlsx");
        let mut fonts = FontSystem::bundled_only();
        let mut g = SheetGrid::from_sheet(&wb, 0, &mut fonts);
        let edited = put(&mut wb, 20, 1, "=SEQUENCE(3)");
        assert_eq!(wb.cell_text(0, 22, 1), "3");
        assert!(!g.refresh_values(&wb, 0, &mut fonts, &edited));
        let mut g = SheetGrid::from_sheet(&wb, 0, &mut fonts);
        // スピルが縮む: 直すなら作り直しと同じ
        let edited = put(&mut wb, 20, 1, "=SEQUENCE(1)");
        assert_eq!(wb.cell_text(0, 22, 1), "");
        if g.refresh_values(&wb, 0, &mut fonts, &edited) {
            assert_eq!(g, SheetGrid::from_sheet(&wb, 0, &mut fonts));
        }

        let mut wb = open("cond_basic.xlsx");
        assert!(!wb.cond_formats(0).is_empty());
        let mut g = SheetGrid::from_sheet(&wb, 0, &mut fonts);
        let edited = put(&mut wb, 1, 1, "1");
        assert!(!g.refresh_values(&wb, 0, &mut fonts, &edited));
    }

    /// 範囲の書式で文字の大きさ・折り返しを変えた空のセルの行の高さは、セルを作るやり方（4c2 の前）と
    /// 同じ（表示も保存も。D-088・SH-M5-4c3）。セルのある所・結合・行を広げない大きさも混ぜる。
    #[test]
    fn wide_range_heights_same_as_cells() {
        let build = |min: i64| {
            let mut wb = ppew_sml::new_workbook().unwrap();
            wb.set_wide_min_cells(min);
            let put = |wb: &mut Workbook, r, c, t: &str| {
                wb.apply(ppew_sml::Edit::SetInputs {
                    sheet: 0,
                    cells: vec![(r, c, t.to_string())],
                })
                .unwrap();
            };
            put(&mut wb, 3, 2, "x");
            put(&mut wb, 5, 1, &"折り返す長い文字 ".repeat(8));
            put(&mut wb, 33, 2, "z");
            for c in 1..=4 {
                put(&mut wb, 8, c, "y");
            }
            wb.apply(ppew_sml::Edit::Merge {
                sheet: 0,
                range: (12, 1, 13, 4),
            })
            .unwrap();
            // 長方形の行に一部だけ掛かる結合
            wb.apply(ppew_sml::Edit::Merge {
                sheet: 0,
                range: (19, 2, 23, 3),
            })
            .unwrap();
            let fmt = |wb: &mut Workbook, range, size, wrap| {
                wb.apply(ppew_sml::Edit::SetFormat {
                    sheet: 0,
                    range,
                    change: ppew_sml::FormatChange {
                        size: Some(size),
                        wrap: Some(wrap),
                        ..Default::default()
                    },
                })
                .unwrap();
            };
            fmt(&mut wb, (1, 1, 20, 4), 20, true);
            fmt(&mut wb, (21, 1, 30, 4), 8, false);
            fmt(&mut wb, (31, 1, 40, 3), 30, false);
            // 塗りのある長方形（styled_cells が長方形の位置を並べる所）
            wb.apply(ppew_sml::Edit::SetFormat {
                sheet: 0,
                range: (31, 1, 40, 3),
                change: ppew_sml::FormatChange {
                    fill: Some(Some(0xFFEE00)),
                    ..Default::default()
                },
            })
            .unwrap();
            wb
        };
        let (wide, cells) = (build(10), build(i64::MAX));
        assert!(!wide.range_formats(0).is_empty(), "長方形で持つ");
        assert!(cells.range_formats(0).is_empty(), "セルで持つ");
        let fonts = &mut FontSystem::bundled_only();
        let mut shown = |wb: &Workbook| SheetGrid::from_sheet(wb, 0, fonts).heights;
        let (a, b) = (shown(&wide), shown(&cells));
        assert_eq!(a, b);
        assert!(a.iter().any(|&(r, h)| r == 39 && h > 40.0), "{a:?}");
        assert!(!a.iter().any(|&(r, _)| (20..30).contains(&r)), "{a:?}");
        assert_eq!(heights_where(&wide, None), heights_where(&cells, None));
        assert_eq!(auto_heights(&wide), auto_heights(&cells));
        // 一部の行だけ測る（保存の edited_rows の形）
        let keep = [
            (0, 0),
            (0, 4),
            (0, 18),
            (0, 20),
            (0, 22),
            (0, 25),
            (0, 32),
            (0, 39),
        ];
        let (a, b) = (
            heights_where(&wide, Some(&keep)),
            heights_where(&cells, Some(&keep)),
        );
        assert_eq!(a, b);
        assert!(a.iter().any(|&(_, r, _)| r == 4), "折り返しで広がる: {a:?}");
        assert!(a.iter().all(|&(_, r, _)| keep.contains(&(0, r))), "{a:?}");
    }

    #[test]
    fn covered_and_rows_in() {
        assert_eq!(covered(vec![(5, 5), (0, 3), (2, 6), (9, 20)], 1, 10), 8);
        assert_eq!(covered(vec![], 0, 3), 0);
        let k = [1, 4, 7, 9];
        assert_eq!(rows_in(Some(&k), 4, 8).collect::<Vec<_>>(), [4, 7]);
        assert_eq!(rows_in(Some(&k), 10, 12).count(), 0);
        assert_eq!(rows_in(None, 2, 4).collect::<Vec<_>>(), [2, 3, 4]);
    }

    /// 結合のある本で、列全体に近い範囲の文字を大きくしても固まらない（M-1。結合を行ごとの索引で引く）。
    #[test]
    fn wide_range_many_merges_fast() {
        let mut wb = ppew_sml::new_workbook().unwrap();
        for i in 0..2_000 {
            wb.apply(ppew_sml::Edit::Merge {
                sheet: 0,
                range: (2 * i + 1, 1, 2 * i + 1, 2),
            })
            .unwrap();
        }
        wb.apply(ppew_sml::Edit::SetFormat {
            sheet: 0,
            range: (1, 1, 200_000, 3),
            change: ppew_sml::FormatChange {
                size: Some(20),
                ..Default::default()
            },
        })
        .unwrap();
        assert_eq!(wb.range_formats(0).len(), 1, "長方形で持つ");
        let t = std::time::Instant::now();
        let h = SheetGrid::from_sheet(&wb, 0, &mut FontSystem::bundled_only()).heights;
        assert_eq!(h.len(), 200_000);
        assert!(h.iter().all(|&(_, px)| px == 35.0));
        assert_eq!(auto_heights(&wb).len(), 200_000);
        // 前は 20 万行×結合 2000 個（4 億回）をなめていた。
        assert!(t.elapsed().as_secs() < 10, "{:?}", t.elapsed());
    }

    /// 結合を一覧をなめて引く元（`merge_at` は既定のまま。ほかは写しに任せる）。
    struct Linear<'a>(&'a SheetGrid);
    impl CellSource for Linear<'_> {
        fn rows(&self) -> usize {
            self.0.rows()
        }
        fn cols(&self) -> usize {
            self.0.cols()
        }
        fn col_axis(&self) -> &Axis {
            self.0.col_axis()
        }
        fn row_axis(&self) -> &Axis {
            self.0.row_axis()
        }
        fn value(&self, r: usize, c: usize) -> String {
            self.0.value(r, c)
        }
        fn style(&self, r: usize, c: usize) -> CellStyle {
            self.0.style(r, c)
        }
        fn used(&self) -> (usize, usize) {
            self.0.used()
        }
        fn merges(&self) -> &[Merge] {
            self.0.merges()
        }
        fn input(&self, r: usize, c: usize) -> String {
            self.0.input(r, c)
        }
        fn marked(
            &self,
            rows: std::ops::Range<usize>,
            cols: std::ops::Range<usize>,
            limit: usize,
        ) -> Option<Vec<(usize, usize)>> {
            self.0.marked(rows, cols, limit)
        }
    }

    /// SH-M5-5s10: 結合の索引で引いても、描く図形・PDF のバイト列・結合の引き当ては一覧をなめたときと同じ。
    /// 確定（写しの見直し）の後も索引が古くならない。
    #[test]
    fn merge_index_same_plan_and_pdf() {
        use crate::grid::GridState;
        use crate::pdf_export::{PrintSetup, export_sheet_pdf};
        use crate::sheet_view::plan_grid;
        use crate::ui_layout::Rect;
        let mut wb = ppew_sml::new_workbook().unwrap();
        // 1 始まり (r0, c0, r1, c1)。高い結合・横長・隣り合い・左上が空でない結合。
        for range in [
            (2, 2, 3, 4),
            (5, 5, 300, 5),
            (4, 1, 4, 3),
            (6, 2, 9, 4),
            (2, 5, 2, 6),
            (40, 1, 41, 4),
            (310, 1, 310, 9),
        ] {
            wb.apply(ppew_sml::Edit::Merge { sheet: 0, range }).unwrap();
        }
        let long = "はみ出す長い文字はみ出す長い文字".to_string();
        let cells = vec![
            (2, 2, "結合".into()),
            (1, 1, long.clone()),
            (4, 1, long.clone()),
            (5, 4, long.clone()),
            (10, 1, long.clone()),
            (6, 2, "12".into()),
            (299, 4, long),
            (40, 1, "下".into()),
        ];
        wb.apply(ppew_sml::Edit::SetInputs { sheet: 0, cells })
            .unwrap();
        wb.apply(ppew_sml::Edit::HideColumns {
            sheet: 0,
            first: 3,
            last: 3,
            hidden: true,
        })
        .unwrap();
        let fonts = &mut FontSystem::bundled_only();
        let mut g = SheetGrid::from_sheet(&wb, 0, fonts);
        let same = |g: &SheetGrid, fonts: &mut FontSystem| {
            for r in 0..310 {
                for c in 0..10 {
                    assert_eq!(g.merge_at(r, c), Linear(g).merge_at(r, c), "{r},{c}");
                }
            }
            let rect = Rect {
                r0: 1,
                c0: 1,
                r1: 3,
                c1: 2,
            };
            for top in [0, 3, 5, 120, 290] {
                let state = GridState {
                    sel: (top, 0),
                    scroll: (0.0, g.row_axis().start(top)),
                };
                for fz in [(0, 0), (2, 1)] {
                    let view = (900.0, 500.0);
                    assert_eq!(
                        plan_grid(g, &state, fz, rect, view),
                        plan_grid(&Linear(g), &state, fz, rect, view),
                        "{top} {fz:?}"
                    );
                }
            }
            let setup = PrintSetup::default();
            assert_eq!(
                export_sheet_pdf(g, &setup, fonts).unwrap(),
                export_sheet_pdf(&Linear(g), &setup, fonts).unwrap()
            );
        };
        same(&g, fonts);
        // 確定の速い道（結合は変わらない）の後も同じ。
        let a = wb
            .apply(ppew_sml::Edit::SetInput {
                sheet: 0,
                row: 12,
                col: 2,
                text: "x".into(),
            })
            .unwrap();
        let edited: Vec<_> = a
            .cells
            .iter()
            .map(|&(_, r, c)| ((r - 1) as usize, (c - 1) as usize))
            .collect();
        assert!(g.refresh_values(&wb, 0, fonts, &edited));
        assert_eq!(g.merge_ix, render_format::MergeIndex::new(&g.merges));
        same(&g, fonts);
    }

    /// SH-M5-5s17: 幅 0 の列のまとまりを飛ばしても、描く図形・PDF は全部の列を見たとき（`Linear`）と同じ。
    /// 幅 0 の列に文字・結合の左上・結合の途中があるとき、長い文字が幅 0 のまとまりを越えてはみ出すとき、
    /// 確定で幅 0 の列に文字を入れた後も。
    #[test]
    fn hidden_col_runs_same_plan_and_pdf() {
        use crate::grid::GridState;
        use crate::pdf_export::{PrintSetup, export_sheet_pdf};
        use crate::sheet_view::plan_grid;
        use crate::ui_layout::Rect;
        let mut wb = ppew_sml::new_workbook().unwrap();
        // 1 始まり。D〜H・K〜T・W を幅 0 にする。
        for range in [
            (3, 5, 3, 6),
            (5, 3, 6, 12),
            (8, 12, 9, 12),
            (10, 20, 10, 22),
        ] {
            wb.apply(ppew_sml::Edit::Merge { sheet: 0, range }).unwrap();
        }
        let long = "はみ出す長い文字はみ出す長い文字はみ出す".to_string();
        let cells = vec![
            (1, 2, long.clone()),  // B から D〜H を越えて
            (2, 5, long.clone()),  // 幅 0 の列の文字（はみ出す）
            (3, 5, "結合".into()), // 幅 0 の列が左上の結合
            (4, 9, long.clone()),  // I から K〜T を越えて
            (4, 15, "中".into()),  // 幅 0 のまとまりの途中の文字（はみ出しを止める）
            (6, 1, long.clone()),
            (7, 3, long.clone()),
            (11, 24, "x".into()),
        ];
        wb.apply(ppew_sml::Edit::SetInputs { sheet: 0, cells })
            .unwrap();
        for (first, last) in [(4, 8), (11, 20), (23, 23)] {
            wb.apply(ppew_sml::Edit::HideColumns {
                sheet: 0,
                first,
                last,
                hidden: true,
            })
            .unwrap();
        }
        let fonts = &mut FontSystem::bundled_only();
        let mut g = SheetGrid::from_sheet(&wb, 0, fonts);
        let same = |g: &SheetGrid, fonts: &mut FontSystem| {
            let rect = Rect {
                r0: 1,
                c0: 1,
                r1: 3,
                c1: 9,
            };
            for left in [0, 3, 8, 10, 21] {
                let state = GridState {
                    sel: (0, left),
                    scroll: (g.col_axis().start(left), 0.0),
                };
                for fz in [(0, 0), (1, 2), (0, 6)] {
                    for view in [(900.0, 500.0), (200.0, 300.0)] {
                        assert_eq!(
                            plan_grid(g, &state, fz, rect, view),
                            plan_grid(&Linear(g), &state, fz, rect, view),
                            "{left} {fz:?} {view:?}"
                        );
                    }
                }
            }
            let setup = PrintSetup::default();
            assert_eq!(
                export_sheet_pdf(g, &setup, fonts).unwrap(),
                export_sheet_pdf(&Linear(g), &setup, fonts).unwrap()
            );
        };
        same(&g, fonts);
        // 飛ばすのは幅 0・空・結合なしの列だけ。
        // 0 始まりで幅 0 は 3..=7・10..=19・22。結合の掛かる 3..=7・10・11・19 と文字のある 14 は飛ばさない。
        assert_eq!(g.next_drawn_col(3), 3);
        assert_eq!(g.next_drawn_col(12), 14);
        assert_eq!(g.next_drawn_col(15), 19);
        assert_eq!(g.next_drawn_col(22), 23);
        // 確定で幅 0 の列 (2, 17) に文字を入れ、(4, 15) を消す。
        let a = wb
            .apply(ppew_sml::Edit::SetInputs {
                sheet: 0,
                cells: vec![(2, 17, long), (4, 15, String::new())],
            })
            .unwrap();
        let edited: Vec<_> = a
            .cells
            .iter()
            .map(|&(_, r, c)| ((r - 1) as usize, (c - 1) as usize))
            .collect();
        assert!(g.refresh_values(&wb, 0, fonts, &edited));
        assert_eq!((g.next_drawn_col(12), g.next_drawn_col(17)), (16, 19));
        same(&g, fonts);
    }

    /// A1:Z100000 に 20pt: 空のセルの行も広がる（長方形で持ち、セルは作らない）。
    #[test]
    fn wide_range_size_grows_every_row() {
        let mut wb = ppew_sml::new_workbook().unwrap();
        wb.apply(ppew_sml::Edit::SetFormat {
            sheet: 0,
            range: (1, 1, 100_000, 26),
            change: ppew_sml::FormatChange {
                size: Some(20),
                ..Default::default()
            },
        })
        .unwrap();
        assert_eq!(wb.range_formats(0).len(), 1);
        assert_eq!(wb.non_empty_cells(0).count(), 0);
        let h = SheetGrid::from_sheet(&wb, 0, &mut FontSystem::bundled_only()).heights;
        assert_eq!(h.len(), 100_000);
        assert!(h.iter().all(|&(_, px)| px == 35.0), "{:?}", &h[..3]);
        let saved = auto_heights(&wb);
        assert_eq!(saved.len(), 100_000);
        assert_eq!(saved[99_999], (0, 99_999, 35.0));
    }

    /// 長方形の中と外に入力して直した写しの行の高さは、作り直した写しと同じ（確定ごとの速い道）。
    #[test]
    fn wide_range_heights_after_refresh() {
        let mut wb = ppew_sml::new_workbook().unwrap();
        wb.set_wide_min_cells(10);
        wb.apply(ppew_sml::Edit::SetFormat {
            sheet: 0,
            range: (1, 1, 20, 4),
            change: ppew_sml::FormatChange {
                size: Some(20),
                ..Default::default()
            },
        })
        .unwrap();
        let fonts = &mut FontSystem::bundled_only();
        let mut g = SheetGrid::from_sheet(&wb, 0, fonts);
        for (r, c) in [(5, 2), (30, 1)] {
            let edited = put(&mut wb, r, c, "1");
            assert!(g.refresh_values(&wb, 0, fonts, &edited));
        }
        let fresh = SheetGrid::from_sheet(&wb, 0, fonts).heights;
        assert_eq!(g.heights, fresh);
        assert!(fresh.contains(&(4, 35.0)), "{fresh:?}");
    }

    #[test]
    fn formatted_numbers_stay_numbers_on_screen() {
        let mut b = crate::sheet_view::new_book().unwrap();
        for (i, v) in ["123456789012", "1,234,567"].into_iter().enumerate() {
            b.state.sel = (i, 0);
            b.begin_edit(Some(v));
            b.commit_edit();
        }
        let src = b.src();
        let r = crate::ui_layout::Rect {
            r0: 0,
            c0: 0,
            r1: 1,
            c1: 0,
        };
        // 合計は表示の文字（1.23457E+11・1,234,567）ではなく値で数える。
        assert_eq!(crate::ui_layout::summarize(src, &r).sum, 123458023579.0);
        assert!(
            src.col_axis().size(0) > src.col_axis().size(1),
            "数値に合わせて広がる"
        );
    }
}
