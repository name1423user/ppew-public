//! `styles.xml`・`numbering.xml`・`settings.xml` を読む（WR-M1-2b）。

use super::LoadError;
use super::xml::{Budget, Node, parse_tree};
use crate::model::*;

fn u32_attr(n: &Node, key: &str) -> Option<u32> {
    n.attr(key).and_then(|v| v.trim().parse().ok())
}

/// (`docDefaults` の文字の大きさ・フォント, スタイルの一覧, `docDefaults` の段落の書式)。使われるフォント名は `fonts` に足す。
pub(super) fn parse_styles_xml(
    xml: &[u8],
    part: &str,
    budget: &mut Budget,
    fonts: &mut std::collections::BTreeSet<String>,
) -> Result<(Option<u32>, Face, Vec<Style>, ParaProps), LoadError> {
    let Some(root) = parse_tree(xml, budget)? else {
        return Ok(Default::default());
    };
    super::document::collect_fonts(&root, fonts);
    let defaults = root
        .child("docDefaults")
        .and_then(|d| d.child("rPrDefault")?.child("rPr"));
    let default_size = defaults
        .and_then(|r| r.child("sz"))
        .and_then(|sz| u32_attr(sz, "val"));
    let default_face = defaults
        .and_then(|r| r.child("rFonts"))
        .map(super::document::face)
        .unwrap_or_default();
    let styles = root
        .children
        .iter()
        .enumerate()
        .filter(|(_, s)| s.name == "style")
        .filter_map(|(i, s)| {
            let rpr = s.child("rPr");
            let num_pr = s.child("pPr").and_then(|p| p.child("numPr"));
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
                vanish: rpr
                    .and_then(|r| r.child("vanish"))
                    .map(|_| rpr.is_some_and(|r| r.flag("vanish"))),
                size: rpr.and_then(|r| u32_attr(r.child("sz")?, "val")),
                face: rpr
                    .and_then(|r| r.child("rFonts"))
                    .map(super::document::face)
                    .unwrap_or_default(),
                color: rpr.and_then(|r| r.child("color")?.attr("val").map(Into::into)),
                para: s
                    .child("pPr")
                    .map(super::document::parse_para_props)
                    .unwrap_or_default(),
                num_id: num_pr.and_then(|n| u32_attr(n.child("numId")?, "val")),
                num_level: num_pr.and_then(|n| u32_attr(n.child("ilvl")?, "val")),
                source: Source {
                    part: part.into(),
                    index: i,
                },
            })
        })
        .collect();
    let default_para = root
        .child("docDefaults")
        .and_then(|d| d.child("pPrDefault")?.child("pPr"))
        .map(super::document::parse_para_props)
        .unwrap_or_default();
    Ok((default_size, default_face, styles, default_para))
}

/// 表スタイルの塗りと条件つきの書式。`basedOn` の親の分は子に無いところだけ継ぐ。
pub(super) fn parse_table_styles(
    xml: &[u8],
    budget: &mut Budget,
) -> Result<std::collections::HashMap<String, TableStyleLook>, LoadError> {
    use super::document::{cell_fill, hex_color};
    let mut out = std::collections::HashMap::new();
    let Some(root) = parse_tree(xml, budget)? else {
        return Ok(out);
    };
    let look = |n: &Node| {
        let rpr = n.child("rPr");
        CellLook {
            fill: n.child("tcPr").and_then(cell_fill),
            color: rpr.and_then(|r| hex_color(r.child("color")?.attr("val"))),
            bold: rpr.is_some_and(|r| r.flag("b")),
            ..Default::default()
        }
    };
    let styles: std::collections::HashMap<&str, &Node> = root
        .children
        .iter()
        .filter(|s| s.name == "style" && s.attr("type") == Some("table"))
        .filter_map(|s| Some((s.attr("styleId")?, s)))
        .collect();
    for (&id, &style) in &styles {
        let mut got = TableStyleLook::default();
        let mut cur = Some(style);
        // 循環は段の数で打ち切る
        for _ in 0..8 {
            let Some(s) = cur else { break };
            got.base.fill = got.base.fill.take().or(look(s).fill);
            for c in s.children.iter().filter(|c| c.name == "tblStylePr") {
                if let Some(kind) = c.attr("type") {
                    got.cond.entry(kind.into()).or_insert_with(|| look(c));
                }
            }
            cur = s
                .child("basedOn")
                .and_then(|b| styles.get(b.attr("val")?).copied());
        }
        out.insert(id.into(), got);
    }
    Ok(out)
}

