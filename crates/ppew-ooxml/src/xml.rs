//! 読み取り専用の小さな XML の木（quick-xml）。資料モデルを作るためだけに使い、保存には使わない。
//!
//! - 部品は必ず `Package::read_xml_part`（DTD を拒否する）を通して読む（AC-024）。
//! - 要素名・属性名は名前空間を解決し、よく使う名前空間は決まった接頭辞（`a:`・`p:`・`r:` など）に
//!   そろえる。ファイルの接頭辞が違っても同じ名前で引ける。知らない名前空間は `{URI}名前`。
//! - `children` は子要素だけを順に持つ。添字が `SourceRef::path` の1段になる。

use std::borrow::Cow;
use std::cell::Cell;

use ppew_core::package::{OpenError, Package};
use quick_xml::NsReader;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::{QName, ResolveResult};

use crate::LoadError;

/// 入れ子の深さの上限（Office の部品は数十段で収まる）。
const MAX_DEPTH: usize = 256;

/// 木の見積もりの上限（バイト。構造体＋名前・属性・文字の長さ）。1回の読み込み・保存（[`Budget`]）で
/// 同時に生きている木（Slides の読み込みではグラフの資料モデルの写しも）の合計にかける（D-094、5s21）。
/// 根拠: AC-024・AC-030 のメモリ 500MB 以下（docs/slides/SPEC.md:149,155）。実際のメモリは見積もりの
/// 最大約1.5倍（小さな確保の切り上げと Vec の伸びしろ。tests の big_* で計測）なので、
/// 解析中の部品のバイト列（64MB まで）と合わせて 64MB＋256MB×1.5 ≒ 450MB に収まる（1本の計測の最大 447MB）。
/// 普通の部品は数MB の見積もりで遠く及ばない。グラフの点は1つ約260バイトで、木の中の点（値と、系列ごとに
/// 繰り返す項目の両方）がおよそ100万個で当たる。項目つきなら値はおよそ50万点で、D-092 の枠（100万）より先に当たる。
const MAX_TREE_BYTES: usize = 256 << 20;
/// 見積もりの1要素・1属性の固定分（構造体の大きさ）。
/// 中身のある String・Vec の確保は小さくても16〜32B に切り上がるので、確保1つにつき16B を足して数える
/// （要素は名前と属性の Vec で2つ、属性は名前と値で2つ。`b="1"` のような短い属性で係数が1.5を超えないように）。
const ELEMENT_COST: usize = std::mem::size_of::<Element>() + 32;
const ATTR_COST: usize = std::mem::size_of::<(String, String)>() + 32;

const PREFIXES: &[(&[u8], &str)] = &[
    (
        b"http://schemas.openxmlformats.org/drawingml/2006/main",
        "a",
    ),
    (
        b"http://schemas.openxmlformats.org/presentationml/2006/main",
        "p",
    ),
    (
        b"http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        "r",
    ),
    (
        b"http://schemas.openxmlformats.org/drawingml/2006/chart",
        "c",
    ),
    (
        b"http://schemas.openxmlformats.org/package/2006/relationships",
        "rel",
    ),
    (
        b"http://schemas.openxmlformats.org/markup-compatibility/2006",
        "mc",
    ),
    (
        b"http://schemas.microsoft.com/office/powerpoint/2018/8/main",
        "p188",
    ),
    (b"http://purl.oclc.org/ooxml/drawingml/main", "a"),
    (b"http://purl.oclc.org/ooxml/presentationml/main", "p"),
    (
        b"http://purl.oclc.org/ooxml/officeDocument/relationships",
        "r",
    ),
    (b"http://purl.oclc.org/ooxml/drawingml/chart", "c"),
];

#[derive(Clone, Debug, Default)]
pub(crate) struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Element>,
    /// 直下の文字（子要素の間の文字もつなげる）。
    pub text: String,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn attr_i64(&self, name: &str) -> Option<i64> {
        self.attr(name).and_then(|v| v.trim().parse().ok())
    }

    pub fn attr_bool(&self, name: &str) -> Option<bool> {
        self.attr(name).map(|v| matches!(v, "1" | "true" | "on"))
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// 子要素を名前の列で辿る。
    pub fn path(&self, names: &[&str]) -> Option<&Element> {
        names.iter().try_fold(self, |e, n| e.child(n))
    }
}

/// XML のバイト列を木にする（その木だけの予算。部品を読むときは [`Budget::read`]）。
/// 呼ぶ前に `check_xml`（`read_xml_part`）で DTD を拒否しておく。
pub(crate) fn parse(bytes: &[u8]) -> Result<Element, LoadError> {
    parse_limited(bytes, &mut { MAX_TREE_BYTES }).map(|(el, _)| el)
}

