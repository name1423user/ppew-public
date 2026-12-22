//! UX-03「つながった数字」の記録（D-167）。文書の中の customXml 部品 1 つに、
//! Sheets のどのファイル・シート・セルから入れた数字かを覚える。
//! 元のファイルを読むのは呼ぶ側（利用者に確かめてから）。ここは読み書きと比較だけ。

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
