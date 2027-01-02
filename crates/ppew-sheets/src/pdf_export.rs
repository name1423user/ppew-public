//! シートの PDF 書き出し（M2-T05、AC-026）。ページの割り付けは純関数、文字の配置は ppew-core（parley）に任せる。
//! 印刷設定は ppew-sml の `print_setup` から `PrintSetup::from_info` で作る（無ければ既定: A4 縦・余白 標準・100%・使用範囲）。

use std::ops::Range;

use ppew_core::display_list::{
    Affine, DisplayItem, DisplayList, FontId, ImageId, Paint, Path, PathEl, Point,
};
use ppew_core::layout::{FontSystem, layout_slide_clipped};
use ppew_core::model::{
    Align, Color, Emu, Fill, Geometry, Paragraph, Rect, Run, RunProps, Shape, ShapeKind, Slide,
    TextBody, Transform, VerticalAnchor,
};
use ppew_core::pdf::{PdfError, render_pdf};

use crate::chart_render::{Body, ChartView, build_view, charts_extent, content_rect};
use crate::grid::{Axis, CellSource, CellStyle};
use crate::render_format::{
    Align as RAlign, Merge, cell_extent, data_bar_span, fit_number, is_merge_hidden, line_h,
    overflow_cols, resolve_align, text_lines, text_top,
};

/// 画面の 1px = 印刷の 0.75pt（96dpi → 72dpi）。
const PX_PT: f32 = 0.75;
/// 文字の大きさの指定が無いセルの既定（pt）。
const DEFAULT_PT: f32 = 11.0;
/// 1 回の書き出しのページ数の上限（悪意のある .xlsx でページ数が爆発しないように）。
pub const MAX_PDF_PAGES: usize = 10_000;
/// 1 回の書き出しで描くセル（中身か書式のあるセル）の数の上限。
pub const MAX_PDF_CELLS: usize = 1_000_000;
/// 1 ページの内容の幅・高さの下限（pt）。余白が大きすぎるときは余白の方を縮める。
const MIN_CONTENT_PT: f32 = 72.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paper {
    A3,
    A4,
    A5,
    Letter,
    Legal,
}

