//! UX-03（D-167）: つながった数字を貼る・保存して読み戻す・直す・元に戻す。
#![allow(clippy::disallowed_methods)]
mod common;

use common::{mini_docx, part_text, read_parts};
use ppew_core::links::{Copied, Link};
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::cell_edit::{CellAt, cell_range};
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::linked::{LinkedNumbers, Stale, load_links, write_links};
use ppew_wml::save::{save_edited, save_new};

fn p(t: &str) -> String {
    format!("<w:p><w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r></w:p>")
}

fn pos(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

fn copied(value: &str) -> Copied {
    Copied {
        path: "/x/表.xlsx".into(),
        sheet: "予算 <1>".into(),
        cell: "B3".into(),
        value: value.into(),
    }
}

fn open(bytes: Vec<u8>) -> (Editor, LinkedNumbers) {
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let ed = Editor::new(load_package(&pkg).unwrap());
    let linked = LinkedNumbers::new(ed.document(), load_links(&pkg));
    (ed, linked)
}

fn texts(ed: &Editor) -> Vec<String> {
    ed.find_all("円", &Default::default())
        .unwrap()
        .iter()
        .map(|m| {
            let body = match m.cell {
                Some(c) => c.blocks(ed.document()).unwrap(),
                None => &ed.document().body,
            };
            match &body[m.from.block] {
                ppew_wml::model::Block::Paragraph(p) => {
                    p.runs.iter().map(|r| r.text.as_str()).collect()
                }
                _ => String::new(),
            }
        })
        .collect()
}

#[test]
fn paste_save_reopen_update_and_undo() {
    let other = "<a xmlns=\"urn:other\"/>";
    let source = mini_docx(
        &(p("予算は円です") + &p("別の行 100円")),
        &[("customXml/item1.xml", other)],
        "",
        "",
    );
    let pkg = open_package_bytes(source.clone(), &Limits::default()).unwrap();
    let (mut ed, mut linked) = open(source);
    linked
        .paste(&mut ed, None, pos(0, 3), &copied("100"), "表.xlsx")
        .unwrap();
    let saved = write_links(
        save_edited(&pkg, &ed).unwrap(),
        &linked.to_save(ed.document()),
    );
    let saved = saved.unwrap();
    assert_eq!(part_text(&saved, "customXml/item1.xml"), other);
    assert!(part_text(&saved, "word/_rels/document.xml.rels").contains("../customXml/ppewLinks1"));

    let (mut ed, mut linked) = open(saved.clone());
    let items = linked.items(ed.document());
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].2.from, pos(0, 3));
    // 前に段落が増えても、同じ数字の別の行ではなく元の数字を直す
    ed.apply(Edit::SplitParagraph { pos: pos(0, 0) }).unwrap();
    linked.sync(ed.document());
    let stale = linked.stale(ed.document(), |_| Some("250".into()));
    assert_eq!(
        stale,
        vec![Stale {
            link: 0,
            now: Some("250".into())
        }]
    );
    linked.update(&mut ed, 0, "250").unwrap();
    assert_eq!(texts(&ed), ["予算は250円です", "別の行 100円"]);
    assert_eq!(linked.to_save(ed.document())[0].value, "250");
    ed.undo();
    assert_eq!(texts(&ed), ["予算は100円です", "別の行 100円"]);
    assert_eq!(linked.to_save(ed.document())[0].value, "100");
    ed.redo();
    assert_eq!(linked.to_save(ed.document())[0].value, "250");

    // 一覧を書き直しても部品は1つ。開いた時のまま保存すれば残る
    let pkg = open_package_bytes(saved.clone(), &Limits::default()).unwrap();
    let again = write_links(
        save_edited(&pkg, &ed).unwrap(),
        &linked.to_save(ed.document()),
    );
    let again = again.unwrap();
    let ours = read_parts(&again)
        .iter()
        .filter(|(n, _)| n.contains("ppewLinks"))
        .count();
    assert_eq!(ours, 1);
    let (ed, mut linked) = open(again);
    assert_eq!(linked.to_save(ed.document())[0].value, "250");
}

