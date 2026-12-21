//! .docx の読み込み。`ppew_core::package` で上限つきに開き、`document.xml` を読む。

mod document;

pub use document::{XmlLimits, parse_document_xml};

use crate::model::Document;
use ppew_core::package::{Limits, OpenError, Package, open_package, open_package_bytes};

#[derive(Debug)]
pub enum LoadError {
    Open(OpenError),
    /// 本文の部品が見つからない・関係が不正。
    NoMainPart,
    /// XML が壊れている。
    Xml,
    /// XML の要素数または深さが ppew-wml の上限を超えた（AC-026）。
    TooComplex,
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

pub fn load_package(pkg: &Package) -> Result<Document, LoadError> {
    let main = main_part_name(pkg)?;
    let xml = pkg.read_xml_part(&main)?;
    let mut doc = parse_document_xml(&xml, &main, &XmlLimits::default())?;
    doc.main_part = main;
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
