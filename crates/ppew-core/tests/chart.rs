//! グラフの描画（ppew_core::chart、M1-T06）のテスト。同梱フォントだけを使う。
#![allow(clippy::disallowed_methods)]

mod common;
use common::{check_snapshot, summarize};
use ppew_core::chart::chart_display_list;
use ppew_core::display_list::{DisplayItem, DisplayList, PathEl, Size};
use ppew_core::layout::{FontSystem, layout_slide};
use ppew_core::model::*;

const SLIDE: (Emu, Emu) = (Emu(12_192_000), Emu(6_858_000));

fn series(name: &str, values: &[f64]) -> ChartSeries {
    ChartSeries {
        name: name.into(),
        values: values.iter().map(|v| Some(*v)).collect(),
        ..ChartSeries::default()
    }
}

fn render(chart: Option<Chart>) -> DisplayList {
    render_sized(chart, Emu(6_096_000), Emu(4_064_000))
}

fn render_sized(chart: Option<Chart>, width: Emu, height: Emu) -> DisplayList {
    let shape = Shape {
        id: 1,
        name: String::new(),
        transform: Transform {
            rect: Rect {
                x: Emu(914_400),
                y: Emu(914_400),
                width,
                height,
            },
            ..Transform::default()
        },
        kind: ShapeKind::Chart(ChartRef {
            part: "ppt/charts/chart1.xml".into(),
            chart,
        }),
        source: SourceRef::default(),
        inherited: false,
        hyperlink: None,
        placeholder: None,
    };
    let slide = Slide {
        shapes: vec![shape],
        ..Slide::default()
    };
    layout_slide(&slide, SLIDE, &mut FontSystem::bundled_only())
}

fn fills(list: &DisplayList) -> usize {
    list.items
        .iter()
        .filter(|i| matches!(i, DisplayItem::Fill { .. }))
        .count()
}

fn glyphs(list: &DisplayList) -> usize {
    list.items
        .iter()
        .filter(|i| matches!(i, DisplayItem::Glyphs { .. }))
        .count()
}

fn sample(kind: ChartKind, legend: bool) -> Chart {
    Chart {
        data_labels: None,
        legend_bottom: true,
        text_pt: None,
        hide_gridlines: false,
        kind,
        title: Some("売上".into()),
        categories: vec!["A".into(), "B".into(), "C".into()],
        series: vec![
            series("2024", &[1.0, 2.0, 3.0]),
            series("2025", &[2.5, -1.0, 4.0]),
        ],
        show_legend: legend,
    }
}

#[test]
fn bar_two_series_three_categories_has_six_fills() {
    let list = render(Some(sample(ChartKind::Bar, false)));
    assert_eq!(fills(&list), 6);
    assert!(glyphs(&list) > 3, "タイトル・目盛り・分類名の文字がある");
}

#[test]
fn legend_adds_a_square_per_series() {
    let list = render(Some(sample(ChartKind::Bar, true)));
    assert_eq!(fills(&list), 8);
}

#[test]
fn stacked_and_horizontal_draw_bars() {
    for kind in [ChartKind::BarStacked, ChartKind::BarHorizontal] {
        assert_eq!(fills(&render(Some(sample(kind, false)))), 6);
    }
}

#[test]
fn bars_use_series_color_or_office_default() {
    let mut chart = sample(ChartKind::Bar, false);
    chart.series[1].color = Some(Color::rgb(1, 2, 3));
    let list = render(Some(chart));
    let colors: Vec<_> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Fill {
                paint: ppew_core::display_list::Paint::Solid(c),
                ..
            } => Some(*c),
            _ => None,
        })
        .collect();
    assert!(colors.contains(&Color::rgb(0x44, 0x72, 0xC4)));
    assert!(colors.contains(&Color::rgb(1, 2, 3)));
}

#[test]
fn empty_charts_do_not_panic() {
    let cases = [
        Chart::default(),
        Chart {
            kind: ChartKind::BarStacked,
            categories: vec!["A".into()],
            show_legend: true,
            legend_bottom: true,
            ..Chart::default()
        },
        Chart {
            kind: ChartKind::BarHorizontal,
            series: vec![series("s", &[0.0, 0.0]), ChartSeries::default()],
            show_legend: true,
            legend_bottom: true,
            ..Chart::default()
        },
        Chart {
            series: vec![ChartSeries {
                values: vec![None, Some(f64::NAN), Some(f64::INFINITY)],
                ..ChartSeries::default()
            }],
            ..Chart::default()
        },
    ];
    for c in cases {
        render(Some(c));
    }
}

