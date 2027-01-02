//! ピボットの「更新」とフィールドの差し替え（SH-M4-4、PLAN sheets M4-T03、AC-022・AC-023）、
//! 範囲からの作成（SH-M4-7a、D-060）。
//!
//! どちらも集計し直した表（`pivot_grid`）を出力の範囲に値として書く。セルは貼り付けと同じ
//! `commit_plan` で書き（元に戻す・変更箇所・再計算はそちら）、ピボットの定義とキャッシュは
//! ブック全体の控え（`SheetSnap::pivots`）で1歩で戻す。表の左上（`location` の左上）は動かさない。
//!
//! 保存: 定義・キャッシュを変えたピボットは、開いた時の控え（`pivots_open`）と比べて部品を書き直す
//! （pivot/write.rs、SH-M5-1f）。新しく作った表は部品を足す（SH-M5-1f2）。元のデータが
//! 変わっていない「更新」は開いた時と同じになり、何も書き換えない。

use super::clipboard::Write;
use super::{Done, Edit, LAST_COL, LAST_ROW, PASTE_MAX_CELLS, PivotDest, Pos};
use crate::pivot::{
    AxisField, CacheSource, CacheValue, PivotCache, PivotTable, build_cache, pivot_grid,
    source_fits,
};
use crate::print::parse_range;
use crate::save::col_name;
use crate::{DataField, PageField, SmlLimits, Value, Workbook};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// ピボットの操作で書き換えるセル（古い出力を消すセルを含む）の数の上限（貼り付けと同じ）。
pub const PIVOT_MAX_CELLS: u64 = PASTE_MAX_CELLS;

const NO_PIVOT: &str = "そのピボットテーブルはありません";
const NO_FIELD: &str = "そのフィールドはありません";
const TOO_BIG: &str = "ピボットテーブルが大きすぎるため集計できません";

type Rect = (i32, i32, i32, i32);

/// 表示形式が年か日を出すか（引用符・`[…]`・`\x` の中は見ない）。
fn is_date_format(fmt: &str) -> bool {
    let (mut quoted, mut bracket, mut skip) = (false, false, false);
    fmt.split(';').next().unwrap_or("").chars().any(|c| {
        if skip {
            skip = false;
            return false;
        }
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '[' => bracket = true,
            ']' => bracket = false,
            '\\' | '_' | '*' => skip = true,
            'y' | 'Y' | 'd' | 'D' => return !bracket,
            _ => {}
        }
        false
    })
}

fn check_size(cells: u64) -> Result<(), String> {
    if cells > PIVOT_MAX_CELLS {
        return Err(TOO_BIG.to_string());
    }
    Ok(())
}

/// 表が占める範囲（出力と、その上のフィルター。フィルターと表の間は1行空ける。Excel と同じ）。
fn footprint(t: &PivotTable) -> Vec<Rect> {
    let (r0, c0, r1, c1) = t.location;
    let mut v = vec![(r0, c0, r1, c1)];
    let n = t.pages.len() as i32;
    if n > 0 {
        v.push((r0 - 1 - n, c0, r0 - 2, c0 + 1));
    }
    v
}

fn inside(rects: &[Rect], r: i32, c: i32) -> bool {
    rects
        .iter()
        .any(|&(r0, c0, r1, c1)| (r0..=r1).contains(&r) && (c0..=c1).contains(&c))
}

fn hits(a: &[Rect], b: &[Rect]) -> bool {
    a.iter().any(|x| {
        b.iter()
            .any(|y| x.0 <= y.2 && y.0 <= x.2 && x.1 <= y.3 && y.1 <= x.3)
    })
}

