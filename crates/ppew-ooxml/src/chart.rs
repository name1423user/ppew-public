//! グラフ（M1-T06 / POC-003）: グラフの部品を資料モデルの `Chart` にする読み取りと、
//! 値を1つ変える編集（グラフの XML のキャッシュ値と、中に埋め込まれた Excel の両方を書き換える）。
//!
//! 編集は部品を木から書き出し直さず、変える値のバイト範囲だけを差し替える
//! （触っていない要素は読み込み時のまま。CLAUDE.md 0章）。

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use ppew_core::edit::Change;
use ppew_core::model::{
    Chart, ChartKind, ChartSeries, Color, DataLabels, Presentation, Shape, ShapeKind,
};
use ppew_core::package::{Limits, OpenError, Package, open_package_shared, part_key};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{NsReader, name::ResolveResult};

use crate::pml::Rels;
use crate::save::{PartChanges, save_with_changes_to_vec};
use crate::xml::{self, Budget, Element};
use crate::{ChartEditError, LoadError};

const NS_C: &[u8] = b"http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_C_STRICT: &[u8] = b"http://purl.oclc.org/ooxml/drawingml/chart";
const NS_S: &[u8] = b"http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_S_STRICT: &[u8] = b"http://purl.oclc.org/ooxml/spreadsheetml/main";

/// 1系列の値の数の上限（壊れた `ptCount` で巨大な配列を作らない）。
const MAX_POINTS: usize = 100_000;

/// 1つのグラフの系列の数の上限。ppew-sml の `CHART_MAX_SERIES`（Excel と同じ 255）にそろえる
/// （Sheets が上限いっぱいで書いたグラフも読み戻せる）。
const MAX_SERIES: usize = 255;

/// 1つのグラフで並べる値の枠の合計（全系列の値・x・名前・分類。`ptCount` や `idx` で決まる長さ）の上限。
/// 決め手はメモリ（1枠およそ 24 バイト、100万枠で数十MB まで。security 監査 H-2）。Excel 2007 の
/// 「1つのグラフの全系列のデータ要素 256,000」は記憶による手掛かりで出典は未確認のため、余裕を見て
/// 1系列の上限（`MAX_POINTS`）の10倍にした。
/// Slides の読み込みでは、パッケージ全体（全部のグラフの部品）でこの枠を1つ共有する（D-094）。
pub(crate) const MAX_CHART_POINTS: usize = 1_000_000;

// ===== 読み取り =====

/// グラフの部品 `part`（正規化済みの部品名）を読む。
pub(crate) fn read_chart(pkg: &Package, part: &str) -> Result<Chart, LoadError> {
    read_chart_part(pkg, part).map(|(chart, _, _)| chart)
}

/// [`read_chart`] と同じだが、木を `budget` から、値の枠を `points`（残り）から引く（Slides の読み込み用）。
pub(crate) fn read_chart_in(
    pkg: &Package,
    part: &str,
    budget: &Budget,
    points: &mut usize,
) -> Result<Chart, LoadError> {
    read_chart_part_in(pkg, part, budget, points).map(|(chart, _, _)| chart)
}

/// 資料モデルの `Chart` 1つのメモリの見積もり（バイト。写しを作るときに予算から引く）。
pub(crate) fn chart_cost(c: &Chart) -> usize {
    let s = std::mem::size_of::<String>();
    let v = std::mem::size_of::<Option<f64>>();
    std::mem::size_of::<Chart>()
        + c.title.as_ref().map_or(0, String::len)
        + c.categories.iter().map(|t| s + t.len()).sum::<usize>()
        + c.series
            .iter()
            .map(|x| {
                std::mem::size_of::<ChartSeries>()
                    + x.name.len()
                    + (x.values.len() + x.x_values.len()) * v
            })
            .sum::<usize>()
}

/// 系列が参照するセル範囲（各 `c:f` の文字列。無ければ `None`）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeriesRefs {
    /// `c:tx/c:strRef/c:f`（系列名）。
    pub name: Option<String>,
    /// `c:cat` の `c:strRef` か `c:numRef` の `c:f`（分類）。
    pub cat: Option<String>,
    /// `c:val`（散布図では `c:yVal`）の `c:numRef/c:f`（値）。
    pub val: Option<String>,
    /// `c:xVal` の `c:numRef` か `c:strRef` の `c:f`（散布図の x）。
    pub x: Option<String>,
}

/// グラフの部品 `part`（正規化済みの部品名）を読み、グラフ・系列ごとの参照範囲・
/// `c:plotArea` の中のグラフの要素名の全部（`c:` を除いた名前。例 `["barChart", "lineChart"]`）を返す。
///
/// 参照範囲は `Chart::series` と同じ並び・同じ数。3D・組み合わせのグラフかどうかは
/// 要素名の一覧から呼び出し側が判断する（Sheets・Writer のグラフで使う。D-051）。
pub fn read_chart_part(
    pkg: &Package,
    part: &str,
) -> Result<(Chart, Vec<SeriesRefs>, Vec<String>), LoadError> {
    read_chart_part_in(pkg, part, &Budget::default(), &mut { MAX_CHART_POINTS })
}

fn read_chart_part_in(
    pkg: &Package,
    part: &str,
    budget: &Budget,
    slots: &mut usize,
) -> Result<(Chart, Vec<SeriesRefs>, Vec<String>), LoadError> {
    let root = budget.read(pkg, part)?;
    let chart = root.child("c:chart").ok_or(LoadError::Missing("c:chart"))?;
    let plot = chart
        .child("c:plotArea")
        .ok_or(LoadError::Missing("c:plotArea"))?;
    // shortcut: 組み合わせグラフは最初の種類だけを描く。M3 でグラフの種類を増やすときに全部扱う。
    let Some(group) = plot.children.iter().find(|c| is_chart_group(&c.name)) else {
        return Err(LoadError::Missing("グラフの種類"));
    };
    if group.children_named("c:ser").count() > MAX_SERIES {
        return Err(LoadError::Open(OpenError::PartTooLarge));
    }
    let series = group
        .children_named("c:ser")
        .map(|s| series(s, slots))
        .collect::<Result<Vec<ChartSeries>, LoadError>>()?;
    let refs: Vec<SeriesRefs> = group.children_named("c:ser").map(series_refs).collect();
    let kinds: Vec<String> = plot
        .children
        .iter()
        .filter(|c| is_chart_group(&c.name))
        .map(|c| c.name.trim_start_matches("c:").to_owned())
        .collect();
    let categories = match group.children_named("c:ser").find_map(|s| s.child("c:cat")) {
        Some(cat) => categories(cat, slots)?,
        None => Vec::new(),
    };
    let data_labels = data_labels(group);
    let title = chart.child("c:title").map(|t| {
        let rich = t.path(&["c:tx", "c:rich"]).map(all_text);
        match rich {
            Some(s) if !s.is_empty() => s,
            // 文字の無いタイトルは、系列が1つならその名前（PowerPoint と同じ）
            _ if series.len() == 1 => series[0].name.clone(),
            _ => String::new(),
        }
    });
    let auto = chart
        .child("c:autoTitleDeleted")
        .and_then(|e| e.attr_bool("val"));
    // 題名の要素が無くても、削除していない系列1つの円は系列名が題名になる（PowerPoint と同じ）
    let title = title.or_else(|| {
        (auto == Some(false) && group.name == "c:pieChart" && series.len() == 1)
            .then(|| series[0].name.clone())
    });
    let deleted = auto.unwrap_or(false);
    let chart = Chart {
        kind: kind(group),
        title: title.filter(|t| !t.is_empty() && !deleted),
        categories,
        series,
        show_legend: chart.child("c:legend").is_some(),
        data_labels,
        // 位置の指定が無ければ右（仕様の既定）
        legend_right: chart.child("c:legend").is_some_and(|l| {
            l.child("c:legendPos")
                .and_then(|e| e.attr("val"))
                .is_none_or(|v| v == "r")
        }),
        text_pt: None,
        hide_gridlines: !has_gridlines(plot),
    };
    Ok((chart, refs, kinds))
}

