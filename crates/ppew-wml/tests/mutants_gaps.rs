//! 編集操作と読み込みの境目の確認（WR-M5-1m: mutants の漏れ直し）。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::clipboard::Clip;
use ppew_wml::docx::{LoadError, load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, EditError, Editor, PASTE_MAX_CHARS, Pos};
use ppew_wml::find_replace::{FindOptions, Match};
use ppew_wml::formats::load_markdown_bytes;
use ppew_wml::image_edit::{IMAGE_MAX_BYTES, IMAGE_MAX_EMU};
use ppew_wml::model::*;
use ppew_wml::numbering::labels;
use ppew_wml::save::save_edited;
use ppew_wml::save_text::markdown_losses;

fn p(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

fn run(t: &str) -> Run {
    Run {
        text: t.into(),
        ..Default::default()
    }
}

fn para(runs: Vec<Run>) -> Paragraph {
    Paragraph {
        runs: runs.into(),
        ..Default::default()
    }
}

fn editor(body: Vec<Paragraph>) -> Editor {
    let mut d = Document::new_blank();
    d.body = body.into_iter().map(Block::Paragraph).collect();
    Editor::new(d)
}

fn para_at(e: &Editor, i: usize) -> &Paragraph {
    let Block::Paragraph(p) = &e.document().body[i] else {
        panic!()
    };
    p
}

fn text(e: &Editor, i: usize) -> String {
    para_at(e, i).runs.iter().map(|r| r.text.as_str()).collect()
}

#[test]
fn paste_accepts_exactly_the_limit() {
    let long = "a".repeat(PASTE_MAX_CHARS);
    let mut e = editor(vec![para(vec![])]);
    let clip = Clip {
        paras: vec![para(vec![run(&long)])],
        ..Default::default()
    };
    assert_eq!(e.paste(p(0, 0), &clip), Ok(()));
    let mut e = editor(vec![para(vec![])]);
    assert_eq!(e.paste_text(p(0, 0), &long), Ok(()));
}

#[test]
fn paste_text_takes_the_format_before_the_caret() {
    let mut a = run("a");
    a.italic = true;
    a.underline = true;
    a.strike = true;
    a.vert_align = Some(VertAlign::Superscript);
    let mut b = run("b");
    b.bold = true;
    let mut c = run("c");
    c.italic = true;
    let mut target = para(vec![a.clone(), b, c]);
    target.style_id = Some("S".into());
    target.numbering = Some(NumRef {
        num_id: 1,
        level: 0,
    });
    target.props.align = Some(Align::Center);

    let pasted = |at: usize, t: &str| {
        let mut e = editor(vec![target.clone()]);
        e.paste_text(p(0, at), t).unwrap();
        e
    };
    let find = |e: &Editor| {
        para_at(e, 0)
            .runs
            .iter()
            .find(|r| r.text.contains('X'))
            .cloned()
            .unwrap()
    };
    // 先頭は直前の文字が無いので素の書式
    let x = find(&pasted(0, "X"));
    assert!(!x.italic && !x.underline);
    let x = find(&pasted(1, "X"));
    assert!(x.italic && x.underline && x.strike);
    assert_eq!(x.vert_align, Some(VertAlign::Superscript));
    let x = find(&pasted(2, "X"));
    assert!(x.bold && !x.italic);

    let e = pasted(3, "x\ny");
    let q = para_at(&e, 1);
    assert_eq!(q.style_id, target.style_id);
    assert_eq!(q.numbering, target.numbering);
    assert_eq!(q.props, target.props);
}

#[test]
fn typing_goes_into_the_run_at_the_caret() {
    let mut e = editor(vec![para(vec![run("ab"), run("cd")])]);
    e.apply(Edit::InsertText {
        pos: p(0, 3),
        text: "X".into(),
    })
    .unwrap();
    let got: Vec<&str> = para_at(&e, 0)
        .runs
        .iter()
        .map(|r| r.text.as_str())
        .collect();
    assert_eq!(got, ["ab", "cXd"]);
}

#[test]
fn editor_history_and_accessors() {
    assert_eq!(
        EditError::TooLarge.to_string(),
        "大きすぎて貼り付けられません"
    );
    let mut e = editor(vec![para(vec![run("a")])]);
    assert!(!e.can_undo() && !e.can_redo());
    e.paste_text(p(0, 0), "b").unwrap();
    assert!(e.can_undo() && !e.can_redo());
    e.undo();
    assert!(e.can_redo());
    e.redo();
    let hf = vec![HeaderFooter {
        kind: HeaderFooterKind::Header,
        scope: HeaderFooterScope::Default,
        blocks: vec![],
        wrapped: vec![],
        source: Source::default(),
    }];
    e.edit_headers_footers(hf.clone()).unwrap();
    assert_eq!(e.document().headers_footers, hf);
    assert_eq!(e.into_document().headers_footers, hf);
}

#[test]
fn delete_within_and_across_paragraphs() {
    let mut a = para(vec![run("abc")]);
    a.fields.push(Field {
        instr: "PAGE".into(),
        cached: "1".into(),
    });
    let mut e = editor(vec![a]);
    e.apply(Edit::DeleteRange {
        from: p(0, 0),
        to: p(0, 1),
    })
    .unwrap();
    assert_eq!(para_at(&e, 0).fields.len(), 1);

    // 消した範囲にあったランの画像は引き継がない
    let mut b = para(vec![run("x"), run("y")]);
    b.images = vec![0];
    b.runs[1].source.index = 1;
    let mut d = Document::new_blank();
    d.body = vec![Block::Paragraph(para(vec![run("ab")])), Block::Paragraph(b)];
    d.images = vec![Image {
        crop: [0; 4],
        rel_id: None,
        wrap: Wrap::Inline,
        size: None,
        offset: None,
        part: None,
        placement: ImagePlacement::Inline,
        source: Source::default(),
    }];
    let mut e = Editor::new(d);
    e.apply(Edit::DeleteRange {
        from: p(0, 1),
        to: p(1, 1),
    })
    .unwrap();
    assert!(para_at(&e, 0).images.is_empty());
}

#[test]
fn find_checks_bold_and_italic() {
    let mut i = run("a");
    i.italic = true;
    let mut b = run("a");
    b.bold = true;
    let e = editor(vec![para(vec![i, b])]);
    let hits = |bold, italic| {
        let o = FindOptions {
            bold,
            italic,
            ..Default::default()
        };
        e.find_all("a", &o)
            .unwrap()
            .iter()
            .map(|m| m.from.offset)
            .collect::<Vec<_>>()
    };
    assert_eq!(hits(Some(true), None), [1]);
    assert_eq!(hits(None, Some(true)), [0]);
}

#[test]
fn replace_checks_the_match_range() {
    for tracked in [false, true] {
        let replace = |a: usize, b: usize| {
            let mut e = editor(vec![para(vec![run("abc")])]);
            if tracked {
                e.set_tracking("A", "d");
            }
            let m = Match {
                cell: None,
                from: p(0, a),
                to: p(0, b),
            };
            e.replace_match(m, "z")
        };
        assert_eq!(replace(2, 3), Ok(()), "{tracked}");
        assert_eq!(replace(1, 1), Ok(()), "{tracked}");
        assert_eq!(replace(0, 5), Err(EditError::OutOfRange), "{tracked}");
        assert_eq!(replace(2, 1), Err(EditError::OutOfRange), "{tracked}");
    }
    let mut e = editor(vec![para(vec![run("a")])]);
    let m = Match {
        cell: None,
        from: p(0, 0),
        to: p(0, 1),
    };
    assert_eq!(e.replace_match(m, &"b".repeat(PASTE_MAX_CHARS)), Ok(()));

    let mut e = editor(vec![para(vec![run("a")]), para(vec![run("a")])]);
    e.replace_all("a", "b", &FindOptions::default()).unwrap();
    assert_eq!(e.document().body.len(), 2);
    assert_eq!((text(&e, 0), text(&e, 1)), ("b".into(), "b".into()));
}

#[test]
fn image_limits() {
    assert_eq!(IMAGE_MAX_BYTES, 52_428_800);
    assert_eq!(IMAGE_MAX_EMU, 91_440_000);
    let mut e = editor(vec![para(vec![])]);
    let bytes = vec![0; IMAGE_MAX_BYTES];
    assert_eq!(e.insert_image(p(0, 0), "png", bytes, 1, 1), Ok(()));
}

#[test]
fn styles_inherit_from_the_named_base() {
    let style = |id: &str, based_on: Option<&str>, bold| Style {
        id: id.into(),
        based_on: based_on.map(Into::into),
        bold,
        is_paragraph: true,
        ..Default::default()
    };
    let mut d = Document::new_blank();
    d.styles = vec![
        style("other", None, Some(false)),
        style("base", None, Some(true)),
        style("child", Some("base"), None),
    ];
    assert_eq!(d.resolve_style(Some("child")).unwrap().bold, Some(true));
}

#[test]
fn list_numbers_and_ranges() {
    let mut a = para(vec![]);
    a.numbering = Some(NumRef {
        num_id: 1,
        level: 0,
    });
    let mut e = editor(vec![a, para(vec![])]);
    let mut n = e.document().numbering.clone();
    n.abstracts = vec![AbstractNum {
        id: 0,
        levels: vec![NumLevel {
            level: 0,
            start: 1,
            fmt: "decimalZero".into(),
            text: "%1.".into(),
        }],
    }];
    n.nums = vec![Num {
        id: 1,
        abstract_id: 0,
    }];
    e.set_numbering(n);
    assert_eq!(labels(e.document())[0].as_deref(), Some("01."));
    assert_eq!(e.start_list(1, 0, false), Err(EditError::OutOfRange));
}

#[test]
fn markdown_default_styles_and_structure() {
    let load = |s: &str| load_markdown_bytes(s.as_bytes()).unwrap();
    let d = load("# h\n").doc;
    let h = d.styles.iter().find(|s| s.id == "Heading1").unwrap();
    assert_eq!(
        (h.name.as_str(), h.bold, h.is_paragraph),
        ("heading 1", Some(true), true)
    );
    // 書き方の違いだけのものは上書きできる
    for src in ["```\na\n```\n", "a_b c*\n"] {
        assert!(!load(src).replaced, "{src:?}");
    }
    // 文字の無い段落・項目も残る
    assert_eq!(load("[](u)\n").doc.body.len(), 1);
    assert_eq!(load("- a\n-\n- b\n").doc.body.len(), 3);
    let d = load("| a | b |\n| - | - |\n| 1 | |\n| 2 | 3 |\n").doc;
    let Block::Table(t) = &d.body[0] else {
        panic!()
    };
    let cells: Vec<Vec<String>> = t
        .rows
        .iter()
        .map(|r| {
            r.cells
                .iter()
                .map(|c| {
                    c.iter()
                        .flat_map(|b| match b {
                            Block::Paragraph(p) => p.runs.clone(),
                            _ => vec![].into(),
                        })
                        .map(|r| r.text)
                        .collect()
                })
                .collect()
        })
        .collect();
    assert_eq!(cells, [["a", "b"], ["1", ""], ["2", "3"]]);
}

#[test]
fn docx_properties_are_read() {
    let body = "<w:p><w:pPr><w:keepLines/><w:spacing w:line=\"200\" w:lineRule=\"atLeast\"/></w:pPr>\
        <w:r><w:rPr><w:vertAlign w:val=\"superscript\"/><w:color w:val=\"zzzzzz\"/></w:rPr><w:t>&gt;&quot;&apos;</w:t></w:r>\
        <w:r><w:rPr><w:color w:val=\"ab\"/></w:rPr><w:t>s</w:t></w:r></w:p>\
        <w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>\
        <w:p><w:commentRangeStart w:id=\"0\"/><w:r><w:t>c</w:t></w:r><w:commentRangeEnd w:id=\"0\"/></w:p>";
    let comments = "<w:comments xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\"><w:comment w:id=\"0\"><w:p w14:paraId=\"1\"/></w:comment></w:comments>";
    let rels = "<Relationship Id=\"rId9\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"comments.xml\"/>";
    let types = "<Override PartName=\"/word/comments.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml\"/>";
    let d = load_docx_bytes(mini_docx(
        body,
        &[("word/comments.xml", comments)],
        rels,
        types,
    ))
    .unwrap();
    let Block::Paragraph(q) = &d.body[0] else {
        panic!()
    };
    assert!(q.props.keep_lines == Some(true));
    assert_eq!(q.props.line, Some((200, LineRule::AtLeast)));
    assert_eq!(q.runs[0].vert_align, Some(VertAlign::Superscript));
    assert_eq!(q.runs[0].text, ">\"'");
    assert!(q.runs.iter().all(|r| r.color.is_none()));
    assert!(!d.even_odd_headers);
    let c = &d.comments[0];
    assert!(c.range.is_some() && !c.resolved);
}

#[test]
fn section_break_and_header_scope_are_read() {
    let kinds = [
        ("evenPage", SectionBreak::EvenPage),
        ("oddPage", SectionBreak::OddPage),
        ("nextColumn", SectionBreak::NextColumn),
    ];
    for (val, want) in kinds {
        let body = format!(
            "<w:p><w:pPr><w:sectPr><w:headerReference w:type=\"even\" r:id=\"rId9\"/><w:type w:val=\"{val}\"/></w:sectPr></w:pPr></w:p>"
        );
        let d = load_docx_bytes(mini_docx(&body, &[], "", "")).unwrap();
        assert_eq!(d.sections[0].break_kind, want);
        assert_eq!(
            d.sections[0].header_footer_refs[0].scope,
            HeaderFooterScope::Even
        );
    }
}

#[test]
fn main_part_is_taken_from_the_office_document_relationship() {
    let with_rels = |rels: &str| {
        let parts = read_parts(&mini_docx("<w:p/>", &[], "", ""));
        let mut z = Vec::new();
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut z));
        for (n, c) in &parts {
            w.start_file(n.as_str(), zip::write::SimpleFileOptions::default())
                .unwrap();
            let body = if n == "_rels/.rels" {
                rels.as_bytes()
            } else {
                c
            };
            std::io::Write::write_all(&mut w, body).unwrap();
        }
        w.finish().unwrap();
        load_docx_bytes(z)
    };
    let ty = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
    // Relationship でない要素は見ない
    let other = format!(
        "<Relationships><x Type=\"{ty}\" Target=\"nope.xml\"/><Relationship Type=\"{ty}\" Target=\"word/document.xml\"/></Relationships>"
    );
    assert!(with_rels(&other).is_ok());
    assert!(matches!(
        with_rels("<Relationships/>"),
        Err(LoadError::NoMainPart)
    ));
}

