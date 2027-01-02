//! 道具バーの挿入（文字・図形・画像・表・グラフ。PLAN M5-T02 / M5-T03、AC-007〜009）の決まり。
//!
//! 足す図形は `Op::InsertShape` で今のスライドの最後（いちばん上）に入れ、中央に置く。
//! 画像は中身で PNG / JPEG / GIF を判定し、大きさに上限を設ける（外部から取らない）。ウィンドウなしでテストできる。

use std::io::Read;
use std::path::Path;

use ppew_core::clip_table::ClipTable;
use ppew_core::edit::{Op, ShapeAddr};
use ppew_core::model::{
    Align, ArrowEnd, ArrowKind, AutoFit, Chart, ChartKind, ChartRef, ChartSeries, Color, Emu, Fill,
    Geometry, Image, Line, Paragraph, Picture, Presentation, Rect, Run, RunProps, Shape, ShapeKind,
    Slide, SourceRef, Table, TableCell, TableRow, TextBody, Transform, VerticalAnchor,
};

pub use ppew_core::image::{
    CheckedImage, MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS, MSG_IMAGE_BROKEN, MSG_IMAGE_FORMAT,
    MSG_IMAGE_TOO_LARGE, check_image, image_ext, image_pixels,
};
/// 表で選べる行・列の数の上限（道具バーの表の選び方の大きさ）。
pub const TABLE_MAX: usize = 6;

pub const MSG_NO_SLIDE: &str = "スライドがありません。先にスライドを追加してください";
pub const MSG_IMAGE_READ: &str = "画像ファイルを読み込めませんでした";

/// 図形の種類（OOXML のプリセット名と、画面の名前）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapePreset {
    Rect,
    RoundRect,
    Ellipse,
    Triangle,
    RightArrow,
    Line,
    Arrow,
    Elbow,
    Curve,
}

impl ShapePreset {
    pub const ALL: [ShapePreset; 9] = [
        ShapePreset::Rect,
        ShapePreset::RoundRect,
        ShapePreset::Ellipse,
        ShapePreset::Triangle,
        ShapePreset::RightArrow,
        ShapePreset::Line,
        ShapePreset::Arrow,
        ShapePreset::Elbow,
        ShapePreset::Curve,
    ];

    pub fn prst(self) -> &'static str {
        match self {
            ShapePreset::Rect => "rect",
            ShapePreset::RoundRect => "roundRect",
            ShapePreset::Ellipse => "ellipse",
            ShapePreset::Triangle => "triangle",
            ShapePreset::RightArrow => "rightArrow",
            ShapePreset::Line | ShapePreset::Arrow => "straightConnector1",
            ShapePreset::Elbow => "bentConnector3",
            ShapePreset::Curve => "curvedConnector3",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ShapePreset::Rect => "四角形",
            ShapePreset::RoundRect => "角丸四角形",
            ShapePreset::Ellipse => "楕円",
            ShapePreset::Triangle => "三角形",
            ShapePreset::RightArrow => "右矢印",
            ShapePreset::Line => "直線",
            ShapePreset::Arrow => "矢印",
            ShapePreset::Elbow => "カギ線矢印",
            ShapePreset::Curve => "曲線矢印",
        }
    }
}

/// グラフの種類（道具バーの「グラフ」で選ぶ）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartPreset {
    Bar,
    Line,
    Pie,
    Scatter,
}

impl ChartPreset {
    pub const ALL: [ChartPreset; 4] = [
        ChartPreset::Bar,
        ChartPreset::Line,
        ChartPreset::Pie,
        ChartPreset::Scatter,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ChartPreset::Bar => "棒",
            ChartPreset::Line => "折れ線",
            ChartPreset::Pie => "円",
            ChartPreset::Scatter => "散布図",
        }
    }
}

/// 見本の値のグラフ（PowerPoint の新しいグラフと同じく、分類4つ・系列2つ。散布図は x つき）。
/// 円は PowerPoint と同じく系列1つ（2つ目は描かれないため）。値は右パネルのデータ表で直す。
pub fn sample_chart(preset: ChartPreset) -> Chart {
    let series = |name: &str, values: [f64; 4], x: &[f64]| ChartSeries {
        name: name.into(),
        values: values.map(Some).to_vec(),
        x_values: x.iter().copied().map(Some).collect(),
        color: None,
    };
    let (kind, categories, series) = match preset {
        ChartPreset::Scatter => {
            let x = [0.7, 1.8, 2.6, 3.4];
            (
                ChartKind::Scatter,
                Vec::new(),
                vec![
                    series("系列 1", [2.7, 3.2, 0.8, 2.0], &x),
                    series("系列 2", [1.5, 2.1, 2.9, 1.2], &x),
                ],
            )
        }
        p => {
            let mut two = vec![
                series("系列 1", [4.3, 2.5, 3.5, 4.5], &[]),
                series("系列 2", [2.4, 4.4, 1.8, 2.8], &[]),
            ];
            let kind = match p {
                ChartPreset::Line => ChartKind::Line,
                ChartPreset::Pie => {
                    two.truncate(1);
                    ChartKind::Pie
                }
                _ => ChartKind::Bar,
            };
            let cats = (1..=4).map(|i| format!("分類 {i}")).collect();
            (kind, cats, two)
        }
    };
    Chart {
        data_labels: None,
        legend_bottom: false,
        // PowerPoint の既定（指定の無いグラフは読み直すと 18pt）
        text_pt: Some(18.0),
        kind,
        title: Some("グラフ タイトル".into()),
        categories,
        series,
        show_legend: true,
        hide_gridlines: false,
    }
}

/// 足す物。
#[derive(Clone, Debug, PartialEq)]
pub enum Insert {
    Text,
    Shape(ShapePreset),
    Image(CheckedImage),
    Table {
        rows: usize,
        cols: usize,
    },
    Chart(ChartPreset),
    /// よそから貼ったタブ区切りの文字の表（[`tsv_grid`]）。
    TextTable(Vec<Vec<String>>),
    /// Sheets でコピーした表（見た目ごと）。
    CopiedTable(Box<ClipTable>),
}

