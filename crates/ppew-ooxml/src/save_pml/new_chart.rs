//! 新しいグラフ（M5-T03・AC-009）: 写し元の無いグラフを、資料モデルの値からグラフの部品
//! `chartN.xml`・中の Excel（`embeddings/*.xlsx`）・関係・内容の種類として書く。
//!
//! グラフの XML の参照式（`Sheet1!$B$2:$B$5`）と Excel のセルは、既存のグラフと同じ形にそろえるので、
//! 読み直した後は `chart.rs` の値の書き換え（キャッシュ値と中の Excel の両方）でそのまま編集できる。
//! 全セル（空の値も空のセル要素）を書くのは、空のセルへの書き込みが未対応のため。

use std::io::{Cursor, Write};

use ppew_core::model::{Chart, ChartKind, ChartSeries};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::{NS_A, NS_R, NS_RELS, PROLOG, Rel, Writer};
use crate::SaveError;
use crate::chart::{column_name, format_number};
use crate::raw::{El, escape};

const NS_C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const REL_CHART: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart";
const CT_CHART: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
const CT_XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const SHEET: &str = "Sheet1";
/// 軸の番号（PowerPoint が付けるのと同じく任意の数。グラフの中で一意なら良い）。
const AX1: u32 = 500_000_001;
const AX2: u32 = 500_000_002;

impl Writer<'_> {
    /// 新しいグラフの部品・中の Excel・その関係と内容の種類を足し、グラフの部品名を返す。
    pub(crate) fn new_chart(&mut self, chart: &Chart) -> Result<String, SaveError> {
        if matches!(chart.kind, ChartKind::Area | ChartKind::Unsupported(_)) {
            return Err(SaveError::Unsupported(
                "この種類のグラフはまだ新しく作って保存できません",
            ));
        }
        let all = chart
            .series
            .iter()
            .flat_map(|s| s.values.iter().chain(&s.x_values));
        if all.flatten().any(|v| !v.is_finite()) {
            return Err(SaveError::Unsupported("グラフに数でない値があります"));
        }
        let name = self.new_part_name("/ppt/charts/", "chart", ".xml");
        let book = self.new_part_name("/ppt/embeddings/", "Microsoft_Excel_Worksheet", ".xlsx");
        self.add_part(&book, workbook(chart)?, Some(CT_XLSX))?;
        let rel = Rel {
            ty: format!("{REL_BASE}/package"),
            target: super::relative(&name, &book),
            external: false,
        };
        let rid = self.add_rel(&name, &rel)?;
        self.add_part(&name, chart_xml(chart, &rid).into_bytes(), Some(CT_CHART))?;
        Ok(name)
    }
}

/// スライドに置くグラフの枠（`p:graphicFrame`）。位置は呼び出し側が書く。
pub(crate) fn chart_frame(c_nv: El, nv_pr: El, rid: &str) -> El {
    El::new("p:graphicFrame")
        .child_el(
            El::new("p:nvGraphicFramePr")
                .child_el(c_nv)
                .child_el(El::new("p:cNvGraphicFramePr"))
                .child_el(nv_pr),
        )
        .child_el(
            El::new("a:graphic").child_el(
                El::new("a:graphicData")
                    .with("uri", NS_C)
                    .child_el(El::new("c:chart").with("xmlns:c", NS_C).with("r:id", rid)),
            ),
        )
}

/// 系列 `i` の値の列（散布図は x と y の2列ずつ、他は A 列が分類で B 列から1列ずつ）。1 始まり。
fn columns(scatter: bool, i: usize) -> (u32, u32) {
    let i = u32::try_from(i).unwrap_or(u32::MAX / 4);
    match scatter {
        true => (2 * i + 1, 2 * i + 2),
        false => (1, i + 2),
    }
}

/// 列 `col` の 2 行目から `n` 個の範囲の参照式（`n` が 0 でも1セルを指す）。
fn range(col: u32, n: usize) -> String {
    let c = column_name(col);
    format!("{SHEET}!${c}$2:${c}${}", n.max(1) + 1)
}