/// フィールドを差し替えるときの入力の確かめと、「Σ 値」の置き場所の整え。
fn set_fields(
    p: &mut PivotTable,
    mut rows: Vec<AxisField>,
    mut cols: Vec<AxisField>,
    pages: Vec<crate::PageField>,
    data: Vec<crate::DataField>,
) -> Result<(), String> {
    let n = p.cache.fields.len();
    let mut used = BTreeSet::new();
    let mut values = 0;
    for f in rows.iter().chain(&cols) {
        match f {
            AxisField::Field(x) => {
                if *x as usize >= n || !used.insert(*x) {
                    return Err(NO_FIELD.to_string());
                }
            }
            AxisField::Values => values += 1,
        }
    }
    for pg in &pages {
        let items = p.cache.fields.get(pg.field as usize).map(|f| f.items.len());
        let ok = items.is_some_and(|len| pg.item.is_none_or(|x| (x as usize) < len));
        if !ok || !used.insert(pg.field) {
            return Err(NO_FIELD.to_string());
        }
    }
    if values > 1 || data.iter().any(|d| d.field as usize >= n) {
        return Err(NO_FIELD.to_string());
    }
    // Excel と同じく、値が1つ以下なら「Σ 値」は出さず、2つ以上で無ければ列の最後に置く
    if data.len() < 2 {
        rows.retain(|f| *f != AxisField::Values);
        cols.retain(|f| *f != AxisField::Values);
    } else if values == 0 {
        cols.push(AxisField::Values);
    }
    p.rows = rows;
    p.cols = cols;
    p.pages = pages;
    p.data = data;
    Ok(())
}

/// 作り直したキャッシュに合わせて、表のフィールドの番号を付け直す。`width` は見出しの列の数
/// （これ以上の番号は元のデータに列が無いフィールド）。
fn remap(
    p: &mut PivotTable,
    map: &[u32],
    width: usize,
    cache: Arc<PivotCache>,
) -> Result<(), String> {
    let to = |x: u32| -> Result<u32, String> {
        let &m = map.get(x as usize).ok_or(NO_FIELD)?;
        if m as usize >= width {
            let name = p
                .cache
                .fields
                .get(x as usize)
                .map_or("", |f| f.name.as_str());
            return Err(format!(
                "元のデータに「{name}」の列が無いため更新できません"
            ));
        }
        Ok(m)
    };
    let axis = |a: &[AxisField]| -> Result<Vec<AxisField>, String> {
        a.iter()
            .map(|f| match f {
                AxisField::Field(x) => to(*x).map(AxisField::Field),
                AxisField::Values => Ok(AxisField::Values),
            })
            .collect()
    };
    let rows = axis(&p.rows)?;
    let cols = axis(&p.cols)?;
    let mut pages = p.pages.clone();
    for pg in &mut pages {
        pg.field = to(pg.field)?;
    }
    let mut data = p.data.clone();
    for d in &mut data {
        d.field = to(d.field)?;
    }
    let n = cache.fields.len();
    let per_field = |old: &[Vec<u32>]| {
        let mut v = vec![Vec::new(); n];
        for (i, x) in old.iter().enumerate() {
            if let Some(slot) = map.get(i).and_then(|&m| v.get_mut(m as usize)) {
                *slot = x.clone();
            }
        }
        v
    };
    let hidden = per_field(&p.hidden);
    let order = per_field(&p.order);
    let mut subtotals = vec![true; n];
    for (i, &s) in p.subtotals.iter().enumerate() {
        if let Some(slot) = map.get(i).and_then(|&m| subtotals.get_mut(m as usize)) {
            *slot = s;
        }
    }
    *p = PivotTable {
        rows,
        cols,
        pages,
        data,
        hidden,
        order,
        subtotals,
        cache,
        ..p.clone()
    };
    Ok(())
}

impl Workbook {
    /// 元の範囲を今のセルから読み直したキャッシュ。戻り値は (キャッシュ, 古い→新しいフィールドの
    /// 番号, 見出しの列の数)。
    /// 日付の表示形式のマスなら 1900年起点の数（1900/3/1 より前は数のまま）。
    fn date_serial(&self, sheet: u32, r: i32, c: i32, n: f64) -> Option<f64> {
        let fmt = self.model.get_style_for_cell(sheet, r, c).ok()?.num_fmt;
        let offset = if self.model.workbook.settings.date1904 {
            1462.0
        } else {
            0.0
        };
        let d = n + offset;
        (is_date_format(&fmt) && (61.0..2_958_466.0).contains(&d)).then_some(d)
    }

