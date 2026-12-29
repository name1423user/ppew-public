//! UI-2j: 画面からできる操作を1つずつ・全部まとめて、新しい文書と読み込んだ文書に行い、
//! 保存 → 開き直しで同じ見た目になることを確かめる。
//! Word で開けるかは手動確認。ここでは zip の部品の整合と、別の実装（office_oxide）で読めることまで。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::package::{Limits, Package, open_package_bytes};
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::numbering::labels;
use ppew_wml::save::{save_edited, save_new};

fn p(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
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

type Op = (&'static str, fn(&mut Editor));

fn image(e: &mut Editor, at: Pos, wrap: Wrap) {
    e.insert_image(at, "png", vec![0x89, b'P', b'N', b'G'], 254_000, 127_000)
        .unwrap();
    let Block::Paragraph(q) = &e.document().body[at.block] else {
        panic!()
    };
    let run = q.runs.iter().position(|r| r.new_image.is_some()).unwrap();
    e.set_image_wrap(at.block, run, wrap).unwrap();
}

/// 先頭の `TEXTS` の段落に行う操作。ブロックの数を変える物は最後。
const OPS: &[Op] = &[
    ("画像（行内）", |e| image(e, p(0, 2), Wrap::Inline)),
    ("画像（四角）", |e| image(e, p(1, 0), Wrap::Square)),
    ("ヘッダー", |e| {
        let (k, s) = (HeaderFooterKind::Header, HeaderFooterScope::First);
        e.set_title_page(0, true).unwrap();
        e.set_header_footer_text(0, k, s, "ヘッダー&").unwrap();
    }),
    ("フッターのページ番号", |e| {
        let (k, s) = (HeaderFooterKind::Footer, HeaderFooterScope::Even);
        e.insert_header_footer_field(0, k, s, 0, PageField::Page)
            .unwrap();
    }),
    ("本文のページ数", |e| {
        e.insert_field(p(5, 2), PageField::NumPages).unwrap()
    }),
    ("脚注", |e| {
        e.add_note(p(2, 1), false, "脚注の文").unwrap();
    }),
    ("文末脚注", |e| {
        e.add_note(p(2, 3), true, "文末の文").unwrap();
    }),
    ("箇条書き", |e| e.start_list(3, 3, false).unwrap()),
    ("番号", |e| {
        e.start_list(4, 5, true).unwrap();
        e.shift_list_level(5, 5, 1).unwrap();
    }),
    ("スタイル", |e| {
        let id = "Heading1";
        if !e.document().styles.iter().any(|s| s.id == id) {
            let mut all = e.document().styles.clone();
            all.push(Style {
                id: id.into(),
                name: "heading 1".into(),
                is_paragraph: true,
                ..Default::default()
            });
            e.set_styles(all);
        }
        e.apply_style(0, 0, Some(id)).unwrap();
        let mut s = e.document().resolve_style(Some(id)).unwrap();
        s.size = Some(40);
        s.italic = Some(true);
        let (name, based_on) = (s.name.clone(), s.based_on.clone());
        e.update_style(Style {
            name,
            based_on,
            ..s
        })
        .unwrap();
    }),
    ("文字の書式と揃え", |e| {
        e.apply(Edit::SetRunStyle {
            from: p(1, 1),
            to: p(1, 3),
            font: Some(Some("Arial".into())),
            size: Some(Some(30)),
            color: Some(Some("FF0000".into())),
        })
        .unwrap();
        e.apply(Edit::SetAlign {
            from: p(1, 0),
            to: p(2, 0),
            align: Some(Align::Center),
        })
        .unwrap();
    }),
    ("ページ設定", |e| {
        e.set_page_setup(0, (16838, 11906), [1000, 1100, 1200, 1300], true)
            .unwrap();
        e.set_columns(0, 2, 400).unwrap();
        e.set_section_break(0, SectionBreak::OddPage).unwrap();
    }),
    ("変更履歴", |e| {
        e.set_tracking("B", "2026-01-01T00:00:00Z");
        let text = "追加".to_string();
        e.apply(Edit::InsertText { pos: p(6, 2), text }).unwrap();
        e.apply(Edit::DeleteRange {
            from: p(6, 0),
            to: p(6, 1),
        })
        .unwrap();
        e.apply(Edit::SetRunFormat {
            from: p(6, 4),
            to: p(6, 5),
            bold: Some(true),
            italic: None,
        })
        .unwrap();
        e.stop_tracking();
    }),
    ("コメント", |e| {
        // 変更履歴のある段落の中と、脚注のある段落
        let id = e.add_comment(p(6, 1), p(6, 3), "A", "d", "本文").unwrap();
        e.reply_comment(id, "B", "d", "返信").unwrap();
        e.set_comment_resolved(id, true).unwrap();
        e.add_comment(p(2, 0), p(2, 2), "A", "d", "2つ目").unwrap();
    }),
];

/// `TEXTS` の後ろに表（幅・結合・罫線・塗り）を入れる。
fn add_table(e: &mut Editor) {
    let b = TEXTS.len();
    e.insert_table(b, 3, 3).unwrap();
    e.set_cell_text(b, 0, 1, "隠れる文").unwrap();
    e.set_cell_text(b, 2, 2, "角").unwrap();
    e.merge_cells(b, 0, 0, 2, 2).unwrap();
    e.set_col_width(b, 2, 2000).unwrap();
    e.set_cell_fill(b, 0, 0, Some("FFEE00")).unwrap();
    let (width, color) = (12, "00AA00".into());
    e.set_table_border(b, Some(Border { width, color }))
        .unwrap();
}

/// `TEXTS` の後ろに見出しを写した目次を入れる。
fn toc(e: &mut Editor) {
    e.apply_style(0, 0, Some("Heading1")).unwrap();
    e.insert_toc(TEXTS.len(), 1, &|b| b as u32 + 1).unwrap();
}

fn split_and_join(e: &mut Editor) {
    e.apply(Edit::SplitParagraph { pos: p(1, 1) }).unwrap();
    e.apply(Edit::DeleteRange {
        from: p(3, 1),
        to: p(4, 1),
    })
    .unwrap();
}

/// 本文をまとめて消す（保存の確認が本文の文字を要るので、最後の1字は残す）。
fn delete_all(e: &mut Editor) {
    let to = p(TEXTS.len() - 1, TEXTS[TEXTS.len() - 1].chars().count() - 1);
    e.apply(Edit::DeleteRange { from: p(0, 0), to }).unwrap();
}

const TEXTS: [&str; 8] = [
    "見出しの文",
    "二段落目",
    "三段落目",
    "箇条の文",
    "番号の一",
    "番号の二",
    "記録する文",
    "終わり",
];

/// 先頭に `TEXTS` の段落がある文書。`None` は新しい文書。
fn open(fixture: Option<&str>) -> (Option<Package>, Editor) {
    let with = TEXTS.iter().map(|t| para(t)).collect();
    let Some(name) = fixture else {
        let mut d = Document::new_blank();
        d.body = with;
        d.even_odd_headers = true;
        return (None, Editor::new(d));
    };
    let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let pkg = open_package_bytes(std::fs::read(path).unwrap(), &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    let (at, remove) = (0, 0);
    e.apply(Edit::Replace { at, remove, with }).unwrap();
    (Some(pkg), e)
}

fn save(pkg: &Option<Package>, e: &Editor) -> Vec<u8> {
    let out = match pkg {
        Some(pkg) => save_edited(pkg, e),
        None => save_new(e.document()),
    }
    .unwrap();
    check(&out);
    out
}

/// 部品の整合（関係の id・宛先・内容の種類・参照）と、別の実装で読めること。
fn check(bytes: &[u8]) {
    assert_wellformed_docx(bytes);
    let doc = part_text(bytes, "word/document.xml");
    let rels = part_text(bytes, "word/_rels/document.xml.rels");
    let ids = |s: &str, key: &str| -> Vec<String> {
        let parts = s.split(key).skip(1);
        parts
            .map(|t| t.split('"').next().unwrap().to_string())
            .collect()
    };
    let rel_ids = ids(&rels, " Id=\"");
    let mut once = rel_ids.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), rel_ids.len(), "{rels}");
    for id in ids(&doc, " r:id=\"")
        .iter()
        .chain(&ids(&doc, " r:embed=\""))
    {
        assert!(rel_ids.contains(id), "{id}: {rels}");
    }
    for (tag, file) in [("footnote", "footnotes"), ("endnote", "endnotes")] {
        let x = part_text(bytes, &format!("word/{file}.xml"));
        let defs = ids(&x, " w:id=\"");
        for id in ids(&doc, &format!("<w:{tag}Reference w:id=\"")) {
            assert_eq!(defs.iter().filter(|d| **d == id).count(), 1, "{x}");
        }
    }
    let read = office_oxide::Document::from_reader(
        std::io::Cursor::new(bytes.to_vec()),
        office_oxide::DocumentFormat::Docx,
    )
    .unwrap();
    assert!(!read.plain_text().is_empty());
}

fn look_blocks(d: &Document, blocks: &[Block], out: &mut Vec<String>) {
    for b in blocks {
        if let Block::Table(t) = b {
            let l = &t.layout;
            // 指定の無い罫線は 0.5pt の黒
            let border = l
                .border
                .as_ref()
                .map_or((4, "000000"), |b| (b.width, &b.color));
            out.push(format!("表 {:?} {:?} {border:?}", l.merges, l.fills));
            for (r, row) in t.rows.iter().enumerate() {
                for (c, cell) in row.cells.iter().enumerate() {
                    if t.merge_head(r, c) == (r, c) {
                        look_blocks(d, cell, out);
                    }
                }
            }
        }
        let Block::Paragraph(q) = b else { continue };
        let mut runs: Vec<(String, String)> = vec![];
        for r in &q.runs {
            let f = format!(
                "{:?}",
                (
                    r.bold,
                    r.italic,
                    r.underline,
                    r.strike,
                    &r.font,
                    r.size,
                    &r.color
                )
            );
            if let Some(n) = r.note_ref {
                runs.push((format!("[{n:?}]"), String::new()));
            }
            match runs.last_mut() {
                _ if r.text.is_empty() => {}
                Some(l) if l.1 == f => l.0.push_str(&r.text),
                _ => runs.push((r.text.clone(), f)),
            }
        }
        let new = q.runs.iter().filter_map(|r| r.new_image.as_ref());
        let new = new.map(|i| (i.cx, i.cy, i.wrap.clone().unwrap_or(Wrap::Inline), true));
        let loaded = q.images.iter().map(|&i| {
            let i = &d.images[i];
            let (cx, cy) = i.size.unwrap_or_default();
            (cx, cy, i.wrap.clone(), i.part.is_some())
        });
        let images: Vec<_> = new.chain(loaded).collect();
        let mut fields: Vec<String> = q.fields.iter().map(|f| f.instr.clone()).collect();
        let new_fields = q.runs.iter().filter_map(|r| r.new_field);
        fields.extend(new_fields.map(|f| f.instr().to_string()));
        let mut marks: Vec<_> = q
            .revisions
            .iter()
            .map(|m| (m.start, m.end, format!("{:?}", m.kind), m.author.clone()))
            .collect();
        marks.sort();
        out.push(format!(
            "{:?} {:?} {runs:?} {images:?} {fields:?} {marks:?}",
            q.style_id, q.props
        ));
    }
}

/// 画面に出る物の並び。
fn look(d: &Document) -> Vec<String> {
    let mut out = vec![format!("奇数偶数 {}", d.even_odd_headers)];
    look_blocks(d, &d.body, &mut out);
    out.extend(labels(d).into_iter().flatten());
    let mut rest = vec![];
    for h in &d.headers_footers {
        rest.push(format!("{:?} {:?}", h.kind, h.scope));
        look_blocks(d, &h.blocks, &mut rest);
    }
    for n in &d.footnotes {
        let mut v = vec![];
        look_blocks(d, &n.blocks, &mut v);
        // 読み込むと番号の印のランが増えるので、文字だけ比べる
        rest.push(format!("注 {} {} {}", n.id, n.endnote, texts(&n.blocks)));
    }
    rest.sort();
    out.extend(rest);
    for c in &d.comments {
        let (t, at) = (c.text(), (c.id, c.parent, c.resolved, c.range));
        out.push(format!("コメント {t} {at:?}"));
    }
    for s in &d.sections {
        let refs = s.header_footer_refs.iter();
        let refs: Vec<_> = refs.map(|r| format!("{:?}{:?}", r.kind, r.scope)).collect();
        let size = (s.page_size, s.margins, s.landscape, s.title_pg);
        let more = (s.columns, s.column_space, &s.break_kind);
        out.push(format!("{size:?} {more:?} {refs:?}"));
    }
    for s in &d.styles {
        let v = (&s.id, &s.name, s.bold, s.italic, s.size, &s.para);
        out.push(format!("{v:?}"));
    }
    out
}

fn texts(blocks: &[Block]) -> String {
    let paras = blocks.iter().filter_map(|b| match b {
        Block::Paragraph(q) => Some(q.runs.iter().map(|r| r.text.as_str()).collect::<String>()),
        _ => None,
    });
    paras.collect::<Vec<_>>().join("\n")
}

/// 保存は脚注の id を参照の順に付け直すので、比べる前に参照の順の番号にそろえる。
fn ids_in_text_order(d: &mut Document) {
    let order = ppew_wml::notes::display_numbers(d);
    let new = |id, endnote| {
        let hit = order
            .iter()
            .find(|(r, _)| (r.id, r.endnote) == (id, endnote));
        hit.map_or(id, |&(_, n)| n as i32)
    };
    fn walk(blocks: &mut [Block], new: &dyn Fn(i32, bool) -> i32) {
        for b in blocks {
            match b {
                Block::Paragraph(p) => {
                    for r in &mut p.runs {
                        if let Some(n) = &mut r.note_ref {
                            n.id = new(n.id, n.endnote);
                        }
                    }
                }
                Block::Table(t) => {
                    let cells = t.rows.iter_mut().flat_map(|r| &mut r.cells);
                    cells.for_each(|c| walk(c, new));
                }
                Block::Other(_) => {}
            }
        }
    }
    walk(&mut d.body, &new);
    d.footnotes
        .iter_mut()
        .for_each(|n| n.id = new(n.id, n.endnote));
}

fn same(what: &str, a: &Document, b: &Document) {
    // 開いた時からあるコメントの範囲は、段落を足しても編集中は動かない（保存は元の印の所のまま）
    let (a, mut b) = (a.clone(), b.clone());
    for (x, y) in a.comments.iter().zip(&mut b.comments) {
        if !x.source.part.is_empty() {
            y.range = x.range;
        }
    }
    let mut a = a;
    ids_in_text_order(&mut a);
    ids_in_text_order(&mut b);
    let (a, b) = (look(&a), look(&b));
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x, y, "{what}");
    }
    assert_eq!(a.len(), b.len(), "{what}");
}

