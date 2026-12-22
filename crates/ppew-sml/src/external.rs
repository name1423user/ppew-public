//! AC-010: 「更新」を押したときだけ、外部参照の先のブックを読んで値を取り直す。読むファイルを選んで
//! 開くのは画面の側で、ここはファイルに触らない。

use crate::{CalcPanicked, FrozenKind, Value, Workbook, on_calc_stack};
use ppew_core::package::{Limits, Package, open_package_bytes, resolve_target};
use quick_xml::events::Event;
use std::collections::HashMap;

/// 開いた時のバイト列から、外部参照の先を `[1]`, `[2]`… の順で返す。この端末のファイルでない先
/// （URL・ネットワークの場所）と読めないものは `None`。
pub fn external_links(original: &[u8]) -> Vec<Option<String>> {
    let Ok(pkg) = open_package_bytes(original.to_vec(), &Limits::default()) else {
        return Vec::new();
    };
    let ids: Vec<String> = elements(&pkg, "/xl/workbook.xml", "externalReference")
        .into_iter()
        .filter_map(|a| a.get("id").cloned())
        .collect();
    let by_id = |part: &str| -> HashMap<String, String> {
        elements(&pkg, part, "Relationship")
            .into_iter()
            .filter_map(|a| Some((a.get("Id")?.clone(), a.get("Target")?.clone())))
            .collect()
    };
    let book = by_id("/xl/_rels/workbook.xml.rels");
    ids.iter()
        .map(|id| {
            let part = resolve_target("/xl/workbook.xml", book.get(id)?).ok()?;
            let (dir, name) = part.rsplit_once('/')?;
            let rels = by_id(&format!("{dir}/_rels/{name}.rels"));
            local_path(rels.values().next()?)
        })
        .collect()
}