/// グラフの種類の要素（またはその最初の系列）の `c:dLbls`。
// shortcut: 系列ごと・点ごとの違いは見ない（最初の系列の指定を全部に使う）。
fn data_labels(group: &Element) -> Option<DataLabels> {
    let d = group
        .child("c:ser")
        .and_then(|s| s.child("c:dLbls"))
        .or_else(|| group.child("c:dLbls"))?;
    let on = |n: &str| d.child(n).and_then(|e| e.attr_bool("val")) == Some(true);
    if on("c:showPercent") {
        return Some(DataLabels::Share);
    }
    if !on("c:showVal") {
        return None;
    }
    let format = d.child("c:numFmt").and_then(|f| f.attr("formatCode"));
    Some(match format.and_then(|f| f.strip_suffix('%')) {
        Some(f) => {
            let digits = f.split_once('.').map_or(0, |(_, d)| d.len().min(6));
            DataLabels::ValuePercent(digits as u8)
        }
        None => DataLabels::Value,
    })
}

/// 目盛線を持つか。値の軸（散布図は縦の `axPos` の最後の `valAx`＝y の軸。openpyxl は両軸とも `l` と書く。
/// 無ければ最初の `valAx`）を見る。
/// 値の軸の無いグラフ（円）は `true`（描く線が無いので、切り替えの対象にしない）。
fn has_gridlines(plot: &Element) -> bool {
    let upright = |a: &&Element| {
        let pos = a.child("c:axPos").and_then(|p| p.attr("val"));
        matches!(pos, Some("l" | "r"))
    };
    let scatter = plot.child("c:scatterChart").is_some();
    plot.children_named("c:valAx")
        .filter(|a| scatter && upright(a))
        .last()
        .or_else(|| plot.child("c:valAx"))
        .is_none_or(|a| a.child("c:majorGridlines").is_some())
}

fn series_refs(ser: &Element) -> SeriesRefs {
    let f = |el: Option<&Element>| {
        let el = el?;
        el.path(&["c:strRef", "c:f"])
            .or_else(|| el.path(&["c:numRef", "c:f"]))
            .map(|f| f.text.trim().to_owned())
    };
    SeriesRefs {
        name: f(ser.child("c:tx")),
        cat: f(ser.child("c:cat")),
        val: f(ser.child("c:val").or_else(|| ser.child("c:yVal"))),
        x: f(ser.child("c:xVal")),
    }
}

fn is_chart_group(name: &str) -> bool {
    name.starts_with("c:") && name.ends_with("Chart")
}

fn kind(group: &Element) -> ChartKind {
    let val = |name: &str| group.child(name).and_then(|e| e.attr("val"));
    match group.name.as_str() {
        "c:barChart" | "c:bar3DChart" => {
            if matches!(val("c:grouping"), Some("stacked" | "percentStacked")) {
                ChartKind::BarStacked
            } else if val("c:barDir") == Some("bar") {
                ChartKind::BarHorizontal
            } else {
                ChartKind::Bar
            }
        }
        "c:lineChart" | "c:line3DChart" => ChartKind::Line,
        "c:pieChart" | "c:pie3DChart" => ChartKind::Pie,
        "c:scatterChart" => ChartKind::Scatter,
        "c:areaChart" | "c:area3DChart" => ChartKind::Area,
        other => ChartKind::Unsupported(other.trim_start_matches("c:").to_owned()),
    }
}

fn series(ser: &Element, budget: &mut usize) -> Result<ChartSeries, LoadError> {
    let name = match ser.child("c:tx") {
        Some(tx) => {
            let cached = match tx.path(&["c:strRef", "c:strCache"]) {
                Some(c) => points(c, budget, |s| Some(s.to_owned()))?
                    .into_iter()
                    .flatten()
                    .next(),
                None => None,
            };
            cached
                .or_else(|| tx.child("c:v").map(|v| v.text.clone()))
                .unwrap_or_default()
        }
        None => String::new(),
    };
    let values = match ser.child("c:val").or_else(|| ser.child("c:yVal")) {
        Some(v) => num_data(v, budget)?,
        None => Vec::new(),
    };
    let x_values = match ser.child("c:xVal") {
        Some(x) => num_data(x, budget)?,
        None => Vec::new(),
    };
    let color = ser
        .path(&["c:spPr", "a:solidFill", "a:srgbClr"])
        .and_then(|c| c.attr("val"))
        .and_then(parse_hex);
    Ok(ChartSeries {
        name,
        values,
        x_values,
        color,
    })
}

/// `c:val` などの中の数値（`c:numRef/c:numCache` か `c:numLit`）。
fn num_data(el: &Element, budget: &mut usize) -> Result<Vec<Option<f64>>, LoadError> {
    let Some(cache) = el
        .path(&["c:numRef", "c:numCache"])
        .or_else(|| el.child("c:numLit"))
    else {
        return Ok(Vec::new());
    };
    points(cache, budget, |s| {
        s.trim().parse::<f64>().ok().filter(|f| f.is_finite())
    })
}

fn categories(cat: &Element, budget: &mut usize) -> Result<Vec<String>, LoadError> {
    let cache = cat
        .path(&["c:strRef", "c:strCache"])
        .or_else(|| cat.path(&["c:numRef", "c:numCache"]))
        .or_else(|| cat.child("c:strLit"))
        .or_else(|| cat.child("c:numLit"));
    let Some(cache) = cache else {
        return Ok(Vec::new());
    };
    Ok(points(cache, budget, |s| Some(s.to_owned()))?
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect())
}

/// キャッシュの `c:pt idx` を `ptCount` の長さの列に並べる（無い添字は `None`。
/// `ptCount` より後ろの `idx` があればそこまで伸ばす）。
///
/// 長さは確保する前に `budget`（残りの枠。Slides の読み込みではパッケージ全体で1つ）から引き、足りなければ読み込みのエラー
/// （小さな部品の大きな `ptCount` や `idx` で巨大な配列を作らない。security 監査 H-2）。
/// 値は `c:v` の文字から `conv` で直接作る（文字の列を写してから変換しない。L-3）。
fn points<T: Clone>(
    cache: &Element,
    budget: &mut usize,
    conv: impl Fn(&str) -> Option<T>,
) -> Result<Vec<Option<T>>, LoadError> {
    let declared = cache
        .child("c:ptCount")
        .and_then(|e| e.attr_i64("val"))
        .unwrap_or(0)
        .clamp(0, MAX_POINTS as i64) as usize;
    let idx_of = |pt: &Element| {
        pt.attr_i64("idx")
            .filter(|i| (0..MAX_POINTS as i64).contains(i))
            .map(|i| i as usize)
    };
    let len = cache
        .children_named("c:pt")
        .filter_map(idx_of)
        .map(|i| i + 1)
        .fold(declared, usize::max);
    *budget = budget
        .checked_sub(len)
        .ok_or(LoadError::Open(OpenError::PartTooLarge))?;
    let mut out: Vec<Option<T>> = vec![None; len];
    for pt in cache.children_named("c:pt") {
        if let Some(slot) = idx_of(pt).and_then(|i| out.get_mut(i)) {
            *slot = pt.child("c:v").and_then(|v| conv(&v.text));
        }
    }
    Ok(out)
}

fn all_text(el: &Element) -> String {
    let mut s = String::new();
    for p in el.children_named("a:p") {
        if !s.is_empty() {
            s.push('\n');
        }
        for r in p.children_named("a:r") {
            if let Some(t) = r.child("a:t") {
                s.push_str(&t.text);
            }
        }
    }
    s
}