/// テーマの `a:fontScheme` を、`w:rFonts` のテーマ指定の名前で引ける表にする。和文は `Jpan` を優先する。
pub(super) fn parse_theme_fonts(
    xml: &[u8],
    budget: &mut Budget,
) -> Result<std::collections::BTreeMap<String, String>, LoadError> {
    let mut out = std::collections::BTreeMap::new();
    let Some(root) = parse_tree(xml, budget)? else {
        return Ok(out);
    };
    let Some(scheme) = root
        .child("themeElements")
        .and_then(|t| t.child("fontScheme"))
    else {
        return Ok(out);
    };
    for (prefix, tag) in [("minor", "minorFont"), ("major", "majorFont")] {
        let Some(f) = scheme.child(tag) else {
            continue;
        };
        let face = |n: Option<&Node>| {
            n.and_then(|n| n.attr("typeface"))
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        };
        if let Some(name) = face(f.child("latin")) {
            for k in ["HAnsi", "Ascii"] {
                out.insert(format!("{prefix}{k}"), name.clone());
            }
        }
        let jpan = f.children.iter().find(|c| c.attr("script") == Some("Jpan"));
        if let Some(name) = face(jpan).or_else(|| face(f.child("ea"))) {
            out.insert(format!("{prefix}EastAsia"), name);
        }
    }
    Ok(out)
}

pub(super) fn parse_numbering_xml(xml: &[u8], budget: &mut Budget) -> Result<Numbering, LoadError> {
    let mut out = Numbering::default();
    let Some(root) = parse_tree(xml, budget)? else {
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
                    let overrides = n.children.iter().filter(|o| o.name == "lvlOverride");
                    out.start_overrides.extend(overrides.filter_map(|o| {
                        Some(StartOverride {
                            num_id: id,
                            level: u32_attr(o, "ilvl")?,
                            start: u32_attr(o.child("startOverride")?, "val")?,
                        })
                    }));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

type Settings = (bool, bool, Option<u32>, bool, Option<Protection>);

/// `settings.xml` の（`evenAndOddHeaders`, `mirrorMargins`, `defaultTabStop`, `trackRevisions`）。
pub(super) fn parse_settings(xml: &[u8], budget: &mut Budget) -> Result<Settings, LoadError> {
    Ok(
        parse_tree(xml, budget)?.map_or((false, false, None, false, None), |r| {
            let tab = r.child("defaultTabStop").and_then(|t| u32_attr(t, "val"));
            (
                r.flag("evenAndOddHeaders"),
                r.flag("mirrorMargins"),
                tab,
                r.flag("trackRevisions"),
                r.child("documentProtection").and_then(|p| {
                    let on = matches!(p.attr("enforcement"), Some("1" | "true" | "on"));
                    let kind = match p.attr("edit")? {
                        "readOnly" => ProtectionKind::ReadOnly,
                        "comments" => ProtectionKind::Comments,
                        "trackedChanges" => ProtectionKind::Tracked,
                        "forms" => ProtectionKind::Forms,
                        _ => return None,
                    };
                    let password = p.attr("hash").or(p.attr("hashValue")).is_some();
                    on.then_some(Protection { kind, password })
                }),
            )
        }),
    )
}

#[cfg(test)]
mod protection_tests {
    use super::*;

    #[test]
    fn only_an_enforced_restriction_is_read() {
        let read = |on: &str| {
            let xml = format!(
                "<w:settings xmlns:w=\"w\"><w:documentProtection w:edit=\"forms\" w:enforcement=\"{on}\" w:hashValue=\"x\"/></w:settings>"
            );
            let mut b = Budget::new(&super::super::XmlLimits::default());
            parse_settings(xml.as_bytes(), &mut b).unwrap().4
        };
        let forms = Protection {
            kind: ProtectionKind::Forms,
            password: true,
        };
        assert_eq!(read("1"), Some(forms));
        assert_eq!(read("0"), None);
    }
}
