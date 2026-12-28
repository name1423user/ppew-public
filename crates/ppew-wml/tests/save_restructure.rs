//! UI-2k: リンク・フィールド・変更履歴などのある段落で、段落を割る・つなぐ・中身を消す操作を
//! すべての位置に当てて、保存 → 開き直しで画面と同じになることを確かめる。
//! 文字の種類ごとに違う字を使い、保存した XML でその字が元の入れ物の中にあることも見る。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::package::{Limits, Package, open_package_bytes};
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::revisions::{RevisionView, view_chars};
use ppew_wml::save::save_edited;

/// `LMN` はリンク、`FGH` は単純フィールド、`STU` は複雑フィールド、`IJK` は挿入、`xyz` は削除、
/// `OPQ` はコンテンツコントロール、`VW` は書式の変更。ほかの字はふつうの文字。
const RICH: &str = "<w:p><w:pPr><w:jc w:val=\"center\"/><w:tabs><w:tab w:val=\"left\" w:pos=\"100\"/></w:tabs></w:pPr>\
<w:bookmarkStart w:id=\"9\" w:name=\"k\"/><w:r><w:t>ab</w:t></w:r>\
<w:hyperlink w:anchor=\"top\"><w:r><w:rPr><w:u w:val=\"single\"/></w:rPr><w:t>LMN</w:t></w:r></w:hyperlink>\
<w:fldSimple w:instr=\" PAGE \"><w:r><w:t>FGH</w:t></w:r></w:fldSimple>\
<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> DATE </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
<w:r><w:t>STU</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>\
<w:ins w:id=\"1\" w:author=\"A\" w:date=\"d\"><w:r><w:t>IJK</w:t></w:r></w:ins>\
<w:del w:id=\"2\" w:author=\"A\" w:date=\"d\"><w:r><w:delText>xyz</w:delText></w:r></w:del>\
<w:sdt><w:sdtPr><w:alias w:val=\"n\"/></w:sdtPr><w:sdtContent><w:r><w:t>OPQ</w:t></w:r></w:sdtContent></w:sdt>\
<w:r><w:rPr><w:b/><w:rPrChange w:id=\"3\" w:author=\"A\" w:date=\"d\"><w:rPr><w:highlight w:val=\"red\"/></w:rPr></w:rPrChange></w:rPr><w:t>VW</w:t></w:r>\
<w:r><w:t>cd</w:t></w:r><w:bookmarkEnd w:id=\"9\"/></w:p>\
<w:p><w:hyperlink w:anchor=\"top\"><w:r><w:t>LM</w:t></w:r></w:hyperlink><w:r><w:t>ef</w:t></w:r></w:p>";

fn open() -> (Package, Editor) {
    let bytes = mini_docx(RICH, &[], "", "");
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let e = Editor::new(load_package(&pkg).unwrap());
    (pkg, e)
}

fn len(e: &Editor, block: usize) -> usize {
    match &e.document().body[block] {
        Block::Paragraph(p) => p.runs.iter().map(|r| r.text.chars().count()).sum(),
        _ => 0,
    }
}

/// 画面に出る文字・印・書式の並び（段落ごと）。
fn look(d: &Document) -> Vec<String> {
    let paras = d.body.iter().filter_map(|b| match b {
        Block::Paragraph(p) => Some(p),
        _ => None,
    });
    paras
        .map(|p| {
            let fmt: Vec<&Run> = p
                .runs
                .iter()
                .flat_map(|r| r.text.chars().map(move |_| r))
                .collect();
            let chars = view_chars(p, RevisionView::AllMarkup);
            let chars = chars.iter().map(|&(c, kind, i)| {
                let f = i.and_then(|i| fmt.get(i));
                let f = f.map(|r| (r.bold, r.italic, r.underline));
                format!("{c}{kind:?}{f:?}")
            });
            format!("{:?} {}", p.props.align, chars.collect::<String>())
        })
        .collect()
}

/// `open`〜`close` の外にある文字。
fn outside(xml: &str, open: &str, close: &str) -> String {
    let mut parts = xml.split(open);
    let mut out = text_in(parts.next().unwrap_or_default());
    for part in parts {
        out += &text_in(part.split_once(close).map_or("", |x| x.1));
    }
    out
}

fn text_in(xml: &str) -> String {
    let mut out = String::new();
    for tag in ["<w:t>", "<w:t xml:space=\"preserve\">", "<w:delText>"] {
        for part in xml.split(tag).skip(1) {
            out += part.split('<').next().unwrap_or_default();
        }
    }
    out
}

/// 保存して開き直し、画面と同じで、字が元の入れ物の中にあることを確かめる。`held` は入れ物を確かめる。
fn check(pkg: &Package, e: &Editor, what: &str, held: bool) {
    let out = save_edited(pkg, e).unwrap_or_else(|err| panic!("{what}: {err}"));
    assert_wellformed_docx(&out);
    let x = part_text(&out, "word/document.xml");
    let back = load_docx_bytes(out).unwrap();
    assert_eq!(look(&back), look(e.document()), "{what}\n{x}");
    // 複雑フィールドは、始まりと区切りと終わりがそろっているか、どれも無い
    let count = |t: &str| x.matches(&format!("fldCharType=\"{t}\"")).count();
    assert_eq!(count("begin"), count("separate"), "{what}\n{x}");
    assert_eq!(count("begin"), count("end"), "{what}\n{x}");
    let s = x.matches("<w:bookmarkStart w:id=\"9\"").count();
    let t = x.matches("<w:bookmarkEnd w:id=\"9\"").count();
    assert!(s <= 1 && s == t, "{what}\n{x}");
    if held {
        let kept = [
            ("<w:hyperlink ", "</w:hyperlink>", "LMN"),
            ("<w:fldSimple ", "</w:fldSimple>", "FGH"),
            ("<w:sdt>", "</w:sdt>", "OPQ"),
        ];
        for (open, close, chars) in kept {
            let out = outside(&x, open, close);
            assert!(
                !out.chars().any(|c| chars.contains(c)),
                "{what} {chars}: {out}\n{x}"
            );
        }
    }
}