fn parse_hex(v: &str) -> Option<Color> {
    if v.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(v, 16).ok()?;
    Some(Color::rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

// ===== 値の編集 =====

/// グラフ `chart_part` の `series` 番目の系列（資料モデルの `Chart::series` と同じ順）の
/// `point` 番目の値を `value` にする。
///
/// グラフの XML のキャッシュ値と、中に埋め込まれた Excel のセルの両方を書き換え、
/// 書き直す部品を `changes` に足す。`changes` に既にある部品はそちらの中身を元にするので、
/// 何度も呼んで編集を重ねられる。失敗したときは `changes` を変えない。
pub fn set_chart_value(
    pkg: &Package,
    changes: &mut PartChanges,
    chart_part: &str,
    series: usize,
    point: usize,
    value: f64,
) -> Result<(), ChartEditError> {
    set_value(pkg, changes, chart_part, series, point, value, false)
}

/// 散布図の x の値（`c:xVal`）を変える。他は [`set_chart_value`] と同じ。
pub fn set_chart_x_value(
    pkg: &Package,
    changes: &mut PartChanges,
    chart_part: &str,
    series: usize,
    point: usize,
    value: f64,
) -> Result<(), ChartEditError> {
    set_value(pkg, changes, chart_part, series, point, value, true)
}

/// 編集の結果の変更（`History::take_changes` で出たもの）のうちグラフの分を、
/// 書き直す部品にする。グラフごとに、資料モデルの値と元のファイルの値を比べ、
/// 違う値だけをグラフの XML と中の Excel に書く。元のファイルから作り直すので、
/// 変えて戻した値は元のまま残る。グラフ以外の `Change` は無視する。
///
/// 値を空（`None`）にする編集は未対応で `ChartEditError::InvalidValue`。
pub fn chart_part_changes(
    pkg: &Package,
    pres: &Presentation,
    changed: &[Change],
) -> Result<PartChanges, ChartEditError> {
    let mut out = PartChanges::new();
    let mut done: Vec<&str> = Vec::new();
    for c in changed {
        let Change::Chart { part } = c else { continue };
        if done.contains(&part.as_str()) {
            continue;
        }
        done.push(part);
        let Some(now) = find_model_chart(pres, part) else {
            continue; // 消したスライドのグラフ
        };
        let orig = read_chart(pkg, part).map_err(|_| ChartEditError::Xml)?;
        chart_diff(pkg, part, &orig, now, &mut out)?;
    }
    Ok(out)
}

/// グラフ `part` の元の値 `orig` と資料モデルの値 `now` の違う値だけを、グラフの XML と中の Excel に
/// 書いて `out` に足す（保存の層も使う）。
pub(crate) fn chart_diff(
    pkg: &Package,
    part: &str,
    orig: &Chart,
    now: &Chart,
    out: &mut PartChanges,
) -> Result<(), ChartEditError> {
    let mut edits = Vec::new();
    for (si, (a, b)) in orig.series.iter().zip(&now.series).enumerate() {
        for (x, old, new) in [
            (false, &a.values, &b.values),
            (true, &a.x_values, &b.x_values),
        ] {
            for (pi, (o, n)) in old.iter().zip(new).enumerate() {
                if o == n {
                    continue;
                }
                let v = n.ok_or(ChartEditError::InvalidValue)?;
                edits.push(PointEdit {
                    series: si,
                    point: pi,
                    value: v,
                    x,
                });
            }
        }
    }
    // グラフ1つ分をまとめて書く（中の Excel を値ごとに写して開き直さない。L-4）
    set_values(pkg, out, part, &edits)?;
    let legend = (orig.show_legend != now.show_legend).then_some(now.show_legend);
    let grid = (orig.hide_gridlines != now.hide_gridlines).then_some(!now.hide_gridlines);
    if legend.is_some() || grid.is_some() {
        let xml = set_options(&current(pkg, out, part)?, legend, grid)?;
        out.insert(part.to_owned(), xml);
    }
    Ok(())
}

/// 凡例（`c:chart/c:legend`）と値の軸の目盛線（`c:majorGridlines`）を足す・外す。`None` は触らない。
/// ほかの要素のバイト列は変えない。
fn set_options(
    bytes: &[u8],
    legend: Option<bool>,
    grid: Option<bool>,
) -> Result<Vec<u8>, ChartEditError> {
    xml_guard(bytes)?;
    #[derive(Default)]
    struct Axis {
        upright: bool,
        pos_end: Option<usize>,
        grid: Option<Range<usize>>,
    }
    let mut reader = NsReader::from_reader(bytes);
    let mut stack: Vec<(Vec<u8>, usize)> = Vec::new();
    let mut legend_at: Option<Range<usize>> = None;
    let mut plot: Option<(usize, String)> = None;
    let mut axes: Vec<Axis> = Vec::new();
    let mut scatter = false;
    loop {
        let start = reader.buffer_position() as usize;
        let (ns, ev) = reader
            .read_resolved_event()
            .map_err(|_| ChartEditError::Xml)?;
        let chart_ns = matches!(ns, ResolveResult::Bound(n) if n.0 == NS_C || n.0 == NS_C_STRICT);
        let end = reader.buffer_position() as usize;
        let (e, empty) = match ev {
            Event::Start(e) => (e, false),
            Event::Empty(e) => (e, true),
            Event::End(_) => {
                let Some((name, from)) = stack.pop() else {
                    return Err(ChartEditError::Xml);
                };
                close(
                    &name,
                    from..end,
                    &stack,
                    &mut legend_at,
                    &mut plot,
                    &mut axes,
                );
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        let name = if chart_ns {
            e.local_name().as_ref().to_vec()
        } else {
            Vec::new()
        };
        match name.as_slice() {
            b"scatterChart" => scatter = true,
            b"valAx" => axes.push(Axis::default()),
            b"axPos" if stack.last().is_some_and(|(n, _)| n == b"valAx") => {
                if let Some(a) = axes.last_mut() {
                    a.upright = matches!(attr(&e, b"val").as_deref(), Some("l" | "r"));
                }
            }
            b"plotArea" => {
                let q = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let prefix = q.strip_suffix("plotArea").unwrap_or_default().to_owned();
                plot = Some((0, prefix));
            }
            _ => {}
        }
        if empty {
            close(
                &name,
                start..end,
                &stack,
                &mut legend_at,
                &mut plot,
                &mut axes,
            );
        } else {
            stack.push((name, start));
        }
    }
    fn close(
        name: &[u8],
        at: Range<usize>,
        parents: &[(Vec<u8>, usize)],
        legend: &mut Option<Range<usize>>,
        plot: &mut Option<(usize, String)>,
        axes: &mut [Axis],
    ) {
        let parent = parents.last().map(|(n, _)| n.as_slice());
        match (name, parent) {
            (b"legend", Some(b"chart")) => *legend = Some(at),
            (b"plotArea", Some(b"chart")) => {
                if let Some(p) = plot {
                    p.0 = at.end;
                }
            }
            (b"axPos", Some(b"valAx")) => {
                if let Some(a) = axes.last_mut() {
                    a.pos_end = Some(at.end);
                }
            }
            (b"majorGridlines", Some(b"valAx")) => {
                if let Some(a) = axes.last_mut() {
                    a.grid = Some(at);
                }
            }
            _ => {}
        }
    }
    let (plot_end, p) = plot.filter(|p| p.0 > 0).ok_or(ChartEditError::Xml)?;
    let mut splices: Vec<(Range<usize>, String)> = Vec::new();
    match (legend, legend_at) {
        (Some(false), Some(at)) => splices.push((at, String::new())),
        (Some(true), None) => splices.push((
            plot_end..plot_end,
            format!("<{p}legend><{p}legendPos val=\"r\"/><{p}overlay val=\"0\"/></{p}legend>"),
        )),
        _ => {}
    }
    let axis = axes.iter().rposition(|a| scatter && a.upright).unwrap_or(0);
    if let (Some(on), Some(a)) = (grid, axes.get(axis)) {
        match (on, a.grid.clone(), a.pos_end) {
            (false, Some(at), _) => splices.push((at, String::new())),
            (true, None, Some(pos)) => {
                splices.push((pos..pos, format!("<{p}majorGridlines/>")));
            }
            (true, None, None) => return Err(ChartEditError::Xml),
            _ => {}
        }
    }
    // 後ろから差し替えると、前の位置がずれない
    splices.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let mut out = bytes.to_vec();
    for (at, with) in splices {
        out = splice(&out, at, &with);
    }
    Ok(out)
}

fn find_model_chart<'a>(pres: &'a Presentation, part: &str) -> Option<&'a Chart> {
    fn walk<'a>(shapes: &'a [Shape], part: &str) -> Option<&'a Chart> {
        shapes.iter().find_map(|s| match &s.kind {
            ShapeKind::Chart(c) if c.part == part => c.chart.as_ref(),
            ShapeKind::Group { children, .. } => walk(children, part),
            _ => None,
        })
    }
    // 複製したスライド（`source` が空）のグラフは保存で別の部品になるので、元のスライドを先に探す
    let (orig, copies): (Vec<_>, Vec<_>) =
        pres.slides.iter().partition(|s| !s.source.part.is_empty());
    orig.into_iter()
        .chain(copies)
        .find_map(|s| walk(&s.shapes, part))
}

