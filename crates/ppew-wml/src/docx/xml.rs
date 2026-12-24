//! XML を木にする（ppew-wml 自前の上限つき。要素と属性の数と深さ。AC-026）。

use super::{LoadError, XmlLimits};
use quick_xml::Reader;
use quick_xml::events::Event;

/// 中の文字をモデルに写す要素（`ins`・`del`・`fldSimple`）の入れ子の上限。
/// 段ごとに写すので、深いとメモリと時間が段数倍になる。
const MAX_COPY_DEPTH: usize = 8;

fn copies_text(name: &str) -> bool {
    matches!(name, "ins" | "del" | "fldSimple")
}

/// 1回の読み込みで共有する上限の残り（部品ごとではなく合計）。
pub(super) struct Budget {
    left: usize,
    max_depth: usize,
}

impl Budget {
    pub fn new(lim: &XmlLimits) -> Self {
        Budget {
            left: lim.max_elements,
            max_depth: lim.max_depth,
        }
    }
    fn take(&mut self) -> Result<(), LoadError> {
        self.left = self.left.checked_sub(1).ok_or(LoadError::TooComplex)?;
        Ok(())
    }
}

#[derive(Debug, Default)]
pub(super) struct Node {
    /// 接頭辞を除いた名前。
    pub name: String,
    /// (接頭辞を除いた名前, 値)
    pub attrs: Vec<(String, String)>,
    /// 直下の文字。
    pub text: String,
    pub children: Vec<Node>,
}

impl Node {
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
    /// 子があり、`w:val` が false/0/off でない（`w:b`・`w:tblHeader` など）。
    pub fn flag(&self, name: &str) -> bool {
        self.child(name)
            .is_some_and(|c| !matches!(c.attr("val"), Some("0" | "false" | "off")))
    }
    /// 自分と子孫すべてを深さ優先で訪ねる。
    pub fn walk(&self, f: &mut impl FnMut(&Node)) {
        f(self);
        self.children.iter().for_each(|c| c.walk(f));
    }
    /// 子孫から最初の `name` を深さ優先で探す。
    pub fn find(&self, name: &str) -> Option<&Node> {
        self.children.iter().find_map(|c| {
            if c.name == name {
                Some(c)
            } else {
                c.find(name)
            }
        })
    }
}

fn new_node(e: &quick_xml::events::BytesStart, budget: &mut Budget) -> Result<Node, LoadError> {
    budget.take()?;
    let mut attrs = Vec::new();
    // 重複の検査は属性の数の二乗になるので外す（`attr` は最初の値を引く）
    for a in e.attributes().with_checks(false).flatten() {
        budget.take()?;
        let v = a
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| String::from_utf8_lossy(&a.value).into_owned());
        attrs.push((
            String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned(),
            v,
        ));
    }
    Ok(Node {
        name: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(),
        attrs,
        ..Default::default()
    })
}

/// 最初の要素（根）を返す。要素が無ければ `None`。
pub(super) fn parse_tree(xml: &[u8], budget: &mut Budget) -> Result<Option<Node>, LoadError> {
    parse_tree_taking(xml, budget, None)
}

/// 根の直下の最初の `body` の子を、閉じるたびに受け取る。
pub(super) type Take<'a> = &'a mut dyn FnMut(Node);

/// `parse_tree` で、`take` があれば本文の子を木に残さず渡す（大きい本文の木を丸ごと持たない）。
pub(super) fn parse_tree_taking(
    xml: &[u8],
    budget: &mut Budget,
    mut take: Option<Take>,
) -> Result<Option<Node>, LoadError> {
    let mut r = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    // 閉じた要素を親（無ければ根）につなぐ。
    fn attach(stack: &mut [Node], root: &mut Option<Node>, take: &mut Option<Take>, n: Node) {
        if let ([_, body], Some(f)) = (&*stack, take.as_mut())
            && body.name == "body"
        {
            return f(n);
        }
        // 受け取るのは最初の `body` だけ（兄弟を毎回探すと二次になるので、閉じた時に外す）
        if stack.len() == 1 && n.name == "body" {
            *take = None;
        }
        match stack.last_mut() {
            Some(p) => p.children.push(n),
            None => {
                root.get_or_insert(n);
            }
        }
    }
    loop {
        let ev = r.read_event_into(&mut buf).map_err(|_| LoadError::Xml)?;
        match ev {
            Event::Start(e) => {
                if stack.len() + 1 > budget.max_depth {
                    return Err(LoadError::TooComplex);
                }
                let n = new_node(&e, budget)?;
                if copies_text(&n.name)
                    && stack.iter().filter(|p| copies_text(&p.name)).count() >= MAX_COPY_DEPTH
                {
                    return Err(LoadError::TooComplex);
                }
                stack.push(n);
            }
            Event::Empty(e) => attach(&mut stack, &mut root, &mut take, new_node(&e, budget)?),
            Event::End(_) => {
                if let Some(n) = stack.pop() {
                    attach(&mut stack, &mut root, &mut take, n);
                }
            }
            Event::Text(t) => {
                if let Some(n) = stack.last_mut() {
                    n.text.push_str(&t.decode().map_err(|_| LoadError::Xml)?);
                }
            }
            Event::GeneralRef(g) => {
                // &amp; などの定義済み実体と文字参照
                let s = g.decode().map_err(|_| LoadError::Xml)?;
                let c = match s.as_ref() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ => g.resolve_char_ref().ok().flatten(),
                };
                if let (Some(c), Some(n)) = (c, stack.last_mut()) {
                    n.text.push(c);
                }
            }
            // 閉じていない要素が残ったまま終わった = 途中で切れた XML
            Event::Eof if !stack.is_empty() => return Err(LoadError::Xml),
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 要素＋属性を部品をまたいで数える。ちょうどは通り、1つ超えは断る。
    #[test]
    fn budget_is_shared_across_parts_and_counts_attributes() {
        let part = b"<a x=\"1\" y=\"2\"><b/></a>"; // 4
        let two = |max| {
            let mut budget = Budget::new(&XmlLimits {
                max_elements: max,
                max_depth: 10,
            });
            parse_tree(part, &mut budget)?;
            parse_tree(part, &mut budget)
        };
        assert!(two(8).is_ok());
        assert!(matches!(two(7), Err(LoadError::TooComplex)));
    }
}