/// 段落 0 の全部の位置と、2 つの段落にまたがる範囲。
fn ranges(e: &Editor) -> Vec<(Pos, Pos)> {
    let (a, b) = (len(e, 0), len(e, 1));
    let all: Vec<Pos> = (0..=a)
        .map(|offset| Pos { block: 0, offset })
        .chain((0..=b).map(|offset| Pos { block: 1, offset }))
        .collect();
    let mut out = vec![];
    for (i, &from) in all.iter().enumerate() {
        out.extend(all[i + 1..].iter().map(|&to| (from, to)));
    }
    out
}

#[test]
fn enter_at_every_position() {
    let (pkg, base) = open();
    for block in [0, 1] {
        for offset in 0..=len(&base, block) {
            let pos = Pos { block, offset };
            let mut e = base.clone();
            e.apply(Edit::SplitParagraph { pos }).unwrap();
            check(&pkg, &e, &format!("Enter {pos:?}"), true);
            // 割った所へ打つ
            e.apply(Edit::InsertText {
                pos: Pos {
                    block: block + 1,
                    offset: 0,
                },
                text: "Z".into(),
            })
            .unwrap();
            check(&pkg, &e, &format!("Enter して打つ {pos:?}"), false);
        }
    }
}

#[test]
fn delete_every_range() {
    let (pkg, base) = open();
    for (from, to) in ranges(&base) {
        let mut e = base.clone();
        e.apply(Edit::DeleteRange { from, to }).unwrap();
        check(&pkg, &e, &format!("消す {from:?}〜{to:?}"), true);
    }
}

#[test]
fn format_and_paste_every_position() {
    let (pkg, base) = open();
    for (from, to) in ranges(&base) {
        let mut e = base.clone();
        e.apply(Edit::SetRunFormat {
            from,
            to,
            bold: None,
            italic: Some(true),
        })
        .unwrap();
        check(&pkg, &e, &format!("斜体 {from:?}〜{to:?}"), true);
    }
    for offset in 0..=len(&base, 0) {
        let mut e = base.clone();
        e.paste_text(Pos { block: 0, offset }, "1\n2").unwrap();
        check(&pkg, &e, &format!("貼る {offset}"), false);
    }
}

#[test]
fn resolve_revisions_together_with_edits() {
    let (pkg, base) = open();
    for accept in [true, false] {
        for id in [None, Some(1), Some(2), Some(3)] {
            let mut resolved = base.clone();
            match (accept, id) {
                (true, Some(id)) => resolved.accept_revision(id),
                (false, Some(id)) => resolved.reject_revision(id),
                (true, None) => resolved.accept_all_revisions(),
                (false, None) => resolved.reject_all_revisions(),
            }
            .unwrap();
            let what = format!("{id:?} {accept}");
            check(&pkg, &resolved, &what, true);
            for block in [0, 1] {
                for offset in 0..=len(&resolved, block) {
                    let pos = Pos { block, offset };
                    let mut e = resolved.clone();
                    e.apply(Edit::SplitParagraph { pos }).unwrap();
                    check(&pkg, &e, &format!("{what} Enter {pos:?}"), true);
                    let mut e = resolved.clone();
                    e.apply(Edit::InsertText {
                        pos,
                        text: "Z".into(),
                    })
                    .unwrap();
                    check(&pkg, &e, &format!("{what} 打つ {pos:?}"), false);
                }
            }
            for (from, to) in ranges(&resolved) {
                let mut e = resolved.clone();
                e.apply(Edit::DeleteRange { from, to }).unwrap();
                check(&pkg, &e, &format!("{what} 消す {from:?}〜{to:?}"), true);
            }
        }
    }
}

/// 記録しながらの編集を、割った段落にも当てる。
#[test]
fn tracked_edits_after_enter() {
    let (pkg, base) = open();
    for offset in 0..=len(&base, 0) {
        let mut e = base.clone();
        e.apply(Edit::SplitParagraph {
            pos: Pos { block: 0, offset },
        })
        .unwrap();
        e.set_tracking("B", "d");
        e.apply(Edit::InsertText {
            pos: Pos {
                block: 1,
                offset: 0,
            },
            text: "Z".into(),
        })
        .unwrap();
        let end = len(&e, 1);
        e.apply(Edit::DeleteRange {
            from: Pos {
                block: 1,
                offset: end.saturating_sub(1),
            },
            to: Pos {
                block: 1,
                offset: end,
            },
        })
        .unwrap();
        check(&pkg, &e, &format!("記録 {offset}"), false);
    }
}

#[test]
fn deleting_an_empty_paragraph_saves_the_next_one_as_it_was() {
    let next = "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr><w:r><w:t>title</w:t></w:r></w:p>";
    let bytes = mini_docx(&format!("<w:p/>{next}"), &[], "", "");
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    let at = |block| Pos { block, offset: 0 };
    e.apply(Edit::DeleteRange {
        from: at(0),
        to: at(1),
    })
    .unwrap();
    let saved = save_edited(&pkg, &e).unwrap();
    assert!(part_text(&saved, "word/document.xml").contains(&format!("<w:body>{next}<w:sectPr>")));
    assert_eq!(
        load_docx_bytes(saved).unwrap().body.len(),
        e.document().body.len()
    );
}
