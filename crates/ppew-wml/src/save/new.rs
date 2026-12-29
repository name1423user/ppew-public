//! 元の zip が無い文書（.doc・.rtf・.txt・.md・新しい文書）から新しい .docx を書く（WR-M5-1f、UI-2j）。
//! 空の .docx をメモリの中で作り、それを開いて全部を書き足した編集として `save_edited` で書く。
//! 画像・表・ヘッダーフッター・脚注・コメント・番号の書き方は、開いた .docx の保存と同じ1つだけ。

use super::parts::{CT_WML, DECL, R, W};
use super::raw::esc;
use crate::edit::Editor;
use crate::model::*;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_ooxml::SaveError;
use std::io::Write;

const MAIN: &str = "/word/document.xml";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006";

/// 本文が節の設定だけの .docx。
fn skeleton(doc: &Document) -> Result<Vec<u8>, SaveError> {
    let (w, h) = crate::new_document::A4_TWIP;
    // 指定の無い余白と距離は、画面と同じ Word の既定（1440 と 720）
    let (head, foot) = doc.sections.first().map_or((720, 720), |s| {
        (
            s.header_distance.unwrap_or(720),
            s.footer_distance.unwrap_or(720),
        )
    });
    let sect = format!(
        "<w:sectPr><w:pgSz w:w=\"{w}\" w:h=\"{h}\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"{head}\" w:footer=\"{foot}\" w:gutter=\"0\"/><w:cols w:space=\"0\"/></w:sectPr>"
    );
    let font = doc.fonts.iter().next().map_or(String::new(), |f| {
        let f = esc(f);
        format!("<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:eastAsia=\"{f}\"/>")
    });
    let size = doc.default_size.map_or(String::new(), |s| {
        format!("<w:sz w:val=\"{s}\"/><w:szCs w:val=\"{s}\"/>")
    });
    let even_odd = if doc.even_odd_headers {
        "<w:evenAndOddHeaders/>"
    } else {
        ""
    };
    let mirror = if doc.mirror_margins {
        "<w:mirrorMargins/>"
    } else {
        ""
    };
    let track = if doc.track_revisions {
        "<w:trackRevisions/>"
    } else {
        ""
    };
    let rel = |id: u32, ty: &str, target: &str| {
        format!("<Relationship Id=\"rId{id}\" Type=\"{R}/{ty}\" Target=\"{target}\"/>")
    };
    let rels = |inner: String| {
        format!("{DECL}<Relationships xmlns=\"{PKG}/relationships\">{inner}</Relationships>")
    };
    let over = |name: &str, ty: &str| {
        format!("<Override PartName=\"/word/{name}.xml\" ContentType=\"{CT_WML}.{ty}+xml\"/>")
    };
    let parts = [
        (
            "[Content_Types].xml",
            format!(
                "{DECL}<Types xmlns=\"{PKG}/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>{}{}{}</Types>",
                over("document", "document.main"),
                over("styles", "styles"),
                over("settings", "settings"),
            ),
        ),
        (
            "_rels/.rels",
            rels(rel(1, "officeDocument", "word/document.xml")),
        ),
        (
            "word/_rels/document.xml.rels",
            rels(rel(1, "styles", "styles.xml") + &rel(2, "settings", "settings.xml")),
        ),
        (
            "word/document.xml",
            format!(
                "{DECL}<w:document xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:body>{sect}</w:body></w:document>"
            ),
        ),
        (
            "word/styles.xml",
            format!(
                "{DECL}<w:styles xmlns:w=\"{W}\"><w:docDefaults><w:rPrDefault><w:rPr>{font}{size}</w:rPr></w:rPrDefault></w:docDefaults></w:styles>"
            ),
        ),
        // 互換の版が無いと、Word は古い版の互換モードで開く
        (
            "word/settings.xml",
            format!(
                "{DECL}<w:settings xmlns:w=\"{W}\">{mirror}{track}{even_odd}<w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat></w:settings>"
            ),
        ),
    ];
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default();
    for (name, data) in parts {
        z.start_file(name, opt).map_err(SaveError::Zip)?;
        z.write_all(data.as_bytes()).map_err(SaveError::Io)?;
    }
    Ok(z.finish().map_err(SaveError::Zip)?.into_inner())
}

fn each_run(blocks: &mut [Block], f: &mut impl FnMut(&mut Run)) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => p.runs.iter_mut().for_each(&mut *f),
            Block::Table(t) => {
                for c in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    each_run(c, f);
                }
            }
            Block::Other(_) => {}
        }
    }
}

/// 注の id を 1 以上にし（新しい部品は -1 と 0 を区切り線に使う。.doc の id は 0 から）、
/// 本文の無い参照には空の注を足す（参照先が無いと Word が開けない）。
fn fix_notes(doc: &mut Document) {
    let mut missing: Vec<NoteRef> = vec![];
    let notes = &mut doc.footnotes;
    each_run(&mut doc.body, &mut |r| {
        if let Some(nr) = r.note_ref
            && !missing.contains(&nr)
            && !notes
                .iter()
                .any(|n| (n.id, n.endnote) == (nr.id, nr.endnote))
        {
            missing.push(nr);
        }
    });
    notes.extend(missing.into_iter().map(|nr| Footnote {
        id: nr.id,
        endnote: nr.endnote,
        blocks: vec![],
        source: Source::default(),
    }));
    let by = 1i32.saturating_sub(notes.iter().map(|n| n.id).min().unwrap_or(1));
    if by > 0 {
        notes
            .iter_mut()
            .for_each(|n| n.id = n.id.saturating_add(by));
        each_run(&mut doc.body, &mut |r| {
            if let Some(nr) = &mut r.note_ref {
                nr.id = nr.id.saturating_add(by);
            }
        });
    }
}

pub fn save_new(doc: &Document) -> Result<Vec<u8>, SaveError> {
    // .docx から読んだ物は、元のファイルが無いと書けない要素（図形・リンクなど）をモデルが持たない
    let loaded = |b: &Block| match b {
        Block::Paragraph(p) => !p.source.part.is_empty(),
        Block::Table(t) => !t.source.part.is_empty(),
        Block::Other(_) => true,
    };
    if doc.body.iter().any(loaded) || !doc.images.is_empty() {
        return Err(SaveError::Unsupported(
            ".docx から読み込んだ中身は、元のファイル無しでは保存できません",
        ));
    }
    if doc.sections.len() > 1 {
        return Err(SaveError::Unsupported(
            "節が複数ある文書は、まだ新しい .docx に保存できません",
        ));
    }
    let pkg =
        open_package_bytes(skeleton(doc)?, &Limits::default()).map_err(|_| SaveError::Broken)?;
    let base = crate::docx::load_package(&pkg).map_err(|_| SaveError::Broken)?;
    let mut doc = doc.clone();
    fix_notes(&mut doc);
    doc.main_part = MAIN.into();
    // 骨組みの節の設定は本文の最後に残す
    doc.body.extend(base.body.iter().cloned());
    if doc.sections.is_empty() {
        doc.sections = base.sections.clone();
    }
    for (s, b) in doc.sections.iter_mut().zip(&base.sections) {
        s.page_size = s.page_size.or(b.page_size);
        s.margins = s.margins.or(b.margins);
        s.columns = s.columns.max(1);
    }
    super::save_edited(&pkg, &Editor::against(base, doc))
}
