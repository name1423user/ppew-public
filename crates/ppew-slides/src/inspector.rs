//! 右パネル（PLAN M3-T04、AC-018）の決まり: 選んだ物の種類 → 出す設定、入力の読み取り、編集の操作。
//!
//! 画面（`viewer/panel.rs`）はここで決めた中身を並べ、ここで作った `Op` を `History` に渡すだけ。
//! ウィンドウなしでテストできる。

use ppew_core::edit::{self as te, CellRange, EditError, Op, ShapeAddr};
use ppew_core::model::{
    Chart, ChartKind, Color, Dash, Direction, Emu, Fill, Line, Picture, Presentation, Shape,
    ShapeKind, Slide, Table, Transition, TransitionKind,
};
use ppew_ooxml::ChartEditError;

use crate::selection_transform::{MIN_SIZE, Selection};

/// 右パネルのフォントの候補。
pub const FONTS: [&str; 9] = [
    "游ゴシック",
    "メイリオ",
    "Noto Sans JP",
    "Arial",
    "Times New Roman",
    "BIZ UDPGothic",
    "Zen Maru Gothic",
    "Carlito",
    "Caladea",
];

/// 右パネルの色の候補（名前・色）。文字・塗り・線・セルで共用する。
pub const COLORS: [(&str, Color); 9] = [
    ("黒", Color::rgb(0x00, 0x00, 0x00)),
    ("白", Color::rgb(0xff, 0xff, 0xff)),
    ("灰", Color::rgb(0x59, 0x59, 0x59)),
    ("赤", Color::rgb(0xc0, 0x00, 0x00)),
    ("橙", Color::rgb(0xed, 0x7d, 0x31)),
    ("黄", Color::rgb(0xff, 0xc0, 0x00)),
    ("緑", Color::rgb(0x70, 0xad, 0x47)),
    ("青", Color::rgb(0x44, 0x72, 0xc4)),
    ("紺", Color::rgb(0x1f, 0x38, 0x64)),
];

/// 線を足すときの太さ（1pt）。
const DEFAULT_LINE: Emu = Emu(12_700);
/// 1cm の EMU。PowerPoint の日本語版と同じく位置とサイズは cm で出す。
pub const EMU_PER_CM: f64 = 360_000.0;

/// 右パネルの状態（SPEC 9章: 未選択・図形・文字・表・グラフ・複数選択）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelKind {
    /// 何も選んでいない: スライドの設定（背景・レイアウト）。
    Slide,
    /// 塗りか線のある図形。
    Shape(usize),
    /// 塗りも線も無い、文字の入った図形（テキストボックス）。
    Text(usize),
    Table(usize),
    Chart(usize),
    /// 画像・グループなど、位置とサイズだけ変えられる物。
    Object(usize),
    Multi,
}

pub fn panel_kind(slide: Option<&Slide>, sel: &Selection) -> PanelKind {
    let shape = |i: usize| slide.and_then(|s| s.shapes.get(i));
    match sel.shapes[..] {
        [] => PanelKind::Slide,
        [i] => match shape(i).map(|s| &s.kind) {
            Some(ShapeKind::Geometry(g)) => {
                let has_text = g.text.as_ref().is_some_and(|t| !t.paragraphs.is_empty());
                if has_text && g.fill.is_none() && g.line.is_none() {
                    PanelKind::Text(i)
                } else {
                    PanelKind::Shape(i)
                }
            }
            Some(ShapeKind::Table(_)) => PanelKind::Table(i),
            Some(ShapeKind::Chart(_)) => PanelKind::Chart(i),
            Some(_) => PanelKind::Object(i),
            None => PanelKind::Slide,
        },
        _ => PanelKind::Multi,
    }
}

/// 数値の入力欄。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    X,
    Y,
    Width,
    Height,
    /// 表の選んだ列の幅・行の高さ。
    ColumnWidth,
    RowHeight,
    /// 今のスライドの画面切り替えの長さ（秒）。図形の番号は使わない。
    TransitionDuration,
    /// 画像の代わりの文（数値でなく文字の欄）。
    AltText,
    /// グラフのデータ表の1セル（`x` は散布図の x の値）。
    Chart {
        series: usize,
        index: usize,
        x: bool,
    },
}

impl Field {
    pub const POSITION: [Field; 4] = [Field::X, Field::Y, Field::Width, Field::Height];

    pub fn label(self) -> &'static str {
        match self {
            Field::X => "横位置",
            Field::Y => "縦位置",
            Field::Width => "幅",
            Field::Height => "高さ",
            Field::ColumnWidth => "列の幅",
            Field::RowHeight => "行の高さ",
            Field::TransitionDuration => "長さ",
            Field::AltText => "代わりの文",
            Field::Chart { .. } => "値",
        }
    }
}

/// 入力された数を読む。全角の数字・記号、桁区切りのカンマ、前後の空白を許す。
pub fn parse_number(s: &str) -> Option<f64> {
    let ascii: String = s
        .trim()
        .chars()
        .filter_map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32),
            '．' => Some('.'),
            '－' | 'ー' | '−' => Some('-'),
            '＋' => Some('+'),
            ',' | '，' => None,
            c => Some(c),
        })
        .collect();
    let v: f64 = ascii.trim().parse().ok()?;
    v.is_finite().then_some(v)
}

/// EMU → cm の表示（小数2桁、末尾の0は落とす）。
pub fn format_cm(e: Emu) -> String {
    format_num((e.0 as f64 / EMU_PER_CM * 100.0).round() / 100.0)
}

/// 数の表示（整数なら小数点なし）。
pub fn format_num(v: f64) -> String {
    let s = format!("{v}");
    if s == "-0" { "0".into() } else { s }
}

fn cm_to_emu(cm: f64) -> Emu {
    Emu((cm * EMU_PER_CM).round() as i64)
}

/// 選んだ図形の欄の今の値（表示用）。
pub fn field_value(pres: &Presentation, slide: usize, shape: usize, field: Field) -> String {
    let Some(s) = pres.slides.get(slide).and_then(|sl| sl.shapes.get(shape)) else {
        return String::new();
    };
    let r = s.transform.rect;
    match field {
        Field::X => format_cm(r.x),
        Field::Y => format_cm(r.y),
        Field::Width => format_cm(r.width),
        Field::Height => format_cm(r.height),
        Field::AltText => match &s.kind {
            ShapeKind::Picture(p) => p.descr.clone(),
            _ => String::new(),
        },
        Field::ColumnWidth | Field::RowHeight | Field::TransitionDuration | Field::Chart { .. } => {
            String::new()
        }
    }
}

