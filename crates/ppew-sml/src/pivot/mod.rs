//! ピボットテーブル（M4-T03）。pivotTable・pivotCacheDefinition・pivotCacheRecords の部品を読む。
//!
//! IronCalc 0.9.1 はピボットの部品を読まない（出力のセルは普通の値として sheetData から入る）。
//! 変えていない表とキャッシュは保存で触らない（部品は元のバイトのまま）。変えたものの書き直しは
//! write.rs（SH-M5-1f）。集計と表の形は calc.rs（SH-M4-4）、「更新」とフィールドの差し替えの操作は
//! edit/pivot.rs。
//!
//! 上限を超えた・壊れたピボットは読まずに警告を出し、ファイルは開く（表示は保存されたセルの値のまま）。

use crate::chart::rels;
use crate::print::{Attrs, attrs, get, parse_range};
use crate::{CellRange, SmlLimits, Workbook};
use ppew_core::package::Package;
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::HashMap;
use std::sync::Arc;

mod calc;
mod write;
pub(crate) use calc::iso_date;
pub use calc::{PivotGrid, date_label, pivot_grid};
pub(crate) use calc::{build_cache, source_fits};
pub(crate) use write::pivot_changes;

/// キャッシュの値（共有項目とレコードの1つ）。
#[derive(Debug, Clone, PartialEq)]
pub enum CacheValue {
    /// `<m/>`（空）。
    Missing,
    Number(f64),
    Text(String),
    Bool(bool),
    /// `#N/A` などの表記。
    Error(String),
    /// `<d v="2024-01-31T00:00:00"/>` の文字のまま。
    Date(String),
}

/// キャッシュのフィールド（元データの1列）。
#[derive(Debug, Clone, PartialEq)]
pub struct CacheField {
    pub name: String,
    /// 共有項目（`sharedItems` の子）。レコードの `<x v>` と pivotField の `<item x>` はこの番号。
    pub items: Vec<CacheValue>,
}

/// 元データの場所（`cacheSource`）。
#[derive(Debug, Clone, PartialEq)]
pub enum CacheSource {
    /// `worksheetSource` の `sheet`・`ref`（`ref` は `A1:C5` の形のまま）。
    Range { sheet: String, range: String },
    /// `worksheetSource` の `name`（テーブル・名前）。
    Name(String),
    /// 外部・統合など（`cacheSource` の `type`）。
    Other(String),
}

/// ピボットのキャッシュ（pivotCacheDefinition と pivotCacheRecords）。
#[derive(Debug, Clone, PartialEq)]
pub struct PivotCache {
    /// 定義の部品名（`/xl/pivotCache/pivotCacheDefinition1.xml`）。
    pub part: String,
    pub source: CacheSource,
    pub fields: Vec<CacheField>,
    /// レコード（行ごと、`fields` と同じ並び）。`<x>` は共有項目の値に置き換え済み。
    /// 計算フィールド・グループ（`databaseField="0"`）の欄は `Missing`。
    pub records: Vec<Vec<CacheValue>>,
}

/// 行・列に置いたもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisField {
    /// キャッシュのフィールドの番号。
    Field(u32),
    /// 値（`<field x="-2"/>`。値が2つ以上のときの「Σ 値」）。
    Values,
}

/// フィルター（`pageField`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageField {
    pub field: u32,
    /// 選んだ共有項目の番号。無ければ「すべて」。
    pub item: Option<u32>,
}

/// 値の集計の種類（`dataField` の `subtotal`。無ければ合計）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subtotal {
    Sum,
    Count,
    Average,
    Max,
    Min,
    /// その他（`product`・`countNums`・`stdDev` など）の名前のまま。
    Other(String),
}

/// 値（`dataField`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataField {
    pub name: String,
    pub field: u32,
    pub subtotal: Subtotal,
}

/// 表の形と見出し（`pivotTableDefinition` の属性。ECMA-376 Part 1 §18.10.1.73）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PivotLayout {
    /// コンパクト形式（行のフィールドを1列に並べる）。`compact`、既定は true。
    pub compact: bool,
    /// アウトライン形式（`compact="0"` のとき、行のフィールドを別の列にし小計を上に出す）。
    /// `outline`、既定は false。どちらでもなければ表形式（小計を下に出す）。
    pub outline: bool,
    /// 行の総計（`rowGrandTotals`、既定 true。表の下の「総計」の行）。
    pub row_grand_totals: bool,
    /// 列の総計（`colGrandTotals`、既定 true。表の右の「総計」の列）。
    pub col_grand_totals: bool,
    /// `rowHeaderCaption`（無ければ「行ラベル」）。
    pub row_header_caption: Option<String>,
    /// `colHeaderCaption`（無ければ「列ラベル」）。
    pub col_header_caption: Option<String>,
    /// `grandTotalCaption`（無ければ「総計」）。
    pub grand_total_caption: Option<String>,
    /// `dataCaption`（無ければ「値」）。
    pub data_caption: Option<String>,
}

impl Default for PivotLayout {
    fn default() -> Self {
        PivotLayout {
            compact: true,
            outline: false,
            row_grand_totals: true,
            col_grand_totals: true,
            row_header_caption: None,
            col_header_caption: None,
            grand_total_caption: None,
            data_caption: None,
        }
    }
}

