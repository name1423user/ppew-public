use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::save::roundtrip_bytes;
use std::path::{Path, PathBuf};

fn check(path: &Path) {
    let before = std::fs::read(path).unwrap();
    let after = roundtrip_bytes(before.clone()).unwrap();
    let (a, b) = (
        open_package_bytes(before, &Limits::default()).unwrap(),
        open_package_bytes(after, &Limits::default()).unwrap(),
    );
    let names: Vec<_> = a.part_names().collect();
    assert_eq!(names.len(), b.part_names().count(), "{path:?}");
    for n in names {
        assert_eq!(
            a.read_part(n).unwrap(),
            b.read_part(n).unwrap(),
            "{path:?} {n}"
        );
    }
}

fn docx_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "docx"))
        .collect()
}

#[test]
fn roundtrip_own_fixtures() {
    let own = docx_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures"));
    assert!(own.len() >= 4);
    own.iter().for_each(|p| check(p));
}

#[test]
fn roundtrip_external_fixtures() {
    let Ok(dir) = std::env::var("PPEW_FIXTURES") else {
        return;
    };
    docx_in(Path::new(&dir)).iter().for_each(|p| check(p));
}

mod edited {
    use ppew_core::package::{Limits, open_package_bytes};
    use ppew_wml::docx::load_package;
    use ppew_wml::edit::{Edit, Editor, Pos};
    use ppew_wml::model::*;
    use ppew_wml::save::save_edited;

    fn open() -> (ppew_core::package::Package, Vec<u8>) {
        let bytes = std::fs::read(format!(
            "{}/../../tests/fixtures/writer_basic.docx",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        (
            open_package_bytes(bytes.clone(), &Limits::default()).unwrap(),
            bytes,
        )
    }

    fn text(d: &Document, i: usize) -> String {
        match &d.body[i] {
            Block::Paragraph(p) => p.runs.iter().map(|r| r.text.as_str()).collect(),
            _ => String::new(),
        }
    }

    fn pos(block: usize, offset: usize) -> Pos {
        Pos { block, offset }
    }

    #[test]
    fn edit_save_reload_keeps_content_and_untouched_parts() {
        let (pkg, _) = open();
        let mut ed = Editor::new(load_package(&pkg).unwrap());
        let n = ed.document().body.len();
        ed.apply(Edit::InsertText {
            pos: pos(1, 2),
            text: "挿入&<".into(),
        })
        .unwrap();
        ed.apply(Edit::SetRunFormat {
            from: pos(3, 0),
            to: pos(3, 4),
            bold: Some(true),
            italic: None,
        })
        .unwrap();
        ed.apply(Edit::SetParaProps {
            block: 0,
            props: ParaProps {
                keep_next: Some(true),
                before: Some(100),
                ..Default::default()
            },
        })
        .unwrap();
        ed.apply(Edit::SplitParagraph { pos: pos(2, 1) }).unwrap();
        let out = save_edited(&pkg, &ed).unwrap();
        let (a, b) = (
            open_package_bytes(
                std::fs::read(format!(
                    "{}/../../tests/fixtures/writer_basic.docx",
                    env!("CARGO_MANIFEST_DIR")
                ))
                .unwrap(),
                &Limits::default(),
            )
            .unwrap(),
            open_package_bytes(out, &Limits::default()).unwrap(),
        );
        // document.xml 以外はバイト単位で同じ
        for name in a.part_names().filter(|n| *n != "/word/document.xml") {
            assert_eq!(
                a.read_part(name).unwrap(),
                b.read_part(name).unwrap(),
                "{name}"
            );
        }
        let back = load_package(&b).unwrap();
        assert_eq!(back.body.len(), n + 1);
        for i in 0..back.body.len() {
            assert_eq!(text(&back, i), text(ed.document(), i), "block {i}");
        }
        let Block::Paragraph(p0) = &back.body[0] else {
            panic!()
        };
        assert_eq!(p0.style_id.as_deref(), Some("Heading1"));
        assert_eq!(
            (p0.props.keep_next, p0.props.before),
            (Some(true), Some(100))
        );
        let Block::Paragraph(p4) = &back.body[4] else {
            panic!()
        };
        assert!(
            p4.runs.iter().all(|r| r.bold) || p4.runs.iter().any(|r| r.text == "通常" && r.bold)
        );
        // 触っていない表と番号つき段落は元のバイト列のまま
        let (xa, xb) = (
            a.read_part("/word/document.xml").unwrap(),
            b.read_part("/word/document.xml").unwrap(),
        );
        let tbl = |x: &[u8]| {
            let s = String::from_utf8_lossy(x).into_owned();
            s[s.find("<w:tbl>").unwrap()..s.find("</w:tbl>").unwrap()].to_string()
        };
        assert_eq!(tbl(&xa), tbl(&xb));
        assert!(String::from_utf8_lossy(&xb).contains("挿入&amp;&lt;"));
    }

    #[test]
    fn unmodified_editor_saves_identical() {
        let (pkg, bytes) = open();
        let ed = Editor::new(load_package(&pkg).unwrap());
        let out = save_edited(&pkg, &ed).unwrap();
        let b = open_package_bytes(out, &Limits::default()).unwrap();
        let a = open_package_bytes(bytes, &Limits::default()).unwrap();
        for n in a.part_names() {
            assert_eq!(a.read_part(n).unwrap(), b.read_part(n).unwrap());
        }
    }

    #[test]
    fn styles_and_numbering_are_rewritten() {
        let (pkg, _) = open();
        let mut ed = Editor::new(load_package(&pkg).unwrap());
        let mut styles = ed.document().styles.clone();
        let h1 = styles.iter_mut().find(|s| s.id == "Heading1").unwrap();
        h1.size = Some(40);
        h1.italic = Some(true);
        h1.para.after = Some(77);
        styles.push(Style {
            id: "Mine".into(),
            name: "mine".into(),
            is_paragraph: true,
            bold: Some(true),
            ..Default::default()
        });
        ed.set_styles(styles);
        let mut num = ed.document().numbering.clone();
        num.abstracts[0].levels[0].fmt = "upperRoman".into();
        num.abstracts[0].levels[0].start = 5;
        num.abstracts[0].levels.push(NumLevel {
            level: 8,
            start: 1,
            fmt: "bullet".into(),
            text: "-".into(),
        });
        num.nums.push(Num {
            id: 99,
            abstract_id: num.abstracts[0].id,
        });
        ed.set_numbering(num);
        let out = save_edited(&pkg, &ed).unwrap();
        let b = open_package_bytes(out, &Limits::default()).unwrap();
        let back = load_package(&b).unwrap();
        assert_eq!(
            back.styles,
            ed.document()
                .styles
                .iter()
                .cloned()
                .map(|mut s| {
                    s.source = back
                        .styles
                        .iter()
                        .find(|x| x.id == s.id)
                        .unwrap()
                        .source
                        .clone();
                    s
                })
                .collect::<Vec<_>>()
        );
        let (n0, n1) = (&back.numbering, &ed.document().numbering);
        assert_eq!((&n0.abstracts, &n0.nums), (&n1.abstracts, &n1.nums));
        // 本文は元のまま
        let a = open().0;
        assert_eq!(
            a.read_part("/word/document.xml").unwrap(),
            b.read_part("/word/document.xml").unwrap()
        );
    }
}
