//! テーブルの見出しを書き換えたら、部品の列の名前と、その名前を使う式（構造化参照）も直して保存する。
// shortcut: 直すのは保存するファイルだけ（開いている間に新しい名前で打った式は、開き直すまで読めない）。
// 空・同じ名前になった見出しは、列の名前を変えない（Excel は「列1」などを付ける）。

use crate::chart_save::{El, elements, load, splice};
use crate::save::{SaveError, esc};
use crate::sheet_save::{SheetMap, map_sheet_rules, open_tag, set_attr};
use crate::{Workbook, edit::parse_sqref};
use ppew_core::package::Package;
use ppew_ooxml::PartChanges;

const WORKBOOK: &str = "/xl/workbook.xml";

/// 名前を変えた列のあるテーブル。
struct Renamed {
    sheet: u32,
    name: String,
    range: (i32, i32, i32, i32),
    /// （前の名前, 今の名前）。
    columns: Vec<(String, String)>,
}

fn broken() -> SaveError {
    SaveError::Broken("テーブルの XML を読めない")
}

pub(crate) fn sync(
    pkg: &Package,
    wb: &Workbook,
    changes: &mut PartChanges,
    map: &SheetMap,
) -> Result<(), SaveError> {
    let mut tables = Vec::new();
    let mut parts = Vec::new();
    for (sheet, path) in (0u32..).zip(&map.parts) {
        for (_, part, ty) in crate::chart::rels(pkg, path) {
            if !ty.ends_with("/table") {
                continue;
            }
            let Some(xml) = load(pkg, changes, &part)? else {
                continue;
            };
            if let Some((new_xml, t)) = columns(wb, sheet, &xml)? {
                changes.insert(part.clone(), new_xml.into_bytes());
                tables.push(t);
            }
            parts.push((sheet, part));
        }
    }
    if tables.is_empty() {
        return Ok(());
    }
    // 式の中の名前を直す: セル・条件付き書式などの式、テーブルの列の式、定義された名前
    for (sheet, path) in (0u32..).zip(&map.parts) {
        let Some(mut xml) = load(pkg, changes, path)? else {
            continue;
        };
        let mut touched = formulas(&mut xml, |el, els, f| {
            let at = (el.name() == "f")
                .then(|| el.up(els)?.attr("r"))
                .flatten()
                .and_then(|r| parse_sqref(r).first().copied());
            rename_all(f, &tables, |t| {
                t.sheet == sheet
                    && at.is_some_and(|a| {
                        (t.range.0..=t.range.2).contains(&a.0)
                            && (t.range.1..=t.range.3).contains(&a.1)
                    })
            })
        })?;
        touched |= map_sheet_rules(&mut xml, |f| Ok(rename_all(f, &tables, |_| false)))?;
        if touched {
            changes.insert(path.clone(), xml.into_bytes());
        }
    }
    for (sheet, part) in parts {
        let Some(mut xml) = load(pkg, changes, &part)? else {
            continue;
        };
        let range = elements(xml.as_bytes())
            .ok_or_else(broken)?
            .first()
            .and_then(|r| parse_sqref(r.attr("ref")?).first().copied());
        if formulas(&mut xml, |_, _, f| {
            rename_all(f, &tables, |t| t.sheet == sheet && Some(t.range) == range)
        })? {
            changes.insert(part, xml.into_bytes());
        }
    }
    if let Some(mut xml) = load(pkg, changes, WORKBOOK)?
        && formulas(&mut xml, |_, _, f| rename_all(f, &tables, |_| false))?
    {
        changes.insert(WORKBOOK.to_string(), xml.into_bytes());
    }
    Ok(())
}

/// テーブルの部品の列の名前を見出しのセルに合わせる。変わらなければ `None`。
fn columns(wb: &Workbook, sheet: u32, xml: &str) -> Result<Option<(String, Renamed)>, SaveError> {
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let root = els.first().ok_or_else(broken)?;
    let range = root
        .attr("ref")
        .and_then(|r| parse_sqref(r).first().copied());
    let Some(range) = range.filter(|_| root.attr("headerRowCount") != Some("0")) else {
        return Ok(None);
    };
    let cols: Vec<&El> = els.iter().filter(|e| e.name() == "tableColumn").collect();
    let old: Vec<&str> = cols.iter().map(|e| e.attr("name").unwrap_or("")).collect();
    let mut new: Vec<String> = old.iter().map(|s| s.to_string()).collect();
    for (col, name) in (range.1..).zip(&mut new) {
        if wb.dirty.contains(&(sheet, range.0, col)) {
            // 部品の改行は `_x000a_` で書く
            let text = wb.cell_text(sheet, range.0, col);
            let text = crate::text::x_string(&text)
                .replace('\r', "_x000d_")
                .replace('\n', "_x000a_");
            if !text.is_empty() {
                *name = text;
            }
        }
    }
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let mut edits = Vec::new();
    let mut columns = Vec::new();
    for (i, el) in cols.iter().enumerate() {
        let dup = new
            .iter()
            .enumerate()
            .any(|(j, n)| j != i && same(n, &new[i]));
        if new[i] != old[i] && !dup {
            let tag = xml.get(open_tag(el)).ok_or_else(broken)?;
            edits.push((open_tag(el), set_attr(tag, "name", &new[i])));
            columns.push((old[i].to_string(), new[i].clone()));
        }
    }
    if edits.is_empty() {
        return Ok(None);
    }
    let name = root.attr("displayName").or(root.attr("name")).unwrap_or("");
    let t = Renamed {
        sheet,
        name: name.to_string(),
        range,
        columns,
    };
    Ok(Some((splice(xml, edits), t)))
}