/// シートの上の1つのピボットテーブル。
#[derive(Debug, Clone)]
pub struct PivotTable {
    /// 部品名（`/xl/pivotTables/pivotTable1.xml`）。
    pub part: String,
    pub name: String,
    /// 置き場所（`location` の `ref`）。
    pub location: CellRange,
    /// `location` の `firstHeaderRow`・`firstDataRow`・`firstDataCol`（置き場所の左上からの 0 始まり）。
    pub first_header_row: u32,
    pub first_data_row: u32,
    pub first_data_col: u32,
    pub rows: Vec<AxisField>,
    pub cols: Vec<AxisField>,
    pub pages: Vec<PageField>,
    pub data: Vec<DataField>,
    /// フィールドごと（キャッシュのフィールドと同じ並び）の隠した共有項目の番号（`<item h="1">`）。
    pub hidden: Vec<Vec<u32>>,
    /// フィールドごとの項目の並び（`pivotField` の `<item x>` の順の共有項目の番号）。
    /// ここに無い項目は昇順で後ろに並ぶ。
    pub order: Vec<Vec<u32>>,
    /// フィールドごとの小計の有無（`pivotField` の `defaultSubtotal`、既定 true）。
    pub subtotals: Vec<bool>,
    pub layout: PivotLayout,
    /// 同じキャッシュを使う表どうしで共有する。
    pub cache: Arc<PivotCache>,
}

/// キャッシュは同じ `Arc` なら中身を比べない（保存のたびに全レコードを比べない）。
/// 欄を足したらここも足す（分解で漏れをコンパイラが教える）。
impl PartialEq for PivotTable {
    fn eq(&self, o: &Self) -> bool {
        let PivotTable {
            part,
            name,
            location,
            first_header_row,
            first_data_row,
            first_data_col,
            rows,
            cols,
            pages,
            data,
            hidden,
            order,
            subtotals,
            layout,
            cache,
        } = self;
        *part == o.part
            && *name == o.name
            && *location == o.location
            && *first_header_row == o.first_header_row
            && *first_data_row == o.first_data_row
            && *first_data_col == o.first_data_col
            && *rows == o.rows
            && *cols == o.cols
            && *pages == o.pages
            && *data == o.data
            && *hidden == o.hidden
            && *order == o.order
            && *subtotals == o.subtotals
            && *layout == o.layout
            && (Arc::ptr_eq(cache, &o.cache) || **cache == *o.cache)
    }
}

impl Workbook {
    /// シート `sheet` のピボットテーブル（シートの関係の並び）。範囲外のシートは空。
    pub fn pivots(&self, sheet: u32) -> &[PivotTable] {
        self.pivots.get(sheet as usize).map_or(&[], Vec::as_slice)
    }

    /// 読み込み時に各シートのピボットを読む。読めない表は飛ばして警告を1つ出す。
    pub(crate) fn read_pivots(&mut self, pkg: &Package, l: &SmlLimits) {
        let Ok(paths) = crate::save::sheet_paths(pkg) else {
            return;
        };
        let mut caches = HashMap::new();
        let mut budget = Budget::new(l);
        let mut broken = false;
        // 同じ表の部品を指す関係が複数あっても1回だけ読む（部品名ごと）
        let mut seen = std::collections::HashSet::new();
        let mut all = Vec::with_capacity(paths.len());
        for sheet in &paths {
            let mut list = Vec::new();
            for (_, part, ty) in rels(pkg, sheet) {
                if !ty.ends_with("/pivotTable") || !seen.insert(part.clone()) {
                    continue;
                }
                match read_table(pkg, &part, l, &mut caches, &mut budget) {
                    Some(t) => list.push(t),
                    None => broken = true,
                }
            }
            all.push(list);
        }
        self.pivots = all;
        self.mark_pivots_open();
        if broken {
            self.warnings.push(
                "ピボットテーブルの一部を読めませんでした（表示は保存された値のまま）".into(),
            );
        }
    }
}

type Caches = HashMap<String, Option<Arc<PivotCache>>>;

/// read_pivots 全体で1つの予算（security H-3）。キャッシュや表を分けても合計で切る。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Budget {
    /// 残りの値の数（共有項目・レコードの値・表ごとのフィールドの欄）。最初は `max_cells`。
    cells: u64,
    /// `<x>` で共有項目から写す文字の残りのバイト。最初は `max_cells`×16（値1つ 16 バイトの見込み）。
    copied: u64,
}

impl Budget {
    fn new(l: &SmlLimits) -> Self {
        Budget {
            cells: l.max_cells,
            copied: l.max_cells.saturating_mul(16),
        }
    }

    /// 値を `n` 個使う。足りなければ None（使った分は戻さない）。
    fn take(&mut self, n: u64) -> Option<()> {
        self.cells = self.cells.checked_sub(n)?;
        Some(())
    }
}

