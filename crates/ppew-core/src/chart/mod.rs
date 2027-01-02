//! グラフの描画命令（M1-T06・SH-M4-1d）。棒（縦・横・積み上げ）・折れ線・円・散布図・面。
//! `ChartKind::Unsupported` は呼び出し側が枠だけ描く。
//!
//! 座標はグラフの枠の左上を原点にしたポイント。文字は `layout::text::layout_text`（parley）で置く。

use std::f32::consts::{FRAC_PI_2, TAU};

use crate::display_list::{Affine, DisplayItem, DisplayList, Paint, Path, PathEl, Point, Size};
use crate::layout::{Builder, FontSystem, text};
use crate::model::{
    Align, AutoFit, Chart, ChartKind, ChartSeries, Color, DataLabels, Emu, Paragraph, Run,
    RunProps, TextBody, VerticalAnchor,
};

/// Office の既定の系列の色（テーマのアクセント1〜6）。
const PALETTE: [Color; 6] = [
    Color::rgb(0x44, 0x72, 0xC4),
    Color::rgb(0xED, 0x7D, 0x31),
    Color::rgb(0xA5, 0xA5, 0xA5),
    Color::rgb(0xFF, 0xC0, 0x00),
    Color::rgb(0x5B, 0x9B, 0xD5),
    Color::rgb(0x70, 0xAD, 0x47),
];
const GRID: Color = Color::rgb(0xD9, 0xD9, 0xD9);
const AXIS: Color = Color::rgb(0xBF, 0xBF, 0xBF);
const LABEL: Color = Color::rgb(0x59, 0x59, 0x59);

// shortcut: 文字の大きさ・余白はモデルに無いので Office の既定に近い固定値。txPr を読むようになったら差し替える。
/// 目盛り・凡例の既定の大きさと題名の大きさ（Excel）。
const LABEL_PT: f32 = 9.0;
const TITLE_PT: f32 = 14.0;
const PAD: f32 = 6.0;
/// 折れ線の太さ（Office の既定 2.25pt）と散布図のマーカーの半径（既定の大きさ 5）。
const LINE_W: f32 = 2.25;
const MARKER_R: f32 = 2.5;

/// グラフを描画命令の一覧にする（Sheets・Writer など、スライドの外で描く入口）。
/// 座標はグラフの枠の左上が原点、`size` はポイント。描けない種類（`ChartKind::Unsupported`）は
/// `None`（呼び出し側が枠と `layout::UNSUPPORTED_CHART` を描く）。
/// 返す一覧の `FontId`・`ImageId` はこの一覧の `fonts`・`images` の番号。
pub fn chart_display_list(
    chart: &Chart,
    size: Size,
    fonts: &mut FontSystem,
) -> Option<DisplayList> {
    chart_display_list_with_axis_titles(chart, size, fonts, [None, None])
}

/// `chart_display_list` に下の軸・左の軸のタイトルを足したもの（円には軸が無いので出さない）。
pub fn chart_display_list_with_axis_titles(
    chart: &Chart,
    size: Size,
    fonts: &mut FontSystem,
    axis_titles: [Option<&str>; 2],
) -> Option<DisplayList> {
    let mut b = Builder::new(size);
    layout_titled(&mut b, fonts, chart, size, axis_titles).then_some(b.list)
}

/// 描ける種類なら描いて `true`。描けない種類は何も足さず `false`（呼び出し側が枠を描く）。
pub(crate) fn layout_chart(
    b: &mut Builder,
    fonts: &mut FontSystem,
    chart: &Chart,
    size: Size,
) -> bool {
    layout_titled(b, fonts, chart, size, [None, None])
}