/// 位置とサイズの欄に `input`（cm）を入れたときの操作。同じ値なら `Ok(None)`。
pub fn position_op(
    pres: &Presentation,
    slide: usize,
    shape: usize,
    field: Field,
    input: &str,
) -> Result<Option<Op>, &'static str> {
    let cm = parse_number(input).ok_or("数値を入れてください")?;
    let s = pres
        .slides
        .get(slide)
        .and_then(|sl| sl.shapes.get(shape))
        .ok_or("図形が見つかりません")?;
    let v = cm_to_emu(cm);
    let mut t = s.transform;
    match field {
        Field::X => t.rect.x = v,
        Field::Y => t.rect.y = v,
        Field::Width | Field::Height if v.0 < MIN_SIZE => {
            return Err("0.04 cm 以上を入れてください");
        }
        Field::Width => t.rect.width = v,
        Field::Height => t.rect.height = v,
        _ => return Err("この欄には使えません"),
    }
    Ok((t != s.transform).then_some(Op::SetTransform {
        shape: ShapeAddr::top(slide, shape),
        transform: t,
    }))
}

fn geometry_op(
    pres: &Presentation,
    slide: usize,
    shape: usize,
    change: impl FnOnce(&mut ppew_core::model::Geometry),
) -> Option<Op> {
    let s = pres.slides.get(slide)?.shapes.get(shape)?;
    let ShapeKind::Geometry(g) = &s.kind else {
        return None;
    };
    let mut g2 = g.clone();
    change(&mut g2);
    (g2 != *g).then(|| Op::ReplaceShape {
        shape: ShapeAddr::top(slide, shape),
        new: Box::new(Shape {
            kind: ShapeKind::Geometry(g2),
            ..s.clone()
        }),
    })
}

/// 塗りを単色（`None` は塗りなし）にする。図形でない・変わらないなら `None`。
pub fn fill_op(pres: &Presentation, slide: usize, shape: usize, c: Option<Color>) -> Option<Op> {
    geometry_op(pres, slide, shape, |g| g.fill = c.map(Fill::Solid))
}

/// 線の色（`None` は線なし）。太さは今のまま（無ければ 1pt）。
pub fn line_op(pres: &Presentation, slide: usize, shape: usize, c: Option<Color>) -> Option<Op> {
    geometry_op(pres, slide, shape, |g| {
        g.line = c.map(|color| Line {
            color,
            width: g.line.as_ref().map_or(DEFAULT_LINE, |l| l.width),
            dash: g.line.as_ref().map_or(Dash::Solid, |l| l.dash),
        })
    })
}

/// 線種の選び（右の欄の並び順）。
pub const DASHES: [(Dash, &str); 5] = [
    (Dash::Solid, "実線"),
    (Dash::Dot, "点線"),
    (Dash::Dash, "破線"),
    (Dash::DashDot, "一点鎖線"),
    (Dash::LongDash, "長い破線"),
];

/// 線種を変える。線の無い図形・図形でない物は `None`。
pub fn dash_op(pres: &Presentation, slide: usize, shape: usize, dash: Dash) -> Option<Op> {
    geometry_op(pres, slide, shape, |g| {
        if let Some(l) = &mut g.line {
            l.dash = dash;
        }
    })
}

/// 表の「1行目を見出しにする」「1行おきに塗る」。表でない・変わらないなら `None`。
pub fn table_style_op(
    pres: &Presentation,
    slide: usize,
    shape: usize,
    first_row: bool,
    band_row: bool,
) -> Option<Op> {
    let ShapeKind::Table(t) = &pres.slides.get(slide)?.shapes.get(shape)?.kind else {
        return None;
    };
    ((t.first_row, t.band_row) != (first_row, band_row)).then(|| Op::ReplaceTable {
        shape: ShapeAddr::top(slide, shape),
        new: Box::new(Table {
            first_row,
            band_row,
            ..t.clone()
        }),
    })
}

/// 画像の代わりの文を `text` にする（空は消す）。画像でない・変わらないなら `None`。
pub fn alt_text_op(pres: &Presentation, slide: usize, shape: usize, text: &str) -> Option<Op> {
    let s = pres.slides.get(slide)?.shapes.get(shape)?;
    let ShapeKind::Picture(p) = &s.kind else {
        return None;
    };
    let descr = text.trim();
    (p.descr != descr).then(|| Op::ReplaceShape {
        shape: ShapeAddr::top(slide, shape),
        new: Box::new(Shape {
            kind: ShapeKind::Picture(Picture {
                shown: None,
                line: None,
                descr: descr.to_owned(),
                ..p.clone()
            }),
            ..s.clone()
        }),
    })
}

/// 塗りの今の単色（グラデーション・画像は `None`）。
pub fn solid(f: Option<&Fill>) -> Option<Color> {
    match f {
        Some(Fill::Solid(c)) => Some(*c),
        _ => None,
    }
}

/// 表の操作（右パネルのボタンとコマンド検索）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableAction {
    InsertRowAbove,
    InsertRowBelow,
    DeleteRows,
    InsertColumnLeft,
    InsertColumnRight,
    DeleteColumns,
    Merge,
    Split,
    /// 選んだセルの塗り（`COLORS` の番号、`None` は塗りなし）。
    Fill(Option<usize>),
}

impl TableAction {
    pub const BUTTONS: [TableAction; 8] = [
        TableAction::InsertRowAbove,
        TableAction::InsertRowBelow,
        TableAction::DeleteRows,
        TableAction::InsertColumnLeft,
        TableAction::InsertColumnRight,
        TableAction::DeleteColumns,
        TableAction::Merge,
        TableAction::Split,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TableAction::InsertRowAbove => "上に行を挿入",
            TableAction::InsertRowBelow => "下に行を挿入",
            TableAction::DeleteRows => "行を削除",
            TableAction::InsertColumnLeft => "左に列を挿入",
            TableAction::InsertColumnRight => "右に列を挿入",
            TableAction::DeleteColumns => "列を削除",
            TableAction::Merge => "セルを結合",
            TableAction::Split => "セルの結合を解除",
            TableAction::Fill(_) => "セルの塗り",
        }
    }

    /// 断られたときの文言。
    fn refusal(self) -> &'static str {
        match self {
            TableAction::DeleteRows => "表の最後の行は削除できません",
            TableAction::DeleteColumns => "表の最後の列は削除できません",
            TableAction::Merge => "選んだ範囲が別の結合と重なっているため結合できません",
            _ => "この表には使えません",
        }
    }
}

