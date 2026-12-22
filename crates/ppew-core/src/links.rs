//! UX-03「つながった数字」の記録（D-167）。文書の中の customXml 部品 1 つに、
//! Sheets のどのファイル・シート・セルから入れた数字かを覚える。
//! 元のファイルを読むのは呼ぶ側（利用者に確かめてから）。ここは読み書きと比較だけ。

use std::path::{Component, Path};

use quick_xml::Reader;
use quick_xml::XmlVersion;
use quick_xml::escape::escape;
use quick_xml::events::Event;

use crate::package::{OpenError, check_xml};

const NS: &str = "urn:ppew:links:1";
/// 壊れた・細工された部品で一覧が膨らまないための上限。
const MAX_LINKS: usize = 1000;

/// 1 つのつながり。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// 文書のフォルダから見た相対パス（`/` 区切り）。
    pub file: String,
    pub sheet: String,
    /// `B3` の形。
    pub cell: String,
    /// 文書に入れてある表示どおりの文字。
    pub value: String,
    /// 文書のどこか。形は各アプリが決める。
    pub place: String,
}

/// 文書に残してよい相対パスか。絶対パス・`..`・ドライブ名・URL は、利用者名が漏れたり
/// 関係ないファイルを指したりするので受け付けない。
pub fn safe_source_path(path: &str) -> bool {
    !path.contains(['\\', ':']) && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// `source` を、文書 `doc` のフォルダから見た相対パスにする。同じフォルダかその下でなければ `None`。
pub fn relative_source(doc: &Path, source: &Path) -> Option<String> {
    let rest = source.strip_prefix(doc.parent()?).ok()?;
    let parts = rest
        .components()
        .map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(parts.join("/")).filter(|p| safe_source_path(p))
}

/// `B3` の形を（行, 列）にする（どちらも 1 から）。
pub fn parse_cell(cell: &str) -> Option<(i32, i32)> {
    let digits = cell.find(|c: char| c.is_ascii_digit())?;
    let (letters, row) = cell.split_at(digits);
    if letters.is_empty() || letters.len() > 3 || !letters.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let col = letters
        .bytes()
        .fold(0, |n, b| n * 26 + i32::from(b - b'A' + 1));
    let row: i32 = row.parse().ok()?;
    (row > 0).then_some((row, col))
}

/// Sheets の「つなげる形でコピー」がクリップボードに付ける控え。絶対パスを持つのはここだけで、
/// 文書に書くときは [`relative_source`] を通す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copied {
    pub path: String,
    pub sheet: String,
    pub cell: String,
    pub value: String,
}

const CLIP_TAG: &str = "ppew-link1";
const CLIP_SEP: char = '\u{1f}';

impl Copied {
    pub fn encode(&self) -> String {
        [CLIP_TAG, &self.path, &self.sheet, &self.cell, &self.value].join("\u{1f}")
    }

    pub fn decode(text: &str) -> Option<Self> {
        let mut parts = text.split(CLIP_SEP);
        if parts.next()? != CLIP_TAG {
            return None;
        }
        let mut next = || parts.next().map(str::to_owned);
        let copied = Self {
            path: next()?,
            sheet: next()?,
            cell: next()?,
            value: next()?,
        };
        parts.next().is_none().then_some(copied)
    }
}

/// customXml の部品にする。`safe_source_path` でないつながりは書かない。
pub fn to_xml(links: &[Link]) -> String {
    let mut xml = format!(r#"<?xml version="1.0" encoding="UTF-8"?><links xmlns="{NS}">"#);
    for l in links
        .iter()
        .filter(|l| safe_source_path(&l.file))
        .take(MAX_LINKS)
    {
        xml += &format!(
            r#"<link file="{}" sheet="{}" cell="{}" value="{}" place="{}"/>"#,
            escape(&l.file),
            escape(&l.sheet),
            escape(&l.cell),
            escape(&l.value),
            escape(&l.place),
        );
    }
    xml + "</links>"
}

/// この部品が私たちのつながりの一覧か（書き直す部品を選ぶため。中身が空でも真）。
pub fn is_links_part(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(256)];
    head.windows(NS.len()).any(|w| w == NS.as_bytes())
}

