//! WR-M1-7m: コメント・ヘッダーフッター・脚注・画像の保存で、書き換える所と残す所を固定する。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::package::{Limits, Package, open_package_bytes};
use ppew_ooxml::SaveError;
use ppew_wml::comments::anchor_text;
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::save::{save_edited, save_new};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";

fn p(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

fn open(bytes: Vec<u8>) -> (Package, Editor) {
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let e = Editor::new(load_package(&pkg).unwrap());
    (pkg, e)
}

fn save(pkg: &Package, e: &Editor) -> Vec<u8> {
    let out = save_edited(pkg, e).unwrap();
    assert_wellformed_docx(&out);
    out
}

fn refused(pkg: &Package, e: &Editor, want: &str) {
    match save_edited(pkg, e) {
        Err(SaveError::Unsupported(m)) => assert!(m.contains(want), "{m}"),
        other => panic!("{want}: {:?}", other.map(|_| ())),
    }
}

fn rel(id: &str, ty: &str, target: &str) -> String {
    format!("<Relationship Id=\"{id}\" Type=\"{R}/{ty}\" Target=\"{target}\"/>")
}

fn over(part: &str, ty: &str) -> String {
    format!("<Override PartName=\"/word/{part}\" ContentType=\"{CT}.{ty}+xml\"/>")
}

fn run_xml(t: &str) -> String {
    format!("<w:r><w:t>{t}</w:t></w:r>")
}

// ---- コメント ----

const W14: &str = "xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\"";
const W15: &str = "xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\"";
const EXT_TY: &str = "http://schemas.microsoft.com/office/2011/relationships/commentsExtended";

/// コメント 3 と 5（と commentsExtended）のある文書。外部の紛らわしい関係を先に置く。
fn two_comments(para_id: [&str; 2], ext: bool) -> Vec<u8> {
    let c = |id: u32, pid: &str| {
        format!(
            "<w:comment w:id=\"{id}\" w:author=\"A\" w:date=\"d\" w:initials=\"A\"><w:p w14:paraId=\"{pid}\">{}</w:p></w:comment>",
            run_xml("q")
        )
    };
    let comments = format!(
        "<w:comments {NS} {W14}>{}{}</w:comments>",
        c(3, para_id[0]),
        c(5, para_id[1])
    );
    let ex: String = para_id
        .iter()
        .map(|i| format!("<w15:commentEx w15:paraId=\"{i}\" w15:done=\"0\"/>"))
        .collect();
    let ex = format!("<w15:commentsEx {W15}>{ex}</w15:commentsEx>");
    let mark = |id: u32, t: &str| {
        format!(
            "<w:commentRangeStart w:id=\"{id}\"/>{}<w:commentRangeEnd w:id=\"{id}\"/><w:r><w:commentReference w:id=\"{id}\"/></w:r>",
            run_xml(t)
        )
    };
    let body = format!(
        "<w:p><w:bookmarkStart w:id=\"5\" w:name=\"b\"/>{}{}<w:bookmarkEnd w:id=\"5\"/></w:p>",
        mark(3, "one"),
        mark(5, "two")
    );
    let mut rels = rel("rId9", "comments", "comments.xml");
    let mut parts = vec![("word/comments.xml", comments.as_str())];
    let mut overrides = over("comments.xml", "comments");
    if ext {
        rels.push_str(&format!(
            "<Relationship Id=\"rIdX\" Type=\"{EXT_TY}\" Target=\"https://example.com/x\" TargetMode=\"External\"/><Relationship Id=\"rId10\" Type=\"{EXT_TY}\" Target=\"commentsExtended.xml\"/>"
        ));
        parts.push(("word/commentsExtended.xml", ex.as_str()));
        overrides.push_str(&over("commentsExtended.xml", "commentsExtended"));
    }
    mini_docx(&body, &parts, &rels, &overrides)
}

#[test]
fn comment_delete_removes_only_its_own_marks() {
    let (pkg, mut e) = open(two_comments(["0000000A", "0000000B"], true));
    e.delete_comment(5).unwrap();
    let out = save(&pkg, &e);
    let x = part_text(&out, "word/document.xml");
    for keep in [
        "<w:bookmarkStart w:id=\"5\" w:name=\"b\"/>",
        "<w:bookmarkEnd w:id=\"5\"/>",
        "<w:commentRangeStart w:id=\"3\"/>",
        "<w:commentRangeEnd w:id=\"3\"/>",
        "<w:commentReference w:id=\"3\"/>",
        "<w:t>one</w:t>",
        "<w:t>two</w:t>",
    ] {
        assert!(x.contains(keep), "{keep}: {x}");
    }
    for gone in [
        "commentRangeStart w:id=\"5\"",
        "commentRangeEnd w:id=\"5\"",
        "commentReference w:id=\"5\"",
    ] {
        assert!(!x.contains(gone), "{gone}: {x}");
    }
    let ex = part_text(&out, "word/commentsExtended.xml");
    assert!(ex.contains("0000000A") && !ex.contains("0000000B"), "{ex}");
    assert!(!part_text(&out, "word/comments.xml").contains("w:id=\"5\""));
}

#[test]
fn comment_resolve_and_add_touch_only_their_ex_entries() {
    let (pkg, mut e) = open(two_comments(["0000000A", "0000000B"], true));
    e.set_comment_resolved(5, true).unwrap();
    e.add_comment(p(0, 1), p(0, 2), "B", "d", "new").unwrap();
    let out = save(&pkg, &e);
    let ex = part_text(&out, "word/commentsExtended.xml");
    assert!(
        ex.contains("<w15:commentEx w15:paraId=\"0000000A\" w15:done=\"0\"/><w15:commentEx w15:paraId=\"0000000B\" w15:done=\"1\"/><w15:commentEx w15:paraId=\"10000006\" w15:done=\"0\"/></w15:commentsEx>"),
        "{ex}"
    );
    let back = load_docx_bytes(out).unwrap();
    let got: Vec<(i32, bool)> = back.comments.iter().map(|c| (c.id, c.resolved)).collect();
    assert_eq!(got, [(3, false), (5, true), (6, false)]);
}

#[test]
fn comment_save_after_typing_before_it() {
    let (pkg, mut e) = open(two_comments(["0000000A", "0000000B"], true));
    e.apply(Edit::InsertText {
        pos: p(0, 0),
        text: "zz".into(),
    })
    .unwrap();
    e.add_comment(p(0, 0), p(0, 1), "B", "d", "new").unwrap();
    let back = load_docx_bytes(save(&pkg, &e)).unwrap();
    assert_eq!(back.comments.len(), 3);
    assert_eq!(anchor_text(&back, 5).unwrap(), "two");
}

#[test]
fn comment_resolve_without_extension_part_creates_it() {
    let (pkg, mut e) = open(two_comments(["0000000A", "0000000B"], false));
    e.set_comment_resolved(3, true).unwrap();
    let out = save(&pkg, &e);
    let ex = part_text(&out, "word/commentsExtended.xml");
    assert!(
        ex.contains("w15:paraId=\"0000000A\" w15:done=\"1\""),
        "{ex}"
    );
}

#[test]
fn comment_extension_part_only_when_needed() {
    let body = format!("<w:p>{}</w:p>", run_xml("hello"));
    let (pkg, mut e) = open(mini_docx(&body, &[], "", ""));
    let a = e.add_comment(p(0, 0), p(0, 2), "A", "d", "c").unwrap();
    let out = save(&pkg, &e);
    assert_eq!(part_text(&out, "word/commentsExtended.xml"), "");
    e.reply_comment(a, "B", "d", "r").unwrap();
    let out = save(&pkg, &e);
    assert!(part_text(&out, "word/commentsExtended.xml").contains("paraIdParent"));
}

#[test]
fn comment_part_that_is_an_empty_element_is_opened() {
    let comments = format!("<w:comments {NS} />");
    let body = format!("<w:p>{}</w:p>", run_xml("hello"));
    let (pkg, mut e) = open(mini_docx(
        &body,
        &[("word/comments.xml", &comments)],
        &rel("rId9", "comments", "comments.xml"),
        &over("comments.xml", "comments"),
    ));
    e.add_comment(p(0, 0), p(0, 2), "A", "d", "c").unwrap();
    let out = save(&pkg, &e);
    let x = part_text(&out, "word/comments.xml");
    assert!(
        x.starts_with(&format!("<w:comments {NS}><w:comment w:id=\"0\"")),
        "{x}"
    );
    assert!(x.ends_with("</w:comment></w:comments>"), "{x}");
    assert_eq!(load_docx_bytes(out).unwrap().comments.len(), 1);
}

#[test]
fn comment_para_id_collision_and_duplicate_ids() {
    // 新しいコメント（id 1）の paraId は 10000001。元にあれば次の番号にする
    let comments = |ids: [u32; 2], pid: &str| {
        let c = |id: u32, pid: &str| {
            format!(
                "<w:comment w:id=\"{id}\" w:author=\"A\"><w:p w14:paraId=\"{pid}\">{}</w:p></w:comment>",
                run_xml("q")
            )
        };
        format!(
            "<w:comments {NS} {W14}>{}{}</w:comments>",
            c(ids[0], pid),
            c(ids[1], "0000000B")
        )
    };
    let body = format!("<w:p>{}</w:p>", run_xml("hello"));
    let doc = |xml: &str| {
        mini_docx(
            &body,
            &[("word/comments.xml", xml)],
            &rel("rId9", "comments", "comments.xml"),
            &over("comments.xml", "comments"),
        )
    };
    let (pkg, mut e) = open(doc(&comments([0, 0], "10000001")));
    e.add_comment(p(0, 0), p(0, 2), "A", "d", "c").unwrap();
    assert_eq!(e.document().comments.last().unwrap().para_id, "10000002");
    save(&pkg, &e);
    // 元の id が重なっていても、足すだけなら保存できる
    let (pkg, mut e) = open(doc(&comments([0, 0], "0000000A")));
    e.add_comment(p(0, 0), p(0, 2), "A", "d", "c").unwrap();
    save(&pkg, &e);
    // 別のファイルの部品（位置の id が違う）には書かない
    let (_, mut e) = open(doc(&comments([0, 1], "0000000A")));
    e.delete_comment(0).unwrap();
    let (other, _) = open(doc(&comments([7, 1], "0000000A")));
    assert!(matches!(save_edited(&other, &e), Err(SaveError::Broken)));
}

#[test]
fn comment_marks_inside_and_at_the_end_of_runs() {
    let body =
        "<w:p><w:r><w:t>ab</w:t></w:r><w:r><w:t>cd</w:t></w:r><w:r><w:t>efgh</w:t></w:r></w:p>";
    let (pkg, mut e) = open(mini_docx(body, &[], "", ""));
    e.add_comment(p(0, 5), p(0, 7), "A", "d", "c").unwrap();
    let back = load_docx_bytes(save(&pkg, &e)).unwrap();
    assert_eq!(anchor_text(&back, 0).unwrap(), "fg");

    // 文字以外を含むランは、端なら分けない
    let body = "<w:p><w:r><w:t>ab</w:t><w:tab/></w:r><w:r><w:t>cd</w:t></w:r></w:p>";
    let (pkg, mut e) = open(mini_docx(body, &[], "", ""));
    e.add_comment(p(0, 0), p(0, 3), "A", "d", "c").unwrap();
    let x = part_text(&save(&pkg, &e), "word/document.xml");
    assert!(x.contains("<w:r><w:t>ab</w:t><w:tab/></w:r>"), "{x}");
    let (pkg, mut e) = open(mini_docx(body, &[], "", ""));
    e.add_comment(p(0, 0), p(0, 1), "A", "d", "c").unwrap();
    let back = load_docx_bytes(save(&pkg, &e)).unwrap();
    assert_eq!(anchor_text(&back, 0).unwrap(), "a");
}

#[test]
fn comment_on_deleted_or_empty_paragraph_stays_outside_the_deletion() {
    let del = "<w:p><w:del w:id=\"1\" w:author=\"A\"><w:r><w:delText>x</w:delText></w:r></w:del><w:r><w:t>ab</w:t></w:r></w:p>";
    for body in [del, "<w:p/>"] {
        let (pkg, mut e) = open(mini_docx(body, &[], "", ""));
        e.add_comment(p(0, 0), p(0, 0), "A", "d", "c").unwrap();
        let out = save(&pkg, &e);
        let x = part_text(&out, "word/document.xml");
        let mark = x.find("<w:commentRangeStart").unwrap();
        assert!(x.find("</w:del>").is_none_or(|d| d < mark), "{x}");
        let back = load_docx_bytes(out).unwrap();
        assert_eq!(back.comments[0].range, Some((p(0, 0), p(0, 0))));
    }
}

#[test]
fn comment_part_name_taken_without_relationship() {
    let comments = format!("<w:comments {NS}/>");
    let body = format!("<w:p>{}</w:p>", run_xml("hello"));
    let (pkg, mut e) = open(mini_docx(
        &body,
        &[("word/comments.xml", &comments)],
        "",
        "",
    ));
    e.add_comment(p(0, 0), p(0, 2), "A", "d", "c").unwrap();
    refused(&pkg, &e, "同じ名前の部品");
}

// ---- ヘッダー・フッター ----

#[test]
fn editing_one_header_keeps_the_rest_of_the_bytes() {
    let h1 = format!(
        "<w:hdr {NS}>\n <!-- head -->\n <w:p>{}</w:p>\n <!-- tail -->\n</w:hdr>",
        run_xml("one")
    );
    let h2 = format!(
        "<w:hdr {NS}>\n <w:p w:rsidR=\"00AA\"><w:proofErr w:type=\"spellStart\"/>{}</w:p>\n</w:hdr>",
        run_xml("two")
    );
    let body = "<w:p><w:pPr><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId7\"/><w:headerReference w:type=\"first\" r:id=\"rId8\"/></w:sectPr></w:pPr></w:p><w:p/>";
    let (pkg, mut e) = open(mini_docx(
        body,
        &[("word/header1.xml", &h1), ("word/header2.xml", &h2)],
        &format!(
            "{}{}",
            rel("rId7", "header", "header1.xml"),
            rel("rId8", "header", "header2.xml")
        ),
        &format!(
            "{}{}",
            over("header1.xml", "header"),
            over("header2.xml", "header")
        ),
    ));
    e.set_header_footer_text(
        0,
        HeaderFooterKind::Header,
        HeaderFooterScope::Default,
        "new",
    )
    .unwrap();
    let out = save(&pkg, &e);
    assert_eq!(part_text(&out, "word/header2.xml"), h2);
    let x = part_text(&out, "word/header1.xml");
    let (head, rest) = h1.split_once("<w:p>").unwrap();
    let (_, tail) = rest.split_once("</w:p>").unwrap();
    assert!(x.starts_with(head) && x.ends_with(tail), "{x}");
    assert!(x.contains(">new<") && !x.contains(">one<"), "{x}");
}

#[test]
fn new_header_uses_the_declared_prefix_whatever_the_body_uses() {
    let body = format!("<w:p>{}</w:p>", run_xml("a"));
    let mut parts = read_parts(&mini_docx(&body, &[], "", ""));
    for (name, data) in &mut parts {
        if name == "word/document.xml" {
            let x = String::from_utf8(data.clone()).unwrap();
            *data = x
                .replace("<w:", "<x:")
                .replace("</w:", "</x:")
                .replace(" w:", " x:")
                .replace("xmlns:w=", "xmlns:x=")
                .into_bytes();
        }
    }
    let mut z = std::io::Cursor::new(Vec::new());
    let mut w = zip::ZipWriter::new(&mut z);
    for (n, d) in &parts {
        w.start_file(n.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut w, d).unwrap();
    }
    w.finish().unwrap();
    let (pkg, mut e) = open(z.into_inner());
    e.set_header_footer_text(
        0,
        HeaderFooterKind::Header,
        HeaderFooterScope::Default,
        "上",
    )
    .unwrap();
    let back = load_docx_bytes(save(&pkg, &e)).unwrap();
    assert_eq!(back.headers_footers.len(), 1);
}

#[test]
fn header_field_goes_into_one_paragraph() {
    let body = format!("<w:p>{}</w:p>", run_xml("a"));
    let (_, mut e) = open(mini_docx(&body, &[], "", ""));
    let (h, d) = (HeaderFooterKind::Header, HeaderFooterScope::Default);
    for _ in 0..2 {
        e.insert_header_footer_field(0, h.clone(), d.clone(), 0, PageField::Page)
            .unwrap();
    }
    let hfs = &e.document().headers_footers;
    assert_eq!((hfs.len(), hfs[0].blocks.len()), (1, 1));
    // 2つ目のフッターは別の部品になる
    e.insert_header_footer_field(0, HeaderFooterKind::Footer, d, 0, PageField::Page)
        .unwrap();
    assert_eq!(e.document().headers_footers.len(), 2);
}

#[test]
fn field_run_does_not_copy_note_image_or_link() {
    let mut d = Document::new_blank();
    let like = Run {
        text: "ab".into(),
        bold: true,
        note_ref: Some(NoteRef {
            id: 1,
            endnote: false,
        }),
        new_image: Some(NewImage {
            id: 1,
            ext: "png".into(),
            bytes: vec![1],
            cx: 1,
            cy: 1,
            wrap: None,
        }),
        md_link: Some(MdLink {
            url: "u".into(),
            image: false,
        }),
        source: Source {
            part: "/word/document.xml".into(),
            index: 3,
        },
        ..Default::default()
    };
    d.body = vec![Block::Paragraph(Paragraph {
        runs: vec![like].into(),
        ..Default::default()
    })];
    let mut e = Editor::new(d);
    e.insert_field(p(0, 2), PageField::Page).unwrap();
    let Block::Paragraph(p) = &e.document().body[0] else {
        panic!()
    };
    let want = Run {
        text: "1".into(),
        bold: true,
        new_field: Some(PageField::Page),
        ..Default::default()
    };
    assert_eq!(p.runs[1], want);
}

// ---- 脚注 ----

#[test]
fn notes_are_added_to_their_own_parts() {
    let part = |root: &str, item: &str, t: &str| {
        format!(
            "<w:{root} {NS}><w:{item} w:id=\"1\"><w:p>{}</w:p></w:{item}></w:{root}>",
            run_xml(t)
        )
    };
    let (fnx, enx) = (
        part("footnotes", "footnote", "f"),
        part("endnotes", "endnote", "e"),
    );
    let body = "<w:p><w:r><w:t>a</w:t></w:r><w:r><w:footnoteReference w:id=\"1\"/></w:r><w:r><w:endnoteReference w:id=\"1\"/></w:r></w:p>";
    let (pkg, mut e) = open(mini_docx(
        body,
        &[("word/fn.xml", &fnx), ("word/en.xml", &enx)],
        &format!(
            "{}{}",
            rel("rId7", "footnotes", "fn.xml"),
            rel("rId8", "endnotes", "en.xml")
        ),
        &format!(
            "{}{}",
            over("fn.xml", "footnotes"),
            over("en.xml", "endnotes")
        ),
    ));
    e.add_note(p(0, 1), false, "newfoot").unwrap();
    e.add_note(p(0, 1), true, "newend").unwrap();
    let out = save(&pkg, &e);
    let (f, en) = (
        part_text(&out, "word/fn.xml"),
        part_text(&out, "word/en.xml"),
    );
    assert!(f.contains("newfoot") && !f.contains("newend"), "{f}");
    assert!(en.contains("newend") && !en.contains("newfoot"), "{en}");
    assert!(f.contains("<w:footnoteRef/>") && en.contains("<w:endnoteRef/>"));
    assert_eq!(part_text(&out, "word/footnotes.xml"), "");
}

/// 先頭の段落に脚注 1 の参照を足す（参照の無い新しい注は保存しない）。
fn refer(e: &mut Editor) {
    let Block::Paragraph(mut p) = e.document().body[0].clone() else {
        panic!()
    };
    p.runs.push(Run {
        note_ref: Some(NoteRef {
            id: 1,
            endnote: false,
        }),
        ..Default::default()
    });
    e.apply(Edit::Replace {
        at: 0,
        remove: 1,
        with: vec![Block::Paragraph(p)],
    })
    .unwrap();
}

#[test]
fn new_images_in_header_or_note_are_refused() {
    let body = format!("<w:p>{}</w:p>", run_xml("a"));
    let (pkg, e) = open(mini_docx(&body, &[], "", ""));
    let blocks = vec![Block::Paragraph(Paragraph {
        runs: vec![Run {
            new_image: Some(NewImage {
                id: 1,
                ext: "png".into(),
                bytes: vec![1],
                cx: 1,
                cy: 1,
                wrap: None,
            }),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })];
    let mut d = e.document().clone();
    d.headers_footers = vec![HeaderFooter {
        kind: HeaderFooterKind::Header,
        scope: HeaderFooterScope::Default,
        blocks: blocks.clone(),
        wrapped: vec![],
        source: Source {
            part: "/word/h.xml".into(),
            index: 0,
        },
    }];
    refused(&pkg, &Editor::new(d), "ヘッダー・フッターの新しい画像");
    let mut d = e.document().clone();
    d.footnotes = vec![Footnote {
        id: 1,
        endnote: false,
        blocks,
        source: Source::default(),
    }];
    let mut e = Editor::new(d);
    refer(&mut e);
    refused(&pkg, &e, "脚注の新しい画像");
}

// ---- 画像 ----

#[test]
fn images_get_content_types_and_survive_a_second_save() {
    let body = format!("<w:p>{}</w:p><w:p>{}</w:p>", run_xml("a"), run_xml("b"));
    let (pkg, mut e) = open(mini_docx(&body, &[], "", ""));
    for ext in ["png", "png", "jpg", "jpeg", "gif", "bmp"] {
        e.insert_image(p(0, 0), ext, vec![1, 2], 100, 100).unwrap();
    }
    let out = save(&pkg, &e);
    let ct = part_text(&out, "[Content_Types].xml");
    for (ext, mime) in [
        ("png", "png"),
        ("jpg", "jpeg"),
        ("jpeg", "jpeg"),
        ("gif", "gif"),
        ("bmp", "bmp"),
    ] {
        let want = format!("<Default Extension=\"{ext}\" ContentType=\"image/{mime}\"/>");
        assert_eq!(ct.matches(&want).count(), 1, "{ext}: {ct}");
    }
    // 保存したファイルを開き直して、もう1枚足して保存できる
    let (pkg, mut e) = open(out);
    e.insert_image(p(1, 0), "png", vec![3], 100, 100).unwrap();
    let out = save(&pkg, &e);
    let parts = read_parts(&out);
    let images = parts
        .iter()
        .filter(|(n, _)| n.starts_with("word/media/"))
        .count();
    assert_eq!(images, 7);
    assert_eq!(load_docx_bytes(out).unwrap().images.len(), 7);
}

#[test]
fn new_document_refuses_what_it_cannot_write() {
    let base = Document::new_blank();
    let mut h = base.clone();
    h.headers_footers = vec![HeaderFooter {
        kind: HeaderFooterKind::Header,
        scope: HeaderFooterScope::Default,
        blocks: vec![],
        wrapped: vec![],
        source: Source::default(),
    }];
    let mut s = base.clone();
    s.sections = vec![Section::default(), Section::default()];
    for d in [h, s] {
        assert!(matches!(save_new(&d), Err(SaveError::Unsupported(_))));
    }
}

#[test]
fn new_note_mark_follows_paragraph_properties() {
    let body = format!("<w:p>{}</w:p>", run_xml("a"));
    let (pkg, mut e) = open(mini_docx(&body, &[], "", ""));
    let para = |align| {
        Block::Paragraph(Paragraph {
            runs: vec![Run {
                text: "n".into(),
                ..Default::default()
            }]
            .into(),
            props: ParaProps {
                align,
                ..Default::default()
            },
            ..Default::default()
        })
    };
    e.set_footnotes(vec![Footnote {
        id: 1,
        endnote: false,
        blocks: vec![para(Some(Align::Center)), para(Some(Align::Center))],
        source: Source::default(),
    }]);
    refer(&mut e);
    let x = part_text(&save(&pkg, &e), "word/footnotes.xml");
    assert!(x.contains("</w:pPr><w:r><w:rPr><w:vertAlign"), "{x}");
    assert_eq!(x.matches("<w:footnoteRef/>").count(), 1);
}

/// 中身の無い要素（`<w:hdr/>`・`<w:footnote/>`）は開いて中に書く。
#[test]
fn empty_header_and_note_elements_are_opened() {
    let hdr = format!("<w:hdr {NS}/>");
    let notes = format!("<w:footnotes {NS}><w:footnote w:id=\"1\"/></w:footnotes>");
    let body = "<w:p><w:pPr><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId7\"/></w:sectPr></w:pPr></w:p><w:p><w:r><w:t>a</w:t></w:r><w:r><w:footnoteReference w:id=\"1\"/></w:r></w:p>";
    let (pkg, mut e) = open(mini_docx(
        body,
        &[("word/header1.xml", &hdr), ("word/footnotes.xml", &notes)],
        &format!(
            "{}{}",
            rel("rId7", "header", "header1.xml"),
            rel("rId8", "footnotes", "footnotes.xml")
        ),
        &format!(
            "{}{}",
            over("header1.xml", "header"),
            over("footnotes.xml", "footnotes")
        ),
    ));
    e.set_header_footer_text(
        0,
        HeaderFooterKind::Header,
        HeaderFooterScope::Default,
        "head",
    )
    .unwrap();
    e.set_note_text(1, false, "foot").unwrap();
    let out = save(&pkg, &e);
    let h = part_text(&out, "word/header1.xml");
    assert!(
        h.starts_with(&format!("<w:hdr {NS}><w:p>")) && h.ends_with("</w:p></w:hdr>"),
        "{h}"
    );
    let f = part_text(&out, "word/footnotes.xml");
    assert!(
        f.contains("<w:footnote w:id=\"1\"><w:p>")
            && f.ends_with("</w:p></w:footnote></w:footnotes>"),
        "{f}"
    );
}

#[test]
fn loaded_pictures_can_be_resized_and_moved() {
    let pic = |tag: &str, pos: &str| {
        format!(
            "<w:r><w:drawing><wp:{tag} xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\">{pos}<wp:extent cx=\"1000\" cy=\"2000\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:blip xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:embed=\"rId9\"/><a:xfrm><a:ext cx=\"1000\" cy=\"2000\"/></a:xfrm></a:graphic></wp:{tag}></w:drawing></w:r>"
        )
    };
    let at = "<wp:positionH relativeFrom=\"column\"><wp:posOffset>10</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>20</wp:posOffset></wp:positionV>";
    let body = format!(
        "<w:p>{}{}</w:p><w:p>{}{}</w:p>",
        run_xml("a"),
        pic("inline", ""),
        pic("anchor", at),
        run_xml("b")
    );
    let (pkg, mut e) = open(mini_docx(&body, &[], "", ""));
    let run_of = |e: &Editor, b: usize| {
        let Block::Paragraph(p) = &e.document().body[b] else {
            panic!("段落");
        };
        p.runs.iter().position(|r| r.image.is_some()).unwrap()
    };
    e.resize_image(0, run_of(&e, 0), 3000, 4000).unwrap();
    e.nudge_image(1, run_of(&e, 1), 5, -5).unwrap();
    // 行内の画像を次の段落の末尾へ。
    let to = Pos {
        block: 1,
        offset: 1,
    };
    e.move_image(0, run_of(&e, 0), to).unwrap();
    let back = load_docx_bytes(save(&pkg, &e)).unwrap();
    let pics = |b: usize| {
        let Block::Paragraph(p) = &back.body[b] else {
            panic!("段落");
        };
        back.pictures_of(p)
            .map(|i| (i.size, i.offset))
            .collect::<Vec<_>>()
    };
    assert!(pics(0).is_empty());
    assert_eq!(
        pics(1),
        [
            (Some((1000, 2000)), Some((15, 15))),
            (Some((3000, 4000)), None)
        ]
    );
    // 元に戻すと全部元どおり。
    for _ in 0..3 {
        assert!(e.undo());
    }
    let back = load_docx_bytes(save(&pkg, &e)).unwrap();
    let Block::Paragraph(p) = &back.body[0] else {
        panic!("段落");
    };
    assert_eq!(
        back.pictures_of(p).map(|i| i.size).collect::<Vec<_>>(),
        [Some((1000, 2000))]
    );
}

/// 節の区切りのある段落どうしをつなぐと、Word と同じく中の区切りが消えて後ろの節の設定になる。
#[test]
fn joining_across_section_breaks_removes_them_and_keeps_headers() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/writer_layout.docx"
    ))
    .unwrap();
    let (pkg, mut ed) = open(bytes);
    let doc = ed.document().clone();
    let paras: Vec<usize> = (0..doc.body.len())
        .filter(|&i| matches!(doc.body[i], Block::Paragraph(_)))
        .collect();
    ed.apply(Edit::DeleteRange {
        from: Pos {
            block: paras[1],
            offset: 0,
        },
        to: Pos {
            block: paras[7],
            offset: 0,
        },
    })
    .unwrap();
    let left = ed.document().sections.len();
    assert!(left < doc.sections.len());
    let saved = save(&pkg, &ed);
    let back = load_docx_bytes(saved).unwrap();
    assert_eq!(back.sections.len(), left);
    for (a, b) in back.sections.iter().zip(&ed.document().sections) {
        assert_eq!(a.header_footer_refs.len(), b.header_footer_refs.len());
        assert_eq!(a.columns, b.columns);
    }
    assert!(ed.undo());
    assert_eq!(ed.document().sections, doc.sections);
    assert_eq!(ed.document().body, doc.body);
}

