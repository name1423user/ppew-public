//! `styles.xml`・`numbering.xml`・`settings.xml` を読む（WR-M1-2b）。

use super::xml::{Node, parse_tree};
use super::{LoadError, XmlLimits};
use crate::model::*;

fn u32_attr(n: &Node, key: &str) -> Option<u32> {
    n.attr(key).and_then(|v| v.trim().parse().ok())
}

/// (`docDefaults` の文字の大きさ, スタイルの一覧)
pub(super) fn parse_styles_xml(
    xml: &[u8],
    part: &str,
    lim: &XmlLimits,
) -> Result<(Option<u32>, Vec<Style>), LoadError> {
    let Some(root) = parse_tree(xml, lim)? else {
        return Ok((None, vec![]));
    };
    let default_size = root
        .child("docDefaults")
        .and_then(|d| d.child("rPrDefault")?.child("rPr")?.child("sz"))
        .and_then(|sz| u32_attr(sz, "val"));
    let styles = root
        .children
        .iter()
        .enumerate()
        .filter(|(_, s)| s.name == "style")
        .filter_map(|(i, s)| {
            let rpr = s.child("rPr");
            Some(Style {
                id: s.attr("styleId")?.into(),
                name: s
                    .child("name")
                    .and_then(|n| n.attr("val"))
                    .unwrap_or_default()
                    .into(),
                based_on: s
                    .child("basedOn")
                    .and_then(|n| n.attr("val"))
                    .map(Into::into),
                is_paragraph: s.attr("type") == Some("paragraph"),
                is_default: matches!(s.attr("default"), Some("1" | "true")),
                // 指定が無ければ None（親から継承）。`<w:b w:val="0"/>` は Some(false)
                bold: rpr
                    .and_then(|r| r.child("b"))
                    .map(|_| rpr.is_some_and(|r| r.flag("b"))),
                italic: rpr
                    .and_then(|r| r.child("i"))
                    .map(|_| rpr.is_some_and(|r| r.flag("i"))),
                size: rpr.and_then(|r| u32_attr(r.child("sz")?, "val")),
                para: s
                    .child("pPr")
                    .map(super::document::parse_para_props)
                    .unwrap_or_default(),
                source: Source {
                    part: part.into(),
                    index: i,
                },
            })
        })
        .collect();
    Ok((default_size, styles))
}

pub(super) fn parse_numbering_xml(xml: &[u8], lim: &XmlLimits) -> Result<Numbering, LoadError> {
    let mut out = Numbering::default();
    let Some(root) = parse_tree(xml, lim)? else {
        return Ok(out);
    };
    for n in &root.children {
        match n.name.as_str() {
            "abstractNum" => {
                let Some(id) = u32_attr(n, "abstractNumId") else {
                    continue;
                };
                let levels = n
                    .children
                    .iter()
                    .filter(|l| l.name == "lvl")
                    .map(|l| NumLevel {
                        level: u32_attr(l, "ilvl").unwrap_or(0),
                        start: l
                            .child("start")
                            .and_then(|s| u32_attr(s, "val"))
                            .unwrap_or(1),
                        fmt: l
                            .child("numFmt")
                            .and_then(|s| s.attr("val"))
                            .unwrap_or_default()
                            .into(),
                        text: l
                            .child("lvlText")
                            .and_then(|s| s.attr("val"))
                            .unwrap_or_default()
                            .into(),
                    })
                    .collect();
                out.abstracts.push(AbstractNum { id, levels });
            }
            "num" => {
                if let (Some(id), Some(abstract_id)) = (
                    u32_attr(n, "numId"),
                    n.child("abstractNumId").and_then(|a| u32_attr(a, "val")),
                ) {
                    out.nums.push(Num { id, abstract_id });
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

pub(super) fn parse_fonts(
    xml: &[u8],
    lim: &XmlLimits,
    out: &mut std::collections::BTreeSet<String>,
) -> Result<(), LoadError> {
    if let Some(r) = parse_tree(xml, lim)? {
        super::document::collect_fonts(&r, out);
    }
    Ok(())
}

pub(super) fn parse_even_odd(xml: &[u8], lim: &XmlLimits) -> Result<bool, LoadError> {
    Ok(parse_tree(xml, lim)?.is_some_and(|r| r.flag("evenAndOddHeaders")))
}
