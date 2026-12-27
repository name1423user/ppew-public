//! Excel は開くのに IronCalc が開けない .xlsx を、開く前に直す（開くときと保存の元の両方に当てる）。
//! - styles.xml が無い・fonts や cellStyles などの節が無い（Apache POI や小さな生成ツール）
//! - `<row>` `<c>` に `r`（番地）が無い（ストリーム書き出しのツール）
//!
//! 直す所が無ければ何も変えない。

use ppew_core::package::Package;
use quick_xml::events::{BytesStart, Event};

const STYLES: &str = "/xl/styles.xml";
const MAIN_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

/// styles.xml の最上位の節（スキーマの順）と、無いか空のときに入れる中身。
const SECTIONS: [(&str, &str); 11] = [
    ("numFmts", ""),
    (
        "fonts",
        r#"<font><sz val="11"/><name val="Calibri"/><family val="2"/></font>"#,
    ),
    (
        "fills",
        r#"<fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>"#,
    ),
    (
        "borders",
        "<border><left/><right/><top/><bottom/><diagonal/></border>",
    ),
    (
        "cellStyleXfs",
        r#"<xf numFmtId="0" fontId="0" fillId="0" borderId="0"/>"#,
    ),
    (
        "cellXfs",
        r#"<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>"#,
    ),
    (
        "cellStyles",
        r#"<cellStyle name="Normal" xfId="0" builtinId="0"/>"#,
    ),
    ("dxfs", ""),
    ("tableStyles", ""),
    ("colors", ""),
    ("extLst", ""),
];

/// 直した .xlsx。直す所が無い・読めないなら None。
pub(crate) fn repair(pkg: &Package) -> Option<Vec<u8>> {
    let mut changes = ppew_ooxml::PartChanges::new();
    if pkg.contains(STYLES) {
        let xml = String::from_utf8(pkg.read_xml_part(STYLES).ok()?).ok()?;
        if let Some(fixed) = fill_styles(&xml) {
            changes.insert(STYLES.into(), fixed.into_bytes());
        }
    } else {
        add_styles(pkg, &mut changes)?;
    }
    for name in pkg
        .part_names()
        .filter(|n| n.starts_with("/xl/worksheets/") && n.ends_with(".xml"))
    {
        let Ok(xml) = pkg.read_xml_part(name) else {
            continue;
        };
        if let Some(fixed) = add_refs(&xml) {
            changes.insert(name.to_string(), fixed);
        }
    }
    if changes.is_empty() {
        return None;
    }
    ppew_ooxml::save_with_parts_to_vec(pkg, &changes, &[]).ok()
}