/// 節の最後の段落の末尾で改行すると、Word と同じく新しい空の段落も同じ節に入る。
#[test]
fn enter_at_the_end_of_a_section_stays_in_it() {
    let sect = "<w:pPr><w:sectPr><w:pgSz w:w=\"100\" w:h=\"200\"/></w:sectPr></w:pPr>";
    let body = format!(
        "<w:p>{sect}{}</w:p><w:p>{}</w:p>",
        run_xml("ab"),
        run_xml("cd")
    );
    let (pkg, mut e) = open(mini_docx(&body, &[], "", ""));
    e.apply(Edit::SplitParagraph { pos: p(0, 2) }).unwrap();
    assert_eq!(e.document().block_sections(), [0, 0, 1, 1]);
    let back = load_docx_bytes(save(&pkg, &e)).unwrap();
    assert_eq!(back.block_sections(), [0, 0, 1, 1]);
    // 打ってから、もう一度
    e.apply(Edit::InsertText {
        pos: p(1, 0),
        text: "x".into(),
    })
    .unwrap();
    e.apply(Edit::SplitParagraph { pos: p(1, 1) }).unwrap();
    assert_eq!(e.document().block_sections(), [0, 0, 0, 1, 1]);
    let back = load_docx_bytes(save(&pkg, &e)).unwrap();
    assert_eq!(back.block_sections(), [0, 0, 0, 1, 1]);
}

