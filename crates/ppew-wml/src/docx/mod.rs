//! .docx の読み込み。`ppew_core::package` で上限つきに開き、`document.xml` を読む。

mod comments;
mod document;
mod styles;
mod xml;

pub use document::{XmlLimits, parse_document_xml};

use crate::model::*;
use document::{Collect, parse_blocks, parse_document_marks};
use ppew_core::package::{Limits, OpenError, Package, open_package, open_package_bytes};
use xml::parse_tree;

#[derive(Debug)]
pub enum LoadError {
    Open(OpenError),
    /// 本文の部品が見つからない・関係が不正。
    NoMainPart,
    /// XML が壊れている。
    Xml,
    /// XML の要素数または深さが ppew-wml の上限を超えた（AC-026）。
    TooComplex,
    /// .doc・.rtf の中身が壊れている・対応していない。
    BadFormat,
}

impl From<OpenError> for LoadError {
    fn from(e: OpenError) -> Self {
        LoadError::Open(e)
    }
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Open(e) => e.fmt(f),
            LoadError::NoMainPart => {
                write!(f, "このファイルは開けません（理由: 本文がありません）")
            }
            LoadError::Xml => write!(
                f,
                "このファイルは開けません（理由: 中の XML が壊れています）"
            ),
            LoadError::BadFormat => write!(
                f,
                "このファイルは開けません（理由: 中身が壊れているか、対応していない形式です）"
            ),
            LoadError::TooComplex => write!(
                f,
                "このファイルは開けません（理由: 文書の構造が複雑すぎます）"
            ),
        }
    }
}

pub fn load_docx(path: impl AsRef<std::path::Path>) -> Result<Document, LoadError> {
    load_package(&open_package(path, &Limits::default())?)
}

pub fn load_docx_bytes(bytes: Vec<u8>) -> Result<Document, LoadError> {
    load_package(&open_package_bytes(bytes, &Limits::default())?)
}

/// 内部の関係（外部の Target・解決できない Target は読み飛ばす。AC-027）。
struct Rel {
    id: String,
    ty: String,
    part: String,
}

fn read_rels(pkg: &Package, part: &str, lim: &XmlLimits) -> Result<Vec<Rel>, LoadError> {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    let rels_part = format!("{dir}/_rels/{file}.rels");
    if !pkg.contains(&rels_part) {
        return Ok(vec![]);
    }
    let root = parse_tree(&pkg.read_xml_part(&rels_part)?, lim)?;
    Ok(root
        .iter()
        .flat_map(|r| &r.children)
        .filter(|n| n.name == "Relationship")
        .filter(|n| {
            !n.attr("TargetMode")
                .is_some_and(|m| m.eq_ignore_ascii_case("External"))
        })
        .filter_map(|n| {
            let part = ppew_core::package::resolve_target(part, n.attr("Target")?).ok()?;
            pkg.contains(&part).then_some(Rel {
                id: n.attr("Id")?.into(),
                ty: n.attr("Type")?.into(),
                part,
            })
        })
        .collect())
}

/// rels の外部の Target を記録する（読まない）。部品の rels が無ければ空。
fn read_external(
    pkg: &Package,
    part: &str,
    lim: &XmlLimits,
) -> Result<Vec<ExternalRef>, LoadError> {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    let rels_part = format!("{dir}/_rels/{file}.rels");
    if !pkg.contains(&rels_part) {
        return Ok(vec![]);
    }
    let root = parse_tree(&pkg.read_xml_part(&rels_part)?, lim)?;
    Ok(root
        .iter()
        .flat_map(|r| &r.children)
        .filter(|n| n.name == "Relationship")
        .filter(|n| {
            n.attr("TargetMode")
                .is_some_and(|m| m.eq_ignore_ascii_case("External"))
        })
        .filter_map(|n| {
            let ty = n.attr("Type")?;
            let kind = if ty.ends_with("/image") {
                ExternalKind::Image
            } else if ty.ends_with("/hyperlink") {
                ExternalKind::Hyperlink
            } else if ty.ends_with("/attachedTemplate") {
                ExternalKind::Template
            } else {
                ExternalKind::LinkedFile
            };
            Some(ExternalRef {
                kind,
                target: n.attr("Target")?.into(),
            })
        })
        .collect())
}

