//! 列の幅・行の高さ・非表示の保存（SH-M5-1a）。`<cols>` と `<row>` の ht・customHeight・hidden を、
//! 開いた時と違う所だけ書き換える。ほかの属性（style・bestFit・spans・s など）と変えていない要素は元のまま。

use crate::Workbook;
use crate::save::SaveError;
use crate::style_save::StyleMap;
use ironcalc::base::types::{Col, Row};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::{BTreeMap, BTreeSet};

/// 開始タグの（属性の名前, 値の生の文字列）の並び。
type Attrs = Vec<(String, String)>;

/// IronCalc が ht の無い行に使う高さ（ironcalc-0.9.1 import/sheet_data.rs:38）。比べるときに合わせる。
const IRONCALC_DEFAULT_ROW_PT: f64 = 14.5;

/// 列か行の状態（幅・高さを手で決めたか, その値, 非表示か, 書式番号）。書式番号は列の style、
/// 行の customFormat が付いたときの s（モデルではモデルの番号、元の属性では元の番号。変えていなければ同じ）。
type State = (bool, Option<u64>, bool, Option<i32>);

const NONE: State = (false, None, false, None);

fn broken() -> SaveError {
    SaveError::Broken("cols・row の形が不正")
}

/// `xml[start..]` で始まる開始タグを読み、（タグの終わりの次の位置, 属性, 空要素か）を返す。
/// 属性値の中の `>` や `'` の属性も quick_xml で正しく読む。
pub(crate) fn read_tag(xml: &str, start: usize) -> Result<(usize, Attrs, bool), SaveError> {
    let mut r = Reader::from_str(&xml[start..]);
    let (e, empty) = match r.read_event().map_err(|_| broken())? {
        Event::Start(e) => (e, false),
        Event::Empty(e) => (e, true),
        _ => return Err(broken()),
    };
    let mut attrs = Vec::new();
    for a in e.attributes() {
        let a = a.map_err(|_| broken())?;
        let k = String::from_utf8_lossy(a.key.as_ref()).into_owned();
        // `'` で囲んだ値の中の `"` は、`"` で囲み直すので逃がす。
        let v = String::from_utf8_lossy(&a.value).replace('"', "&quot;");
        attrs.push((k, v));
    }
    let end = start + usize::try_from(r.buffer_position()).map_err(|_| broken())?;
    Ok((end, attrs, empty))
}

fn get<'a>(attrs: &'a Attrs, k: &str) -> Option<&'a str> {
    attrs.iter().find(|a| a.0 == k).map(|a| a.1.as_str())
}

/// 属性を置き換える（無ければ末尾に足す。`None` なら消す）。ほかの属性の並びは変えない。
fn set(attrs: &mut Attrs, k: &str, v: Option<String>) {
    match (attrs.iter().position(|a| a.0 == k), v) {
        (Some(i), Some(v)) => attrs[i].1 = v,
        (Some(i), None) => {
            attrs.remove(i);
        }
        (None, Some(v)) => attrs.push((k.to_string(), v)),
        (None, None) => {}
    }
}

pub(crate) fn tag(name: &str, attrs: &Attrs, empty: bool) -> String {
    let mut s = format!("<{name}");
    for (k, v) in attrs {
        s.push_str(&format!(" {k}=\"{v}\""));
    }
    s.push_str(if empty { "/>" } else { ">" });
    s
}

/// xsd:boolean（IronCalc と同じ読み方。`1`・`true` だけ真）。
fn flag(attrs: &Attrs, k: &str) -> bool {
    get(attrs, k).is_some_and(|v| {
        let v = v.trim();
        v == "1" || v.eq_ignore_ascii_case("true")
    })
}

fn num(attrs: &Attrs, k: &str) -> Option<f64> {
    get(attrs, k).and_then(|v| v.trim().parse().ok())
}

fn col_state(c: Option<&Col>) -> State {
    c.map_or(NONE, |c| {
        (
            c.custom_width,
            c.custom_width.then(|| c.width.to_bits()),
            c.hidden,
            c.style,
        )
    })
}

fn row_state(r: Option<&Row>) -> State {
    r.map_or(NONE, |r| {
        (
            r.custom_height,
            r.custom_height.then(|| r.height.to_bits()),
            r.hidden,
            r.custom_format.then_some(r.s),
        )
    })
}