/// 範囲の (上, 左, 下, 右)（両端を含む）。
pub fn bounds(r: CellRange) -> (usize, usize, usize, usize) {
    let (a, b) = (r.first, r.last);
    (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
}

/// 表の操作を作る。複数の行・列の削除は1回分として前から順に積む（元に戻すと全部戻る）。
pub fn table_ops(
    pres: &Presentation,
    addr: &ShapeAddr,
    range: CellRange,
    action: TableAction,
) -> Result<Vec<Op>, &'static str> {
    let (r0, c0, r1, c1) = bounds(range);
    let why = |_: EditError| action.refusal();
    match action {
        TableAction::InsertRowAbove => te::insert_row_op(pres, addr, r0).map_err(why),
        TableAction::InsertRowBelow => te::insert_row_op(pres, addr, r1 + 1).map_err(why),
        TableAction::InsertColumnLeft => te::insert_column_op(pres, addr, c0).map_err(why),
        TableAction::InsertColumnRight => te::insert_column_op(pres, addr, c1 + 1).map_err(why),
        TableAction::Merge if (r0, c0) == (r1, c1) => Err("結合するセルを2つ以上選んでください"),
        TableAction::Merge => te::merge_cells_op(pres, addr, range).map_err(why),
        TableAction::Split => te::split_cell_op(pres, addr, r0, c0).map_err(why),
        TableAction::Fill(c) => {
            let fill = c.and_then(|i| COLORS.get(i)).map(|(_, c)| Fill::Solid(*c));
            te::cell_fill_op(pres, addr, range, fill).map_err(why)
        }
        TableAction::DeleteRows | TableAction::DeleteColumns => {
            // 消すたびに番号が詰まるので、写しに当てながら同じ番号を消していく。
            let mut scratch = pres.clone();
            let mut ops = Vec::new();
            let (first, n) = if action == TableAction::DeleteRows {
                (r0, r1 - r0 + 1)
            } else {
                (c0, c1 - c0 + 1)
            };
            for _ in 0..n {
                let step = if action == TableAction::DeleteRows {
                    te::delete_row_op(&scratch, addr, first)
                } else {
                    te::delete_column_op(&scratch, addr, first)
                }
                .map_err(why)?;
                let mut sink = Vec::new();
                for op in &step {
                    te::apply(&mut scratch, op.clone(), &mut sink).map_err(why)?;
                }
                ops.extend(step);
            }
            Ok(ops)
        }
    }
}

/// 選んだ範囲の左上のセルの列の幅・行の高さ（表示用）。
pub fn table_len_value(
    pres: &Presentation,
    addr: &ShapeAddr,
    range: CellRange,
    f: Field,
) -> String {
    let (r0, c0, _, _) = bounds(range);
    let Some(ShapeKind::Table(t)) = shape_at(pres, addr).map(|s| &s.kind) else {
        return String::new();
    };
    match f {
        Field::ColumnWidth => t.column_widths.get(c0).map(|w| format_cm(*w)),
        Field::RowHeight => t.rows.get(r0).map(|r| format_cm(r.height)),
        _ => None,
    }
    .unwrap_or_default()
}

/// 列の幅・行の高さの欄に `input`（cm）を入れたときの操作。
pub fn table_len_ops(
    pres: &Presentation,
    addr: &ShapeAddr,
    range: CellRange,
    f: Field,
    input: &str,
) -> Result<Vec<Op>, &'static str> {
    let cm = parse_number(input).ok_or("数値を入れてください")?;
    let v = cm_to_emu(cm);
    if v.0 < MIN_SIZE {
        return Err("0.04 cm 以上を入れてください");
    }
    let (r0, c0, _, _) = bounds(range);
    let r = match f {
        Field::ColumnWidth => te::set_column_width_op(pres, addr, c0, v),
        Field::RowHeight => te::set_row_height_op(pres, addr, r0, v),
        _ => return Err("この欄には使えません"),
    };
    r.map_err(|_| "この表には使えません")
}

fn shape_at<'a>(pres: &'a Presentation, addr: &ShapeAddr) -> Option<&'a Shape> {
    let mut path = addr.path.iter();
    let mut s = pres.slides.get(addr.slide)?.shapes.get(*path.next()?)?;
    for &i in path {
        let ShapeKind::Group { children, .. } = &s.kind else {
            return None;
        };
        s = children.get(i)?;
    }
    Some(s)
}

/// グラフの中身（読めない・未対応の種類なら `Err` に出す文言）。
pub fn chart_of<'a>(pres: &'a Presentation, addr: &ShapeAddr) -> Result<&'a Chart, &'static str> {
    const UNSUPPORTED: &str = "このグラフの種類はまだ表示できません";
    match shape_at(pres, addr).map(|s| &s.kind) {
        Some(ShapeKind::Chart(c)) => match &c.chart {
            Some(ch) if !matches!(ch.kind, ChartKind::Unsupported(_)) => Ok(ch),
            _ => Err(UNSUPPORTED),
        },
        _ => Err("グラフが見つかりません"),
    }
}

/// グラフのデータ表の1セル。
#[derive(Clone, Debug, PartialEq)]
pub struct ChartCell {
    pub field: Field,
    pub value: Option<f64>,
}

/// グラフのデータ表（行 = 項目、列 = 系列。散布図は系列ごとに x と y の2列）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartGrid {
    pub headers: Vec<String>,
    pub rows: Vec<(String, Vec<ChartCell>)>,
}

