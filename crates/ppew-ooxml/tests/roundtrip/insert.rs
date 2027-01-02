//! M5-T02・M5-T03: 道具バーで足した図形・画像・表・新しいグラフの保存（AC-007・008・009）。
//!
//! 写し元の無い図形を `Op::InsertShape` で足し、保存して読み直すと資料モデルが一致すること、
//! python-pptx と openpyxl でも読めることを確かめる。

use std::process::Command;
use std::sync::Arc;

use ppew_core::edit::{History, Op, ShapeAddr};
use ppew_core::model::{
    ArrowEnd, ArrowKind, Chart, ChartKind, ChartRef, ChartSeries, Color, Dash, Emu, Fill, Geometry,
    Image, Line, Paragraph, Picture, Presentation, Rect, Run, RunProps, Shape, ShapeKind,
    SourceRef, Table, TableCell, TableRow, TextBody, Transform,
};
use ppew_core::package::Package;
use ppew_ooxml::{save_presentation_new_to_vec, save_presentation_to_vec, set_chart_value};

use super::{assert_same_model, changed_parts, open, save_reload};
use crate::common;

const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 2, 8, 2, 0,
    0, 0, 253, 212, 154, 115, 0, 0, 0, 22, 73, 68, 65, 84, 120, 156, 99, 252, 207, 192, 192, 192,
    192, 192, 196, 192, 192, 192, 192, 192, 0, 0, 13, 29, 1, 3, 106, 194, 155, 233, 0, 0, 0, 0, 73,
    69, 78, 68, 174, 66, 96, 130,
];
/// 1x1 の灰色の JPEG。
const JPEG: &[u8] = &[
    255, 216, 255, 224, 0, 16, 74, 70, 73, 70, 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 255, 219, 0, 67, 0,
    16, 11, 12, 14, 12, 10, 16, 14, 13, 14, 18, 17, 16, 19, 24, 40, 26, 24, 22, 22, 24, 49, 35, 37,
    29, 40, 58, 51, 61, 60, 57, 51, 56, 55, 64, 72, 92, 78, 64, 68, 87, 69, 55, 56, 80, 109, 81,
    87, 95, 98, 103, 104, 103, 62, 77, 113, 121, 112, 100, 120, 92, 101, 103, 99, 255, 192, 0, 11,
    8, 0, 1, 0, 1, 1, 1, 17, 0, 255, 196, 0, 31, 0, 0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0,
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 255, 196, 0, 181, 16, 0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4,
    0, 0, 1, 125, 1, 2, 3, 0, 4, 17, 5, 18, 33, 49, 65, 6, 19, 81, 97, 7, 34, 113, 20, 50, 129,
    145, 161, 8, 35, 66, 177, 193, 21, 82, 209, 240, 36, 51, 98, 114, 130, 9, 10, 22, 23, 24, 25,
    26, 37, 38, 39, 40, 41, 42, 52, 53, 54, 55, 56, 57, 58, 67, 68, 69, 70, 71, 72, 73, 74, 83, 84,
    85, 86, 87, 88, 89, 90, 99, 100, 101, 102, 103, 104, 105, 106, 115, 116, 117, 118, 119, 120,
    121, 122, 131, 132, 133, 134, 135, 136, 137, 138, 146, 147, 148, 149, 150, 151, 152, 153, 154,
    162, 163, 164, 165, 166, 167, 168, 169, 170, 178, 179, 180, 181, 182, 183, 184, 185, 186, 194,
    195, 196, 197, 198, 199, 200, 201, 202, 210, 211, 212, 213, 214, 215, 216, 217, 218, 225, 226,
    227, 228, 229, 230, 231, 232, 233, 234, 241, 242, 243, 244, 245, 246, 247, 248, 249, 250, 255,
    218, 0, 8, 1, 1, 0, 0, 63, 0, 43, 255, 217,
];

