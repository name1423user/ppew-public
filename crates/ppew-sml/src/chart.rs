//! シートの中のグラフ（M4-T01）と写真。xl/drawings のアンカーと、xl/charts の部品（ppew-ooxml の
//! `read_chart_part`）・xl/media の画像を読む。写真はグラフと同じ並び・同じ操作（移動・削除・元に戻す）。系列の値は呼ぶたびに `c:f` の今のセルで読み直す（D-051）。
//!
//! 作成・変更・移動・削除は edit/chart.rs（`Edit::AddChart` など）、保存は chart_save.rs。
//! 変えていないグラフの drawing・chart の部品は元のバイトのまま残す。

use crate::{SmlLimits, Value, Workbook};
use ppew_core::model::{Chart, ChartKind, Color};
use ppew_core::package::{Package, resolve_target};
use ppew_ooxml::{SeriesRefs, read_chart_part};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::HashMap;
use std::sync::Arc;

/// 1つの参照で読むセルの数の上限（ちょうどは読む、超えたら保存値に戻す）。
pub const CHART_RANGE_MAX_CELLS: u64 = 100_000;

/// セルの上の位置。行・列は 1 始まり（シートの他の API と同じ。XML の 0 始まりから +1 済み）、
/// オフセットはそのセルの左上からの EMU。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CellAnchor {
    pub row: i32,
    pub col: i32,
    pub row_off: i64,
    pub col_off: i64,
}

/// グラフの置き場所（`xdr:twoCellAnchor` / `oneCellAnchor` / `absoluteAnchor`）。大きさ・位置は EMU。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartAnchor {
    TwoCell { from: CellAnchor, to: CellAnchor },
    OneCell { from: CellAnchor, cx: i64, cy: i64 },
    Absolute { x: i64, y: i64, cx: i64, cy: i64 },
}

/// グラフの中身。
#[derive(Debug, Clone, PartialEq)]
pub enum ChartContent {
    /// 描ける（系列の値はセルの今の値で読み直し済み）。
    Chart(Chart),
    /// 未対応の種類（「未対応のグラフ」の枠を出す）。中身は要素名（`radarChart`、組み合わせは
    /// `barChart+lineChart`、chartex は `cx:chart`）。
    Unsupported(String),
    /// 部品が無い・XML が壊れている（枠を出す。ファイルは開ける）。
    Broken,
    /// 写真（アンカー直下の `xdr:pic`）。
    Picture(SheetPicture),
}

/// 表の上の写真。
#[derive(Clone, PartialEq)]
pub struct SheetPicture {
    /// 画像の中身（向きを EXIF で持つ JPEG は立て直したもの）。部品が無い・読み込みの上限超えは空。
    /// 画面が復号するときは `ppew_core::image::drawable` を通す（GIF は最初のコマだけ）。
    pub data: Arc<[u8]>,
    /// `png`・`jpeg`・`gif`。`None` は表示できない画像（EMF など・壊れたもの・上限超え。ファイルには残る）。
    pub format: Option<&'static str>,
}

impl SheetPicture {
    fn broken() -> Self {
        SheetPicture {
            data: Arc::from([]),
            format: None,
        }
    }

    /// 部品を読む。描けない形式はそのままの中身で `format: None`。
    fn read(pkg: &Package, part: &str) -> Self {
        let Ok(data) = pkg.read_part_shared(part) else {
            return Self::broken();
        };
        match ppew_core::image::check_image(data.to_vec()) {
            Ok(c) => SheetPicture {
                data: c.data,
                format: Some(c.ext),
            },
            Err(_) => SheetPicture { data, format: None },
        }
    }
}

/// 中身の長さだけを出す（画像の中身をログに流さない）。
impl std::fmt::Debug for SheetPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let len = self.data.len();
        write!(f, "SheetPicture({:?}, {len} bytes)", self.format)
    }
}

/// シートの上の1つのグラフ。
#[derive(Debug, Clone, PartialEq)]
pub struct SheetChart {
    pub anchor: ChartAnchor,
    /// グラフの部品名（`/xl/charts/chart1.xml`）・写真の部品名（`/xl/media/image1.png`）。無いときは空。
    pub part: String,
    pub content: ChartContent,
    /// 値の軸の目盛り線があるか（`ppew_core` の `Chart` に欄が無いので、描く側がこれを見る）。
    pub gridlines: bool,
    /// 下の軸・左の軸のタイトル（同じく `Chart` に欄が無い）。
    pub axis_titles: [Option<String>; 2],
}