/// 書式番号の属性（IronCalc と同じ読み方。数でなければ 0）。
fn style_attr(a: &Attrs, k: &str) -> Option<i32> {
    get(a, k).map(|v| v.parse().unwrap_or(0))
}

/// 元の `<row>` の属性の状態（IronCalc の読み方に合わせる）。
fn row_attrs_state(a: &Attrs) -> State {
    let custom = flag(a, "customHeight");
    let ht = num(a, "ht").unwrap_or(IRONCALC_DEFAULT_ROW_PT);
    let s = flag(a, "customFormat").then(|| style_attr(a, "s").unwrap_or(0));
    (custom, custom.then(|| ht.to_bits()), flag(a, "hidden"), s)
}

/// 元の `<col>` の属性の状態。
fn col_attrs_state(a: &Attrs) -> State {
    let custom = flag(a, "customWidth");
    let w = num(a, "width").unwrap_or(0.0);
    (
        custom,
        custom.then(|| w.to_bits()),
        flag(a, "hidden"),
        style_attr(a, "style"),
    )
}

/// シートの XML の `<cols>` と `<row>` を、モデルの列・行の設定に合わせる。
/// `layout` は幅・高さ・非表示が開いた時と違うシートか（違わなければ `<cols>` と行の設定は触らない）。
/// `auto` は文字に合わせて広げた行の高さ（0 始まりの行, px）。編集したセルのある行だけ書く。
pub(crate) fn patch_layout(
    xml: &mut String,
    wb: &Workbook,
    styles: &StyleMap,
    sheet: u32,
    layout: bool,
    auto: &[(u32, f64)],
) -> Result<(), SaveError> {
    let ws = wb
        .model
        .workbook
        .worksheet(sheet)
        .map_err(|_| SaveError::Broken("シートが無い"))?;
    if layout {
        patch_cols(xml, &ws.cols, styles)?;
    }
    // 範囲の書式の長方形の行も、セルを作るやり方と同じく編集した行に入れる
    let dirty_rows: BTreeSet<i32> = wb
        .dirty
        .iter()
        .filter(|d| d.0 == sheet)
        .map(|d| d.1)
        .collect();
    let wide = if auto.is_empty() {
        Vec::new()
    } else {
        wb.wide_rows(sheet)
    };
    let in_wide = |r: i32| in_spans(&wide, r);
    let auto: BTreeMap<i32, f64> = auto
        .iter()
        .filter_map(|&(r, px)| {
            let r = i32::try_from(r).ok()? + 1;
            (dirty_rows.contains(&r) || in_wide(r)).then_some((r, px * 72.0 / 96.0))
        })
        .collect();
    if !layout && auto.is_empty() {
        return Ok(());
    }
    // フィルターで隠した行も hidden で書く（モデルでは手の非表示と分けて持つ。D-048）
    let mut rows = ws.rows.clone();
    if let Some(f) = wb.auto_filter(sheet) {
        for x in rows.iter_mut().filter(|x| f.hidden.contains(&x.r)) {
            x.hidden = true;
        }
        let have: BTreeSet<i32> = rows.iter().map(|x| x.r).collect();
        for &r in f.hidden.iter().filter(|r| !have.contains(r)) {
            rows.push(Row {
                r,
                height: IRONCALC_DEFAULT_ROW_PT,
                custom_format: false,
                custom_height: false,
                s: 0,
                hidden: true,
            });
        }
    }
    patch_rows(xml, &rows, layout, &auto, styles)
}

/// 行 `r` が区間（昇順で重ならない（始め, 終わり））のどれかに入るか。
fn in_spans(spans: &[(i32, i32)], r: i32) -> bool {
    // r 以下で始まる最後の区間だけ見ればよい
    let i = spans.partition_point(|&(a, _)| a <= r);
    i.checked_sub(1)
        .and_then(|j| spans.get(j))
        .is_some_and(|x| x.1 >= r)
}

/// 列の区切り（1 列ずつの小区間）ごとの1片。
struct Piece {
    min: i32,
    max: i32,
    /// 元の `<col>` の番号（あれば）。
    orig: Option<usize>,
    /// 元と状態が違う（書き換えた）か。
    changed: bool,
    attrs: Attrs,
}