pub fn load_package(pkg: &Package) -> Result<Document, LoadError> {
    let lim = XmlLimits::default();
    let main = main_part_name(pkg)?;
    let (mut doc, marks) = parse_document_marks(&pkg.read_xml_part(&main)?, &main, &lim)?;
    doc.main_part = main.clone();
    let rels = read_rels(pkg, &main, &lim)?;
    let by_type = |suffix: &str| rels.iter().find(|r| r.ty.ends_with(suffix));

    doc.has_macros = pkg
        .part_names()
        .any(|n| n.eq_ignore_ascii_case("/word/vbaProject.bin"));
    doc.external_rels = read_external(pkg, &main, &lim)?;
    if let Some(r) = by_type("/styles") {
        let xml = pkg.read_xml_part(&r.part)?;
        (doc.default_size, doc.styles) = styles::parse_styles_xml(&xml, &r.part, &lim)?;
        styles::parse_fonts(&xml, &lim, &mut doc.fonts)?;
    }
    if let Some(r) = by_type("/numbering") {
        doc.numbering = styles::parse_numbering_xml(&pkg.read_xml_part(&r.part)?, &lim)?;
        doc.numbering.part = Some(r.part.clone());
    }
    if let Some(r) = by_type("/settings") {
        doc.even_odd_headers = styles::parse_even_odd(&pkg.read_xml_part(&r.part)?, &lim)?;
        doc.external_rels.extend(read_external(pkg, &r.part, &lim)?);
    }
    for img in &mut doc.images {
        img.part = img.rel_id.as_deref().and_then(|id| {
            rels.iter()
                .find(|r| r.id == id && r.ty.ends_with("/image"))
                .map(|r| r.part.clone())
        });
    }

    // ヘッダー・フッター: 同じ部品は1回だけ読む（節ごとの参照は Section 側）。
    for sec in &mut doc.sections {
        for hf in &mut sec.header_footer_refs {
            let want = match hf.kind {
                HeaderFooterKind::Header => "/header",
                HeaderFooterKind::Footer => "/footer",
            };
            let Some(r) = rels
                .iter()
                .find(|r| r.id == hf.rel_id && r.ty.ends_with(want))
            else {
                continue;
            };
            hf.part = Some(r.part.clone());
            if doc.headers_footers.iter().any(|h| h.source.part == r.part) {
                continue;
            }
            let root = parse_tree(&pkg.read_xml_part(&r.part)?, &lim)?;
            doc.headers_footers.push(HeaderFooter {
                kind: hf.kind.clone(),
                scope: hf.scope.clone(),
                blocks: parse_blocks(
                    root.as_ref().map_or(&[][..], |n| &n.children),
                    &r.part,
                    &mut Collect::default(),
                ),
                source: Source {
                    part: r.part.clone(),
                    index: 0,
                },
            });
        }
    }

    for (suffix, endnote, item) in [
        ("/footnotes", false, "footnote"),
        ("/endnotes", true, "endnote"),
    ] {
        let Some(r) = by_type(suffix) else { continue };
        let Some(root) = parse_tree(&pkg.read_xml_part(&r.part)?, &lim)? else {
            continue;
        };
        for (i, n) in root
            .children
            .iter()
            .enumerate()
            .filter(|(_, n)| n.name == item)
        {
            // 区切り線の脚注（type が separator など）は本文の脚注ではない
            if n.attr("type").is_some_and(|t| t != "normal") {
                continue;
            }
            let Some(id) = n.attr("id").and_then(|v| v.trim().parse().ok()) else {
                continue;
            };
            doc.footnotes.push(Footnote {
                id,
                endnote,
                blocks: parse_blocks(&n.children, &r.part, &mut Collect::default()),
                source: Source {
                    part: r.part.clone(),
                    index: i,
                },
            });
        }
    }
    if let Some(r) = by_type("/comments") {
        let ext = rels
            .iter()
            .find(|r| r.ty.ends_with("/commentsExtended"))
            .map(|r| pkg.read_xml_part(&r.part))
            .transpose()?;
        doc.comments = comments::parse_comments(
            &pkg.read_xml_part(&r.part)?,
            ext.as_deref(),
            &r.part,
            &marks,
            &lim,
        )?;
    }
    Ok(doc)
}

/// `_rels/.rels` の officeDocument の Target を部品名にする。
fn main_part_name(pkg: &Package) -> Result<String, LoadError> {
    use quick_xml::events::Event;
    let rels = pkg
        .read_xml_part("/_rels/.rels")
        .map_err(|_| LoadError::NoMainPart)?;
    let mut r = quick_xml::Reader::from_reader(rels.as_slice());
    let mut buf = Vec::new();
    loop {
        match r.read_event_into(&mut buf).map_err(|_| LoadError::Xml)? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"Relationship" => {
                let (mut ty, mut target) = (String::new(), String::new());
                for a in e.attributes().flatten() {
                    let v = String::from_utf8_lossy(&a.value).into_owned();
                    match a.key.as_ref() {
                        b"Type" => ty = v,
                        b"Target" => target = v,
                        _ => {}
                    }
                }
                if ty.ends_with("/officeDocument") {
                    let name = ppew_core::package::resolve_target("/", &target)?;
                    return if pkg.contains(&name) {
                        Ok(name)
                    } else {
                        Err(LoadError::NoMainPart)
                    };
                }
            }
            Event::Eof => return Err(LoadError::NoMainPart),
            _ => {}
        }
        buf.clear();
    }
}