#[test]
fn unsupported_or_unread_chart_is_a_frame_with_message() {
    for chart in [
        None,
        Some(sample(ChartKind::Unsupported("c:radarChart".into()), true)),
    ] {
        let list = render(chart);
        assert_eq!(fills(&list), 0);
        let text: String = list
            .items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::Glyphs { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, ppew_core::layout::UNSUPPORTED_CHART);
        let strokes = list
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Stroke { .. }))
            .count();
        assert_eq!(strokes, 1);
    }
}

// ---------- スナップショット（目盛り・棒・文字の位置を数値で固定する） ----------

fn snap_all(name: &str, charts: Vec<(Chart, Emu, Emu)>) {
    let out: String = charts
        .into_iter()
        .map(|(c, w, h)| summarize(&render_sized(Some(c), w, h)))
        .collect::<Vec<_>>()
        .join("----\n");
    check_snapshot(name, &out);
}

/// 縦棒（タイトル・凡例あり／なし）と、系列名に全角を含む凡例。
#[test]
fn snapshot_bar_vertical() {
    let (w, h) = (Emu(6_096_000), Emu(4_064_000));
    let mut no_title = sample(ChartKind::Bar, false);
    no_title.title = Some(String::new());
    let mut wide = sample(ChartKind::Bar, true);
    wide.series[0].name = "前年度".into();
    wide.series.push(series("ccc", &[0.5, 1.5, 0.25]));
    snap_all(
        "chart_bar_vertical",
        vec![
            (sample(ChartKind::Bar, true), w, h),
            (no_title, w, h),
            (wide, w, h),
        ],
    );
}

/// 横棒（広い枠では分類名の幅が上限 90pt、狭い枠では幅の 1/4）。
#[test]
fn snapshot_bar_horizontal() {
    snap_all(
        "chart_bar_horizontal",
        vec![
            (
                sample(ChartKind::BarHorizontal, true),
                Emu(6_096_000),
                Emu(4_064_000),
            ),
            (
                sample(ChartKind::BarHorizontal, false),
                Emu(3_048_000),
                Emu(2_540_000),
            ),
        ],
    );
}

/// 積み上げ（正の和・負の和を分けて積む）。
#[test]
fn snapshot_bar_stacked() {
    let mut c = sample(ChartKind::BarStacked, true);
    c.series.push(series("2026", &[-0.5, -2.0, 1.0]));
    snap_all(
        "chart_bar_stacked",
        vec![(c, Emu(6_096_000), Emu(4_064_000))],
    );
}

/// 高さが足りず描く場所が無いときは、横幅があっても棒・目盛りを描かない。
#[test]
fn too_flat_chart_draws_no_bars() {
    let list = render_sized(
        Some(sample(ChartKind::Bar, false)),
        Emu(6_096_000),
        Emu(381_000),
    );
    assert_eq!(fills(&list), 0);
}

// ---------- 折れ線・円・散布図・面（SH-M4-1d） ----------

fn with_gaps(kind: ChartKind) -> Chart {
    let mut c = sample(kind, true);
    c.categories.push("D".into());
    c.series[0].values = vec![Some(1.0), None, Some(3.0), Some(2.0)];
    c.series[1].values = vec![Some(2.5), Some(-1.0), Some(4.0), None];
    c
}

/// 折れ線: 欠けた値で線が切れ、点が1つだけの区間（系列1の最初）は描かない。
#[test]
fn line_breaks_at_missing_values() {
    let list = render(Some(with_gaps(ChartKind::Line)));
    let lines: Vec<usize> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Stroke { path, width, .. } if *width > 2.0 => Some(path.0.len()),
            _ => None,
        })
        .collect();
    assert_eq!(lines, vec![2, 3]);
}

/// 円: 0 以下・欠けた値を除き、扇形の角度の合計は1周。凡例は分類ごと。
#[test]
fn pie_skips_non_positive_values() {
    let mut c = sample(ChartKind::Pie, true);
    c.categories.push("D".into());
    c.series[0].values = vec![Some(1.0), Some(-2.0), Some(0.0), Some(3.0)];
    let list = render(Some(c));
    // 凡例の四角4つ＋扇形2つ
    assert_eq!(fills(&list), 6);
}