/// グラフの種類・見た目・データ範囲（`Edit::AddChart`・`Edit::SetChart` の入力。AC-020）。
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSpec {
    /// 棒（縦・横・積み上げ）・折れ線・円・散布図・面。`Unsupported` は断る。
    pub kind: ChartKind,
    /// グラフのタイトル（`None` は無し）。
    pub title: Option<String>,
    /// 凡例を出すか（出すときは右）。
    pub legend: bool,
    /// 値の軸の目盛り線を出すか。円では常に false（軸が無い）。
    pub gridlines: bool,
    /// 横軸（下の軸）のタイトル。円では書かない。
    pub x_title: Option<String>,
    /// 縦軸（左の軸）のタイトル。円では書かない。
    pub y_title: Option<String>,
    /// 系列ごとの色（`None` はテーマの順番の色）。系列より多い分は使わない。
    pub colors: Vec<Option<Color>>,
    /// データ範囲（シート, 範囲）。1行目が系列名、1列目が分類（散布図は x）、残りの列が1列ずつ系列。
    /// 読み込んだグラフでは参照の全部を囲む範囲（1つのシートに収まらなければ `None`）。
    /// 変えたときだけ系列を作り直す（同じなら元の参照のまま）。
    pub data: Option<(u32, (i32, i32, i32, i32))>,
}

/// グラフ1つ分の控え（読み込み時のもの・編集したもの）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StoredChart {
    pub(crate) chart: SheetChart,
    /// 系列ごとの参照（`Chart::series` と同じ並び）。
    pub(crate) refs: Vec<SeriesRefs>,
    /// 編集できる中身（描けるグラフだけ）。
    pub(crate) spec: Option<ChartSpec>,
    /// 開いた時の置き場所（drawing の部品名, その中のグラフのアンカーの番号）。新しいグラフは `None`。
    pub(crate) origin: Option<(String, usize)>,
}

impl ChartContent {
    pub(crate) fn is_picture(&self) -> bool {
        matches!(self, ChartContent::Picture(_))
    }
}

impl Workbook {
    /// シート `sheet` のグラフ・写真（drawing の中の並び順）。範囲外のシートは空。
    /// 系列名・分類・値は `c:f` の今のセルの値（読めない参照は保存値のまま）。
    /// シートの追加・削除・並べ替えの後も、開いた時にそのグラフを持っていたシートに付いて回る。
    pub fn charts(&self, sheet: u32) -> Vec<SheetChart> {
        let Some(list) = self.charts.get(sheet as usize) else {
            return Vec::new();
        };
        list.iter()
            .map(|s| {
                let mut c = s.chart.clone();
                if let ChartContent::Chart(chart) = &mut c.content {
                    self.overlay(chart, &s.refs);
                }
                c
            })
            .collect()
    }

    /// シート `sheet` のグラフの置き場所だけ（`charts` と同じ並び・同じシートの追従）。
    /// `c:f` の範囲を読まないので、表をどこまでスクロールさせるかを決めるのに軽く呼べる。
    pub fn chart_anchors(&self, sheet: u32) -> Vec<ChartAnchor> {
        self.charts
            .get(sheet as usize)
            .map(|list| list.iter().map(|c| c.chart.anchor).collect())
            .unwrap_or_default()
    }

    /// シート `sheet` の `index` 番目のグラフの種類・見た目・データ範囲。描けないグラフ・範囲外は `None`。
    pub fn chart_spec(&self, sheet: u32, index: usize) -> Option<ChartSpec> {
        self.charts.get(sheet as usize)?.get(index)?.spec.clone()
    }

    /// 保存値の上に、参照の今のセルの値を重ねる。
    pub(crate) fn overlay(&self, chart: &mut Chart, refs: &[SeriesRefs]) {
        if let Some(t) = refs
            .iter()
            .find_map(|r| r.cat.as_deref())
            .and_then(|f| self.range_texts(f))
        {
            chart.categories = t;
        }
        for (s, r) in chart.series.iter_mut().zip(refs) {
            if let Some(t) = r.name.as_deref().and_then(|f| self.range_texts(f)) {
                s.name = t.join(" ");
            }
            if let Some(v) = r.val.as_deref().and_then(|f| self.range_numbers(f)) {
                s.values = v;
            }
            // 文字の x（strRef）は保存値も空なので、数値が1つも無ければ空のまま
            if let Some(v) = r.x.as_deref().and_then(|f| self.range_numbers(f))
                && (!s.x_values.is_empty() || v.iter().any(Option::is_some))
            {
                s.x_values = v;
            }
        }
    }

