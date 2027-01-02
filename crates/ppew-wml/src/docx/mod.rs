//! .docx の読み込み。`ppew_core::package` で上限つきに開き、`document.xml` を読む。

mod comments;
mod document;
mod styles;
mod xml;

pub(crate) use document::MATH_PARTS;
pub use document::{XmlLimits, parse_document_xml};

use crate::model::*;
use document::{Collect, parse_blocks, parse_document_marks, sdt_paragraphs};
use ppew_core::package::{Limits, OpenError, Package, open_package, open_package_bytes};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use xml::{Budget, parse_tree};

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

/// (内部の関係, 外部の Target の記録（読まない）)。部品の rels が無ければ空。
fn read_rels(
    pkg: &Package,
    part: &str,
    budget: &mut Budget,
) -> Result<(Vec<Rel>, Vec<ExternalRef>), LoadError> {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    let rels_part = format!("{dir}/_rels/{file}.rels");
    let (mut rels, mut external) = (vec![], vec![]);
    if !pkg.contains(&rels_part) {
        return Ok((rels, external));
    }
    let root = parse_tree(&pkg.read_xml_part(&rels_part)?, budget)?;
    for n in root
        .iter()
        .flat_map(|r| &r.children)
        .filter(|n| n.name == "Relationship")
    {
        let (Some(ty), Some(target)) = (n.attr("Type"), n.attr("Target")) else {
            continue;
        };
        if n.attr("TargetMode")
            .is_some_and(|m| m.eq_ignore_ascii_case("External"))
        {
            let kind = if ty.ends_with("/image") {
                ExternalKind::Image
            } else if ty.ends_with("/hyperlink") {
                ExternalKind::Hyperlink
            } else if ty.ends_with("/attachedTemplate") {
                ExternalKind::Template
            } else {
                ExternalKind::LinkedFile
            };
            // 本文のリンクの行き先を `r:id` で引く
            if kind == ExternalKind::Hyperlink
                && let Some(id) = n.attr("Id")
            {
                rels.push(Rel {
                    id: id.into(),
                    ty: ty.into(),
                    part: target.into(),
                });
            }
            external.push(ExternalRef {
                kind,
                target: target.into(),
            });
        } else if let (Some(id), Ok(part)) = (
            n.attr("Id"),
            ppew_core::package::resolve_target(part, target),
        ) && pkg.contains(&part)
        {
            rels.push(Rel {
                id: id.into(),
                ty: ty.into(),
                part,
            });
        }
    }
    Ok((rels, external))
}

/// 種類が `suffix` の関係を ID で引く表（同じ ID は最初のもの）。
fn by_id<'a>(rels: &'a [Rel], suffix: &str) -> HashMap<&'a str, &'a str> {
    let mut map = HashMap::new();
    for r in rels.iter().filter(|r| r.ty.ends_with(suffix)) {
        map.entry(r.id.as_str()).or_insert(r.part.as_str());
    }
    map
}

/// 本文のリンクの行き先を入れ、解除で外す文字スタイルを「ハイパーリンク」だけに絞る。
fn resolve_links(blocks: &mut [Block], urls: &HashMap<&str, &str>, styles: &[Style]) {
    let is_link_style = |id: &str| {
        let name = styles.iter().find(|s| s.id == id).map(|s| s.name.as_str());
        [Some(id), name].into_iter().flatten().any(|n| {
            n.eq_ignore_ascii_case("hyperlink") || n.eq_ignore_ascii_case("followedhyperlink")
        })
    };
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                for link in p.runs.iter_mut().filter_map(|r| r.link.as_mut()) {
                    if let Some(id) = &link.rel_id {
                        link.url = urls.get(id.as_str()).map(|u| u.to_string());
                    }
                    link.style = link.style.take().filter(|s| is_link_style(s));
                }
            }
            Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    resolve_links(cell, urls, styles);
                }
            }
            Block::Other(_) => {}
        }
    }
}

/// 画像の部品を引いて中身を `media` に入れる。`rels` は画像を持つ部品のもの。
fn load_images(
    pkg: &Package,
    rels: &[Rel],
    images: &mut [Image],
    media: &mut BTreeMap<String, Arc<[u8]>>,
) {
    let targets = by_id(rels, "/image");
    for img in images {
        img.part = img
            .rel_id
            .as_deref()
            .and_then(|id| targets.get(id))
            .map(|p| p.to_string());
        if let Some(p) = &img.part
            && !media.contains_key(p)
        {
            // 読めない画像は描かないだけで、文書は開く。
            if let Ok(bytes) = pkg.read_part_shared(p) {
                media.insert(p.clone(), bytes);
            }
        }
    }
}

/// `w:vanish` を持つ（`basedOn` の親を含む）文字スタイルの id。
fn hidden_styles(doc: &Document) -> HashSet<String> {
    let chars = doc.styles.iter().filter(|s| !s.is_paragraph);
    chars
        .filter(|s| {
            doc.resolve_style(Some(&s.id))
                .is_some_and(|r| r.vanish == Some(true))
        })
        .map(|s| s.id.clone())
        .collect()
}

/// 本文以外の部品の中身を読む。画像の番号は `Document::images` の続きにし、その部品の rels で引く。
fn parse_part<T>(
    pkg: &Package,
    doc: &mut Document,
    rels: &[Rel],
    parse: impl FnOnce(&mut Collect) -> T,
) -> T {
    let mut cx = Collect::default();
    cx.hidden_styles = hidden_styles(doc);
    cx.images = std::mem::take(&mut doc.images);
    let first = cx.images.len();
    let out = parse(&mut cx);
    doc.images = cx.images;
    load_images(pkg, rels, &mut doc.images[first..], &mut doc.media);
    out
}