fn read_table(
    pkg: &Package,
    part: &str,
    l: &SmlLimits,
    caches: &mut Caches,
    budget: &mut Budget,
) -> Option<PivotTable> {
    let cache_part = rels(pkg, part)
        .into_iter()
        .find(|(_, _, ty)| ty.ends_with("/pivotCacheDefinition"))?
        .1;
    let cache = caches
        .entry(cache_part.clone())
        .or_insert_with(|| read_cache(pkg, &cache_part, l, budget).map(Arc::new))
        .clone()?;
    // 表ごとにフィールドの数だけの欄（hidden・order・subtotals）を作る。キャッシュを共有しても表ごとに数える
    budget.take(cache.fields.len().max(1) as u64)?;
    let xml = pkg.read_xml_part(part).ok()?;
    parse_table(&xml, part, cache, budget).filter(|t| location_fits(t.location, l))
}

/// 置き場所（1 始まり）が行・列の上限に収まり、面積が `max_cells` 以下か（M4）。
fn location_fits((r0, c0, r1, c1): crate::CellRange, l: &SmlLimits) -> bool {
    // parse_table が 1 ≦ r0 ≦ r1 ≦ i32::MAX を保証する（列も同じ）
    let len = |a: i32, b: i32| (b - a + 1) as u64;
    r1 as u64 <= l.max_rows
        && c1 as u64 <= l.max_cols
        && len(r0, r1).saturating_mul(len(c0, c1)) <= l.max_cells
}

/// 共有項目・レコードの1つ。値の要素でなければ `Some(None)`、壊れていれば `None`。
fn value(name: &str, a: &Attrs) -> Option<Option<CacheValue>> {
    let v = || get(a, "v").map(str::to_string);
    Some(Some(match name {
        "m" => CacheValue::Missing,
        "n" => CacheValue::Number(v()?.trim().parse().ok()?),
        "s" => CacheValue::Text(v()?),
        "b" => CacheValue::Bool(matches!(v()?.as_str(), "1" | "true")),
        "e" => CacheValue::Error(v()?),
        "d" => CacheValue::Date(v()?),
        _ => return Some(None),
    }))
}

/// `1`・`true` か `0`・`false` の属性。無いか読めなければ `default`。
fn flag(a: &Attrs, k: &str, default: bool) -> bool {
    match get(a, k) {
        Some("1" | "true") => true,
        Some("0" | "false") => false,
        _ => default,
    }
}

fn index(a: &Attrs, k: &str) -> Option<u32> {
    get(a, k)?.trim().parse().ok()
}

/// XML を読み、開始・空の要素ごとに `f(要素名, Some(属性), 親の並び)`、終わりごとに
/// `f(要素名, None, 親の並び)` を呼ぶ。`f` が `None` を返すか XML が壊れていれば `None`。
fn walk(
    xml: &[u8],
    mut f: impl FnMut(&str, Option<&Attrs>, &[String]) -> Option<()>,
) -> Option<()> {
    let mut r = Reader::from_reader(xml);
    let (mut buf, mut path) = (Vec::new(), Vec::<String>::new());
    loop {
        match r.read_event_into(&mut buf).ok()? {
            Event::Start(e) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                f(&name, Some(&attrs(&e)), &path)?;
                path.push(name);
            }
            Event::Empty(e) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                f(&name, Some(&attrs(&e)), &path)?;
                f(&name, None, &path)?;
            }
            Event::End(_) => {
                let name = path.pop()?;
                f(&name, None, &path)?;
            }
            // 閉じていない要素が残ったまま終わるのは壊れている
            Event::Eof => return path.is_empty().then_some(()),
            _ => {}
        }
        buf.clear();
    }
}

fn read_cache(pkg: &Package, part: &str, l: &SmlLimits, budget: &mut Budget) -> Option<PivotCache> {
    let xml = pkg.read_xml_part(part).ok()?;
    let (mut cache, db) = parse_cache(&xml, part, l, budget)?;
    let records = rels(pkg, part)
        .into_iter()
        .find(|(_, _, ty)| ty.ends_with("/pivotCacheRecords"));
    // saveData="0" などでレコードの部品が無ければレコードは空
    if let Some((_, rp, _)) = records {
        let xml = pkg.read_xml_part(&rp).ok()?;
        cache.records = read_records(&xml, &cache.fields, &db, l, budget)?;
    }
    Some(cache)
}

/// pivotCacheDefinition を読む。各フィールドがレコードに入るか（`databaseField`）も返す。
fn parse_cache(
    xml: &[u8],
    part: &str,
    l: &SmlLimits,
    budget: &mut Budget,
) -> Option<(PivotCache, Vec<bool>)> {
    let mut cache = PivotCache {
        part: part.to_string(),
        source: CacheSource::Other(String::new()),
        fields: Vec::new(),
        records: Vec::new(),
    };
    let mut db = Vec::<bool>::new();
    walk(xml, |name, a, path| {
        let Some(a) = a else { return Some(()) };
        match name {
            "cacheSource" => {
                cache.source = CacheSource::Other(get(a, "type").unwrap_or("").into());
            }
            "worksheetSource" => {
                cache.source = match (get(a, "name"), get(a, "sheet"), get(a, "ref")) {
                    (Some(n), _, _) => CacheSource::Name(n.into()),
                    (_, Some(s), Some(r)) => CacheSource::Range {
                        sheet: s.into(),
                        range: r.into(),
                    },
                    _ => return None,
                };
            }
            "cacheField" => {
                if cache.fields.len() as u64 >= l.max_cols {
                    return None;
                }
                cache.fields.push(CacheField {
                    name: get(a, "name").unwrap_or("").into(),
                    items: Vec::new(),
                });
                db.push(get(a, "databaseField") != Some("0"));
            }
            // fieldGroup の groupItems の中は共有項目ではない
            _ if path.last().is_some_and(|p| p == "sharedItems") => {
                if let Some(v) = value(name, a)? {
                    budget.take(1)?;
                    cache.fields.last_mut()?.items.push(v);
                }
            }
            _ => {}
        }
        Some(())
    })?;
    Some((cache, db))
}

