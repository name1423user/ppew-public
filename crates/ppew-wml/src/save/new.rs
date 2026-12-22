//! 元の zip が無い文書（.doc・.rtf・.txt・.md・新しい文書）から新しい .docx を書く（WR-M5-1f、D-061 の形）。
//!
//! shortcut: 表・画像・ヘッダーフッター・脚注・複数の節は新しい部品に書けないので `Unsupported` で断る
//! （WR-M5-1c〜1e）。黙って落とさない。

use super::body::blocks_xml;
use super::defs::{numbering_xml, styles_xml};
use super::parts::Ctx;
use super::raw::esc;
use crate::model::*;
use ppew_ooxml::SaveError;
use std::io::Write;

const MAIN: &str = "/word/document.xml";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_R: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";

fn sect_xml(s: Option<&Section>) -> String {
    let d = crate::new_document::A4_TWIP;
    let (w, h) = s.and_then(|s| s.page_size).unwrap_or(d);
    let m = s
        .and_then(|s| s.margins)
        .unwrap_or(crate::new_document::MARGINS_TWIP);
    let (cols, space) = s.map_or((1, 0), |s| (s.columns.max(1), s.column_space));
    let land = s.is_some_and(|s| s.landscape);
    format!(
        "<w:sectPr><w:pgSz w:w=\"{w}\" w:h=\"{h}\"{}/><w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"851\" w:footer=\"992\" w:gutter=\"0\"/><w:cols w:num=\"{cols}\" w:space=\"{space}\"/></w:sectPr>",
        if land { " w:orient=\"landscape\"" } else { "" },
        m[0],
        m[1],
        m[2],
        m[3]
    )
}

pub fn save_new(doc: &Document) -> Result<Vec<u8>, SaveError> {
    let refuse = [
        (
            doc.body.iter().any(|b| matches!(b, Block::Other(_))),
            "理解しない要素のある文書は、まだ新しい .docx に保存できません",
        ),
        (
            !doc.images.is_empty(),
            "読み込んだ画像のある文書は、まだ新しい .docx に保存できません",
        ),
        (
            !doc.headers_footers.is_empty() || !doc.footnotes.is_empty(),
            "ヘッダー・フッター・脚注のある文書は、まだ新しい .docx に保存できません",
        ),
        (
            doc.sections.len() > 1,
            "節が複数ある文書は、まだ新しい .docx に保存できません",
        ),
    ];
    if let Some((_, why)) = refuse.iter().find(|(has, _)| *has) {
        return Err(SaveError::Unsupported(why));
    }
    let body = String::from_utf8_lossy(&blocks_xml(
        b"",
        "w:",
        MAIN,
        &[],
        &[],
        &doc.body,
        &Default::default(),
    )?)
    .into_owned();
    let document = format!(
        "{DECL}<w:document xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:body>{body}{}</w:body></w:document>",
        sect_xml(doc.sections.first())
    );

    let font = doc.fonts.iter().next().map_or(String::new(), |f| {
        let f = esc(f);
        format!("<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:eastAsia=\"{f}\"/>")
    });
    let size = doc.default_size.map_or(String::new(), |s| {
        format!("<w:sz w:val=\"{s}\"/><w:szCs w:val=\"{s}\"/>")
    });
    let styles_base = format!(
        "{DECL}<w:styles xmlns:w=\"{W}\"><w:docDefaults><w:rPrDefault><w:rPr>{font}{size}</w:rPr></w:rPrDefault></w:docDefaults></w:styles>"
    );
    let styles = match styles_xml(styles_base.as_bytes(), &[], &doc.styles)? {
        Some(b) => b,
        None => styles_base.into_bytes(),
    };
    let numbering = numbering_xml(
        format!("{DECL}<w:numbering xmlns:w=\"{W}\"></w:numbering>").as_bytes(),
        &Numbering::default(),
        &doc.numbering,
    )?;

    let ct = format!(
        "{DECL}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>{}</Types>",
        if numbering.is_some() {
            "<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>"
        } else {
            ""
        }
    );
    let root_rels = format!(
        "{DECL}<Relationships xmlns=\"{PKG_R}\"><Relationship Id=\"rId1\" Type=\"{R}/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
    );
    let doc_rels = format!(
        "{DECL}<Relationships xmlns=\"{PKG_R}\"><Relationship Id=\"rId1\" Type=\"{R}/styles\" Target=\"styles.xml\"/>{}</Relationships>",
        if numbering.is_some() {
            format!("<Relationship Id=\"rId2\" Type=\"{R}/numbering\" Target=\"numbering.xml\"/>")
        } else {
            String::new()
        }
    );

    let mut parts: ppew_ooxml::PartChanges = [
        ("/[Content_Types].xml", ct),
        ("/_rels/.rels", root_rels),
        (MAIN, document),
        ("/word/_rels/document.xml.rels", doc_rels),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.into_bytes()))
    .collect();
    parts.insert("/word/styles.xml".into(), styles);
    if let Some(n) = numbering {
        parts.insert("/word/numbering.xml".into(), n);
    }
    let mut cx = Ctx::new(None, MAIN);
    cx.add_images(&doc.body)?;
    cx.finish(&mut parts)?;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default();
    for (name, data) in parts {
        z.start_file(name.trim_start_matches('/'), opt)
            .map_err(SaveError::Zip)?;
        z.write_all(&data).map_err(SaveError::Io)?;
    }
    Ok(z.finish().map_err(SaveError::Zip)?.into_inner())
}