fn num_ref(col: u32, values: &[Option<f64>]) -> String {
    let mut s = format!(
        "<c:numRef><c:f>{}</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"{}\"/>",
        range(col, values.len()),
        values.len()
    );
    for (i, v) in values.iter().enumerate() {
        if let Some(v) = v {
            s += &format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", format_number(*v));
        }
    }
    s + "</c:numCache></c:numRef>"
}

fn str_ref(f: &str, items: &[String]) -> String {
    let mut s = format!(
        "<c:strRef><c:f>{f}</c:f><c:strCache><c:ptCount val=\"{}\"/>",
        items.len()
    );
    for (i, v) in items.iter().enumerate() {
        s += &format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", escape(v));
    }
    s + "</c:strCache></c:strRef>"
}

fn series_xml(chart: &Chart, i: usize, s: &ChartSeries) -> String {
    let scatter = chart.kind == ChartKind::Scatter;
    let (xcol, ycol) = columns(scatter, i);
    let header = format!("{SHEET}!${}$1", column_name(ycol));
    let mut x = format!(
        "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx>{}</c:tx>",
        str_ref(&header, std::slice::from_ref(&s.name))
    );
    if let Some(c) = s.color {
        let fill = format!(
            "<a:solidFill><a:srgbClr val=\"{:02X}{:02X}{:02X}\"/></a:solidFill>",
            c.r, c.g, c.b
        );
        x += &match chart.kind {
            ChartKind::Line | ChartKind::Scatter => {
                format!("<c:spPr>{fill}<a:ln w=\"28575\">{fill}</a:ln></c:spPr>")
            }
            _ => format!("<c:spPr>{fill}</c:spPr>"),
        };
    }
    match chart.kind {
        ChartKind::Scatter => {
            x += &format!(
                "<c:marker><c:symbol val=\"circle\"/></c:marker><c:xVal>{}</c:xVal><c:yVal>{}</c:yVal><c:smooth val=\"0\"/>",
                num_ref(xcol, &s.x_values),
                num_ref(ycol, &s.values)
            );
        }
        _ => {
            if matches!(
                chart.kind,
                ChartKind::Bar | ChartKind::BarHorizontal | ChartKind::BarStacked
            ) {
                x += "<c:invertIfNegative val=\"0\"/>";
            }
            if chart.kind == ChartKind::Line {
                x += "<c:marker><c:symbol val=\"none\"/></c:marker>";
            }
            if !chart.categories.is_empty() {
                let f = range(1, chart.categories.len());
                x += &format!("<c:cat>{}</c:cat>", str_ref(&f, &chart.categories));
            }
            x += &format!("<c:val>{}</c:val>", num_ref(ycol, &s.values));
            if chart.kind == ChartKind::Line {
                x += "<c:smooth val=\"0\"/>";
            }
        }
    }
    x + "</c:ser>"
}

fn axes(kind: &ChartKind, grid: bool) -> String {
    let ax = |name: &str, id: u32, cross: u32, pos: &str, extra: &str| {
        format!(
            "<c:{name}><c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling>\
<c:delete val=\"0\"/><c:axPos val=\"{pos}\"/>{}<c:numFmt formatCode=\"General\" sourceLinked=\"1\"/>\
<c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/>\
<c:crossAx val=\"{cross}\"/><c:crosses val=\"autoZero\"/>{extra}</c:{name}>",
            // 値の軸（2本目）だけに目盛線を引く
            if grid && id == AX2 {
                "<c:majorGridlines/>"
            } else {
                ""
            }
        )
    };
    let cat_extra = "<c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/>";
    let between = |b: &str| format!("<c:crossBetween val=\"{b}\"/>");
    match kind {
        ChartKind::Pie | ChartKind::Area | ChartKind::Unsupported(_) => String::new(),
        ChartKind::Scatter => {
            ax("valAx", AX1, AX2, "b", &between("midCat"))
                + &ax("valAx", AX2, AX1, "l", &between("midCat"))
        }
        ChartKind::BarHorizontal => {
            ax("catAx", AX1, AX2, "l", cat_extra) + &ax("valAx", AX2, AX1, "b", &between("between"))
        }
        _ => {
            ax("catAx", AX1, AX2, "b", cat_extra) + &ax("valAx", AX2, AX1, "l", &between("between"))
        }
    }
}