    /// グラフの参照（`c:f`。例 `Data!$B$2:$B$4`、`'My Sheet'!$A$1`）の今の数値。
    /// 数値でないセルは `None`。読めない参照（シートが無い・複数範囲・名前・上限超え）は `None`
    /// （呼び出し側が保存値 `c:numCache` を使う）。並びは行ごと（1行・1列の範囲が普通）。
    pub fn range_numbers(&self, reference: &str) -> Option<Vec<Option<f64>>> {
        let v = self.range_values(reference)?;
        Some(
            v.into_iter()
                .map(|v| match v {
                    // mutants: equivalent — 読み込み・入力・計算のどれでも無限大・NaN は数値のセルにならない（tests/chart_render.rs の chart_render_infinite_cells_are_not_numbers）
                    Value::Number(n) if n.is_finite() => Some(n),
                    _ => None,
                })
                .collect(),
        )
    }

    /// グラフの参照の今の表示文字（分類・系列名用）。読めない参照は `None`。
    pub fn range_texts(&self, reference: &str) -> Option<Vec<String>> {
        let (sheet, (r0, c0, r1, c1)) = self.parse_ref(reference)?;
        Some(
            cells(r0, c0, r1, c1)
                .map(|(r, c)| self.cell_text(sheet, r, c))
                .collect(),
        )
    }

    fn range_values(&self, reference: &str) -> Option<Vec<Value>> {
        let (sheet, (r0, c0, r1, c1)) = self.parse_ref(reference)?;
        Some(
            cells(r0, c0, r1, c1)
                .map(|(r, c)| self.value(sheet, r, c))
                .collect(),
        )
    }

    /// `シート名!範囲` → (シート, 1 始まりの (r0, c0, r1, c1))。
    pub(crate) fn parse_ref(&self, reference: &str) -> Option<(u32, (i32, i32, i32, i32))> {
        let s = reference.trim();
        let (name, range) = s.rsplit_once('!')?;
        // 複数範囲 `(A,B)` は保存値に任せる
        if range.contains(',') || name.starts_with('(') {
            return None;
        }
        let name = match name.strip_prefix('\'').and_then(|n| n.strip_suffix('\'')) {
            Some(q) => q.replace("''", "'"),
            None => name.to_string(),
        };
        let sheet = self.sheet_names().iter().position(|n| *n == name)? as u32;
        let (r0, c0, r1, c1) = crate::print::parse_range(range)?;
        let n = (u64::from(r1 - r0) + 1) * (u64::from(c1 - c0) + 1);
        // 行・列は u32 で読むので、i32 に収まらない番号（`A2147483648`）は範囲外として断る
        let i = |v: u32| i32::try_from(v).ok()?.checked_add(1);
        let (r0, c0, r1, c1) = (i(r0)?, i(c0)?, i(r1)?, i(c1)?);
        if n > CHART_RANGE_MAX_CELLS || !crate::in_grid(r1, c1) {
            return None;
        }
        Some((sheet, (r0, c0, r1, c1)))
    }