/// 式の要素（`f`・テーブルの列の式・定義された名前）に `g` を当てる。書き換えたら true。
fn formulas(
    xml: &mut String,
    g: impl Fn(&El, &[El], &str) -> Option<String>,
) -> Result<bool, SaveError> {
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let mut edits = Vec::new();
    for el in &els {
        let is_formula = matches!(
            el.name(),
            "f" | "calculatedColumnFormula" | "totalsRowFormula" | "definedName"
        );
        let raw = xml.get(el.inner.clone()).unwrap_or("");
        if !is_formula || raw.contains('<') {
            continue;
        }
        let f = quick_xml::escape::unescape(raw).map_or(raw.to_string(), |t| t.into_owned());
        if let Some(n) = g(el, &els, &f) {
            edits.push((el.inner.clone(), esc(&n)));
        }
    }
    let changed = !edits.is_empty();
    if changed {
        *xml = splice(xml, edits);
    }
    Ok(changed)
}

fn rename_all(f: &str, tables: &[Renamed], inside: impl Fn(&Renamed) -> bool) -> Option<String> {
    let mut out: Option<String> = None;
    for t in tables {
        let now = out.as_deref().unwrap_or(f);
        if let Some(n) = rename_columns(now, &t.name, inside(t), &t.columns) {
            out = Some(n);
        }
    }
    out
}

/// 式の中の、テーブル `table` の構造化参照の列の名前を直す。表の名前の無い `[列]` は表の中の式
/// （`inside`）だけ。変わらなければ `None`。
fn rename_columns(
    f: &str,
    table: &str,
    inside: bool,
    columns: &[(String, String)],
) -> Option<String> {
    // 指定（`[...]` の中の1項目）を新しい名前にする
    let item = |s: &str, at: bool| -> String {
        let mut chars = s.chars();
        let mut plain = String::new();
        while let Some(c) = chars.next() {
            plain.extend(if c == '\'' { chars.next() } else { Some(c) });
        }
        let Some((_, new)) = columns
            .iter()
            .find(|(o, _)| o.to_lowercase() == plain.to_lowercase())
        else {
            return s.to_string();
        };
        let mut esc = String::new();
        for c in new.chars() {
            if matches!(c, '[' | ']' | '#' | '\'') {
                esc.push('\'');
            }
            esc.push(c);
        }
        // `@名前` は、記号や空白があれば `@[名前]` にする
        match at && !new.chars().all(|c| c.is_alphanumeric() || c == '_') {
            true => format!("[{esc}]"),
            false => esc,
        }
    };
    let (mut out, mut word) = (String::new(), String::new());
    let (mut depth, mut own, mut quote) = (0u32, false, None);
    // `[` の直後からの、まだ書き出していない項目
    let mut pending: Option<String> = None;
    let mut chars = f.chars();
    while let Some(c) = chars.next() {
        if depth == 0 {
            match (quote, c) {
                (Some(q), _) if c == q => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(c),
                (None, '[') => {
                    own =
                        word.to_lowercase() == table.to_lowercase() || (inside && word.is_empty());
                    depth = 1;
                    pending = Some(String::new());
                    out.push(c);
                    continue;
                }
                _ => {}
            }
            if quote.is_none() && (c.is_alphanumeric() || matches!(c, '_' | '.' | '\\')) {
                word.push(c);
            } else {
                word.clear();
            }
            out.push(c);
            continue;
        }
        match c {
            '\'' => {
                let p = pending.get_or_insert_default();
                p.push(c);
                p.extend(chars.next());
            }
            '[' | ']' => {
                if let Some(p) = pending.take() {
                    let (at, rest) = p
                        .strip_prefix('@')
                        .map_or((false, p.as_str()), |r| (true, r));
                    if at {
                        out.push('@');
                    }
                    match own && !rest.is_empty() {
                        true => out.push_str(&item(rest, at)),
                        false => out.push_str(rest),
                    }
                }
                out.push(c);
                if c == '[' {
                    depth += 1;
                    pending = Some(String::new());
                } else {
                    depth -= 1;
                    word.clear();
                }
            }
            // 項目の区切り（`[#This Row],[列]`・`[列]:[列]`）はそのまま
            _ => match &mut pending {
                Some(p) => p.push(c),
                None => out.push(c),
            },
        }
    }
    out.extend(pending);
    (out != f).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structured_references_follow_the_new_names() {
        let cols = [
            ("価格".to_string(), "税込 価格".to_string()),
            ("Qty".to_string(), "数#".to_string()),
        ];
        let go = |f: &str, inside| rename_columns(f, "T1", inside, &cols);
        assert_eq!(
            go("SUM(T1[価格])+SUM(t1[[#This Row],[qty]:[価格]])", false).as_deref(),
            Some("SUM(T1[税込 価格])+SUM(t1[[#This Row],[数'#]:[税込 価格]])")
        );
        assert_eq!(
            go("[@価格]*T1[@[Qty]]", true).as_deref(),
            Some("[@[税込 価格]]*T1[@[数'#]]")
        );
        assert_eq!(go("[@価格]", false), None);
        assert_eq!(go("T2[価格]&\"T1[価格]\"&'T1[価格]'!A1", false), None);
    }
}