/// よそから貼った文字を表と見なすのは、2行以上・2列以上で、どの行も列の数が同じとき（Writer と同じ）。
// shortcut: 引用符で囲んだセル内の改行は読まない（列の数がそろわず、文字として貼る）。要るなら読む。
pub fn tsv_grid(text: &str) -> Option<Vec<Vec<String>>> {
    let grid: Vec<Vec<String>> = text
        .lines()
        .map(|l| l.split('\t').map(str::to_owned).collect())
        .collect();
    let cols = grid.first()?.len();
    (grid.len() >= 2
        && cols >= 2
        && grid.iter().all(|r| r.len() == cols)
        && ppew_core::clip_table::fits(grid.len(), cols))
    .then_some(grid)
}

/// 線つきの表。`grid` があればセルの文字にする。
fn grid_table(
    rows: usize,
    cols: usize,
    grid: &[Vec<String>],
    size: (i64, i64),
    props: &RunProps,
) -> (&'static str, Rect, ShapeKind) {
    let width = size.0 * 2 / 3;
    let col_w = width / cols as i64;
    let line = Some(Line {
        dash: Default::default(),
        color: Color {
            r: 0x80,
            g: 0x80,
            b: 0x80,
            a: 255,
        },
        width: Emu(12_700),
    });
    let cell = TableCell {
        text: body(VerticalAnchor::Top, AutoFit::None, props),
        fill: None,
        borders: [line.clone(), line.clone(), line.clone(), line],
        grid_span: 1,
        row_span: 1,
        merged: false,
        source: None,
    };
    let mut table = Table {
        style: None,
        first_row: true,
        band_row: true,
        column_widths: vec![Emu(col_w); cols],
        column_sources: vec![None; cols],
        rows: (0..rows)
            .map(|_| TableRow {
                height: Emu(ROW_H),
                cells: vec![cell.clone(); cols],
                source: None,
            })
            .collect(),
    };
    for (row, words) in table.rows.iter_mut().zip(grid) {
        for (cell, word) in row.cells.iter_mut().zip(words) {
            let text: String = word.chars().filter(|c| !c.is_control()).collect();
            if let Some(p) = cell.text.paragraphs.first_mut()
                && !text.is_empty()
            {
                p.runs = vec![Run {
                    text,
                    props: props.clone(),
                }];
            }
        }
    }
    (
        "表",
        centered(size, col_w * cols as i64, ROW_H * rows as i64),
        ShapeKind::Table(table),
    )
}

/// コピーした表をスライドの表にする。戻り値は（表, 幅, 高さ）。Sheets の大きさのままだと発表には
/// 小さいので、スライドの幅か高さの 9 割まで拡大する（1マスが画面いっぱいにならないよう 4 倍まで）。
fn copied_table(t: &ClipTable, base: &RunProps, slide: (i64, i64)) -> (Table, i64, i64) {
    const PT: f64 = 12_700.0;
    let sum = |v: &[f32]| v.iter().map(|&x| f64::from(x)).sum::<f64>() * PT;
    let scale = (slide.0 as f64 * 0.9 / sum(&t.widths).max(1.0))
        .min(slide.1 as f64 * 0.9 / sum(&t.heights).max(1.0))
        .min(4.0);
    let emu = |pt: f32| Emu((f64::from(pt) * PT * scale).round() as i64);
    let rgb = |c: u32| Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    let columns: Vec<Emu> = t.widths.iter().map(|&w| emu(w)).collect();
    let rows: Vec<TableRow> = t
        .rows
        .iter()
        .zip(&t.heights)
        .map(|(row, &h)| TableRow {
            height: emu(h),
            source: None,
            cells: row
                .iter()
                .map(|c| {
                    let props = RunProps {
                        size: (f64::from(c.size) * scale * 100.0).round().max(100.0) as u32,
                        bold: c.bold,
                        italic: c.italic,
                        underline: c.underline,
                        color: c.color.map_or(base.color, rgb),
                        ..base.clone()
                    };
                    let mut text = body(VerticalAnchor::Middle, AutoFit::None, &props);
                    let paragraph = text.paragraphs.remove(0);
                    text.paragraphs = c
                        .text
                        .split('\n')
                        .map(|line| Paragraph {
                            align: c.align,
                            runs: (!line.is_empty())
                                .then(|| Run {
                                    text: line.chars().filter(|c| !c.is_control()).collect(),
                                    props: props.clone(),
                                })
                                .into_iter()
                                .collect(),
                            ..paragraph.clone()
                        })
                        .collect();
                    // Sheets の細かい行に文字が収まるように、余白は小さくする
                    text.insets = [Emu(45_720), Emu(0), Emu(45_720), Emu(0)];
                    TableCell {
                        text,
                        fill: c.fill.map(|f| Fill::Solid(rgb(f))),
                        borders: c.borders.map(|side| {
                            side.map(|(color, width)| Line {
                                dash: Default::default(),
                                color: rgb(color),
                                width: emu(width),
                            })
                        }),
                        grid_span: c.span.0.max(1),
                        row_span: c.span.1.max(1),
                        merged: c.span == (0, 0),
                        source: None,
                    }
                })
                .collect(),
        })
        .collect();
    let (width, height) = (
        columns.iter().map(|w| w.0).sum(),
        rows.iter().map(|r| r.height.0).sum(),
    );
    let table = Table {
        column_sources: vec![None; columns.len()],
        column_widths: columns,
        rows,
        first_row: false,
        band_row: false,
        style: None,
    };
    (table, width, height)
}