#[test]
fn never_rewrites_a_lookalike() {
    let (mut ed, mut linked) = open(mini_docx(&(p("円") + &p("円")), &[], "", ""));
    linked
        .paste(&mut ed, None, pos(0, 0), &copied("100"), "a.xlsx")
        .unwrap();
    ed.apply(Edit::InsertText {
        pos: pos(1, 0),
        text: "100".into(),
    })
    .unwrap();
    linked.sync(ed.document());
    // つないだ行を消すと、同じ文字の行が残っても当てない
    ed.apply(Edit::DeleteRange {
        from: pos(0, 0),
        to: pos(1, 0),
    })
    .unwrap();
    assert!(linked.items(ed.document()).is_empty());
    assert!(linked.update(&mut ed, 0, "9").is_err());
    ed.undo();
    assert_eq!(linked.items(ed.document()).len(), 1);
    // 桁を足すと別の数なので外れる
    ed.apply(Edit::InsertText {
        pos: pos(0, 3),
        text: "0".into(),
    })
    .unwrap();
    assert!(linked.items(ed.document()).is_empty());
}

#[test]
fn table_cells_and_new_documents() {
    let cell = |t: &str| format!("<w:tc><w:tcPr/>{}</w:tc>", p(t));
    let row = |a: &str, b: &str| format!("<w:tr>{}{}</w:tr>", cell(a), cell(b));
    let table = format!("<w:tbl>{}{}</w:tbl>", row("東", ""), row("西", ""));
    let source = mini_docx(&(table + &p("")), &[], "", "");
    let pkg = open_package_bytes(source.clone(), &Limits::default()).unwrap();
    let (mut ed, mut linked) = open(source);
    for r in 0..2 {
        let at = CellAt {
            block: 0,
            row: r,
            cell: 1,
        };
        let (start, _) = cell_range(at.blocks(ed.document()).unwrap());
        linked
            .paste(&mut ed, Some(at), start, &copied("5"), "a.xlsx")
            .unwrap();
    }
    let saved = write_links(
        save_edited(&pkg, &ed).unwrap(),
        &linked.to_save(ed.document()),
    );
    let (mut ed, mut linked) = open(saved.unwrap());
    assert_eq!(linked.items(ed.document()).len(), 2);
    linked.update(&mut ed, 1, "8").unwrap();
    assert_eq!(linked.to_save(ed.document()).len(), 2);

    let mut ed = Editor::new(ppew_wml::model::Document::new_blank());
    let mut linked = LinkedNumbers::new(ed.document(), vec![]);
    linked
        .paste(&mut ed, None, pos(0, 0), &copied("1,200"), "a.xlsx")
        .unwrap();
    let bytes = write_links(
        save_new(ed.document()).unwrap(),
        &linked.to_save(ed.document()),
    );
    let (ed, mut linked) = open(bytes.unwrap());
    assert_eq!(linked.to_save(ed.document()).len(), 1);
}

#[test]
fn broken_parts_and_empty_list_are_harmless() {
    let plain = mini_docx(&p("x"), &[], "", "");
    assert_eq!(write_links(plain.clone(), &[]).unwrap(), plain);
    let broken = "<links xmlns=\"urn:ppew:links:1\"><link file=";
    let bytes = mini_docx(&p("x"), &[("customXml/item9.xml", broken)], "", "");
    let pkg = open_package_bytes(bytes.clone(), &Limits::default());
    // 壊れた XML の部品は、開く時に断られるか、空の一覧になる
    if let Ok(pkg) = pkg {
        assert!(load_links(&pkg).is_empty());
    }
    assert!(load_docx_bytes(bytes).is_ok());
    let evil = Link {
        file: "../a.xlsx".into(),
        sheet: "s".into(),
        cell: "A1".into(),
        value: "x".into(),
        place: "999999999999:".into(),
    };
    let doc = load_docx_bytes(plain).unwrap();
    assert!(
        LinkedNumbers::new(&doc, vec![evil])
            .to_save(&doc)
            .is_empty()
    );
}
