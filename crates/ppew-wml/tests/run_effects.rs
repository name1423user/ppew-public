//! WR-M3-11b-4a: 下線・取り消し線・上付き/下付き・段落の揃え（AC-007）。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, Editor, Pos, RunEffects};
use ppew_wml::model::*;
use ppew_wml::save::save_edited;

/// 触らない指定（`em`・`jc` の知らない値・`dstrike`・二重下線）を混ぜる。
const BODY: &str = "<w:p><w:pPr><w:jc w:val=\"highKashida\"/></w:pPr>\
<w:r><w:rPr><w:u w:val=\"double\"/><w:em w:val=\"dot\"/></w:rPr><w:t>abcd</w:t></w:r></w:p>\
<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:dstrike/></w:rPr><w:t>ef</w:t></w:r></w:p>";

fn pos(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

fn open() -> (ppew_core::package::Package, Editor) {
    let pkg = open_package_bytes(mini_docx(BODY, &[], "", ""), &Limits::default()).unwrap();
    let e = Editor::new(load_package(&pkg).unwrap());
    (pkg, e)
}

fn para(d: &Document, i: usize) -> &Paragraph {
    let Block::Paragraph(p) = &d.body[i] else {
        panic!()
    };
    p
}

fn effects(e: &mut Editor, from: Pos, to: Pos, on: bool) {
    e.apply(Edit::SetRunEffects {
        from,
        to,
        underline: Some(on),
        strike: Some(on),
        vert_align: Some(on.then_some(VertAlign::Subscript)),
    })
    .unwrap();
}

#[test]
fn run_effects_load_apply_read_and_undo() {
    let (_, mut e) = open();
    let (a, b) = (pos(0, 0), pos(1, 2));
    assert_eq!(e.run_effects(a, b).unwrap(), RunEffects::default());
    assert!(e.run_effects(a, pos(0, 4)).unwrap().underline);
    assert!(e.run_effects(pos(1, 0), b).unwrap().strike);
    effects(&mut e, a, b, true);
    assert_eq!(
        e.run_effects(a, b).unwrap(),
        RunEffects {
            underline: true,
            strike: true,
            vert_align: Some(VertAlign::Subscript),
        }
    );
    assert!(e.undo());
    assert!(!e.is_modified());
}

#[test]
fn run_effects_save_reload_and_keep_other_xml() {
    let (pkg, mut e) = open();
    effects(&mut e, pos(0, 1), pos(0, 3), true);
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    let xml = part_text(&out, "word/document.xml");
    // 下線の有無が変わらない文字の二重下線・傍点・知らない揃えはそのまま
    assert_eq!(xml.matches("<w:u w:val=\"double\"/>").count(), 3, "{xml}");
    assert_eq!(xml.matches("<w:em w:val=\"dot\"/>").count(), 3);
    assert!(xml.contains("<w:jc w:val=\"highKashida\"/>"));
    assert!(xml.contains("<w:dstrike/>"));
    let back = load_docx_bytes(out).unwrap();
    let r = &para(&back, 0).runs;
    assert_eq!(r[1].text, "bc");
    assert!(r[1].underline && r[1].strike);
    assert_eq!(r[1].vert_align, Some(VertAlign::Subscript));
    assert!(!r[0].strike && r[0].vert_align.is_none());
}

#[test]
fn run_effects_off_overrides_existing_elements() {
    let (pkg, mut e) = open();
    effects(&mut e, pos(0, 0), pos(1, 2), false);
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    let xml = part_text(&out, "word/document.xml");
    assert!(xml.contains("<w:u w:val=\"none\"/>"), "{xml}");
    assert!(xml.contains("<w:strike w:val=\"0\"/>") && !xml.contains("dstrike"));
    let back = load_docx_bytes(out).unwrap();
    for i in 0..2 {
        assert!(
            para(&back, i)
                .runs
                .iter()
                .all(|r| !r.underline && !r.strike)
        );
    }
}

#[test]
fn run_effects_align_applies_saves_and_undoes_in_one_step() {
    let (pkg, mut e) = open();
    let (a, b) = (pos(0, 0), pos(1, 0));
    assert_eq!(e.align(a, a).unwrap(), Some(Align::Left));
    assert_eq!(e.align(b, b).unwrap(), Some(Align::Center));
    assert_eq!(e.align(a, b).unwrap(), None);
    for (align, val) in [
        (Align::Left, "left"),
        (Align::Right, "right"),
        (Align::Justify, "both"),
        (Align::Distribute, "distribute"),
        (Align::Center, "center"),
    ] {
        e.apply(Edit::SetAlign {
            from: a,
            to: b,
            align: Some(align),
        })
        .unwrap();
        assert_eq!(e.align(a, b).unwrap(), Some(align));
        let out = save_edited(&pkg, &e).unwrap();
        assert_wellformed_docx(&out);
        let xml = part_text(&out, "word/document.xml");
        assert!(xml.contains(&format!("<w:jc w:val=\"{val}\"/>")), "{xml}");
        assert!(xml.contains("<w:em w:val=\"dot\"/>"));
        let back = load_docx_bytes(out).unwrap();
        assert_eq!(para(&back, 0).props.align, Some(align));
        assert!(e.undo());
        assert!(!e.is_modified());
    }
}