#[test]
fn pie_single_value_is_full_circle() {
    let c = Chart {
        kind: ChartKind::Pie,
        series: vec![series("s", &[5.0])],
        ..Chart::default()
    };
    let list = chart_display_list(
        &c,
        Size {
            width: 200.0,
            height: 200.0,
        },
        &mut FontSystem::bundled_only(),
    );
    let Some(list) = list else {
        panic!("円は描ける")
    };
    let Some(DisplayItem::Fill { path, .. }) = list.items.first() else {
        panic!("扇形がある")
    };
    let cubics = path
        .0
        .iter()
        .filter(|e| matches!(e, PathEl::CubicTo(..)))
        .count();
    assert_eq!(cubics, 4);
}

/// 入口は Slides の経路と同じ命令を返す（スライドでは図形の変換の内側）。
#[test]
fn public_entry_matches_slide_output() {
    for kind in [
        ChartKind::Bar,
        ChartKind::Line,
        ChartKind::Pie,
        ChartKind::Scatter,
        ChartKind::Area,
    ] {
        let c = with_gaps(kind);
        let slide = render(Some(c.clone()));
        let size = Size {
            width: 480.0,
            height: 320.0,
        };
        let Some(own) = chart_display_list(&c, size, &mut FontSystem::bundled_only()) else {
            panic!("描ける種類")
        };
        assert_eq!(own.size, size);
        let inner = &slide.items[1..slide.items.len() - 1];
        assert_eq!(own.items.as_slice(), inner);
    }
    let unsupported = Chart {
        kind: ChartKind::Unsupported("c:radarChart".into()),
        ..Chart::default()
    };
    assert!(
        chart_display_list(
            &unsupported,
            Size {
                width: 100.0,
                height: 100.0
            },
            &mut FontSystem::bundled_only()
        )
        .is_none()
    );
}

#[test]
fn new_kinds_do_not_panic_on_odd_data() {
    let odd = [
        vec![],
        vec![ChartSeries::default()],
        vec![ChartSeries {
            values: vec![None, None],
            ..ChartSeries::default()
        }],
        vec![series("one", &[7.0])],
        vec![series("neg", &[-1.0, -2.0])],
        vec![ChartSeries {
            values: vec![
                Some(f64::NAN),
                Some(f64::INFINITY),
                Some(1.0),
                Some(f64::MAX),
                Some(f64::MAX),
            ],
            x_values: vec![Some(1.0), None],
            ..ChartSeries::default()
        }],
    ];
    for kind in [
        ChartKind::Line,
        ChartKind::Pie,
        ChartKind::Scatter,
        ChartKind::Area,
    ] {
        for s in &odd {
            for (w, h) in [(Emu(6_096_000), Emu(4_064_000)), (Emu(12_700), Emu(12_700))] {
                let c = Chart {
                    kind: kind.clone(),
                    title: Some("t".into()),
                    series: s.clone(),
                    show_legend: true,
                    ..Chart::default()
                };
                render_sized(Some(c), w, h);
            }
        }
    }
}

#[test]
fn snapshot_line() {
    snap_all(
        "chart_line",
        vec![(with_gaps(ChartKind::Line), Emu(6_096_000), Emu(4_064_000))],
    );
}

#[test]
fn snapshot_area() {
    snap_all(
        "chart_area",
        vec![(with_gaps(ChartKind::Area), Emu(6_096_000), Emu(4_064_000))],
    );
}

/// 散布図: x の指定あり（欠けた x の点は描かない）と、x 無し（1, 2, 3…）。
#[test]
fn snapshot_scatter() {
    let mut c = sample(ChartKind::Scatter, true);
    c.categories.clear();
    c.series[0].x_values = vec![Some(0.5), None, Some(2.5)];
    snap_all("chart_scatter", vec![(c, Emu(6_096_000), Emu(4_064_000))]);
}

/// 円: 負の値・0 を除く。横長の枠では高さに合わせた円。
#[test]
fn snapshot_pie() {
    let mut c = sample(ChartKind::Pie, true);
    c.categories.push("D".into());
    c.series[0].values = vec![Some(1.0), Some(-2.0), Some(0.0), Some(3.0)];
    snap_all(
        "chart_pie",
        vec![
            (c, Emu(6_096_000), Emu(4_064_000)),
            (
                sample(ChartKind::Pie, false),
                Emu(3_048_000),
                Emu(2_540_000),
            ),
        ],
    );
}