#[test]
fn odd_even_headers_are_off_without_the_setting() {
    let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let settings = format!("<w:settings xmlns:w=\"{ns}\"/>");
    let rels = "<Relationship Id=\"rId8\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings\" Target=\"settings.xml\"/>";
    let d = load_docx_bytes(mini_docx(
        "<w:p/>",
        &[("word/settings.xml", &settings)],
        rels,
        "",
    ))
    .unwrap();
    assert!(!d.even_odd_headers);
}

#[test]
fn paragraph_change_is_rejectable_only_for_alignment() {
    let old_format = |old_ppr: &str| {
        let body = format!(
            "<w:p><w:pPr><w:jc w:val=\"center\"/><w:pPrChange w:id=\"1\" w:author=\"A\"><w:pPr>{old_ppr}</w:pPr></w:pPrChange></w:pPr></w:p>"
        );
        let d = load_docx_bytes(mini_docx(&body, &[], "", "")).unwrap();
        let Block::Paragraph(q) = &d.body[0] else {
            panic!()
        };
        q.revisions[0].old_format
    };
    assert!(old_format("<w:jc w:val=\"right\"/>").is_some());
    assert!(old_format("<w:pStyle w:val=\"A\"/>").is_none());
    assert!(old_format("<w:keepNext/>").is_none());
    assert!(old_format("<w:numPr><w:numId w:val=\"1\"/></w:numPr>").is_none());
}