    fn refreshed_cache(
        &self,
        old: &PivotCache,
        l: &SmlLimits,
        verb: &str,
    ) -> Result<(PivotCache, Vec<u32>, usize), String> {
        let CacheSource::Range { sheet, range } = &old.source else {
            return Err(
                "元のデータがセルの範囲でないピボットテーブル（テーブル・名前・外部のデータ）はまだ更新できません"
                    .to_string(),
            );
        };
        let lower = sheet.to_lowercase();
        let s = self
            .sheet_names()
            .iter()
            .position(|n| n.to_lowercase() == lower)
            .ok_or_else(|| format!("元のデータのシート「{sheet}」がありません"))?
            as u32;
        let (r0, c0, r1, c1) =
            parse_range(range).ok_or_else(|| "元のデータの範囲を読めません".to_string())?;
        if !source_fits(u64::from(r1 - r0 + 1), u64::from(c1 - c0 + 1), l) {
            return Err(format!("元のデータが大きすぎるため{verb}できません"));
        }
        let (r0, c0, r1, c1) = (r0 as i32 + 1, c0 as i32 + 1, r1 as i32 + 1, c1 as i32 + 1);
        let mut header = Vec::with_capacity((c1 - c0 + 1) as usize);
        for c in c0..=c1 {
            let h = self.cell_text(s, r0, c);
            if h.trim().is_empty() {
                // Excel の「ピボットテーブルのフィールド名が正しくありません」と同じ場合
                return Err(
                    "ピボットテーブルのフィールド名が正しくありません。元のデータの1行目（見出し）に空のセルがあります"
                        .to_string(),
                );
            }
            header.push(h);
        }
        let width = header.len();
        let mut records = Vec::with_capacity((r1 - r0).max(0) as usize);
        for r in r0 + 1..=r1 {
            let row = (c0..=c1)
                .map(|c| match self.typed_value(s, r, c) {
                    Value::Empty => CacheValue::Missing,
                    Value::Number(n) => match self.date_serial(s, r, c, n) {
                        Some(d) => CacheValue::Date(crate::pivot::iso_date(d)),
                        None => CacheValue::Number(n),
                    },
                    Value::Text(t) => CacheValue::Text(t),
                    Value::Bool(b) => CacheValue::Bool(b),
                    // 循環の `#CIRC!` は Excel に無いので、Excel と同じく 0
                    Value::Error(e) if e == "#CIRC!" => CacheValue::Number(0.0),
                    Value::Error(e) => CacheValue::Error(e),
                })
                .collect();
            records.push(row);
        }
        let (cache, map) = build_cache(old, header, records);
        Ok((cache, map, width))
    }