fn layout_titled(
    b: &mut Builder,
    fonts: &mut FontSystem,
    chart: &Chart,
    size: Size,
    axis_titles: [Option<&str>; 2],
) -> bool {
    if matches!(chart.kind, ChartKind::Unsupported(_)) {
        return false;
    }
    let (w, h) = (size.width, size.height);
    // 小さい枠では文字が図を覆わないように抑える
    let pt_size = chart.text_pt.unwrap_or(LABEL_PT).min(h / 12.0).max(6.0);

    let mut top = PAD;
    if let Some(title) = chart.title.as_deref().filter(|t| !t.is_empty()) {
        // 大きさの指定があるとき（PowerPoint）は題名を 1.2 倍にする
        let title_pt = chart.text_pt.map_or(TITLE_PT, |_| pt_size * 1.2);
        let th = title_pt * 1.6;
        label(b, fonts, title, (0.0, top, w, th), Align::Center, title_pt);
        top += th;
    }
    // 凡例の項目: 円は分類ごと（点ごとに色を変える＝Excel の varyColors）、ほかは系列ごと。
    let entries: Vec<(String, Color)> = if chart.kind == ChartKind::Pie {
        let n = chart
            .series
            .first()
            .map_or(0, |s| s.values.len())
            .max(chart.categories.len());
        (0..n)
            .map(|i| {
                let name = chart
                    .categories
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| (i + 1).to_string());
                (name, PALETTE[i % PALETTE.len()])
            })
            .collect()
    } else {
        chart
            .series
            .iter()
            .enumerate()
            .map(|(si, s)| (s.name.clone(), series_color(s, si)))
            .collect()
    };
    let shown = chart.show_legend && !entries.is_empty();
    let side = shown && !chart.legend_bottom;
    let legend_h = if shown && !side { pt_size * 2.0 } else { 0.0 };
    let bottom = h - PAD - legend_h;
    let mut w = w;
    if side {
        let lw = entries
            .iter()
            .map(|(n, _)| text_width(n, pt_size) + pt_size * 0.8 + 8.0)
            .fold(0.0, f32::max)
            .min(w * 0.4);
        w -= lw + PAD;
        let row = pt_size * 1.6;
        let first = top + (bottom - top - row * entries.len() as f32).max(0.0) / 2.0;
        for (i, entry) in entries.iter().enumerate() {
            let at = (w, first + row * i as f32);
            legend_item(b, fonts, entry, at, (lw, row), pt_size);
        }
    } else if shown {
        legend(b, fonts, &entries, w, bottom, pt_size);
    }
    if chart.kind == ChartKind::Pie {
        pie(b, fonts, chart, (PAD, top, w - PAD, bottom), pt_size);
        return true;
    }
    // 軸のタイトルの分だけ、図を下と左からよける。
    let [x, y] = axis_titles.map(|t| t.filter(|t| !t.is_empty()));
    let th = pt_size * 1.8;
    let bottom = if x.is_some() { bottom - th } else { bottom };
    let left = if y.is_some() { th } else { 0.0 };
    if let Some(t) = x {
        let r = (left + PAD, bottom, w - left - PAD * 2.0, th);
        label(b, fonts, t, r, Align::Center, pt_size);
    }
    if let Some(t) = y {
        // 左下を起点に反時計回りに90度。
        b.push(DisplayItem::PushTransform(Affine([
            0.0,
            -1.0,
            1.0,
            0.0,
            PAD / 2.0,
            bottom,
        ])));
        label(
            b,
            fonts,
            t,
            (0.0, 0.0, bottom - top, th),
            Align::Center,
            pt_size,
        );
        b.push(DisplayItem::Pop);
        b.push(DisplayItem::PushTransform(Affine::translate(left, 0.0)));
    }
    match chart.kind {
        ChartKind::Scatter => scatter(b, fonts, chart, w - left, top, bottom, pt_size),
        _ => category_chart(b, fonts, chart, w - left, top, bottom, pt_size),
    }
    if y.is_some() {
        b.push(DisplayItem::Pop);
    }
    true
}

fn series_color(s: &ChartSeries, si: usize) -> Color {
    s.color.unwrap_or(PALETTE[si % PALETTE.len()])
}

fn finite(v: Option<f64>) -> Option<f64> {
    v.filter(|v| v.is_finite())
}