/// ファイルを上限つきで読んで確かめる（裏の仕事で呼ぶ）。
pub fn read_image(path: &Path) -> Result<CheckedImage, &'static str> {
    let f = std::fs::File::open(path).map_err(|_| MSG_IMAGE_READ)?;
    let mut data = Vec::new();
    f.take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|_| MSG_IMAGE_READ)?;
    check_image(data)
}

/// スライドの中央に置いた `w`×`h` の枠。
fn centered(slide: (i64, i64), w: i64, h: i64) -> Rect {
    Rect {
        x: Emu((slide.0 - w) / 2),
        y: Emu((slide.1 - h) / 2),
        width: Emu(w),
        height: Emu(h),
    }
}

/// 画像の大きさ（96dpi で EMU に直し、縦横比を保ってスライドに収める）。
pub fn image_size(pixels: (u32, u32), slide: (i64, i64)) -> (i64, i64) {
    const EMU_PER_PX: f64 = 9_525.0;
    let (w, h) = (
        f64::from(pixels.0) * EMU_PER_PX,
        f64::from(pixels.1) * EMU_PER_PX,
    );
    // 幅・高さともスライドの半分まで（大きいと下の文字を隠す）。
    let scale = (slide.0 as f64 / 2.0 / w)
        .min(slide.1 as f64 / 2.0 / h)
        .min(1.0);
    (((w * scale) as i64).max(1), ((h * scale) as i64).max(1))
}

/// 新しい番号はこれより後にする。1 は図形の並び（`p:spTree`）自身の番号、消した図形を指す
/// アニメーションの番号を使い回すと、新しい図形にその動きが付く。
fn used_id(slide: &Slide) -> u32 {
    slide
        .animation
        .iter()
        .flat_map(|st| st.effects.iter().map(|e| e.shape_id))
        .fold(max_id(&slide.shapes).max(1), u32::max)
}

fn max_id(shapes: &[Shape]) -> u32 {
    shapes
        .iter()
        .map(|s| match &s.kind {
            ShapeKind::Group { children, .. } | ShapeKind::Diagram { children } => {
                s.id.max(max_id(children))
            }
            _ => s.id,
        })
        .max()
        .unwrap_or(0)
}

fn image_parts(shapes: &[Shape], out: &mut Vec<String>) {
    for s in shapes {
        match &s.kind {
            ShapeKind::Picture(p) => out.push(p.image.part.clone()),
            ShapeKind::Geometry(Geometry {
                fill: Some(Fill::Image(i)),
                ..
            }) => out.push(i.part.clone()),
            ShapeKind::Group { children, .. } | ShapeKind::Diagram { children } => {
                image_parts(children, out)
            }
            _ => {}
        }
    }
}

/// 新しい画像の部品名（資料にもパッケージにも無い名前）。`taken` はパッケージにあるか。
pub fn new_image_part(pres: &Presentation, ext: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut used = Vec::new();
    for s in &pres.slides {
        image_parts(&s.shapes, &mut used);
        if let Some(Fill::Image(i)) = &s.background {
            used.push(i.part.clone());
        }
    }
    let mut n = 1u32;
    loop {
        let name = format!("/ppt/media/ppew-image{n}.{ext}");
        if !taken(&name) && !used.contains(&name) {
            return name;
        }
        n += 1;
    }
}

/// 新しい文字の既定の書式。フォント名はレイアウトの本文の枠（継承を解決した名前。ふつうはテーマの本文用）から取る。
/// 空のままだと、画面は同梱フォントで描くのに、保存して読み直すとテーマのフォントになって見た目が変わるため。
pub fn default_props(pres: &Presentation, slide: usize) -> RunProps {
    let layout = pres
        .slides
        .get(slide)
        .and_then(|s| s.layout)
        .and_then(|l| pres.layouts.get(l));
    let font = layout
        .into_iter()
        .chain(&pres.layouts)
        .flat_map(|l| {
            ["body", "obj"]
                .into_iter()
                .flat_map(move |k| l.placeholders.iter().filter(move |p| p.kind == k))
        })
        .find_map(|p| match &p.shape.kind {
            ShapeKind::Geometry(Geometry { text: Some(t), .. }) => t.paragraphs.first(),
            _ => None,
        })
        .map(|p| &p.end_props);
    RunProps {
        latin_font: font.map(|p| p.latin_font.clone()).unwrap_or_default(),
        east_asian_font: font.map(|p| p.east_asian_font.clone()).unwrap_or_default(),
        ..RunProps::default()
    }
}

pub(crate) fn body(anchor: VerticalAnchor, autofit: AutoFit, props: &RunProps) -> TextBody {
    TextBody {
        insets: [Emu(91_440), Emu(45_720), Emu(91_440), Emu(45_720)],
        anchor,
        wrap: true,
        autofit,
        paragraphs: vec![Paragraph {
            line_spacing: 1.0,
            end_props: props.clone(),
            ..Paragraph::default()
        }],
    }
}

/// 図形の中の文字は PowerPoint と同じく、上下左右の中央に白で打つ。
fn shape_body(props: &RunProps) -> TextBody {
    let white = RunProps {
        color: Color::rgb(255, 255, 255),
        ..props.clone()
    };
    let mut t = body(VerticalAnchor::Middle, AutoFit::None, &white);
    t.paragraphs[0].align = Align::Center;
    t
}

/// Office の既定のテーマの色（アクセント 1 とその濃い色）。
const ACCENT: Color = Color {
    r: 0x44,
    g: 0x72,
    b: 0xC4,
    a: 255,
};
const ACCENT_DARK: Color = Color {
    r: 0x2F,
    g: 0x52,
    b: 0x8F,
    a: 255,
};
/// 表の行の高さ（PowerPoint の既定 0.4 インチ）。
const ROW_H: i64 = 370_840;

/// 貼り付け・複製でずらす幅（0.2 インチ）。
const PASTE_STEP: i64 = 182_880;

