//! 画像の削除とリンクの解除（保存して開き直す・元に戻す）。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::package::{Limits, Package, open_package_bytes};
use ppew_wml::docx::load_package;
use ppew_wml::edit::{Edit, EditError, Editor, Pos, linked_runs};
use ppew_wml::model::*;
use ppew_wml::save::save_edited;

const W_R: &str = "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";

fn drawing() -> String {
    format!(
        "<w:r><w:drawing><wp:inline xmlns:wp=\"wp\"><wp:extent cx=\"100\" cy=\"200\"/><a:blip xmlns:a=\"a\" {W_R} r:embed=\"rIdImg\"/></wp:inline></w:drawing></w:r>"
    )
}

/// 段落 0: 「前」画像「後」。段落 1: 「見て」[リンク: ここ（書式で2ラン）]「です」。段落 2: フィールドのリンク。
fn open() -> (Package, Editor) {
    let link = format!(
        "<w:hyperlink {W_R} r:id=\"rIdUrl\" w:history=\"1\"><w:r><w:rPr><w:rStyle w:val=\"Hyperlink\"/></w:rPr><w:t>こ</w:t></w:r><w:r><w:rPr><w:rStyle w:val=\"Hyperlink\"/><w:b/></w:rPr><w:t>こ</w:t></w:r></w:hyperlink>"
    );
    let body = format!(
        "<w:p><w:r><w:t>前</w:t></w:r>{}<w:r><w:t>後</w:t></w:r></w:p><w:p><w:r><w:t>見て</w:t></w:r><w:bookmarkStart w:id=\"0\" w:name=\"m\"/>{link}<w:bookmarkEnd w:id=\"0\"/><w:r><w:t>です</w:t></w:r></w:p><w:p><w:fldSimple w:instr=\" HYPERLINK &quot;https://example.com/f&quot; \"><w:r><w:t>欄</w:t></w:r></w:fldSimple></w:p>",
        drawing()
    );
    let rels = "<Relationship Id=\"rIdImg\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/a.png\"/><Relationship Id=\"rIdUrl\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"https://example.com/\" TargetMode=\"External\"/>";
    let types = "<Override PartName=\"/word/media/a.png\" ContentType=\"image/png\"/>";
    let bytes = mini_docx(&body, &[("word/media/a.png", "png")], rels, types);
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let e = Editor::new(load_package(&pkg).unwrap());
    (pkg, e)
}

fn saved(pkg: &Package, e: &Editor) -> Vec<u8> {
    let out = save_edited(pkg, e).unwrap();
    assert_wellformed_docx(&out);
    out
}

fn reload(bytes: Vec<u8>) -> Document {
    load_package(&open_package_bytes(bytes, &Limits::default()).unwrap()).unwrap()
}

fn para(d: &Document, i: usize) -> &Paragraph {
    match &d.body[i] {
        Block::Paragraph(p) => p,
        _ => panic!("段落"),
    }
}

fn text(p: &Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

fn p(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

#[test]
fn loaded_image_is_deleted_saved_and_undone() {
    let (pkg, mut e) = open();
    assert_eq!(para(e.document(), 0).runs[1].image, Some(0));
    assert_eq!(e.delete_image(0, 0), Err(EditError::OutOfRange));
    e.delete_image(0, 1).unwrap();
    assert!(para(e.document(), 0).images.is_empty());
    let out = saved(&pkg, &e);
    let xml = part_text(&out, "word/document.xml");
    assert!(!xml.contains("w:drawing"));
    // 部品と関係は残す
    assert!(part_text(&out, "word/_rels/document.xml.rels").contains("rIdImg"));
    let d = reload(out);
    assert!(d.images.is_empty());
    assert_eq!(text(para(&d, 0)), "前後");
    assert!(e.undo());
    assert!(!e.is_modified());
}

#[test]
fn selection_delete_over_an_image_removes_it_from_the_paragraph() {
    let (pkg, mut e) = open();
    e.apply(Edit::DeleteRange {
        from: p(0, 0),
        to: p(0, 2),
    })
    .unwrap();
    assert!(para(e.document(), 0).images.is_empty());
    assert!(reload(saved(&pkg, &e)).images.is_empty());
}

#[test]
fn hyperlink_is_read_unlinked_saved_and_undone() {
    let (pkg, mut e) = open();
    let runs = &para(e.document(), 1).runs;
    let link = runs[1].link.as_ref().unwrap();
    assert_eq!(link.url.as_deref(), Some("https://example.com/"));
    assert_eq!(linked_runs(runs, 3, 3), [1, 2]);
    assert!(linked_runs(runs, 0, 2).is_empty());
    assert_eq!(e.unlink(p(1, 0), p(1, 1)), Err(EditError::OutOfRange));

    e.unlink(p(1, 3), p(1, 3)).unwrap();
    let out = saved(&pkg, &e);
    let xml = part_text(&out, "word/document.xml");
    assert!(!xml.contains("<w:hyperlink") && !xml.contains("rStyle"));
    assert!(xml.contains("<w:b/>") && xml.contains("bookmarkStart") && xml.contains("bookmarkEnd"));
    // ほかの段落のリンクは残る
    assert!(xml.contains("fldSimple"));
    let d = reload(out);
    assert_eq!(text(para(&d, 1)), "見てここです");
    assert!(para(&d, 1).runs.iter().all(|r| r.link.is_none()));
    assert!(e.undo());
    assert!(!e.is_modified());
}

#[test]
fn field_link_is_unlinked_and_split_paragraphs_keep_working() {
    let (pkg, mut e) = open();
    let link = para(e.document(), 2).runs[0].link.clone().unwrap();
    assert_eq!(link.url.as_deref(), Some("https://example.com/f"));
    e.unlink(p(2, 0), p(2, 1)).unwrap();
    let xml = part_text(&saved(&pkg, &e), "word/document.xml");
    assert!(!xml.contains("fldSimple") && xml.contains("欄") && xml.contains("<w:hyperlink"));

    // 解除した後に段落を割っても保存できる
    e.unlink(p(1, 2), p(1, 4)).unwrap();
    e.apply(Edit::SplitParagraph { pos: p(1, 3) }).unwrap();
    let d = reload(saved(&pkg, &e));
    assert!(d.body.iter().all(|b| match b {
        Block::Paragraph(p) => p.runs.iter().all(|r| r.link.is_none()),
        _ => true,
    }));
}

#[test]
fn an_image_inserted_here_can_be_deleted_after_reopening() {
    let (pkg, mut e) = open();
    e.insert_image(p(1, 0), "png", vec![1, 2, 3], 100, 100)
        .unwrap();
    let pkg = open_package_bytes(saved(&pkg, &e), &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    let run = para(e.document(), 1)
        .runs
        .iter()
        .position(|r| r.image.is_some());
    e.delete_image(1, run.unwrap()).unwrap();
    let d = reload(saved(&pkg, &e));
    assert!(para(&d, 1).images.is_empty());
    assert_eq!(text(para(&d, 1)), "見てここです");
}
