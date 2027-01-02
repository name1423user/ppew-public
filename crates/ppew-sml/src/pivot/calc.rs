//! ピボットの集計と表の形（SH-M4-4、PLAN sheets M4-T03、AC-022・AC-023）。
//!
//! `pivot_grid` はキャッシュのレコードから、行・列のフィールドの項目ごとに値を集計し、小計・総計つきの
//! セルの格子を作る純粋な関数。レコードは2回なめるだけ（項目を集める1回と集計の1回）で、O(レコード数 ×
//! (行の段数+1) × (列の段数+1) × 値の数)。
//!
//! 表の形の根拠: `location` の `firstHeaderRow`・`firstDataRow`・`firstDataCol`（ECMA-376 Part 1
//! §18.10.1.49）と、`compact`・`outline`・`rowGrandTotals`・`colGrandTotals`・`*Caption`
//! （§18.10.1.73）。見出しの並びは Excel の既定の見た目（コンパクト形式: 行ラベルを1列、小計は
//! 親の項目の行。表形式: フィールドごとに列、小計は「〇〇 集計」の行を下に）に寄せた。
//! 見本 pivot_basic の保存値（Excel の出力の形で手で書いたもの）と丸ごと一致することをテストで固定する。
//! 仮決め（自走、Excel での確認は手動確認待ち）:
//! - 見出しの既定の文言は日本語版 Excel に合わせる（行ラベル・列ラベル・総計・〇〇 集計・(空白)・
//!   (すべて)）。ファイルに `rowHeaderCaption` などがあればそれを使う。
//! - 値が2つ以上で、列のフィールドがあるときの小計・総計の列の見出しは「〇〇 合計 / 売上」の形
//!   （項目と値の名前を空白でつなぐ）と「総計 合計 / 売上」の形。
//! - 隠した項目（`h="1"`）は、軸に置いていないフィールドのものでもレコードを除く（見本の表2）。
//! - 値を行に置く形（`rowFields` の `x="-2"`）と、値が軸の最後でない形はまだ集計しない（断る）。

use super::{AxisField, CacheField, CacheValue, PivotCache, PivotTable, Subtotal};
use crate::{SmlLimits, Value};
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};

/// 集計した表。`cells` は行ごと（左上が `location` の左上）。
#[derive(Debug, Clone, PartialEq)]
pub struct PivotGrid {
    pub cells: Vec<Vec<Value>>,
    pub first_header_row: u32,
    pub first_data_row: u32,
    pub first_data_col: u32,
    /// フィルター（表の上に置く「フィールド名・選んだ項目」）。上から順。
    pub pages: Vec<(String, Value)>,
}

/// 項目の同じ・違うを決める鍵。文字は大文字小文字を区別しない（Excel のピボットと同じ）。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Num(u64),
    Date(String),
    Text(String),
    Bool(bool),
    Err(String),
    Missing,
}

pub(super) fn key(v: &CacheValue) -> Key {
    match v {
        // -0 と 0 は同じ項目
        CacheValue::Number(n) => Key::Num((n + 0.0).to_bits()),
        CacheValue::Date(s) => Key::Date(s.clone()),
        CacheValue::Text(s) => Key::Text(s.to_lowercase()),
        CacheValue::Bool(b) => Key::Bool(*b),
        CacheValue::Error(e) => Key::Err(e.clone()),
        CacheValue::Missing => Key::Missing,
    }
}