pub fn chart_grid(chart: &Chart) -> ChartGrid {
    let scatter = chart.kind == ChartKind::Scatter;
    let mut headers = Vec::new();
    for (si, s) in chart.series.iter().enumerate() {
        let name = if s.name.is_empty() {
            format!("系列{}", si + 1)
        } else {
            s.name.clone()
        };
        if scatter {
            headers.push(format!("{name} (X)"));
            headers.push(format!("{name} (Y)"));
        } else {
            headers.push(name);
        }
    }
    let n = chart
        .series
        .iter()
        .map(|s| {
            s.values
                .len()
                .max(if scatter { s.x_values.len() } else { 0 })
        })
        .max()
        .unwrap_or(0)
        .max(chart.categories.len());
    let cell = |series, index, x: bool, v: &[Option<f64>]| ChartCell {
        field: Field::Chart { series, index, x },
        value: v.get(index).copied().flatten(),
    };
    let rows = (0..n)
        .map(|i| {
            let label = chart
                .categories
                .get(i)
                .filter(|c| !c.is_empty())
                .cloned()
                .unwrap_or_else(|| format!("{}", i + 1));
            let mut cells = Vec::new();
            for (si, s) in chart.series.iter().enumerate() {
                if scatter {
                    cells.push(cell(si, i, true, &s.x_values));
                }
                cells.push(cell(si, i, false, &s.values));
            }
            (label, cells)
        })
        .collect();
    ChartGrid { headers, rows }
}

/// データ表のセルに `input` を入れたときの操作。空にする・空のセルに入れる編集は断る
/// （保存で中の Excel のセルを書き換えられないため。文言は保存側の `ChartEditError` と同じ）。
pub fn chart_value_op(
    pres: &Presentation,
    addr: &ShapeAddr,
    field: Field,
    input: &str,
) -> Result<Option<Op>, &'static str> {
    let Field::Chart { series, index, x } = field else {
        return Err("この欄には使えません");
    };
    let chart = chart_of(pres, addr)?;
    let s = chart
        .series
        .get(series)
        .ok_or(ChartEditError::SeriesNotFound.reason())?;
    let slot = if x { &s.x_values } else { &s.values };
    let current = slot
        .get(index)
        .ok_or(ChartEditError::PointNotFound.reason())?;
    let Some(current) = current else {
        return Err(ChartEditError::CellNotFound.reason());
    };
    let v = parse_number(input).ok_or(ChartEditError::InvalidValue.reason())?;
    if v == *current {
        return Ok(None);
    }
    let (shape, value) = (addr.clone(), Some(v));
    Ok(Some(if x {
        Op::SetChartXValue {
            shape,
            series,
            index,
            value,
        }
    } else {
        Op::SetChartValue {
            shape,
            series,
            index,
            value,
        }
    }))
}

/// グラフの凡例・目盛線を切り替える操作（グラフが読めないときは `None`）。
pub fn chart_options_op(
    pres: &Presentation,
    addr: &ShapeAddr,
    legend: bool,
    gridlines: bool,
) -> Option<Op> {
    let c = chart_of(pres, addr).ok()?;
    // 円グラフには目盛線が無い（書き込めず、開き直すと元に戻る）
    let gridlines = if c.kind == ChartKind::Pie {
        !c.hide_gridlines
    } else {
        gridlines
    };
    ((c.show_legend, !c.hide_gridlines) != (legend, gridlines)).then(|| Op::SetChartOptions {
        shape: addr.clone(),
        show_legend: legend,
        hide_gridlines: !gridlines,
    })
}

/// 今のスライドの画面切り替えを全スライドに使う操作（1回の元に戻すになるようまとめて適用する）。
/// 読めない種類は保存で書けないので断る。
pub fn transition_all_ops(pres: &Presentation, slide: usize) -> Result<Vec<Op>, &'static str> {
    let now = pres
        .slides
        .get(slide)
        .ok_or("スライドが見つかりません")?
        .transition
        .clone();
    if matches!(
        now.as_ref().map(|t| &t.kind),
        Some(TransitionKind::Other(_))
    ) {
        return Err("この画面切り替えはほかのスライドに使えません");
    }
    Ok((0..pres.slides.len())
        .filter_map(|i| set_transition(pres, i, now.clone()))
        .collect())
}

/// スライドの背景を単色 `c`（`None` は背景なし）にする操作。今と同じなら `None`。
pub fn background_op(pres: &Presentation, slide: usize, c: Option<Color>) -> Option<Op> {
    let fill = c.map(Fill::Solid);
    (pres.slides.get(slide)?.background != fill)
        .then_some(Op::SetSlideBackground { index: slide, fill })
}

/// スライドのレイアウトを `layout` に変える操作。今と同じ・無いレイアウトなら `None`。
pub fn layout_op(pres: &Presentation, slide: usize, layout: usize) -> Option<Op> {
    (layout < pres.layouts.len() && pres.slides.get(slide)?.layout != Some(layout)).then_some(
        Op::SetSlideLayout {
            index: slide,
            layout,
        },
    )
}

/// スライドのレイアウトの名前（.ppt などレイアウトが無いときは `None`）。
pub fn layout_name(pres: &Presentation, slide: &Slide) -> Option<String> {
    let l = pres.layouts.get(slide.layout?)?;
    Some(if l.name.is_empty() {
        "（名前なし）".into()
    } else {
        l.name.clone()
    })
}

/// 右パネルで選べる画面切り替えの種類（M6-T06、AC-037）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionChoice {
    None,
    Fade,
    Push,
    Wipe,
}

impl TransitionChoice {
    pub const ALL: [TransitionChoice; 4] = [Self::None, Self::Fade, Self::Push, Self::Wipe];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "なし",
            Self::Fade => "フェード",
            Self::Push => "プッシュ",
            Self::Wipe => "ワイプ",
        }
    }

    /// 今の切り替えがこの種類か（未対応の種類はどれにも当たらない）。
    pub fn is(self, t: Option<&Transition>) -> bool {
        matches!(
            (self, t.map(|t| &t.kind)),
            (Self::None, None)
                | (Self::Fade, Some(TransitionKind::Fade))
                | (Self::Push, Some(TransitionKind::Push(_)))
                | (Self::Wipe, Some(TransitionKind::Wipe(_)))
        )
    }
}

/// 方向のボタン（並び順）。`Direction` は動く向きなので、PowerPoint と同じく入ってくる側で呼ぶ。
pub const DIRECTIONS: [Direction; 4] = [
    Direction::Left,
    Direction::Right,
    Direction::Up,
    Direction::Down,
];

