//! 元の XML のバイト位置つきの木。書き直す要素だけ差し替え、他は元のバイト列を写すために使う。

use ppew_ooxml::SaveError;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

#[derive(Debug, Default, Clone)]
pub(super) struct Raw {
    /// 接頭辞を除いた名前。
    pub name: String,
    /// 接頭辞つきの名前（閉じタグを書くのに使う）。
    pub qname: String,
    pub attrs: Vec<(String, String)>,
    /// 要素全体 `start..end`、開始タグの終わり `open_end`、終了タグの始まり `close_start`
    /// （空要素は `open_end == close_start == end`）。
    pub start: usize,
    pub open_end: usize,
    pub close_start: usize,
    pub end: usize,
    pub kids: Vec<Raw>,
}

impl Raw {
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(a, _)| a == k).map(|(_, v)| &**v)
    }
    pub fn kid(&self, name: &str) -> Option<&Raw> {
        self.kids.iter().find(|k| k.name == name)
    }
    /// 子の `name`。コンテンツコントロール（`w:sdt`）や `w:customXml` に包まれた物も中まで辿る。
    pub fn through(&self, name: &str) -> Vec<&Raw> {
        let mut out = vec![];
        for k in &self.kids {
            match k.name.as_str() {
                x if x == name => out.push(k),
                "sdt" | "sdtContent" | "customXml" => out.extend(k.through(name)),
                _ => {}
            }
        }
        out
    }
    pub fn is_empty_el(&self) -> bool {
        self.open_end == self.end
    }
    /// 名前空間の接頭辞つきで書く（`w:` または空）。
    pub fn prefix(&self) -> &str {
        self.qname
            .split_once(':')
            .map_or("", |(p, _)| &self.qname[..p.len() + 1])
    }
}

fn pos(r: &Reader<&[u8]>) -> usize {
    usize::try_from(r.buffer_position()).unwrap_or(usize::MAX)
}

fn node(e: &BytesStart, start: usize) -> Raw {
    Raw {
        name: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(),
        qname: String::from_utf8_lossy(e.name().as_ref()).into_owned(),
        // 重複の検査は属性の数の二乗になるので外す（読み込みと同じ。`attr` は最初の値を引く）
        attrs: e
            .attributes()
            .with_checks(false)
            .flatten()
            .map(|a| {
                (
                    String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned(),
                    a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map(|v| v.into_owned())
                        .unwrap_or_default(),
                )
            })
            .collect(),
        start,
        ..Default::default()
    }
}

/// 根の要素を位置つきで読む。
pub(super) fn parse_raw(xml: &[u8]) -> Result<Raw, SaveError> {
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut stack: Vec<Raw> = Vec::new();
    loop {
        let at = pos(&r);
        let ev = r.read_event_into(&mut buf).map_err(|_| SaveError::Broken)?;
        let after = pos(&r);
        match ev {
            Event::Start(e) => {
                if stack.len() >= 256 {
                    return Err(SaveError::Broken);
                }
                let mut n = node(&e, at);
                n.open_end = after;
                stack.push(n);
            }
            Event::Empty(e) => {
                let mut n = node(&e, at);
                (n.open_end, n.close_start, n.end) = (after, after, after);
                match stack.last_mut() {
                    Some(p) => p.kids.push(n),
                    None => return Ok(n),
                }
            }
            Event::End(_) => {
                let mut n = stack.pop().ok_or(SaveError::Broken)?;
                (n.close_start, n.end) = (at, after);
                // 子 1 つでも 4 つ分を取るので、閉じたら詰める（大きい本文の木はこれが大半）
                n.kids.shrink_to_fit();
                match stack.last_mut() {
                    Some(p) => p.kids.push(n),
                    None => return Ok(n),
                }
            }
            Event::Eof => return Err(SaveError::Broken),
            _ => {}
        }
        buf.clear();
    }
}

/// 属性・文字の XML 用の逃がし。XML 1.0 で書けない文字（制御文字など）は除く。
pub(super) fn esc(s: &str) -> String {
    s.replace(
        |c: char| matches!(c, '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}'),
        "",
    )
    .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 子要素の並び。`old` の子のうち `groups` の名前に当たるものは、`changed` なら捨てて `new` に
/// 置き換え、そうでなければ元のバイト列のまま残す。他の子は元のまま。最後に `order`（スキーマの順）で
/// 安定に並べ直す（知らない名前は末尾）。
pub(super) fn build_kids(
    xml: &[u8],
    old: Option<&Raw>,
    order: &[&str],
    groups: &[(&[&str], bool, String)],
) -> Vec<u8> {
    let rank = |n: &str| order.iter().position(|o| *o == n).unwrap_or(order.len());
    let mut items: Vec<(usize, Vec<u8>)> = Vec::new();
    for k in old.iter().flat_map(|o| &o.kids) {
        let gone = groups
            .iter()
            .any(|(names, changed, _)| *changed && names.contains(&k.name.as_str()));
        if !gone {
            items.push((rank(&k.name), xml[k.start..k.end].to_vec()));
        }
    }
    for (names, changed, new) in groups {
        if *changed && !new.is_empty() {
            items.push((rank(names[0]), new.clone().into_bytes()));
        }
    }
    items.sort_by_key(|(r, _)| *r);
    items.into_iter().flat_map(|(_, b)| b).collect()
}

/// `(範囲, 置き換え)` を元のバイト列へ適用する（範囲は重ならず、順不同でよい）。
pub(super) fn splice(xml: &[u8], mut reps: Vec<(std::ops::Range<usize>, Vec<u8>)>) -> Vec<u8> {
    reps.sort_by_key(|(r, _)| (r.start, r.end));
    let mut out = Vec::with_capacity(xml.len());
    let mut at = 0;
    for (r, new) in reps {
        out.extend_from_slice(&xml[at..r.start]);
        out.extend_from_slice(&new);
        at = r.end;
    }
    out.extend_from_slice(&xml[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 重複の検査（属性の数の二乗）をしない。`attr` は読み込みと同じく最初の値を引く。
    #[test]
    fn duplicate_attributes_are_not_checked() {
        let n = parse_raw(b"<a x=\"1\" x=\"2\"/>").unwrap();
        assert_eq!((n.attrs.len(), n.attr("x")), (2, Some("1")));
    }

    #[test]
    fn unclosed_xml_is_broken() {
        assert!(parse_raw(b"<a>").is_err());
    }

    /// 子は `order` の順に並び、`changed` でない組の `new` は書かない。
    #[test]
    fn build_kids_orders_and_keeps_unchanged() {
        let xml = b"<p><c/><b/><a/></p>";
        let old = parse_raw(xml).unwrap();
        let groups: &[(&[&str], bool, String)] = &[(&["b"], false, "<x/>".into())];
        let out = build_kids(xml, Some(&old), &["a", "b", "c"], groups);
        assert_eq!(out, b"<a/><b/><c/>");
    }
}