fn read_records(
    xml: &[u8],
    fields: &[CacheField],
    db: &[bool],
    l: &SmlLimits,
    budget: &mut Budget,
) -> Option<Vec<Vec<CacheValue>>> {
    // レコードの j 番目の値 → フィールドの番号
    let cols: Vec<usize> = (0..db.len()).filter(|&i| db[i]).collect();
    let per = fields.len().max(1) as u64;
    // H5: `<x>` は共有項目の文字を写すので、短い XML で大きな文字を何度も複製できる。
    // 写した文字の合計は budget.copied（全キャッシュで1つ）まで
    let mut out: Vec<Vec<CacheValue>> = Vec::new();
    let (mut cur, mut j) = (Vec::new(), 0usize);
    walk(xml, |name, a, path| {
        let Some(a) = a else {
            if name == "r" {
                // 値の数がフィールドと合わないレコードは壊れている
                (j == cols.len()).then_some(())?;
                out.push(std::mem::take(&mut cur));
            }
            return Some(());
        };
        if name == "r" {
            if (out.len() as u64) >= l.max_rows {
                return None;
            }
            budget.take(per)?;
            cur = vec![CacheValue::Missing; fields.len()];
            j = 0;
            return Some(());
        }
        if path.last().map(String::as_str) != Some("r") {
            return Some(());
        }
        let &col = cols.get(j)?;
        let v = if name == "x" {
            let field = fields.get(col)?;
            let v = field.items.get(index(a, "v")? as usize)?;
            if let CacheValue::Text(s) | CacheValue::Error(s) | CacheValue::Date(s) = v {
                budget.copied = budget.copied.checked_sub(s.len() as u64)?;
            }
            v.clone()
        } else {
            value(name, a)??
        };
        *cur.get_mut(col)? = v;
        j += 1;
        Some(())
    })?;
    Some(out)
}