pub fn direction_label(d: Direction) -> &'static str {
    match d {
        Direction::Left => "右から",
        Direction::Right => "左から",
        Direction::Up => "下から",
        Direction::Down => "上から",
    }
}

/// 未対応の種類のときに右パネルに出す文言（SPEC 5章 第2段階のエッジケース）。
pub const TRANSITION_UNSUPPORTED: &str = "この画面切り替えはまだ再生できません（表示のみ）";
/// 長さの上限（読み込みと同じ 60 秒）。
const TRANSITION_MAX_MS: u32 = 60_000;

/// 今の切り替えの名前。未対応の種類は読んだ要素名（`p:`・`p14:` などは外す）。
pub fn transition_name(t: Option<&Transition>) -> String {
    match t.map(|t| &t.kind) {
        Some(TransitionKind::Other(name)) => match name.rsplit(':').next() {
            Some(n) if !n.is_empty() => n.to_string(),
            _ => "不明".into(),
        },
        _ => TransitionChoice::ALL
            .into_iter()
            .find(|c| c.is(t))
            .map_or("", |c| c.label())
            .to_string(),
    }
}

/// 方向を選べるときの今の方向（プッシュ・ワイプだけ）。
pub fn transition_direction(t: Option<&Transition>) -> Option<Direction> {
    match t?.kind {
        TransitionKind::Push(d) | TransitionKind::Wipe(d) => Some(d),
        _ => None,
    }
}

/// 長さの表示（秒）。切り替えが無ければ空。
pub fn transition_duration(t: Option<&Transition>) -> String {
    t.map(|t| format_num(f64::from(t.duration_ms) / 1000.0))
        .unwrap_or_default()
}

fn set_transition(pres: &Presentation, slide: usize, t: Option<Transition>) -> Option<Op> {
    (pres.slides.get(slide)?.transition != t).then_some(Op::SetTransition {
        slide,
        transition: t,
    })
}

/// 種類を変える操作。方向と長さは今のものを引き継ぐ（無ければ PowerPoint の既定）。今と同じなら `None`。
pub fn transition_op(pres: &Presentation, slide: usize, choice: TransitionChoice) -> Option<Op> {
    let now = pres.slides.get(slide)?.transition.as_ref();
    if choice.is(now) {
        return None;
    }
    let dir = transition_direction(now).unwrap_or(Direction::Left);
    let (kind, default_ms) = match choice {
        TransitionChoice::None => return set_transition(pres, slide, None),
        TransitionChoice::Fade => (TransitionKind::Fade, 700),
        TransitionChoice::Push => (TransitionKind::Push(dir), 1000),
        TransitionChoice::Wipe => (TransitionKind::Wipe(dir), 1000),
    };
    let duration_ms = now
        .map(|t| t.duration_ms)
        .filter(|&d| d > 0)
        .unwrap_or(default_ms);
    set_transition(pres, slide, Some(Transition { kind, duration_ms }))
}

/// 方向を変える操作（プッシュ・ワイプのときだけ）。
pub fn transition_direction_op(pres: &Presentation, slide: usize, d: Direction) -> Option<Op> {
    let now = pres.slides.get(slide)?.transition.clone()?;
    let kind = match now.kind {
        TransitionKind::Push(_) => TransitionKind::Push(d),
        TransitionKind::Wipe(_) => TransitionKind::Wipe(d),
        _ => return None,
    };
    set_transition(pres, slide, Some(Transition { kind, ..now }))
}