/// コンテンツコントロール（目次・表紙・入力欄）の中の段落もページに出る。キャレットの対象にはならない。
#[test]
fn text_in_body_content_controls_is_laid_out() {
    let body = "<w:sdt><w:sdtContent><w:p><w:r><w:t>表紙</w:t></w:r></w:p><w:tbl><w:tr><w:sdt><w:sdtContent><w:tc><w:p><w:r><w:t>欄</w:t></w:r></w:p></w:tc></w:sdtContent></w:sdt></w:tr></w:tbl></w:sdtContent></w:sdt><w:p><w:r><w:t>本文</w:t></w:r></w:p>";
    let doc = ppew_wml::docx::load_docx_bytes(mini_docx(body, &[], "", "")).unwrap();
    let inside: Vec<String> = doc
        .body_wrapped
        .iter()
        .map(|(_, p)| p.runs.iter().map(|r| r.text.as_str()).collect())
        .collect();
    assert_eq!(inside, ["表紙", "欄"]);
}

/// テキストボックスの文章は段落の後ろに表示だけで出る。2回（新旧の形式）入っていても1回。
/// 本文は編集でき、保存してもテキストボックスは残る。
#[test]
fn text_box_text_is_shown_once_and_kept_on_save() {
    let bx = "<w:txbxContent><w:p><w:r><w:t>箱</w:t></w:r></w:p><w:p/></w:txbxContent>";
    let body = format!(
        "<w:p><w:r><w:t>本文</w:t></w:r><w:r><mc:AlternateContent xmlns:mc=\"urn:mc\"><mc:Choice Requires=\"wps\"><w:drawing>{bx}</w:drawing></mc:Choice><mc:Fallback><w:pict>{bx}</w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p><w:p><w:r><w:pict>{bx}</w:pict></w:r></w:p>"
    );
    let bytes = mini_docx(&body, &[], "", "");
    let doc = ppew_wml::docx::load_docx_bytes(bytes).unwrap();
    let shown: Vec<String> = doc
        .body
        .iter()
        .flat_map(|b| doc.wrapped_after(b))
        .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect())
        .collect();
    assert_eq!(shown, ["箱", "箱"]);

    let (pkg, mut e) = open(mini_docx(&body, &[], "", ""));
    e.apply(Edit::SplitParagraph { pos: p(0, 1) }).unwrap();
    let n: usize = e
        .document()
        .body
        .iter()
        .map(|b| e.document().wrapped_after(b).count())
        .sum();
    assert_eq!(n, 2, "分割しても増えない");
    let back = load_docx_bytes(save(&pkg, &e)).unwrap();
    assert_eq!(back.body_wrapped.len(), 2);
}