pub fn load_package(pkg: &Package) -> Result<Document, LoadError> {
    let budget = &mut Budget::new(&XmlLimits::default());
    let main = main_part_name(pkg)?;
    let xml = pkg.read_xml_part(&main)?;
    let (rels, external) = read_rels(pkg, &main, budget)?;
    let by_type = |suffix: &str| rels.iter().find(|r| r.ty.ends_with(suffix));
    // 本文のランの隠し文字（`rStyle`）を決めるのに要るので、スタイルを先に読む
    let mut styled = Document::default();
    if let Some(r) = by_type("/styles") {
        let xml = pkg.read_xml_part(&r.part)?;
        (
            styled.default_size,
            styled.default_face,
            styled.styles,
            styled.default_para,
        ) = styles::parse_styles_xml(&xml, &r.part, budget, &mut styled.fonts)?;
    }
    let hidden = hidden_styles(&styled);
    let table_styles = match by_type("/styles") {
        Some(r) => styles::parse_table_styles(&pkg.read_xml_part(&r.part)?, budget)?,
        None => Default::default(),
    };
    // shortcut: ヘッダー・脚注の中の表は、表スタイルの塗りを出さない。
    let (mut doc, marks) = parse_document_marks(&xml, &main, budget, hidden, table_styles)?;
    doc.form_fields = crate::form_fill::read(&xml);
    drop(xml);
    doc.main_part = main.clone();
    (doc.default_size, doc.default_face, doc.styles) =
        (styled.default_size, styled.default_face, styled.styles);
    doc.default_para = styled.default_para;
    doc.fonts.extend(styled.fonts);

    doc.has_macros = pkg
        .part_names()
        .any(|n| n.eq_ignore_ascii_case("/word/vbaProject.bin"))
        // 部品名を変えてあっても、本文からの関係の種類で分かる
        || by_type("/vbaProject").is_some();
    doc.external_rels = external;
    if let Some(r) = by_type("/theme") {
        // テーマが読めなくても文書は開く（代わりのフォントで出る）。
        if let Ok(xml) = pkg.read_xml_part(&r.part)
            && let Ok(fonts) = styles::parse_theme_fonts(&xml, budget)
        {
            doc.theme_fonts = fonts;
        }
    }
    if let Some(r) = by_type("/numbering") {
        doc.numbering = styles::parse_numbering_xml(&pkg.read_xml_part(&r.part)?, budget)?;
        doc.numbering.part = Some(r.part.clone());
    }
    if let Some(r) = by_type("/settings") {
        (
            doc.even_odd_headers,
            doc.mirror_margins,
            doc.default_tab_stop,
            doc.track_revisions,
            doc.protection,
        ) = styles::parse_settings(&pkg.read_xml_part(&r.part)?, budget)?;
        doc.external_rels.extend(read_rels(pkg, &r.part, budget)?.1);
    }
    load_images(pkg, &rels, &mut doc.images, &mut doc.media);
    resolve_links(&mut doc.body, &by_id(&rels, "/hyperlink"), &doc.styles);

    // ヘッダー・フッター: 同じ部品は1回だけ読む（節ごとの参照は Section 側）。
    let (headers, footers) = (by_id(&rels, "/header"), by_id(&rels, "/footer"));
    let mut read = HashSet::new();
    let mut sections = std::mem::take(&mut doc.sections);
    for sec in &mut sections {
        for hf in &mut sec.header_footer_refs {
            let map = match hf.kind {
                HeaderFooterKind::Header => &headers,
                HeaderFooterKind::Footer => &footers,
            };
            let Some(&part) = map.get(hf.rel_id.as_str()) else {
                continue;
            };
            hf.part = Some(part.into());
            if !read.insert(part) {
                continue;
            }
            let root = parse_tree(&pkg.read_xml_part(part)?, budget)?;
            let children = root.as_ref().map_or(&[][..], |n| &n.children);
            // 部品の rels が読めなくても文書は開く（画像が出ないだけ）。
            let (part_rels, external) = read_rels(pkg, part, budget).unwrap_or_default();
            doc.external_rels.extend(external);
            let (blocks, wrapped) = parse_part(pkg, &mut doc, &part_rels, |cx| {
                (
                    parse_blocks(children, part, cx),
                    sdt_paragraphs(children, part, cx),
                )
            });
            doc.headers_footers.push(HeaderFooter {
                kind: hf.kind.clone(),
                scope: hf.scope.clone(),
                blocks,
                wrapped,
                source: Source {
                    part: part.into(),
                    index: 0,
                },
            });
        }
    }

    doc.sections = sections;

    for (suffix, endnote, item) in [
        ("/footnotes", false, "footnote"),
        ("/endnotes", true, "endnote"),
    ] {
        let Some(r) = by_type(suffix) else { continue };
        let Some(root) = parse_tree(&pkg.read_xml_part(&r.part)?, budget)? else {
            continue;
        };
        let (part_rels, external) = read_rels(pkg, &r.part, budget).unwrap_or_default();
        doc.external_rels.extend(external);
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
            let blocks = parse_part(pkg, &mut doc, &part_rels, |cx| {
                parse_blocks(&n.children, &r.part, cx)
            });
            doc.footnotes.push(Footnote {
                id,
                endnote,
                blocks,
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
            budget,
        )?;
    }
    Ok(doc)
}

/// `_rels/.rels` の officeDocument の Target を部品名にする。
pub(crate) fn main_part_name(pkg: &Package) -> Result<String, LoadError> {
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
                for a in e.attributes().with_checks(false).flatten() {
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