/// `shapes` を `slide` の手前に足す操作と、足した図形の番号。同じ位置に図形があれば右下へずらす。
pub fn paste_ops(
    pres: &Presentation,
    slide: usize,
    shapes: &[Shape],
) -> Option<(Vec<Op>, Vec<usize>)> {
    let there = &pres.slides.get(slide)?.shapes;
    if shapes.is_empty() {
        return None;
    }
    let mut shift = 0;
    // 図形の数より多くは重ならない。
    for _ in 0..there.len() {
        let taken = shapes.iter().any(|s| {
            let mut r = s.transform.rect;
            r.x.0 += shift;
            r.y.0 += shift;
            there.iter().any(|t| t.transform.rect == r)
        });
        if !taken {
            break;
        }
        shift += PASTE_STEP;
    }
    let mut id = used_id(pres.slides.get(slide)?);
    let mut copies: Vec<Shape> = shapes
        .iter()
        .map(|s| {
            let mut s = s.clone();
            s.transform.rect.x.0 += shift;
            s.transform.rect.y.0 += shift;
            renumber(&mut s, &mut id);
            detach(pres, slide, &mut s);
            s
        })
        .collect();
    // つないだ図形も一緒に貼れば写しどうしをつなぎ、線だけ貼れば外す
    let mut renamed = Vec::new();
    for (old, new) in shapes.iter().zip(&copies) {
        rename(old, new, &mut renamed);
    }
    for s in &mut copies {
        reconnect(s, &renamed);
    }
    let ops = copies
        .into_iter()
        .enumerate()
        .map(|(i, s)| Op::InsertShape {
            at: ShapeAddr::top(slide, there.len() + i),
            new: Box::new(s),
        })
        .collect();
    Some((ops, (there.len()..there.len() + shapes.len()).collect()))
}

/// 元と写しの図形の ID の組（グループの中も）。
fn rename(old: &Shape, new: &Shape, out: &mut Vec<(u32, u32)>) {
    out.push((old.id, new.id));
    if let (ShapeKind::Group { children: a, .. }, ShapeKind::Group { children: b, .. }) =
        (&old.kind, &new.kind)
    {
        for (old, new) in a.iter().zip(b) {
            rename(old, new, out);
        }
    }
}

fn reconnect(s: &mut Shape, renamed: &[(u32, u32)]) {
    match &mut s.kind {
        ShapeKind::Geometry(g) => {
            for c in &mut g.connect {
                *c = c.and_then(|(id, n)| {
                    let new = renamed.iter().find(|r| r.0 == id)?;
                    Some((new.1, n))
                });
            }
        }
        ShapeKind::Group { children, .. } => {
            for c in children {
                reconnect(c, renamed);
            }
        }
        _ => {}
    }
}

/// レイアウトの違うスライドへ貼る枠は、位置や書式の継ぎ元が変わって開き直すと動くので、
/// ただの図形にして今の見た目のまま全部を書かせる。
fn detach(pres: &Presentation, slide: usize, s: &mut Shape) {
    if s.placeholder.is_none() {
        return;
    }
    let layout = pres.slides.get(slide).and_then(|x| x.layout);
    // 同じ枠を持つスライドのレイアウトで継ぎ元を見る。切り取って無くなった枠は、元の部品のスライドで見る
    // （レイアウトを変えたスライドは部品が同じでも継ぎ元が違うので、枠そのものを先に探す）
    let holders: Vec<_> = pres
        .slides
        .iter()
        .filter(|x| x.shapes.iter().any(|t| t.source == s.source))
        .collect();
    let same = if holders.is_empty() {
        pres.slides.iter().any(|x| {
            x.layout == layout && !x.source.part.is_empty() && x.source.part == s.source.part
        })
    } else {
        holders.iter().any(|x| x.layout == layout)
    } || layout
        .and_then(|l| pres.layouts.get(l))
        .is_some_and(|l| l.part == s.source.part);
    if !same {
        s.placeholder = None;
        s.source = SourceRef::default();
    }
}

fn renumber(shape: &mut Shape, last: &mut u32) {
    *last = last.saturating_add(1);
    shape.id = *last;
    if let ShapeKind::Group { children, .. } | ShapeKind::Diagram { children } = &mut shape.kind {
        children.iter_mut().for_each(|c| renumber(c, last));
    }
}

/// 足す図形を、点 `at`（EMU）から1行分の文字を打てる位置に移す（スライドからはみ出させない）。
pub fn place_at(op: &mut Op, at: (i64, i64), slide: (i64, i64)) {
    if let Op::InsertShape { new, .. } = op {
        let r = &mut new.transform.rect;
        r.height = Emu(ROW_H);
        r.x = Emu((at.0 - 91_440).min(slide.0 - r.width.0).max(0));
        r.y = Emu((at.1 - ROW_H / 2).min(slide.1 - ROW_H).max(0));
    }
}

/// 足す図形の中心を点 `at`（EMU）にする（スライドからはみ出させない）。
pub fn center_at(op: &mut Op, at: (i64, i64), slide: (i64, i64)) {
    if let Op::InsertShape { new, .. } = op {
        let r = &mut new.transform.rect;
        r.x = Emu((at.0 - r.width.0 / 2).min(slide.0 - r.width.0).max(0));
        r.y = Emu((at.1 - r.height.0 / 2).min(slide.1 - r.height.0).max(0));
    }
}