/// 1回の読み込み・保存で同時に生きている木（と、グラフの資料モデルの写し）の見積もりの合計の予算
/// （[`MAX_TREE_BYTES`]）。木は [`Tree`] として返し、捨てたら額を戻す。持ち続ける木（マスター・
/// レイアウト・保存の部品のキャッシュ）は [`Tree::keep`] で戻さない。
pub(crate) struct Budget {
    left: Cell<usize>,
}

impl Default for Budget {
    fn default() -> Self {
        Self::new(MAX_TREE_BYTES)
    }
}

impl Budget {
    pub fn new(bytes: usize) -> Self {
        Self {
            left: Cell::new(bytes),
        }
    }

    /// 残りから `n` を引く（戻さない）。足りなければ何も引かずに `PartTooLarge`。
    pub fn take(&self, n: usize) -> Result<(), LoadError> {
        let mut left = self.left.get();
        charge(&mut left, n)?;
        self.left.set(left);
        Ok(())
    }

    /// 先に引いた額を戻す（使い終えた木の分。保存側で、木の持ち主が `Charge` を持てないとき）。
    pub fn give(&self, n: usize) {
        self.left.set(self.left.get().saturating_add(n));
    }

    pub fn left(&self) -> usize {
        self.left.get()
    }

    pub fn parse(&self, bytes: &[u8]) -> Result<Tree<'_>, LoadError> {
        let mut left = self.left.get();
        let (root, cost) = parse_limited(bytes, &mut left)?;
        self.left.set(left);
        Ok(Tree {
            root,
            charge: Charge { cost, budget: self },
        })
    }

    pub fn read(&self, pkg: &Package, name: &str) -> Result<Tree<'_>, LoadError> {
        self.parse(&pkg.read_xml_part(name)?)
    }
}

/// [`Budget`] から引いた額。捨てると戻す。
pub(crate) struct Charge<'b> {
    cost: usize,
    budget: &'b Budget,
}

impl Drop for Charge<'_> {
    fn drop(&mut self) {
        let b = self.budget;
        b.left.set(b.left.get().saturating_add(self.cost));
    }
}

/// [`Budget`] から読んだ木。捨てると引いた額を戻す。
pub(crate) struct Tree<'b> {
    root: Element,
    charge: Charge<'b>,
}

impl<'b> Tree<'b> {
    /// 読み込みの終わりまで持つ木にする（額は戻さない）。
    pub fn keep(self) -> Element {
        let Tree { root, mut charge } = self;
        charge.cost = 0;
        root
    }

    /// 引いた額（木の見積もり。テストだけが使う）。
    #[cfg(test)]
    pub fn cost(&self) -> usize {
        self.charge.cost
    }

    /// 木を持ち出す。額は `Charge` を捨てたときに戻る（木と同じだけ生かしておく）。
    pub fn split(self) -> (Element, Charge<'b>) {
        (self.root, self.charge)
    }
}

impl std::ops::Deref for Tree<'_> {
    type Target = Element;
    fn deref(&self) -> &Element {
        &self.root
    }
}

impl std::ops::DerefMut for Tree<'_> {
    fn deref_mut(&mut self) -> &mut Element {
        &mut self.root
    }
}

/// 木を作らずに流し読みし、DTD・壊れた XML・知らない実体・深すぎる入れ子を断る（書き換えの前の検査）。
pub(crate) fn validate(bytes: &[u8]) -> Result<(), LoadError> {
    let bad = |_| LoadError::Open(OpenError::InvalidXml);
    let mut reader = NsReader::from_reader(bytes);
    let mut depth = 0usize;
    loop {
        match reader.read_event().map_err(bad)? {
            Event::Start(e) => {
                check_attrs(&e)?;
                if depth >= MAX_DEPTH {
                    return Err(LoadError::TooDeep);
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.checked_sub(1).ok_or_else(bad_enc)?;
                if depth == 0 {
                    return Ok(());
                }
            }
            Event::Empty(e) => {
                check_attrs(&e)?;
                if depth == 0 {
                    return Ok(());
                }
            }
            Event::Text(t) => {
                t.xml10_content().map_err(|_| bad_enc())?;
            }
            Event::CData(t) => {
                t.decode().map_err(|_| bad_enc())?;
            }
            Event::GeneralRef(r) => {
                if r.resolve_char_ref().map_err(bad)?.is_none() {
                    let name = r.decode().map_err(|_| bad_enc())?;
                    resolve_predefined_entity(&name).ok_or_else(bad_enc)?;
                }
            }
            Event::DocType(_) => return Err(LoadError::Open(OpenError::DtdForbidden)),
            Event::Eof => return Err(LoadError::Open(OpenError::InvalidXml)),
            _ => {}
        }
    }
}

/// 属性の壊れ（引用符なし・同じ名前の重複）と、値の中の未定義の実体を断る。
fn check_attrs(e: &BytesStart<'_>) -> Result<(), LoadError> {
    for a in e.attributes() {
        a.map_err(|_| bad_enc())?
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|_| bad_enc())?;
    }
    Ok(())
}