    /// 読み込み時に各シートの drawing を読み、グラフの位置と種類を控える。読めない所は飛ばす。
    /// drawing とグラフの部品は部品名ごとに1回だけ読む（同じ部品を何度指しても読み直さない）。
    /// 本全体で `max_charts` 個を超えた分は読まず、写す量が `max_chart_bytes` を超えたグラフは
    /// 「壊れたグラフ」の枠にして、どちらも警告を1つ出す（ファイルの部品はそのまま残る）。
    pub(crate) fn read_charts(&mut self, pkg: &Package, limits: &SmlLimits) {
        // 並びは開いた時のシートの順。以後は edit の renumber_sheets がシートと一緒に動かす
        let Ok(paths) = crate::save::sheet_paths(pkg) else {
            return;
        };
        let mut drawings: HashMap<String, Vec<(ChartAnchor, String, Obj)>> = HashMap::new();
        let mut pictures: HashMap<String, SheetPicture> = HashMap::new();
        let mut parts: HashMap<String, PartRead> = HashMap::new();
        let (mut count, mut bytes, mut over) = (0usize, 0u64, false);
        let mut charts = Vec::with_capacity(paths.len());
        for sheet in &paths {
            let mut out = Vec::new();
            for (_, drawing, ty) in rels(pkg, sheet) {
                if !ty.ends_with("/drawing") {
                    continue;
                }
                let list = drawings
                    .entry(drawing.clone())
                    .or_insert_with(|| drawing_charts(pkg, &drawing));
                for (nth, (anchor, part, obj)) in list.iter().enumerate() {
                    if count >= limits.max_charts {
                        over = true;
                        break;
                    }
                    count += 1;
                    let mut read = if *obj == Obj::Picture {
                        // 同じ部品は1回だけ読んで中身を共有し、上限も1回だけ数える
                        let picture = match pictures.get(part) {
                            Some(p) => p.clone(),
                            None => {
                                let size = pkg.part_size(part).unwrap_or(0);
                                if bytes.saturating_add(size) > limits.max_chart_bytes {
                                    over = true;
                                    SheetPicture::broken()
                                } else {
                                    let p = SheetPicture::read(pkg, part);
                                    bytes += p.data.len() as u64;
                                    pictures.insert(part.clone(), p.clone());
                                    p
                                }
                            }
                        };
                        PartRead {
                            content: ChartContent::Picture(picture),
                            ..PartRead::broken()
                        }
                    } else if part.is_empty() {
                        PartRead::broken()
                    } else if *obj == Obj::Chartex {
                        // chartex（ウォーターフォール・サンバーストなど）は描かない
                        PartRead {
                            content: ChartContent::Unsupported("cx:chart".into()),
                            ..PartRead::broken()
                        }
                    } else {
                        parts
                            .entry(part.clone())
                            .or_insert_with(|| PartRead::read(pkg, part))
                            .clone()
                    };
                    let w = read.weight();
                    if bytes.saturating_add(w) > limits.max_chart_bytes {
                        over = true;
                        read = match read.content {
                            ChartContent::Picture(_) => PartRead {
                                content: ChartContent::Picture(SheetPicture::broken()),
                                ..PartRead::broken()
                            },
                            _ => PartRead::broken(),
                        };
                    } else {
                        bytes += w;
                    }
                    let spec = match &read.content {
                        ChartContent::Chart(chart) => Some(ChartSpec {
                            kind: chart.kind.clone(),
                            title: chart.title.clone(),
                            legend: chart.show_legend,
                            gridlines: read.gridlines,
                            x_title: read.titles.0.clone(),
                            y_title: read.titles.1.clone(),
                            colors: chart.series.iter().map(|s| s.color).collect(),
                            data: self.data_range(&read.refs),
                        }),
                        _ => None,
                    };
                    out.push(StoredChart {
                        chart: SheetChart {
                            anchor: *anchor,
                            part: part.clone(),
                            content: read.content,
                            gridlines: read.gridlines,
                            axis_titles: [read.titles.0.clone(), read.titles.1.clone()],
                        },
                        refs: read.refs,
                        spec,
                        origin: Some((drawing.clone(), nth)),
                    });
                }
            }
            charts.push(out);
        }
        if over {
            self.warnings.push(MSG_TOO_MANY_CHARTS.to_string());
        }
        self.charts = charts;
    }

    /// 参照の全部を囲む範囲。参照が無い・読めない・シートが2つ以上なら `None`。
    fn data_range(&self, refs: &[SeriesRefs]) -> Option<(u32, (i32, i32, i32, i32))> {
        let mut out: Option<(u32, (i32, i32, i32, i32))> = None;
        let all = refs
            .iter()
            .flat_map(|r| [&r.name, &r.cat, &r.val, &r.x])
            .flatten();
        for f in all {
            let (s, (r0, c0, r1, c1)) = self.parse_ref(f)?;
            out = Some(match out {
                None => (s, (r0, c0, r1, c1)),
                Some((t, _)) if t != s => return None,
                Some((t, (a, b, c, d))) => (t, (a.min(r0), b.min(c0), c.max(r1), d.max(c1))),
            });
        }
        out
    }
}