/// グラフの部品の XML。
fn chart_xml(chart: &Chart, rid: &str) -> String {
    let series: String = chart
        .series
        .iter()
        .enumerate()
        .map(|(i, s)| series_xml(chart, i, s))
        .collect();
    let ids = format!("<c:axId val=\"{AX1}\"/><c:axId val=\"{AX2}\"/>");
    let group = match chart.kind {
        ChartKind::Bar | ChartKind::BarHorizontal | ChartKind::BarStacked => {
            let dir = if chart.kind == ChartKind::BarHorizontal {
                "bar"
            } else {
                "col"
            };
            let (grouping, overlap) = match chart.kind {
                ChartKind::BarStacked => ("stacked", "<c:overlap val=\"100\"/>"),
                _ => ("clustered", ""),
            };
            format!(
                "<c:barChart><c:barDir val=\"{dir}\"/><c:grouping val=\"{grouping}\"/><c:varyColors val=\"0\"/>\
{series}<c:gapWidth val=\"150\"/>{overlap}{ids}</c:barChart>"
            )
        }
        ChartKind::Line => format!(
            "<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{series}\
<c:marker val=\"1\"/>{ids}</c:lineChart>"
        ),
        ChartKind::Pie => format!(
            "<c:pieChart><c:varyColors val=\"1\"/>{series}<c:firstSliceAng val=\"0\"/></c:pieChart>"
        ),
        // 面は new_chart が断るのでここへ来ない
        ChartKind::Scatter | ChartKind::Area | ChartKind::Unsupported(_) => format!(
            "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/><c:varyColors val=\"0\"/>{series}{ids}</c:scatterChart>"
        ),
    };
    let title = match chart.title.as_deref().filter(|t| !t.is_empty()) {
        Some(t) => {
            let paras: String = t
                .split('\n')
                .map(|p| format!("<a:p><a:r><a:t>{}</a:t></a:r></a:p>", escape(p)))
                .collect();
            format!(
                "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/>{paras}</c:rich></c:tx>\
<c:overlay val=\"0\"/></c:title><c:autoTitleDeleted val=\"0\"/>"
            )
        }
        // 系列が1つだとタイトルが無くても系列名を出すので、消したことを書く
        None => "<c:autoTitleDeleted val=\"1\"/>".to_owned(),
    };
    let legend = match chart.show_legend {
        true => "<c:legend><c:legendPos val=\"r\"/><c:overlay val=\"0\"/></c:legend>",
        false => "",
    };
    let xml = format!(
        "<c:chartSpace xmlns:c=\"{NS_C}\" xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\">\
<c:date1904 val=\"0\"/><c:roundedCorners val=\"0\"/><c:chart>{title}<c:plotArea><c:layout/>{group}{}</c:plotArea>\
{legend}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart>\
<c:externalData r:id=\"{}\"><c:autoUpdate val=\"0\"/></c:externalData></c:chartSpace>",
        axes(&chart.kind, !chart.hide_gridlines),
        escape(rid)
    );
    String::from_utf8_lossy(PROLOG).into_owned() + &xml
}

