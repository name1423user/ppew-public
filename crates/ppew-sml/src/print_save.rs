//! 印刷設定の保存。画面で変えた側（用紙・向き・拡大縮小はシートの XML、印刷範囲は workbook.xml の
//! `_xlnm.Print_Area`）だけを書き換える。ほかの属性・要素は元のまま。

use crate::chart_save::{El, children, elements};
use crate::save::{SaveError, col_name, esc};
use crate::sheet_save::{open_tag, set_attr};
use crate::struct_save::apply;
use crate::{PrintSetupInfo, Workbook};
use ppew_core::package::Package;
use ppew_ooxml::PartChanges;

type Area = (u32, u32, u32, u32);

fn broken() -> SaveError {
    SaveError::Broken("印刷設定を書く XML を読めない")
}

/// `pageSetup` より後に並ぶ CT_Worksheet の要素。
const AFTER_SETUP: &[&str] = &[
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "drawingHF",
    "picture",
    "oleObjects",
    "controls",
    "webPublishItems",
    "tableParts",
    "extLst",
];

fn child<'a>(els: &'a [El], parent: &El, name: &str) -> Option<&'a El> {
    children(els, parent).find(|e| e.name() == name)
}

/// 属性を足した（`None` は外す）開始タグ。
fn with_attrs(tag: &str, attrs: &[(&str, Option<String>)]) -> String {
    let mut t = tag.to_string();
    for (k, v) in attrs {
        match v {
            Some(v) => t = set_attr(&t, k, v),
            None => t = drop_attr(&t, k),
        }
    }
    t
}

fn drop_attr(tag: &str, name: &str) -> String {
    for q in ['"', '\''] {
        let key = format!(" {name}={q}");
        if let Some(i) = tag.find(&key)
            && let Some(e) = tag[i + key.len()..].find(q)
        {
            return format!("{}{}", &tag[..i], &tag[i + key.len() + e + 1..]);
        }
    }
    tag.to_string()
}

/// シートの XML の `<pageSetup>` と `<sheetPr><pageSetUpPr fitToPage>` を `s` にする。
pub(crate) fn fix_page(xml: &str, s: &PrintSetupInfo) -> Result<String, SaveError> {
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let root = els.first().ok_or_else(broken)?;
    let p = root.prefix();
    let mut edits = Vec::new();

    let mut attrs = vec![
        ("paperSize", s.paper.map(|v| v.to_string())),
        (
            "orientation",
            Some(if s.landscape { "landscape" } else { "portrait" }.to_string()),
        ),
    ];
    if s.fit_to_page {
        // 0 は「自動」
        attrs.push((
            "fitToWidth",
            Some(s.fit_to_width_pages.unwrap_or(0).to_string()),
        ));
        attrs.push((
            "fitToHeight",
            Some(s.fit_to_height.unwrap_or(0).to_string()),
        ));
    } else {
        attrs.push(("scale", s.scale_pct.map(|v| v.to_string())));
    }
    match child(&els, root, "pageSetup") {
        Some(e) => {
            let r = open_tag(e);
            let tag = xml.get(r.clone()).ok_or_else(broken)?;
            edits.push((r, with_attrs(tag, &attrs)));
        }
        None => {
            let at = children(&els, root)
                .find(|e| AFTER_SETUP.contains(&e.name()))
                .map_or(root.inner.end, |e| e.span.start);
            edits.push((at..at, with_attrs(&format!("<{p}pageSetup/>"), &attrs)));
        }
    }

    let fit = s.fit_to_page.then(|| "1".to_string());
    let setup_pr = format!("<{p}pageSetUpPr fitToPage=\"1\"/>");
    match child(&els, root, "sheetPr") {
        Some(pr) => match child(&els, pr, "pageSetUpPr") {
            Some(e) => {
                let r = open_tag(e);
                let tag = xml.get(r.clone()).ok_or_else(broken)?;
                edits.push((r, with_attrs(tag, &[("fitToPage", fit)])));
            }
            None if fit.is_none() => {}
            // `<sheetPr …/>` は開いて中身を入れる
            None if pr.inner.start == pr.span.end => {
                let tag = xml.get(pr.span.clone()).ok_or_else(broken)?;
                let open = tag.trim_end_matches("/>").trim_end();
                edits.push((pr.span.clone(), format!("{open}>{setup_pr}</{}>", pr.qname)));
            }
            // tabColor・outlinePr の後（中身の最後）
            None => edits.push((pr.inner.end..pr.inner.end, setup_pr)),
        },
        None if fit.is_some() => {
            let at = root.inner.start;
            edits.push((at..at, format!("<{p}sheetPr>{setup_pr}</{p}sheetPr>")));
        }
        None => {}
    }
    Ok(apply(xml, edits))
}

/// 画面で印刷範囲を変えたシートの `_xlnm.Print_Area` を書き直す。
pub(crate) fn fix_areas(
    pkg: &Package,
    wb: &Workbook,
    changes: &mut PartChanges,
) -> Result<(), SaveError> {
    const PART: &str = "/xl/workbook.xml";
    let names = wb.sheet_names();
    let edited: Vec<(&str, Option<Area>)> = (0u32..)
        .zip(&names)
        .map(|(i, n)| (n, wb.print_setup(i)))
        .filter(|(_, s)| s.area_edited)
        .map(|(n, s)| (n.as_str(), s.print_area))
        .collect();
    if edited.is_empty() {
        return Ok(());
    }
    let bytes = match changes.get(PART) {
        Some(b) => b.clone(),
        None => pkg.read_xml_part(PART).map_err(|_| broken())?,
    };
    let mut xml = String::from_utf8(bytes).map_err(|_| broken())?;
    // 1シートずつ当てて読み直す（`<definedNames>` を作る・消すため）
    for (name, area) in edited {
        xml = fix_area(&xml, name, area)?;
    }
    changes.insert(PART.to_string(), xml.into_bytes());
    Ok(())
}