/// 昇順（Excel の並べ替えと同じ: 数値・日付・文字・論理値・エラー・空白）。
pub(super) fn ascending(a: &CacheValue, b: &CacheValue) -> Ordering {
    let class = |v: &CacheValue| match v {
        CacheValue::Number(_) => 0,
        CacheValue::Date(_) => 1,
        CacheValue::Text(_) => 2,
        CacheValue::Bool(_) => 3,
        CacheValue::Error(_) => 4,
        CacheValue::Missing => 5,
    };
    match (a, b) {
        (CacheValue::Number(x), CacheValue::Number(y)) => x.total_cmp(y),
        (CacheValue::Text(x), CacheValue::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (CacheValue::Date(x), CacheValue::Date(y))
        | (CacheValue::Error(x), CacheValue::Error(y)) => x.cmp(y),
        (CacheValue::Bool(x), CacheValue::Bool(y)) => x.cmp(y),
        _ => class(a).cmp(&class(b)),
    }
}

const BLANK: &str = "(空白)";
const ALL: &str = "(すべて)";

/// `2026-01-31T09:30:00` → (シリアル値の日の部分, 時, 分, 秒)。
fn parse_iso(s: &str) -> Option<(i64, u32, u32, u32)> {
    let (date, time) = s.split_once('T').unwrap_or((s, "00:00:00"));
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.split(':').map(|p| p.parse::<f64>().ok());
    let (h, mi, sec) = (t.next()??, t.next()??, t.next().flatten().unwrap_or(0.0));
    let days = crate::edit::ymd_to_serial(y, m, day);
    Some((days, h as u32, mi as u32, sec as u32))
}

/// 日付の項目の見出し（`2026/1/31`、時刻があれば `2026/1/31 9:30`）。読めなければそのまま。
pub fn date_label(s: &str) -> String {
    let Some((days, h, m, sec)) = parse_iso(s) else {
        return s.to_string();
    };
    let (y, mo, d) = crate::edit::serial_to_ymd(days);
    if (h, m, sec) == (0, 0, 0) {
        format!("{y}/{mo}/{d}")
    } else {
        format!("{y}/{mo}/{d} {h}:{m:02}")
    }
}

/// シリアル値 → `<d v>` の形。
pub(crate) fn iso_date(serial: f64) -> String {
    let total = (serial * 86_400.0).round() as i64;
    let (y, m, d) = crate::edit::serial_to_ymd(total.div_euclid(86_400));
    let s = total.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

/// 項目の見出し。
fn label(v: &CacheValue) -> Value {
    match v {
        CacheValue::Number(n) => Value::Number(*n),
        CacheValue::Text(s) => Value::Text(s.clone()),
        CacheValue::Date(s) => Value::Text(date_label(s)),
        CacheValue::Bool(b) => Value::Bool(*b),
        CacheValue::Error(e) => Value::Error(e.clone()),
        CacheValue::Missing => Value::Text(BLANK.into()),
    }
}

fn text(v: &Value) -> String {
    match v {
        Value::Number(n) => format!("{n}"),
        Value::Text(s) | Value::Error(s) => s.clone(),
        Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Value::Empty => String::new(),
    }
}

/// 1つの枠（行の項目×列の項目×値）の集計の途中。
#[derive(Debug, Clone)]
struct Acc {
    sum: f64,
    /// 空でない値の数（Excel の「個数」は文字も数える）。
    count: u64,
    /// 数値の数（平均の分母）。
    nums: u64,
    max: f64,
    min: f64,
    /// 最初に出たエラー（合計・平均・最大・最小はエラーになる）。
    err: Option<String>,
}

impl Default for Acc {
    fn default() -> Self {
        Acc {
            sum: 0.0,
            count: 0,
            nums: 0,
            max: f64::NEG_INFINITY,
            min: f64::INFINITY,
            err: None,
        }
    }
}

impl Acc {
    fn add(&mut self, v: &CacheValue) {
        // 日付は数として集計する（Excel の日付はシリアル値）。
        let date = match v {
            CacheValue::Date(s) => parse_iso(s).map(|(days, h, m, sec)| {
                let time = f64::from(h * 3600 + m * 60 + sec) / 86_400.0;
                CacheValue::Number(days as f64 + time)
            }),
            _ => None,
        };
        match date.as_ref().unwrap_or(v) {
            CacheValue::Missing => return,
            CacheValue::Number(n) => {
                self.sum += n;
                self.nums += 1;
                self.max = self.max.max(*n);
                self.min = self.min.min(*n);
            }
            CacheValue::Error(e) => {
                self.err.get_or_insert_with(|| e.clone());
            }
            _ => {}
        }
        self.count += 1;
    }

    fn result(&self, s: &Subtotal) -> Value {
        if *s == Subtotal::Count {
            return Value::Number(self.count as f64);
        }
        if let Some(e) = &self.err {
            return Value::Error(e.clone());
        }
        match s {
            Subtotal::Average if self.nums == 0 => Value::Error("#DIV/0!".into()),
            Subtotal::Average => Value::Number(self.sum / self.nums as f64),
            // 数値が無い枠は 0（Excel と同じ）
            Subtotal::Max | Subtotal::Min if self.nums == 0 => Value::Number(0.0),
            Subtotal::Max => Value::Number(self.max),
            Subtotal::Min => Value::Number(self.min),
            _ => Value::Number(self.sum),
        }
    }
}

/// 軸のフィールドの番号と、値（Σ）を最後に置いているか。値が最後でなければ断る。
fn axis(a: &[AxisField], n: usize) -> Result<(Vec<usize>, bool), String> {
    let mut fields = Vec::with_capacity(a.len());
    for (i, f) in a.iter().enumerate() {
        match f {
            AxisField::Field(x) if (*x as usize) < n => fields.push(*x as usize),
            AxisField::Field(_) => return Err(NO_FIELD.into()),
            AxisField::Values if i + 1 == a.len() => return Ok((fields, true)),
            AxisField::Values => {
                return Err("「Σ 値」を軸の最後以外に置く形はまだ集計できません".into());
            }
        }
    }
    Ok((fields, false))
}

const NO_FIELD: &str = "そのフィールドはありません";

/// 表の行（見出しの列ごとの見出しと、値を出す枠の行の鍵。`None` なら値の欄は空）。
struct RowLine {
    labels: Vec<(usize, Value)>,
    prefix: Option<Vec<u32>>,
}

/// 表の値の列（見出しの段ごとの見出し、枠の列の鍵、値の番号）。
struct ColLine {
    headers: Vec<(usize, Value)>,
    prefix: Vec<u32>,
    data: Option<usize>,
}

/// 隣の鍵と共通の先頭の長さ。
fn common(a: Option<&Vec<u32>>, b: &[u32]) -> usize {
    a.map_or(0, |a| a.iter().zip(b).take_while(|(x, y)| x == y).count())
}

/// 集計して表の格子を作る（純粋な関数）。
pub fn pivot_grid(t: &PivotTable) -> Result<PivotGrid, String> {
    let c = &t.cache;
    let n = c.fields.len();
    let (row_f, row_vals) = axis(&t.rows, n)?;
    let (col_f, col_vals) = axis(&t.cols, n)?;
    if row_vals {
        return Err("「Σ 値」を行に置く形はまだ集計できません".into());
    }
    let data = &t.data;
    for d in data {
        if d.field as usize >= n {
            return Err(NO_FIELD.into());
        }
        if let Subtotal::Other(s) = &d.subtotal {
            return Err(format!("集計の方法「{s}」はまだ使えません"));
        }
    }
    // 値が2つ以上なら値の見出しを列に出す（置き場所が無ければ Excel の既定の列の最後）
    let vals_on_cols = col_vals || data.len() >= 2;
    let items = |f: usize| c.fields.get(f).map_or(&[][..], |x: &CacheField| &x.items);

    // 絞り込み（フィルターの項目と隠した項目）
    let mut pages = Vec::with_capacity(t.pages.len());
    for p in &t.pages {
        let f = p.field as usize;
        if f >= n {
            return Err(NO_FIELD.into());
        }
        let item = match p.item {
            Some(x) => Some(items(f).get(x as usize).ok_or(NO_FIELD)?),
            None => None,
        };
        pages.push((f, item.map(key)));
    }
    let hidden: Vec<(usize, HashSet<Key>)> = t
        .hidden
        .iter()
        .enumerate()
        .filter(|(_, h)| !h.is_empty())
        .map(|(f, h)| {
            let it = items(f);
            let set = h.iter().filter_map(|&x| it.get(x as usize)).map(key);
            (f, set.collect())
        })
        .collect();
    let at = |r: &[CacheValue], f: usize| r.get(f).cloned().unwrap_or(CacheValue::Missing);
    let kept: Vec<&Vec<CacheValue>> = c
        .records
        .iter()
        .filter(|r| {
            pages
                .iter()
                .all(|(f, k)| k.as_ref().is_none_or(|k| key(&at(r, *f)) == *k))
                && hidden.iter().all(|(f, h)| !h.contains(&key(&at(r, *f))))
        })
        .collect();

    // 1回目: 軸のフィールドの項目を集め、並びの順位を決める
    let axis_fields: Vec<usize> = row_f.iter().chain(&col_f).copied().collect();
    let mut seen: Vec<HashMap<Key, CacheValue>> = vec![HashMap::new(); axis_fields.len()];
    for r in &kept {
        for (i, &f) in axis_fields.iter().enumerate() {
            let v = at(r, f);
            seen[i].entry(key(&v)).or_insert(v);
        }
    }
    let mut ranks: Vec<HashMap<Key, u32>> = Vec::with_capacity(axis_fields.len());
    let mut labels: Vec<Vec<Value>> = Vec::with_capacity(axis_fields.len());
    for (i, &f) in axis_fields.iter().enumerate() {
        let mut list: Vec<CacheValue> = Vec::new();
        let mut placed = HashSet::new();
        for &x in t.order.get(f).map_or(&[][..], Vec::as_slice) {
            if let Some(v) = items(f).get(x as usize) {
                let k = key(v);
                if seen[i].contains_key(&k) && placed.insert(k) {
                    list.push(v.clone());
                }
            }
        }
        let mut rest: Vec<&CacheValue> = seen[i]
            .iter()
            .filter(|(k, _)| !placed.contains(*k))
            .map(|(_, v)| v)
            .collect();
        rest.sort_by(|a, b| ascending(a, b));
        list.extend(rest.into_iter().cloned());
        ranks.push(
            list.iter()
                .enumerate()
                .map(|(j, v)| (key(v), j as u32))
                .collect(),
        );
        labels.push(list.iter().map(label).collect());
    }

    // 2回目: 行・列の鍵の先頭ごと（小計・総計を含む）に集計する
    let (nr, nc, nd) = (row_f.len(), col_f.len(), data.len());
    let mut acc: HashMap<(Vec<u32>, Vec<u32>), Vec<Acc>> = HashMap::new();
    let (mut row_leaves, mut col_leaves) = (BTreeSet::new(), BTreeSet::new());
    for r in &kept {
        let k: Vec<u32> = axis_fields
            .iter()
            .enumerate()
            .map(|(i, &f)| ranks[i].get(&key(&at(r, f))).copied().unwrap_or(0))
            .collect();
        let (rk, ck) = k.split_at(nr);
        row_leaves.insert(rk.to_vec());
        col_leaves.insert(ck.to_vec());
        for i in 0..=nr {
            for j in 0..=nc {
                let a = acc
                    .entry((rk[..i].to_vec(), ck[..j].to_vec()))
                    .or_insert_with(|| vec![Acc::default(); nd]);
                for (d, df) in data.iter().enumerate() {
                    a[d].add(&at(r, df.field as usize));
                }
            }
        }
    }

    let l = &t.layout;
    let grand = l
        .grand_total_caption
        .clone()
        .unwrap_or_else(|| "総計".into());
    let name = |f: usize| Value::Text(c.fields.get(f).map_or(String::new(), |x| x.name.clone()));
    let item = |i: usize, x: u32| labels[i].get(x as usize).cloned().unwrap_or(Value::Empty);
    let total_of = |v: &Value| Value::Text(format!("{} 集計", text(v)));
    let top = l.compact || l.outline;

    // 行
    let mut rows: Vec<RowLine> = Vec::new();
    if nr == 0 {
        rows.push(RowLine {
            labels: Vec::new(),
            prefix: Some(Vec::new()),
        });
    } else {
        let mut prev: Option<&Vec<u32>> = None;
        let close = |rows: &mut Vec<RowLine>, p: &[u32], from: usize| {
            // 表形式: 終わったグループの小計の行を内側から
            for lvl in (from..nr - 1).rev() {
                if t.subtotals.get(row_f[lvl]).copied().unwrap_or(true) {
                    rows.push(RowLine {
                        labels: vec![(lvl, total_of(&item(lvl, p[lvl])))],
                        prefix: Some(p[..=lvl].to_vec()),
                    });
                }
            }
        };
        for leaf in &row_leaves {
            let same = common(prev, leaf);
            if top {
                for lvl in same..nr {
                    let sub = lvl + 1 == nr || t.subtotals.get(row_f[lvl]).copied().unwrap_or(true);
                    rows.push(RowLine {
                        labels: vec![(if l.compact { 0 } else { lvl }, item(lvl, leaf[lvl]))],
                        prefix: sub.then(|| leaf[..=lvl].to_vec()),
                    });
                }
            } else {
                if let Some(p) = prev {
                    close(&mut rows, p, same);
                }
                rows.push(RowLine {
                    labels: (same..nr).map(|lvl| (lvl, item(lvl, leaf[lvl]))).collect(),
                    prefix: Some(leaf.clone()),
                });
            }
            prev = Some(leaf);
        }
        if let (false, Some(p)) = (top, prev) {
            close(&mut rows, p, 0);
        }
        if l.row_grand_totals {
            rows.push(RowLine {
                labels: vec![(0, Value::Text(grand.clone()))],
                prefix: Some(Vec::new()),
            });
        }
    }

    // 列（列のフィールドは常に表形式: 小計・総計の列はグループの後ろ）
    let datas: Vec<Option<usize>> = if vals_on_cols {
        (0..nd).map(Some).collect()
    } else if nd == 1 {
        vec![Some(0)]
    } else if nc > 0 {
        vec![None]
    } else {
        Vec::new()
    };
    let dname = |d: Option<usize>| {
        d.and_then(|d| data.get(d))
            .map_or(String::new(), |x| x.name.clone())
    };
    let mut cols: Vec<ColLine> = Vec::new();
    // 値の名前の段（列のフィールドが無ければ見出しは1段）
    let vrow = if nc == 0 { 0 } else { nc };
    let totals = |cols: &mut Vec<ColLine>, lvl: usize, prefix: Vec<u32>, head: Value| {
        for (k, &d) in datas.iter().enumerate() {
            let h = if vals_on_cols {
                Some(Value::Text(format!("{} {}", text(&head), dname(d))))
            } else {
                (k == 0).then(|| total_of(&head))
            };
            cols.push(ColLine {
                headers: h.map(|h| (lvl, h)).into_iter().collect(),
                prefix: prefix.clone(),
                data: d,
            });
        }
    };
    if nc == 0 {
        for &d in &datas {
            let headers = if nd >= 1 {
                vec![(vrow, Value::Text(dname(d)))]
            } else {
                Vec::new()
            };
            cols.push(ColLine {
                headers,
                prefix: Vec::new(),
                data: d,
            });
        }
    } else {
        let mut prev: Option<&Vec<u32>> = None;
        for leaf in &col_leaves {
            let same = common(prev, leaf);
            if let Some(p) = prev {
                for lvl in (same..nc - 1).rev() {
                    if t.subtotals.get(col_f[lvl]).copied().unwrap_or(true) {
                        totals(&mut cols, lvl, p[..=lvl].to_vec(), item(nr + lvl, p[lvl]));
                    }
                }
            }
            for (k, &d) in datas.iter().enumerate() {
                let mut headers: Vec<(usize, Value)> = if k == 0 {
                    (same..nc)
                        .map(|lvl| (lvl, item(nr + lvl, leaf[lvl])))
                        .collect()
                } else {
                    Vec::new()
                };
                if vals_on_cols {
                    headers.push((vrow, Value::Text(dname(d))));
                }
                cols.push(ColLine {
                    headers,
                    prefix: leaf.clone(),
                    data: d,
                });
            }
            prev = Some(leaf);
        }
        if let Some(p) = prev {
            for lvl in (0..nc - 1).rev() {
                if t.subtotals.get(col_f[lvl]).copied().unwrap_or(true) {
                    totals(&mut cols, lvl, p[..=lvl].to_vec(), item(nr + lvl, p[lvl]));
                }
            }
        }
        if l.col_grand_totals {
            if vals_on_cols {
                totals(&mut cols, 0, Vec::new(), Value::Text(grand.clone()));
            } else {
                for (k, &d) in datas.iter().enumerate() {
                    cols.push(ColLine {
                        headers: (k == 0)
                            .then(|| (0, Value::Text(grand.clone())))
                            .into_iter()
                            .collect(),
                        prefix: Vec::new(),
                        data: d,
                    });
                }
            }
        }
    }

    // 組み立て
    let rl = if nr == 0 || l.compact { 1 } else { nr };
    let (hrows, fhr, fdr) = if nc == 0 {
        // Excel は列のフィールドが無いとき、値が1つなら firstHeaderRow=1、複数なら 0
        (1, u32::from(!vals_on_cols), 1)
    } else {
        let h = 1 + nc + usize::from(vals_on_cols);
        (h, 1, h as u32)
    };
    // 列の見出しの段 → 格子の行
    let hrow = |lvl: usize| if nc == 0 { 0 } else { 1 + lvl };
    let width = rl + cols.len();
    let mut cells = vec![vec![Value::Empty; width]; hrows + rows.len()];
    let mut put = |r: usize, c: usize, v: Value| {
        if let Some(x) = cells.get_mut(r).and_then(|row| row.get_mut(c)) {
            *x = v;
        }
    };
    if nc > 0 {
        if nd == 1 {
            put(0, 0, Value::Text(dname(Some(0))));
        }
        if l.compact {
            let cap = l
                .col_header_caption
                .clone()
                .unwrap_or_else(|| "列ラベル".into());
            put(0, rl, Value::Text(cap));
        } else {
            for (i, &f) in col_f.iter().enumerate() {
                put(0, rl + i, name(f));
            }
            if vals_on_cols {
                let cap = l.data_caption.clone().unwrap_or_else(|| "値".into());
                put(0, rl + nc, Value::Text(cap));
            }
        }
    }
    if nr > 0 {
        if l.compact {
            let cap = l
                .row_header_caption
                .clone()
                .unwrap_or_else(|| "行ラベル".into());
            put(hrows - 1, 0, Value::Text(cap));
        } else {
            for (i, &f) in row_f.iter().enumerate() {
                put(hrows - 1, i, name(f));
            }
        }
    }
    for (j, col) in cols.iter().enumerate() {
        for (lvl, v) in &col.headers {
            put(hrow(*lvl), rl + j, v.clone());
        }
    }
    for (i, row) in rows.iter().enumerate() {
        let r = hrows + i;
        for (c, v) in &row.labels {
            put(r, *c, v.clone());
        }
        let Some(rp) = &row.prefix else { continue };
        for (j, col) in cols.iter().enumerate() {
            let Some(d) = col.data else { continue };
            let v = acc
                .get(&(rp.clone(), col.prefix.clone()))
                .and_then(|a| a.get(d))
                .map_or(Value::Empty, |a| a.result(&data[d].subtotal));
            put(r, rl + j, v);
        }
    }
    let pages = t
        .pages
        .iter()
        .map(|p| {
            let f = p.field as usize;
            let sel = p
                .item
                .and_then(|x| items(f).get(x as usize))
                .map_or(Value::Text(ALL.into()), label);
            (text(&name(f)), sel)
        })
        .collect();
    Ok(PivotGrid {
        cells,
        first_header_row: fhr,
        first_data_row: fdr,
        first_data_col: rl as u32,
        pages,
    })
}

/// 元の範囲（見出しの行を含む `rows` 行 × `cols` 列）がキャッシュの上限に収まるか
/// （読み込みの上限と同じ: レコード数≦max_rows、フィールド数≦max_cols、値の数≦max_cells）。
pub(crate) fn source_fits(rows: u64, cols: u64, l: &SmlLimits) -> bool {
    let records = rows.saturating_sub(1);
    records <= l.max_rows && cols <= l.max_cols && records.saturating_mul(cols) <= l.max_cells
}

/// 元の範囲の見出しとレコードからキャッシュを作り直す（Excel の「更新」）。戻り値の2つ目は
/// 古いフィールドの番号 → 新しい番号。
///
/// フィールドは見出しの列の順。同じ名前（大文字小文字を区別しない）の古いフィールドの共有項目を
/// そのまま引き継ぐので、隠した項目・フィルター・並びの番号はそのまま使える（新しい値は共有項目に
/// 足さない。表の項目はレコードの値から集める）。
// shortcut: 見出しに無い古いフィールド（計算フィールドや消えた列）は後ろに残し値は空にする。
// 消えた列を Excel のようにフィールドから外すのは、保存を書く SH-M5-1 で決める。
pub fn build_cache(
    old: &PivotCache,
    header: Vec<String>,
    records: Vec<Vec<CacheValue>>,
) -> (PivotCache, Vec<u32>) {
    let mut fields: Vec<CacheField> = Vec::with_capacity(header.len());
    let mut names: HashSet<String> = HashSet::new();
    for h in header {
        // 同じ見出しは Excel と同じく後ろに番号を付ける
        let mut name = h.clone();
        let mut i = 2;
        while !names.insert(name.to_lowercase()) {
            name = format!("{h}{i}");
            i += 1;
        }
        fields.push(CacheField {
            name,
            items: Vec::new(),
        });
    }
    let width = fields.len();
    let mut map = Vec::with_capacity(old.fields.len());
    for of in &old.fields {
        let lower = of.name.to_lowercase();
        match fields.iter().position(|f| f.name.to_lowercase() == lower) {
            Some(i) => {
                if let Some(f) = fields.get_mut(i) {
                    f.items = of.items.clone();
                }
                map.push(i as u32);
            }
            None => {
                map.push(fields.len() as u32);
                fields.push(of.clone());
            }
        }
    }
    let n = fields.len();
    let records: Vec<Vec<CacheValue>> = records
        .into_iter()
        .map(|mut r| {
            r.truncate(width);
            r.resize(n, CacheValue::Missing);
            r
        })
        .collect();
    // 文字・日付のある列は、作った時から共有項目を持つ（Excel と同じ。フィルターの項目に出す）。
    for (i, f) in fields.iter_mut().enumerate().take(width) {
        let listed = records.iter().any(|r| {
            matches!(
                r.get(i),
                Some(CacheValue::Text(_) | CacheValue::Date(_) | CacheValue::Bool(_))
            )
        });
        if !listed {
            continue;
        }
        let mut seen: HashSet<Key> = f.items.iter().map(key).collect();
        for v in records.iter().filter_map(|r| r.get(i)) {
            if seen.insert(key(v)) {
                f.items.push(v.clone());
            }
        }
    }
    let cache = PivotCache {
        part: old.part.clone(),
        source: old.source.clone(),
        fields,
        records,
    };
    (cache, map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pivot::{CacheSource, DataField, PageField, PivotLayout};
    use std::sync::Arc;

    fn t(s: &str) -> CacheValue {
        CacheValue::Text(s.into())
    }
    fn n(v: f64) -> CacheValue {
        CacheValue::Number(v)
    }
    fn vt(s: &str) -> Value {
        Value::Text(s.into())
    }
    fn vn(v: f64) -> Value {
        Value::Number(v)
    }
    const E: Value = Value::Empty;

    /// 地域・品名・大きさ・売上の8件。
    fn cache() -> Arc<PivotCache> {
        let rec = |r: &str, p: &str, s: &str, v: f64| vec![t(r), t(p), t(s), n(v)];
        let field = |name: &str| CacheField {
            name: name.into(),
            items: Vec::new(),
        };
        Arc::new(PivotCache {
            part: "c".into(),
            source: CacheSource::Other(String::new()),
            fields: vec![
                field("Region"),
                field("Product"),
                field("Size"),
                field("Sales"),
            ],
            records: vec![
                rec("West", "Pear", "S", 40.0),
                rec("East", "Apple", "S", 10.0),
                rec("East", "Apple", "L", 50.0),
                rec("East", "Pear", "S", 30.0),
                rec("West", "Apple", "L", 20.0),
                rec("North", "Pear", "L", 5.0),
                rec("East", "Apple", "S", 1.0),
                rec("West", "Pear", "L", 4.0),
            ],
        })
    }

    fn table(rows: Vec<AxisField>, cols: Vec<AxisField>, data: Vec<DataField>) -> PivotTable {
        PivotTable {
            part: "p".into(),
            name: "P".into(),
            location: (3, 1, 3, 1),
            first_header_row: 0,
            first_data_row: 0,
            first_data_col: 0,
            rows,
            cols,
            pages: Vec::new(),
            data,
            hidden: vec![Vec::new(); 4],
            order: vec![Vec::new(); 4],
            subtotals: vec![true; 4],
            layout: PivotLayout::default(),
            cache: cache(),
        }
    }

    fn sum() -> Vec<DataField> {
        vec![DataField {
            name: "Sum of Sales".into(),
            field: 3,
            subtotal: Subtotal::Sum,
        }]
    }

    use AxisField::{Field as F, Values};

    #[test]
    fn pivot_compact_two_row_fields_with_column_field() {
        // 手で計算: East: Apple L50 S11 / Pear S30。North: Pear L5。West: Apple L20 / Pear L4 S40
        let g = pivot_grid(&table(vec![F(0), F(1)], vec![F(2)], sum())).unwrap();
        let want = vec![
            vec![vt("Sum of Sales"), vt("列ラベル"), E, E],
            vec![vt("行ラベル"), vt("L"), vt("S"), vt("総計")],
            vec![vt("East"), vn(50.0), vn(41.0), vn(91.0)],
            vec![vt("Apple"), vn(50.0), vn(11.0), vn(61.0)],
            vec![vt("Pear"), E, vn(30.0), vn(30.0)],
            vec![vt("North"), vn(5.0), E, vn(5.0)],
            vec![vt("Pear"), vn(5.0), E, vn(5.0)],
            vec![vt("West"), vn(24.0), vn(40.0), vn(64.0)],
            vec![vt("Apple"), vn(20.0), E, vn(20.0)],
            vec![vt("Pear"), vn(4.0), vn(40.0), vn(44.0)],
            vec![vt("総計"), vn(79.0), vn(81.0), vn(160.0)],
        ];
        assert_eq!(g.cells, want);
        assert_eq!(
            (g.first_header_row, g.first_data_row, g.first_data_col),
            (1, 2, 1)
        );
    }

    #[test]
    fn pivot_tabular_subtotals_at_bottom_and_hidden_subtotal() {
        let mut p = table(vec![F(0), F(1)], vec![], sum());
        p.layout.compact = false;
        // 並び（pivotField の items）で West を先頭に。残りの East・North は昇順で後ろ
        p.cache = {
            let mut c = (*cache()).clone();
            c.fields[0].items = vec![t("North"), t("West")];
            Arc::new(c)
        };
        p.order[0] = vec![1];
        let g = pivot_grid(&p).unwrap();
        let want = vec![
            vec![vt("Region"), vt("Product"), vt("Sum of Sales")],
            vec![vt("West"), vt("Apple"), vn(20.0)],
            vec![E, vt("Pear"), vn(44.0)],
            vec![vt("West 集計"), E, vn(64.0)],
            vec![vt("East"), vt("Apple"), vn(61.0)],
            vec![E, vt("Pear"), vn(30.0)],
            vec![vt("East 集計"), E, vn(91.0)],
            vec![vt("North"), vt("Pear"), vn(5.0)],
            vec![vt("North 集計"), E, vn(5.0)],
            vec![vt("総計"), E, vn(160.0)],
        ];
        assert_eq!(g.cells, want);
        assert_eq!(
            (g.first_header_row, g.first_data_row, g.first_data_col),
            (1, 1, 2)
        );
        // 小計を切る・総計を切る
        p.subtotals[0] = false;
        p.layout.row_grand_totals = false;
        let g = pivot_grid(&p).unwrap();
        assert_eq!(g.cells.len(), 6);
        assert_eq!(g.cells[5], vec![vt("North"), vt("Pear"), vn(5.0)]);
    }

    #[test]
    fn pivot_outline_puts_subtotal_on_parent_row() {
        let mut p = table(vec![F(0), F(1)], vec![], sum());
        p.layout.compact = false;
        p.layout.outline = true;
        p.pages = vec![PageField {
            field: 2,
            item: None,
        }];
        p.subtotals[0] = false;
        let g = pivot_grid(&p).unwrap();
        assert_eq!(
            g.cells[..4].to_vec(),
            vec![
                vec![vt("Region"), vt("Product"), vt("Sum of Sales")],
                vec![vt("East"), E, E],
                vec![E, vt("Apple"), vn(61.0)],
                vec![E, vt("Pear"), vn(30.0)],
            ]
        );
        assert_eq!(g.pages, vec![("Size".to_string(), vt("(すべて)"))]);
    }

    #[test]
    fn pivot_values_on_columns_with_column_field_and_all_kinds() {
        let d = |name: &str, subtotal| DataField {
            name: name.into(),
            field: 3,
            subtotal,
        };
        let data = vec![d("Sum", Subtotal::Sum), d("Count", Subtotal::Count)];
        let mut p = table(vec![F(1)], vec![F(0), Values], data);
        // フィルター: Size = S（S の4件: West Pear 40, East Apple 10, East Pear 30, East Apple 1）
        p.cache = {
            let mut c = (*cache()).clone();
            c.fields[2].items = vec![t("L"), t("S")];
            Arc::new(c)
        };
        p.pages = vec![PageField {
            field: 2,
            item: Some(1),
        }];
        let g = pivot_grid(&p).unwrap();
        let want = vec![
            vec![E, vt("列ラベル"), E, E, E, E, E],
            vec![
                E,
                vt("East"),
                E,
                vt("West"),
                E,
                vt("総計 Sum"),
                vt("総計 Count"),
            ],
            vec![
                vt("行ラベル"),
                vt("Sum"),
                vt("Count"),
                vt("Sum"),
                vt("Count"),
                E,
                E,
            ],
            vec![vt("Apple"), vn(11.0), vn(2.0), E, E, vn(11.0), vn(2.0)],
            vec![
                vt("Pear"),
                vn(30.0),
                vn(1.0),
                vn(40.0),
                vn(1.0),
                vn(70.0),
                vn(2.0),
            ],
            vec![
                vt("総計"),
                vn(41.0),
                vn(3.0),
                vn(40.0),
                vn(1.0),
                vn(81.0),
                vn(4.0),
            ],
        ];
        assert_eq!(g.cells, want);
        assert_eq!(
            (g.first_header_row, g.first_data_row, g.first_data_col),
            (1, 3, 1)
        );
        assert_eq!(g.pages, vec![("Size".to_string(), vt("S"))]);
    }

    #[test]
    fn pivot_aggregates_follow_excel_for_text_errors_and_empty() {
        let mut acc = Acc::default();
        for v in [n(4.0), t("x"), CacheValue::Missing, n(-2.0)] {
            acc.add(&v);
        }
        // 個数は文字も数え、空は数えない。平均は数値だけ（(4-2)/2）
        assert_eq!(acc.result(&Subtotal::Count), vn(3.0));
        assert_eq!(acc.result(&Subtotal::Sum), vn(2.0));
        assert_eq!(acc.result(&Subtotal::Average), vn(1.0));
        assert_eq!(acc.result(&Subtotal::Max), vn(4.0));
        assert_eq!(acc.result(&Subtotal::Min), vn(-2.0));
        let mut text = Acc::default();
        text.add(&t("x"));
        assert_eq!(
            text.result(&Subtotal::Average),
            Value::Error("#DIV/0!".into())
        );
        assert_eq!(text.result(&Subtotal::Sum), vn(0.0));
        assert_eq!(text.result(&Subtotal::Max), vn(0.0));
        text.add(&CacheValue::Error("#N/A".into()));
        assert_eq!(text.result(&Subtotal::Sum), Value::Error("#N/A".into()));
        assert_eq!(text.result(&Subtotal::Count), vn(2.0));
    }

    #[test]
    fn pivot_items_sort_ascending_case_insensitive_and_blank_last() {
        let mut c = (*cache()).clone();
        c.records = vec![
            vec![t("b"), t("x"), t("x"), n(1.0)],
            vec![CacheValue::Missing, t("x"), t("x"), n(2.0)],
            vec![n(10.0), t("x"), t("x"), n(3.0)],
            vec![t("B"), t("x"), t("x"), n(4.0)],
            vec![n(9.0), t("x"), t("x"), n(5.0)],
            vec![t("a"), t("x"), t("x"), n(6.0)],
        ];
        let mut p = table(vec![F(0)], vec![], sum());
        p.cache = Arc::new(c);
        let g = pivot_grid(&p).unwrap();
        let col: Vec<Value> = g.cells.iter().map(|r| r[0].clone()).collect();
        let sums: Vec<Value> = g.cells.iter().map(|r| r[1].clone()).collect();
        assert_eq!(
            col,
            vec![
                vt("行ラベル"),
                vn(9.0),
                vn(10.0),
                vt("a"),
                vt("b"),
                vt("(空白)"),
                vt("総計")
            ]
        );
        assert_eq!(
            sums,
            vec![
                vt("Sum of Sales"),
                vn(5.0),
                vn(3.0),
                vn(6.0),
                vn(5.0),
                vn(2.0),
                vn(21.0)
            ]
        );
    }

    #[test]
    fn pivot_unsupported_layouts_are_refused() {
        let two = vec![sum()[0].clone(), sum()[0].clone()];
        assert!(pivot_grid(&table(vec![F(0), Values], vec![], two.clone())).is_err());
        assert!(pivot_grid(&table(vec![], vec![Values, F(0)], two)).is_err());
        assert!(pivot_grid(&table(vec![F(4)], vec![], sum())).is_err());
        let mut other = sum();
        other[0].subtotal = Subtotal::Other("stdDev".into());
        assert!(pivot_grid(&table(vec![F(0)], vec![], other)).is_err());
    }

    #[test]
    fn pivot_source_limit_exact_and_one_over() {
        let l = SmlLimits {
            max_rows: 3,
            max_cols: 2,
            max_cells: 6,
            ..SmlLimits::default()
        };
        // 見出し + 3 件 × 2 列: レコード 3 と値 6 はちょうど
        assert!(source_fits(4, 2, &l));
        assert!(!source_fits(5, 2, &l));
        assert!(!source_fits(4, 3, &l));
        let l = SmlLimits { max_cells: 5, ..l };
        assert!(!source_fits(4, 2, &l));
    }

    #[test]
    fn pivot_build_cache_keeps_items_and_maps_fields_by_name() {
        let mut old = (*cache()).clone();
        old.fields[0].items = vec![t("East"), t("West")];
        old.fields.push(CacheField {
            name: "Bonus".into(),
            items: Vec::new(),
        });
        let header = vec!["sales".into(), "Region".into(), "New".into(), "New".into()];
        let (c, map) = build_cache(&old, header, vec![vec![n(1.0), t("East"), t("z")]]);
        let names: Vec<&str> = c.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            ["sales", "Region", "New", "New2", "Product", "Size", "Bonus"]
        );
        assert_eq!(map, vec![1, 4, 5, 0, 6]);
        assert_eq!(c.fields[1].items, vec![t("East"), t("West")]);
        let m = CacheValue::Missing;
        assert_eq!(
            c.records,
            vec![vec![
                n(1.0),
                t("East"),
                t("z"),
                m.clone(),
                m.clone(),
                m.clone(),
                m
            ]]
        );
    }
}