/// 値1つの編集（`x` なら散布図の x の値）。
struct PointEdit {
    series: usize,
    point: usize,
    value: f64,
    x: bool,
}

fn set_value(
    pkg: &Package,
    changes: &mut PartChanges,
    chart_part: &str,
    series: usize,
    point: usize,
    value: f64,
    x: bool,
) -> Result<(), ChartEditError> {
    let edit = PointEdit {
        series,
        point,
        value,
        x,
    };
    set_values(pkg, changes, chart_part, &[edit])
}

/// グラフ `chart_part` の値をまとめて変える。中の Excel は1回だけ開いて書き直す。
/// 失敗したときは `changes` を変えない（グラフの XML は借りて写し、中の Excel は外して開いて、失敗したら戻す）。
fn set_values(
    pkg: &Package,
    changes: &mut PartChanges,
    chart_part: &str,
    edits: &[PointEdit],
) -> Result<(), ChartEditError> {
    if edits.is_empty() {
        return Ok(());
    }
    // グラフの XML は小さいので値ごとに作り直す（中の Excel だけを1回にまとめる）
    let mut chart_xml = current(pkg, changes, chart_part)?.into_owned();
    let mut cells = Vec::with_capacity(edits.len());
    let mut embed = None;
    for e in edits {
        if !e.value.is_finite() {
            return Err(ChartEditError::InvalidValue);
        }
        let text = format_number(e.value);
        let found = find_chart_value(&chart_xml, e.series, e.point, e.x)?;
        let (sheet, cell) = cell_for_point(&found.formula, e.point)?;
        if embed.is_none() {
            embed = Some(embedded_workbook(pkg, chart_part, &found)?);
        }
        chart_xml = splice(&chart_xml, found.value, &text);
        cells.push((sheet, cell, text));
    }
    let Some(embed) = embed else {
        return Ok(());
    };

    // 中の Excel を作ってから差し替える（失敗したらグラフの XML も変えない）。
    // 編集済みの中の Excel は写さずに `changes` から外して共有で開き、失敗したら同じ鍵で戻す（L-4）
    let key = part_key(&embed);
    let edited = changes.keys().find(|k| part_key(k) == key).cloned();
    let bytes = match edited.as_ref().and_then(|k| changes.remove(k)) {
        Some(b) => b,
        None => pkg.read_part(&embed)?,
    };
    let shared = Arc::new(bytes);
    match set_workbook_cells(Arc::clone(&shared), &pkg.nested_limits(), &cells) {
        Ok(workbook) => {
            changes.insert(chart_part.to_owned(), chart_xml);
            changes.insert(embed, workbook);
            Ok(())
        }
        Err(e) => {
            if let Some(k) = edited {
                // 開いた包みは捨ててあるので写さずに戻る（残っていれば写して戻す）
                changes.insert(k, Arc::unwrap_or_clone(shared));
            }
            Err(e)
        }
    }
}

/// グラフの `c:externalData` が指す中の Excel の部品名。
fn embedded_workbook(
    pkg: &Package,
    chart_part: &str,
    found: &FoundValue,
) -> Result<String, ChartEditError> {
    let rels = Rels::read(pkg, chart_part).map_err(|_| ChartEditError::NoWorkbook)?;
    let embed = found
        .external_rid
        .as_deref()
        .and_then(|id| rels.target(id))
        .ok_or(ChartEditError::NoWorkbook)?
        .to_owned();
    if !embed.to_ascii_lowercase().ends_with(".xlsx") {
        return Err(ChartEditError::NoWorkbook);
    }
    Ok(embed)
}

/// 編集中の XML の部品（`changes` にあればそれ、無ければパッケージの部品を XML の部品の上限と
/// DTD の検査（`read_xml_part`）を通して読む）。
fn current<'a>(
    pkg: &Package,
    changes: &'a PartChanges,
    part: &str,
) -> Result<Cow<'a, [u8]>, ChartEditError> {
    let key = part_key(part);
    // 編集済みの中身は借りるだけ（`changes` から外さないので、後の失敗で失わない）
    if let Some((_, v)) = changes.iter().find(|(k, _)| part_key(k) == key) {
        return Ok(Cow::Borrowed(v));
    }
    Ok(Cow::Owned(pkg.read_xml_part(part)?))
}

/// Excel が書くのと同じ形の数値（指数表記を使わない最短の表現）。
pub(crate) fn format_number(v: f64) -> String {
    if v == 0.0 {
        "0".to_owned()
    } else {
        format!("{v}")
    }
}

struct FoundValue {
    /// 書き換える `c:v` の中身のバイト範囲。
    value: Range<usize>,
    /// 系列の値の参照式（`Sheet1!$B$2:$B$4`）。
    formula: String,
    /// `c:externalData` の関係 ID。
    external_rid: Option<String>,
}