fn cells(r0: i32, c0: i32, r1: i32, c1: i32) -> impl Iterator<Item = (i32, i32)> {
    (r0..=r1).flat_map(move |r| (c0..=c1).map(move |c| (r, c)))
}

/// 部品 `part` の関係（Id → 正規化済みの部品名, 種類）。
pub(crate) fn rels(pkg: &Package, part: &str) -> Vec<(String, String, String)> {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    let Ok(xml) = pkg.read_xml_part(&format!("{dir}/_rels/{file}.rels")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut r = Reader::from_reader(xml.as_slice());
    let mut buf = Vec::new();
    while let Ok(ev) = r.read_event_into(&mut buf) {
        match ev {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"Relationship" => {
                let a = crate::print::attrs(&e);
                let get = |k| crate::print::get(&a, k).map(str::to_string);
                if a.iter().any(|(k, v)| k == "TargetMode" && v == "External") {
                    continue;
                }
                if let (Some(id), Some(t), Some(ty)) = (get("Id"), get("Target"), get("Type"))
                    && let Ok(t) = resolve_target(part, &t)
                {
                    out.push((id, t, ty));
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// グラフが多すぎて一部を読まなかったときの警告。
pub const MSG_TOO_MANY_CHARTS: &str = "グラフ・画像が多すぎるため、一部は表示していません";

/// アンカーの中身。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Obj {
    Chart,
    Chartex,
    Picture,
}

/// drawing の中のグラフ・写真: (位置, 部品名（無ければ空）, 中身)。読めなければ空。
fn drawing_charts(pkg: &Package, drawing: &str) -> Vec<(ChartAnchor, String, Obj)> {
    let Ok(xml) = pkg.read_xml_part(drawing) else {
        return Vec::new();
    };
    // 同じ Id が2つあれば先のもの（前の `find` と同じ）
    let mut targets: HashMap<String, String> = HashMap::new();
    for (id, t, _) in rels(pkg, drawing) {
        targets.entry(id).or_insert(t);
    }
    anchors(&xml)
        .into_iter()
        .map(|(a, rid, cx)| (a, targets.get(&rid).cloned().unwrap_or_default(), cx))
        .collect()
}

/// グラフの部品1つを読んだもの（部品名ごとに1回読んで、アンカーごとに写す）。
#[derive(Clone)]
struct PartRead {
    content: ChartContent,
    refs: Vec<SeriesRefs>,
    /// 軸のタイトル（横, 縦）。描けるグラフだけ読む。
    titles: (Option<String>, Option<String>),
    gridlines: bool,
}

impl PartRead {
    fn broken() -> Self {
        PartRead {
            content: ChartContent::Broken,
            refs: Vec::new(),
            titles: (None, None),
            gridlines: false,
        }
    }

    fn read(pkg: &Package, part: &str) -> Self {
        let (content, refs) = chart_content(pkg, part);
        let xml = match content {
            ChartContent::Chart(_) => pkg.read_xml_part(part).ok(),
            _ => None,
        };
        let titles = xml
            .as_deref()
            .map(crate::chart_save::axis_titles)
            .unwrap_or_default();
        let gridlines = xml
            .as_deref()
            .is_some_and(crate::chart_save::value_gridlines);
        PartRead {
            content,
            refs,
            titles,
            gridlines,
        }
    }

    /// 写すときのおおよそのバイト数（点 16 バイト・文字はそのバイト数・1つにつき 256 の固定分）。
    fn weight(&self) -> u64 {
        let text = |s: &Option<String>| s.as_ref().map_or(0, String::len);
        let refs: usize = self
            .refs
            .iter()
            .map(|r| text(&r.name) + text(&r.cat) + text(&r.val) + text(&r.x) + 64)
            .sum();
        let content = match &self.content {
            ChartContent::Chart(c) => {
                text(&c.title)
                    + c.categories.iter().map(|s| s.len() + 24).sum::<usize>()
                    + c.series
                        .iter()
                        .map(|s| s.name.len() + 64 + 16 * (s.values.len() + s.x_values.len()))
                        .sum::<usize>()
            }
            ChartContent::Unsupported(k) => k.len(),
            // 写真の中身は共有するので、読んだときに1回だけ数える（`read_charts`）
            ChartContent::Broken | ChartContent::Picture(_) => 0,
        };
        (256 + refs + content + text(&self.titles.0) + text(&self.titles.1)) as u64
    }
}

/// グラフの部品を読む。描けるのは棒・折れ線・円・散布図・面の1種類だけのもの。
/// 組み合わせ（plotArea に複数のグラフ要素）と 3D は要素名で未対応の枠にする。
fn chart_content(pkg: &Package, part: &str) -> (ChartContent, Vec<SeriesRefs>) {
    let Ok((chart, refs, kinds)) = read_chart_part(pkg, part) else {
        return (ChartContent::Broken, Vec::new());
    };
    let unsupported = |k: String| (ChartContent::Unsupported(k), Vec::new());
    if kinds.len() > 1 {
        return unsupported(kinds.join("+"));
    }
    if let Some(k) = kinds.iter().find(|k| k.contains("3D")) {
        return unsupported(k.clone());
    }
    if let ChartKind::Unsupported(k) = &chart.kind {
        return unsupported(k.clone());
    }
    (ChartContent::Chart(chart), refs)
}

/// drawing の中のアンカーのうちグラフか写真（直下の `xdr:pic` の `r:embed`。`r:link` の外部画像は
/// 読まない）のもの: (位置, r:id, 中身)。壊れた所で読むのをやめる。chart_save の `chart_anchors` と
/// 同じ数え方にする。
fn anchors(xml: &[u8]) -> Vec<(ChartAnchor, String, Obj)> {
    #[derive(Default)]
    struct Cur {
        kind: String,
        from: CellAnchor,
        to: CellAnchor,
        ext: (i64, i64),
        pos: (i64, i64),
        rid: Option<(String, bool)>,
        /// 直下の pic の r:embed。
        embed: Option<String>,
        /// pic の `spPr` の大きさ。
        size: (i64, i64),
        /// 列幅・行高を変えても伸ばさない置き方（`editAs` が oneCell・absolute）。
        fixed: bool,
    }
    let mut out = Vec::new();
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let (mut cur, mut path, mut uri) = (None::<Cur>, Vec::<String>::new(), String::new());
    while let Ok(ev) = r.read_event_into(&mut buf) {
        let mut closed = None;
        match ev {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                let a = crate::print::attrs(e);
                let num = |k| crate::print::get(&a, k).and_then(|v| v.parse::<i64>().ok());
                let is_anchor = matches!(
                    name.as_str(),
                    "twoCellAnchor" | "oneCellAnchor" | "absoluteAnchor"
                );
                if cur.is_none() && is_anchor {
                    cur = Some(Cur {
                        kind: name.clone(),
                        fixed: crate::print::get(&a, "editAs")
                            .is_some_and(|v| v == "oneCell" || v == "absolute"),
                        ..Default::default()
                    });
                } else if let Some(c) = cur.as_mut() {
                    let direct = path.last().is_some_and(|p| *p == c.kind);
                    let (x, y) = match name.as_str() {
                        "ext" => ("cx", "cy"),
                        _ => ("x", "y"),
                    };
                    let pair = (num(x).unwrap_or(0), num(y).unwrap_or(0));
                    match name.as_str() {
                        "ext" if direct => c.ext = pair,
                        "pos" if direct => c.pos = pair,
                        "graphicData" => uri = crate::print::get(&a, "uri").unwrap_or("").into(),
                        // mc:Fallback の中は代わりの絵なので見ない
                        "chart" if c.rid.is_none() && !path.iter().any(|p| p == "Fallback") => {
                            if let Some(id) = crate::print::get(&a, "id") {
                                c.rid = Some((id.to_string(), uri.contains("chartex")));
                            }
                        }
                        _ => {}
                    }
                    // アンカーの直下からの並びが `tail` か
                    let under = |tail: &[&str]| {
                        path.len() > tail.len()
                            && path[path.len() - tail.len() - 1] == c.kind
                            && path[path.len() - tail.len()..].iter().eq(tail)
                    };
                    if name == "blip"
                        && c.embed.is_none()
                        && under(&["pic", "blipFill"])
                        && !path.iter().any(|p| p == "Fallback")
                    {
                        c.embed = crate::print::get(&a, "embed").map(str::to_string);
                    }
                    if name == "ext" && under(&["pic", "spPr", "xfrm"]) {
                        c.size = (num("cx").unwrap_or(0), num("cy").unwrap_or(0));
                    }
                }
                if matches!(ev, Event::Empty(_)) {
                    closed = Some(name);
                } else {
                    path.push(name);
                }
            }
            Event::Text(ref t) => {
                if let (Some(c), [.., p, leaf]) = (cur.as_mut(), path.as_slice()) {
                    let target = match p.as_str() {
                        "from" => Some(&mut c.from),
                        "to" => Some(&mut c.to),
                        _ => None,
                    };
                    let v = String::from_utf8_lossy(t)
                        .trim()
                        .parse::<i64>()
                        .unwrap_or(0);
                    if let Some(target) = target {
                        match leaf.as_str() {
                            "row" => target.row = v.clamp(0, 1_048_575) as i32 + 1,
                            "col" => target.col = v.clamp(0, 16_383) as i32 + 1,
                            "rowOff" => target.row_off = v,
                            "colOff" => target.col_off = v,
                            _ => {}
                        }
                    }
                }
            }
            Event::End(_) => closed = path.pop(),
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
        // アンカーの終わり: グラフか写真を含むものだけ残す
        if closed.is_some()
            && closed == cur.as_ref().map(|c| c.kind.clone())
            && let Some(c) = cur.take()
            && let Some((rid, obj)) = match (&c.rid, &c.embed) {
                (Some((id, true)), _) => Some((id.clone(), Obj::Chartex)),
                (Some((id, false)), _) => Some((id.clone(), Obj::Chart)),
                (None, Some(id)) => Some((id.clone(), Obj::Picture)),
                (None, None) => None,
            }
        {
            // セルに合わせて伸ばさない写真は、大きさを持つ1セルの置き方にする
            let fixed = obj == Obj::Picture && c.fixed && c.size.0 > 0 && c.size.1 > 0;
            let anchor = match c.kind.as_str() {
                "twoCellAnchor" if fixed => ChartAnchor::OneCell {
                    from: c.from,
                    cx: c.size.0,
                    cy: c.size.1,
                },
                "twoCellAnchor" => ChartAnchor::TwoCell {
                    from: c.from,
                    to: c.to,
                },
                "oneCellAnchor" => ChartAnchor::OneCell {
                    from: c.from,
                    cx: c.ext.0,
                    cy: c.ext.1,
                },
                _ => ChartAnchor::Absolute {
                    x: c.pos.0,
                    y: c.pos.1,
                    cx: c.ext.0,
                    cy: c.ext.1,
                },
            };
            out.push((anchor, rid, obj));
        }
    }
    out
}

/// テスト用: 読み込みで数えるグラフのアンカーの r:id（chart_save の数え方と比べる）。
#[cfg(test)]
pub(crate) fn tests_anchor_ids(xml: &[u8]) -> Vec<String> {
    anchors(xml).into_iter().map(|(_, rid, _)| rid).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = r#"<xdr:twoCellAnchor><xdr:from><xdr:col>2</xdr:col><xdr:colOff>5</xdr:colOff><xdr:row>3</xdr:row><xdr:rowOff>7</xdr:rowOff></xdr:from><xdr:to><xdr:col>x</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>-4</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:graphicFrame><a:graphic><a:graphicData uri="u"><c:chart r:id="rId1"/></a:graphicData></a:graphic></xdr:graphicFrame></xdr:twoCellAnchor>"#;

    #[test]
    fn chart_render_broken_drawing_keeps_earlier_anchors() {
        let xml = format!("<xdr:wsDr>{A}<xdr:twoCellAnchor><xdr:from></xdr:to>{A}");
        let got = anchors(xml.as_bytes());
        let from = CellAnchor {
            row: 4,
            col: 3,
            row_off: 7,
            col_off: 5,
        };
        // 数でない・負の行列は 1 に寄せる
        let to = CellAnchor {
            row: 1,
            col: 1,
            row_off: 0,
            col_off: 0,
        };
        assert_eq!(
            got,
            vec![(ChartAnchor::TwoCell { from, to }, "rId1".into(), Obj::Chart)]
        );
    }

    #[test]
    fn chart_render_huge_cell_index_is_clamped_to_grid() {
        let xml = A.replace(">2</xdr:col>", ">99999999</xdr:col>");
        let xml = xml.replace(">3</xdr:row>", ">99999999</xdr:row>");
        let got = anchors(format!("<w>{xml}</w>").as_bytes());
        let Some((ChartAnchor::TwoCell { from, .. }, _, _)) = got.first() else {
            panic!("{got:?}");
        };
        assert_eq!((from.row, from.col), (1_048_576, 16_384));
    }

    fn frame(rid: &str) -> String {
        format!(
            r#"<xdr:graphicFrame><a:graphic><a:graphicData uri="u"><c:chart r:id="{rid}"/></a:graphicData></a:graphic></xdr:graphicFrame>"#
        )
    }

    #[test]
    fn chart_render_chart_outside_an_anchor_is_not_read() {
        let xml = format!("<xdr:wsDr>{}</xdr:wsDr>", frame("rId1"));
        assert_eq!(anchors(xml.as_bytes()), vec![]);
    }

    #[test]
    fn chart_render_absolute_anchor_uses_only_its_own_pos_and_ext() {
        // graphicFrame の中の pos・ext（xfrm）はアンカーの位置ではない
        let inner = r#"<xdr:graphicFrame><xdr:xfrm><a:pos x="9" y="9"/><a:ext cx="9" cy="9"/></xdr:xfrm><a:graphic><a:graphicData uri="u"><c:chart r:id="rId1"/></a:graphicData></a:graphic></xdr:graphicFrame>"#;
        let xml = format!(
            r#"<xdr:wsDr><xdr:absoluteAnchor><xdr:pos x="1" y="2"/><xdr:ext cx="3" cy="4"/>{inner}</xdr:absoluteAnchor></xdr:wsDr>"#
        );
        let want = ChartAnchor::Absolute {
            x: 1,
            y: 2,
            cx: 3,
            cy: 4,
        };
        assert_eq!(
            anchors(xml.as_bytes()),
            vec![(want, "rId1".into(), Obj::Chart)]
        );
    }

    #[test]
    fn chart_render_first_chart_wins_and_fallback_is_ignored() {
        let one = |inner: &str| {
            let a = A.replace(&frame("rId1"), inner);
            tests_anchor_ids(format!("<xdr:wsDr>{a}</xdr:wsDr>").as_bytes())
        };
        let two = format!("{}{}", frame("rA"), frame("rB"));
        assert_eq!(one(&two), vec!["rA".to_string()]);
        // mc:Fallback の中のグラフだけなら、グラフのアンカーではない
        let fallback = format!(
            "<mc:AlternateContent><mc:Choice><xdr:sp/></mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>",
            frame("rF")
        );
        assert_eq!(one(&fallback), Vec::<String>::new());
    }

    #[test]
    fn chart_render_part_weight_is_fixed() {
        let s = |t: &str| Some(t.to_string());
        let read = PartRead {
            content: ChartContent::Chart(Chart {
                title: s("T"),
                categories: vec!["c1".into()],
                series: vec![ppew_core::model::ChartSeries {
                    name: "s".into(),
                    values: vec![Some(1.0), None],
                    x_values: vec![Some(2.0)],
                    color: None,
                }],
                ..Chart::default()
            }),
            refs: vec![SeriesRefs {
                name: s("ab"),
                cat: s("abc"),
                val: s("abcd"),
                x: s("abcde"),
            }],
            titles: (s("x"), s("yy")),
            gridlines: true,
        };
        // 256 + 参照 (2+3+4+5+64) + 題 1 + 分類 (2+24) + 系列 (1+64+16*3) + 軸の題 1+2
        assert_eq!(read.weight(), 256 + 78 + 1 + 26 + 113 + 1 + 2);
        assert_eq!(PartRead::broken().weight(), 256);
    }

    #[test]
    fn chart_render_data_range_over_two_sheets_is_none() {
        let mut wb = crate::tests::blank();
        let (second, _) = wb.model.new_sheet();
        let r = |name: &str, cat: &str, val: &str| SeriesRefs {
            name: Some(name.into()),
            cat: Some(cat.into()),
            val: Some(val.into()),
            x: None,
        };
        let one = r("Sheet1!B1", "Sheet1!A2:A4", "Sheet1!B2:B4");
        assert_eq!(wb.data_range(&[one]), Some((0, (1, 1, 4, 2))));
        let two = r("Sheet1!B1", "Sheet1!A2:A4", &format!("{second}!B2:B4"));
        assert_eq!(wb.data_range(&[two]), None);
    }
}