impl Paper {
    /// 縦向きの（幅, 高さ）pt。
    pub fn size_pt(self) -> (f32, f32) {
        match self {
            Paper::A3 => (841.89, 1190.55),
            Paper::A4 => (595.28, 841.89),
            Paper::A5 => (419.53, 595.28),
            Paper::Letter => (612.0, 792.0),
            Paper::Legal => (612.0, 1008.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    /// 10〜400。範囲外は丸める。
    Percent(u32),
    /// Excel の「次のページ数に合わせて印刷」（fitToPage）。横 `wide` ページ×縦 `tall` ページ
    /// （None・0 は自動＝その向きは縮めない）。縮めるだけで拡大はしない。下限は 10%。
    /// 幅・高さとも自動なら 100%。Excel はこのとき手動の改ページを無視する（`plan` で外す）。
    Fit {
        wide: Option<u32>,
        tall: Option<u32>,
    },
}

/// 余白（pt）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Margins {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrintSetup {
    pub paper: Paper,
    pub landscape: bool,
    pub margins: Margins,
    pub scale: Scale,
    /// 印刷範囲。None は使用範囲。
    pub range: Option<Merge>,
    /// 手動の改ページ。値は新しいページの先頭の行・列（0 始まり）。印刷範囲の外は無視。
    pub row_breaks: Vec<usize>,
    pub col_breaks: Vec<usize>,
    /// 2ページ目以降の上に繰り返す見出しの行（両端を含む）。
    pub title_rows: Option<(usize, usize)>,
}

impl Default for PrintSetup {
    fn default() -> Self {
        Self {
            paper: Paper::A4,
            landscape: false,
            // Excel の「標準」（左右 0.7in・上下 0.75in）。
            margins: Margins {
                left: 50.4,
                top: 54.0,
                right: 50.4,
                bottom: 54.0,
            },
            scale: Scale::Percent(100),
            range: None,
            row_breaks: Vec::new(),
            col_breaks: Vec::new(),
            title_rows: None,
        }
    }
}

impl Paper {
    /// xlsx の paperSize 番号。知らない番号・無指定は A4。
    pub fn from_xlsx(n: Option<u32>) -> Self {
        match n {
            Some(1) => Paper::Letter,
            Some(5) => Paper::Legal,
            Some(8) => Paper::A3,
            Some(11) => Paper::A5,
            _ => Paper::A4,
        }
    }
}

impl PrintSetup {
    /// ppew-sml の印刷設定から作る。拡大率の指定が無ければ 100%。
    /// fitToPage が立っていれば scale は使わない（幅・高さとも自動でも。Excel と同じ）。
    pub fn from_info(i: &ppew_sml::PrintSetupInfo) -> Self {
        let [l, t, r, b] = i.margins_in.map(|v| (v.max(0.0) * 72.0) as f32);
        Self {
            paper: Paper::from_xlsx(i.paper),
            landscape: i.landscape,
            margins: Margins {
                left: l,
                top: t,
                right: r,
                bottom: b,
            },
            scale: if i.fit_to_page {
                Scale::Fit {
                    wide: i.fit_to_width_pages,
                    tall: i.fit_to_height,
                }
            } else {
                Scale::Percent(i.scale_pct.unwrap_or(100))
            },
            range: i.print_area.map(|(r0, c0, r1, c1)| Merge {
                r0: r0 as usize,
                c0: c0 as usize,
                r1: r1 as usize,
                c1: c1 as usize,
            }),
            row_breaks: i.row_breaks.iter().map(|&b| b as usize).collect(),
            col_breaks: i.col_breaks.iter().map(|&b| b as usize).collect(),
            title_rows: i.title_rows.map(|(a, b)| (a as usize, b as usize)),
        }
    }

    pub fn page_pt(&self) -> (f32, f32) {
        let (w, h) = self.paper.size_pt();
        if self.landscape { (h, w) } else { (w, h) }
    }

    /// 使う余白。負・数でない値は 0、内容が `MIN_CONTENT_PT` を下回る大きさは縮める（各辺は (紙 − 下限) / 2 まで）。
    fn margins_pt(&self) -> Margins {
        let (w, h) = self.page_pt();
        let fix = |v: f32, page: f32| {
            let max = ((page - MIN_CONTENT_PT) / 2.0).max(0.0);
            if v.is_finite() {
                v.clamp(0.0, max)
            } else {
                0.0
            }
        };
        let m = &self.margins;
        Margins {
            left: fix(m.left, w),
            top: fix(m.top, h),
            right: fix(m.right, w),
            bottom: fix(m.bottom, h),
        }
    }

    fn content_pt(&self) -> (f32, f32) {
        let (w, h) = self.page_pt();
        let m = self.margins_pt();
        (w - m.left - m.right, h - m.top - m.bottom)
    }
}

/// 倍率（1.0 = 100%）の見積もり。`content_pt` は拡大前の印刷範囲の（幅, 高さ）、`avail_pt` は 1 ページの内容の（幅, 高さ）。
/// Fit は行・列の境目で割ることを考えない値なので、`plan` が実際のページ数で詰める。
pub fn scale_factor(scale: Scale, content_pt: (f32, f32), avail_pt: (f32, f32)) -> f32 {
    let fit = |c: f32, a: f32| if c > 0.0 { a / c } else { 1.0 };
    match scale {
        Scale::Percent(p) => p.clamp(10, 400) as f32 / 100.0,
        Scale::Fit { wide, tall } => {
            let mut k = 1.0f32;
            if let Some(n) = wide.filter(|&n| n > 0) {
                k = k.min(fit(content_pt.0, avail_pt.0 * n as f32));
            }
            if let Some(n) = tall.filter(|&n| n > 0) {
                k = k.min(fit(content_pt.1, avail_pt.1 * n as f32));
            }
            k.clamp(0.1, 1.0)
        }
    }
}

/// Fit の指定どおりのページ数に収まっているか（列のページ数, 行のページ数）。Percent はいつも真。
fn fits(scale: Scale, (cols, rows): (usize, usize)) -> bool {
    match scale {
        Scale::Percent(_) => true,
        Scale::Fit { wide, tall } => {
            let ok =
                |want: Option<u32>, got: usize| want.is_none_or(|n| n == 0 || got <= n as usize);
            ok(wide, cols) && ok(tall, rows)
        }
    }
}

/// `range` の列（行）を、`avail`（px）に収まるよう先頭から詰めて区切る。
/// 1つで超える列（行）は単独のページにする（必ず前に進む）。`manual`（手動の改ページ＝新しいページの
/// 先頭）の位置では必ず切り、その後は続きから自動で詰める。範囲の外・範囲の先頭の改ページは無視。
/// `MAX_PDF_PAGES` を超えたらそこで止める（ページ数が上限を超えることだけ分かればよい）。
pub fn page_breaks(
    axis: &Axis,
    range: Range<usize>,
    avail: f32,
    manual: &[usize],
) -> Vec<Range<usize>> {
    titled_breaks(axis, range, avail, manual, None)
}

/// `page_breaks` に見出しを足したもの。`title` は（見出しの次の行, 見出しの高さ）で、その行より後から
/// 始まるページは見出しの分だけ狭い。
fn titled_breaks(
    axis: &Axis,
    range: Range<usize>,
    avail: f32,
    manual: &[usize],
    title: Option<(usize, f32)>,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = range.start;
    while start < range.end {
        let limit = manual
            .iter()
            .copied()
            .filter(|&b| b > start && b < range.end)
            .min()
            .unwrap_or(range.end);
        let avail = avail - title.filter(|t| start >= t.0).map_or(0.0, |t| t.1);
        let mut end = start + 1;
        while end < limit && axis.start(end + 1) - axis.start(start) <= avail {
            end += 1;
        }
        out.push(start..end);
        start = end;
        if out.len() > MAX_PDF_PAGES {
            break; // 上限を超えた（`plan` が断る）。残りを割らない
        }
    }
    out
}

/// 印刷範囲（0 始まり・両端を含む）。既定は使用範囲。空・範囲外なら None。
fn print_range(src: &dyn CellSource, setup: &PrintSetup) -> Option<Merge> {
    let (ur, uc) = src.used();
    if setup.range.is_none() && (ur == 0 || uc == 0) {
        return None;
    }
    // 範囲の指定があるときは使用範囲が空でもよい（写真だけのシート）。
    let m = setup.range.unwrap_or_else(|| Merge {
        r0: 0,
        c0: 0,
        r1: ur - 1,
        c1: uc - 1,
    });
    let ok = m.r0 <= m.r1 && m.c0 <= m.c1 && m.r1 < src.rows() && m.c1 < src.cols();
    ok.then_some(m)
}

type Page = (Range<usize>, Range<usize>);

/// このページの上に繰り返す見出しの行と、その高さ（px）。見出しより後から始まるページだけ。
/// 見出しが1ページに入らないほど高いときは繰り返さない。
fn titles_for(
    src: &dyn CellSource,
    setup: &PrintSetup,
    start: usize,
    avail: f32,
) -> Option<(Range<usize>, f32)> {
    let (a, b) = setup.title_rows?;
    let rows = a..b.checked_add(1)?.min(src.rows());
    let axis = src.row_axis();
    let h = (!rows.is_empty()).then(|| axis.start(rows.end) - axis.start(rows.start))?;
    (start >= rows.end && h < avail).then_some((rows, h))
}

/// 断る理由（`error_text` が「PDF に書き出せません。」の後にそのまま付ける）。
const MSG_TOO_MANY_PAGES: &str =
    "ページ数が上限（1万ページ）を超えます。Excel で印刷範囲か拡大縮小を設定し直してください";
/// 縮めてもセルの数は減らないので、案内は印刷範囲だけ。
const MSG_TOO_MANY_CELLS: &str =
    "セル数が上限（100万セル）を超えます。Excel で印刷範囲を設定し直してください";
const MSG_OUTSIDE: &str =
    "印刷範囲がシートの外を指しています。Excel で印刷範囲を設定し直してください";

/// 書き出しの失敗を画面の文言にする（ppew-core の `Display` はスライド向けの言い方なので使わない）。
pub fn error_text(e: &PdfError) -> String {
    let why = match e {
        PdfError::NoPages => "書き出す中身がありません".to_string(),
        PdfError::BadPageSize { .. } => "用紙の大きさが正しくありません".into(),
        PdfError::BadFont { page } => format!("{} ページ目のフォントを読めません", page + 1),
        PdfError::Encode(why) => why.clone(),
        PdfError::Io(e) => return format!("PDF を保存できません（理由: {e}）"),
    };
    format!("PDF に書き出せません。{why}")
}

/// 倍率と各ページの（行の範囲, 列の範囲）。下へ進んでから右へ（Excel の既定）。
/// 印刷範囲が空なら `NoPages`、`MAX_PDF_PAGES` を超えたら断る。
fn plan(src: &dyn CellSource, setup: &PrintSetup) -> Result<(f32, Vec<Page>), PdfError> {
    let m = print_range(src, setup).ok_or_else(|| match setup.range {
        Some(_) => PdfError::Encode(MSG_OUTSIDE.into()),
        None => PdfError::NoPages,
    })?;
    let (cw, ch) = setup.content_pt();
    let (cols, rows) = (src.col_axis(), src.row_axis());
    let width_pt = (cols.start(m.c1 + 1) - cols.start(m.c0)) * PX_PT;
    let height_pt = (rows.start(m.r1 + 1) - rows.start(m.r0)) * PX_PT;
    // fitToPage のときは手動の改ページを無視する（Excel の挙動）。二分探索も改ページなしの前提。
    let (rb, cb): (&[usize], &[usize]) = match setup.scale {
        Scale::Fit { .. } => (&[], &[]),
        Scale::Percent(_) => (&setup.row_breaks, &setup.col_breaks),
    };
    let split = |k: f32| {
        let kp = k * PX_PT;
        let title = titles_for(src, setup, usize::MAX, ch / kp).map(|(r, h)| (r.end, h));
        (
            page_breaks(cols, m.c0..m.c1 + 1, cw / kp, cb),
            titled_breaks(rows, m.r0..m.r1 + 1, ch / kp, rb, title),
        )
    };
    let count = |p: &(Vec<Range<usize>>, Vec<Range<usize>>)| (p.0.len(), p.1.len());
    let mut k = scale_factor(setup.scale, (width_pt, height_pt), (cw, ch));
    let mut split_k = split(k);
    if !fits(setup.scale, count(&split_k)) {
        // 行・列の境目で割るので見積もりでは 1 ページはみ出すことがある。収まる最大の倍率を二分探索
        // （倍率を下げるほどページは減る）。10% でも収まらなければ 10%（Excel と同じ下限）。
        let (mut lo, mut hi) = (0.1f32, k);
        for _ in 0..24 {
            let mid = (lo + hi) / 2.0;
            if fits(setup.scale, count(&split(mid))) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        k = lo;
        split_k = split(k);
    }
    let (col_pages, row_pages) = split_k;
    if col_pages
        .len()
        .checked_mul(row_pages.len())
        .is_none_or(|n| n > MAX_PDF_PAGES)
    {
        return Err(PdfError::Encode(MSG_TOO_MANY_PAGES.into()));
    }
    let pages = col_pages
        .iter()
        .flat_map(|c| row_pages.iter().map(move |r| (r.clone(), c.clone())))
        .collect();
    Ok((k, pages))
}

/// 保存先の欄に先に入れる名前: ファイル名（シートが複数ならシート名を足す）。無題はシート名。
pub fn suggested_name(file: Option<&std::path::Path>, sheet: &str, many: bool) -> String {
    match file
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy())
    {
        Some(stem) if many => format!("{stem}_{sheet}.pdf"),
        Some(stem) => format!("{stem}.pdf"),
        None => format!("{sheet}.pdf"),
    }
}

#[cfg(test)]
fn page_grid(src: &dyn CellSource, setup: &PrintSetup) -> Vec<Page> {
    plan(src, setup).map(|p| p.1).unwrap_or_default()
}

fn emu(pt: f32) -> Emu {
    Emu((pt * Emu::PER_POINT as f32).round() as i64)
}

fn color(c: u32) -> Color {
    Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn rect_shape(
    (x, y, w, h): (f32, f32, f32, f32),
    fill: Option<Color>,
    text: Option<TextBody>,
) -> Shape {
    Shape {
        id: 0,
        name: String::new(),
        transform: Transform {
            rect: Rect {
                x: emu(x),
                y: emu(y),
                width: emu(w),
                height: emu(h),
            },
            ..Transform::default()
        },
        kind: ShapeKind::Geometry(Geometry {
            preset: Some("rect".into()),
            fill: fill.map(Fill::Solid),
            text,
            ..Geometry::default()
        }),
        source: Default::default(),
        inherited: false,
        hyperlink: None,
        placeholder: None,
    }
}

/// `cell` はセルの（幅, 高さ）px。行の高さと縦の位置は画面と同じ決まりにする。
fn text_body(text: &str, numeric: bool, st: &CellStyle, k: f32, cell: (f32, f32)) -> TextBody {
    let size_px = st.size.unwrap_or(DEFAULT_PT / PX_PT);
    let lines = text_lines(text, size_px, st.wrap, cell.0);
    let top = text_top(st.valign, cell.1, lines as f32 * line_h(size_px));
    let size_pt = st.size.map_or(DEFAULT_PT, |s| s * PX_PT) * k;
    let ink = st.color.map_or(Color::BLACK, color);
    let align = match resolve_align(st.halign, numeric) {
        RAlign::Left => Align::Left,
        RAlign::Center => Align::Center,
        RAlign::Right => Align::Right,
    };
    let inset = emu(3.0 * PX_PT * k);
    let font = st.font.as_deref().unwrap_or_default().to_string();
    TextBody {
        insets: [inset, emu(top * PX_PT * k), inset, Emu(0)],
        anchor: VerticalAnchor::Top,
        wrap: st.wrap,
        paragraphs: vec![Paragraph {
            align,
            line_spacing: 1.0,
            line_spacing_points: Some(emu(line_h(size_px) * PX_PT * k)),
            runs: vec![Run {
                text: text.to_string(),
                props: RunProps {
                    latin_font: font.clone(),
                    east_asian_font: font,
                    size: (size_pt * 100.0).round() as u32,
                    bold: st.bold,
                    italic: st.italic,
                    underline: st.underline,
                    color: ink,
                    ..RunProps::default()
                },
            }],
            ..Paragraph::default()
        }],
        ..TextBody::default()
    }
}

/// 1ページ分の図形（背景・文字・罫線）。座標はページ左上が原点（pt）。`k` は倍率。
/// `cells` はこのページの中身か書式のあるセル（`CellSource::marked`、行・列の昇順）。全マスは回さない。
fn page_shapes(
    src: &dyn CellSource,
    (rows, cols): (&Range<usize>, &Range<usize>),
    cells: &[(usize, usize)],
    setup: &PrintSetup,
    k: f32,
    dy: f32,
) -> Vec<Shape> {
    let (ca, ra) = (src.col_axis(), src.row_axis());
    let m = setup.margins_pt();
    let (ox, oy) = (m.left, m.top + dy);
    let kp = k * PX_PT;
    let x_of = |c: usize| ox + (ca.start(c) - ca.start(cols.start)) * kp;
    let y_of = |r: usize| oy + (ra.start(r) - ra.start(rows.start)) * kp;
    let mut shapes = Vec::new();
    let mut lines = Vec::new();
    for &(r, c) in cells {
        if !rows.contains(&r) || !cols.contains(&c) || is_merge_hidden(src.merge_at(r, c), r, c) {
            continue;
        }
        let (st, mut text) = (src.style(r, c), src.value(r, c));
        if text.is_empty() && st == CellStyle::default() {
            continue;
        }
        let (cw, ch) = cell_extent(src.merge_at(r, c), r, c, ca, ra);
        // 高さ 0 の行・幅 0 の列（非表示）のセルは Excel と同じく印刷しない（結合は全体の大きさで見る）。
        if cw <= 0.0 || ch <= 0.0 {
            continue;
        }
        // データバーの「値を出さない」
        if st.data_bar.is_some_and(|b| !b.show_value) {
            text.clear();
        }
        let number = src.number(r, c).filter(|_| !text.is_empty());
        if let Some(n) = number {
            let size_px = st.size.unwrap_or(DEFAULT_PT / PX_PT);
            if let Some(s) = fit_number(n, &text, st.fixed_fmt, size_px, cw) {
                text = s;
            }
        }
        let mut w = cw;
        if !text.is_empty() {
            let size_px = st.size.unwrap_or(DEFAULT_PT / PX_PT);
            let span = overflow_cols(
                resolve_align(st.halign, number.is_some()),
                st.wrap,
                &text,
                size_px,
                |i| ca.size(i),
                (c, cols.end),
                |i| src.value(r, i).is_empty(),
            );
            w = w.max(ca.start(c + span) - ca.start(c));
        }
        let (x, y) = (x_of(c), y_of(r));
        let body = (!text.is_empty()).then(|| text_body(&text, number.is_some(), &st, k, (cw, ch)));
        let cell = (x, y, w * kp, ch * kp);
        match &st.data_bar {
            // 塗り → バー → 文字の順に重ねる
            Some(bar) => {
                shapes.push(rect_shape(cell, st.bg.map(color), None));
                let (bx, bw, ink) = data_bar_span(bar, cw);
                if bw > 0.0 {
                    let area = (x + bx * kp, y + kp, bw * kp, (ch - 2.0) * kp);
                    shapes.push(rect_shape(area, Some(color(ink)), None));
                }
                if body.is_some() {
                    shapes.push(rect_shape(cell, None, body));
                }
            }
            None => shapes.push(rect_shape(cell, st.bg.map(color), body)),
        }
        let (cw, ch) = (cw * kp, ch * kp);
        let b = st.borders;
        for (side, horizontal, bx, by, len) in [
            (b.top, true, x, y, cw),
            (b.bottom, true, x, y + ch, cw),
            (b.left, false, x, y, ch),
            (b.right, false, x + cw, y, ch),
        ] {
            if let Some(s) = side {
                let t = (s.width * kp).max(0.25);
                let r = if horizontal {
                    (bx, by - t / 2.0, len, t)
                } else {
                    (bx - t / 2.0, by, t, len)
                };
                lines.push(rect_shape(r, Some(color(s.color)), None));
            }
        }
    }
    shapes.extend(lines); // 罫線は背景より手前
    shapes
}

/// 循環の点（数字の後の U+0307）は、フォントに任せると数字の上に載らないので、字形を抜いて丸を描く。
fn own_dots(list: &mut DisplayList) {
    let mut out = Vec::with_capacity(list.items.len());
    for mut item in std::mem::take(&mut list.items) {
        let mut dots = Vec::new();
        if let DisplayItem::Glyphs {
            size,
            color,
            origin,
            text,
            glyphs,
            ..
        } = &mut item
            && text.contains('\u{307}')
        {
            // 直前の数字の字形（中央の x・下の線の y・文字の範囲）。
            let mut digit: Option<(f32, f32, Range<usize>)> = None;
            glyphs.retain(|g| {
                let s = text.get(g.text_range.clone()).unwrap_or_default();
                if let Some((x, y, range)) = &digit
                    && s.contains('\u{307}')
                    && (*range == g.text_range || !s.contains(|c: char| c.is_ascii_digit()))
                {
                    dots.push((dot_path(*x, *y - *size * 0.86, *size * 0.07), *color));
                    return false;
                }
                if s.starts_with(|c: char| c.is_ascii_digit()) {
                    let x = origin.x + g.x + g.advance / 2.0;
                    digit = Some((x, origin.y + g.y, g.text_range.clone()));
                }
                true
            });
        }
        out.push(item);
        out.extend(dots.into_iter().map(|(path, c)| DisplayItem::Fill {
            path,
            paint: Paint::Solid(c),
        }));
    }
    list.items = out;
}

/// 中心と半径の丸（3次ベジェ 4 本）。
fn dot_path(x: f32, y: f32, r: f32) -> Path {
    let k = r * 0.552;
    let p = |dx: f32, dy: f32| Point {
        x: x + dx,
        y: y + dy,
    };
    Path(vec![
        PathEl::MoveTo(p(r, 0.0)),
        PathEl::CubicTo(p(r, k), p(k, r), p(0.0, r)),
        PathEl::CubicTo(p(-k, r), p(-r, k), p(-r, 0.0)),
        PathEl::CubicTo(p(-r, -k), p(-k, -r), p(0.0, -r)),
        PathEl::CubicTo(p(k, -r), p(r, -k), p(r, 0.0)),
        PathEl::Close,
    ])
}

/// グラフ無しの書き出し（テスト用。画面からは `PdfJob` が `export_with_charts` を呼ぶ）。
#[cfg(test)]
pub fn export_sheet_pdf(
    src: &dyn CellSource,
    setup: &PrintSetup,
    fonts: &mut FontSystem,
) -> Result<Vec<u8>, PdfError> {
    export_with_charts(src, setup, &[], fonts)
}

/// 印刷範囲の指定が無ければ、使用範囲をグラフの終わりまで延ばす（Excel と同じ）。
fn with_chart_range(src: &dyn CellSource, setup: &PrintSetup, charts: &[ChartView]) -> PrintSetup {
    let mut s = setup.clone();
    if s.range.is_none() && !charts.is_empty() {
        let anchors: Vec<_> = charts.iter().map(|c| c.anchor).collect();
        let (ca, ra) = (src.col_axis(), src.row_axis());
        let (mut er, mut ec) = charts_extent(&anchors, ca, ra);
        // 表の中に収まる置き方（写真の OneCell など）は延びが 0 なので、終わりのセルを数える。
        for a in &anchors {
            let r = content_rect(a, ca, ra);
            er = er.max(ra.at((r.y + r.h - 0.5).max(0.0)).map_or(0, |i| i + 1));
            ec = ec.max(ca.at((r.x + r.w - 0.5).max(0.0)).map_or(0, |i| i + 1));
        }
        let (ur, uc) = src.used();
        let (r, c) = (ur.max(er).min(src.rows()), uc.max(ec).min(src.cols()));
        if r > 0 && c > 0 {
            s.range = Some(Merge {
                r0: 0,
                c0: 0,
                r1: r - 1,
                c1: c - 1,
            });
        }
    }
    s
}

fn rect_path(x0: f32, y0: f32, x1: f32, y1: f32) -> Path {
    let at = |x, y| Point { x, y };
    Path(vec![
        PathEl::MoveTo(at(x0, y0)),
        PathEl::LineTo(at(x1, y0)),
        PathEl::LineTo(at(x1, y1)),
        PathEl::LineTo(at(x0, y1)),
        PathEl::Close,
    ])
}

/// ページに掛かるグラフをセルの上に白地で重ねる。ページをまたぐグラフは切り分ける。
fn draw_charts(
    list: &mut DisplayList,
    src: &dyn CellSource,
    (rows, cols): (&Range<usize>, &Range<usize>),
    charts: &[ChartView],
    setup: &PrintSetup,
    k: f32,
    dy: f32,
) {
    let (ca, ra) = (src.col_axis(), src.row_axis());
    let m = setup.margins_pt();
    let kp = k * PX_PT;
    let right = m.left + (ca.start(cols.end) - ca.start(cols.start)) * kp;
    let top = m.top + dy;
    let bottom = top + (ra.start(rows.end) - ra.start(rows.start)) * kp;
    for chart in charts {
        let Body::List(body) = &chart.body else {
            continue;
        };
        let r = content_rect(&chart.anchor, ca, ra);
        let x = m.left + (r.x - ca.start(cols.start)) * kp;
        let y = top + (r.y - ra.start(rows.start)) * kp;
        let (w, h) = (r.w * kp, r.h * kp);
        if x >= right || y >= bottom || x + w <= m.left || y + h <= top {
            continue;
        }
        let base = list.fonts.len() as u32;
        list.fonts.extend(body.fonts.iter().cloned());
        list.items
            .push(DisplayItem::PushClip(rect_path(m.left, top, right, bottom)));
        if !chart.picture {
            list.items.push(DisplayItem::Fill {
                path: rect_path(x, y, x + w, y + h),
                paint: Paint::Solid(Color::rgb(0xFF, 0xFF, 0xFF)),
            });
        }
        let images = list.images.len() as u32;
        list.images.extend(body.images.iter().cloned());
        list.items
            .push(DisplayItem::PushTransform(Affine([k, 0.0, 0.0, k, x, y])));
        for item in &body.items {
            let mut item = item.clone();
            match &mut item {
                DisplayItem::Glyphs { font, .. } => *font = FontId(font.0 + base),
                DisplayItem::Image { image, .. } => *image = ImageId(image.0 + images),
                _ => {}
            }
            list.items.push(item);
        }
        list.items.extend([DisplayItem::Pop, DisplayItem::Pop]);
    }
}

/// シートを印刷設定どおりに割って PDF のバイト列にする。印刷範囲が空なら `PdfError::NoPages`。
/// グラフはセルの上に重ねる。描けないグラフ（未対応・壊れた）は出さない。
pub fn export_with_charts(
    src: &dyn CellSource,
    setup: &PrintSetup,
    charts: &[ChartView],
    fonts: &mut FontSystem,
) -> Result<Vec<u8>, PdfError> {
    let setup = &with_chart_range(src, setup, charts);
    let (k, pages) = plan(src, setup)?;
    let by_page = cells_by_page(src, &pages, MAX_PDF_CELLS)?;
    let (pw, ph) = setup.page_pt();
    let size = (emu(pw), emu(ph));
    let (_, ch) = setup.content_pt();
    let avail = ch / (k * PX_PT);
    let mut lists = Vec::with_capacity(pages.len());
    // 見出しのセルも上限に数える
    let mut left = MAX_PDF_CELLS;
    for ((r, c), cells) in pages.iter().zip(&by_page) {
        let mut shapes = Vec::new();
        let mut dy = 0.0;
        if let Some((title, h)) = titles_for(src, setup, r.start, avail) {
            let marked = src
                .marked(title.clone(), c.clone(), left)
                .ok_or_else(|| PdfError::Encode(MSG_TOO_MANY_CELLS.into()))?;
            left -= marked.len().min(left);
            shapes = page_shapes(src, (&title, c), &marked, setup, k, 0.0);
            dy = h * k * PX_PT;
        }
        shapes.extend(page_shapes(src, (r, c), cells, setup, k, dy));
        let slide = Slide {
            shapes,
            ..Slide::default()
        };
        let mut list = layout_slide_clipped(&slide, size, fonts);
        own_dots(&mut list);
        draw_charts(&mut list, src, (r, c), charts, setup, k, dy);
        lists.push(list);
    }
    render_pdf(&lists)
}

/// 中身か書式のあるセルをページごとに分ける（`pages` と同じ順。`plan` の下へ・右への並び）。
/// 印刷範囲全体で `limit` 個を超えたら断る。
fn cells_by_page(
    src: &dyn CellSource,
    pages: &[Page],
    limit: usize,
) -> Result<Vec<Vec<(usize, usize)>>, PdfError> {
    let Some(first) = pages.first() else {
        return Ok(Vec::new());
    };
    // 列のページ 1 つ分の行のページの数（pages は列ごとに行のページが並ぶ）。
    let nr = pages.iter().take_while(|p| p.1 == first.1).count();
    let row_pages: Vec<&Range<usize>> = pages[..nr].iter().map(|p| &p.0).collect();
    let col_pages: Vec<&Range<usize>> = pages.iter().step_by(nr).map(|p| &p.1).collect();
    let span =
        |v: &[&Range<usize>]| v.first().map_or(0, |a| a.start)..v.last().map_or(0, |b| b.end);
    let cells = src
        .marked(span(&row_pages), span(&col_pages), limit)
        .ok_or_else(|| PdfError::Encode(MSG_TOO_MANY_CELLS.into()))?;
    let mut out = vec![Vec::new(); pages.len()];
    for (r, c) in cells {
        let rp = row_pages.partition_point(|p| p.end <= r);
        let cp = col_pages.partition_point(|p| p.end <= c);
        if let Some(v) = out.get_mut(cp * nr + rp) {
            v.push((r, c));
        }
    }
    Ok(out)
}

/// 同じフォルダの一時ファイルに書いてから差し替える（失敗しても元のファイルは残る）。
pub fn write_atomic(
    path: &std::path::Path,
    existing: ppew_ui::files::Existing,
    bytes: &[u8],
) -> Result<(), String> {
    ppew_core::fsio::export(path, existing, bytes)
        .map_err(|e| format!("PDF を保存できません（理由: {e}）"))
}

/// 書き出し中に「PDF に書き出す」をもう一度押したときの文言。
pub const MSG_PDF_BUSY: &str = "PDF を書き出しています。終わってからもう一度押してください";
/// 書き出している間の通知。
pub const MSG_PDF_EXPORTING: &str = "PDF に書き出し中…";

/// 書けたときの通知（保存先のファイル名つき）。
pub fn done_text(path: &std::path::Path) -> String {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    format!("PDF に書き出しました: {name}")
}

/// 裏のスレッドで PDF を書き出す材料: 本の写し（`Workbook::save_copy`）・シートの番号・印刷設定
/// （SH-M5-5s8。`csv_open::SaveJob` と同じく、写しを作る・捨てるのは CALC_STACK_BYTES のスタックの上）。
pub struct PdfJob {
    wb: Option<ppew_sml::Workbook>,
    sheet: u32,
    setup: PrintSetup,
}

impl PdfJob {
    /// 画面のスレッドで写しを作る。写しを作れなければ文言。
    pub fn new(wb: &ppew_sml::Workbook, sheet: u32, setup: PrintSetup) -> Result<Self, String> {
        let wb = wb
            .save_copy()
            .map_err(|_| "PDF に書き出せません。表の写しを作れませんでした".to_string())?;
        Ok(Self {
            wb: Some(wb),
            sheet,
            setup,
        })
    }

    /// 表を組み立てて PDF のバイト列にする（裏のスレッドで呼ぶ）。panic しても写しは大きなスタックで捨てる。
    pub fn run(mut self) -> Result<Vec<u8>, String> {
        let wb = self.wb.take();
        let (sheet, setup) = (self.sheet, &self.setup);
        let broken = || "PDF に書き出せません。表を組み立てられませんでした".to_string();
        ppew_sml::on_calc_stack(move || {
            let r = wb.as_ref().map_or_else(
                || Err(broken()),
                |wb| {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let mut fonts = FontSystem::new();
                        let mut g = crate::book::SheetGrid::from_sheet(wb, sheet, &mut fonts);
                        g.show_exact(wb, sheet);
                        let charts: Vec<ChartView> = wb
                            .charts(sheet)
                            .into_iter()
                            .map(|c| build_view(c, g.col_axis(), g.row_axis(), &mut fonts))
                            .collect();
                        export_with_charts(&g, setup, &charts, &mut fonts)
                            .map_err(|e| error_text(&e))
                    }))
                    .unwrap_or_else(|_| Err(broken()))
                },
            );
            drop(wb);
            r
        })
        .unwrap_or_else(|_| Err(broken()))
    }
}