/// グラフの XML から、系列 `series` の値 `point` の `c:v` の位置と参照式を探す。
fn find_chart_value(
    bytes: &[u8],
    series: usize,
    point: usize,
    x: bool,
) -> Result<FoundValue, ChartEditError> {
    xml_guard(bytes)?;
    let mut reader = NsReader::from_reader(bytes);
    let mut stack: Vec<Vec<u8>> = Vec::new();
    let mut ser_seen = 0usize;
    let mut in_target = false;
    let mut formula = None;
    let mut value = None;
    let mut external_rid = None;
    let mut value_start = None;
    let mut f_text = String::new();
    loop {
        let before = reader.buffer_position() as usize;
        let (ns, ev) = reader
            .read_resolved_event()
            .map_err(|_| ChartEditError::Xml)?;
        let is_c = matches!(ns, ResolveResult::Bound(n) if n.0 == NS_C || n.0 == NS_C_STRICT);
        match ev {
            Event::Start(e) => {
                let local = e.local_name().as_ref().to_vec();
                if is_c && local == b"ser" {
                    in_target = ser_seen == series;
                    ser_seen += 1;
                }
                if is_c && local == b"externalData" {
                    external_rid = rid(&e);
                }
                let in_val = in_target && in_values(&stack, x);
                if in_val && is_c && local == b"pt" {
                    let idx = attr(&e, b"idx").and_then(|v| v.parse::<usize>().ok());
                    stack.push(if idx == Some(point) {
                        b"pt*".to_vec()
                    } else {
                        local
                    });
                    continue;
                }
                if is_c && local == b"v" && stack.last().is_some_and(|l| l == b"pt*") {
                    value_start = Some(reader.buffer_position() as usize);
                }
                // mutants: equivalent — f_text は End の mem::take で毎回空になるので消さなくても同じ
                if is_c && local == b"f" && in_val {
                    f_text.clear();
                }
                stack.push(local);
            }
            Event::Empty(e) => {
                if is_c && e.local_name().as_ref() == b"externalData" {
                    external_rid = rid(&e);
                }
            }
            Event::Text(t) => {
                if in_target
                    // mutants: equivalent — `||` にして f の外の文字が入っても、値の f の始まりで f_text を消す
                    && stack.last().is_some_and(|l| l == b"f")
                    // mutants: equivalent — `/ 1` にしても、末尾の f は numRef の判定に効かない
                    && in_values(&stack[..stack.len() - 1], x)
                {
                    f_text.push_str(&String::from_utf8_lossy(&t));
                }
            }
            Event::GeneralRef(r) => {
                if in_target
                    // mutants: equivalent — Text と同じ（`||` の変異）
                    && stack.last().is_some_and(|l| l == b"f")
                    // mutants: equivalent — Text と同じ（`/ 1` の変異）
                    && in_values(&stack[..stack.len() - 1], x)
                {
                    let name = String::from_utf8_lossy(&r);
                    if let Some(c) = quick_xml::escape::resolve_predefined_entity(&name) {
                        f_text.push_str(c);
                    }
                }
            }
            Event::End(_) => {
                let local = stack.pop().unwrap_or_default();
                if local == b"v"
                    && let Some(start) = value_start.take()
                {
                    value = Some(start..before);
                }
                if local == b"f" && in_target && in_values(&stack, x) && formula.is_none() {
                    formula = Some(std::mem::take(&mut f_text));
                }
                if local == b"ser" {
                    in_target = false;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if ser_seen <= series {
        return Err(ChartEditError::SeriesNotFound);
    }
    let value = value.ok_or(ChartEditError::PointNotFound)?;
    let formula = formula.ok_or(ChartEditError::UnsupportedReference)?;
    Ok(FoundValue {
        value,
        formula,
        external_rid,
    })
}

/// 今いる場所が系列の値（`c:val` か `c:yVal`、`x` なら `c:xVal` の下の `c:numRef`）の中か。
fn in_values(stack: &[Vec<u8>], x: bool) -> bool {
    stack
        .iter()
        .rposition(|l| {
            if x {
                l == b"xVal"
            } else {
                l == b"val" || l == b"yVal"
            }
        })
        .is_some_and(|i| stack.get(i + 1).is_some_and(|l| l == b"numRef"))
}

fn attr(e: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name && a.key.prefix().is_none())
        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
}

fn rid(e: &BytesStart<'_>) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == b"id" && a.key.prefix().is_some())
        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
}

/// DTD を拒否し（AC-024）、深すぎる入れ子を断る。
fn xml_guard(bytes: &[u8]) -> Result<(), ChartEditError> {
    ppew_core::package::check_xml(bytes)?;
    // 木は作らない（流し読みで深さ・形だけ見る）。書き換えは続く流し読みで行う
    xml::validate(bytes).map_err(|_| ChartEditError::Xml)?;
    Ok(())
}

/// 参照式 `Sheet1!$B$2:$B$4` と値の番号から、シート名とセル（`B3`）を出す。
fn cell_for_point(formula: &str, point: usize) -> Result<(String, String), ChartEditError> {
    let bad = || ChartEditError::UnsupportedReference;
    let (sheet, range) = formula.trim().rsplit_once('!').ok_or_else(bad)?;
    let sheet = match sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        Some(quoted) => quoted.replace("''", "'"),
        None => sheet.to_owned(),
    };
    let (a, b) = range.split_once(':').unwrap_or((range, range));
    let (c0, r0) = parse_cell(a).ok_or_else(bad)?;
    let (c1, r1) = parse_cell(b).ok_or_else(bad)?;
    let (col, row) = if c0 == c1 {
        (c0, r0.checked_add(point as u32).ok_or_else(bad)?)
    } else if r0 == r1 {
        (c0.checked_add(point as u32).ok_or_else(bad)?, r0)
    } else {
        return Err(bad());
    };
    if col > c0.max(c1) || row > r0.max(r1) {
        return Err(ChartEditError::PointNotFound);
    }
    Ok((sheet, format!("{}{row}", column_name(col))))
}

/// `$B$3` → (2, 3)。列は 1 始まり。
fn parse_cell(s: &str) -> Option<(u32, u32)> {
    let s = s.replace('$', "");
    let split = s.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = s.split_at(split);
    if letters.is_empty() || letters.len() > 3 || !letters.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return None;
    }
    let col = letters.bytes().fold(0u32, |acc, b| {
        acc * 26 + u32::from(b.to_ascii_uppercase() - b'A' + 1)
    });
    let row: u32 = digits.parse().ok().filter(|r| *r >= 1)?;
    Some((col, row))
}

pub(crate) fn column_name(mut col: u32) -> String {
    let mut s = Vec::new();
    while col > 0 {
        let r = (col - 1) % 26;
        s.push(b'A' + r as u8);
        col = (col - 1) / 26;
    }
    s.reverse();
    String::from_utf8_lossy(&s).into_owned()
}

/// 中の Excel（.xlsx のバイト列）の `cells`（シート名・セル・数値の文字）を書き換えた .xlsx を返す。
fn set_workbook_cells(
    xlsx: Arc<Vec<u8>>,
    limits: &Limits,
    cells: &[(String, String, String)],
) -> Result<Vec<u8>, ChartEditError> {
    // 中の Excel も敵対的な入力として、外側の残りに合わせた上限で検査する（AC-023）
    let book = open_package_shared(xlsx, limits)?;
    let root_rels = Rels::read(&book, "/").map_err(|_| ChartEditError::NoWorkbook)?;
    let main = root_rels
        .by_type("/officeDocument")
        .ok_or(ChartEditError::NoWorkbook)?
        .to_owned();
    // ブックと関係の木は1つの予算で読み、シートの部品名を引いたら捨てる（シートを読む前に）
    let parts = {
        let budget = Budget::default();
        let wb = budget
            .read(&book, &main)
            .map_err(|_| ChartEditError::NoWorkbook)?;
        let wb_rels =
            Rels::read_in(&book, &main, &budget).map_err(|_| ChartEditError::NoWorkbook)?;
        let sheet_part = |sheet: &str| {
            wb.children
                .iter()
                .find(|c| c.name.ends_with("sheets"))
                .into_iter()
                .flat_map(|s| s.children.iter())
                .find(|s| s.attr("name") == Some(sheet))
                .and_then(|s| s.attr("r:id"))
                .and_then(|id| wb_rels.target(id))
                .map(str::to_owned)
                .ok_or(ChartEditError::SheetNotFound)
        };
        cells
            .iter()
            .map(|(sheet, cell, text)| Ok((sheet_part(sheet.as_str())?, cell, text)))
            .collect::<Result<Vec<_>, ChartEditError>>()?
    };
    let mut changes = PartChanges::new();
    for (sheet_part, cell, text) in parts {
        let sheet_xml = match changes.remove(&sheet_part) {
            Some(edited) => edited,
            None => book.read_xml_part(&sheet_part)?,
        };
        let new_sheet = replace_cell(&sheet_xml, cell, text)?;
        changes.insert(sheet_part, new_sheet);
    }
    Ok(save_with_changes_to_vec(&book, &changes)?)
}

/// シートの XML のセル `<c r="B3" ...>...</c>` を `<c r="B3" ...><v>text</v></c>` に置き換える。
/// 種類の属性 `t`（文字列など）だけ外し、書式 `s` などの他の属性はそのまま残す。
fn replace_cell(bytes: &[u8], cell: &str, text: &str) -> Result<Vec<u8>, ChartEditError> {
    xml_guard(bytes)?;
    let mut reader = NsReader::from_reader(bytes);
    let mut depth_in_cell = 0usize;
    let mut found: Option<(usize, String, String)> = None; // (開始位置, 開始タグの中身, 接頭辞)
    let mut has_formula = false;
    loop {
        let before = reader.buffer_position() as usize;
        let (ns, ev) = reader
            .read_resolved_event()
            .map_err(|_| ChartEditError::Xml)?;
        let is_empty = matches!(ev, Event::Empty(_));
        let is_s = matches!(ns, ResolveResult::Bound(n) if n.0 == NS_S || n.0 == NS_S_STRICT);
        match ev {
            Event::Start(e) | Event::Empty(e)
                if found.is_none()
                    && is_s
                    && e.local_name().as_ref() == b"c"
                    && attr(&e, b"r").is_some_and(|r| r.eq_ignore_ascii_case(cell)) =>
            {
                let prefix = e
                    .name()
                    .prefix()
                    .map(|p| format!("{}:", String::from_utf8_lossy(p.as_ref())))
                    .unwrap_or_default();
                let attrs = kept_attrs(&e);
                if is_empty {
                    let end = reader.buffer_position() as usize;
                    return Ok(splice(bytes, before..end, &cell_xml(&prefix, &attrs, text)));
                }
                found = Some((before, attrs, prefix));
                depth_in_cell = 1;
            }
            // mutants: equivalent — found が無いときに通しても、セルを見つけた時点で depth を 1 に戻すので同じ
            Event::Start(e) if found.is_some() => {
                if depth_in_cell == 1 && is_s && e.local_name().as_ref() == b"f" {
                    has_formula = true;
                }
                depth_in_cell += 1;
            }
            // mutants: equivalent — found が無いときに通しても、セルの外に f は無いので同じ
            Event::Empty(e) if found.is_some() => {
                if depth_in_cell == 1 && is_s && e.local_name().as_ref() == b"f" {
                    has_formula = true;
                }
            }
            Event::End(_) if found.is_some() => {
                depth_in_cell -= 1;
                if depth_in_cell == 0 {
                    if has_formula {
                        // 式のセルを値で上書きすると calcChain と食い違い、Excel が修復を求める
                        return Err(ChartEditError::FormulaCell);
                    }
                    let (start, attrs, prefix) = found.take().unwrap_or_default();
                    let end = reader.buffer_position() as usize;
                    return Ok(splice(bytes, start..end, &cell_xml(&prefix, &attrs, text)));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    // shortcut: 空のセル（要素が無い）への書き込みは未対応。PowerPoint が作るデータ表は全セルが埋まっている。
    // 空のセルを含むグラフの編集を M3（AC-009）で扱うときに、行・セルを差し込む処理を足す。
    Err(ChartEditError::CellNotFound)
}

/// セルの開始タグの属性のうち、残すもの（`t` 以外）を元の書き方のまま並べる。
fn kept_attrs(e: &BytesStart<'_>) -> String {
    let mut s = String::new();
    for a in e.attributes().flatten() {
        if a.key.as_ref() == b"t" {
            continue;
        }
        s.push(' ');
        s.push_str(&String::from_utf8_lossy(a.key.as_ref()));
        s.push_str("=\"");
        s.push_str(&String::from_utf8_lossy(&a.value));
        s.push('"');
    }
    s
}

fn cell_xml(prefix: &str, attrs: &str, text: &str) -> String {
    format!("<{prefix}c{attrs}><{prefix}v>{text}</{prefix}v></{prefix}c>")
}

fn splice(bytes: &[u8], range: Range<usize>, with: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + with.len());
    out.extend_from_slice(&bytes[..range.start]);
    out.extend_from_slice(with.as_bytes());
    out.extend_from_slice(&bytes[range.end..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::package::open_package_bytes;

    #[test]
    fn chart_options_splice_only_legend_and_gridlines() {
        let src = format!(
            r#"<c:chartSpace xmlns:c="{}"><c:chart><c:plotArea><c:barChart/><c:catAx><c:axPos val="b"/></c:catAx><c:valAx><c:axPos val="l"/><c:majorGridlines/><c:numFmt/></c:valAx></c:plotArea><c:legend><c:legendPos val="b"/></c:legend><c:plotVisOnly val="1"/></c:chart></c:chartSpace>"#,
            std::str::from_utf8(NS_C).unwrap()
        );
        let off = set_options(src.as_bytes(), Some(false), Some(false)).unwrap();
        let off = String::from_utf8(off).unwrap();
        let want = src
            .replace("<c:majorGridlines/>", "")
            .replace(r#"<c:legend><c:legendPos val="b"/></c:legend>"#, "");
        assert_eq!(off, want);
        let on = set_options(off.as_bytes(), Some(true), Some(true)).unwrap();
        let on = String::from_utf8(on).unwrap();
        let want = src.replace(
            r#"<c:legendPos val="b"/></c:legend>"#,
            r#"<c:legendPos val="r"/><c:overlay val="0"/></c:legend>"#,
        );
        assert_eq!(on, want);
    }

    #[test]
    fn cell_reference() {
        let c = |f, p| cell_for_point(f, p).ok();
        assert_eq!(
            c("Sheet1!$B$2:$B$4", 1),
            Some(("Sheet1".into(), "B3".into()))
        );
        assert_eq!(
            c("'My ''Data'''!$B$2:$D$2", 2),
            Some(("My 'Data'".into(), "D2".into()))
        );
        assert_eq!(
            c("Sheet1!$AA$10", 0),
            Some(("Sheet1".into(), "AA10".into()))
        );
        assert!(matches!(
            cell_for_point("Sheet1!$B$2:$B$4", 3),
            Err(ChartEditError::PointNotFound)
        ));
        assert!(cell_for_point("Sheet1!$B$2:$C$4", 0).is_err());
        assert!(cell_for_point("garbage", 0).is_err());
        assert_eq!(column_name(27), "AA");
        assert_eq!(column_name(703), "AAA");
    }

    #[test]
    fn chart_cost_counts_strings_and_slots() {
        let ser = |name: &str, n: usize, x: usize| ChartSeries {
            name: name.into(),
            values: vec![Some(1.0); n],
            x_values: vec![None; x],
            color: None,
        };
        let c = Chart {
            data_labels: None,
            legend_right: false,
            text_pt: None,
            hide_gridlines: false,
            kind: ChartKind::Bar,
            title: Some("Title".into()),
            categories: vec!["a".into(), "bc".into(), "def".into()],
            series: vec![ser("s1", 3, 0), ser("s22", 2, 4)],
            show_legend: true,
        };
        let s = std::mem::size_of::<ChartSeries>();
        // 本体＋題名5＋分類(24×3＋6)＋系列(本体＋名前2＋値3×16)＋(本体＋名前3＋値6×16)
        let expect = std::mem::size_of::<Chart>() + 5 + (24 * 3 + 6) + (s + 2 + 48) + (s + 3 + 96);
        assert_eq!(chart_cost(&c), expect);
        assert_eq!(chart_cost(&Chart::default()), std::mem::size_of::<Chart>());
    }

    #[test]
    fn numbers_without_exponent() {
        assert_eq!(format_number(25.0), "25");
        assert_eq!(format_number(-0.5), "-0.5");
        assert_eq!(format_number(0.0), "0");
        assert_eq!(format_number(1e21), "1000000000000000000000");
    }

    #[test]
    fn replace_cell_keeps_style_and_drops_type() {
        let x = br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="2"><c r="A2" t="s"><v>0</v></c><c r="B2" s="1" t="str"><v>x</v></c></row></sheetData></worksheet>"#;
        let out = String::from_utf8(replace_cell(x, "B2", "7").unwrap()).unwrap(); // allow-compliance
        assert!(out.contains(r#"<c r="B2" s="1"><v>7</v></c>"#), "{out}");
        assert!(out.contains(r#"<c r="A2" t="s"><v>0</v></c>"#));
        let f = br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="2"><c r="B2"><f>1+1</f><v>2</v></c></row></sheetData></worksheet>"#;
        assert!(matches!(
            replace_cell(f, "B2", "3"),
            Err(ChartEditError::FormulaCell)
        ));
        assert!(matches!(
            replace_cell(f, "C9", "3"),
            Err(ChartEditError::CellNotFound)
        ));
    }

    // ---- 読み取り ----

    const C_NS: &str = r#"xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

    fn ser(name: &str, color: &str, pts: &str) -> String {
        format!(
            r#"<c:ser><c:tx><c:v>{name}</c:v></c:tx><c:spPr><a:solidFill><a:srgbClr val="{color}"/></a:solidFill></c:spPr><c:val><c:numLit><c:ptCount val="1"/>{pts}</c:numLit></c:val></c:ser>"#
        )
    }

    /// `chart_inner` を `c:chart` の中身にしたグラフの部品を読む。
    fn read(chart_inner: &str) -> Chart {
        read_full(chart_inner).0
    }

    fn read_full(chart_inner: &str) -> (Chart, Vec<SeriesRefs>, Vec<String>) {
        let xml =
            format!(r#"<c:chartSpace {C_NS}><c:chart>{chart_inner}</c:chart></c:chartSpace>"#);
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        w.start_file(
            "ppt/charts/chart1.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap(); // allow-compliance
        std::io::Write::write_all(&mut w, xml.as_bytes()).unwrap(); // allow-compliance
        let bytes = w.finish().unwrap().into_inner(); // allow-compliance
        let pkg = open_package_bytes(bytes, &Limits::default()).unwrap(); // allow-compliance
        read_chart_part(&pkg, "/ppt/charts/chart1.xml").unwrap() // allow-compliance
    }

    fn plot(series: &[String]) -> String {
        format!(
            r#"<c:plotArea><c:layout/><c:barChart><c:barDir val="col"/>{}</c:barChart></c:plotArea>"#,
            series.concat()
        )
    }

    const PT: &str = r#"<c:pt idx="0"><c:v>1</c:v></c:pt>"#;

    #[test]
    fn reads_title_series_and_kind() {
        let two = [ser("S1", "FF8000", PT), ser("S2", "F80", PT)];
        let rich = r#"<c:title><c:tx><c:rich><a:p><a:r><a:t>A</a:t></a:r></a:p><a:p><a:r><a:t>B</a:t></a:r></a:p></c:rich></c:tx></c:title>"#;
        let c = read(&format!("{rich}{}", plot(&two)));
        assert_eq!(c.kind, ChartKind::Bar);
        assert_eq!(c.title.as_deref(), Some("A\nB"));
        assert_eq!(c.series[0].color, Some(Color::rgb(0xFF, 0x80, 0x00)));
        assert_eq!(c.series[1].color, None);
        // 自動タイトルを消したグラフはタイトルを出さない
        let c = read(&format!(
            r#"{rich}<c:autoTitleDeleted val="1"/>{}"#,
            plot(&two)
        ));
        assert_eq!(c.title, None);
    }

    #[test]
    fn chart_part_refs_match_series_and_lists_all_groups() {
        let f = |tag: &str, inner: &str, r: &str| {
            format!("<c:{tag}><c:{inner}><c:f> {r} </c:f></c:{inner}></c:{tag}>")
        };
        let full = format!(
            "<c:ser>{}{}{}</c:ser>",
            f("tx", "strRef", "Sheet1!$B$1"),
            f("cat", "strRef", "Sheet1!$A$2:$A$3"),
            f("val", "numRef", "Sheet1!$B$2:$B$3")
        );
        // 参照の無い系列も数に入れる（Chart::series と同じ並び・同じ数）
        let bare = r#"<c:ser><c:tx><c:v>lit</c:v></c:tx></c:ser>"#;
        let (c, refs, kinds) = read_full(&format!(
            r#"<c:plotArea><c:layout/><c:barChart>{full}{bare}</c:barChart><c:lineChart>{bare}</c:lineChart><c:catAx/></c:plotArea>"#
        ));
        assert_eq!(c.kind, ChartKind::Bar);
        assert_eq!(refs.len(), c.series.len());
        assert_eq!(refs.len(), 2);
        assert_eq!(
            refs[0],
            SeriesRefs {
                name: Some("Sheet1!$B$1".into()),
                cat: Some("Sheet1!$A$2:$A$3".into()),
                val: Some("Sheet1!$B$2:$B$3".into()),
                x: None,
            }
        );
        assert_eq!(refs[1], SeriesRefs::default());
        assert_eq!(kinds, ["barChart", "lineChart"]);

        // 散布図: x は c:xVal、値は c:yVal。分類の数値参照も拾う
        let sc = format!(
            "<c:ser>{}{}{}</c:ser>",
            f("cat", "numRef", "S!$A$1"),
            f("xVal", "numRef", "S!$A$2:$A$3"),
            f("yVal", "numRef", "S!$B$2:$B$3")
        );
        let (c, refs, kinds) = read_full(&format!(
            "<c:plotArea><c:scatterChart>{sc}</c:scatterChart></c:plotArea>"
        ));
        assert_eq!(
            (c.kind, kinds),
            (ChartKind::Scatter, vec!["scatterChart".to_owned()])
        );
        assert_eq!(refs[0].cat.as_deref(), Some("S!$A$1"));
        assert_eq!(refs[0].x.as_deref(), Some("S!$A$2:$A$3"));
        assert_eq!(refs[0].val.as_deref(), Some("S!$B$2:$B$3"));
        assert_eq!(refs[0].name, None);
    }

    #[test]
    fn area_and_3d_kinds() {
        for (tag, kind) in [
            ("areaChart", ChartKind::Area),
            ("area3DChart", ChartKind::Area),
            ("bar3DChart", ChartKind::Bar),
            (
                "surfaceChart",
                ChartKind::Unsupported("surfaceChart".into()),
            ),
        ] {
            let (c, _, kinds) = read_full(&format!(
                "<c:plotArea><c:{tag}><c:ser/></c:{tag}></c:plotArea>"
            ));
            assert_eq!(c.kind, kind, "{tag}");
            assert_eq!(kinds, [tag]);
        }
    }

    #[test]
    fn empty_title_uses_single_series_name() {
        let empty = r#"<c:title><c:tx><c:rich><a:p/></c:rich></c:tx></c:title>"#;
        let one = read(&format!("{empty}{}", plot(&[ser("S1", "000000", PT)])));
        assert_eq!(one.title.as_deref(), Some("S1"));
        let two = read(&format!(
            "{empty}{}",
            plot(&[ser("S1", "000000", PT), ser("S2", "000000", PT)])
        ));
        assert_eq!(two.title, None);
    }

    #[test]
    fn point_index_past_declared_count_extends_values() {
        let pts = r#"<c:pt idx="2"><c:v>5</c:v></c:pt>"#;
        let c = read(&plot(&[ser("S1", "000000", pts)]));
        assert_eq!(c.series[0].values, [None, None, Some(5.0)]);
    }

    /// `read_full` と同じだが、エラーを返す。
    fn try_read(chart_inner: &str) -> Result<Chart, LoadError> {
        let xml =
            format!(r#"<c:chartSpace {C_NS}><c:chart>{chart_inner}</c:chart></c:chartSpace>"#);
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        w.start_file(
            "ppt/charts/chart1.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap(); // allow-compliance
        std::io::Write::write_all(&mut w, xml.as_bytes()).unwrap(); // allow-compliance
        let bytes = w.finish().unwrap().into_inner(); // allow-compliance
        let pkg = open_package_bytes(bytes, &Limits::default()).unwrap(); // allow-compliance
        read_chart(&pkg, "/ppt/charts/chart1.xml")
    }

    /// 値の `ptCount` が `n` で、値の `c:pt` が無い系列。
    fn wide_ser(n: usize) -> String {
        format!(r#"<c:ser><c:val><c:numLit><c:ptCount val="{n}"/></c:numLit></c:val></c:ser>"#)
    }

    fn too_large(r: Result<Chart, LoadError>) -> bool {
        matches!(r, Err(LoadError::Open(OpenError::PartTooLarge)))
    }

    #[test]
    fn trailing_blank_points_keep_declared_count() {
        // 範囲の末尾が空のセルだと Excel は c:pt を書かないが ptCount は数える（軸の数を変えない）
        let pts = r#"<c:pt idx="0"><c:v>1</c:v></c:pt><c:pt idx="2"><c:v>3</c:v></c:pt>"#;
        let x = format!(
            r#"<c:ser><c:val><c:numLit><c:ptCount val="5"/>{pts}</c:numLit></c:val></c:ser>"#
        );
        let c = read(&plot(&[x]));
        assert_eq!(c.series[0].values, [Some(1.0), None, Some(3.0), None, None]);
    }

    #[test]
    fn series_count_limit() {
        let ok = vec![wide_ser(0); MAX_SERIES];
        assert_eq!(read(&plot(&ok)).series.len(), MAX_SERIES);
        let over = vec![wide_ser(0); MAX_SERIES + 1];
        assert!(too_large(try_read(&plot(&over))));
    }

    #[test]
    fn chart_point_budget_limit() {
        // ptCount の合計がちょうど上限なら読める
        let per = MAX_CHART_POINTS / 10;
        assert_eq!(per, MAX_POINTS);
        let exact = vec![wide_ser(per); 10];
        let c = try_read(&plot(&exact)).unwrap(); // allow-compliance
        assert_eq!(c.series[9].values.len(), per);
        // 1つ超え（分類の1枠）でエラー
        let cat = r#"<c:ser><c:cat><c:strLit><c:ptCount val="1"/></c:strLit></c:cat></c:ser>"#;
        let mut over = exact.clone();
        over.push(cat.to_owned());
        assert!(too_large(try_read(&plot(&over))));
        // 系列名の strCache も枠を使う
        let name = r#"<c:ser><c:tx><c:strRef><c:strCache><c:ptCount val="1"/></c:strCache></c:strRef></c:tx></c:ser>"#;
        let mut over = exact;
        over.push(name.to_owned());
        assert!(too_large(try_read(&plot(&over))));
    }

    #[test]
    fn sparse_high_index_is_charged_in_full() {
        // ptCount の無い大きな idx 1つでも、伸ばす長さぶん枠を使う
        let hi = format!(r#"<c:pt idx="{}"><c:v>1</c:v></c:pt>"#, MAX_POINTS - 1);
        let x = format!(r#"<c:ser><c:val><c:numLit>{hi}</c:numLit></c:val></c:ser>"#);
        let ok = vec![x.clone(); 10];
        assert_eq!(read(&plot(&ok)).series[0].values.len(), MAX_POINTS);
        let over = vec![x; 11];
        assert!(too_large(try_read(&plot(&over))));
        // 上限以上の idx は捨てる（伸ばさない）
        let past = format!(
            r#"<c:ser><c:val><c:numLit><c:pt idx="{MAX_POINTS}"><c:v>1</c:v></c:pt></c:numLit></c:val></c:ser>"#
        );
        assert!(read(&plot(&[past])).series[0].values.is_empty());
    }

    #[test]
    fn many_small_series_with_huge_pt_count_fail_fast() {
        // 監査 H-2 の再現: 小さな系列に大きな ptCount を並べた部品
        let over = vec![wide_ser(99_999); MAX_SERIES];
        assert!(too_large(try_read(&plot(&over))));
    }

    // ---- 値の位置の検索 ----

    fn chart_xml(ext: &str, ext_before: bool) -> String {
        let s = |n: u32| {
            format!(
                r#"<c:ser><c:tx><c:v>S&amp;{n}</c:v></c:tx><c:val><c:numRef><c:f>&apos;D {n}&apos;!$B$2:$B$3</c:f><c:numCache><c:ptCount val="2"/><c:pt idx="0"><c:v>{n}0</c:v></c:pt><c:pt idx="1"><c:v>{n}1</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser>"#
            )
        };
        let (pre, post) = if ext_before { (ext, "") } else { ("", ext) };
        format!(
            r#"<c:chartSpace {C_NS}>{pre}<c:chart><c:plotArea><c:barChart>{}{}</c:barChart></c:plotArea></c:chart>{post}</c:chartSpace>"#,
            s(1),
            s(2)
        )
    }

    #[test]
    fn finds_value_and_formula_of_later_series() {
        let ext = r#"<c:externalData id="no" r:id="rId9"><c:autoUpdate val="0"/></c:externalData>"#;
        for ext_before in [false, true] {
            let xml = chart_xml(ext, ext_before);
            let f = find_chart_value(xml.as_bytes(), 1, 1, false).unwrap(); // allow-compliance
            assert_eq!(&xml[f.value.clone()], "21");
            assert_eq!(f.formula, "'D 2'!$B$2:$B$3");
            assert_eq!(f.external_rid.as_deref(), Some("rId9"));
        }
        let xml = chart_xml(r#"<c:externalData r:id="rId3"/>"#, false);
        let f = find_chart_value(xml.as_bytes(), 0, 0, false).unwrap(); // allow-compliance
        assert_eq!(&xml[f.value], "10");
        assert_eq!(f.formula, "'D 1'!$B$2:$B$3");
        assert_eq!(f.external_rid.as_deref(), Some("rId3"));
    }

    #[test]
    fn find_ignores_entity_outside_root() {
        let xml = format!("&amp;{}", chart_xml("", false));
        let f = find_chart_value(xml.as_bytes(), 0, 0, false).unwrap(); // allow-compliance
        assert_eq!(f.formula, "'D 1'!$B$2:$B$3");
    }

    #[test]
    fn find_without_formula_is_unsupported() {
        let xml = chart_xml("", false).replace("<c:f>&apos;D 1&apos;!$B$2:$B$3</c:f>", "");
        assert!(matches!(
            find_chart_value(xml.as_bytes(), 0, 0, false),
            Err(ChartEditError::UnsupportedReference)
        ));
    }

    #[test]
    fn find_rejects_dtd() {
        let xml = format!("<!DOCTYPE x>{}", chart_xml("", false));
        assert!(matches!(
            find_chart_value(xml.as_bytes(), 0, 0, false),
            Err(ChartEditError::Open(_))
        ));
    }

    #[test]
    fn cell_reference_bounds() {
        let c = |f| cell_for_point(f, 0).ok().map(|(_, c)| c);
        assert_eq!(c("Sheet1!$B$2:$D$2").as_deref(), Some("B2"));
        assert_eq!(c("Sheet1!$AAA$1").as_deref(), Some("AAA1"));
        for bad in ["Sheet1!$AAAA$1", "Sheet1!$1", "Sheet1!$A_$1"] {
            assert_eq!(c(bad), None, "{bad}");
        }
        assert_eq!(column_name(26), "Z");
    }

    #[test]
    fn replace_cell_finds_r_after_other_attrs_and_detects_empty_formula() {
        let ws = |c: &str| {
            format!(
                r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="2">{c}</row></sheetData></worksheet>"#
            )
        };
        let out = replace_cell(ws(r#"<c s="1" r="B2"><v/></c>"#).as_bytes(), "B2", "7").unwrap(); // allow-compliance
        assert!(String::from_utf8_lossy(&out).contains(r#"<c s="1" r="B2"><v>7</v></c>"#));
        let other = ws(r#"<c r="B2"><x:f xmlns:x="urn:other"/><v>1</v></c>"#);
        assert!(replace_cell(other.as_bytes(), "B2", "7").is_ok());
        let shared = ws(r#"<c r="B2"><f t="shared" si="0"/><v>2</v></c>"#);
        assert!(matches!(
            replace_cell(shared.as_bytes(), "B2", "3"),
            Err(ChartEditError::FormulaCell)
        ));
    }
}