/// `left` は木の見積もりの残り（バイト）。使い切ったら `PartTooLarge`。返すのは木と、引いた額。
fn parse_limited(bytes: &[u8], left: &mut usize) -> Result<(Element, usize), LoadError> {
    let before = *left;
    let root = parse_tree(bytes, left)?;
    Ok((root, before - *left))
}

fn parse_tree(bytes: &[u8], left: &mut usize) -> Result<Element, LoadError> {
    let bad = |_| LoadError::Open(OpenError::InvalidXml);
    let mut reader = NsReader::from_reader(bytes);
    let mut stack: Vec<Element> = Vec::new();
    loop {
        let (ns, event) = reader.read_resolved_event().map_err(bad)?;
        let ns = ns_prefix(&ns);
        match event {
            Event::Start(e) => {
                let el = start(&reader, ns, &e, left)?;
                if stack.len() >= MAX_DEPTH {
                    return Err(LoadError::TooDeep);
                }
                stack.push(el);
            }
            Event::Empty(e) => {
                let el = start(&reader, ns, &e, left)?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(el),
                    None => return Ok(el),
                }
            }
            Event::End(_) => {
                let mut el = stack.pop().ok_or(LoadError::Open(OpenError::InvalidXml))?;
                // Vec の伸びしろ（最初の1つで4つ分）を返し、実際のメモリを見積もりに近づける
                el.children.shrink_to_fit(); // mutants: equivalent — 結果は同じでメモリだけ（big_* で計測）
                el.text.shrink_to_fit(); // mutants: equivalent — 結果は同じでメモリだけ（big_* で計測）
                match stack.last_mut() {
                    Some(parent) => parent.children.push(el),
                    None => return Ok(el),
                }
            }
            Event::Text(t) => {
                push_text(&mut stack, &t.xml10_content().map_err(|_| bad_enc())?, left)?
            }
            Event::CData(t) => push_text(&mut stack, &t.decode().map_err(|_| bad_enc())?, left)?,
            Event::GeneralRef(r) => {
                let s = match r.resolve_char_ref().map_err(bad)? {
                    Some(c) => Cow::Owned(c.to_string()),
                    None => {
                        let name = r.decode().map_err(|_| bad_enc())?;
                        // 定義済みの5つ以外の実体は展開しない（DTD は事前に拒否済み）
                        Cow::Borrowed(resolve_predefined_entity(&name).ok_or_else(bad_enc)?)
                    }
                };
                push_text(&mut stack, &s, left)?;
            }
            Event::DocType(_) => return Err(LoadError::Open(OpenError::DtdForbidden)),
            Event::Eof => return Err(LoadError::Open(OpenError::InvalidXml)),
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) => {}
        }
    }
}

fn bad_enc() -> LoadError {
    LoadError::Open(OpenError::InvalidXml)
}

/// 木の見積もりから `n` バイトを引く。ちょうど使い切るまでは通す。
fn charge(left: &mut usize, n: usize) -> Result<(), LoadError> {
    *left = left
        .checked_sub(n)
        .ok_or(LoadError::Open(OpenError::PartTooLarge))?;
    Ok(())
}

fn push_text(stack: &mut [Element], s: &str, left: &mut usize) -> Result<(), LoadError> {
    if let Some(top) = stack.last_mut() {
        charge(left, s.len())?;
        top.text.push_str(s);
    }
    Ok(())
}