    /// 範囲 `source` から作る新しいピボット（置き場所は `(row, col)` の1セル。集計の前）。
    fn new_pivot(
        &self,
        source_sheet: u32,
        source: Rect,
        (row, col): (i32, i32),
        fields: (
            Vec<AxisField>,
            Vec<AxisField>,
            Vec<PageField>,
            Vec<DataField>,
        ),
    ) -> Result<PivotTable, String> {
        let names = self.sheet_names();
        let sheet = names
            .get(source_sheet as usize)
            .ok_or("元のデータのシートがありません")?;
        let (r0, c0, r1, c1) = source;
        if !(1 <= r0 && r0 <= r1 && r1 <= LAST_ROW && 1 <= c0 && c0 <= c1 && c1 <= LAST_COL) {
            return Err("元のデータの範囲が正しくありません".to_string());
        }
        if !(1..=LAST_ROW).contains(&row) || !(1..=LAST_COL).contains(&col) {
            return Err("ピボットテーブルを置く場所が正しくありません".to_string());
        }
        // 番号は全シートの表・キャッシュで重ならないように（「更新」は部品名で同じキャッシュを探す）
        let all: Vec<&PivotTable> = self.pivots.iter().flatten().collect();
        let next = |num: &dyn Fn(&PivotTable) -> Option<u32>| {
            all.iter().filter_map(|p| num(p)).max().unwrap_or(0) + 1
        };
        let tail = |s: &str, pre: &str, post: &str| {
            s.strip_prefix(pre)
                .and_then(|x| x.strip_suffix(post))
                .and_then(|x| x.parse::<u32>().ok())
        };
        let cache_no =
            next(&|p| tail(&p.cache.part, "/xl/pivotCache/pivotCacheDefinition", ".xml"));
        let table_no = next(&|p| tail(&p.part, "/xl/pivotTables/pivotTable", ".xml"));
        let name_no = next(&|p| tail(&p.name, "ピボットテーブル", ""));
        let stub = PivotCache {
            part: format!("/xl/pivotCache/pivotCacheDefinition{cache_no}.xml"),
            source: CacheSource::Range {
                sheet: sheet.clone(),
                range: format!("{}{r0}:{}{r1}", col_name(c0), col_name(c1)),
            },
            fields: Vec::new(),
            records: Vec::new(),
        };
        let (cache, _, _) = self.refreshed_cache(&stub, &SmlLimits::default(), "作成")?;
        let n = cache.fields.len();
        let mut p = PivotTable {
            part: format!("/xl/pivotTables/pivotTable{table_no}.xml"),
            name: format!("ピボットテーブル{name_no}"),
            location: (row, col, row, col),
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
            layout: Default::default(),
            cache: Arc::new(cache),
        };
        let (rows, cols, pages, data) = fields;
        set_fields(&mut p, rows, cols, pages, data)?;
        Ok(p)
    }

    /// 新しいシートに置く `AddPivot`。シートを足してから置き、失敗したらブックを足す前に戻す。
    pub(super) fn run_pivot_sheet(&mut self, edit: &Edit) -> Result<super::StructSnap, String> {
        let Edit::AddPivot {
            source_sheet,
            source,
            dest: PivotDest::NewSheet { at, name },
            rows,
            cols,
            pages,
            data,
        } = edit
        else {
            return Err("この操作はここでは扱えません".to_string());
        };
        // シートを足す前に断れるものは断る（足してから戻すのは重い）
        let fields = (rows.clone(), cols.clone(), pages.clone(), data.clone());
        self.check_pivot_edit()?;
        self.new_pivot(*source_sheet, *source, (3, 1), fields)?;
        let snap = self.run_sheet(&Edit::AddSheet {
            at: *at,
            name: name.clone(),
        })?;
        // 足したシートより後ろのシートは番号が1つずれる
        let source_sheet = source_sheet + u32::from(*at <= *source_sheet);
        // Excel と同じく A3（フィルターが2つ以上なら、その分だけ下げる）
        let row = 3.max(pages.len() as i32 + 2);
        let place = Edit::AddPivot {
            source_sheet,
            source: *source,
            dest: PivotDest::Cell {
                sheet: *at,
                row,
                col: 1,
            },
            rows: rows.clone(),
            cols: cols.clone(),
            pages: pages.clone(),
            data: data.clone(),
        };
        if let Err(e) = self.run_pivot(&place) {
            self.restore_structure(&snap)?;
            return Err(e);
        }
        self.fit_pivot_columns(*at);
        Ok(snap)
    }