#[test]
fn split_and_type_after_the_first_run() {
    let mut i = run("ab");
    i.italic = true;
    let mut e = editor(vec![para(vec![i, run("cd")])]);
    e.apply(Edit::SetRunFormat {
        from: p(0, 3),
        to: p(0, 4),
        bold: Some(true),
        italic: None,
    })
    .unwrap();
    let parts = |e: &Editor| {
        para_at(e, 0)
            .runs
            .iter()
            .map(|r| r.text.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(parts(&e), ["ab", "c", "d"]);

    let mut field = run("12");
    field.new_field = Some(PageField::Page);
    let mut e = editor(vec![para(vec![run("a"), field, run("b")])]);
    e.apply(Edit::InsertText {
        pos: p(0, 3),
        text: "X".into(),
    })
    .unwrap();
    assert_eq!(parts(&e), ["a", "12", "Xb"]);
}

#[test]
fn field_runs_are_listed_as_lost_in_markdown() {
    let mut field = run("1");
    field.new_field = Some(PageField::Page);
    let e = editor(vec![para(vec![field])]);
    let lost = markdown_losses(e.document());
    assert_eq!(lost, ["フィールド（ページ番号・目次など）"]);
}

#[test]
fn tracked_alignment_records_the_old_properties() {
    let save = |f: &dyn Fn(&mut Editor)| {
        let body = "<w:p><w:pPr><w:pStyle w:val=\"A\"/></w:pPr><w:r><w:t>ab</w:t></w:r></w:p>";
        let pkg = open_package_bytes(mini_docx(body, &[], "", ""), &Limits::default()).unwrap();
        let mut e = Editor::new(load_package(&pkg).unwrap());
        e.set_tracking("A", "d");
        f(&mut e);
        part_text(&save_edited(&pkg, &e).unwrap(), "word/document.xml")
    };
    let align = |e: &mut Editor, align| {
        e.apply(Edit::SetAlign {
            from: p(0, 0),
            to: p(0, 1),
            align,
        })
        .unwrap();
    };
    let x = save(&|e| align(e, Some(Align::Center)));
    let old = x.split("<w:pPrChange").nth(1).unwrap();
    assert!(old.contains("<w:pStyle w:val=\"A\"/>"), "{x}");
    // 揃えが同じ・文字の書式だけなら段落の印は付かない
    let x = save(&|e| align(e, None));
    assert!(!x.contains("pPrChange"), "{x}");
    let x = save(&|e| {
        e.apply(Edit::SetRunFormat {
            from: p(0, 0),
            to: p(0, 1),
            bold: Some(true),
            italic: None,
        })
        .unwrap();
    });
    assert!(!x.contains("pPrChange"), "{x}");
}
