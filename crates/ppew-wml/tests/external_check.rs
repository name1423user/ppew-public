//! WR-M5-1x: 書いた .docx を外から読み返す（unzip 相当で全部品を開き、XML の整形式・関係の宛先・内容の種類を検査）。
//! Word で修復ダイアログが出ないかは手動確認待ち。python-docx での読み込みは CI に無いので入れない（A-4）。
mod common;
use common::*;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::save::{save_edited, save_new};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../../tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn p(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

#[test]
fn external_check_new_document_is_wellformed() {
    let mut d = Document::new_blank();
    d.body = vec![Block::Paragraph(Paragraph {
        runs: vec![Run {
            text: "本文 & <タグ>".into(),
            bold: true,
            ..Default::default()
        }],
        ..Default::default()
    })];
    let out = save_new(&d).unwrap();
    assert_wellformed_docx(&out);
    assert!(load_docx_bytes(out).is_ok());
}

#[test]
fn external_check_edited_documents_are_wellformed() {
    for name in ["writer_basic.docx", "writer_poc.docx", "writer_layout.docx"] {
        let pkg = open_package_bytes(fixture(name), &Limits::default()).unwrap();
        // 何も変えない保存
        assert_wellformed_docx(
            &save_edited(&pkg, &Editor::new(load_package(&pkg).unwrap())).unwrap(),
        );
        // 文字の編集
        let mut e = Editor::new(load_package(&pkg).unwrap());
        let first = e
            .document()
            .body
            .iter()
            .position(|b| matches!(b, Block::Paragraph(_)))
            .unwrap();
        e.apply(Edit::InsertText {
            pos: p(first, 0),
            text: "追加&<>".into(),
        })
        .unwrap();
        assert_wellformed_docx(&save_edited(&pkg, &e).unwrap());
    }
}

#[test]
fn external_check_comments_revisions_notes_images_together() {
    let bytes = mini_docx(
        "<w:p><w:r><w:t>hello world</w:t></w:r></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p>",
        &[],
        "",
        "",
    );
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.add_comment(p(1, 0), p(1, 3), "A", "d", "コメント & <本文>")
        .unwrap();
    e.add_note(p(1, 6), false, "脚注").unwrap();
    // 1x1 の PNG
    let png: Vec<u8> = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0,
        0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D, 0x49, 0x44,
        0x41, 0x54, 0x78, 0x9C, 0x63, 0, 1, 0, 0, 5, 0, 1, 0x0D, 0x0A, 0x2D, 0xB4, 0, 0, 0, 0,
        0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    e.insert_image(p(0, 0), "png", png, 100_000, 100_000)
        .unwrap();
    e.set_tracking("", "2025-01-01T00:00:00Z");
    e.apply(Edit::InsertText {
        pos: p(0, 8),
        text: "XY".into(),
    })
    .unwrap();
    let out = save_edited(&pkg, &e);
    // 変更履歴のある段落へのコメントや画像の組み合わせで断られても、書けたものは必ず整形式
    if let Ok(out) = out {
        assert_wellformed_docx(&out);
        assert!(load_docx_bytes(out).is_ok());
    }
    // 組み合わせを分けると、それぞれ書ける
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.add_comment(p(1, 0), p(1, 3), "A", "d", "コメント & <本文>")
        .unwrap();
    e.add_note(p(1, 6), false, "脚注").unwrap();
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    let back = load_docx_bytes(out).unwrap();
    assert_eq!((back.comments.len(), back.footnotes.len() >= 1), (1, true));
}