    /// Excel と同じく、ピボットだけの新しいシートは「行ラベル」などが切れない幅へ列を広げる（320px まで）。
    fn fit_pivot_columns(&mut self, sheet: u32) {
        let mut widths: BTreeMap<i32, f64> = BTreeMap::new();
        for (r, c) in self.non_empty_cells(sheet) {
            // 11pt（約14.7px）の見積り。全角は1文字分、半角は 0.55 文字分で、左右の余白を足す
            let text = self.cell_text(sheet, r as i32 + 1, c as i32 + 1);
            let chars: f64 = text
                .chars()
                .map(|ch| if ch.is_ascii() { 0.55 } else { 1.0 })
                .sum();
            let need = (chars * 14.7 + 12.0).min(320.0).ceil();
            let w = widths.entry(c as i32 + 1).or_insert(crate::DEFAULT_COL_PX);
            *w = w.max(need);
        }
        let Ok(ws) = self.model.workbook.worksheet_mut(sheet) else {
            return;
        };
        // 保存で列の幅を書くために、変える前の形を控える
        let open = super::layout_key(&ws.cols, &ws.rows);
        self.history.layout_sheets.entry(sheet).or_insert(open);
        for (col, width) in widths {
            if width > crate::DEFAULT_COL_PX {
                super::edit_cols(&mut ws.cols, col, col, true, |c| {
                    // `width_to_file` は文字数（1文字 7px と余白 5px）
                    c.width = crate::style::width_to_file((width - 5.0) / 7.0);
                    c.custom_width = true;
                });
            }
        }
    }

