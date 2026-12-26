//! WR-engine4: ランのフォント・大きさ・文字色（`Edit::SetRunStyle`）。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::save::save_edited;

const BODY: &str =
    "<w:p><w:r><w:rPr><w:b/><w:sz w:val=\"24\"/></w:rPr><w:t>abcdef</w:t></w:r></w:p>";

fn p(offset: usize) -> Pos {
    Pos { block: 0, offset }
}

fn style(e: &mut Editor) {
    e.apply(Edit::SetRunStyle {
        from: p(2),
        to: p(4),
        font: Some(Some("Arial".into())),
        size: Some(Some(40)),
        color: Some(Some("FF0000".into())),
    })
    .unwrap();
}

fn runs(d: &Document) -> &[Run] {
    let Block::Paragraph(x) = &d.body[0] else {
        panic!()
    };
    &x.runs
}

fn open() -> (ppew_core::package::Package, Editor) {
    let pkg = open_package_bytes(mini_docx(BODY, &[], "", ""), &Limits::default()).unwrap();
    let e = Editor::new(load_package(&pkg).unwrap());
    (pkg, e)
}

#[test]
fn run_style_applies_and_undoes_in_one_step() {
    let (_, mut e) = open();
    assert_eq!(runs(e.document())[0].size, Some(24));
    style(&mut e);
    let r = runs(e.document());
    assert_eq!(r.len(), 3);
    assert_eq!(r[1].text, "cd");
    assert_eq!(r[1].font.as_deref(), Some("Arial"));
    assert_eq!(
        (r[1].size, r[1].color.as_deref()),
        (Some(40), Some("FF0000"))
    );
    assert_eq!(r[0].font, None);
    assert!(e.undo());
    assert!(!e.is_modified());
    assert_eq!(runs(e.document()).len(), 1);
}

#[test]
fn run_style_saves_and_reloads() {
    let (pkg, mut e) = open();
    style(&mut e);
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    let back = load_docx_bytes(out).unwrap();
    let r = runs(&back);
    assert_eq!(r.len(), 3);
    assert_eq!(r[1].font.as_deref(), Some("Arial"));
    assert_eq!(
        (r[1].size, r[1].color.as_deref(), r[1].bold),
        (Some(40), Some("FF0000"), true)
    );
    assert_eq!((r[0].size, r[0].font.as_deref()), (Some(24), None));
}

#[test]
fn run_style_can_be_cleared() {
    let (pkg, mut e) = open();
    e.apply(Edit::SetRunStyle {
        from: p(0),
        to: p(6),
        font: None,
        size: Some(None),
        color: None,
    })
    .unwrap();
    let back = load_docx_bytes(save_edited(&pkg, &e).unwrap()).unwrap();
    assert!(runs(&back).iter().all(|r| r.size.is_none() && r.bold));
}

#[test]
fn run_style_tracked_writes_rpr_change() {
    let (pkg, mut e) = open();
    e.set_tracking("A", "2025-01-01T00:00:00Z");
    style(&mut e);
    let Block::Paragraph(x) = &e.document().body[0] else {
        panic!()
    };
    assert_eq!(x.revisions.len(), 1);
    assert_eq!((x.revisions[0].start, x.revisions[0].end), (2, 4));
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    assert!(part_text(&out, "word/document.xml").contains("rPrChange"));
    // 同じ値を当て直しても印は増えない
    let n = x.revisions.len();
    style(&mut e);
    let Block::Paragraph(x) = &e.document().body[0] else {
        panic!()
    };
    assert_eq!(x.revisions.len(), n);
}

#[test]
fn run_style_tracked_reject_restores_style() {
    let (_, mut e) = open();
    e.set_tracking("A", "2025-01-01T00:00:00Z");
    style(&mut e);
    let Block::Paragraph(x) = &e.document().body[0] else {
        panic!()
    };
    let id = x.revisions[0].id;
    e.reject_revision(id).unwrap();
    let r = runs(e.document());
    assert!(
        r.iter()
            .all(|r| r.font.is_none() && r.size == Some(24) && r.color.is_none())
    );
}