fn elements(pkg: &Package, part: &str, name: &str) -> Vec<HashMap<String, String>> {
    let Ok(xml) = pkg.read_xml_part(part) else {
        return Vec::new();
    };
    let mut r = quick_xml::Reader::from_reader(xml.as_slice());
    let mut out = Vec::new();
    loop {
        match r.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) if e.local_name().as_ref() == name.as_bytes() => {
                out.push(
                    e.attributes()
                        .filter_map(Result::ok)
                        .filter_map(|a| {
                            let key = String::from_utf8_lossy(a.key.local_name().as_ref()).into();
                            let v = std::str::from_utf8(&a.value).ok()?;
                            let v = quick_xml::escape::unescape(v).ok()?.into_owned();
                            Some((key, v))
                        })
                        .collect(),
                );
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

/// リンク先の書き方をファイルのパスにする。`file:` 以外の URL とネットワークの場所は断る。
fn local_path(target: &str) -> Option<String> {
    let rest = match target.strip_prefix("file:") {
        // `file:///C:/a` と `file:///a`。`file://host/a` はネットワークなので下の検査で落ちる
        Some(r) => r.strip_prefix("//").unwrap_or(r),
        None => target,
    };
    let mut bytes = Vec::with_capacity(rest.len());
    let mut it = rest.bytes();
    while let Some(b) = it.next() {
        let hex = |c: u8| (c as char).to_digit(16);
        let mut ahead = it.clone();
        match (b, ahead.next().and_then(hex), ahead.next().and_then(hex)) {
            (b'%', Some(h), Some(l)) => {
                bytes.push((h * 16 + l) as u8);
                it = ahead;
            }
            _ => bytes.push(b),
        }
    }
    let path = String::from_utf8(bytes).ok()?.replace('\\', "/");
    // `/C:/…` はドライブ名の前の `/` を除く
    let path = match path.strip_prefix('/') {
        Some(p) if p.as_bytes().get(1) == Some(&b':') => p.to_string(),
        _ => path,
    };
    let drive = path.as_bytes().get(1) == Some(&b':');
    let scheme = !drive && path.split('/').next().is_some_and(|s| s.contains(':'));
    // `file://host/…` は上で `host/…` になるので、`file:` の相対の形は受けない
    let relative_url = target.starts_with("file:") && !drive && !path.starts_with('/');
    (!path.is_empty() && !path.starts_with("//") && !scheme && !relative_url).then_some(path)
}

/// 数式の `[n]シート!` を `name(n, シート)` の返すシート名に置き換える。文字列の中は触らない。
/// 1つでも置き換えられなければ（相手が無い・ブック全体の名前の参照）`None`。
fn rewrite(formula: &str, mut name: impl FnMut(usize, &str) -> Option<String>) -> Option<String> {
    let mut out = String::new();
    let mut rest = formula;
    while let Some(c) = rest.chars().next() {
        if c == '"' {
            let end = rest[1..].find('"').map_or(rest.len(), |i| i + 2);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        let quoted = c == '\'';
        let body = rest.strip_prefix('\'').unwrap_or(rest);
        let link = body.strip_prefix('[').and_then(|b| {
            let (n, after) = b.split_once(']')?;
            Some((n.parse::<usize>().ok()?, after))
        });
        if let Some((n, after)) = link {
            let end = if quoted {
                // 名前の中の `'` は `''`
                let mut at = 0;
                loop {
                    let i = at + after[at..].find('\'')?;
                    if after[i + 1..].starts_with('\'') {
                        at = i + 2;
                    } else {
                        break i;
                    }
                }
            } else {
                after.find('!')?
            };
            let sheet = after[..end].replace("''", "'");
            out.push_str(&name(n, &sheet)?);
            rest = &after[end + usize::from(quoted)..];
            continue;
        }
        if quoted {
            // 外部でない `'シート名'` はそのまま
            let end = rest[1..].find('\'').map_or(rest.len(), |i| i + 2);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    Some(out)
}

impl Workbook {
    /// 外部参照のセルの値を `books`（`books[0]` が `[1]`。読めなかったものは `None`）から取り直し、
    /// 値が変わったセルの数を返す。相手が無いセルは前の値のまま。
    // shortcut: 元に戻すには入らない（行の挿入などの元に戻すは、取り直す前の値に戻すことがある）。
    // 名前の定義の中の外部参照は取り直さない
    pub fn refresh_external(&mut self, books: &[Option<Workbook>]) -> Result<usize, CalcPanicked> {
        let cells = self.external_ref_cells();
        if cells.is_empty() {
            return Ok(0);
        }
        // 写しに相手のシートを足して、置き換えた式を計算する
        let mut scratch = self.save_copy()?;
        let new_values = on_calc_stack(|| {
            let mut added: HashMap<(usize, String), String> = HashMap::new();
            let mut done = Vec::new();
            for &pos @ (s, r, c) in &cells {
                let Some(formula) = scratch.formula_text(s, r, c, false) else {
                    continue;
                };
                let new = rewrite(&formula, |n, sheet| {
                    if let Some(name) = added.get(&(n, sheet.to_string())) {
                        return Some(name.clone());
                    }
                    let book = books.get(n.checked_sub(1)?)?.as_ref()?;
                    let from = book
                        .sheet_names()
                        .iter()
                        .position(|x| x.eq_ignore_ascii_case(sheet))?;
                    let name = format!("ppewlink{}", added.len());
                    scratch.add_values_of(&name, book, from as u32)?;
                    added.insert((n, sheet.to_string()), name.clone());
                    Some(name)
                });
                let Some(new) = new else {
                    continue;
                };
                if scratch.model.update_cell_with_formula(s, r, c, new).is_ok() {
                    scratch.frozen.remove(&pos);
                    done.push(pos);
                }
            }
            scratch.recalculate()?;
            Ok::<_, CalcPanicked>(
                done.into_iter()
                    .map(|p| (p, scratch.value(p.0, p.1, p.2)))
                    .collect::<Vec<_>>(),
            )
        })??;
        let mut changed = 0;
        for (pos, value) in new_values {
            if let Some((v, FrozenKind::External)) = self.frozen.get_mut(&pos)
                && *v != value
            {
                *v = value;
                self.dirty.insert(pos);
                changed += 1;
            }
        }
        if changed > 0 {
            on_calc_stack(|| self.recalculate())??;
        }
        Ok(changed)
    }

    /// `book` のシート `from` の値だけを持つシートを末尾に足す。
    fn add_values_of(&mut self, name: &str, book: &Workbook, from: u32) -> Option<()> {
        let at = u32::try_from(self.model.workbook.worksheets.len()).ok()?;
        let id = self
            .model
            .workbook
            .worksheets
            .iter()
            .map(|w| w.sheet_id)
            .max()?
            + 1;
        self.model.insert_sheet(name, at, Some(id)).ok()?;
        let ws = book.model.workbook.worksheet(from).ok()?;
        let cells: Vec<(i32, i32)> = ws.sheet_data.cells().map(|(r, c, _)| (r, c)).collect();
        for (r, c) in cells {
            let m = &mut self.model;
            match book.value(from, r, c) {
                Value::Empty => Ok(()),
                Value::Number(n) => m.update_cell_with_number(at, r, c, n),
                Value::Text(t) => m.update_cell_with_text(at, r, c, &t),
                Value::Bool(b) => m.update_cell_with_bool(at, r, c, b),
                // エラーの値は式として書く（計算すると同じエラーになる）
                Value::Error(e) => m.update_cell_with_formula(at, r, c, format!("={e}")),
            }
            .ok()?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_path_refuses_network_targets() {
        assert_eq!(local_path("Book%20A.xlsx").as_deref(), Some("Book A.xlsx"));
        assert_eq!(
            local_path("file:///other.xlsx").as_deref(),
            Some("/other.xlsx")
        );
        assert_eq!(
            local_path("file:///C:\\a\\b.xlsx").as_deref(),
            Some("C:/a/b.xlsx")
        );
        for bad in [
            "http://example.com/a.xlsx",
            "https://example.com/a.xlsx",
            "\\\\server\\share\\a.xlsx",
            "file://server/a.xlsx",
            "file:////server/a.xlsx",
            "%5C%5Cserver%5Ca.xlsx",
        ] {
            assert_eq!(local_path(bad), None, "{bad}");
        }
    }

    #[test]
    fn rewrite_replaces_only_external_sheet_prefixes() {
        let name = |n: usize, s: &str| (n == 1).then(|| format!("<{s}>"));
        let f = |x| rewrite(x, name);
        assert_eq!(f("=[1]S!$A$1+S2!A1").as_deref(), Some("=<S>!$A$1+S2!A1"));
        assert_eq!(
            f("=SUM('[1]It''s'!A1:B2)").as_deref(),
            Some("=SUM(<It's>!A1:B2)")
        );
        assert_eq!(
            f("=\"[1]S!\"&'a b'!A1").as_deref(),
            Some("=\"[1]S!\"&'a b'!A1")
        );
        assert_eq!(f("=[2]S!A1"), None);
    }
}