/// styles.xml の部品・関係・内容の種類を足す。関係が別の場所の styles を指すときは触らない。
fn add_styles(pkg: &Package, changes: &mut ppew_ooxml::PartChanges) -> Option<()> {
    const RELS: &str = "/xl/_rels/workbook.xml.rels";
    const TYPES: &str = "/[Content_Types].xml";
    let rels = String::from_utf8(pkg.read_xml_part(RELS).ok()?).ok()?;
    if rels.contains("/relationships/styles\"") {
        return None;
    }
    let types = String::from_utf8(pkg.read_xml_part(TYPES).ok()?).ok()?;
    let before_end = |xml: &str, add: &str| {
        let at = xml.rfind("</")?;
        Some(format!("{}{add}{}", &xml[..at], &xml[at..]).into_bytes())
    };
    let rel = r#"<Relationship xmlns="http://schemas.openxmlformats.org/package/2006/relationships" Id="rIdPpewStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
    changes.insert(RELS.into(), before_end(&rels, rel)?);
    let ty = r#"<Override xmlns="http://schemas.openxmlformats.org/package/2006/content-types" PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#;
    changes.insert(TYPES.into(), before_end(&types, ty)?);
    let empty = format!(r#"<styleSheet xmlns="{MAIN_NS}"></styleSheet>"#);
    changes.insert(STYLES.into(), fill_styles(&empty)?.into_bytes());
    Some(())
}

/// 無いか空の節を足した styles.xml。そろっていれば None。
fn fill_styles(xml: &str) -> Option<String> {
    let mut r = quick_xml::Reader::from_str(xml);
    let mut depth = 0;
    let mut prefix = String::new();
    // (節の名前, 開始位置, 終了位置, 子がある)
    let mut found: Vec<(String, usize, usize, bool)> = Vec::new();
    // ルートの中身の終わり（`</styleSheet>` の手前）
    let mut close = None;
    loop {
        let start = r.buffer_position() as usize;
        let ev = r.read_event().ok()?;
        let end = r.buffer_position() as usize;
        let local = |e: &BytesStart| String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
        match ev {
            Event::Start(e) => {
                if depth == 0 {
                    if let Some(p) = e.name().prefix() {
                        prefix = format!("{}:", String::from_utf8_lossy(p.as_ref()));
                    }
                } else if depth == 1 {
                    found.push((local(&e), start, end, false));
                } else if depth == 2 {
                    found.last_mut()?.3 = true;
                }
                depth += 1;
            }
            Event::Empty(e) => {
                if depth == 0 {
                    // `<styleSheet/>` だけの形
                    let open = xml[start..end].trim_end_matches("/>");
                    let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                    return fill_styles(&format!("{}{open}></{name}>", &xml[..start]));
                } else if depth == 1 {
                    found.push((local(&e), start, end, false));
                } else if depth == 2 {
                    found.last_mut()?.3 = true;
                }
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 1 {
                    found.last_mut()?.2 = end;
                } else if depth == 0 {
                    close = Some(start);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let close = close?;
    let order = |name: &str| SECTIONS.iter().position(|s| s.0 == name);
    // (置き換える範囲, 入れる文字)
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for (i, (name, body)) in SECTIONS.iter().enumerate() {
        if body.is_empty() {
            continue;
        }
        let have = found.iter().find(|f| f.0 == *name);
        if have.is_some_and(|f| f.3) {
            continue;
        }
        let body = body
            .replace("</", "\u{1}")
            .replace('<', &format!("<{prefix}"))
            .replace('\u{1}', &format!("</{prefix}"));
        let count = if *name == "fills" { 2 } else { 1 };
        let section = format!(r#"<{prefix}{name} count="{count}">{body}</{prefix}{name}>"#);
        match have {
            Some(&(_, from, to, _)) => edits.push((from, to, section)),
            None => {
                let at = found
                    .iter()
                    .find(|f| order(&f.0).is_some_and(|o| o > i))
                    .map_or(close, |f| f.1);
                edits.push((at, at, section));
            }
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(xml.len() + 1024);
    let mut done = 0;
    edits.sort_by_key(|e| e.0);
    for (from, to, text) in edits {
        out.push_str(xml.get(done..from)?);
        out.push_str(&text);
        done = to;
    }
    out.push_str(xml.get(done..)?);
    Some(out)
}

/// `r` の無い `<row>` `<c>` に番地を書き足したシート。最初の行とセルに `r` があれば None。
// shortcut: 途中から `r` が無くなるシートは直さない（そういうツールは見つかっていない）
fn add_refs(xml: &[u8]) -> Option<Vec<u8>> {
    let has_r = |e: &BytesStart| e.try_get_attribute("r").ok().flatten().is_some();
    let mut probe = quick_xml::Reader::from_reader(xml);
    let (mut row_seen, mut missing) = (false, false);
    loop {
        match probe.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"row" => {
                    row_seen = true;
                    missing |= !has_r(&e);
                }
                b"c" if row_seen => {
                    missing |= !has_r(&e);
                    break;
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    if !missing {
        return None;
    }
    let mut r = quick_xml::Reader::from_reader(xml);
    let mut w = quick_xml::Writer::new(Vec::with_capacity(xml.len() * 5 / 4));
    let (mut row, mut col) = (0u32, 0u32);
    let mut add = |e: &mut BytesStart| {
        let value = e
            .try_get_attribute("r")
            .ok()
            .flatten()
            .and_then(|a| String::from_utf8(a.value.into_owned()).ok());
        match e.local_name().as_ref() {
            b"row" => {
                row = value
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| row.saturating_add(1));
                col = 0;
                if !has_r(e) {
                    e.push_attribute(("r", row.to_string().as_str()));
                }
            }
            b"c" => match value {
                Some(v) => col = crate::save::col_index(&v) as u32,
                None => {
                    col = col.saturating_add(1);
                    e.push_attribute(("r", format!("{}{row}", col_name(col)).as_str()));
                }
            },
            _ => {}
        }
    };
    loop {
        let ev = match r.read_event().ok()? {
            Event::Eof => break,
            Event::Start(mut e) => {
                add(&mut e);
                Event::Start(e)
            }
            Event::Empty(mut e) => {
                add(&mut e);
                Event::Empty(e)
            }
            ev => ev,
        };
        w.write_event(ev).ok()?;
    }
    Some(w.into_inner())
}

/// 1 始まりの列番号を A, B, …, AA に。
fn col_name(mut col: u32) -> String {
    let mut out = Vec::new();
    while col > 0 {
        out.push(b'A' + ((col - 1) % 26) as u8);
        col = (col - 1) / 26;
    }
    out.iter().rev().map(|&b| b as char).collect()
}