/// 長さの欄（秒）から操作を作る。今と同じなら `Ok(None)`。
pub fn transition_duration_op(
    pres: &Presentation,
    slide: usize,
    text: &str,
) -> Result<Option<Op>, &'static str> {
    let now = pres
        .slides
        .get(slide)
        .ok_or("スライドが見つかりません")?
        .transition
        .clone()
        .ok_or("画面切り替えの種類を選んでから長さを入れてください")?;
    let secs = parse_number(text).ok_or("数を入れてください")?;
    let ms = (secs * 1000.0).round();
    if !(1.0..=f64::from(TRANSITION_MAX_MS)).contains(&ms) {
        return Err("長さは 0.01〜60 秒で入れてください");
    }
    Ok(set_transition(
        pres,
        slide,
        Some(Transition {
            duration_ms: ms as u32,
            ..now
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::edit::History;
    use ppew_core::model::{
        ChartRef, ChartSeries, Geometry, Paragraph, Rect, Run, SourceRef, TableCell, TableRow,
        TextBody, Transform,
    };

    fn shape(kind: ShapeKind) -> Shape {
        Shape {
            id: 1,
            name: String::new(),
            transform: Transform {
                rect: Rect {
                    x: Emu(360_000),
                    y: Emu(720_000),
                    width: Emu(1_800_000),
                    height: Emu(900_000),
                },
                ..Transform::default()
            },
            kind,
            source: SourceRef::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }
    }

    fn text() -> TextBody {
        TextBody {
            paragraphs: vec![Paragraph {
                runs: vec![Run {
                    text: "あ".into(),
                    ..Run::default()
                }],
                ..Paragraph::default()
            }],
            ..TextBody::default()
        }
    }

    fn table(rows: usize, cols: usize) -> Table {
        Table {
            style: None,
            band_row: false,
            first_row: false,
            column_widths: vec![Emu(360_000); cols],
            column_sources: vec![None; cols],
            rows: (0..rows)
                .map(|_| TableRow {
                    height: Emu(360_000),
                    cells: (0..cols)
                        .map(|_| TableCell {
                            grid_span: 1,
                            row_span: 1,
                            ..TableCell::default()
                        })
                        .collect(),
                    source: None,
                })
                .collect(),
        }
    }

    fn chart(kind: ChartKind) -> ShapeKind {
        ShapeKind::Chart(ChartRef {
            part: "/ppt/charts/chart1.xml".into(),
            chart: Some(Chart {
                kind,
                categories: vec!["春".into(), "夏".into()],
                series: vec![ChartSeries {
                    name: "売上".into(),
                    values: vec![Some(1.0), None],
                    x_values: vec![Some(0.5), Some(1.5)],
                    color: None,
                }],
                ..Chart::default()
            }),
        })
    }

    fn pres() -> Presentation {
        let filled = Geometry {
            fill: Some(Fill::Solid(Color::WHITE)),
            text: Some(text()),
            ..Geometry::default()
        };
        let text_box = Geometry {
            text: Some(text()),
            ..Geometry::default()
        };
        Presentation {
            slide_size: (Emu(12_192_000), Emu(6_858_000)),
            slides: vec![Slide {
                shapes: vec![
                    shape(ShapeKind::Geometry(filled)),
                    shape(ShapeKind::Geometry(text_box)),
                    shape(ShapeKind::Table(table(2, 3))),
                    shape(chart(ChartKind::Bar)),
                    shape(ShapeKind::Unsupported { fallback: None }),
                    shape(chart(ChartKind::Scatter)),
                    shape(chart(ChartKind::Unsupported("c:surfaceChart".into()))),
                ],
                ..Slide::default()
            }],
            fonts_used: Vec::new(),
            layouts: Vec::new(),
            ..Presentation::default()
        }
    }

    fn sel(v: &[usize]) -> Selection {
        Selection { shapes: v.to_vec() }
    }

    /// AC-018: 種類ごとにその設定だけが出る。何も選ばないときはスライドの設定。

    #[test]
    fn inspector_panel_kind_follows_selection() {
        let p = pres();
        let k = |v: &[usize]| panel_kind(p.slides.first(), &sel(v));
        assert_eq!(k(&[]), PanelKind::Slide);
        assert_eq!(k(&[0]), PanelKind::Shape(0));
        assert_eq!(k(&[1]), PanelKind::Text(1));
        assert_eq!(k(&[2]), PanelKind::Table(2));
        assert_eq!(k(&[3]), PanelKind::Chart(3));
        assert_eq!(k(&[4]), PanelKind::Object(4));
        assert_eq!(k(&[0, 1]), PanelKind::Multi);
        assert_eq!(k(&[99]), PanelKind::Slide);
    }

    #[test]
    fn inspector_numbers_and_position() {
        assert_eq!(parse_number(" １２．５ "), Some(12.5));
        assert_eq!(parse_number("1,234"), Some(1234.0));
        assert_eq!(parse_number("－3"), Some(-3.0));
        assert_eq!(parse_number(""), None);
        assert_eq!(parse_number("abc"), None);
        assert_eq!(parse_number("inf"), None);
        assert_eq!(format_cm(Emu(1_800_000)), "5");
        assert_eq!(format_cm(Emu(1_234_567)), "3.43");
        assert_eq!(format_num(-0.0), "0");
        let p = pres();
        assert_eq!(field_value(&p, 0, 0, Field::X), "1");
        assert_eq!(field_value(&p, 0, 0, Field::Height), "2.5");
        let Ok(Some(Op::SetTransform { transform, .. })) = position_op(&p, 0, 0, Field::X, "2.5")
        else {
            panic!("位置の操作ができない");
        };
        assert_eq!(transform.rect.x, Emu(900_000));
        assert_eq!(transform.rect.width, Emu(1_800_000));
        assert_eq!(position_op(&p, 0, 0, Field::Width, "5"), Ok(None));
        assert!(position_op(&p, 0, 0, Field::Width, "0").is_err());
        assert!(position_op(&p, 0, 0, Field::Width, "0.04").is_ok());
        assert_eq!(
            position_op(&p, 0, 0, Field::Y, "x"),
            Err("数値を入れてください")
        );
        assert!(position_op(&p, 0, 99, Field::Y, "1").is_err());
    }

    #[test]
    fn inspector_fill_and_line() -> Result<(), EditError> {
        let mut p = pres();
        let red = COLORS[3].1;
        assert!(fill_op(&p, 0, 0, Some(Color::WHITE)).is_none(), "同じ色");
        assert!(fill_op(&p, 0, 2, Some(red)).is_none(), "表は図形でない");
        let mut h = History::new();
        let ops: Vec<Op> = [fill_op(&p, 0, 0, Some(red)), line_op(&p, 0, 0, Some(red))]
            .into_iter()
            .flatten()
            .collect();
        assert_eq!(ops.len(), 2);
        // 線は塗りを変えた後の図形から作り直す（同じ図形を丸ごと置き換えるので順に当てる）
        h.apply(&mut p, ops[0].clone())?;
        let line = line_op(&p, 0, 0, Some(red)).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, line)?;
        let ShapeKind::Geometry(g) = &p.slides[0].shapes[0].kind else {
            panic!("図形でない");
        };
        assert_eq!(solid(g.fill.as_ref()), Some(red));
        assert_eq!(
            g.line,
            Some(Line {
                dash: Default::default(),
                color: red,
                width: DEFAULT_LINE
            })
        );
        assert!(fill_op(&p, 0, 0, None).is_some());
        assert_eq!(solid(None), None);
        Ok(())
    }

    #[test]
    fn inspector_table_actions() -> Result<(), EditError> {
        let mut p = pres();
        let addr = ShapeAddr::top(0, 2);
        let r = |a, b| CellRange { first: a, last: b };
        let rows = |p: &Presentation| match &p.slides[0].shapes[2].kind {
            ShapeKind::Table(t) => (t.rows.len(), t.column_widths.len()),
            _ => (0, 0),
        };
        let mut h = History::new();
        let mut run = |p: &mut Presentation, a, range| -> Result<(), &'static str> {
            let ops = table_ops(p, &addr, range, a)?;
            h.apply_group(p, ops).map_err(|_| "適用できない")
        };
        run(&mut p, TableAction::InsertRowBelow, r((1, 0), (1, 0))).ok();
        assert_eq!(rows(&p), (3, 3));
        run(&mut p, TableAction::InsertColumnRight, r((0, 2), (0, 2))).ok();
        assert_eq!(rows(&p), (3, 4));
        run(&mut p, TableAction::DeleteColumns, r((0, 0), (2, 1))).ok();
        assert_eq!(rows(&p), (3, 2));
        assert_eq!(
            table_ops(&p, &addr, r((0, 0), (2, 0)), TableAction::DeleteRows),
            Err("表の最後の行は削除できません")
        );
        assert_eq!(
            table_ops(&p, &addr, r((0, 0), (0, 0)), TableAction::Merge),
            Err("結合するセルを2つ以上選んでください")
        );
        run(&mut p, TableAction::Merge, r((0, 0), (1, 1))).ok();
        let merged = |p: &Presentation| match &p.slides[0].shapes[2].kind {
            ShapeKind::Table(t) => t.rows[0].cells[0].grid_span,
            _ => 0,
        };
        assert_eq!(merged(&p), 2);
        run(&mut p, TableAction::Split, r((1, 1), (1, 1))).ok();
        assert_eq!(merged(&p), 1);
        run(&mut p, TableAction::Fill(Some(3)), r((0, 0), (0, 0))).ok();
        assert_eq!(
            table_len_value(&p, &addr, r((0, 0), (0, 0)), Field::ColumnWidth),
            "1"
        );
        let ops = table_len_ops(&p, &addr, r((0, 1), (0, 1)), Field::ColumnWidth, "2")
            .map_err(|_| EditError::WrongTarget)?;
        let mut h2 = History::new();
        h2.apply_group(&mut p, ops)?;
        assert_eq!(
            table_len_value(&p, &addr, r((0, 1), (0, 1)), Field::ColumnWidth),
            "2"
        );
        assert!(table_len_ops(&p, &addr, r((0, 0), (0, 0)), Field::RowHeight, "0").is_err());
        Ok(())
    }

    #[test]
    fn inspector_chart_grid_and_edit() -> Result<(), EditError> {
        let mut p = pres();
        let bar = ShapeAddr::top(0, 3);
        let g = chart_grid(chart_of(&p, &bar).map_err(|_| EditError::WrongTarget)?);
        assert_eq!(g.headers, ["売上"]);
        assert_eq!(g.rows.len(), 2);
        assert_eq!(g.rows[0].0, "春");
        assert_eq!(g.rows[1].1[0].value, None);
        let f = |index, x| Field::Chart {
            series: 0,
            index,
            x,
        };
        // 値を変える → 描き直しに使う資料モデルが変わる。元に戻せる。
        let op = chart_value_op(&p, &bar, f(0, false), "４２")
            .ok()
            .flatten()
            .ok_or(EditError::WrongTarget)?;
        let mut h = History::new();
        h.apply(&mut p, op)?;
        let g = chart_grid(chart_of(&p, &bar).map_err(|_| EditError::WrongTarget)?);
        assert_eq!(g.rows[0].1[0].value, Some(42.0));
        assert_eq!(chart_value_op(&p, &bar, f(0, false), "42"), Ok(None));
        // 空にする・空のセルに入れる編集は断る
        assert_eq!(
            chart_value_op(&p, &bar, f(0, false), ""),
            Err(ChartEditError::InvalidValue.reason())
        );
        assert_eq!(
            chart_value_op(&p, &bar, f(1, false), "3"),
            Err(ChartEditError::CellNotFound.reason())
        );
        assert!(chart_value_op(&p, &bar, f(5, false), "3").is_err());
        // 散布図は x の列がある
        let sc = ShapeAddr::top(0, 5);
        let g = chart_grid(chart_of(&p, &sc).map_err(|_| EditError::WrongTarget)?);
        assert_eq!(g.headers, ["売上 (X)", "売上 (Y)"]);
        assert_eq!(g.rows[1].1[0].value, Some(1.5));
        let op = chart_value_op(&p, &sc, f(1, true), "2.5");
        assert!(matches!(op, Ok(Some(Op::SetChartXValue { index: 1, .. }))));
        // 未対応のグラフ
        assert_eq!(
            chart_of(&p, &ShapeAddr::top(0, 6)).err(),
            Some("このグラフの種類はまだ表示できません")
        );
        assert!(h.undo(&mut p)?);
        Ok(())
    }

    #[test]
    fn inspector_layout_name() {
        let mut p = pres();
        assert_eq!(layout_name(&p, &p.slides[0]), None);
        p.layouts.push(ppew_core::model::LayoutInfo {
            name: "タイトルのみ".into(),
            part: String::new(),
            background: None,
            decor: Vec::new(),
            placeholders: Vec::new(),
        });
        p.slides[0].layout = Some(0);
        assert_eq!(
            layout_name(&p, &p.slides[0]).as_deref(),
            Some("タイトルのみ")
        );
    }

    #[test]
    fn inspector_background_and_layout_ops() -> Result<(), EditError> {
        let mut p = pres();
        let mut h = History::new();
        let red = COLORS[3].1;
        let op = background_op(&p, 0, Some(red));
        assert_eq!(
            op,
            Some(Op::SetSlideBackground {
                index: 0,
                fill: Some(Fill::Solid(red))
            })
        );
        h.apply(&mut p, op.ok_or(EditError::WrongTarget)?)?;
        assert_eq!(p.slides[0].background, Some(Fill::Solid(red)));
        // 同じ色・無いスライドでは操作を作らない
        assert_eq!(background_op(&p, 0, Some(red)), None);
        assert_eq!(background_op(&p, 9, None), None);
        assert!(h.undo(&mut p)?);
        assert_eq!(p.slides[0].background, None);

        assert_eq!(layout_op(&p, 0, 0), None); // レイアウトが無い
        p.layouts.push(ppew_core::model::LayoutInfo {
            name: "白紙".into(),
            part: String::new(),
            background: None,
            decor: Vec::new(),
            placeholders: Vec::new(),
        });
        let op = layout_op(&p, 0, 0).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        assert_eq!(p.slides[0].layout, Some(0));
        assert_eq!(layout_op(&p, 0, 0), None); // 今と同じ
        assert!(h.undo(&mut p)?);
        assert_eq!(p.slides[0].layout, None);
        Ok(())
    }

    /// AC-037: 種類・方向・長さ・なし。未対応の種類は名前を出し、変えるまで残す。
    #[test]
    fn transition_panel_ops() -> Result<(), EditError> {
        let mut p = pres();
        let mut h = History::new();
        let t = |p: &Presentation| p.slides[0].transition.clone();
        assert_eq!(transition_name(None), "なし");
        assert!(TransitionChoice::None.is(None));
        assert_eq!(transition_op(&p, 0, TransitionChoice::None), None);
        assert_eq!(
            transition_duration_op(&p, 0, "1").map(|_| ()),
            Err("画面切り替えの種類を選んでから長さを入れてください")
        );

        let op = transition_op(&p, 0, TransitionChoice::Fade).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        assert_eq!(
            t(&p),
            Some(Transition {
                kind: TransitionKind::Fade,
                duration_ms: 700
            })
        );
        assert_eq!(transition_name(t(&p).as_ref()), "フェード");
        assert_eq!(transition_direction(t(&p).as_ref()), None);
        // フェードには方向が無い
        assert_eq!(transition_direction_op(&p, 0, Direction::Up), None);

        // 種類を変えても長さは残る
        let op = transition_op(&p, 0, TransitionChoice::Push).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        assert_eq!(
            t(&p),
            Some(Transition {
                kind: TransitionKind::Push(Direction::Left),
                duration_ms: 700
            })
        );
        let op = transition_direction_op(&p, 0, Direction::Up).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        assert_eq!(transition_direction_op(&p, 0, Direction::Up), None);
        // 方向も残る
        let op = transition_op(&p, 0, TransitionChoice::Wipe).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        assert_eq!(
            t(&p).map(|t| t.kind),
            Some(TransitionKind::Wipe(Direction::Up))
        );
        assert_eq!(direction_label(Direction::Up), "下から");
        // ワイプの方向も変えられる
        let op = transition_direction_op(&p, 0, Direction::Right).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        assert_eq!(
            t(&p).map(|t| t.kind),
            Some(TransitionKind::Wipe(Direction::Right))
        );
        let op = transition_direction_op(&p, 0, Direction::Up).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;

        // 長さ（秒）。全角・上限ちょうど・1つ超え・0
        assert_eq!(transition_duration(t(&p).as_ref()), "0.7");
        let op = transition_duration_op(&p, 0, "１．５").map_err(|_| EditError::WrongTarget)?;
        h.apply(&mut p, op.ok_or(EditError::WrongTarget)?)?;
        assert_eq!(t(&p).map(|t| t.duration_ms), Some(1500));
        assert_eq!(transition_duration_op(&p, 0, "1.5"), Ok(None));
        assert!(transition_duration_op(&p, 0, "60").is_ok_and(|o| o.is_some()));
        assert!(transition_duration_op(&p, 0, "0.01").is_ok());
        assert!(transition_duration_op(&p, 0, "60.001").is_err());
        assert!(transition_duration_op(&p, 0, "0").is_err());
        assert!(transition_duration_op(&p, 0, "あ").is_err());

        // なし → 元に戻すで1つずつ戻る
        let op = transition_op(&p, 0, TransitionChoice::None).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        assert_eq!(t(&p), None);
        assert!(h.undo(&mut p)?);
        assert_eq!(t(&p).map(|t| t.duration_ms), Some(1500));

        // 未対応の種類: 名前を出し、どのボタンも選ばれていない。長さだけ変えても種類は残る
        p.slides[0].transition = Some(Transition {
            kind: TransitionKind::Other("p:cut".into()),
            duration_ms: 0,
        });
        assert_eq!(transition_name(t(&p).as_ref()), "cut");
        let other = |n: &str| Transition {
            kind: TransitionKind::Other(n.into()),
            duration_ms: 0,
        };
        assert_eq!(transition_name(Some(&other("p14:vortex"))), "vortex");
        assert_eq!(transition_name(Some(&other(""))), "不明");
        assert!(TransitionChoice::ALL.iter().all(|c| !c.is(t(&p).as_ref())));
        assert_eq!(transition_direction_op(&p, 0, Direction::Up), None);
        let op = transition_duration_op(&p, 0, "2").map_err(|_| EditError::WrongTarget)?;
        h.apply(&mut p, op.ok_or(EditError::WrongTarget)?)?;
        assert_eq!(
            t(&p).map(|t| t.kind),
            Some(TransitionKind::Other("p:cut".into()))
        );
        // 種類を選ぶと置き換わる（長さは引き継ぐ）
        let op = transition_op(&p, 0, TransitionChoice::Fade).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        assert_eq!(
            t(&p),
            Some(Transition {
                kind: TransitionKind::Fade,
                duration_ms: 2000
            })
        );
        // 長さ0（読み込んだ資料にあり得る）は種類の既定の長さにする
        p.slides[0].transition = Some(Transition {
            kind: TransitionKind::Fade,
            duration_ms: 0,
        });
        let op = transition_op(&p, 0, TransitionChoice::Wipe).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        assert_eq!(t(&p).map(|t| t.duration_ms), Some(1000));
        // 無いスライド
        assert_eq!(transition_op(&p, 9, TransitionChoice::Fade), None);
        Ok(())
    }

    #[test]
    fn dash_table_style_and_alt_text_ops_undo() -> Result<(), EditError> {
        let picture = ShapeKind::Picture(Picture {
            shown: None,
            line: None,
            image: ppew_core::model::Image {
                part: String::new(),
                data: std::sync::Arc::from(Vec::new()),
            },
            crop: [0; 4],
            shadow: None,
            media: None,
            descr: String::new(),
        });
        let mut p = Presentation {
            slides: vec![Slide {
                shapes: vec![
                    shape(ShapeKind::Geometry(Geometry::default())),
                    shape(ShapeKind::Table(table(2, 2))),
                    shape(picture),
                ],
                ..Slide::default()
            }],
            ..Presentation::default()
        };
        let base = p.clone();
        let mut h = History::new();
        // 線の無い図形の線種は変えない
        assert_eq!(dash_op(&p, 0, 0, Dash::Dot), None);
        let op = line_op(&p, 0, 0, Some(Color::BLACK)).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        let op = dash_op(&p, 0, 0, Dash::Dot).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        // 色を変えても線種は残る
        let op = line_op(&p, 0, 0, Some(Color::WHITE)).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        assert!(matches!(&p.slides[0].shapes[0].kind,
            ShapeKind::Geometry(g) if g.line.as_ref().is_some_and(|l| l.dash == Dash::Dot)));

        assert_eq!(table_style_op(&p, 0, 1, false, false), None);
        let op = table_style_op(&p, 0, 1, true, false).ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;

        assert_eq!(alt_text_op(&p, 0, 2, "  "), None);
        assert_eq!(alt_text_op(&p, 0, 0, "図形"), None);
        let op = alt_text_op(&p, 0, 2, " 猫 ").ok_or(EditError::WrongTarget)?;
        h.apply(&mut p, op)?;
        assert_eq!(field_value(&p, 0, 2, Field::AltText), "猫");

        while h.undo(&mut p)? {}
        assert_eq!(p, base);
        Ok(())
    }
}