const FILES: [Option<&str>; 4] = [
    None,
    Some("writer_basic.docx"),
    Some("writer_poc.docx"),
    Some("writer_layout.docx"),
];

#[test]
fn each_operation_survives_save_and_reopen() {
    for file in FILES {
        for (name, op) in OPS.iter().chain(&[
            ("表", add_table as fn(&mut Editor)),
            ("目次", toc),
            ("改行と結合", split_and_join),
            ("全文の削除", delete_all),
        ]) {
            let (pkg, mut e) = open(file);
            if *name == "目次" {
                OPS.iter().find(|o| o.0 == "スタイル").unwrap().1(&mut e);
            }
            op(&mut e);
            let what = format!("{file:?} {name}");
            let back = load_docx_bytes(save(&pkg, &e)).unwrap();
            same(&what, e.document(), &back);
        }
    }
}

#[test]
fn all_operations_together_survive_two_rounds() {
    for file in FILES {
        let what = format!("{file:?}");
        let (pkg, mut e) = open(file);
        for (_, op) in OPS {
            op(&mut e);
        }
        add_table(&mut e);
        toc(&mut e);
        let out = save(&pkg, &e);
        // 足した箇条書き・番号は、Word でも段ごとに下がる。
        if file.is_none() {
            let x = part_text(&out, "word/numbering.xml");
            assert!(
                x.contains("<w:ind w:left=\"720\" w:hanging=\"360\"/>"),
                "{x}"
            );
            assert!(
                x.contains("<w:ind w:left=\"1440\" w:hanging=\"360\"/>"),
                "{x}"
            );
        }
        same(&what, e.document(), &load_docx_bytes(out.clone()).unwrap());

        // 開き直した文書をさらに直す
        let pkg = Some(open_package_bytes(out, &Limits::default()).unwrap());
        let mut e = Editor::new(load_package(pkg.as_ref().unwrap()).unwrap());
        let new = |e: &Editor, end| {
            let notes = e.document().footnotes.iter();
            let mut ours = notes.filter(|n| n.endnote == end && texts(&n.blocks).ends_with("の文"));
            ours.next().unwrap().id
        };
        let (foot, end) = (new(&e, false), new(&e, true));
        e.set_note_text(foot, false, "直した脚注").unwrap();
        e.remove_note(end, true).unwrap();
        e.add_note(p(2, 0), false, "足した注").unwrap();
        e.add_comment(p(2, 1), p(2, 3), "C", "d", "3つ目").unwrap();
        image(&mut e, p(7, 0), Wrap::Behind);
        e.start_list(7, 7, false).unwrap();
        split_and_join(&mut e);
        let out = save(&pkg, &e);
        let x = part_text(&out, "word/endnotes.xml");
        assert!(!x.contains("文末の文"), "{x}");
        let x = part_text(&out, "word/footnotes.xml");
        assert!(x.contains("直した脚注") && !x.contains("脚注の文"), "{x}");
        assert!(x.contains("<w:footnoteRef/>"));
        same(&what, e.document(), &load_docx_bytes(out).unwrap());
    }
}