    /// shortcut: 行・列の挿入削除で location・元の範囲をずらしていないので、ずれた場所のセルを
    /// 黙って消したり違う範囲を読んだりしないよう断る（ずらすのは挿入削除とピボットを一緒に使う見本が来たら。struct_save::guard と同じ）
    fn check_pivot_edit(&self) -> Result<(), String> {
        if self.structure_changed() {
            return Err(
                "行・列の挿入・削除の後はピボットテーブルを作成・更新・変更できません。元に戻すとできます"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// `RefreshPivot`・`SetPivotFields`・`AddPivot`（置き場所がセルのもの）を当てる。
    pub(super) fn run_pivot(&mut self, edit: &Edit) -> Result<Done, String> {
        let (sheet, index) = match edit {
            Edit::RefreshPivot { sheet, index }
            | Edit::SetPivotFields { sheet, index, .. }
            | Edit::SetPivotGrandTotals { sheet, index, .. } => (*sheet, *index),
            Edit::AddPivot {
                dest: PivotDest::Cell { sheet, .. },
                ..
            } => (*sheet, self.pivots(*sheet).len()),
            _ => return Err("この操作はここでは扱えません".to_string()),
        };
        let table = |b: &[Vec<PivotTable>], s: u32, i: usize| {
            b.get(s as usize).and_then(|l| l.get(i)).cloned()
        };
        self.check_pivot_edit()?;
        let mut book = self.pivots.clone();
        let mut targets = Vec::new();
        match edit {
            Edit::RefreshPivot { .. } => {
                let t = table(&self.pivots, sheet, index).ok_or(NO_PIVOT)?;
                let (cache, map, width) =
                    self.refreshed_cache(&t.cache, &SmlLimits::default(), "更新")?;
                let cache = Arc::new(cache);
                // 同じキャッシュを使う表はすべて（Excel と同じ）
                for (s, list) in book.iter_mut().enumerate() {
                    for (i, p) in list.iter_mut().enumerate() {
                        if p.cache.part == t.cache.part {
                            remap(p, &map, width, cache.clone())?;
                            targets.push((s as u32, i));
                        }
                    }
                }
            }
            Edit::SetPivotFields {
                rows,
                cols,
                pages,
                data,
                ..
            } => {
                let p = book
                    .get_mut(sheet as usize)
                    .and_then(|l| l.get_mut(index))
                    .ok_or(NO_PIVOT)?;
                set_fields(p, rows.clone(), cols.clone(), pages.clone(), data.clone())?;
                targets.push((sheet, index));
            }
            Edit::SetPivotGrandTotals { show, .. } => {
                let p = book
                    .get_mut(sheet as usize)
                    .and_then(|l| l.get_mut(index))
                    .ok_or(NO_PIVOT)?;
                p.layout.row_grand_totals = *show;
                p.layout.col_grand_totals = *show;
                targets.push((sheet, index));
            }
            Edit::AddPivot {
                source_sheet,
                source,
                dest: PivotDest::Cell { row, col, .. },
                rows,
                cols,
                pages,
                data,
            } => {
                let fields = (rows.clone(), cols.clone(), pages.clone(), data.clone());
                let count = self.sheet_names().len();
                if sheet as usize >= count {
                    return Err("ピボットテーブルを置くシートがありません".to_string());
                }
                let p = self.new_pivot(*source_sheet, *source, (*row, *col), fields)?;
                // 読み込みでピボットを読まなかったブック（CSV など）は一覧が空
                book.resize(count.max(book.len()), Vec::new());
                if let Some(l) = book.get_mut(sheet as usize) {
                    l.push(p);
                }
                targets.push((sheet, index));
            }
            _ => {}
        }

        let mut plan: BTreeMap<Pos, Write> = BTreeMap::new();
        // 置く前に表が占めていたセル（シートごと）。ここは上書きしてよい
        let mut old_area: BTreeMap<u32, Vec<Rect>> = BTreeMap::new();
        let mut grids = Vec::with_capacity(targets.len());
        for &(s, i) in &targets {
            // 新しく作る表は前の出力が無い
            let old_fp = table(&self.pivots, s, i).map_or_else(Vec::new, |t| footprint(&t));
            let p = book
                .get_mut(s as usize)
                .and_then(|l| l.get_mut(i))
                .ok_or(NO_PIVOT)?;
            let g = pivot_grid(p)?;
            let (top, left) = (p.location.0, p.location.1);
            let h = g.cells.len() as i64;
            let w = g.cells.first().map_or(0, Vec::len) as i64;
            if i64::from(top) + h - 1 > i64::from(LAST_ROW)
                || i64::from(left) + w.max(2) - 1 > i64::from(LAST_COL)
            {
                return Err("ピボットテーブルがシートの端を超えるため置けません".to_string());
            }
            let np = g.pages.len() as i32;
            if np > 0 && top - 1 - np < 1 {
                return Err(
                    "フィルターを置く場所がありません。ピボットテーブルの上に行を空けてください"
                        .to_string(),
                );
            }
            p.location = (top, left, top + h as i32 - 1, left + w as i32 - 1);
            p.first_header_row = g.first_header_row;
            p.first_data_row = g.first_data_row;
            p.first_data_col = g.first_data_col;

            for &(r0, c0, r1, c1) in &old_fp {
                for r in r0.max(1)..=r1 {
                    for c in c0.max(1)..=c1 {
                        plan.insert((s, r, c), Write::Value(Value::Empty));
                    }
                }
                check_size(plan.len() as u64)?;
            }
            old_area.entry(s).or_default().extend(old_fp);
            grids.push((s, top, left, g));
        }
        // 古い出力を全部消してから書く（同じキャッシュの表の消す分が新しい出力を消さないように）
        for (s, top, left, g) in grids {
            let np = g.pages.len() as i32;
            for (k, (name, v)) in g.pages.iter().enumerate() {
                let r = top - 1 - np + k as i32;
                plan.insert((s, r, left), Write::Value(Value::Text(name.clone())));
                plan.insert((s, r, left + 1), Write::Value(v.clone()));
            }
            for (dr, row) in g.cells.iter().enumerate() {
                for (dc, v) in row.iter().enumerate() {
                    let pos = (s, top + dr as i32, left + dc as i32);
                    plan.insert(pos, Write::Value(v.clone()));
                }
                check_size(plan.len() as u64)?;
            }
        }
        // 表どうしは重ねられない
        for (s, list) in book.iter().enumerate() {
            if !targets.iter().any(|&(ts, _)| ts as usize == s) {
                continue;
            }
            for (i, a) in list.iter().enumerate() {
                for b in list.iter().skip(i + 1) {
                    if hits(&footprint(a), &footprint(b)) {
                        return Err(
                            "ピボットテーブルは別のピボットテーブルと重ねられません".to_string()
                        );
                    }
                }
            }
        }
        // 新しく広がる場所に別のデータがあれば断る（Excel は上書きしてよいか聞く）
        let names = self.sheet_names();
        for &(s, r, c) in plan.keys() {
            let old = old_area.get(&s).map_or(&[][..], Vec::as_slice);
            if !inside(old, r, c) && !self.cell_input(s, r, c).is_empty() {
                let sh = names.get(s as usize).map_or("", String::as_str);
                return Err(format!(
                    "ピボットテーブルを置く場所（{sh}!{}{r}）に別のデータがあります。そのセルを空けてからやり直してください",
                    col_name(c)
                ));
            }
        }
        let mut snap = self.snap(sheet)?;
        snap.pivots = Some(self.pivots.clone());
        let (before, _) = self.commit_plan(plan, None)?;
        self.pivots = book;
        Ok((before, Some((sheet, snap))))
    }

    /// 元データのシートの名前が `old` から `new` に変わった（シートの名前の変更。元に戻すはシートの
    /// 操作の控えで戻る）。保存では worksheetSource の sheet を書き換える（pivot/write.rs）。
    pub(super) fn rename_pivot_sources(&mut self, old: &str, new: &str) {
        let lower = old.to_lowercase();
        // 同じキャッシュを使う表どうしで、作り直したキャッシュを共有する
        let mut done: Vec<Arc<PivotCache>> = Vec::new();
        for p in self.pivots.iter_mut().flatten() {
            if !matches!(&p.cache.source, CacheSource::Range { sheet, .. } if sheet.to_lowercase() == lower)
            {
                continue;
            }
            if let Some(c) = done.iter().find(|c| c.part == p.cache.part) {
                p.cache = c.clone();
                continue;
            }
            let mut c = (*p.cache).clone();
            if let CacheSource::Range { sheet, .. } = &mut c.source {
                *sheet = new.to_string();
            }
            p.cache = Arc::new(c);
            done.push(p.cache.clone());
        }
    }

    /// 開いた時のピボットを控える（読み込みの最後に呼ぶ）。
    pub(crate) fn mark_pivots_open(&mut self) {
        let mut open: Vec<PivotTable> = self.pivots.iter().flatten().cloned().collect();
        open.sort_by(|a, b| a.part.cmp(&b.part));
        self.history.pivots_open = open;
    }

    /// 開いた時のピボット（部品名の順）。保存で今と比べる（pivot/write.rs）。
    pub(crate) fn pivots_open(&self) -> &[PivotTable] {
        &self.history.pivots_open
    }

    /// ピボットの定義・キャッシュが開いた時と違うか（保存で部品を書き直すか。SH-M5-1f）。
    pub(crate) fn pivot_changed(&self) -> bool {
        let mut now: Vec<&PivotTable> = self.pivots.iter().flatten().collect();
        now.sort_by(|a, b| a.part.cmp(&b.part));
        now.len() != self.history.pivots_open.len()
            || now
                .iter()
                .zip(&self.history.pivots_open)
                .any(|(a, b)| *a != b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pivot_write_size_limit_exact_and_one_over() {
        assert!(check_size(PIVOT_MAX_CELLS).is_ok());
        assert_eq!(check_size(PIVOT_MAX_CELLS + 1), Err(TOO_BIG.to_string()));
    }

    #[test]
    fn pivot_footprint_includes_page_rows_above() {
        let c = Arc::new(PivotCache {
            part: String::new(),
            source: CacheSource::Other(String::new()),
            fields: Vec::new(),
            records: Vec::new(),
        });
        let mut t = PivotTable {
            part: String::new(),
            name: String::new(),
            location: (5, 2, 8, 4),
            first_header_row: 0,
            first_data_row: 0,
            first_data_col: 0,
            rows: Vec::new(),
            cols: Vec::new(),
            pages: Vec::new(),
            data: Vec::new(),
            hidden: Vec::new(),
            order: Vec::new(),
            subtotals: Vec::new(),
            layout: Default::default(),
            cache: c,
        };
        assert_eq!(footprint(&t), vec![(5, 2, 8, 4)]);
        let pg = crate::PageField {
            field: 0,
            item: None,
        };
        t.pages = vec![pg, pg];
        // フィルター2つ: 2・3行目、表との間に4行目を空ける
        assert_eq!(footprint(&t), vec![(5, 2, 8, 4), (2, 2, 3, 3)]);
    }
}