fn patch_cols(xml: &mut String, cols: &[Col], styles: &StyleMap) -> Result<(), SaveError> {
    if xml.matches("<cols>").count() + xml.matches("<cols ").count() > 1 {
        return Err(SaveError::Unsupported(
            "列の設定（cols）が2つあるシートの列の幅・非表示はまだ保存できません",
        ));
    }
    // 元の <col> の（min, max, 属性, 元の文字列）。
    let mut orig: Vec<(i32, i32, Attrs, String)> = Vec::new();
    let span = match xml.find("<cols>").or_else(|| xml.find("<cols ")) {
        Some(s) => {
            let (open_end, _, empty) = read_tag(xml, s)?;
            let end = if empty {
                open_end
            } else {
                let close = open_end + xml[open_end..].find("</cols>").ok_or_else(broken)?;
                let mut pos = open_end;
                while let Some(i) = xml[pos..close].find("<col ") {
                    let start = pos + i;
                    let (e, a, empty) = read_tag(xml, start)?;
                    let e = if empty {
                        e
                    } else {
                        e + xml[e..close].find("</col>").ok_or_else(broken)? + 6
                    };
                    let int = |k| get(&a, k).and_then(|v| v.trim().parse::<i32>().ok());
                    let (min, max) = (
                        int("min").ok_or_else(broken)?,
                        int("max").ok_or_else(broken)?,
                    );
                    orig.push((min, max, a, xml[start..e].to_string()));
                    pos = e;
                }
                close + 7
            };
            Some((s, end))
        }
        None => None,
    };
    // 区切り: 元の <col> とモデルの列の端。
    let mut cuts: BTreeSet<i32> = BTreeSet::new();
    for (a, b) in orig
        .iter()
        .map(|o| (o.0, o.1))
        .chain(cols.iter().map(|c| (c.min, c.max)))
    {
        cuts.insert(a);
        cuts.insert(b.saturating_add(1));
    }
    let cuts: Vec<i32> = cuts.into_iter().collect();
    // 区間を含む要素を二分探索で引く（要素どうしは重ならない）。
    let mut by_min: Vec<usize> = (0..orig.len()).collect();
    by_min.sort_by_key(|&i| orig[i].0);
    let mut model: Vec<&Col> = cols.iter().collect();
    model.sort_by_key(|c| c.min);
    let mut pieces: Vec<Piece> = Vec::new();
    for w in cuts.windows(2) {
        let (min, max) = (w[0], w[1] - 1);
        let k = by_min.partition_point(|&i| orig[i].0 <= min);
        let oi = k
            .checked_sub(1)
            .map(|k| by_min[k])
            .filter(|&i| max <= orig[i].1);
        let k = model.partition_point(|c| c.min <= min);
        let mc = k.checked_sub(1).map(|k| model[k]).filter(|c| max <= c.max);
        let want = col_state(mc);
        let had = oi.map_or(NONE, |i| col_attrs_state(&orig[i].2));
        if want == had {
            if let Some(i) = oi {
                pieces.push(Piece {
                    min,
                    max,
                    orig: Some(i),
                    changed: false,
                    attrs: orig[i].2.clone(),
                });
            }
            continue;
        }
        let mut attrs = match oi {
            Some(i) => orig[i].2.clone(),
            None => vec![
                ("min".into(), String::new()),
                ("max".into(), String::new()),
                (
                    "width".into(),
                    mc.map_or(crate::style::DEFAULT_COL_WIDTH, |c| c.width)
                        .to_string(),
                ),
            ],
        };
        if let Some(c) = mc.filter(|c| c.custom_width) {
            set(&mut attrs, "width", Some(c.width.to_string()));
        }
        set(&mut attrs, "customWidth", want.0.then(|| "1".into()));
        set(&mut attrs, "hidden", want.2.then(|| "1".into()));
        let style = want.3.map(|k| styles.out(k, had.3).to_string());
        set(&mut attrs, "style", style);
        pieces.push(Piece {
            min,
            max,
            orig: oi,
            changed: true,
            attrs,
        });
    }
    // 隣り合う同じ設定の片を1つにする（変えていない別々の <col> どうしは元のまま分けておく）。
    let mut merged: Vec<Piece> = Vec::new();
    for p in pieces {
        if let Some(q) = merged.last_mut()
            && q.max + 1 == p.min
            && same_but_range(&q.attrs, &p.attrs)
            && (q.changed || p.changed || q.orig == p.orig)
        {
            q.max = p.max;
            q.changed |= p.changed;
            if q.orig != p.orig {
                q.orig = None;
            }
            continue;
        }
        merged.push(p);
    }
    if !merged.iter().any(|p| p.changed) {
        return Ok(());
    }
    let mut out = String::new();
    for p in &merged {
        match p.orig.map(|i| &orig[i]) {
            Some(o) if !p.changed && o.0 == p.min && o.1 == p.max => out.push_str(&o.3),
            _ => {
                let mut a = p.attrs.clone();
                set(&mut a, "min", Some(p.min.to_string()));
                set(&mut a, "max", Some(p.max.to_string()));
                out.push_str(&tag("col", &a, true));
            }
        }
    }
    match span {
        Some((s, e)) => {
            // cols は属性を持たない（CT_Cols）。空の <cols> は不正なので要素ごと消す。
            let rep = if out.is_empty() {
                String::new()
            } else {
                format!("<cols>{out}</cols>")
            };
            xml.replace_range(s..e, &rep);
        }
        // mutants: equivalent — 変えた片が1つ以上あるとここへ来て、どの片も out に書くので out は空にならない
        None if !out.is_empty() => {
            // CT_Worksheet では cols は sheetData の直前。
            let at = crate::save::find_markup(xml, 0, "<sheetData")
                .ok_or(SaveError::Broken("sheetData が無い"))?;
            xml.insert_str(at, &format!("<cols>{out}</cols>"));
        }
        None => {}
    }
    Ok(())
}

