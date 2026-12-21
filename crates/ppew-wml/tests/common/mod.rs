//! テスト共通: 最小の .docx を組む・書いた .docx を外から読み返す（WR-M5-1x）。
#![allow(dead_code)]
use quick_xml::Reader;
use quick_xml::events::Event;
use std::io::{Cursor, Read, Write};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";

/// `body` を本文にした最小の .docx。`extra` は足す部品（名前, 中身）、`rels` は本文の rels に足す
/// `<Relationship>`、`overrides` は `[Content_Types].xml` に足す `<Override>`。
pub fn mini_docx(body: &str, extra: &[(&str, &str)], rels: &str, overrides: &str) -> Vec<u8> {
    let hdr = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let mut parts: Vec<(String, String)> = vec![
        (
            "[Content_Types].xml".into(),
            format!(
                "{hdr}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"{CT}.document.main+xml\"/>{overrides}</Types>"
            ),
        ),
        (
            "_rels/.rels".into(),
            format!(
                "{hdr}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{R}/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
            ),
        ),
        (
            "word/_rels/document.xml.rels".into(),
            format!(
                "{hdr}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}</Relationships>"
            ),
        ),
        (
            "word/document.xml".into(),
            format!(
                "{hdr}<w:document xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr></w:body></w:document>"
            ),
        ),
    ];
    parts.extend(extra.iter().map(|(n, c)| (n.to_string(), c.to_string())));
    let mut z = Vec::new();
    {
        let mut w = zip::ZipWriter::new(Cursor::new(&mut z));
        let o = zip::write::SimpleFileOptions::default();
        for (n, c) in &parts {
            w.start_file(n.as_str(), o).unwrap();
            w.write_all(c.as_bytes()).unwrap();
        }
        w.finish().unwrap();
    }
    z
}

pub fn read_parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut a = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..a.len())
        .map(|i| {
            let mut f = a.by_index(i).unwrap();
            let mut v = Vec::new();
            f.read_to_end(&mut v).unwrap();
            (f.name().unwrap().to_string(), v)
        })
        .collect()
}

pub fn part_text(bytes: &[u8], name: &str) -> String {
    read_parts(bytes)
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| String::from_utf8(v).unwrap())
        .unwrap_or_default()
}

fn attrs_of(e: &quick_xml::events::BytesStart) -> Vec<(String, String)> {
    e.attributes()
        .flatten()
        .map(|a| {
            (
                String::from_utf8_lossy(a.key.as_ref()).into_owned(),
                a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .map(|v| v.into_owned())
                    .unwrap_or_default(),
            )
        })
        .collect()
}

/// 書いた .docx を外から読み返す検査（WR-M5-1x）: すべての .xml・.rels が整形式、rels の内部の Target が
/// 部品として存在し、すべての部品に内容の種類（Default か Override）がある。
pub fn assert_wellformed_docx(bytes: &[u8]) {
    let parts = read_parts(bytes);
    let names: Vec<&str> = parts.iter().map(|(n, _)| n.as_str()).collect();
    let mut defaults: Vec<String> = vec![];
    let mut overrides: Vec<String> = vec![];
    for (name, data) in &parts {
        if !(name.ends_with(".xml") || name.ends_with(".rels")) {
            continue;
        }
        let mut r = Reader::from_reader(data.as_slice());
        let mut depth = 0i32;
        loop {
            match r.read_event().unwrap_or_else(|e| panic!("{name}: {e}")) {
                Event::Start(e) => {
                    depth += 1;
                    collect(name, &e, &names, &mut defaults, &mut overrides);
                }
                Event::Empty(e) => collect(name, &e, &names, &mut defaults, &mut overrides),
                Event::End(_) => depth -= 1,
                Event::Eof => break,
                _ => {}
            }
        }
        assert_eq!(depth, 0, "{name}: 閉じていない要素");
    }
    for n in &names {
        if *n == "[Content_Types].xml" {
            continue;
        }
        let ext = n.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        assert!(
            overrides.contains(&format!("/{n}")) || defaults.contains(&ext),
            "{n}: 内容の種類がありません"
        );
    }
}

fn collect(
    part: &str,
    e: &quick_xml::events::BytesStart,
    names: &[&str],
    defaults: &mut Vec<String>,
    overrides: &mut Vec<String>,
) {
    let local = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
    let at = attrs_of(e);
    let get = |k: &str| at.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    match local.as_str() {
        "Default" => defaults.extend(get("Extension").map(|x| x.to_ascii_lowercase())),
        "Override" => overrides.extend(get("PartName")),
        "Relationship" if part.ends_with(".rels") => {
            if get("TargetMode").as_deref() == Some("External") {
                return;
            }
            let t = get("Target").unwrap_or_default();
            let owner_dir = part
                .split("/_rels/")
                .next()
                .filter(|d| *d != part && !d.is_empty() && !d.starts_with('_'))
                .unwrap_or("");
            let full = match t.strip_prefix('/') {
                Some(abs) => abs.to_string(),
                None if owner_dir.is_empty() => t.clone(),
                None => format!("{owner_dir}/{t}"),
            };
            assert!(
                names.contains(&full.as_str()),
                "{part}: {t} の部品がありません"
            );
        }
        _ => {}
    }
}