/// 脚注・コメント・変更の記録を、1つの段落に続けて足す。
#[test]
fn note_comment_and_revisions_in_one_paragraph() {
    for file in FILES {
        let (pkg, mut e) = open(file);
        e.add_note(p(2, 2), false, "注").unwrap();
        e.set_tracking("B", "d");
        e.apply(Edit::InsertText {
            pos: p(2, 1),
            text: "あ\tい".into(),
        })
        .unwrap();
        let (from, to) = (p(2, 5), p(2, 6));
        e.apply(Edit::DeleteRange { from, to }).unwrap();
        for (a, b) in [(0, 2), (2, 5), (5, 6)] {
            e.add_comment(p(2, a), p(2, b), "A", "d", "c").unwrap();
        }
        e.apply(Edit::InsertText {
            pos: p(2, 6),
            text: "後".into(),
        })
        .unwrap();
        let back = load_docx_bytes(save(&pkg, &e)).unwrap();
        same(&format!("{file:?}"), e.document(), &back);
    }
}

/// 参照ごと消した注は中身も残さない。元から参照の無い注は触らない。
#[test]
fn notes_without_a_reference_are_removed_from_the_part() {
    let (pkg, mut e) = open(None);
    e.add_note(p(2, 1), false, "範囲で消す注").unwrap();
    e.add_note(p(3, 1), false, "残す注").unwrap();
    let out = save(&pkg, &e);
    let del = Edit::DeleteRange {
        from: p(2, 0),
        to: p(2, 3),
    };
    e.apply(del.clone()).unwrap();
    let x = part_text(&save(&pkg, &e), "word/footnotes.xml");
    assert!(!x.contains("範囲で消す注") && x.contains("残す注"), "{x}");

    let pkg = open_package_bytes(out, &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.apply(del).unwrap();
    let out = save(&Some(pkg), &e);
    let x = part_text(&out, "word/footnotes.xml");
    assert!(!x.contains("範囲で消す注") && x.contains("残す注"), "{x}");
    assert_eq!(x.matches("<w:footnote ").count(), 3, "区切り線2つと注");
}

/// 絵のあるランの隣を直しても、絵は元の XML のまま残る。
#[test]
fn formatting_next_to_a_loaded_picture_keeps_it() {
    let (pkg, mut e) = open(None);
    image(&mut e, p(1, 2), Wrap::Inline);
    let pkg = open_package_bytes(save(&pkg, &e), &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.apply(Edit::SetRunFormat {
        from: p(1, 0),
        to: p(1, 1),
        bold: Some(true),
        italic: None,
    })
    .unwrap();
    let back = load_docx_bytes(save(&Some(pkg), &e)).unwrap();
    same("絵の隣", e.document(), &back);
    assert_eq!(back.images.len(), 1);
}

/// .md のリンクと画像の行き先・.rtf の中身は .docx に保存しても残る。
#[test]
fn opened_markdown_and_rtf_are_saved_as_docx() {
    let md = "# 題\n\n[文字](https://example.com/a?b=1&c=\"2\") と ![代替](img\\\\x.png)\n\n- 一\n- 二\n\n| a | b |\n|---|---|\n| c | d |\n";
    let d = ppew_wml::formats::load_markdown_bytes(md.as_bytes())
        .unwrap()
        .doc;
    let out = save_new(&d).unwrap();
    check(&out);
    let back = load_docx_bytes(out).unwrap();
    let Block::Paragraph(q) = &back.body[1] else {
        panic!()
    };
    let instr: Vec<_> = q.fields.iter().map(|f| f.instr.as_str()).collect();
    assert_eq!(instr.len(), 2);
    assert!(instr[0].starts_with("HYPERLINK \"https://example.com/a?b=1&c="));
    assert!(instr[1].contains("x.png"));
    assert_eq!(texts(&back.body[1..2]), texts(&d.body[1..2]));
    assert_eq!(labels(&back)[..4], labels(&d)[..4]);

    let rtf =
        br"{\rtf1\ansi a {\b b}\par \trowd\cellx100\cellx200\intbl x\cell y\cell\row \pard z\par}";
    let d = ppew_wml::rtf::load_rtf_bytes(rtf).unwrap().doc;
    let out = save_new(&d).unwrap();
    check(&out);
    let back = load_docx_bytes(out).unwrap();
    same(
        "rtf",
        &Document {
            sections: back.sections.clone(),
            ..d
        },
        &back,
    );
}

/// .doc の注（本文での位置が分からず、id は 0 から）も落とさない。
#[test]
fn notes_with_unknown_position_and_id_zero_are_kept() {
    let mut d = Document::new_blank();
    d.body = vec![para("a")];
    d.footnotes = [("一", usize::MAX), ("二", usize::MAX)]
        .into_iter()
        .enumerate()
        .map(|(i, (t, index))| Footnote {
            id: i as i32,
            endnote: false,
            blocks: vec![para(t)],
            source: Source {
                index,
                ..Default::default()
            },
        })
        .collect();
    let out = save_new(&d).unwrap();
    check(&out);
    let back = load_docx_bytes(out).unwrap();
    let notes: Vec<_> = back
        .footnotes
        .iter()
        .map(|n| (n.id, texts(&n.blocks)))
        .collect();
    assert_eq!(notes, [(1, "一".into()), (2, "二".into())]);
}

/// 本文の無い注の参照には空の注を足す（宛先の無い参照は Word が開けない）。
#[test]
fn a_reference_without_a_note_gets_an_empty_note() {
    let mut e = open(None).1;
    e.add_note(p(0, 0), true, "x").unwrap();
    e.set_footnotes(vec![]);
    check(&save_new(e.document()).unwrap());
}

/// 部品の無い文書にスタイル・番号を足せる。
#[test]
fn styles_and_lists_are_added_to_a_document_without_those_parts() {
    let bytes = mini_docx("<w:p><w:r><w:t>a</w:t></w:r></w:p>", &[], "", "");
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    e.set_styles(Document::new_blank().styles);
    e.apply_style(0, 0, Some("Heading1")).unwrap();
    e.start_list(0, 0, true).unwrap();
    let back = load_docx_bytes(save(&Some(pkg), &e)).unwrap();
    same("部品なし", e.document(), &back);
}