/// 中の Excel（シート1枚）。1 行目が系列名、2 行目から分類と値（散布図は系列ごとに x と y の2列）。
fn workbook(chart: &Chart) -> Result<Vec<u8>, SaveError> {
    let scatter = chart.kind == ChartKind::Scatter;
    // 行 → 列 → セルの中身（None は空のセル）
    let mut grid: Vec<Vec<(u32, Option<String>)>> = Vec::new();
    let mut put = |row: usize, col: u32, v: Option<String>| {
        if grid.len() <= row {
            grid.resize_with(row + 1, Vec::new);
        }
        if let Some(r) = grid.get_mut(row) {
            r.push((col, v));
        }
    };
    let str_cell = |s: &str| {
        format!(
            " t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
            escape(s)
        )
    };
    let num_cell = |v: &Option<f64>| v.map(|v| format!("><v>{}</v></c>", format_number(v)));
    if !scatter {
        for (i, c) in chart.categories.iter().enumerate() {
            put(i + 1, 1, Some(str_cell(c)));
        }
    }
    for (i, s) in chart.series.iter().enumerate() {
        let (xcol, ycol) = columns(scatter, i);
        put(0, ycol, Some(str_cell(&s.name)));
        for (j, v) in s.values.iter().enumerate() {
            put(j + 1, ycol, num_cell(v));
        }
        if scatter {
            put(0, xcol, Some(str_cell("X")));
            for (j, v) in s.x_values.iter().enumerate() {
                put(j + 1, xcol, num_cell(v));
            }
        }
    }
    let mut sheet = format!("<worksheet xmlns=\"{NS_S}\"><sheetData>");
    for (r, mut cells) in grid.into_iter().enumerate() {
        cells.sort_by_key(|(c, _)| *c);
        sheet += &format!("<row r=\"{}\">", r + 1);
        for (c, v) in cells {
            let at = format!("{}{}", column_name(c), r + 1);
            sheet += &match v {
                Some(body) => format!("<c r=\"{at}\"{body}"),
                None => format!("<c r=\"{at}\"/>"),
            };
        }
        sheet += "</row>";
    }
    sheet += "</sheetData></worksheet>";

    let rel = |ty: &str, target: &str| {
        format!(
            "<Relationships xmlns=\"{NS_RELS}\"><Relationship Id=\"rId1\" Type=\"{REL_BASE}/{ty}\" Target=\"{target}\"/></Relationships>"
        )
    };
    let parts = [
        (
            "[Content_Types].xml",
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
<Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
</Types>"
                .to_owned(),
        ),
        ("_rels/.rels", rel("officeDocument", "xl/workbook.xml")),
        (
            "xl/workbook.xml",
            format!(
                "<workbook xmlns=\"{NS_S}\" xmlns:r=\"{NS_R}\"><sheets><sheet name=\"{SHEET}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            rel("worksheet", "worksheets/sheet1.xml"),
        ),
        ("xl/worksheets/sheet1.xml", sheet),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, xml) in parts {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(PROLOG)?;
        zip.write_all(xml.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use ppew_core::model::Color;

    use super::*;

    fn chart(kind: ChartKind, categories: &[&str], series: Vec<ChartSeries>) -> Chart {
        Chart {
            kind,
            categories: categories.iter().map(|c| (*c).to_owned()).collect(),
            series,
            ..Chart::default()
        }
    }

    fn ser(values: &[Option<f64>], x_values: &[Option<f64>], color: Option<Color>) -> ChartSeries {
        ChartSeries {
            name: "S".into(),
            values: values.to_vec(),
            x_values: x_values.to_vec(),
            color,
        }
    }

    fn sheet_xml(c: &Chart) -> String {
        let bytes = workbook(c).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        zip.by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        s
    }

    #[test]
    fn columns_per_series() {
        assert_eq!(columns(false, 0), (1, 2));
        assert_eq!(columns(false, 3), (1, 5));
        assert_eq!(columns(true, 0), (1, 2));
        assert_eq!(columns(true, 3), (7, 8));
        // u32 に収まらない番号は丸めて、桁あふれさせない
        assert_eq!(columns(false, usize::MAX), (1, u32::MAX / 4 + 2));
    }

    #[test]
    fn line_series_has_line_color_marker_and_smooth() {
        let red = Some(Color::rgb(0xFF, 0, 0));
        let line = chart(ChartKind::Line, &["a"], vec![ser(&[Some(1.0)], &[], red)]);
        let x = series_xml(&line, 0, &line.series[0]);
        assert!(
            x.contains("<a:ln w=\"28575\"><a:solidFill><a:srgbClr val=\"FF0000\"/>"),
            "{x}"
        );
        assert!(
            x.contains("<c:marker><c:symbol val=\"none\"/></c:marker>"),
            "{x}"
        );
        assert!(x.contains("<c:smooth val=\"0\"/>"), "{x}");

        let bar = chart(ChartKind::Bar, &["a"], vec![ser(&[Some(1.0)], &[], red)]);
        let x = series_xml(&bar, 0, &bar.series[0]);
        assert!(
            x.contains("<c:spPr><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></c:spPr>"),
            "{x}"
        );
        assert!(
            !x.contains("<a:ln") && !x.contains("<c:marker>") && !x.contains("<c:smooth"),
            "{x}"
        );
    }

    /// 軸の要素名と位置（`axPos`）の並び。
    fn axes_shape(k: &ChartKind) -> (Vec<String>, Vec<String>) {
        let a = axes(k, false);
        let names = a
            .match_indices("<c:")
            .filter_map(|(i, _)| a.get(i..i + 9))
            .filter(|n| *n == "<c:catAx>" || *n == "<c:valAx>")
            .map(str::to_owned)
            .collect();
        let pos = a
            .match_indices("<c:axPos val=\"")
            .filter_map(|(i, _)| a.get(i + 14..i + 15))
            .map(str::to_owned)
            .collect();
        (names, pos)
    }

    #[test]
    fn axes_per_kind() {
        assert_eq!(axes(&ChartKind::Pie, false), "");
        assert_eq!(axes(&ChartKind::Unsupported("x".into()), false), "");
        let v = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let (cat, val) = ("<c:catAx>", "<c:valAx>");
        assert_eq!(
            axes_shape(&ChartKind::Scatter),
            (v(&[val, val]), v(&["b", "l"]))
        );
        assert_eq!(
            axes_shape(&ChartKind::BarHorizontal),
            (v(&[cat, val]), v(&["l", "b"]))
        );
        for k in [ChartKind::Bar, ChartKind::BarStacked, ChartKind::Line] {
            assert_eq!(axes_shape(&k), (v(&[cat, val]), v(&["b", "l"])));
        }
        assert!(axes(&ChartKind::Scatter, false).contains("<c:crossBetween val=\"midCat\"/>"));
        assert!(axes(&ChartKind::Bar, false).contains("<c:crossAx val=\"500000002\"/>"));
    }

    #[test]
    fn workbook_cells_start_at_row_two() {
        let t = |at: &str, v: &str| {
            format!("<c r=\"{at}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{v}</t></is></c>")
        };
        let bar = chart(
            ChartKind::Bar,
            &["a", "b"],
            vec![ser(&[Some(1.0), None], &[], None)],
        );
        let s = sheet_xml(&bar);
        assert!(
            s.contains(&format!("<row r=\"1\">{}</row>", t("B1", "S"))),
            "{s}"
        );
        assert!(
            s.contains(&format!(
                "<row r=\"2\">{}<c r=\"B2\"><v>1</v></c></row>",
                t("A2", "a")
            )),
            "{s}"
        );
        assert!(
            s.contains(&format!("<row r=\"3\">{}<c r=\"B3\"/></row>", t("A3", "b"))),
            "{s}"
        );

        let sc = chart(
            ChartKind::Scatter,
            &[],
            vec![ser(&[Some(5.0)], &[Some(2.0)], None)],
        );
        let s = sheet_xml(&sc);
        assert!(
            s.contains(&format!(
                "<row r=\"1\">{}{}</row>",
                t("A1", "X"),
                t("B1", "S")
            )),
            "{s}"
        );
        assert!(
            s.contains("<row r=\"2\"><c r=\"A2\"><v>2</v></c><c r=\"B2\"><v>5</v></c></row>"),
            "{s}"
        );
    }
}