/// 分類の軸を持つグラフ（棒・折れ線・面）。`top`〜`bottom` がタイトルと凡例を除いた高さ。
fn category_chart(
    b: &mut Builder,
    fonts: &mut FontSystem,
    chart: &Chart,
    w: f32,
    top: f32,
    bottom: f32,
    pt_size: f32,
) {
    let (horizontal, stacked, bars) = match chart.kind {
        ChartKind::BarHorizontal => (true, false, true),
        ChartKind::BarStacked => (false, true, true),
        ChartKind::Bar => (false, false, true),
        _ => (false, false, false),
    };
    let area = chart.kind == ChartKind::Area;
    let label_h = pt_size * 1.8;
    let side_w = if horizontal {
        (w * 0.25).min(90.0)
    } else {
        pt_size * 4.5
    };
    let (x0, x1) = (PAD + side_w, w - PAD);
    let (y0, y1) = (top + pt_size / 2.0, bottom - label_h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let n_cat = chart
        .series
        .iter()
        .map(|s| s.values.len())
        .chain([chart.categories.len()])
        .max()
        .unwrap_or(0);
    let (vmin, vmax) = value_range(chart, stacked, n_cat);
    let (amin, amax, step) = nice_axis(vmin, vmax);
    let val_len = if horizontal { x1 - x0 } else { y1 - y0 };
    let cat_len = if horizontal { y1 - y0 } else { x1 - x0 };
    // 値 → 値の軸の上の位置（縦棒は y、横棒は x）。
    let val_pos = |v: f64| {
        let f = ((v - amin) / (amax - amin)) as f32;
        if horizontal {
            x0 + f * val_len
        } else {
            y1 - f * val_len
        }
    };
    // (分類の軸の上の距離, 値の軸の上の位置) → 点。分類は縦棒では左から、横棒では下から。
    let at = |c: f32, v: f32| {
        if horizontal {
            Point { x: v, y: y1 - c }
        } else {
            Point { x: x0 + c, y: v }
        }
    };

    // 目盛りと罫線
    let ticks = (((amax - amin) / step).round() as usize).min(100);
    for k in 0..=ticks {
        let v = amin + k as f64 * step;
        let p = val_pos(v);
        if !chart.hide_gridlines {
            line(b, at(0.0, p), at(cat_len, p), GRID);
        }
        let s = fmt_tick(v, step);
        let r = if horizontal {
            let tw = val_len / ticks.max(1) as f32;
            (p - tw / 2.0, y1 + 2.0, tw, label_h)
        } else {
            (PAD, p - label_h / 2.0, side_w - 4.0, label_h)
        };
        let align = if horizontal {
            Align::Center
        } else {
            Align::Right
        };
        label(b, fonts, &s, r, align, pt_size);
    }

    // 分類の位置: 折れ線は区切りの中央、面は端から端（Excel の既定 crossBetween=midCat）。
    let band = cat_len / n_cat.max(1) as f32;
    let cat_pos = |i: usize| {
        if !area {
            (i as f32 + 0.5) * band
        } else if n_cat > 1 {
            i as f32 * cat_len / (n_cat - 1) as f32
        } else {
            cat_len / 2.0
        }
    };

    // 分類名が重なるときは間引く（34）。長い名前が1つあるだけで全部消えないよう、幅は軸の 1/4 まで見る。
    let need = if horizontal {
        pt_size * 1.4
    } else {
        chart
            .categories
            .iter()
            .map(|n| text_width(n, pt_size))
            .fold(0.0, f32::max)
            .min(cat_len / 4.0)
    };
    let every = ((need / band).ceil() as usize).max(1);
    let room = band * every as f32;

    // 棒（既定の間隔 150%、重なり 0）と分類名
    let n_ser = chart.series.len();
    let slots = if stacked { 1 } else { n_ser.max(1) };
    let bw = band / (slots as f32 + 1.5);
    for i in 0..n_cat {
        let (mut pos, mut neg) = (0.0f64, 0.0f64);
        for (si, s) in chart.series.iter().enumerate().filter(|_| bars) {
            let Some(v) = finite(s.values.get(i).copied().flatten()) else {
                continue;
            };
            let (from, to) = if !stacked {
                (0.0, v)
            // mutants: equivalent — 反転しても正と負の累計の役が入れ替わるだけで、出力は同じ
            } else if v >= 0.0 {
                pos += v;
                (pos - v, pos)
            } else {
                neg += v;
                (neg - v, neg)
            };
            let c0 = i as f32 * band + 0.75 * bw + if stacked { 0.0 } else { si as f32 * bw };
            let (a, z) = (at(c0, val_pos(from)), at(c0 + bw, val_pos(to)));
            b.push(DisplayItem::Fill {
                path: rect_between(a, z),
                paint: Paint::Solid(series_color(s, si)),
            });
            if let Some(f) = chart.data_labels {
                // 集合棒は先端の外、積み上げは区間の中
                let (bx, by) = ((a.x + z.x) / 2.0, (a.y + z.y) / 2.0);
                let lh = pt_size * 1.4;
                let lw = pt_size * 6.0;
                let (at, align) = match (horizontal, stacked) {
                    (_, true) => ((bx - lw / 2.0, by - lh / 2.0), Align::Center),
                    (false, _) if v >= 0.0 => ((bx - lw / 2.0, z.y - lh), Align::Center),
                    (false, _) => ((bx - lw / 2.0, z.y), Align::Center),
                    (true, _) if v >= 0.0 => ((z.x + 2.0, by - lh / 2.0), Align::Left),
                    (true, _) => ((z.x - lw - 2.0, by - lh / 2.0), Align::Right),
                };
                label(
                    b,
                    fonts,
                    &fmt_label(v, f),
                    (at.0, at.1, lw, lh),
                    align,
                    pt_size,
                );
            }
        }
        let name = chart.categories.get(i).map_or("", String::as_str);
        if !name.is_empty() && i % every == 0 {
            let r = if horizontal {
                let mid = y1 - (i as f32 + 0.5) * band;
                (PAD, mid - room / 2.0, side_w - 4.0, room)
            } else {
                let x = x0 + cat_pos(i) - room / 2.0;
                // 間引いて枠を広げたときは、端がグラフの枠から出ないようにする
                let x = if every > 1 {
                    x.clamp(0.0, (w - room).max(0.0))
                } else {
                    x
                };
                (x, y1 + 2.0, room, label_h)
            };
            let align = if horizontal {
                Align::Right
            } else {
                Align::Center
            };
            label(b, fonts, &shorten(name, r.2, pt_size), r, align, pt_size);
        }
    }

    // 折れ線・面: 値の欠け（None）で線を切る。点が1つだけの区間は描かない（マーカーなし）。
    if !bars {
        let base = val_pos(0.0);
        for (si, s) in chart.series.iter().enumerate() {
            let color = series_color(s, si);
            let mut run: Vec<Point> = Vec::new();
            if let Some(f) = chart.data_labels {
                for i in 0..n_cat {
                    if let Some(v) = finite(s.values.get(i).copied().flatten()) {
                        let q = at(cat_pos(i), val_pos(v));
                        let (lw, lh) = (pt_size * 6.0, pt_size * 1.4);
                        let r = (q.x - lw / 2.0, q.y - lh, lw, lh);
                        label(b, fonts, &fmt_label(v, f), r, Align::Center, pt_size);
                    }
                }
            }
            // i == n_cat は必ず None なので、最後の区間もここで描かれる。
            for i in 0..=n_cat {
                if let Some(v) = finite(s.values.get(i).copied().flatten()) {
                    run.push(at(cat_pos(i), val_pos(v)));
                    continue;
                }
                if let [first, .., last] = run.as_slice() {
                    let mut els = vec![PathEl::MoveTo(run[0])];
                    els.extend(run[1..].iter().map(|p| PathEl::LineTo(*p)));
                    if area {
                        els.push(PathEl::LineTo(Point { x: last.x, y: base }));
                        els.push(PathEl::LineTo(Point {
                            x: first.x,
                            y: base,
                        }));
                        els.push(PathEl::Close);
                        b.push(DisplayItem::Fill {
                            path: Path(els),
                            paint: Paint::Solid(color),
                        });
                    } else {
                        b.push(DisplayItem::Stroke {
                            path: Path(els),
                            paint: Paint::Solid(color),
                            width: LINE_W,
                        });
                    }
                }
                run.clear();
            }
        }
    }

    // 分類の軸の線（値 0 の位置）
    let p = val_pos(0.0);
    line(b, at(0.0, p), at(cat_len, p), AXIS);
}

/// 散布図（マーカーだけ。Excel の挿入の既定）。x が無い系列は 1, 2, 3… を x にする。
fn scatter(
    b: &mut Builder,
    fonts: &mut FontSystem,
    chart: &Chart,
    w: f32,
    top: f32,
    bottom: f32,
    pt_size: f32,
) {
    let label_h = pt_size * 1.8;
    let side_w = pt_size * 4.5;
    let (x0, x1) = (PAD + side_w, w - PAD);
    let (y0, y1) = (top + pt_size / 2.0, bottom - label_h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    // (系列, x, y)。x と y のどちらかが欠けた点は描かない。
    let pts: Vec<(usize, f64, f64)> = chart
        .series
        .iter()
        .enumerate()
        .flat_map(|(si, s)| {
            s.values.iter().enumerate().filter_map(move |(i, v)| {
                let y = finite(*v)?;
                let x = if s.x_values.is_empty() {
                    Some(i as f64 + 1.0)
                } else {
                    finite(s.x_values.get(i).copied().flatten())
                }?;
                Some((si, x, y))
            })
        })
        .collect();
    let range = |f: fn(&(usize, f64, f64)) -> f64| {
        pts.iter()
            .map(f)
            .fold((0.0f64, 0.0f64), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    let (xr, yr) = (range(|p| p.1), range(|p| p.2));
    let (xa, xb, xs) = nice_axis(xr.0, xr.1);
    let (ya, yb, ys) = nice_axis(yr.0, yr.1);
    let px = |v: f64| x0 + ((v - xa) / (xb - xa)) as f32 * (x1 - x0);
    let py = |v: f64| y1 - ((v - ya) / (yb - ya)) as f32 * (y1 - y0);

    let yt = (((yb - ya) / ys).round() as usize).min(100);
    for k in 0..=yt {
        let v = ya + k as f64 * ys;
        let p = py(v);
        if !chart.hide_gridlines {
            line(b, Point { x: x0, y: p }, Point { x: x1, y: p }, GRID);
        }
        let r = (PAD, p - label_h / 2.0, side_w - 4.0, label_h);
        label(b, fonts, &fmt_tick(v, ys), r, Align::Right, pt_size);
    }
    let xt = (((xb - xa) / xs).round() as usize).min(100);
    let tw = (x1 - x0) / xt.max(1) as f32;
    for k in 0..=xt {
        let v = xa + k as f64 * xs;
        let r = (px(v) - tw / 2.0, y1 + 2.0, tw, label_h);
        label(b, fonts, &fmt_tick(v, xs), r, Align::Center, pt_size);
    }
    // 軸の線（値 0 の位置で交わる）
    let (ox, oy) = (px(0.0), py(0.0));
    line(b, Point { x: x0, y: oy }, Point { x: x1, y: oy }, AXIS);
    line(b, Point { x: ox, y: y0 }, Point { x: ox, y: y1 }, AXIS);
    for (si, x, y) in pts {
        let mut els = Vec::new();
        arc(&mut els, Point { x: px(x), y: py(y) }, MARKER_R, 0.0, TAU);
        els.push(PathEl::Close);
        b.push(DisplayItem::Fill {
            path: Path(els),
            paint: Paint::Solid(series_color(&chart.series[si], si)),
        });
    }
}

/// 円（最初の系列だけ。0 以下・欠けた値は除く）。12時から時計回り、点ごとに色を変える。
fn pie(
    b: &mut Builder,
    fonts: &mut FontSystem,
    chart: &Chart,
    (l, t, r, btm): (f32, f32, f32, f32),
    pt_size: f32,
) {
    let vals: Vec<f64> = chart.series.first().map_or(Vec::new(), |s| {
        s.values
            .iter()
            .map(|v| finite(*v).filter(|v| *v > 0.0).unwrap_or(0.0))
            .collect()
    });
    let total: f64 = vals.iter().sum();
    let rad = (r - l).min(btm - t) / 2.0 - PAD;
    if !(total.is_finite() && total > 0.0 && rad > 0.0) {
        return;
    }
    let c = Point {
        x: (l + r) / 2.0,
        y: (t + btm) / 2.0,
    };
    let mut a = -FRAC_PI_2;
    let mut labels = Vec::new();
    for (i, v) in vals.iter().enumerate().filter(|(_, v)| **v > 0.0) {
        let sweep = (v / total) as f32 * TAU;
        let mut els = vec![PathEl::MoveTo(c)];
        arc(&mut els, c, rad, a, a + sweep);
        els.push(PathEl::Close);
        let path = Path(els);
        b.push(DisplayItem::Fill {
            path: path.clone(),
            paint: Paint::Solid(PALETTE[i % PALETTE.len()]),
        });
        // Office の既定の扇形の白い縁
        b.push(DisplayItem::Stroke {
            path,
            paint: Paint::Solid(Color::rgb(0xFF, 0xFF, 0xFF)),
            width: 0.75,
        });
        if let Some(f) = chart.data_labels {
            let text = match f {
                DataLabels::Share => fmt_label(v / total, DataLabels::ValuePercent(0)),
                f => fmt_label(*v, f),
            };
            labels.push((a + sweep / 2.0, text));
        }
        a += sweep;
    }
    // 扇形の上に重ねるので、全部塗った後に出す
    for (mid, text) in labels {
        let (lw, lh) = (pt_size * 6.0, pt_size * 1.4);
        let x = c.x + rad * 0.7 * mid.cos() - lw / 2.0;
        let y = c.y + rad * 0.7 * mid.sin() - lh / 2.0;
        label(b, fonts, &text, (x, y, lw, lh), Align::Center, pt_size);
    }
}

fn fmt_label(v: f64, f: DataLabels) -> String {
    match f {
        DataLabels::ValuePercent(d) => format!("{:.*}%", usize::from(d), v * 100.0),
        // 整数はそのまま、小数は余分な 0 を落とす
        _ => {
            let s = format!("{v:.2}");
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        }
    }
}

/// 中心 `c`・半径 `rad` の円弧（角度 `a0`→`a1`、y は下向きなので増える向きが時計回り）を足す。
/// 始点へは直線で結ぶ（空の道なら MoveTo）。90度以下ずつ3次ベジェで近似する。
fn arc(els: &mut Vec<PathEl>, c: Point, rad: f32, a0: f32, a1: f32) {
    let p = |a: f32| Point {
        x: c.x + rad * a.cos(),
        y: c.y + rad * a.sin(),
    };
    els.push(if els.is_empty() {
        PathEl::MoveTo(p(a0))
    } else {
        PathEl::LineTo(p(a0))
    });
    let n = ((a1 - a0).abs() / FRAC_PI_2).ceil().max(1.0) as usize;
    let d = (a1 - a0) / n as f32;
    let k = 4.0 / 3.0 * (d / 4.0).tan() * rad;
    for j in 0..n {
        let (s, e) = (a0 + j as f32 * d, a0 + (j + 1) as f32 * d);
        let (ps, pe) = (p(s), p(e));
        els.push(PathEl::CubicTo(
            Point {
                x: ps.x - k * s.sin(),
                y: ps.y + k * s.cos(),
            },
            Point {
                x: pe.x + k * e.sin(),
                y: pe.y - k * e.cos(),
            },
            pe,
        ));
    }
}

/// 値の最小・最大（0 を含む）。積み上げは分類ごとの正の和・負の和で見る。
fn value_range(chart: &Chart, stacked: bool, n_cat: usize) -> (f64, f64) {
    let vals = |i: usize| {
        chart
            .series
            .iter()
            .filter_map(move |s| s.values.get(i).copied().flatten())
            .filter(|v| v.is_finite())
    };
    let (mut lo, mut hi) = (0.0f64, 0.0f64);
    for i in 0..n_cat {
        if stacked {
            // mutants: equivalent — 境界を `>=`/`<=` にしても 0 を足すだけ
            hi = hi.max(vals(i).filter(|v| *v > 0.0).sum());
            lo = lo.min(vals(i).filter(|v| *v < 0.0).sum());
        } else {
            for v in vals(i) {
                hi = hi.max(v);
                lo = lo.min(v);
            }
        }
    }
    (lo, hi)
}

/// きりのよい軸の範囲と刻み（1/2/5×10^n、約5区切り）。`(最小, 最大, 刻み)`。
/// 範囲が無い（全部 0・空）ときは 0〜1。
pub fn nice_axis(min: f64, max: f64) -> (f64, f64, f64) {
    let (lo, hi) = (min.min(0.0), max.max(0.0));
    if !(hi - lo).is_finite() || hi - lo <= 0.0 {
        return (0.0, 1.0, 0.2);
    }
    let raw = (hi - lo) / 5.0;
    let base = 10f64.powf(raw.log10().floor());
    let f = raw / base;
    let m = if f <= 1.0 {
        1.0
    } else if f <= 2.0 {
        2.0
    } else if f <= 5.0 {
        5.0
    } else {
        10.0
    };
    let step = m * base;
    let eps = 1e-9;
    (
        (lo / step + eps).floor() * step,
        (hi / step - eps).ceil() * step,
        step,
    )
}

/// 目盛りの数値。刻みに合わせた小数の桁数で、"-0" は出さない。
fn fmt_tick(v: f64, step: f64) -> String {
    let digits = (-step.log10().floor()).clamp(0.0, 6.0) as usize;
    let s = format!("{v:.digits$}");
    if s.trim_start_matches('-')
        .chars()
        .all(|c| c == '0' || c == '.')
    {
        s.trim_start_matches('-').to_string()
    } else {
        s
    }
}

fn rect_between(a: Point, z: Point) -> Path {
    let (l, r) = (a.x.min(z.x), a.x.max(z.x));
    let (t, btm) = (a.y.min(z.y), a.y.max(z.y));
    Path(vec![
        PathEl::MoveTo(Point { x: l, y: t }),
        PathEl::LineTo(Point { x: r, y: t }),
        PathEl::LineTo(Point { x: r, y: btm }),
        PathEl::LineTo(Point { x: l, y: btm }),
        PathEl::Close,
    ])
}

fn line(b: &mut Builder, a: Point, z: Point, color: Color) {
    b.push(DisplayItem::Stroke {
        path: Path(vec![PathEl::MoveTo(a), PathEl::LineTo(z)]),
        paint: Paint::Solid(color),
        width: 0.75,
    });
}

/// 凡例（下、中央寄せ）。色の四角と名前を横に並べる。
// shortcut: 文字の幅は文字数から見積もる（全角1字=1em、半角=0.6em）。凡例がずれて見えたら parley で測る。
fn text_width(s: &str, pt_size: f32) -> f32 {
    s.chars()
        .map(|c| if c.is_ascii() { 0.6 } else { 1.0 })
        .sum::<f32>()
        * pt_size
        + 2.0
}

/// `width` に入らない名前は末尾を「…」にする（枠の外へはみ出さない）。
fn shorten(s: &str, width: f32, pt_size: f32) -> std::borrow::Cow<'_, str> {
    if text_width(s, pt_size) <= width {
        return s.into();
    }
    let mut out = String::new();
    for c in s.chars() {
        out.push(c);
        if text_width(&out, pt_size) + pt_size > width {
            out.pop();
            break;
        }
    }
    out.push('…');
    out.into()
}

/// 色の四角と名前。`(x, y)` は枠の左上、`(w, h)` は枠の大きさ。
fn legend_item(
    b: &mut Builder,
    fonts: &mut FontSystem,
    (name, color): &(String, Color),
    (x, y): (f32, f32),
    (w, h): (f32, f32),
    pt_size: f32,
) {
    let sq = pt_size * 0.8;
    let sy = y + (h - sq) / 2.0;
    b.push(DisplayItem::Fill {
        path: rect_between(
            Point { x, y: sy },
            Point {
                x: x + sq,
                y: sy + sq,
            },
        ),
        paint: Paint::Solid(*color),
    });
    let r = (x + sq + 4.0, y, w - sq - 4.0, h);
    label(b, fonts, name, r, Align::Left, pt_size);
}

fn legend(
    b: &mut Builder,
    fonts: &mut FontSystem,
    entries: &[(String, Color)],
    w: f32,
    y: f32,
    pt_size: f32,
) {
    let items: Vec<f32> = entries
        .iter()
        .map(|(name, _)| pt_size * 0.8 + 4.0 + text_width(name, pt_size) + 10.0)
        .collect();
    let total: f32 = items.iter().sum();
    let mut x = ((w - total) / 2.0).max(PAD);
    for (entry, iw) in entries.iter().zip(items) {
        legend_item(b, fonts, entry, (x, y), (iw, pt_size * 2.0), pt_size);
        x += iw;
    }
}

/// 1行の文字を枠 `(x, y, 幅, 高さ)` の縦中央に置く。
fn label(
    b: &mut Builder,
    fonts: &mut FontSystem,
    s: &str,
    (x, y, w, h): (f32, f32, f32, f32),
    align: Align,
    size_pt: f32,
) {
    let props = RunProps {
        size: (size_pt * 100.0) as u32,
        color: LABEL,
        ..RunProps::default()
    };
    let body = TextBody {
        insets: [Emu(0); 4],
        anchor: VerticalAnchor::Middle,
        wrap: false,
        autofit: AutoFit::None,
        paragraphs: vec![Paragraph {
            align,
            line_spacing: 1.0,
            runs: vec![Run {
                text: s.to_string(),
                props: props.clone(),
            }],
            end_props: props,
            ..Paragraph::default()
        }],
    };
    b.push(DisplayItem::PushTransform(Affine::translate(x, y)));
    text::layout_text(
        b,
        fonts,
        &body,
        Size {
            width: w,
            height: h,
        },
    );
    b.push(DisplayItem::Pop);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_titles_are_drawn_and_make_room() {
        let chart = Chart {
            kind: ChartKind::Bar,
            series: vec![ChartSeries {
                values: vec![Some(1.0)],
                ..Default::default()
            }],
            ..Default::default()
        };
        let size = Size {
            width: 300.0,
            height: 200.0,
        };
        let mut fonts = FontSystem::bundled_only();
        let mut count = |t: [Option<&str>; 2]| {
            let list = chart_display_list_with_axis_titles(&chart, size, &mut fonts, t);
            let items = list.map(|l| l.items).unwrap_or_default();
            let n = |f: fn(&DisplayItem) -> bool| items.iter().filter(|i| f(i)).count();
            (
                n(|i| matches!(i, DisplayItem::Glyphs { .. })),
                n(|i| matches!(i, DisplayItem::PushTransform(a) if a.0[1] == -1.0)),
            )
        };
        let (plain, _) = count([None, None]);
        let (titled, turned) = count([Some("XTITLE"), Some("YTITLE")]);
        assert_eq!((titled, turned), (plain + 2, 1));
    }

    #[test]
    fn nice_axis_steps() {
        assert_eq!(nice_axis(0.0, 4.3), (0.0, 5.0, 1.0));
        assert_eq!(nice_axis(0.0, 100.0), (0.0, 100.0, 20.0));
        assert_eq!(nice_axis(-3.0, 7.0), (-4.0, 8.0, 2.0));
        assert_eq!(nice_axis(-7.0, 3.0), (-8.0, 4.0, 2.0)); // 負のほうが大きい
        assert_eq!(nice_axis(-f64::MAX, f64::MAX), (0.0, 1.0, 0.2)); // 幅があふれる
        assert_eq!(nice_axis(0.0, 0.0), (0.0, 1.0, 0.2));
        assert_eq!(nice_axis(5.0, 9.0), (0.0, 10.0, 2.0)); // 0 を含む
        let (lo, hi, st) = nice_axis(0.0, 0.37);
        assert!((st - 0.1).abs() < 1e-12 && lo == 0.0 && (hi - 0.4).abs() < 1e-9);
    }

    #[test]
    fn long_category_names_are_shortened() {
        assert_eq!(shorten("abc", 100.0, 10.0), "abc");
        assert_eq!(shorten("あいうえおかきく", 50.0, 10.0), "あいう…");
    }

    /// 34: 項目が多いと分類名を間引き、置く枠が重ならない。
    #[test]
    fn crowded_category_names_are_thinned() {
        let n = 30;
        let chart = Chart {
            kind: ChartKind::Line,
            categories: (0..n).map(|i| format!("項目その{i}")).collect(),
            ..Chart::default()
        };
        let size = Size {
            width: 400.0,
            height: 300.0,
        };
        let list = chart_display_list(&chart, size, &mut FontSystem::new()).unwrap();
        // 分類名の枠の左端（下の帯にある平行移動）
        let mut xs: Vec<f32> = list
            .items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::PushTransform(a) if a.0[5] > 270.0 => Some(a.0[4]),
                _ => None,
            })
            .collect();
        xs.sort_by(f32::total_cmp);
        assert!(xs.len() > 1 && xs.len() < n / 3, "{}", xs.len());
        assert!(xs.windows(2).all(|w| w[1] - w[0] >= 40.0), "{xs:?}");
    }

    #[test]
    fn tick_labels() {
        assert_eq!(fmt_tick(20.0, 20.0), "20");
        assert_eq!(fmt_tick(0.30000000000000004, 0.1), "0.3");
        assert_eq!(fmt_tick(-0.0, 1.0), "0");
        assert_eq!(fmt_tick(-0.0, 0.1), "0.0");
    }
}