/// 部品を読む。ほかの customXml（根が違う）は空。危ないパスのつながりは捨てる。
pub fn from_xml(bytes: &[u8]) -> Result<Vec<Link>, OpenError> {
    check_xml(bytes)?;
    let mut reader = Reader::from_reader(bytes);
    let mut links = Vec::new();
    let mut root_seen = false;
    loop {
        let event = reader.read_event().map_err(|_| OpenError::InvalidXml)?;
        let (Event::Start(e) | Event::Empty(e)) = event else {
            if matches!(event, Event::Eof) {
                return Ok(links);
            }
            continue;
        };
        let attr = |name: &str| -> Result<String, OpenError> {
            match e.try_get_attribute(name) {
                Ok(Some(a)) => a
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map(|v| v.into_owned())
                    .map_err(|_| OpenError::InvalidXml),
                Ok(None) => Ok(String::new()),
                Err(_) => Err(OpenError::InvalidXml),
            }
        };
        if !root_seen {
            if e.name().as_ref() != b"links" || attr("xmlns")? != NS {
                return Ok(links);
            }
            root_seen = true;
        } else if e.name().as_ref() == b"link" && links.len() < MAX_LINKS {
            let link = Link {
                file: attr("file")?,
                sheet: attr("sheet")?,
                cell: attr("cell")?,
                value: attr("value")?,
                place: attr("place")?,
            };
            if safe_source_path(&link.file) {
                links.push(link);
            }
        }
    }
}

/// 元の表と違っているつながりの（番号, 新しい文字）。`current` が `None`（読めない・無い）の
/// ものは出さない。何も書き換えない。
pub fn stale(links: &[Link], current: impl Fn(&Link) -> Option<String>) -> Vec<(usize, String)> {
    links
        .iter()
        .enumerate()
        .filter_map(|(i, l)| current(l).filter(|v| *v != l.value).map(|v| (i, v)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(file: &str, value: &str) -> Link {
        Link {
            file: file.into(),
            sheet: "予算 <1>".into(),
            cell: "B3".into(),
            value: value.into(),
            place: "slide2/shape4".into(),
        }
    }

    #[test]
    fn round_trips_and_drops_unsafe_paths() {
        let good = link("表/予算&\"案\".xlsx", "1,200");
        let mut all = vec![good.clone()];
        for bad in ["/tmp/a.xlsx", "../a.xlsx", "C:/a.xlsx", "a\\b.xlsx", ""] {
            assert!(!safe_source_path(bad), "{bad}");
            all.push(link(bad, "1"));
        }
        let xml = to_xml(&all);
        assert!(!xml.contains("/tmp/"));
        assert_eq!(from_xml(xml.as_bytes()).unwrap(), vec![good]);
        // 人が書き換えた部品でも、危ないパスは読まない。
        let forged = format!(r#"<links xmlns="{NS}"><link file="../a.xlsx"/></links>"#);
        assert!(from_xml(forged.as_bytes()).unwrap().is_empty());
        assert!(
            from_xml(b"<other><link file=\"a\"/></other>")
                .unwrap()
                .is_empty()
        );
        assert!(from_xml(b"<!DOCTYPE links []><links/>").is_err());
    }

    #[test]
    fn relative_paths_and_clipboard() {
        assert_eq!(parse_cell("B3"), Some((3, 2)));
        assert_eq!(parse_cell("AA10"), Some((10, 27)));
        for bad in ["", "3", "B", "b3", "B0", "ABCD1", "B-1"] {
            assert_eq!(parse_cell(bad), None, "{bad}");
        }
        let doc = Path::new("/w/資料/a.pptx");
        let rel = |s: &str| relative_source(doc, Path::new(s));
        assert_eq!(rel("/w/資料/表/b.xlsx").as_deref(), Some("表/b.xlsx"));
        assert_eq!(rel("/w/b.xlsx"), None);
        assert_eq!(rel("/w/資料/../b.xlsx"), None);
        let c = Copied {
            path: "/w/b.xlsx".into(),
            sheet: "s".into(),
            cell: "A1".into(),
            value: "1,000".into(),
        };
        assert_eq!(Copied::decode(&c.encode()), Some(c.clone()));
        assert_eq!(Copied::decode("1,000"), None);
        assert_eq!(Copied::decode(&(c.encode() + "\u{1f}x")), None);
        assert!(is_links_part(to_xml(&[]).as_bytes()));
        assert!(!is_links_part(b"<other/>"));
    }

    #[test]
    fn lists_only_changed_values() {
        let links = [
            link("a.xlsx", "1"),
            link("a.xlsx", "2"),
            link("gone.xlsx", "3"),
        ];
        let got = stale(&links, |l| (l.file == "a.xlsx").then(|| "2".to_string()));
        assert_eq!(got, vec![(0, "2".to_string())]);
    }
}