fn same_but_range(a: &Attrs, b: &Attrs) -> bool {
    let f = |x: &Attrs| -> Vec<(String, String)> {
        x.iter()
            .filter(|(k, _)| k != "min" && k != "max")
            .cloned()
            .collect()
    };
    f(a) == f(b)
}

fn patch_rows(
    xml: &mut String,
    rows: &[Row],
    layout: bool,
    auto: &BTreeMap<i32, f64>,
    styles: &StyleMap,
) -> Result<(), SaveError> {
    let no_data = || SaveError::Broken("sheetData が無い");
    let sd = crate::save::find_markup(xml, 0, "<sheetData").ok_or_else(no_data)?;
    let (sd_open_end, _, empty) = read_tag(xml, sd)?;
    let model: BTreeMap<i32, &Row> = rows.iter().map(|r| (r.r, r)).collect();
    // 元に <row> が無く、モデルで手で決めた高さか非表示の行（足す）。
    let mut pending: Vec<&Row> = rows
        .iter()
        .filter(|r| layout && row_state(Some(r)) != NONE)
        .collect();
    pending.sort_by_key(|r| r.r);
    let mut pending = pending.into_iter().peekable();
    let new_row = |r: &Row| {
        let mut a: Attrs = vec![("r".into(), r.r.to_string())];
        if r.custom_height {
            a.push(("ht".into(), r.height.to_string()));
            a.push(("customHeight".into(), "1".into()));
        }
        if r.hidden {
            a.push(("hidden".into(), "1".into()));
        }
        if r.custom_format {
            a.push(("s".into(), styles.out(r.s, None).to_string()));
            a.push(("customFormat".into(), "1".into()));
        }
        tag("row", &a, true)
    };
    let mut out = String::with_capacity(xml.len());
    out.push_str(&xml[..sd_open_end]);
    if empty {
        // `<sheetData/>` は足す行があれば開く。
        let adds: String = pending.map(new_row).collect();
        if adds.is_empty() {
            return Ok(());
        }
        out.truncate(sd);
        out.push_str(&format!("<sheetData>{adds}</sheetData>"));
        out.push_str(&xml[sd_open_end..]);
        *xml = out;
        return Ok(());
    }
    let sd_end = crate::save::find_markup(xml, sd_open_end, "</sheetData>").ok_or_else(no_data)?;
    let mut pos = sd_open_end;
    // mutants: equivalent — sd_end は `</sheetData>` の位置なので、そこから `<row ` は始まらない（`<=` でも同じ）
    while let Some(start) = crate::save::find_markup(xml, pos, "<row ").filter(|&s| s < sd_end) {
        let (tag_end, mut a, empty) = read_tag(xml, start)?;
        let rn: i32 = get(&a, "r")
            .and_then(|v| v.parse().ok())
            .ok_or_else(broken)?;
        out.push_str(&xml[pos..start]);
        while let Some(r) = pending.next_if(|r| r.r < rn) {
            out.push_str(&new_row(r));
        }
        while pending.next_if(|r| r.r == rn).is_some() {}
        let want = row_state(model.get(&rn).copied());
        let had = row_attrs_state(&a);
        let mut changed = false;
        if layout && want != had {
            if let Some(r) = model.get(&rn).filter(|r| r.custom_height) {
                set(&mut a, "ht", Some(r.height.to_string()));
            }
            set(&mut a, "customHeight", want.0.then(|| "1".into()));
            set(&mut a, "hidden", want.2.then(|| "1".into()));
            if want.3 != had.3 {
                let s = want.3.map(|k| styles.out(k, had.3).to_string());
                set(&mut a, "s", s);
                set(&mut a, "customFormat", want.3.map(|_| "1".into()));
            }
            changed = true;
        }
        // 文字に合わせて広げた高さは customHeight を付けずに ht だけ（Excel の自動の高さ）。
        if let Some(&pt) = auto.get(&rn).filter(|_| !want.0 && !want.2)
            && num(&a, "ht") != Some(pt)
        {
            set(&mut a, "ht", Some(pt.to_string()));
            changed = true;
        }
        if changed {
            out.push_str(&tag("row", &a, empty));
        } else {
            out.push_str(&xml[start..tag_end]);
        }
        pos = tag_end;
    }
    out.push_str(&xml[pos..sd_end]);
    for r in pending {
        out.push_str(&new_row(r));
    }
    out.push_str(&xml[sd_end..]);
    *xml = out;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(min: i32, max: i32, width: f64, custom: bool, hidden: bool) -> Col {
        Col {
            min,
            max,
            width,
            custom_width: custom,
            hidden,
            style: None,
        }
    }

    fn row(r: i32, height: f64, custom: bool, hidden: bool) -> Row {
        Row {
            r,
            height,
            custom_format: false,
            custom_height: custom,
            s: 0,
            hidden,
        }
    }

    #[test]
    fn split_col_keeps_other_attributes_and_untouched_cols() {
        let mut xml = concat!(
            r#"<worksheet><cols> <col min="1" max="1" width="5" customWidth="1" bestFit="1"/>"#,
            r#"<col min='2' max='4' width='9' style='3' customWidth='1' outlineLevel="1"/></cols><sheetData/></worksheet>"#
        )
        .to_string();
        let styled = |c: Col| Col {
            style: Some(3),
            ..c
        };
        let cols = [
            col(1, 1, 5.0, true, false),
            styled(col(2, 2, 9.0, true, false)),
            styled(col(3, 3, 9.0, true, true)),
            styled(col(4, 4, 9.0, true, false)),
        ];
        patch_cols(&mut xml, &cols, &StyleMap::default()).unwrap();
        assert_eq!(
            xml,
            concat!(
                r#"<worksheet><cols><col min="1" max="1" width="5" customWidth="1" bestFit="1"/>"#,
                r#"<col min="2" max="2" width="9" style="3" customWidth="1" outlineLevel="1"/>"#,
                r#"<col min="3" max="3" width="9" style="3" customWidth="1" outlineLevel="1" hidden="1"/>"#,
                r#"<col min="4" max="4" width="9" style="3" customWidth="1" outlineLevel="1"/></cols>"#,
                r#"<sheetData/></worksheet>"#
            )
        );
    }

    #[test]
    fn hidden_only_keeps_original_width_string() {
        let mut xml =
            r#"<cols><col min="1" max="1" width="9.140625"/></cols><sheetData/>"#.to_string();
        patch_cols(
            &mut xml,
            &[col(1, 1, 9.140625, false, true)],
            &StyleMap::default(),
        )
        .unwrap();
        assert_eq!(
            xml,
            r#"<cols><col min="1" max="1" width="9.140625" hidden="1"/></cols><sheetData/>"#
        );
        // 再表示しても幅だけの要素は残す
        patch_cols(
            &mut xml,
            &[col(1, 1, 9.140625, false, false)],
            &StyleMap::default(),
        )
        .unwrap();
        assert_eq!(
            xml,
            r#"<cols><col min="1" max="1" width="9.140625"/></cols><sheetData/>"#
        );
        // 何も違わなければ空白も含めて触らない
        let orig = r#"<cols> <col min="1" max="1" width="9"/> </cols><sheetData/>"#;
        let mut xml = orig.to_string();
        patch_cols(
            &mut xml,
            &[col(1, 1, 9.0, false, false)],
            &StyleMap::default(),
        )
        .unwrap();
        assert_eq!(xml, orig);
    }

    #[test]
    fn two_cols_elements_are_refused() {
        let mut xml =
            r#"<cols><col min="1" max="1" width="9"/></cols><cols></cols><sheetData/>"#.to_string();
        assert!(matches!(
            patch_cols(
                &mut xml,
                &[col(1, 1, 9.0, true, false)],
                &StyleMap::default()
            ),
            Err(SaveError::Unsupported(_))
        ));
    }

    #[test]
    fn row_tags_with_quotes_and_gt_in_values() {
        let mut xml = concat!(
            r#"<sheetData><row r='1' spans='1:2' x14ac:dyDescent="0.25" foo="a&gt;b"><c r="A1"/></row>"#,
            r#"<row r="2" ht="20" s="3" customFormat="1"/><row r="5" foo=">"/></sheetData>"#
        )
        .to_string();
        let rows = [
            row(1, 14.5, false, true),
            Row {
                custom_format: true,
                s: 3,
                ..row(2, 20.0, false, true)
            },
            row(3, 30.0, true, false),
            row(5, 14.5, false, false),
        ];
        patch_rows(
            &mut xml,
            &rows,
            true,
            &BTreeMap::new(),
            &StyleMap::default(),
        )
        .unwrap();
        assert_eq!(
            xml,
            concat!(
                r#"<sheetData><row r="1" spans="1:2" x14ac:dyDescent="0.25" foo="a&gt;b" hidden="1"><c r="A1"/></row>"#,
                r#"<row r="2" ht="20" s="3" customFormat="1" hidden="1"/><row r="3" ht="30" customHeight="1"/>"#,
                r#"<row r="5" foo=">"/></sheetData>"#
            )
        );
    }

    #[test]
    fn format_edit_col_style_and_row_format_are_written() {
        let mut xml = concat!(
            r#"<cols><col min="1" max="2" width="9" style="3"/></cols>"#,
            r#"<sheetData><row r="1" s="3" customFormat="1" spans="1:1"/><row r="2"/></sheetData>"#
        )
        .to_string();
        // B だけ書式 5 に、C に書式 4 を足す。行 1 の書式を外し、行 2 と（無かった）行 4 に書式を付ける
        let cols = [
            Col {
                style: Some(3),
                ..col(1, 1, 9.0, false, false)
            },
            Col {
                style: Some(5),
                ..col(2, 2, 9.0, false, false)
            },
            Col {
                style: Some(4),
                ..col(3, 3, 9.140625, false, false)
            },
        ];
        patch_cols(&mut xml, &cols, &StyleMap::default()).unwrap();
        let fmt = |r: i32, s: i32| Row {
            custom_format: true,
            s,
            ..row(r, 14.5, false, false)
        };
        let rows = [fmt(2, 6), fmt(4, 7)];
        patch_rows(
            &mut xml,
            &rows,
            true,
            &BTreeMap::new(),
            &StyleMap::default(),
        )
        .unwrap();
        assert_eq!(
            xml,
            concat!(
                r#"<cols><col min="1" max="1" width="9" style="3"/><col min="2" max="2" width="9" style="5"/>"#,
                r#"<col min="3" max="3" width="9.140625" style="4"/></cols>"#,
                r#"<sheetData><row r="1" spans="1:1"/><row r="2" s="6" customFormat="1"/>"#,
                r#"<row r="4" s="7" customFormat="1"/></sheetData>"#
            )
        );
    }

    #[test]
    fn rows_open_empty_sheet_data_only_when_needed() {
        let mut xml = "<sheetData/>".to_string();
        patch_rows(
            &mut xml,
            &[row(2, 14.5, false, false)],
            true,
            &BTreeMap::new(),
            &StyleMap::default(),
        )
        .unwrap();
        assert_eq!(xml, "<sheetData/>");
        patch_rows(
            &mut xml,
            &[row(2, 14.5, false, true)],
            true,
            &BTreeMap::new(),
            &StyleMap::default(),
        )
        .unwrap();
        assert_eq!(xml, r#"<sheetData><row r="2" hidden="1"/></sheetData>"#);
    }

    #[test]
    fn layout_unchanged_row_keeps_original_ht_string() {
        // ht="20.0" を読み違えると書き直して "20" になる
        let orig = r#"<sheetData><row r="1" ht="20.0" customHeight="1"/></sheetData>"#;
        let mut xml = orig.to_string();
        patch_rows(
            &mut xml,
            &[row(1, 20.0, true, false)],
            true,
            &BTreeMap::new(),
            &StyleMap::default(),
        )
        .unwrap();
        assert_eq!(xml, orig);
    }

    #[test]
    fn layout_rows_untouched_without_layout() {
        // layout が偽なら、モデルと違う行（非表示）でも書き換えない
        let orig = r#"<sheetData><row r="1" spans="1:1"/></sheetData>"#;
        let mut xml = orig.to_string();
        patch_rows(
            &mut xml,
            &[row(1, 14.5, false, true)],
            false,
            &BTreeMap::new(),
            &StyleMap::default(),
        )
        .unwrap();
        assert_eq!(xml, orig);
    }

    #[test]
    fn layout_unchanged_col_style_is_not_rewritten() {
        // style="3" を読み違えると書き直して `/>` の前の空白が消える
        let orig = r#"<cols><col min="1" max="1" width="9" style="3" /></cols><sheetData/>"#;
        let mut xml = orig.to_string();
        let c = Col {
            style: Some(3),
            ..col(1, 1, 9.0, false, false)
        };
        patch_cols(&mut xml, &[c], &StyleMap::default()).unwrap();
        assert_eq!(xml, orig);
    }

    #[test]
    fn layout_cols_and_cols_with_attributes_are_refused() {
        let mut xml =
            r#"<cols><col min="1" max="1" width="9"/></cols><cols x="1"></cols><sheetData/>"#
                .to_string();
        assert!(matches!(
            patch_cols(
                &mut xml,
                &[col(1, 1, 9.0, true, false)],
                &StyleMap::default()
            ),
            Err(SaveError::Unsupported(_))
        ));
    }

    #[test]
    fn layout_col_with_end_tag_is_copied_whole() {
        let mut xml = concat!(
            r#"<cols><col min="1" max="1" width="9"></col><col min="2" max="2" width="9"/></cols>"#,
            r#"<sheetData/>"#
        )
        .to_string();
        let cols = [col(1, 1, 9.0, false, false), col(2, 2, 9.0, false, true)];
        patch_cols(&mut xml, &cols, &StyleMap::default()).unwrap();
        assert_eq!(
            xml,
            concat!(
                r#"<cols><col min="1" max="1" width="9"></col><col min="2" max="2" width="9" hidden="1"/></cols>"#,
                r#"<sheetData/>"#
            )
        );
    }

    #[test]
    fn layout_split_and_rejoined_col_keeps_original_string() {
        // モデルで 1 と 2〜3 に分かれていても、同じ設定なら元の <col>（空白つき）のまま
        let mut xml = r#"<cols><col min="1" max="3" width="9" /></cols><sheetData/>"#.to_string();
        let cols = [
            col(1, 1, 9.0, false, false),
            col(2, 3, 9.0, false, false),
            col(5, 5, 9.0, false, true),
        ];
        patch_cols(&mut xml, &cols, &StyleMap::default()).unwrap();
        assert_eq!(
            xml,
            concat!(
                r#"<cols><col min="1" max="3" width="9" /><col min="5" max="5" width="9" hidden="1"/></cols>"#,
                r#"<sheetData/>"#
            )
        );
    }

    #[test]
    fn layout_in_spans_checks_both_ends() {
        let spans = [(2, 4), (7, 7)];
        let got: Vec<i32> = (0..10).filter(|&r| in_spans(&spans, r)).collect();
        assert_eq!(got, [2, 3, 4, 7]);
        assert!(!in_spans(&[], 1));
    }
}