impl Drop for PdfJob {
    /// `run` を呼ばずに捨てたときも、写しは大きなスタックで捨てる。
    fn drop(&mut self) {
        if let Some(wb) = self.wb.take() {
            let _ = ppew_sml::on_calc_stack(move || drop(wb));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pdf_name_follows_the_file() {
        use super::suggested_name;
        let p = Some(std::path::Path::new("/tmp/見積.xlsx"));
        assert_eq!(suggested_name(p, "Sheet1", false), "見積.pdf");
        assert_eq!(suggested_name(p, "明細", true), "見積_明細.pdf");
        assert_eq!(suggested_name(None, "Sheet1", false), "Sheet1.pdf");
    }

    use super::*;
    use crate::grid::DemoSource;
    use ppew_core::display_list::Glyph;

    fn ax(n: usize, w: f32) -> Axis {
        Axis::new(n, w, &[])
    }

    #[test]
    fn breaks_boundaries() {
        let a = ax(6, 10.0);
        assert_eq!(page_breaks(&a, 0..6, 30.0, &[]), vec![0..3, 3..6]); // ちょうど収まる
        assert_eq!(page_breaks(&a, 0..6, 29.9, &[]), vec![0..2, 2..4, 4..6]); // 1つ超え
        let single: Vec<_> = (0..6).map(|i| i..i + 1).collect();
        assert_eq!(page_breaks(&a, 0..6, 5.0, &[]), single); // 単独で超える
        assert_eq!(page_breaks(&a, 2..5, 100.0, &[]), vec![2..5]);
        assert!(page_breaks(&a, 3..3, 100.0, &[]).is_empty());
        let v = Axis::new(4, 10.0, &[(1, 25.0)]);
        assert_eq!(page_breaks(&v, 0..4, 30.0, &[]), vec![0..1, 1..2, 2..4]);
    }

    #[test]
    fn scale_rules() {
        let z = (0.0, 0.0);
        assert_eq!(scale_factor(Scale::Percent(50), z, z), 0.5);
        assert_eq!(scale_factor(Scale::Percent(5), z, z), 0.1);
        assert_eq!(scale_factor(Scale::Percent(900), z, z), 4.0);
        let fit = |wide: bool, tall| Scale::Fit {
            wide: wide.then_some(1),
            tall,
        };
        let a = (500.0, 300.0);
        let wide = fit(true, None);
        assert_eq!(scale_factor(wide, (1000.0, 9e9), a), 0.5); // 高さは見ない
        assert_eq!(scale_factor(wide, (400.0, 0.0), a), 1.0); // 拡大しない
        assert_eq!(scale_factor(wide, (0.0, 0.0), a), 1.0);
        assert_eq!(scale_factor(wide, (1e9, 0.0), a), 0.1);
        assert_eq!(scale_factor(fit(false, Some(2)), (9e9, 1200.0), a), 0.5); // 幅は見ない
        assert_eq!(scale_factor(fit(false, Some(1)), (0.0, 1200.0), a), 0.25);
        assert_eq!(scale_factor(fit(false, Some(0)), (0.0, 1200.0), a), 1.0); // 0 は自動
        assert_eq!(scale_factor(fit(true, Some(1)), (1000.0, 1200.0), a), 0.25); // 小さい方
        assert_eq!(scale_factor(fit(true, Some(4)), (1000.0, 1200.0), a), 0.5);
        assert_eq!(scale_factor(fit(false, None), (1e9, 1e9), a), 1.0); // 自動・自動は 100%
        let wn = |n| Scale::Fit {
            wide: Some(n),
            tall: None,
        };
        assert_eq!(scale_factor(wn(2), (2000.0, 0.0), a), 0.5); // 横 2 ページ
        assert_eq!(scale_factor(wn(0), (2000.0, 0.0), a), 1.0); // 0 は自動
    }

    #[test]
    fn paper_and_orientation() {
        let mut s = PrintSetup::default();
        assert_eq!(s.page_pt(), (595.28, 841.89));
        s.landscape = true;
        assert_eq!(s.page_pt(), (841.89, 595.28));
        s.paper = Paper::Letter;
        assert_eq!(s.page_pt(), (792.0, 612.0));
    }

    #[test]
    fn from_info_maps_setup() {
        let d = PrintSetup::from_info(&Default::default());
        assert_eq!(d.paper, Paper::A4);
        assert_eq!(d.scale, Scale::Percent(100));
        assert!((d.margins.left - 50.4).abs() < 0.01 && (d.margins.top - 54.0).abs() < 0.01);
        assert_eq!(d.range, None);
        let i = ppew_sml::PrintSetupInfo {
            paper: Some(8),
            landscape: true,
            margins_in: [1.0, 0.5, 1.0, 0.5],
            scale_pct: Some(50),
            print_area: Some((1, 2, 3, 4)),
            ..Default::default()
        };
        let s = PrintSetup::from_info(&i);
        assert_eq!((s.paper, s.landscape), (Paper::A3, true));
        assert_eq!(s.page_pt(), (1190.55, 841.89));
        assert_eq!(s.margins.right, 72.0);
        assert_eq!(s.scale, Scale::Percent(50));
        assert_eq!(
            s.range,
            Some(Merge {
                r0: 1,
                c0: 2,
                r1: 3,
                c1: 4
            })
        );
        let fit_scale = |fit_to_page, wide, tall| {
            PrintSetup::from_info(&ppew_sml::PrintSetupInfo {
                fit_to_page,
                fit_to_width_pages: wide,
                fit_to_height: tall,
                scale_pct: Some(50),
                ..Default::default()
            })
            .scale
        };
        let f = |wide, tall| Scale::Fit { wide, tall };
        assert_eq!(fit_scale(true, Some(1), None), f(Some(1), None));
        assert_eq!(fit_scale(true, None, Some(3)), f(None, Some(3)));
        assert_eq!(fit_scale(true, Some(2), Some(3)), f(Some(2), Some(3)));
        // fitToPage が立っていれば幅・高さとも自動でも scale（50%）は使わない。
        assert_eq!(fit_scale(true, None, None), f(None, None));
        // 立っていなければ幅・高さの値があっても scale。
        assert_eq!(fit_scale(false, Some(1), Some(1)), Scale::Percent(50));
        let brk = PrintSetup::from_info(&ppew_sml::PrintSetupInfo {
            row_breaks: vec![5, 10],
            col_breaks: vec![3],
            ..Default::default()
        });
        assert_eq!((brk.row_breaks, brk.col_breaks), (vec![5, 10], vec![3]));
        for (n, p) in [
            (1, Paper::Letter),
            (5, Paper::Legal),
            (9, Paper::A4),
            (11, Paper::A5),
            (99, Paper::A4),
        ] {
            assert_eq!(Paper::from_xlsx(Some(n)), p);
        }
    }

    #[test]
    fn page_grid_counts() {
        // 列幅 64px・行高 20px。A4 縦の内容幅 494.48pt = 659px → 10 列、高さ 733.89pt = 978px → 48 行。
        let src = DemoSource::new(100, 25);
        let s = PrintSetup::default();
        let g = page_grid(&src, &s);
        assert_eq!(g.len(), 9); // 列 10+10+5、行 48+48+4
        assert_eq!(g[0], (0..48, 0..10));
        assert_eq!(g[1], (48..96, 0..10)); // 下へ先に進む
        assert_eq!(g[3], (0..48, 10..20));
        assert_eq!(g[8], (96..100, 20..25));
        // 1ページ幅に合わせる（25 列 = 1200pt → 約 0.41 倍。行は 100 行が 1 ページに収まる）。
        let fit = PrintSetup {
            scale: Scale::Fit {
                wide: Some(1),
                tall: None,
            },
            ..s.clone()
        };
        let g = page_grid(&src, &fit);
        assert!(g.iter().all(|(_, c)| *c == (0..25)));
        let ranged = PrintSetup {
            range: Some(Merge {
                r0: 1,
                c0: 1,
                r1: 2,
                c1: 2,
            }),
            ..s.clone()
        };
        assert_eq!(page_grid(&src, &ranged), vec![(1..3, 1..3)]);
        let bad = PrintSetup {
            range: Some(Merge {
                r0: 5,
                c0: 0,
                r1: 2,
                c1: 2,
            }),
            ..s
        };
        assert!(page_grid(&src, &bad).is_empty());
        let err = plan(&src, &bad).err().map(|e| error_text(&e));
        assert_eq!(
            err.as_deref(),
            Some(
                "PDF に書き出せません。印刷範囲がシートの外を指しています。Excel で印刷範囲を設定し直してください"
            )
        );
    }

    #[test]
    fn pdf_error_text_is_for_sheets() {
        assert_eq!(
            error_text(&PdfError::NoPages),
            "PDF に書き出せません。書き出す中身がありません"
        );
        assert_eq!(
            error_text(&PdfError::BadFont { page: 2 }),
            "PDF に書き出せません。3 ページ目のフォントを読めません"
        );
        assert_eq!(
            error_text(&PdfError::BadPageSize { page: 0 }),
            "PDF に書き出せません。用紙の大きさが正しくありません"
        );
        assert!(
            error_text(&PdfError::Io(std::io::Error::other("x")))
                .starts_with("PDF を保存できません")
        );
    }

    /// 列 [100, 64, 64, 64, 64, 64]・行 [30, 20, 20, 20, 20, 20] の表。
    struct Fix {
        ca: Axis,
        ra: Axis,
        cells: Vec<((usize, usize), &'static str, CellStyle)>,
        used: (usize, usize),
    }

    impl Fix {
        fn new(cells: Vec<((usize, usize), &'static str, CellStyle)>) -> Self {
            Self {
                ca: Axis::new(6, 64.0, &[(0, 100.0)]),
                ra: Axis::new(6, 20.0, &[(0, 30.0)]),
                cells,
                used: (6, 6),
            }
        }
        fn cell(&self, r: usize, c: usize) -> Option<&((usize, usize), &'static str, CellStyle)> {
            self.cells.iter().find(|x| x.0 == (r, c))
        }
    }

    impl CellSource for Fix {
        fn rows(&self) -> usize {
            6
        }
        fn cols(&self) -> usize {
            6
        }
        fn col_axis(&self) -> &Axis {
            &self.ca
        }
        fn row_axis(&self) -> &Axis {
            &self.ra
        }
        fn value(&self, r: usize, c: usize) -> String {
            self.cell(r, c).map(|x| x.1.to_string()).unwrap_or_default()
        }
        fn style(&self, r: usize, c: usize) -> CellStyle {
            self.cell(r, c).map(|x| x.2.clone()).unwrap_or_default()
        }
        fn used(&self) -> (usize, usize) {
            self.used
        }
    }

    fn rect_of(s: &Shape) -> (Emu, Emu, Emu, Emu) {
        let r = s.transform.rect;
        (r.x, r.y, r.width, r.height)
    }

    fn fill_of(s: &Shape) -> Option<Fill> {
        match &s.kind {
            ShapeKind::Geometry(g) => g.fill.clone(),
            _ => None,
        }
    }

    fn e4((x, y, w, h): (f32, f32, f32, f32)) -> (Emu, Emu, Emu, Emu) {
        (emu(x), emu(y), emu(w), emu(h))
    }

    #[test]
    fn page_shapes_fixed_values() {
        let border = Some(crate::render_format::Border {
            width: 2.0,
            color: 0x445566,
        });
        let boxed = CellStyle {
            bg: Some(0x112233),
            borders: crate::render_format::Borders {
                top: border,
                right: border,
                bottom: border,
                left: border,
            },
            ..CellStyle::default()
        };
        let src = Fix::new(vec![
            ((1, 2), "1", CellStyle::default()),
            ((2, 3), "abcdefgh", CellStyle::default()),
            ((3, 1), "", boxed),
        ]);
        let setup = PrintSetup {
            margins: Margins {
                left: 36.0,
                top: 72.0,
                right: 36.0,
                bottom: 72.0,
            },
            ..PrintSetup::default()
        };
        // 倍率 0.5 → 1px = 0.375pt。ページの左上は列1・行1。
        let cells = src.marked(0..6, 0..6, usize::MAX).unwrap();
        let shapes = page_shapes(&src, (&(1..4), &(1..5)), &cells, &setup, 0.5, 0.0);
        let got: Vec<_> = shapes.iter().map(|s| (rect_of(s), fill_of(s))).collect();
        let bg = Some(Fill::Solid(color(0x112233)));
        let ink = Some(Fill::Solid(color(0x445566)));
        let want = vec![
            // C1 相当（数値は右寄せではみ出さない）。
            (e4((60.0, 72.0, 24.0, 7.5)), None),
            // 既定の大きさ 14.67px で 8 文字 → 72.5px > 64 → 右の空セル 1 つへはみ出す。
            (e4((84.0, 79.5, 48.0, 7.5)), None),
            (e4((36.0, 87.0, 24.0, 7.5)), bg),
            // 罫線（太さ 2px * 0.375 = 0.75pt、線の中心が辺に乗る）。上・下・左・右。
            (e4((36.0, 86.625, 24.0, 0.75)), ink.clone()),
            (e4((36.0, 94.125, 24.0, 0.75)), ink.clone()),
            (e4((35.625, 87.0, 0.75, 7.5)), ink.clone()),
            (e4((59.625, 87.0, 0.75, 7.5)), ink),
        ];
        assert_eq!(got, want);
        // 文字の有無。
        let has_text = |s: &Shape| matches!(&s.kind, ShapeKind::Geometry(g) if g.text.is_some());
        assert_eq!(
            shapes.iter().map(has_text).collect::<Vec<_>>(),
            [true, true, false, false, false, false, false]
        );
    }

    /// 濃い塗りの上の白い文字も、ファイルの指定どおりに書き出す。
    #[test]
    fn data_bar_is_drawn_and_value_can_be_hidden() {
        let st = |show_value| CellStyle {
            data_bar: Some(ppew_sml::DataBarFmt {
                len: 0.5,
                color: 0x638ec6,
                negative_color: 0xff0000,
                axis: 0.0,
                show_value,
            }),
            ..CellStyle::default()
        };
        let src = Fix::new(vec![((0, 0), "7", st(true)), ((1, 0), "7", st(false))]);
        let setup = PrintSetup::default();
        let shapes = page_shapes(
            &src,
            (&(0..2), &(0..1)),
            &[(0, 0), (1, 0)],
            &setup,
            1.0,
            0.0,
        );
        let has_text = |s: &Shape| matches!(&s.kind, ShapeKind::Geometry(g) if g.text.is_some());
        // 値を出すセルは 塗り・バー・文字、出さないセルは 塗り・バー
        assert_eq!(
            shapes.iter().map(has_text).collect::<Vec<_>>(),
            [false, false, true, false, false]
        );
        assert_eq!(rect_of(&shapes[1]).2.0, rect_of(&shapes[0]).2.0 / 2);
    }

    #[test]
    fn text_color_is_kept_as_specified() {
        let ink = |c| {
            let st = CellStyle {
                color: c,
                ..CellStyle::default()
            };
            text_body("x", false, &st, 1.0, (64.0, 20.0)).paragraphs[0].runs[0]
                .props
                .color
        };
        assert_eq!(ink(Some(0xffffff)), Color::rgb(0xff, 0xff, 0xff));
        assert_eq!(ink(None), Color::BLACK);
    }

    #[test]
    fn rect_shape_is_filled_rect() {
        let s = rect_shape((1.0, 2.0, 3.0, 4.0), Some(color(0xabcdef)), None);
        let ShapeKind::Geometry(g) = &s.kind else {
            panic!("not geometry")
        };
        assert_eq!(g.preset.as_deref(), Some("rect"));
        assert_eq!(g.fill, Some(Fill::Solid(Color::rgb(0xab, 0xcd, 0xef))));
        assert_eq!(rect_of(&s), e4((1.0, 2.0, 3.0, 4.0)));
    }

    #[test]
    fn color_splits_bytes() {
        assert_eq!(color(0x123456), Color::rgb(0x12, 0x34, 0x56));
    }

    #[test]
    fn text_body_values() {
        let st = CellStyle {
            size: Some(16.0),
            wrap: true,
            ..CellStyle::default()
        };
        let b = text_body("x", false, &st, 0.5, (64.0, 40.0));
        assert_eq!(b.paragraphs[0].runs[0].props.size, 600); // 16px * 0.75 * 0.5 = 6pt
        let inset = emu(1.125); // 3px * 0.75 * 0.5
        // 行の高さ 16px * 1.3 = 20.8px。下揃えは 40 - 20.8 = 19.2px 下げる（* 0.75 * 0.5）
        assert_eq!(b.insets, [inset, emu(7.2), inset, Emu(0)]);
        assert_eq!(b.paragraphs[0].line_spacing_points, Some(emu(7.8)));
        assert_eq!(b.anchor, VerticalAnchor::Top);
        assert!(b.wrap);
        let d = text_body("x", false, &CellStyle::default(), 0.5, (64.0, 20.0));
        assert_eq!(d.paragraphs[0].runs[0].props.size, 550); // 既定 11pt * 0.5
        assert!(!d.wrap);
    }

    #[test]
    fn print_range_boundaries() {
        let src = DemoSource::new(10, 8);
        let with = |r0, c0, r1, c1| PrintSetup {
            range: Some(Merge { r0, c0, r1, c1 }),
            ..PrintSetup::default()
        };
        let pr = |s: &PrintSetup| print_range(&src, s);
        assert!(pr(&with(0, 0, 9, 7)).is_some()); // ちょうど最後の行・列
        assert_eq!(pr(&with(0, 0, 10, 7)), None); // 行が1つ超え
        assert_eq!(pr(&with(0, 0, 9, 8)), None); // 列が1つ超え
        assert_eq!(pr(&with(0, 3, 9, 2)), None); // 列だけ逆
        assert_eq!(pr(&with(3, 0, 2, 7)), None); // 行だけ逆
        // 使用範囲が空なら印刷するものが無い（行か列の片方が 0 でも）。
        let mut f = Fix::new(vec![]);
        for used in [(5, 0), (0, 5), (0, 0)] {
            f.used = used;
            assert_eq!(print_range(&f, &PrintSetup::default()), None);
        }
    }

    #[test]
    fn pdf_skips_hidden_rows_and_cols() {
        // 行 2 は高さ 0、列 3 は幅 0（非表示）。そこのセルは描かない（Excel は印刷しない）。
        let mut f = Fix::new(vec![
            ((0, 0), "VISIBLEAA", CellStyle::default()),
            ((2, 0), "HIDDENROW", CellStyle::default()),
            ((0, 3), "HIDDENCOL", CellStyle::default()),
        ]);
        f.ra = Axis::new(6, 20.0, &[(2, 0.0)]);
        f.ca = Axis::new(6, 64.0, &[(3, 0.0)]);
        let s = PrintSetup::default();
        let (k, pages) = plan(&f, &s).unwrap();
        let cells = f.marked(0..6, 0..6, usize::MAX).unwrap();
        let shapes = page_shapes(&f, (&pages[0].0, &pages[0].1), &cells, &s, k, 0.0);
        assert_eq!(shapes.len(), 1);
        let mut fonts = FontSystem::bundled_only();
        let bytes = export_sheet_pdf(&f, &s, &mut fonts).unwrap();
        let p = std::env::temp_dir().join(format!("ppew-sheets-hidden-{}.pdf", std::process::id()));
        std::fs::write(&p, &bytes).unwrap();
        let out = std::process::Command::new("pdftotext")
            .args(["-enc", "UTF-8"])
            .arg(&p)
            .arg("-")
            .output();
        let _ = std::fs::remove_file(&p);
        if let Ok(o) = out {
            let t = String::from_utf8_lossy(&o.stdout);
            assert!(t.contains("VISIBLEAA"), "{t}");
            assert!(!t.contains("HIDDENROW") && !t.contains("HIDDENCOL"), "{t}");
        }
    }

    #[test]
    fn fit_width_factor_uses_range_width() {
        // 列2..=21 の 20 列 = 1280px = 960pt を内容幅 494.48pt に収める。
        let src = DemoSource::new(5, 30);
        let s = PrintSetup {
            scale: Scale::Fit {
                wide: Some(1),
                tall: None,
            },
            range: Some(Merge {
                r0: 0,
                c0: 2,
                r1: 4,
                c1: 21,
            }),
            ..PrintSetup::default()
        };
        let (k, _) = plan(&src, &s).unwrap();
        assert!((k - 494.48 / 960.0).abs() < 1e-5, "{k}");
    }

    #[test]
    fn scale_fit_without_size() {
        let s = Scale::Fit {
            wide: Some(1),
            tall: Some(1),
        };
        assert_eq!(scale_factor(s, (-5.0, -5.0), (500.0, 500.0)), 1.0);
        assert_eq!(scale_factor(s, (0.0, 0.0), (0.0, 0.0)), 1.0);
    }

    fn fit(wide: bool, tall: Option<u32>) -> PrintSetup {
        PrintSetup::from_info(&ppew_sml::PrintSetupInfo {
            fit_to_page: wide || tall.is_some(),
            fit_to_width_pages: wide.then_some(1),
            fit_to_height: tall,
            scale_pct: Some(50),
            ..Default::default()
        })
    }

    /// （列のページ数, 行のページ数, 倍率）。
    fn counts(src: &dyn CellSource, s: &PrintSetup) -> (usize, usize, f32) {
        let (k, pages) = plan(src, s).unwrap();
        let rows = pages.iter().filter(|p| p.1 == pages[0].1).count();
        (pages.len() / rows, rows, k)
    }

    #[test]
    fn fit_to_pages_counts() {
        // 100 行 × 25 列 = 1500pt × 1200pt。A4 縦の内容は 494.48pt × 733.89pt。
        let src = DemoSource::new(100, 25);
        // 縦 1 ページ（横は自動）: 0.489 倍で 100 行が 1 ページ、列は 21 列ずつ 2 ページ。
        let (c, r, k) = counts(&src, &fit(false, Some(1)));
        assert_eq!((c, r), (2, 1));
        assert!((k - 733.89 / 1500.0).abs() < 1e-3, "{k}");
        // 縦 2 ページ: 0.978 倍で 50 行ずつ、列は 10 列ずつ 3 ページ。
        let (c, r, _) = counts(&src, &fit(false, Some(2)));
        assert_eq!((c, r), (3, 2));
        // 横 1 ページ（縦は自動）: 0.412 倍で 25 列が 1 ページ、100 行も 1 ページに入る。
        let (c, r, k) = counts(&src, &fit(true, None));
        assert_eq!((c, r), (1, 1));
        assert!((k - 494.48 / 1200.0).abs() < 1e-3, "{k}");
        // 横 1 × 縦 1: 縦の方が厳しい（300 行 = 4500pt → 0.163 倍）。
        let tall = DemoSource::new(300, 25);
        let (c, r, k) = counts(&tall, &fit(true, Some(1)));
        assert_eq!((c, r), (1, 1));
        assert!((k - 733.89 / 4500.0).abs() < 1e-3, "{k}");
        // 横 1 × 縦 4 なら横の方が厳しい（0.412 倍。300 行 = 1854pt → 縦 3 ページ）。
        let (c, r, k) = counts(&tall, &fit(true, Some(4)));
        assert_eq!((c, r), (1, 3));
        assert!((k - 494.48 / 1200.0).abs() < 1e-3, "{k}");
        // fitToPage なし → scale_pct の 50%: 20 列・97 行ずつ → 2 × 2。
        assert_eq!(counts(&src, &fit(false, None)), (2, 2, 0.5));
    }

    #[test]
    fn fit_to_pages_respects_row_boundaries() {
        // 高さ 400px の行 5 本 = 1500pt。縦 2 ページの見積もり 0.978 倍では 1 ページ 2 行（3 ページ）なので、
        // 3 行が入る 0.8154 倍（733.89 / 900）まで下げる。
        let mut f = Fix::new(vec![]);
        f.ra = Axis::new(6, 400.0, &[]);
        f.used = (5, 1);
        let (c, r, k) = counts(&f, &fit(false, Some(2)));
        assert_eq!((c, r), (1, 2));
        assert!((k - 733.89 / 900.0).abs() < 1e-4, "{k}");
        assert_eq!(page_grid(&f, &fit(false, Some(2)))[0].0, 0..3);
        // 10% でも収まらなければ 10%（Excel の下限）。5000 行 = 75000pt。
        let huge = DemoSource::new(5000, 1);
        let (_, r, k) = counts(&huge, &fit(false, Some(1)));
        assert_eq!(k, 0.1);
        assert!(r > 1);
    }

    #[test]
    fn manual_breaks_split_then_auto() {
        let a = ax(6, 10.0);
        // 3 つずつ入る幅で、2 の前に手動の改ページ → 0..2 の後は続きから自動で詰める。
        assert_eq!(page_breaks(&a, 0..6, 30.0, &[2]), vec![0..2, 2..5, 5..6]);
        assert_eq!(page_breaks(&a, 0..6, 30.0, &[4, 1]), vec![0..1, 1..4, 4..6]); // 順不同
        // 範囲の先頭・終わり・外の改ページは空のページを作らず、効かない。
        for b in [0, 6, 7, 9] {
            assert_eq!(page_breaks(&a, 0..6, 30.0, &[b]), vec![0..3, 3..6], "{b}");
        }
        assert_eq!(page_breaks(&a, 2..6, 30.0, &[1, 2]), vec![2..5, 5..6]);
        assert_eq!(page_breaks(&a, 0..6, 30.0, &[3]), vec![0..3, 3..6]); // 自動と同じ所
        let each: Vec<_> = (0..6).map(|i| i..i + 1).collect();
        assert_eq!(page_breaks(&a, 0..6, 100.0, &[1, 2, 3, 4, 5]), each);
    }

    #[test]
    fn plan_uses_manual_breaks_unless_fit() {
        // 100 行 × 25 列（A4 縦 100% は 48 行・10 列ずつ）。
        let src = DemoSource::new(100, 25);
        let s = PrintSetup {
            row_breaks: vec![30, 200],
            col_breaks: vec![4],
            ..PrintSetup::default()
        };
        let g = page_grid(&src, &s);
        let rows: Vec<_> = g
            .iter()
            .filter(|p| p.1 == g[0].1)
            .map(|p| p.0.clone())
            .collect();
        assert_eq!(rows, vec![0..30, 30..78, 78..100]);
        let mut cols: Vec<_> = g.iter().map(|p| p.1.clone()).collect();
        cols.dedup();
        assert_eq!(cols, vec![0..4, 4..14, 14..24, 24..25]);
        // fitToPage（自動・自動）のときは改ページを無視し、scale も使わず 100%。
        let f = PrintSetup {
            scale: Scale::Fit {
                wide: None,
                tall: None,
            },
            ..s.clone()
        };
        let (k, pages) = plan(&src, &f).unwrap();
        assert_eq!(k, 1.0);
        assert_eq!(pages, page_grid(&src, &PrintSetup::default()));
        // 横 1 × 縦 N（自動）・横 N × 縦 1 も改ページを無視する。
        assert_eq!(counts(&src, &fit(true, None)).0, 1);
        let wide2 = PrintSetup {
            scale: Scale::Fit {
                wide: Some(2),
                tall: Some(1),
            },
            ..s
        };
        let (c, r, _) = counts(&src, &wide2);
        assert!(c <= 2 && r == 1, "{c} {r}");
    }

    #[test]
    fn fit_n_wide() {
        // 横 2 ページ（縦は自動）: 25 列 = 1200pt を 2 × 494.48pt に → 列は 2 ページ以内。
        let src = DemoSource::new(100, 25);
        let s = PrintSetup {
            scale: Scale::Fit {
                wide: Some(2),
                tall: None,
            },
            ..PrintSetup::default()
        };
        let (c, _, k) = counts(&src, &s);
        assert_eq!(c, 2);
        assert!(k <= 2.0 * 494.48 / 1200.0 + 1e-4, "{k}");
    }

    #[test]
    fn print_breaks_fixture_pages() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/print_breaks.xlsx");
        let wb = ppew_sml::open_xlsx_bytes(&std::fs::read(p).unwrap()).unwrap();
        let src = DemoSource::new(40, 10);
        let range = Some(Merge {
            r0: 0,
            c0: 0,
            r1: 15,
            c1: 5,
        });
        // シート1: fitToPage（自動・自動）・scale 50 → 改ページ（行 5・10、列 3）を無視して 100%・1 ページ。
        let s1 = PrintSetup {
            range,
            ..PrintSetup::from_info(&wb.print_setup(0))
        };
        assert_eq!(
            s1.scale,
            Scale::Fit {
                wide: None,
                tall: None
            }
        );
        let (k, pages) = plan(&src, &s1).unwrap();
        assert_eq!((k, pages.len()), (1.0, 1));
        // 同じ改ページで fitToPage が無ければ 行 3 × 列 2 = 6 ページ。
        let s1p = PrintSetup {
            scale: Scale::Percent(100),
            ..s1
        };
        let g = page_grid(&src, &s1p);
        assert_eq!(g.len(), 6);
        assert_eq!(
            g.iter().map(|p| p.0.clone()).take(3).collect::<Vec<_>>(),
            vec![0..5, 5..10, 10..16]
        );
        assert_eq!((g[0].1.clone(), g[3].1.clone()), (0..3, 3..6));
        // シート2: 横 2 × 縦 3。
        assert_eq!(
            PrintSetup::from_info(&wb.print_setup(1)).scale,
            Scale::Fit {
                wide: Some(2),
                tall: Some(3)
            }
        );
    }

    #[test]
    fn write_atomic_writes_bytes() {
        let dir = std::env::temp_dir().join(format!("ppew-sheets-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("out.pdf");
        std::fs::write(&p, b"old").unwrap();
        write_atomic(&p, ppew_ui::files::Existing::Own, b"%PDF-new").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"%PDF-new");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1); // 一時ファイルは残らない
        let missing = dir.join("no/such/dir.pdf");
        assert!(write_atomic(&missing, ppew_ui::files::Existing::Own, b"x").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn charts_are_drawn_and_extend_the_print_range() {
        use ppew_sml::{CellAnchor, ChartAnchor, ChartContent, SheetChart};
        let at = |row, col| CellAnchor {
            row,
            col,
            row_off: 0,
            col_off: 0,
        };
        let src = DemoSource::new(30, 8);
        let mut fonts = FontSystem::bundled_only();
        let chart = SheetChart {
            anchor: ChartAnchor::TwoCell {
                from: at(2, 2),
                to: at(12, 6),
            },
            part: String::new(),
            content: ChartContent::Chart(ppew_core::model::Chart {
                kind: ppew_core::model::ChartKind::Bar,
                title: Some("CHARTTITLE".into()),
                series: vec![ppew_core::model::ChartSeries {
                    values: vec![Some(1.0), Some(3.0)],
                    ..Default::default()
                }],
                ..Default::default()
            }),
            gridlines: true,
            axis_titles: Default::default(),
        };
        let views = vec![build_view(
            chart,
            src.col_axis(),
            src.row_axis(),
            &mut fonts,
        )];
        let s = PrintSetup::default();
        assert_eq!(with_chart_range(&src, &s, &[]), s);
        let bytes = export_with_charts(&src, &s, &views, &mut fonts).unwrap();
        assert_ne!(bytes, export_sheet_pdf(&src, &s, &mut fonts).unwrap());
        let p = std::env::temp_dir().join(format!("ppew-sheets-chart-{}.pdf", std::process::id()));
        std::fs::write(&p, &bytes).unwrap();
        // -raw（書いた順）: 並び直すと、poppler の版しだいで下のセルの文字が題の中に混ざる。
        let out = std::process::Command::new("pdftotext")
            .args(["-raw", "-enc", "UTF-8"])
            .arg(&p)
            .arg("-")
            .output();
        let _ = std::fs::remove_file(&p);
        if let Ok(o) = out {
            let t = String::from_utf8_lossy(&o.stdout);
            assert!(t.contains("CHARTTITLE"), "{t}");
        }
    }

    #[test]
    fn own_dots_replaces_the_mark_glyph_with_a_circle_over_the_digit() {
        let glyph = |x: f32, advance: f32, text_range: Range<usize>| Glyph {
            id: 1,
            x,
            y: 0.0,
            advance,
            text_range,
        };
        let mut list = DisplayList {
            items: vec![DisplayItem::Glyphs {
                font: FontId(0),
                size: 10.0,
                color: Color::BLACK,
                origin: Point { x: 100.0, y: 50.0 },
                text: "3\u{307}".into(),
                glyphs: vec![glyph(0.0, 6.0, 0..1), glyph(6.0, 0.0, 1..3)],
                variations: Vec::new(),
                synthetic_bold: false,
                skew: None,
            }],
            ..DisplayList::default()
        };
        own_dots(&mut list);
        let [
            DisplayItem::Glyphs { glyphs, .. },
            DisplayItem::Fill { path, .. },
        ] = &list.items[..]
        else {
            panic!("{:?}", list.items);
        };
        assert_eq!(glyphs.len(), 1);
        // 数字の中央（103）の、下の線（50）より字の高さ分だけ上。
        let PathEl::MoveTo(p) = path.0[0] else {
            panic!();
        };
        assert!(
            (p.x - 103.7).abs() < 0.01 && (p.y - 41.4).abs() < 0.01,
            "{p:?}"
        );
    }

    #[test]
    fn writes_searchable_pdf() {
        let src = DemoSource::new(30, 4);
        let mut fonts = FontSystem::bundled_only();
        let bytes = export_sheet_pdf(&src, &PrintSetup::default(), &mut fonts).unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        let p = std::env::temp_dir().join(format!("ppew-sheets-{}.pdf", std::process::id()));
        std::fs::write(&p, &bytes).unwrap();
        let out = std::process::Command::new("pdftotext")
            .args(["-enc", "UTF-8"])
            .arg(&p)
            .arg("-")
            .output();
        let _ = std::fs::remove_file(&p);
        if let Ok(o) = out {
            let t = String::from_utf8_lossy(&o.stdout);
            let probe = src.value(0, 1);
            assert!(t.contains(&probe), "{probe} not in {t}");
        }
        let empty = DemoSource::new(0, 0);
        assert!(matches!(
            export_sheet_pdf(&empty, &PrintSetup::default(), &mut fonts),
            Err(PdfError::NoPages)
        ));
    }

    /// 写しから裏で書き出す（SH-M5-5s8）: 中身が PDF に出る・空のシートは断る・押さずに捨てても落ちない。
    /// 呼ぶのは小さいスタックのスレッド（写しを作る・捨てるのは run・Drop の中の大きなスタック）。
    #[test]
    fn pdf_job_runs_on_copy() {
        let n = ppew_sml::SmlLimits::default().max_formula_ops;
        let wb = ppew_sml::on_calc_stack(|| {
            let mut wb = ppew_sml::new_workbook().ok()?;
            wb.set_input(0, 1, 1, "見出しPDF").ok()?;
            for row in 2..=10 {
                wb.set_input(0, row, 2, &format!("={}1", "1+".repeat(n)))
                    .ok()?;
            }
            Some((wb, ppew_sml::new_workbook().ok()?))
        })
        .ok()
        .flatten()
        .unwrap_or_else(|| unreachable!("本を作れない"));
        let (wb, empty) = wb;
        let job = |w| PdfJob::new(w, 0, PrintSetup::default()).ok();
        let jobs = [job(&wb), job(&empty), job(&wb)];
        let got = std::thread::Builder::new()
            .stack_size(160 << 10)
            .spawn(move || {
                let [a, b, c] = jobs;
                drop(c); // 書き出さずに捨てる
                (a.map(PdfJob::run), b.map(PdfJob::run))
            })
            .unwrap()
            .join()
            .unwrap();
        let _ = ppew_sml::on_calc_stack(move || drop((wb, empty)));
        let bytes = got.0.unwrap().unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        assert_eq!(
            got.1.unwrap(),
            Err(error_text(&PdfError::NoPages)),
            "空のシートは断る"
        );
    }

    #[test]
    fn pdf_done_text_has_file_name() {
        let p = std::path::Path::new("/tmp/フォルダ/売上.pdf");
        assert_eq!(done_text(p), "PDF に書き出しました: 売上.pdf");
    }

    fn every(n: usize) -> Vec<usize> {
        (1..n).collect()
    }

    #[test]
    fn page_limit_exact_and_one_over() {
        // 手動の改ページを 1 行・1 列ごとに置いて、ページ数を決め打ちにする。
        let at = |rows, cols| {
            let s = PrintSetup {
                row_breaks: every(rows),
                col_breaks: every(cols),
                ..PrintSetup::default()
            };
            plan(&DemoSource::new(rows, cols), &s).map(|p| p.1.len())
        };
        assert_eq!(at(100, 100).unwrap(), MAX_PDF_PAGES); // ちょうど
        let err = at(137, 73).unwrap_err(); // 10,001 ページ
        assert_eq!(
            error_text(&err),
            format!("PDF に書き出せません。{MSG_TOO_MANY_PAGES}")
        );
    }

    #[test]
    fn huge_used_range_is_refused() {
        // A1:XFD1048576 が使用範囲（改ページなし）。全マスを回さずに断る。
        let src = DemoSource::new(1_048_576, 16_384);
        let t = std::time::Instant::now();
        assert!(plan(&src, &PrintSetup::default()).is_err());
        let fit = PrintSetup {
            scale: Scale::Fit {
                wide: Some(1),
                tall: None,
            },
            ..PrintSetup::default()
        };
        assert!(plan(&src, &fit).is_err());
        assert!(t.elapsed().as_secs() < 30);
    }

    #[test]
    fn bad_margins_are_clamped() {
        for v in [1e30, f32::INFINITY, f32::NAN, -50.0] {
            let s = PrintSetup {
                margins: Margins {
                    left: v,
                    top: v,
                    right: v,
                    bottom: v,
                },
                ..PrintSetup::default()
            };
            let m = s.margins_pt();
            let (cw, ch) = s.content_pt();
            assert!(
                cw >= MIN_CONTENT_PT - 1e-3 && ch >= MIN_CONTENT_PT - 1e-3,
                "{v}"
            );
            assert!(
                [m.left, m.top, m.right, m.bottom]
                    .iter()
                    .all(|x| x.is_finite() && *x >= 0.0)
            );
            let src = DemoSource::new(3, 3);
            let (k, pages) = plan(&src, &s).unwrap();
            let cells = src.marked(0..3, 0..3, usize::MAX).unwrap();
            let shapes = page_shapes(&src, (&pages[0].0, &pages[0].1), &cells, &s, k, 0.0);
            assert!(!shapes.is_empty());
            for sh in &shapes {
                let r = sh.transform.rect;
                let ok = |e: Emu| e.0.abs() < emu(2000.0).0;
                assert!(ok(r.x) && ok(r.y) && ok(r.width) && ok(r.height), "{v}");
            }
        }
        // 1in の余白はそのまま。
        let d = PrintSetup::default();
        assert_eq!(d.margins_pt(), d.margins);
    }

    #[test]
    fn cell_limit_exact_and_one_over() {
        let src = DemoSource::new(4, 5); // 20 セル、どれも中身あり
        let s = PrintSetup {
            row_breaks: vec![2],
            col_breaks: vec![3],
            ..PrintSetup::default()
        };
        let (_, pages) = plan(&src, &s).unwrap();
        assert_eq!(pages.len(), 4);
        let by = cells_by_page(&src, &pages, 20).unwrap(); // ちょうど
        assert_eq!(by.iter().map(Vec::len).sum::<usize>(), 20);
        for ((rows, cols), cells) in pages.iter().zip(&by) {
            assert_eq!(cells.len(), rows.len() * cols.len());
            assert!(
                cells
                    .iter()
                    .all(|(r, c)| rows.contains(r) && cols.contains(c))
            );
        }
        let err = cells_by_page(&src, &pages, 19).unwrap_err(); // 1 つ超え
        assert_eq!(
            error_text(&err),
            format!("PDF に書き出せません。{MSG_TOO_MANY_CELLS}")
        );
    }

    #[test]
    fn many_breaks_on_tall_sheet_stop_early() {
        // 1 ページ 1 行（400%・余白が巨大）× 100 万行 × 手動の改ページ 1,026 個でも、上限で止まって断る。
        let src = DemoSource::new(1_048_576, 2);
        let s = PrintSetup {
            scale: Scale::Percent(400),
            margins: Margins {
                left: 1e9,
                top: 1e9,
                right: 1e9,
                bottom: 1e9,
            },
            row_breaks: (1..=1026).map(|i| i * 1000).collect(),
            ..PrintSetup::default()
        };
        let t = std::time::Instant::now();
        assert!(plan(&src, &s).is_err());
        assert!(t.elapsed().as_secs() < 10);
        let a = ax(MAX_PDF_PAGES + 50, 10.0);
        let got = page_breaks(&a, 0..MAX_PDF_PAGES + 50, 10.0, &[]);
        assert_eq!(got.len(), MAX_PDF_PAGES + 1);
        let a = ax(MAX_PDF_PAGES, 10.0);
        assert_eq!(
            page_breaks(&a, 0..MAX_PDF_PAGES, 10.0, &[]).len(),
            MAX_PDF_PAGES
        );
    }

    #[test]
    fn title_rows_repeat_on_later_pages() {
        let rows = |titles| {
            let setup = PrintSetup {
                title_rows: titles,
                ..PrintSetup::default()
            };
            let (_, pages) = plan(&DemoSource::new(200, 3), &setup).unwrap();
            pages
                .iter()
                .filter(|p| p.1.start == 0)
                .map(|p| p.0.clone())
                .collect::<Vec<_>>()
        };
        let (plain, titled) = (rows(None), rows(Some((0, 1))));
        assert_eq!(titled[0], plain[0]);
        // 2ページ目からは見出し2行の分だけ少ない
        assert_eq!(titled[1].len() + 2, plain[1].len());
    }
}