fn fix_area(xml: &str, sheet: &str, area: Option<Area>) -> Result<String, SaveError> {
    let els = elements(xml.as_bytes()).ok_or_else(broken)?;
    let root = els.first().ok_or_else(broken)?;
    let p = root.prefix();
    let sheets = child(&els, root, "sheets").ok_or_else(broken)?;
    // localSheetId は <sheets> の並び（グラフシートも数える）
    let id = children(&els, sheets)
        .position(|e| e.attr("name") == Some(sheet))
        .ok_or_else(broken)?
        .to_string();
    let new = area.map(|(r0, c0, r1, c1)| {
        let cell = |r: u32, c: u32| format!("${}${}", col_name(c as i32 + 1), r + 1);
        let text = format!(
            "'{}'!{}:{}",
            sheet.replace('\'', "''"),
            cell(r0, c0),
            cell(r1, c1)
        );
        format!(
            "<{p}definedName name=\"_xlnm.Print_Area\" localSheetId=\"{id}\">{}</{p}definedName>",
            esc(&text)
        )
    });
    let Some(list) = child(&els, root, "definedNames") else {
        let Some(new) = new else {
            return Ok(xml.to_string());
        };
        let at = children(&els, root)
            .find(|e| {
                !matches!(
                    e.name(),
                    "fileVersion"
                        | "fileSharing"
                        | "workbookPr"
                        | "AlternateContent"
                        | "revisionPtr"
                        | "workbookProtection"
                        | "bookViews"
                        | "sheets"
                        | "functionGroups"
                        | "externalReferences"
                )
            })
            .map_or(root.inner.end, |e| e.span.start);
        let block = format!("<{p}definedNames>{new}</{p}definedNames>");
        return Ok(apply(xml, vec![(at..at, block)]));
    };
    let all: Vec<&El> = children(&els, list).collect();
    let old: Vec<&El> = all
        .iter()
        .copied()
        .filter(|e| {
            e.attr("name") == Some("_xlnm.Print_Area") && e.attr("localSheetId") == Some(&id)
        })
        .collect();
    // 中身が無くなる `<definedNames>` は置けないので丸ごと外す
    if new.is_none() && old.len() == all.len() {
        return Ok(apply(xml, vec![(list.span.clone(), String::new())]));
    }
    if list.inner.start == list.span.end {
        let block = new.map_or(String::new(), |n| {
            format!("<{p}definedNames>{n}</{p}definedNames>")
        });
        return Ok(apply(xml, vec![(list.span.clone(), block)]));
    }
    let mut edits: Vec<_> = old
        .iter()
        .map(|e| (e.span.clone(), String::new()))
        .collect();
    if let Some(n) = new {
        match edits.first_mut() {
            Some(e) => e.1 = n,
            None => edits.push((list.inner.end..list.inner.end, n)),
        }
    }
    Ok(apply(xml, edits))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_keeps_other_attributes_and_element_order() {
        let s = PrintSetupInfo {
            paper: Some(8),
            fit_to_page: true,
            fit_to_width_pages: Some(1),
            ..Default::default()
        };
        let xml = r#"<worksheet><sheetPr codeName="a"><tabColor rgb="FF0000"/></sheetPr><sheetData/><pageMargins left="1"/><pageSetup r:id="rId1" scale="55" paperSize="9"/><drawing r:id="rId2"/></worksheet>"#;
        assert_eq!(
            fix_page(xml, &s).ok().as_deref(),
            Some(
                r#"<worksheet><sheetPr codeName="a"><tabColor rgb="FF0000"/><pageSetUpPr fitToPage="1"/></sheetPr><sheetData/><pageMargins left="1"/><pageSetup r:id="rId1" scale="55" paperSize="8" orientation="portrait" fitToWidth="1" fitToHeight="0"/><drawing r:id="rId2"/></worksheet>"#
            )
        );
        let bare = r#"<worksheet><sheetData/><drawing r:id="rId2"/></worksheet>"#;
        let p = PrintSetupInfo {
            landscape: true,
            scale_pct: Some(80),
            ..Default::default()
        };
        assert_eq!(
            fix_page(bare, &p).ok().as_deref(),
            Some(
                r#"<worksheet><sheetData/><pageSetup orientation="landscape" scale="80"/><drawing r:id="rId2"/></worksheet>"#
            )
        );
    }

    #[test]
    fn area_replaces_only_its_sheet_and_removes_empty_list() {
        let other = r#"<definedName name="x">1</definedName>"#;
        let head = r#"<workbook><sheets><sheet name="A"/><sheet name="B's &amp;"/></sheets>"#;
        let set = fix_area(
            &format!("{head}<calcPr/></workbook>"),
            "A",
            Some((0, 0, 1, 1)),
        );
        let one =
            r#"<definedName name="_xlnm.Print_Area" localSheetId="0">'A'!$A$1:$B$2</definedName>"#;
        assert_eq!(
            set.ok(),
            Some(format!(
                "{head}<definedNames>{one}</definedNames><calcPr/></workbook>"
            ))
        );
        let xml = format!("{head}<definedNames>{other}{one}</definedNames></workbook>");
        assert_eq!(
            fix_area(&xml, "A", None).ok(),
            Some(format!(
                "{head}<definedNames>{other}</definedNames></workbook>"
            ))
        );
        let only = format!("{head}<definedNames>{one}</definedNames></workbook>");
        assert_eq!(
            fix_area(&only, "A", None).ok(),
            Some(format!("{head}</workbook>"))
        );
    }
}
