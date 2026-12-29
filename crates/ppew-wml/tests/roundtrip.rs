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

mod parts {
    use ppew_core::package::{Limits, Package, open_package_bytes};
    use ppew_wml::docx::load_package;
    use ppew_wml::edit::{Edit, Editor, Pos};
    use ppew_wml::model::*;
    use ppew_wml::save::save_edited;

    fn open(name: &str) -> Package {
        let bytes = std::fs::read(format!(
            "{}/../../tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        open_package_bytes(bytes, &Limits::default()).unwrap()
    }

    fn reopen(out: Vec<u8>) -> (Package, Document) {
        let p = open_package_bytes(out, &Limits::default()).unwrap();
        let d = load_package(&p).unwrap();
        (p, d)
    }

    fn para(t: &str) -> Block {
        Block::Paragraph(Paragraph {
            runs: vec![Run {
                text: t.into(),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        })
    }

    fn cell_text(b: &Block, row: usize, cell: usize) -> String {
        let Block::Table(t) = b else { panic!() };
        t.rows[row].cells[cell]
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => {
                    Some(p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn edited_table_cell_keeps_table_properties() {
        let pkg = open("writer_basic.docx");
        let mut ed = Editor::new(load_package(&pkg).unwrap());
        let at = ed
            .document()
            .body
            .iter()
            .position(|b| matches!(b, Block::Table(_)))
            .unwrap();
        let mut t = ed.document().body[at].clone();
        let Block::Table(tt) = &mut t else { panic!() };
        let cell = tt.rows[1].cells[0]
            .iter_mut()
            .find_map(|b| match b {
                Block::Paragraph(p) => Some(p),
                _ => None,
            })
            .unwrap();
        cell.runs = vec![Run {
            text: "書き換え&".into(),
            source: cell
                .runs
                .first()
                .map(|r| r.source.clone())
                .unwrap_or_default(),
            ..Default::default()
        }]
        .into();
        ed.apply(Edit::Replace {
            at,
            remove: 1,
            with: vec![t],
        })
        .unwrap();
        let (b, back) = reopen(save_edited(&pkg, &ed).unwrap());
        assert_eq!(cell_text(&back.body[at], 1, 0), "書き換え&");
        assert_eq!(
            cell_text(&back.body[at], 1, 1),
            cell_text(&ed.document().body[at], 1, 1)
        );
        let (x, y) = (
            String::from_utf8(
                open("writer_basic.docx")
                    .read_part("/word/document.xml")
                    .unwrap(),
            )
            .unwrap(),
            String::from_utf8(b.read_part("/word/document.xml").unwrap()).unwrap(),
        );
        let head =
            |s: &str| s[s.find("<w:tbl>").unwrap()..s.find("</w:tblGrid>").unwrap()].to_string();
        assert_eq!(head(&x), head(&y));
    }

    #[test]
    fn new_table_and_image_are_saved_with_parts() {
        let pkg = open("writer_basic.docx");
        let mut ed = Editor::new(load_package(&pkg).unwrap());
        let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
        let table = Block::Table(Table {
            rows: vec![
                TableRow {
                    is_header: true,
                    cells: vec![vec![para("見出し")], vec![para("b")]],
                    ..Default::default()
                },
                TableRow {
                    cells: vec![vec![], vec![para("2行目")]],
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        let img = Block::Paragraph(Paragraph {
            runs: vec![Run {
                new_image: Some(NewImage {
                    id: 7,
                    ext: "png".into(),
                    bytes: png.clone(),
                    cx: 914400,
                    cy: 457200,
                    ..Default::default()
                }),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        });
        ed.apply(Edit::Replace {
            at: 0,
            remove: 0,
            with: vec![table, img],
        })
        .unwrap();
        let (b, back) = reopen(save_edited(&pkg, &ed).unwrap());
        assert_eq!(cell_text(&back.body[0], 0, 0), "見出し");
        assert_eq!(cell_text(&back.body[0], 1, 1), "2行目");
        let Block::Table(t) = &back.body[0] else {
            panic!()
        };
        assert!(t.rows[0].is_header && !t.rows[1].is_header);
        assert_eq!(back.images.len(), 1);
        assert_eq!(back.images[0].size, Some((914400, 457200)));
        let part = back.images[0].part.clone().unwrap();
        assert_eq!(b.read_part(&part).unwrap(), png);
        let ct = String::from_utf8(b.read_part("/[Content_Types].xml").unwrap()).unwrap();
        assert!(ct.contains("Extension=\"png\""));
        // 元からある部品は変わらない
        let a = open("writer_basic.docx");
        assert_eq!(
            a.read_part("/word/styles.xml").unwrap(),
            b.read_part("/word/styles.xml").unwrap()
        );
    }

    #[test]
    fn unknown_image_format_is_refused() {
        let pkg = open("writer_basic.docx");
        let mut ed = Editor::new(load_package(&pkg).unwrap());
        let img = Block::Paragraph(Paragraph {
            runs: vec![Run {
                new_image: Some(NewImage {
                    id: 1,
                    ext: "../x".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        });
        ed.apply(Edit::Replace {
            at: 0,
            remove: 0,
            with: vec![img],
        })
        .unwrap();
        assert!(save_edited(&pkg, &ed).is_err());
    }

    #[test]
    fn section_page_setup_is_patched_in_place() {
        let pkg = open("writer_poc.docx");
        let mut ed = Editor::new(load_package(&pkg).unwrap());
        let mut secs = ed.document().sections.clone();
        secs[0].page_size = Some((16838, 11906));
        secs[0].landscape = true;
        secs[0].margins = Some([100, 200, 300, 400]);
        secs[0].columns = 2;
        secs[0].column_space = 360;
        secs[0].title_pg = true;
        ed.set_sections(secs.clone());
        let (b, back) = reopen(save_edited(&pkg, &ed).unwrap());
        let s = &back.sections[0];
        assert_eq!(s.page_size, Some((16838, 11906)));
        assert!(s.landscape && s.title_pg);
        assert_eq!(s.margins, Some([100, 200, 300, 400]));
        assert_eq!((s.columns, s.column_space), (2, 360));
        // pgMar の header・footer・gutter は残る
        let x = String::from_utf8(b.read_part("/word/document.xml").unwrap()).unwrap();
        assert!(x.contains("w:header=\"720\""));
        // 節の数を変える保存は断る
        secs.push(secs[0].clone());
        ed.set_sections(secs);
        assert!(save_edited(&pkg, &ed).is_err());
    }

    #[test]
    fn new_header_gets_part_rel_and_reference() {
        let pkg = open("writer_basic.docx");
        let mut ed = Editor::new(load_package(&pkg).unwrap());
        let part = "/word/header_ppew1.xml".to_string();
        let mut secs = ed.document().sections.clone();
        secs[0].header_footer_refs.push(HeaderFooterRef {
            kind: HeaderFooterKind::Header,
            scope: HeaderFooterScope::Default,
            rel_id: "rIdPpewH1".into(),
            part: Some(part.clone()),
        });
        ed.set_sections(secs);
        ed.set_headers_footers(vec![HeaderFooter {
            kind: HeaderFooterKind::Header,
            scope: HeaderFooterScope::Default,
            blocks: vec![para("ヘッダー&本文")],
            wrapped: vec![],
            source: Source {
                part: part.clone(),
                index: 0,
            },
        }]);
        let (_, back) = reopen(save_edited(&pkg, &ed).unwrap());
        assert_eq!(back.headers_footers.len(), 1);
        let Block::Paragraph(p) = &back.headers_footers[0].blocks[0] else {
            panic!()
        };
        assert_eq!(p.runs[0].text, "ヘッダー&本文");
        assert_eq!(
            back.sections[0].header_footer_refs[0].part.as_deref(),
            Some(part.as_str())
        );
    }

    /// 最初の段落の末尾に脚注 `id` の参照を足す。
    fn refer(ed: &mut Editor, id: i32) {
        let is_para = |b: &Block| matches!(b, Block::Paragraph(_));
        let block = ed.document().body.iter().position(is_para).unwrap();
        let Block::Paragraph(mut p) = ed.document().body[block].clone() else {
            panic!()
        };
        p.runs.push(Run {
            note_ref: Some(NoteRef { id, endnote: false }),
            ..Default::default()
        });
        ed.apply(Edit::Replace {
            at: block,
            remove: 1,
            with: vec![Block::Paragraph(p)],
        })
        .unwrap();
    }

    #[test]
    fn footnotes_edited_and_added_without_part() {
        let pkg = open("writer_poc.docx");
        let mut ed = Editor::new(load_package(&pkg).unwrap());
        let mut notes = ed.document().footnotes.clone();
        notes[0].blocks = vec![para("直した脚注")];
        notes[0].blocks.iter_mut().for_each(|b| {
            if let Block::Paragraph(p) = b {
                p.runs[0].source = Source::default()
            }
        });
        notes.push(Footnote {
            id: 9,
            endnote: false,
            blocks: vec![para("新しい脚注")],
            source: Source::default(),
        });
        ed.set_footnotes(notes);
        refer(&mut ed, 9);
        let (_, back) = reopen(save_edited(&pkg, &ed).unwrap());
        let texts: Vec<_> = back
            .footnotes
            .iter()
            .map(|n| match &n.blocks[0] {
                Block::Paragraph(p) => (
                    n.id,
                    p.runs.iter().map(|r| r.text.as_str()).collect::<String>(),
                ),
                _ => panic!(),
            })
            .collect();
        // 新しい参照は元の参照より前なので、id は参照の順に付け直る
        assert_eq!(texts, [(9, "直した脚注".into()), (2, "新しい脚注".into())]);

        // 脚注の部品が無かった文書への追加（区切り線つきで新しく作る）
        let pkg = open("writer_basic.docx");
        let mut ed = Editor::new(load_package(&pkg).unwrap());
        ed.set_footnotes(vec![Footnote {
            id: 1,
            endnote: false,
            blocks: vec![para("脚注")],
            source: Source::default(),
        }]);
        refer(&mut ed, 1);
        let (b, back) = reopen(save_edited(&pkg, &ed).unwrap());
        assert_eq!(back.footnotes.len(), 1);
        assert!(b.contains("/word/footnotes.xml"));
    }

    #[test]
    fn set_note_text_saves_the_existing_note() {
        let pkg = open("writer_poc.docx");
        let mut ed = Editor::new(load_package(&pkg).unwrap());
        ed.set_note_text(2, false, "書き換えた脚注").unwrap();
        let (_, back) = reopen(save_edited(&pkg, &ed).unwrap());
        let n = back.footnotes.iter().find(|n| n.id == 2).unwrap();
        let Block::Paragraph(p) = &n.blocks[0] else {
            panic!()
        };
        assert_eq!(
            p.runs.iter().map(|r| r.text.as_str()).collect::<String>(),
            "書き換えた脚注"
        );
    }

    #[test]
    fn annotations_survive_edits_or_the_save_is_refused() {
        let pkg = open("writer_poc.docx");
        let before = String::from_utf8(pkg.read_part("/word/document.xml").unwrap()).unwrap();
        let pos = |block, offset| Pos { block, offset };
        // 変更履歴・コメントの段落の先頭に文字を足す（ランの数は同じ）
        for block in [2usize, 3] {
            let mut ed = Editor::new(load_package(&pkg).unwrap());
            ed.apply(Edit::InsertText {
                pos: pos(block, 0),
                text: "追加".into(),
            })
            .unwrap();
            let out = save_edited(&pkg, &ed).unwrap();
            let x = String::from_utf8(
                open_package_bytes(out, &Limits::default())
                    .unwrap()
                    .read_part("/word/document.xml")
                    .unwrap(),
            )
            .unwrap();
            for tag in [
                "<w:ins ",
                "<w:del ",
                "w:commentRangeStart",
                "w:commentReference",
            ] {
                assert_eq!(x.matches(tag).count(), before.matches(tag).count(), "{tag}");
            }
            assert!(x.contains("追加"));
        }
        // ランを分ける編集でも、注記は元の数のまま残る
        let mut ed = Editor::new(load_package(&pkg).unwrap());
        ed.apply(Edit::SetRunFormat {
            from: pos(2, 1),
            to: pos(2, 2),
            bold: Some(true),
            italic: None,
        })
        .unwrap();
        let (_, back) = reopen(save_edited(&pkg, &ed).unwrap());
        let marks = |d: &Document| {
            let Block::Paragraph(p) = &d.body[2] else {
                panic!()
            };
            let m = p.revisions.iter();
            m.map(|m| (m.id, m.kind, m.start, m.end, m.text.clone()))
                .collect::<Vec<_>>()
        };
        assert!(!marks(&back).is_empty());
        assert_eq!(marks(&back), marks(ed.document()));
    }
}
