//! 読み込んだ画像も、切り取り・コピーで文字と一緒に動く。
mod common;

use ppew_wml::edit::{Editor, Pos};
use ppew_wml::model::{Block, Document};

const NS: &str = "xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"";

fn open(body: &str) -> (ppew_core::package::Package, Editor) {
    let rels = "<Relationship Id=\"rId9\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/a.png\"/>";
    let types = "<Default Extension=\"png\" ContentType=\"image/png\"/>";
    let bytes = common::mini_docx(body, &[("word/media/a.png", "not really png")], rels, types);
    let pkg = ppew_core::package::open_package_bytes(bytes, &Default::default()).unwrap();
    let e = Editor::new(ppew_wml::docx::load_package(&pkg).unwrap());
    (pkg, e)
}

fn drawing() -> String {
    format!(
        "<w:r><w:drawing><wp:inline {NS}><wp:extent cx=\"127000\" cy=\"127000\"/><wp:docPr id=\"1\" name=\"p\"/><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed=\"rId9\"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
    )
}

fn text(t: &str) -> String {
    format!("<w:r><w:t>{t}</w:t></w:r>")
}

/// 段落ごとの (文字, 画像の数)。
fn shape(d: &Document) -> Vec<(String, usize)> {
    d.body
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some((
                p.runs.iter().map(|r| r.text.as_str()).collect(),
                d.pictures_of(p).count() + p.runs.iter().filter(|r| r.new_image.is_some()).count(),
            )),
            _ => None,
        })
        .collect()
}

fn at(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

fn reopened(pkg: &ppew_core::package::Package, e: &Editor) -> Vec<(String, usize)> {
    let saved = ppew_wml::save::save_edited(pkg, e).unwrap();
    let pkg = ppew_core::package::open_package_bytes(saved, &Default::default()).unwrap();
    shape(&ppew_wml::docx::load_package(&pkg).unwrap())
}

fn check(first: String, from_line: usize) {
    let body = format!("<w:p>{first}</w:p><w:p>{}</w:p>", text("tail"));
    let (pkg, mut e) = open(&body);
    let lead = shape(e.document())[0].0.clone();
    let c = e.cut(at(0, from_line), at(1, 0)).unwrap();
    assert_eq!(shape(e.document()), [("tail".to_string(), 0)]);
    e.paste(at(0, 4), &c).unwrap();
    let want = [("tail".to_string() + &lead, 1), (String::new(), 0)];
    assert_eq!(shape(e.document()), want);
    assert_eq!(reopened(&pkg, &e), want);
}

#[test]
fn cut_line_with_trailing_leading_or_only_picture() {
    check(text("ab") + &drawing(), 0);
    check(drawing() + &text("ab"), 0);
    check(drawing(), 0);
}

#[test]
fn copy_keeps_the_picture_and_the_original() {
    let (pkg, mut e) = open(&format!("<w:p>{}</w:p><w:p/>", text("ab") + &drawing()));
    let c = e.copy(at(0, 0), at(1, 0)).unwrap();
    e.paste(at(1, 0), &c).unwrap();
    let pictures: usize = reopened(&pkg, &e).iter().map(|p| p.1).sum();
    assert_eq!(pictures, 2);
}