fn ns_prefix(ns: &ResolveResult<'_>) -> Option<Cow<'static, str>> {
    match ns {
        ResolveResult::Bound(uri) => Some(
            PREFIXES
                .iter()
                .find(|(u, _)| *u == uri.0)
                .map(|(_, p)| Cow::Borrowed(*p))
                .unwrap_or_else(|| Cow::Owned(format!("{{{}}}", String::from_utf8_lossy(uri.0)))),
        ),
        _ => None,
    }
}

fn qualify(prefix: Option<Cow<'_, str>>, local: &[u8]) -> String {
    let local = String::from_utf8_lossy(local);
    match prefix {
        Some(p) if p.starts_with('{') => format!("{p}{local}"),
        Some(p) => format!("{p}:{local}"),
        None => local.into_owned(),
    }
}

fn start(
    reader: &NsReader<&[u8]>,
    ns: Option<Cow<'static, str>>,
    e: &BytesStart<'_>,
    left: &mut usize,
) -> Result<Element, LoadError> {
    let mut el = Element {
        name: qualify(ns, e.local_name().into_inner()),
        ..Element::default()
    };
    charge(left, ELEMENT_COST + el.name.len())?;
    for attr in e.attributes() {
        let attr = attr.map_err(|_| bad_enc())?;
        let key = attr.key;
        if key.as_namespace_binding().is_some() {
            continue;
        }
        let (ans, local) = reader.resolver().resolve_attribute(QName(key.0));
        let value = attr
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|_| bad_enc())?;
        let key = qualify(ns_prefix(&ans), local.into_inner());
        charge(left, ATTR_COST + key.len() + value.len())?;
        el.attrs.push((key, value.into_owned()));
    }
    el.attrs.shrink_to_fit(); // mutants: equivalent — 結果は同じでメモリだけ（big_* で計測）
    Ok(el)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_prefixes_and_text() {
        let el = parse(
            br#"<x:sld xmlns:x="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:d="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:q="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><d:t>a &amp; b&#x3042;<![CDATA[<c>]]></d:t><d:blip q:embed="rId1" v="1"/></x:sld>"#,
        )
        .unwrap(); // allow-compliance
        assert_eq!(el.name, "p:sld");
        assert_eq!(el.child("a:t").unwrap().text, "a & bあ<c>"); // allow-compliance
        let blip = el.child("a:blip").unwrap(); // allow-compliance
        assert_eq!(blip.attr("r:embed"), Some("rId1"));
        assert_eq!(blip.attr("v"), Some("1"));
    }

    #[test]
    fn rejects_deep_and_broken() {
        let deep = "<a>".repeat(MAX_DEPTH + 1);
        assert!(matches!(parse(deep.as_bytes()), Err(LoadError::TooDeep)));
        assert!(parse(b"<a><b></a>").is_err());
        assert!(parse(b"<a>&foo;</a>").is_err());
        assert!(parse(b"").is_err());
    }

    #[test]
    fn tree_budget_exact_and_one_over() {
        let xml = br#"<a b="c">xy<d/></a>"#;
        // a（名前1・属性 b="c"・文字2）と d（名前1）
        let cost = (ELEMENT_COST + 1) + (ATTR_COST + 2) + 2 + (ELEMENT_COST + 1);
        let (el, used) = parse_limited(xml, &mut { cost }).unwrap(); // allow-compliance
        assert_eq!(used, cost);
        assert_eq!(el.text, "xy");
        assert_eq!(el.attr("b"), Some("c"));
        assert_eq!(el.children.len(), 1);
        assert!(matches!(
            parse_limited(xml, &mut (cost - 1)),
            Err(LoadError::Open(OpenError::PartTooLarge))
        ));
        assert!(parse(xml).is_ok());
    }

    #[test]
    fn shared_budget_counts_live_trees_exact_and_one_over() {
        let a = br#"<a b="c">xy</a>"#;
        let b = br#"<d/>"#;
        let ca = (ELEMENT_COST + 1) + (ATTR_COST + 2) + 2;
        let cb = ELEMENT_COST + 1;
        // ちょうど: 2本が同時に生きていても読める
        let budget = Budget::new(ca + cb);
        let ta = budget.parse(a).unwrap(); // allow-compliance
        let tb = budget.parse(b).unwrap(); // allow-compliance
        assert_eq!(budget.left(), 0);
        drop(tb);
        assert_eq!(budget.left(), cb);
        // 1つ超え: 1本目が生きている間は2本目が読めない。捨てれば戻る
        let budget = Budget::new(ca + cb - 1);
        let ta2 = budget.parse(a).unwrap(); // allow-compliance
        assert!(matches!(
            budget.parse(b),
            Err(LoadError::Open(OpenError::PartTooLarge))
        ));
        assert_eq!(budget.left(), cb - 1, "失敗した分は引かない");
        drop(ta2);
        assert_eq!(budget.left(), ca + cb - 1);
        assert!(budget.parse(b).is_ok());
        // keep した木は戻さない。split した木は Charge を捨てたときに戻す
        let budget = Budget::new(ca + cb);
        let kept = budget.parse(a).unwrap().keep(); // allow-compliance
        assert_eq!(kept.text, "xy");
        let (el, charge) = budget.parse(b).unwrap().split(); // allow-compliance
        assert_eq!(budget.left(), 0);
        drop(el);
        assert_eq!(budget.left(), 0);
        drop(charge);
        assert_eq!(budget.left(), cb);
        // take はちょうどまで
        assert!(budget.take(cb + 1).is_err());
        assert_eq!(budget.left(), cb);
        assert!(budget.take(cb).is_ok());
        assert_eq!(budget.left(), 0);
        drop(ta);
    }

    #[test]
    fn validate_streams_depth_and_shape() {
        let nest = |n: usize| format!("{}{}", "<a>".repeat(n), "</a>".repeat(n));
        assert!(validate(nest(MAX_DEPTH).as_bytes()).is_ok());
        assert!(matches!(
            validate(nest(MAX_DEPTH + 1).as_bytes()),
            Err(LoadError::TooDeep)
        ));
        assert!(validate(b"<a/>").is_ok());
        assert!(
            validate(b"<?xml version=\"1.0\"?><!-- c --><a>x &amp; &#x3042;<![CDATA[<]]></a>")
                .is_ok()
        );
        assert!(matches!(
            validate(b"<!DOCTYPE a [<!ENTITY e \"x\">]><a>&e;</a>"),
            Err(LoadError::Open(OpenError::DtdForbidden))
        ));
        assert!(validate(b"<a>&foo;</a>").is_err());
        // 属性: 未定義の実体・重複・引用符なし
        assert!(validate(br#"<a b="&amp;&#65;"/>"#).is_ok());
        for x in [
            &br#"<a b="&foo;"/>"#[..],
            br#"<a b="1" b="2"/>"#,
            b"<a b=1/>",
            br#"<a><c d="&foo;"></c></a>"#,
        ] {
            assert!(validate(x).is_err(), "{}", String::from_utf8_lossy(x));
            assert!(parse(x).is_err());
        }
        assert!(validate(b"<a><b></a>").is_err());
        assert!(validate(b"<a>").is_err());
        assert!(validate(b"").is_err());
        // 木の parse と同じものを通す・断る
        for x in [&b"<a><b/></a>"[..], b"<a>&foo;</a>", b"<a><b></a>"] {
            assert_eq!(validate(x).is_ok(), parse(x).is_ok());
        }
    }

    const BIG: usize = 64 << 20;

    /// `<r>` の中に `unit` を 64MB まで並べる。
    fn big(unit: &str) -> Vec<u8> {
        let mut v = Vec::with_capacity(BIG + 16);
        v.extend_from_slice(b"<r>");
        while v.len() + unit.len() + 4 <= BIG {
            v.extend_from_slice(unit.as_bytes());
        }
        v.extend_from_slice(b"</r>");
        v
    }

    fn estimate(e: &Element) -> usize {
        ELEMENT_COST
            + e.name.len()
            + e.text.len()
            + e.attrs
                .iter()
                .map(|(k, v)| ATTR_COST + k.len() + v.len())
                .sum::<usize>()
            + e.children.iter().map(estimate).sum::<usize>()
    }

    fn measure(bytes: Vec<u8>) {
        let t = std::time::Instant::now();
        let r = parse(&bytes);
        match &r {
            Ok(el) => eprintln!("ok estimate={}MB {:?}", estimate(el) >> 20, t.elapsed()),
            Err(e) => eprintln!("err {e:?} {:?}", t.elapsed()),
        }
    }

    // 計測用（重い）: `/usr/bin/time -l <テストの実行ファイル> --ignored --exact xml::tests::big_* --test-threads=1`
    #[test]
    #[ignore]
    fn big_flat_empty() {
        measure(big("<a/>"));
    }

    #[test]
    #[ignore]
    fn big_attrs() {
        measure(big(r#"<a b="" c="" d="" e="" f="" g="" h=""/>"#));
    }

    #[test]
    #[ignore]
    fn big_one_element_attrs() {
        let mut v = Vec::with_capacity(BIG + 16);
        v.extend_from_slice(b"<r");
        let mut i = 0u64;
        while v.len() + 32 <= BIG {
            v.extend_from_slice(format!(" a{i}=\"\"").as_bytes());
            i += 1;
        }
        v.extend_from_slice(b"/>");
        measure(v);
    }

    #[test]
    #[ignore]
    fn big_short_attr() {
        measure(big(r#"<a b="1"/>"#));
    }

    #[test]
    #[ignore]
    fn big_text() {
        measure(big("x"));
    }

    #[test]
    #[ignore]
    fn big_chart_points() {
        measure(big(r#"<pt idx="1"><v>1.5</v></pt>"#));
    }
}
