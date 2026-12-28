//! .doc の画像の位置と、.docx へ保存しても残ること。見本は自作の文書を LibreOffice で .doc にしたもの。
#![allow(clippy::disallowed_methods)]

use ppew_wml::docx::load_docx_bytes;
use ppew_wml::legacy::load_doc_bytes;
use ppew_wml::model::{Block, Paragraph};
use ppew_wml::save::save_new;

const DOC: &[u8] = include_bytes!("../../../tests/fixtures/pictures.doc");

/// 段落の字。新しい画像は幅（EMU）で表す。
fn text(p: &Paragraph) -> String {
    p.runs
        .iter()
        .map(|r| match &r.new_image {
            Some(i) => format!("<{}>", i.cx),
            None => r.text.clone(),
        })
        .collect()
}

fn shape(blocks: &[Block]) -> Vec<String> {
    blocks
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some(text(p)),
            Block::Table(t) => Some(
                t.rows
                    .iter()
                    .flat_map(|r| &r.cells)
                    .map(|c| shape(c).join("/"))
                    .collect::<Vec<_>>()
                    .join("|"),
            ),
            Block::Other(_) => None,
        })
        .collect()
}

#[test]
fn pictures_stay_where_they_were() {
    let doc = load_doc_bytes(DOC).unwrap().doc;
    assert_eq!(
        shape(&doc.body),
        [
            "見出し",
            "<914400>/写真の説明|右|下|上の文/<640080>",
            "<548640> と <365760>",
            "<1371600>",
            "<1097280>",
            "おわり",
        ]
    );
    let back = load_docx_bytes(save_new(&doc).unwrap()).unwrap();
    assert_eq!(back.images.len(), 6);
}

#[test]
fn broken_bytes_do_not_panic() {
    for at in (512..DOC.len()).step_by(97) {
        let mut bytes = DOC.to_vec();
        bytes[at] ^= 0xFF;
        let _ = load_doc_bytes(&bytes);
    }
}