fn parse_table(
    xml: &[u8],
    part: &str,
    cache: Arc<PivotCache>,
    budget: &mut Budget,
) -> Option<PivotTable> {
    let n = cache.fields.len();
    let mut t = PivotTable {
        part: part.to_string(),
        name: String::new(),
        location: (0, 0, 0, 0),
        first_header_row: 0,
        first_data_row: 0,
        first_data_col: 0,
        rows: Vec::new(),
        cols: Vec::new(),
        pages: Vec::new(),
        data: Vec::new(),
        hidden: vec![Vec::new(); n],
        order: vec![Vec::new(); n],
        subtotals: vec![true; n],
        layout: PivotLayout::default(),
        cache: cache.clone(),
    };
    let (mut has_location, mut field_no) = (false, None::<usize>);
    // pivotField ごとの `<item>` の並び（x。小計の行は None）。pageField の item はこの並びの位置
    let mut field_items: Vec<Option<Vec<Option<u32>>>> = vec![None; n];
    let mut pages = Vec::new();
    let field = |a: &Attrs, k| index(a, k).filter(|&i| (i as usize) < n);
    walk(xml, |name, a, path| {
        let Some(a) = a else { return Some(()) };
        let parent = path.last().map(String::as_str);
        match (name, parent) {
            ("pivotTableDefinition", _) => {
                t.name = get(a, "name").unwrap_or("").into();
                let l = &mut t.layout;
                l.compact = flag(a, "compact", true);
                l.outline = flag(a, "outline", false);
                l.row_grand_totals = flag(a, "rowGrandTotals", true);
                l.col_grand_totals = flag(a, "colGrandTotals", true);
                let text = |k| get(a, k).map(str::to_string);
                l.row_header_caption = text("rowHeaderCaption");
                l.col_header_caption = text("colHeaderCaption");
                l.grand_total_caption = text("grandTotalCaption");
                l.data_caption = text("dataCaption");
            }
            ("location", _) => {
                let (r0, c0, r1, c1) = parse_range(get(a, "ref")?)?;
                // i32 に入らない行・列は壊れている（大きさの上限は read_table の location_fits）
                let i = |v: u32| i32::try_from(v).ok()?.checked_add(1);
                t.location = (i(r0)?, i(c0)?, i(r1)?, i(c1)?);
                t.first_header_row = index(a, "firstHeaderRow")?;
                t.first_data_row = index(a, "firstDataRow")?;
                t.first_data_col = index(a, "firstDataCol")?;
                has_location = true;
            }
            ("pivotField", _) => {
                budget.take(1)?;
                let i = field_no.map_or(0, |i| i + 1);
                field_no = Some(i);
                if let Some(s) = t.subtotals.get_mut(i) {
                    *s = flag(a, "defaultSubtotal", true);
                }
            }
            ("item", _) if path.iter().any(|p| p == "pivotField") => {
                budget.take(1)?;
                if let Some(list) = field_no.and_then(|i| field_items.get_mut(i)) {
                    list.get_or_insert_with(Vec::new).push(index(a, "x"));
                }
                // `t="default"` などの小計の行は x を持たない
                if get(a, "h").is_some_and(|h| h == "1" || h == "true")
                    && let Some(x) = index(a, "x")
                    && let Some(i) = field_no.filter(|&i| i < n)
                {
                    let items = cache.fields.get(i)?.items.len();
                    ((x as usize) < items).then_some(())?;
                    t.hidden.get_mut(i)?.push(x);
                }
            }
            ("field", Some(p @ ("rowFields" | "colFields"))) => {
                budget.take(1)?;
                let x: i32 = get(a, "x")?.trim().parse().ok()?;
                let f = if x == -2 {
                    AxisField::Values
                } else {
                    AxisField::Field(u32::try_from(x).ok().filter(|&x| (x as usize) < n)?)
                };
                if p == "rowFields" {
                    &mut t.rows
                } else {
                    &mut t.cols
                }
                .push(f);
            }
            ("pageField", _) => {
                budget.take(1)?;
                pages.push((field(a, "fld")?, index(a, "item")));
            }
            ("dataField", _) => {
                budget.take(1)?;
                let subtotal = match get(a, "subtotal").unwrap_or("sum") {
                    "sum" => Subtotal::Sum,
                    "count" => Subtotal::Count,
                    "average" => Subtotal::Average,
                    "max" => Subtotal::Max,
                    "min" => Subtotal::Min,
                    s => Subtotal::Other(s.into()),
                };
                t.data.push(DataField {
                    name: get(a, "name").unwrap_or("").into(),
                    field: field(a, "fld")?,
                    subtotal,
                });
            }
            _ => {}
        }
        Some(())
    })?;
    for (f, list) in field_items.iter().enumerate() {
        let shared = cache.fields.get(f).map_or(0, |c| c.items.len());
        if let (Some(list), Some(order)) = (list, t.order.get_mut(f)) {
            // 小計の行・範囲外の x は並びに入れない
            order.extend(list.iter().flatten().filter(|&&x| (x as usize) < shared));
        }
    }
    for (f, item) in pages {
        let shared = cache.fields.get(f as usize)?.items.len();
        let item = match (item, field_items.get(f as usize)?) {
            (None, _) => None,
            // pivotField の並びの位置 → 共有項目の番号（小計の行・範囲外は壊れている）
            (Some(i), Some(list)) => Some((*list.get(i as usize)?)?),
            (Some(i), None) => Some(i),
        };
        if item.is_some_and(|x| x as usize >= shared) {
            return None;
        }
        t.pages.push(PageField { field: f, item });
    }
    has_location.then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lim(rows: u64, cols: u64, cells: u64) -> SmlLimits {
        SmlLimits {
            max_rows: rows,
            max_cols: cols,
            max_cells: cells,
            ..SmlLimits::default()
        }
    }

    fn fields(n: usize) -> Vec<CacheField> {
        (0..n)
            .map(|i| CacheField {
                name: format!("f{i}"),
                items: vec![CacheValue::Text("a".into())],
            })
            .collect()
    }

    fn records(rows: usize, cols: usize) -> String {
        let r = format!("<r>{}</r>", "<x v=\"0\"/>".repeat(cols));
        format!("<pivotCacheRecords>{}</pivotCacheRecords>", r.repeat(rows))
    }

    #[test]
    fn pivot_budget_is_shared_across_caches() {
        // 1回で 3 レコード×2 = 値 6 個・写す文字 6 バイト。2回目は同じ予算から引く
        let (f, db, xml) = (fields(2), [true, true], records(3, 2));
        let run = |b: &mut Budget| read_records(xml.as_bytes(), &f, &db, &lim(10, 10, 100), b);
        let mut b = Budget {
            cells: 12,
            copied: 1000,
        };
        assert!(run(&mut b).is_some() && run(&mut b).is_some());
        assert_eq!(b.cells, 0);
        let mut b = Budget {
            cells: 11,
            copied: 1000,
        };
        assert!(run(&mut b).is_some());
        assert_eq!(run(&mut b), None);
        // 写した文字のバイト: 12 はちょうど、11 は1つ超え
        let mut b = Budget {
            cells: 1000,
            copied: 12,
        };
        assert!(run(&mut b).is_some() && run(&mut b).is_some());
        assert_eq!(b.copied, 0);
        let mut b = Budget {
            cells: 1000,
            copied: 11,
        };
        assert!(run(&mut b).is_some());
        assert_eq!(run(&mut b), None);
        // 共有項目も同じ予算から引く（3 個）
        let xml = r#"<pivotCacheDefinition><cacheFields><cacheField name="A"><sharedItems><s v="x"/><n v="1"/><m/></sharedItems></cacheField></cacheFields></pivotCacheDefinition>"#;
        let l = SmlLimits::default();
        let mut b = Budget {
            cells: 3,
            copied: 0,
        };
        assert!(parse_cache(xml.as_bytes(), "c", &l, &mut b).is_some());
        assert_eq!(b.cells, 0);
        b.cells = 2;
        assert_eq!(parse_cache(xml.as_bytes(), "c", &l, &mut b), None);
    }

    #[test]
    fn pivot_budget_counts_fields_per_table() {
        // pivot_basic: キャッシュ1つ（共有項目 9 + レコード 5×フィールド 5 = 34）を表2つが使う（表の中の要素も1件ずつ引く）
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/pivot_basic.xlsx"
        ))
        .unwrap();
        let mut wb = crate::open_xlsx_bytes(&bytes).unwrap();
        let pkg =
            ppew_core::package::open_package_bytes(bytes, &ppew_core::package::Limits::default())
                .unwrap();
        let mut read = |cells| {
            wb.warnings.clear();
            wb.read_pivots(&pkg, &lim(1_048_576, 16_384, cells));
            (wb.pivots(1).len(), wb.warnings.len())
        };
        // キャッシュ 34 ＋ 表1（欄 5・pivotField 5・item 6・field 2・pageField 1・dataField 5 = 24）＋ 表2（18）
        assert_eq!(read(76), (2, 0));
        assert_eq!(read(75), (1, 1));
        assert_eq!(read(58), (1, 1));
        assert_eq!(read(57), (0, 1));
        assert_eq!(read(Budget::new(&SmlLimits::default()).cells), (2, 0));
    }

    #[test]
    fn pivot_changed_same_arc_skips_comparing_contents() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/pivot_basic.xlsx"
        ))
        .unwrap();
        let mut wb = crate::open_xlsx_bytes(&bytes).unwrap();
        assert!(!wb.pivot_changed());
        // NaN を含むキャッシュは中身で比べると自分自身とも等しくない。同じ Arc なら比べずに等しい
        let mut cache = (*wb.pivots[1][0].cache).clone();
        cache.records = vec![vec![CacheValue::Number(f64::NAN)]];
        assert_ne!(cache, cache.clone());
        let shared = Arc::new(cache);
        wb.pivots[1][0].cache = Arc::clone(&shared);
        wb.mark_pivots_open();
        assert!(!wb.pivot_changed());
        // 同じ中身でも別の Arc なら中身を比べる（NaN があるので違うとみなす）
        wb.pivots[1][0].cache = Arc::new((*shared).clone());
        assert!(wb.pivot_changed());
    }

    #[test]
    fn pivot_records_limit_exact_and_one_over() {
        let f = fields(2);
        let db = [true, true];
        let xml = records(3, 2);
        let got = read_records(
            xml.as_bytes(),
            &f,
            &db,
            &lim(3, 10, 100),
            &mut Budget::new(&lim(3, 10, 100)),
        );
        assert_eq!(got.map(|r| r.len()), Some(3));
        assert_eq!(
            read_records(
                xml.as_bytes(),
                &f,
                &db,
                &lim(2, 10, 100),
                &mut Budget::new(&lim(2, 10, 100))
            ),
            None
        );
        // 値の数（レコード×フィールド）: 6 はちょうど、5 は1つ超え
        assert!(
            read_records(
                xml.as_bytes(),
                &f,
                &db,
                &lim(10, 10, 6),
                &mut Budget::new(&lim(10, 10, 6))
            )
            .is_some()
        );
        assert_eq!(
            read_records(
                xml.as_bytes(),
                &f,
                &db,
                &lim(10, 10, 5),
                &mut Budget::new(&lim(10, 10, 5))
            ),
            None
        );
    }

    #[test]
    fn pivot_record_values_resolve_and_skip_non_database_fields() {
        let mut f = fields(3);
        f[0].items = vec![
            CacheValue::Text("East".into()),
            CacheValue::Text("West".into()),
        ];
        let db = [true, false, true];
        let xml = r#"<pivotCacheRecords><r><x v="1"/><n v="2.5"/></r><r><x v="0"/><m/></r></pivotCacheRecords>"#;
        let got = read_records(
            xml.as_bytes(),
            &f,
            &db,
            &SmlLimits::default(),
            &mut Budget::new(&SmlLimits::default()),
        );
        let t = |s: &str| CacheValue::Text(s.into());
        let m = CacheValue::Missing;
        assert_eq!(
            got,
            Some(vec![
                vec![t("West"), m.clone(), CacheValue::Number(2.5)],
                vec![t("East"), m.clone(), m],
            ])
        );
    }

    #[test]
    fn pivot_broken_records_are_rejected() {
        let f = fields(2);
        let db = [true, true];
        let l = SmlLimits::default();
        for xml in [
            // 共有項目の外を指す x
            r#"<pivotCacheRecords><r><x v="1"/><x v="0"/></r></pivotCacheRecords>"#,
            // 値が足りない・多い
            r#"<pivotCacheRecords><r><x v="0"/></r></pivotCacheRecords>"#,
            r#"<pivotCacheRecords><r><x v="0"/><x v="0"/><x v="0"/></r></pivotCacheRecords>"#,
            // 数でない n・v の無い s・閉じていない XML
            r#"<pivotCacheRecords><r><x v="0"/><n v="abc"/></r></pivotCacheRecords>"#,
            r#"<pivotCacheRecords><r><x v="0"/><s/></r></pivotCacheRecords>"#,
            r#"<pivotCacheRecords><r><x v="0"/><x v="0"/></pivotCacheRecords>"#,
        ] {
            assert_eq!(
                read_records(xml.as_bytes(), &f, &db, &l, &mut Budget::new(&l)),
                None,
                "{xml}"
            );
        }
    }

    #[test]
    fn pivot_cache_fields_and_items_limit_exact_and_one_over() {
        let xml = r#"<pivotCacheDefinition><cacheFields>
            <cacheField name="A"><sharedItems><s v="x"/><n v="1"/></sharedItems></cacheField>
            <cacheField name="B"><sharedItems/></cacheField>
            <cacheField name="C"><sharedItems><m/></sharedItems></cacheField>
        </cacheFields></pivotCacheDefinition>"#;
        let p = |l| {
            parse_cache(xml.as_bytes(), "c", &l, &mut Budget::new(&l)).map(|(c, _)| c.fields.len())
        };
        // フィールド 3 個: 上限 3 はちょうど、2 は1つ超え
        assert_eq!(p(lim(10, 3, 100)), Some(3));
        assert_eq!(p(lim(10, 2, 100)), None);
        // 共有項目 3 個
        assert_eq!(p(lim(10, 10, 3)), Some(3));
        assert_eq!(p(lim(10, 10, 2)), None);
    }

    #[test]
    fn pivot_cache_group_items_are_not_shared_items() {
        let xml = r#"<pivotCacheDefinition><cacheSource type="worksheet"><worksheetSource ref="A1:B9" sheet="Data"/></cacheSource><cacheFields>
            <cacheField name="D" databaseField="0"><sharedItems/><fieldGroup base="0"><groupItems><s v="g"/></groupItems></fieldGroup></cacheField>
        </cacheFields></pivotCacheDefinition>"#;
        let (c, db) = parse_cache(
            xml.as_bytes(),
            "c",
            &SmlLimits::default(),
            &mut Budget::new(&SmlLimits::default()),
        )
        .unwrap();
        assert_eq!(c.fields[0].items, vec![]);
        assert_eq!(db, vec![false]);
        let src = CacheSource::Range {
            sheet: "Data".into(),
            range: "A1:B9".into(),
        };
        assert_eq!(c.source, src);
    }

    fn cache(n: usize) -> Arc<PivotCache> {
        Arc::new(PivotCache {
            part: String::new(),
            source: CacheSource::Other(String::new()),
            fields: fields(n),
            records: Vec::new(),
        })
    }

    #[test]
    fn pivot_table_out_of_range_indices_are_rejected() {
        let loc = r#"<location ref="A3:C5" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/>"#;
        let ok = format!(r#"<p>{loc}<rowFields><field x="1"/></rowFields></p>"#);
        assert!(
            parse_table(
                ok.as_bytes(),
                "p",
                cache(2),
                &mut Budget::new(&SmlLimits::default())
            )
            .is_some()
        );
        for body in [
            r#"<rowFields><field x="2"/></rowFields>"#,
            r#"<colFields><field x="-1"/></colFields>"#,
            r#"<pageFields><pageField fld="2"/></pageFields>"#,
            r#"<pageFields><pageField fld="0" item="1"/></pageFields>"#,
            r#"<dataFields><dataField fld="5"/></dataFields>"#,
            r#"<pivotFields><pivotField><items><item x="1" h="1"/></items></pivotField></pivotFields>"#,
        ] {
            let xml = format!("<p>{loc}{body}</p>");
            assert_eq!(
                parse_table(
                    xml.as_bytes(),
                    "p",
                    cache(2),
                    &mut Budget::new(&SmlLimits::default())
                ),
                None,
                "{body}"
            );
        }
        // pageField の item は pivotField の items の位置（並べ替えた順）
        let items = r#"<pivotFields><pivotField><items><item x="1"/><item x="0"/><item t="default"/></items></pivotField></pivotFields>"#;
        let page = |i: u32| {
            let xml = format!(
                r#"<p>{loc}{items}<pageFields><pageField fld="0" item="{i}"/></pageFields></p>"#
            );
            let mut c = (*cache(2)).clone();
            c.fields[0].items.push(CacheValue::Text("b".into()));
            parse_table(
                xml.as_bytes(),
                "p",
                Arc::new(c),
                &mut Budget::new(&SmlLimits::default()),
            )
            .map(|t| t.pages)
        };
        let want = |x| {
            Some(vec![PageField {
                field: 0,
                item: Some(x),
            }])
        };
        assert_eq!(page(0), want(1));
        assert_eq!(page(1), want(0));
        assert_eq!(page(2), None);
        assert_eq!(page(3), None);
        // location が無い表は読まない
        assert_eq!(
            parse_table(
                b"<p/>",
                "p",
                cache(2),
                &mut Budget::new(&SmlLimits::default())
            ),
            None
        );
        // dataField の fld はフィールドの数ちょうどで範囲外、1つ手前は読める
        let data = |f: u32| {
            let xml = format!(r#"<p>{loc}<dataFields><dataField fld="{f}"/></dataFields></p>"#);
            parse_table(
                xml.as_bytes(),
                "p",
                cache(2),
                &mut Budget::new(&SmlLimits::default()),
            )
            .map(|t| t.data[0].field)
        };
        assert_eq!(data(1), Some(1));
        assert_eq!(data(2), None);
    }

    #[test]
    fn pivot_cache_reads_every_value_kind_and_source() {
        let xml = r##"<pivotCacheDefinition><cacheSource type="external"/><cacheFields><cacheField name="V"><sharedItems>
            <b v="1"/><b v="0"/><e v="#N/A"/><d v="2024-01-01T00:00:00"/><m/><n v="1.5"/><s v="t"/>
        </sharedItems></cacheField></cacheFields></pivotCacheDefinition>"##;
        let (c, _) = parse_cache(
            xml.as_bytes(),
            "c",
            &SmlLimits::default(),
            &mut Budget::new(&SmlLimits::default()),
        )
        .unwrap();
        assert_eq!(c.source, CacheSource::Other("external".into()));
        assert_eq!(
            c.fields[0].items,
            vec![
                CacheValue::Bool(true),
                CacheValue::Bool(false),
                CacheValue::Error("#N/A".into()),
                CacheValue::Date("2024-01-01T00:00:00".into()),
                CacheValue::Missing,
                CacheValue::Number(1.5),
                CacheValue::Text("t".into()),
            ]
        );
        // name があれば sheet・ref より名前
        let xml = r#"<pivotCacheDefinition><cacheSource type="worksheet"><worksheetSource name="Tbl" sheet="Data" ref="A1:B2"/></cacheSource></pivotCacheDefinition>"#;
        let (c, _) = parse_cache(
            xml.as_bytes(),
            "c",
            &SmlLimits::default(),
            &mut Budget::new(&SmlLimits::default()),
        )
        .unwrap();
        assert_eq!(c.source, CacheSource::Name("Tbl".into()));
    }

    const LOC: &str =
        r#"<location ref="A3:C5" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/>"#;

    #[test]
    fn pivot_table_layout_flags() {
        let t = |attrs: &str| {
            let xml = format!("<pivotTableDefinition {attrs}>{LOC}</pivotTableDefinition>");
            parse_table(
                xml.as_bytes(),
                "p",
                cache(2),
                &mut Budget::new(&SmlLimits::default()),
            )
            .map(|t| t.layout)
        };
        let l = |compact, outline, row, col| PivotLayout {
            compact,
            outline,
            row_grand_totals: row,
            col_grand_totals: col,
            ..PivotLayout::default()
        };
        assert_eq!(t(""), Some(l(true, false, true, true)));
        assert_eq!(
            t(r#"compact="0" outline="true" rowGrandTotals="false" colGrandTotals="1""#),
            Some(l(false, true, false, true))
        );
        assert_eq!(
            t(r#"compact="x" outline="1" colGrandTotals="0""#),
            Some(l(true, true, true, false))
        );
    }

    #[test]
    fn pivot_table_items_order_hidden_and_subtotals_per_field() {
        // フィールド 0 は共有項目が2つ（a, b）
        let mut c = (*cache(2)).clone();
        c.fields[0].items.push(CacheValue::Text("b".into()));
        let c = Arc::new(c);
        let fields = r#"<pivotFields>
            <pivotField><items><item x="1" h="true"/><item x="0"/><item x="2"/><item t="default"/></items></pivotField>
            <pivotField defaultSubtotal="0"><items><item x="0" h="0"/></items></pivotField>
        </pivotFields>"#;
        // pivotField の外の item は読まない
        let stray = r#"<extLst><ext><item x="0" h="1"/></ext></extLst>"#;
        let xml = format!("<pivotTableDefinition>{LOC}{fields}{stray}</pivotTableDefinition>");
        let t = parse_table(
            xml.as_bytes(),
            "p",
            c,
            &mut Budget::new(&SmlLimits::default()),
        )
        .unwrap();
        // 範囲外の x=2 と小計の行は並びに入れない
        assert_eq!(t.order, vec![vec![1, 0], vec![0]]);
        assert_eq!(t.hidden, vec![vec![1], vec![]]);
        assert_eq!(t.subtotals, vec![true, false]);
    }

    #[test]
    fn pivot_table_extra_pivot_fields_are_ignored() {
        let xml = format!(
            r#"<p>{LOC}<pivotFields><pivotField/><pivotField/><pivotField><items><item x="0" h="1"/></items></pivotField></pivotFields></p>"#
        );
        let t = parse_table(
            xml.as_bytes(),
            "p",
            cache(2),
            &mut Budget::new(&SmlLimits::default()),
        )
        .unwrap();
        assert_eq!(t.hidden, vec![Vec::<u32>::new(), vec![]]);
    }

    #[test]
    fn table_children_take_budget_exact_and_one_over() {
        let loc = r#"<location ref="A3:C5" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/>"#;
        // pivotField・item・field・pageField・dataField が1件ずつ
        let xml = format!(
            r#"<p>{loc}<pivotFields><pivotField><items><item x="0"/></items></pivotField></pivotFields><rowFields><field x="0"/></rowFields><pageFields><pageField fld="0"/></pageFields><dataFields><dataField fld="0"/></dataFields></p>"#
        );
        let run = |cells| {
            let mut b = Budget { cells, copied: 0 };
            let t = parse_table(xml.as_bytes(), "p", cache(2), &mut b);
            (t.is_some(), b.cells)
        };
        assert_eq!(run(5), (true, 0));
        assert!(!run(4).0);
    }
}