/// 今のスライド `slide` に `what` を足す操作と、足した図形の番号。
/// `taken` はパッケージにある部品名か（画像の部品名を重ねないため）。
pub fn insert_op(
    pres: &Presentation,
    slide: usize,
    what: Insert,
    taken: impl Fn(&str) -> bool,
) -> Result<(Op, usize), &'static str> {
    let s = pres.slides.get(slide).ok_or(MSG_NO_SLIDE)?;
    let size = (pres.slide_size.0.0, pres.slide_size.1.0);
    let short = size.0.min(size.1);
    let id = used_id(s).saturating_add(1);
    let props = default_props(pres, slide);
    let body = |anchor, autofit| body(anchor, autofit, &props);
    let geometry = |preset: &str, fill, line, text| {
        ShapeKind::Geometry(Geometry {
            preset: Some(preset.into()),
            fill,
            line,
            text: Some(text),
            ..Geometry::default()
        })
    };
    let (name, rect, kind) = match what {
        Insert::Text => (
            "テキスト ボックス",
            centered(size, size.0 / 2, ROW_H * 2),
            geometry(
                "rect",
                None,
                None,
                body(VerticalAnchor::Top, AutoFit::ResizeShape),
            ),
        ),
        Insert::Shape(
            p @ (ShapePreset::Line | ShapePreset::Arrow | ShapePreset::Elbow | ShapePreset::Curve),
        ) => {
            let line = Line {
                dash: Default::default(),
                color: ACCENT_DARK,
                width: Emu(19_050),
            };
            let arrow = ArrowEnd {
                kind: ArrowKind::Triangle,
                width: 3,
                length: 3,
            };
            let kind = ShapeKind::Geometry(Geometry {
                preset: Some(p.prst().into()),
                line: Some(line),
                arrows: [None, (p != ShapePreset::Line).then_some(arrow)],
                ..Geometry::default()
            });
            let bends = matches!(p, ShapePreset::Elbow | ShapePreset::Curve);
            let height = if bends { short / 6 } else { 0 };
            (p.label(), centered(size, short / 3, height), kind)
        }
        Insert::Shape(p) => (
            p.label(),
            centered(size, short / 3, short / 3),
            geometry(
                p.prst(),
                Some(Fill::Solid(ACCENT)),
                Some(Line {
                    dash: Default::default(),
                    color: ACCENT_DARK,
                    width: Emu(12_700),
                }),
                shape_body(&props),
            ),
        ),
        Insert::Image(img) => {
            let (w, h) = image_size(img.pixels, size);
            let part = new_image_part(pres, img.ext, taken);
            (
                "図",
                centered(size, w, h),
                ShapeKind::Picture(Picture {
                    shown: None,
                    line: None,
                    descr: String::new(),
                    image: Image {
                        part,
                        data: img.data,
                    },
                    crop: [0; 4],
                    shadow: None,
                    media: None,
                }),
            )
        }
        Insert::Table { rows, cols } => grid_table(
            rows.clamp(1, TABLE_MAX),
            cols.clamp(1, TABLE_MAX),
            &[],
            size,
            &props,
        ),
        Insert::TextTable(g) => {
            let cols = g.iter().map(Vec::len).max().unwrap_or(0).max(1);
            grid_table(g.len().max(1), cols, &g, size, &props)
        }
        Insert::CopiedTable(t) => {
            let (table, width, height) = copied_table(&t, &props, size);
            ("表", centered(size, width, height), ShapeKind::Table(table))
        }
        Insert::Chart(p) => (
            "グラフ",
            centered(size, size.0 / 2, size.1 / 2),
            ShapeKind::Chart(ChartRef {
                part: String::new(),
                chart: Some(sample_chart(p)),
            }),
        ),
    };
    let index = s.shapes.len();
    let shape = Shape {
        id,
        name: format!("{name} {id}"),
        transform: Transform {
            rect,
            ..Transform::default()
        },
        kind,
        source: SourceRef::default(),
        inherited: false,
        hyperlink: None,
        placeholder: None,
    };
    Ok((
        Op::InsertShape {
            at: ShapeAddr::top(slide, index),
            new: Box::new(shape),
        },
        index,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::edit::History;
    use ppew_core::model::Slide;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut d = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
        d.extend_from_slice(b"IHDR");
        d.extend_from_slice(&w.to_be_bytes());
        d.extend_from_slice(&h.to_be_bytes());
        d.extend_from_slice(&[8, 6, 0, 0, 0]);
        d
    }

    fn jpeg(w: u16, h: u16) -> Vec<u8> {
        let mut d = vec![
            0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xFF, 0xC0, 0, 11, 8,
        ];
        d.extend_from_slice(&h.to_be_bytes());
        d.extend_from_slice(&w.to_be_bytes());
        d.extend_from_slice(&[1, 1, 0x11, 0]);
        d
    }

    fn gif(w: u16, h: u16) -> Vec<u8> {
        let mut d = b"GIF89a".to_vec();
        d.extend_from_slice(&w.to_le_bytes());
        d.extend_from_slice(&h.to_le_bytes());
        d
    }

    fn pres(shapes: usize) -> Presentation {
        let shape = |id| Shape {
            id,
            name: String::new(),
            transform: Transform::default(),
            kind: ShapeKind::Geometry(Geometry::default()),
            source: SourceRef::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        };
        Presentation {
            slide_size: (Emu(12_192_000), Emu(6_858_000)),
            slides: vec![Slide {
                shapes: (0..shapes).map(|i| shape(i as u32 * 3 + 2)).collect(),
                ..Slide::default()
            }],
            fonts_used: Vec::new(),
            layouts: Vec::new(),
            ..Presentation::default()
        }
    }

    #[test]
    fn insert_tools_image_sniffing_and_limits() {
        assert_eq!(image_pixels(&png(640, 480)), Some((640, 480)));
        assert_eq!(image_pixels(&jpeg(300, 200)), Some((300, 200)));
        assert_eq!(image_pixels(&gif(16, 9)), Some((16, 9)));
        assert_eq!(image_pixels(&png(0, 480)), None);
        assert_eq!(image_pixels(&jpeg(300, 200)[..12]), None);
        assert_eq!(image_ext(b"BM\0\0\0\0"), None, "BMP は断る");
        assert_eq!(check_image(b"<svg/>".to_vec()), Err(MSG_IMAGE_FORMAT));
        assert_eq!(check_image(png(0, 1)), Err(MSG_IMAGE_BROKEN));
        // 画素数はちょうどまで通し、1つ超えで断る
        assert!(check_image(png(10_000, 10_000)).is_ok());
        assert_eq!(check_image(png(10_000, 10_001)), Err(MSG_IMAGE_TOO_LARGE));
        let mut big = png(1, 1);
        big.resize(MAX_IMAGE_BYTES as usize, 0);
        assert!(check_image(big.clone()).is_ok());
        big.push(0);
        assert_eq!(check_image(big), Err(MSG_IMAGE_TOO_LARGE));
        let ok = check_image(jpeg(3, 2)).map(|i| (i.ext, i.pixels));
        assert_eq!(ok, Ok(("jpeg", (3, 2))));
        assert_eq!(
            read_image(Path::new("/nonexistent/ppew.png")),
            Err(MSG_IMAGE_READ)
        );
    }

    #[test]
    fn insert_tools_image_fits_slide_keeping_ratio() {
        let slide = (12_192_000, 6_858_000);
        // 小さい画像は 96dpi のまま
        assert_eq!(image_size((100, 50), slide), (952_500, 476_250));
        // 大きい画像は縦横比を保って、スライドの半分に収める
        let (w, h) = image_size((4000, 1000), slide);
        assert_eq!(w, slide.0 / 2);
        assert_eq!(h, slide.0 / 8);
        let (w, h) = image_size((1000, 4000), slide);
        assert_eq!(h, slide.1 / 2);
        assert!((w - slide.1 / 8).abs() <= 1);
    }

    #[test]
    fn insert_tools_ops_center_and_select() -> Result<(), String> {
        let p = pres(2);
        let size = (12_192_000i64, 6_858_000i64);
        let center = |s: &Shape| {
            let r = s.transform.rect;
            (r.x.0 * 2 + r.width.0, r.y.0 * 2 + r.height.0)
        };
        let img = check_image(png(4000, 1000))?;
        let cases = [
            Insert::Text,
            Insert::Shape(ShapePreset::Ellipse),
            Insert::Table { rows: 3, cols: 4 },
            Insert::Image(img),
            Insert::Chart(ChartPreset::Scatter),
        ];
        for what in cases {
            let mut q = p.clone();
            let (op, index) = insert_op(&q, 0, what.clone(), |_| false)?;
            assert_eq!(index, 2);
            let mut h = History::new();
            h.apply(&mut q, op).map_err(|e| e.to_string())?;
            let s = &q.slides[0].shapes[2];
            assert_eq!(s.id, 6, "既存の最大の番号の次");
            assert!(s.source.part.is_empty() && !s.inherited);
            let (cx, cy) = center(s);
            assert!(
                (cx - size.0).abs() <= 4 && (cy - size.1).abs() <= 4,
                "{what:?}"
            );
            let r = s.transform.rect;
            assert!(r.x.0 >= 0 && r.y.0 >= 0 && r.x.0 + r.width.0 <= size.0);
            match (&what, &s.kind) {
                (Insert::Text, ShapeKind::Geometry(g)) => {
                    assert!(g.fill.is_none());
                    assert_eq!(g.text.as_ref().map(|t| t.paragraphs.len()), Some(1));
                }
                (Insert::Shape(_), ShapeKind::Geometry(g)) => {
                    assert_eq!(g.preset.as_deref(), Some("ellipse"));
                    assert!(g.fill.is_some() && g.line.is_some());
                }
                (Insert::Table { .. }, ShapeKind::Table(t)) => {
                    assert_eq!(t.rows.len(), 3);
                    assert!(t.rows.iter().all(|r| r.cells.len() == 4));
                    assert_eq!(t.column_widths.len(), 4);
                    assert!(ppew_core::edit::table_is_consistent(t));
                }
                (Insert::Chart(_), ShapeKind::Chart(c)) => {
                    assert!(c.part.is_empty());
                    assert_eq!(c.chart, Some(sample_chart(ChartPreset::Scatter)));
                    assert_eq!((r.width.0, r.height.0), (size.0 / 2, size.1 / 2));
                }
                (Insert::Image(_), ShapeKind::Picture(pic)) => {
                    assert_eq!(pic.image.part, "/ppt/media/ppew-image1.png");
                    assert_eq!(r.width.0, size.0 / 2);
                    assert_eq!(r.height.0, size.0 / 8);
                }
                other => return Err(format!("{other:?}")),
            }
            // 元に戻すと消える
            assert!(h.undo(&mut q).map_err(|e| e.to_string())?);
            assert_eq!(q, p);
        }
        assert_eq!(
            insert_op(&p, 1, Insert::Text, |_| false).err(),
            Some(MSG_NO_SLIDE)
        );
        // 表の行・列は上限で抑える
        let (op, _) = insert_op(&p, 0, Insert::Table { rows: 0, cols: 99 }, |_| false)?;
        assert!(matches!(op, Op::InsertShape { new, .. }
            if matches!(&new.kind, ShapeKind::Table(t) if t.rows.len() == 1 && t.column_widths.len() == TABLE_MAX)));
        Ok(())
    }

    #[test]
    fn insert_tools_image_part_names_do_not_collide() -> Result<(), &'static str> {
        let mut p = pres(0);
        let taken = |n: &str| n == "/ppt/media/ppew-image1.png";
        assert_eq!(
            new_image_part(&p, "png", taken),
            "/ppt/media/ppew-image2.png"
        );
        let img = check_image(gif(2, 2))?;
        let (op, _) = insert_op(&p, 0, Insert::Image(img), |_| false)?;
        if let Op::InsertShape { new, .. } = op {
            p.slides[0].shapes.push(*new);
        }
        assert_eq!(
            new_image_part(&p, "gif", |_| false),
            "/ppt/media/ppew-image2.gif"
        );
        assert_eq!(
            new_image_part(&p, "png", |_| false),
            "/ppt/media/ppew-image1.png"
        );
        Ok(())
    }

    #[test]
    fn insert_tools_sample_charts() {
        for p in ChartPreset::ALL {
            let c = sample_chart(p);
            let n = if p == ChartPreset::Pie { 1 } else { 2 };
            assert_eq!(c.series.len(), n, "{p:?}");
            for s in &c.series {
                assert_eq!(s.values.len(), 4);
                assert!(s.values.iter().all(Option::is_some));
                let xs = if p == ChartPreset::Scatter { 4 } else { 0 };
                assert_eq!(s.x_values.len(), xs);
            }
            let cats = if p == ChartPreset::Scatter { 0 } else { 4 };
            assert_eq!(c.categories.len(), cats);
        }
        assert_eq!(sample_chart(ChartPreset::Bar).kind, ChartKind::Bar);
        assert_eq!(sample_chart(ChartPreset::Line).kind, ChartKind::Line);
        assert_eq!(sample_chart(ChartPreset::Pie).kind, ChartKind::Pie);
        assert_eq!(sample_chart(ChartPreset::Scatter).kind, ChartKind::Scatter);
    }

    /// 新しい文字のフォント名はレイアウトの本文の枠から取る。レイアウトが無ければ空。
    #[test]
    fn insert_tools_default_fonts() {
        use ppew_core::model::{LayoutInfo, LayoutPlaceholder};
        let mut p = pres(0);
        assert_eq!(default_props(&p, 0), RunProps::default());
        let ph = |kind: &str, font: &str| {
            let props = RunProps {
                latin_font: font.into(),
                east_asian_font: format!("{font} EA"),
                size: 4400,
                ..RunProps::default()
            };
            let mut shape = pres(1).slides[0].shapes[0].clone();
            shape.kind = ShapeKind::Geometry(Geometry {
                text: Some(body(VerticalAnchor::Top, AutoFit::None, &props)),
                ..Geometry::default()
            });
            LayoutPlaceholder {
                kind: kind.into(),
                idx: None,
                shape,
            }
        };
        let layout = |phs| LayoutInfo {
            name: String::new(),
            part: String::new(),
            background: None,
            decor: Vec::new(),
            placeholders: phs,
        };
        p.layouts = vec![
            layout(vec![ph("title", "T"), ph("body", "A")]),
            layout(vec![ph("obj", "B")]),
        ];
        let got = default_props(&p, 0);
        assert_eq!((got.latin_font.as_str(), got.size), ("A", 1800));
        assert_eq!(got.east_asian_font, "A EA");
        p.slides[0].layout = Some(1);
        assert_eq!(default_props(&p, 0).latin_font, "B");
    }

    /// 足した文字・図形・表・画像・グラフを保存して読み直すと、同じ物が残る（保存の往復）。
    #[test]
    fn insert_tools_save_roundtrip() -> Result<(), String> {
        use ppew_core::package::{Limits, open_package_bytes};
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/basic.pptx");
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let pkg = open_package_bytes(bytes, &Limits::default()).map_err(|e| e.to_string())?;
        let base = ppew_ooxml::load_presentation(&pkg).map_err(|e| e.to_string())?;
        let mut pres = base.clone();
        let mut h = History::new();
        let mut all = vec![
            Insert::Text,
            Insert::Shape(ShapePreset::RightArrow),
            Insert::Table { rows: 2, cols: 3 },
            Insert::Image(check_image(png(2, 1))?),
            Insert::Image(check_image(jpeg(3, 2))?),
        ];
        all.extend(ChartPreset::ALL.map(Insert::Chart));
        let mut added = Vec::new();
        for what in all {
            let (op, i) = insert_op(&pres, 0, what, |n| pkg.contains(n))?;
            h.apply(&mut pres, op).map_err(|e| e.to_string())?;
            added.push(i);
        }
        // 足したグラフの値を右パネルと同じ操作で直す（棒の2つ目の系列の3つ目、散布図の x）。
        let charts: Vec<usize> = added[added.len() - 4..].to_vec();
        for (shape, x) in [(charts[0], false), (charts[3], true)] {
            let op = if x {
                Op::SetChartXValue {
                    shape: ShapeAddr::top(0, shape),
                    series: 1,
                    index: 2,
                    value: Some(9.25),
                }
            } else {
                Op::SetChartValue {
                    shape: ShapeAddr::top(0, shape),
                    series: 1,
                    index: 2,
                    value: Some(9.25),
                }
            };
            h.apply(&mut pres, op).map_err(|e| e.to_string())?;
        }
        let out =
            ppew_ooxml::save_presentation_to_vec(&pkg, &base, &pres).map_err(|e| e.to_string())?;
        let pkg2 = open_package_bytes(out, &Limits::default()).map_err(|e| e.to_string())?;
        let back = ppew_ooxml::load_presentation(&pkg2).map_err(|e| e.to_string())?;
        let shapes = &back.slides[0].shapes;
        let want = &pres.slides[0].shapes;
        let font = |t: &Option<TextBody>| t.as_ref().map(|t| t.paragraphs[0].end_props.clone());
        for i in added {
            let (a, b) = (&shapes[i], &want[i]);
            assert_eq!(a.transform.rect, b.transform.rect, "{}", b.name);
            assert_eq!(a.id, b.id);
            match (&a.kind, &b.kind) {
                (ShapeKind::Geometry(x), ShapeKind::Geometry(y)) => {
                    assert_eq!(x.preset, y.preset);
                    assert_eq!(x.fill, y.fill);
                    let f = font(&y.text);
                    assert!(f.as_ref().is_some_and(|p| !p.latin_font.is_empty()));
                    assert_eq!(font(&x.text), f, "読み直してもフォントが同じ");
                }
                (ShapeKind::Table(x), ShapeKind::Table(y)) => {
                    assert_eq!(x.column_widths, y.column_widths);
                    assert_eq!(x.rows.len(), y.rows.len());
                    let cell = |t: &Table| t.rows[0].cells[0].text.paragraphs[0].end_props.clone();
                    assert_eq!(cell(x), cell(y));
                }
                (ShapeKind::Picture(x), ShapeKind::Picture(y)) => {
                    assert_eq!(x.image.data, y.image.data);
                    let ext = image_ext(&y.image.data).unwrap_or("?");
                    assert!(
                        x.image.part.ends_with(&format!(".{ext}")),
                        "{}",
                        x.image.part
                    );
                }
                (ShapeKind::Chart(x), ShapeKind::Chart(y)) => {
                    assert!(!x.part.is_empty());
                    assert_eq!(x.chart, y.chart, "種類と値が同じ");
                }
                other => return Err(format!("{other:?}")),
            }
        }
        let edited = |i: usize, x: bool| match &want[i].kind {
            ShapeKind::Chart(ChartRef { chart: Some(c), .. }) => {
                let s = &c.series[1];
                if x { s.x_values[2] } else { s.values[2] }
            }
            _ => None,
        };
        assert_eq!(edited(charts[0], false), Some(9.25));
        assert_eq!(edited(charts[3], true), Some(9.25));
        Ok(())
    }

    /// 挿入した枠の EMU を値で固定する（中央寄せと大きさの算術）。
    #[test]
    fn insert_tools_exact_rects() -> Result<(), String> {
        let p = pres(0);
        let rect = |what| -> Result<(i64, i64, i64, i64), String> {
            match insert_op(&p, 0, what, |_| false)?.0 {
                Op::InsertShape { new, .. } => {
                    let r = new.transform.rect;
                    Ok((r.x.0, r.y.0, r.width.0, r.height.0))
                }
                other => Err(format!("{other:?}")),
            }
        };
        assert_eq!(
            rect(Insert::Text)?,
            (3_048_000, 3_058_160, 6_096_000, 741_680)
        );
        assert_eq!(
            rect(Insert::Shape(ShapePreset::Ellipse))?,
            (4_953_000, 2_286_000, 2_286_000, 2_286_000)
        );
        assert_eq!(
            rect(Insert::Table { rows: 3, cols: 4 })?,
            (2_032_000, 2_872_740, 8_128_000, 1_112_520)
        );
        Ok(())
    }

    /// 段落の区切り（RST）・ハフマン表（DHT）の印を飛ばして SOF を見つける。高さ 0 は壊れた画像。
    #[test]
    fn insert_tools_jpeg_markers_and_zero_height() {
        let mut d = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0]; // SOI, APP0
        d.extend_from_slice(&[0xFF, 0xD0]); // RST0（長さなし）
        d.extend_from_slice(&[0xFF, 0xC4, 0, 6, 1, 2, 3, 4]); // DHT は SOF ではない
        d.extend_from_slice(&[0xFF, 0xC0, 0, 11, 8, 0, 200, 1, 44, 1, 1, 0x11, 0]);
        assert_eq!(image_pixels(&d), Some((300, 200)));
        assert_eq!(image_pixels(&gif(16, 0)), None);
        assert_eq!(image_pixels(&gif(1, 1)), Some((1, 1)));
    }

    /// ファイルからの読み込みも、ちょうど上限までは通し、1バイト超えで断る。
    #[test]
    fn insert_tools_read_image_byte_limit() -> Result<(), String> {
        let path = std::env::temp_dir().join(format!("ppew-insert-{}.png", std::process::id()));
        let write = |len: u64| -> std::io::Result<()> {
            std::fs::write(&path, png(1, 1))?;
            std::fs::OpenOptions::new()
                .write(true)
                .open(&path)?
                .set_len(len)
        };
        write(MAX_IMAGE_BYTES).map_err(|e| e.to_string())?;
        let ok = read_image(&path).map(|i| i.data.len() as u64);
        write(MAX_IMAGE_BYTES + 1).map_err(|e| e.to_string())?;
        let over = read_image(&path).map(|i| i.pixels);
        let _ = std::fs::remove_file(&path);
        assert_eq!(ok, Ok(MAX_IMAGE_BYTES));
        assert_eq!(over, Err(MSG_IMAGE_TOO_LARGE));
        Ok(())
    }

    /// グループの中の図形の番号と、塗りの画像・グループの中の画像の部品名も数える。
    #[test]
    fn insert_tools_ids_and_parts_inside_groups() -> Result<(), &'static str> {
        let image = |part: &str| Image {
            part: part.into(),
            data: std::sync::Arc::from(&b""[..]),
        };
        let mut p = pres(1); // id 2
        let mut child = p.slides[0].shapes[0].clone();
        child.id = 40;
        child.kind = ShapeKind::Picture(Picture {
            shown: None,
            line: None,
            descr: String::new(),
            image: image("/ppt/media/ppew-image2.png"),
            crop: [0; 4],
            shadow: None,
            media: None,
        });
        let mut filled = p.slides[0].shapes[0].clone();
        filled.kind = ShapeKind::Geometry(Geometry {
            fill: Some(Fill::Image(image("/ppt/media/ppew-image1.png"))),
            ..Geometry::default()
        });
        let mut group = p.slides[0].shapes[0].clone();
        group.id = 3;
        group.kind = ShapeKind::Group {
            child_rect: Rect::default(),
            children: vec![child],
        };
        p.slides[0].shapes.extend([filled, group]);
        assert_eq!(max_id(&p.slides[0].shapes), 40);
        assert_eq!(
            new_image_part(&p, "png", |_| false),
            "/ppt/media/ppew-image3.png"
        );
        let (op, _) = insert_op(&p, 0, Insert::Text, |_| false)?;
        assert!(matches!(op, Op::InsertShape { new, .. } if new.id == 41));
        Ok(())
    }
}