fn shape(id: u32, name: &str, y: i64, kind: ShapeKind) -> Shape {
    Shape {
        id,
        name: name.into(),
        transform: Transform {
            rect: Rect {
                x: Emu(914_400),
                y: Emu(y),
                width: Emu(2_743_200),
                height: Emu(1_371_600),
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

/// 空のフォント名は「継承」として書かない（読み直すとテーマのフォントになる）ので、名前を入れる。
fn props() -> RunProps {
    RunProps {
        latin_font: "Calibri".into(),
        east_asian_font: "Meiryo".into(),
        ..RunProps::default()
    }
}

fn text(s: &str) -> TextBody {
    TextBody {
        insets: [Emu(91_440), Emu(45_720), Emu(91_440), Emu(45_720)],
        wrap: true,
        paragraphs: vec![Paragraph {
            line_spacing: 1.0,
            runs: vec![Run {
                text: s.into(),
                props: props(),
            }],
            end_props: props(),
            ..Paragraph::default()
        }],
        ..TextBody::default()
    }
}

fn geometry(preset: &str, fill: Option<Fill>, body: Option<TextBody>) -> ShapeKind {
    ShapeKind::Geometry(Geometry {
        preset: Some(preset.into()),
        fill,
        line: Some(Line {
            dash: Default::default(),
            color: Color::rgb(0x2F, 0x52, 0x8F),
            width: Emu(12_700),
        }),
        text: body,
        ..Geometry::default()
    })
}

/// `part` は画面が付ける部品名（`/ppt/media/ppew-imageN.ext`）。空なら保存が名前を付ける。
fn picture(part: &str, data: &[u8]) -> ShapeKind {
    ShapeKind::Picture(Picture {
        shown: None,
        line: None,
        descr: String::new(),
        image: Image {
            part: part.into(),
            data: Arc::from(data),
        },
        crop: [0; 4],
        shadow: None,
        media: None,
    })
}

fn table(rows: usize, cols: usize) -> ShapeKind {
    let cell = |r: usize, c: usize| TableCell {
        text: text(&format!("{r}-{c}")),
        fill: (r == 0).then_some(Fill::Solid(Color::rgb(0x44, 0x72, 0xC4))),
        borders: [const { None }; 4],
        grid_span: 1,
        row_span: 1,
        merged: false,
        source: None,
    };
    ShapeKind::Table(Table {
        style: None,
        band_row: false,
        first_row: false,
        column_widths: vec![Emu(914_400); cols],
        column_sources: vec![None; cols],
        rows: (0..rows)
            .map(|r| TableRow {
                height: Emu(370_840),
                cells: (0..cols).map(|c| cell(r, c)).collect(),
                source: None,
            })
            .collect(),
    })
}

/// 足す図形を、今のスライドの最後に順に足す。
fn insert_all(pres: &mut Presentation, slide: usize, shapes: Vec<Shape>) {
    let mut h = History::new();
    for s in shapes {
        let n = pres.slides[slide].shapes.len();
        h.apply(
            pres,
            Op::InsertShape {
                at: ShapeAddr::top(slide, n),
                new: Box::new(s),
            },
        )
        .unwrap();
    }
}

/// 保存したファイルを python-pptx と openpyxl で開く。`script` は sys.argv[1] にファイルの場所を受け取る。
/// python3 か、どちらかのモジュールが無い環境では確かめずに飛ばす（飛ばしたことを出す）。
pub(super) fn check_with_python(test: &str, bytes: &[u8], script: &str, args: &[String]) {
    let probe = Command::new("python3")
        .args(["-I", "-c", "import pptx, openpyxl"])
        .output();
    match probe {
        Ok(o) if o.status.success() => {}
        _ => {
            return eprintln!("python-pptx・openpyxl が無いので外部ツールでの確認を飛ばします");
        }
    }
    let dir = common::temp_dir(test);
    let path = dir.join("out.pptx");
    std::fs::write(&path, bytes).unwrap();
    let out = Command::new("python3")
        .args(["-I", "-c", script])
        .arg(&path)
        .args(args)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn inserted_shapes() -> Vec<Shape> {
    vec![
        shape(
            201,
            "テキスト ボックス 1",
            0,
            ShapeKind::Geometry(Geometry {
                preset: Some("rect".into()),
                text: Some(text("新しい文字 <&>")),
                ..Geometry::default()
            }),
        ),
        shape(
            202,
            "四角形 2",
            400_000,
            geometry(
                "rect",
                Some(Fill::Solid(Color::rgb(0x44, 0x72, 0xC4))),
                None,
            ),
        ),
        shape(
            203,
            "楕円 3",
            800_000,
            geometry(
                "ellipse",
                Some(Fill::Solid(Color::rgb(0xED, 0x7D, 0x31))),
                Some(text("楕円")),
            ),
        ),
        shape(
            204,
            "右矢印 4",
            1_200_000,
            geometry(
                "rightArrow",
                Some(Fill::Solid(Color::rgb(0x70, 0xAD, 0x47))),
                None,
            ),
        ),
        shape(
            205,
            "図 5",
            1_600_000,
            picture("/ppt/media/ppew-image1.png", PNG),
        ),
        shape(
            206,
            "図 6",
            2_000_000,
            picture("/ppt/media/ppew-image2.jpeg", JPEG),
        ),
        shape(207, "図 7", 2_400_000, picture("", PNG)),
        shape(208, "表 8", 2_800_000, table(2, 3)),
    ]
}

/// テキストボックス・四角形・楕円・矢印・PNG / JPEG の画像・表を足して保存し、読み直すと一致する（M5-T02）。
#[test]
fn insert_roundtrip() {
    let (pkg, base) = open("basic.pptx");
    let mut pres = base.clone();
    let mut shapes = inserted_shapes();
    if let ShapeKind::Geometry(g) = &mut shapes[1].kind {
        // 矢印は新しく書く図形に headEnd・tailEnd として出て、読み直せる。
        let end = |kind, width| {
            Some(ArrowEnd {
                kind,
                width,
                length: 5,
            })
        };
        g.arrows = [end(ArrowKind::Oval, 2), end(ArrowKind::Open, 3)];
    }
    insert_all(&mut pres, 0, shapes);
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);

    // 画像は /ppt/media/ の新しい部品になり、中身の種類の拡張子と内容の種類が付く
    let pics: Vec<&Image> = reloaded.slides[0]
        .shapes
        .iter()
        .filter_map(|s| match &s.kind {
            ShapeKind::Picture(p) if s.id >= 200 => Some(&p.image),
            _ => None,
        })
        .collect();
    assert_eq!(pics.len(), 3);
    assert_eq!(
        pics[0].part, "/ppt/media/ppew-image1.png",
        "画面が付けた名前のまま"
    );
    assert_eq!(pics[1].part, "/ppt/media/ppew-image2.jpeg");
    assert!(pics[2].part.starts_with("/ppt/media/image") && pics[2].part.ends_with(".png"));
    assert_eq!(&*pics[1].data, JPEG);
    let ct = String::from_utf8(after.read_part("/[Content_Types].xml").unwrap()).unwrap();
    assert!(
        ct.contains("image/png") && ct.contains("image/jpeg"),
        "{ct}"
    );
    // 変わるのは足したスライドと画像・内容の種類だけ
    for p in changed_parts(&pkg, &after) {
        assert!(
            p == "/ppt/slides/slide1.xml"
                || p == "/ppt/slides/_rels/slide1.xml.rels"
                || p == "/[Content_Types].xml"
                || (p.starts_with("/ppt/media/") && !pkg.contains(&p)),
            "{p}"
        );
    }
    // もう一度同じ元から保存しても同じ形（画面は保存後も Package と base を持ち続ける。D-015）
    assert_eq!(save_presentation_to_vec(&pkg, &base, &pres).unwrap(), bytes);

    check_with_python(
        "insert_roundtrip",
        &bytes,
        r#"
import sys
from pptx import Presentation
from pptx.util import Emu
s = Presentation(sys.argv[1]).slides[0]
new = {sh.shape_id: sh for sh in s.shapes if sh.shape_id >= 200}
assert sorted(new) == list(range(201, 209)), sorted(new)
assert new[201].text_frame.text == "新しい文字 <&>"
assert new[203].auto_shape_type is not None and new[203].text_frame.text == "楕円"
assert new[205].image.content_type == "image/png" and new[205].image.size == (2, 2)
assert new[206].image.content_type == "image/jpeg" and new[206].image.size == (1, 1)
t = new[208].table
assert len(t.rows) == 2 and len(t.columns) == 3 and t.cell(1, 2).text == "1-2"
"#,
        &[],
    );
}

/// 元の画像と同じ名前で中身の違う画像は、元の部品を上書きせず新しい名前で書く。
#[test]
fn inserted_image_does_not_overwrite_same_named_part() {
    let (pkg, base) = open("basic.pptx");
    let old = pkg.read_part("/ppt/media/image1.png").unwrap();
    assert_ne!(old.len(), PNG.len());
    let mut pres = base.clone();
    let pic = shape(201, "図 1", 0, picture("/ppt/media/image1.png", PNG));
    insert_all(&mut pres, 0, vec![pic]);
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_eq!(after.read_part("/ppt/media/image1.png").unwrap(), old);
    let part = reloaded.slides[0]
        .shapes
        .iter()
        .find_map(|s| match &s.kind {
            ShapeKind::Picture(p) if s.id == 201 => Some(p.image.part.clone()),
            _ => None,
        })
        .unwrap();
    assert!(
        part != "/ppt/media/image1.png"
            && part.starts_with("/ppt/media/image")
            && part.ends_with(".png"),
        "{part}"
    );
    assert_eq!(after.read_part(&part).unwrap(), PNG);
}

fn chart_shape(id: u32, y: i64, chart: Chart) -> Shape {
    shape(
        id,
        &format!("グラフ {id}"),
        y,
        ShapeKind::Chart(ChartRef {
            part: String::new(),
            chart: Some(chart),
        }),
    )
}

fn series(name: &str, values: &[Option<f64>], color: Option<Color>) -> ChartSeries {
    ChartSeries {
        name: name.into(),
        values: values.to_vec(),
        x_values: Vec::new(),
        color,
    }
}

fn new_charts() -> Vec<Shape> {
    let cats: Vec<String> = ["1月", "2月", "3月", "4月"].map(String::from).to_vec();
    let two = vec![
        series(
            "売上",
            &[Some(4.3), Some(2.5), Some(3.5), Some(4.5)],
            Some(Color::rgb(0x44, 0x72, 0xC4)),
        ),
        series("費用 & 税", &[Some(2.4), None, Some(1.8), Some(-2.8)], None),
    ];
    let chart = |kind: ChartKind, title: Option<&str>, series: Vec<ChartSeries>, legend| Chart {
        data_labels: None,
        legend_bottom: false,
        text_pt: Some(18.0),
        hide_gridlines: false,
        categories: match kind {
            ChartKind::Scatter => Vec::new(),
            _ => cats.clone(),
        },
        kind,
        title: title.map(String::from),
        series,
        show_legend: legend,
    };
    let mut scatter = vec![series("y", &[Some(1.0), Some(4.0), Some(9.0)], None)];
    scatter[0].x_values = vec![Some(1.0), Some(2.0), Some(3.5)];
    scatter.push(ChartSeries {
        x_values: vec![Some(0.5), Some(1.5)],
        ..series("z", &[Some(2.0), Some(1e-3)], Some(Color::rgb(1, 2, 3)))
    });
    vec![
        chart_shape(
            301,
            0,
            chart(ChartKind::Bar, Some("棒 <グラフ>"), two.clone(), true),
        ),
        chart_shape(
            302,
            500_000,
            chart(ChartKind::Line, None, two.clone(), true),
        ),
        chart_shape(
            303,
            1_000_000,
            chart(ChartKind::Pie, Some("円"), two[..1].to_vec(), true),
        ),
        chart_shape(
            304,
            1_500_000,
            chart(ChartKind::Scatter, Some("散布図"), scatter, false),
        ),
        chart_shape(
            305,
            2_000_000,
            chart(ChartKind::BarHorizontal, None, two.clone(), false),
        ),
        chart_shape(
            306,
            2_500_000,
            chart(ChartKind::BarStacked, None, two, true),
        ),
    ]
}

fn charts_of(p: &Presentation, slide: usize) -> Vec<(&str, &Chart)> {
    p.slides[slide]
        .shapes
        .iter()
        .filter_map(|s| match &s.kind {
            ShapeKind::Chart(c) => Some((c.part.as_str(), c.chart.as_ref()?)),
            _ => None,
        })
        .collect()
}

/// python のリテラル（`ast.literal_eval` で読む）。
fn py(charts: &[(&str, &Chart)]) -> String {
    let num = |v: &Option<f64>| v.map_or("None".to_owned(), |v| format!("{v:?}"));
    let list =
        |vs: &[Option<f64>]| format!("[{}]", vs.iter().map(num).collect::<Vec<_>>().join(","));
    let items: Vec<String> = charts
        .iter()
        .map(|(_, c)| {
            let kind = match c.kind {
                ChartKind::Bar => "COLUMN_CLUSTERED",
                ChartKind::BarHorizontal => "BAR_CLUSTERED",
                ChartKind::BarStacked => "COLUMN_STACKED",
                ChartKind::Line => "LINE",
                ChartKind::Pie => "PIE",
                ChartKind::Scatter => "XY_SCATTER",
                ChartKind::Area | ChartKind::Unsupported(_) => "?",
            };
            let series: Vec<String> = c
                .series
                .iter()
                .map(|s| format!("({:?},{},{})", s.name, list(&s.values), list(&s.x_values)))
                .collect();
            format!(
                "({kind:?},{:?},{:?},[{}])",
                c.title.clone().unwrap_or_default(),
                c.categories,
                series.join(",")
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

const CHART_SCRIPT: &str = r#"
import ast, io, sys
from pptx import Presentation
import openpyxl
want = ast.literal_eval(sys.argv[2])
got = [sh.chart for sh in Presentation(sys.argv[1]).slides[0].shapes if sh.has_chart]
assert len(got) == len(want), (len(got), len(want))
for ch, (kind, title, cats, series) in zip(got, want):
    assert ch.chart_type.name.startswith(kind), (ch.chart_type.name, kind)
    assert ch.has_title == bool(title)
    if title:
        assert ch.chart_title.text_frame.text == title
    plot = ch.plots[0]
    if kind != "XY_SCATTER":
        assert list(plot.categories) == cats, (list(plot.categories), cats)
    assert [s.name for s in plot.series] == [s[0] for s in series]
    for s, (_, vals, _) in zip(plot.series, series):
        assert list(s.values) == vals, (list(s.values), vals)
    # 中の Excel: 系列名・分類・値（散布図は x も）がセルにある
    wb = openpyxl.load_workbook(io.BytesIO(ch.part.chart_workbook.xlsx_part.blob))
    cells = [v for row in wb.active.iter_rows(values_only=True) for v in row if v is not None]
    for name, vals, xs in series:
        assert name in cells, (name, cells)
        for v in vals + xs:
            assert v is None or v in cells, (v, cells)
    for c in cats:
        assert c in cells, (c, cells)
"#;

/// 棒・折れ線・円・散布図（と横棒・積み上げ）の新しいグラフを保存し、読み直すと同じ値になる（M5-T03・AC-009）。
#[test]
fn new_chart_roundtrip() {
    let (pkg, base) = open("basic.pptx");
    let mut pres = base.clone();
    insert_all(&mut pres, 0, new_charts());
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    let (after, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);

    let charts = charts_of(&reloaded, 0);
    assert_eq!(charts.len(), 6);
    let mut parts: Vec<&str> = charts.iter().map(|(p, _)| *p).collect();
    parts.sort_unstable();
    parts.dedup();
    assert_eq!(parts.len(), 6, "グラフごとに別の部品");
    let embeds: Vec<&str> = after
        .part_names()
        .filter(|p| p.starts_with("/ppt/embeddings/") && p.ends_with(".xlsx"))
        .collect();
    assert_eq!(embeds.len(), 6, "{embeds:?}");
    let ct = String::from_utf8(after.read_part("/[Content_Types].xml").unwrap()).unwrap();
    assert!(ct.contains("drawingml.chart+xml") && ct.contains("spreadsheetml.sheet"));
    // 元の部品は変わらない
    for p in changed_parts(&pkg, &after) {
        assert!(
            !pkg.contains(&p) || p.contains("slide1.xml") || p == "/[Content_Types].xml",
            "{p}"
        );
    }

    // 読み直したグラフは、既存のグラフと同じ仕組み（キャッシュ値と中の Excel）で値を変えられる
    edit_new_chart(&after, charts[0].0);

    check_with_python("new_chart_roundtrip", &bytes, CHART_SCRIPT, &[py(&charts)]);
}

fn edit_new_chart(pkg: &Package, part: &str) {
    let mut changes = Default::default();
    set_chart_value(pkg, &mut changes, part, 1, 2, 7.25).unwrap();
    let mut changes: Vec<(String, Vec<u8>)> = changes.into_iter().collect();
    changes.sort();
    assert_eq!(changes.len(), 2, "グラフの XML と中の Excel");
    assert!(String::from_utf8_lossy(&changes[0].1).contains("<c:v>7.25</c:v>"));
}

/// .ppt から開いた資料の書き出しでも、読めたグラフは新しいグラフとして書く（M4-T02 の省略を減らす）。
#[test]
fn new_charts_in_exported_presentation() {
    let (_, mut pres) = open("basic.pptx");
    insert_all(&mut pres, 0, new_charts());
    let (bytes, omitted) = save_presentation_new_to_vec(&pres).unwrap();
    assert_eq!(omitted, 0);
    let back = ppew_ooxml::load_presentation(
        &ppew_core::package::open_package_bytes(bytes, &Default::default()).unwrap(),
    )
    .unwrap();
    let want: Vec<&Chart> = charts_of(&pres, 0).into_iter().map(|(_, c)| c).collect();
    let got: Vec<&Chart> = charts_of(&back, 0).into_iter().map(|(_, c)| c).collect();
    assert_eq!(got, want);
}

/// 線種・表の見出しと縞・画像の代わりの文は、保存して開き直すと残り、直せて、元に戻せる。
#[test]
fn dash_table_style_and_alt_text_roundtrip() {
    let (pkg, base) = open("basic.pptx");
    let mut pres = base.clone();
    let shapes = vec![
        shape(201, "四角形 1", 0, geometry("rect", None, None)),
        shape(202, "図 2", 400_000, picture("", PNG)),
        shape(203, "表 3", 800_000, table(2, 2)),
    ];
    insert_all(&mut pres, 0, shapes);
    let first = save_presentation_to_vec(&pkg, &base, &pres).unwrap();

    let pkg = ppew_core::package::open_package_bytes(first, &Default::default()).unwrap();
    let base = ppew_ooxml::load_presentation(&pkg).unwrap();
    let start = base.slides[0].shapes.len() - 3;
    let edit = |p: &Presentation, dash: Dash, on: bool, descr: &str| {
        let ops: Vec<Op> = (start..start + 3)
            .map(|i| {
                let mut s = p.slides[0].shapes[i].clone();
                let at = ShapeAddr::top(0, i);
                match &mut s.kind {
                    ShapeKind::Geometry(g) => g.line.as_mut().unwrap().dash = dash,
                    ShapeKind::Picture(pic) => pic.descr = descr.into(),
                    ShapeKind::Table(t) => (t.first_row, t.band_row) = (on, on),
                    _ => unreachable!(),
                }
                Op::ReplaceShape {
                    shape: at,
                    new: Box::new(s),
                }
            })
            .collect();
        ops
    };
    let mut pres = base.clone();
    let mut h = History::new();
    h.apply_group(&mut pres, edit(&base, Dash::DashDot, true, "猫 <&> の写真"))
        .unwrap();
    let edited = pres.clone();
    h.undo(&mut pres).unwrap();
    assert_eq!(pres, base);
    h.redo(&mut pres).unwrap();
    assert_eq!(pres, edited);
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    let (_, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
    check_with_python(
        "dash_table_style_and_alt_text",
        &bytes,
        r#"
import sys
from pptx import Presentation
s = {sh.shape_id: sh for sh in Presentation(sys.argv[1]).slides[0].shapes}
assert str(s[201].line.dash_style).startswith("DASH_DOT"), s[201].line.dash_style
assert s[202]._element.nvPicPr.cNvPr.get("descr") == "猫 <&> の写真"
assert s[203].table.first_row and s[203].table.horz_banding
"#,
        &[],
    );

    // 戻す（実線・なし・空）も保存に出る
    let pkg = ppew_core::package::open_package_bytes(bytes, &Default::default()).unwrap();
    let base = ppew_ooxml::load_presentation(&pkg).unwrap();
    let mut pres = base.clone();
    History::new()
        .apply_group(&mut pres, edit(&base, Dash::Solid, false, ""))
        .unwrap();
    let (_, reloaded) = save_reload(&pkg, &base, &pres);
    assert_same_model(&pres, &reloaded);
}
