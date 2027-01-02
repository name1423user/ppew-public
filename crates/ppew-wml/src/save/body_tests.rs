//! body.rs の書き方の細部（WR-M5-1m: mutants の漏れ直し）。

use super::*;

fn src(index: usize) -> Source {
    Source {
        part: "doc".into(),
        index,
    }
}

fn run(t: &str, index: usize) -> Run {
    Run {
        text: t.into(),
        source: src(index),
        ..Default::default()
    }
}

fn para(index: usize, runs: Vec<Run>) -> Paragraph {
    Paragraph {
        runs: runs.into(),
        source: src(index),
        ..Default::default()
    }
}

fn mark(kind: RevisionKind, start: usize, end: usize) -> RevisionMark {
    RevisionMark {
        id: 1,
        kind,
        author: "A".into(),
        date: "d".into(),
        start,
        end,
        text: String::new(),
        old_format: (kind == RevisionKind::Format).then_some((false, false)),
        old_style: None,
    }
}

fn text(v: Vec<u8>) -> String {
    String::from_utf8(v).unwrap()
}

fn marked(runs: Vec<Run>, marks: Vec<RevisionMark>) -> Result<String, SaveError> {
    let mut p = para(0, runs);
    p.revisions = marks;
    let mut w = RunWriter::new(b"", "w:", &p, &|_| false)?;
    p.runs.iter().try_for_each(|r| w.run(r, None))?;
    w.finish(p.runs.last()).map(text)
}

fn save(xml: &str, o: &Paragraph, p: &Paragraph) -> String {
    let raw = parse_raw(xml.as_bytes()).unwrap();
    let dec = Decisions::default();
    let sib = Siblings {
        removed: &[],
        decisions: &dec,
        orig: &[],
        raw: &[],
        now: &[],
        index: None,
        scan: None,
    };
    text(paragraph_xml(xml.as_bytes(), "w:", p, Some((o, &raw)), sib).unwrap())
}

#[test]
fn untouched_properties_keep_their_bytes() {
    // スキーマの順でない rPr・pPr も、値が同じなら文字を変えてもそのまま
    let rpr = "<w:rPr><w:i/><w:b/></w:rPr>";
    let ppr = "<w:pPr><w:jc w:val=\"center\"/><w:pStyle w:val=\"A\"/></w:pPr>";
    let xml = format!("<w:p>{ppr}<w:r>{rpr}<w:t>a</w:t></w:r></w:p>");
    let mut r = run("a", 0);
    (r.bold, r.italic) = (true, true);
    let mut o = para(0, vec![r]);
    o.style_id = Some("A".into());
    o.props.align = Some(Align::Center);
    let mut p = o.clone();
    p.runs[0].text = "z".into();
    let out = save(&xml, &o, &p);
    assert!(out.contains(rpr) && out.contains(ppr), "{out}");
}

#[test]
fn new_plain_run_has_no_superscript() {
    let out = text(run_xml(b"", "w:", &run("a", 0), None).unwrap());
    assert!(!out.contains("vertAlign"), "{out}");
}

#[test]
fn image_rel_id_and_moved_from() {
    let img = NewImage {
        id: 3,
        ext: "png".into(),
        bytes: vec![],
        cx: 1,
        cy: 1,
        wrap: None,
    };
    assert_eq!(image_rel_id(&img), "rIdPpewImg3");
    let mut r = run("", 0);
    assert_eq!(moved_from(&r), None);
    r.source.part = "doc#3".into();
    assert_eq!(moved_from(&r), Some(("doc", 3)));
}

#[test]
fn joined_marks_go_to_the_paragraph_that_took_the_runs() {
    let xml = b"<w:body><w:p/><w:p><w:bookmarkStart w:id=\"1\" w:name=\"k\"/><w:r><w:t>x</w:t></w:r></w:p></w:body>";
    let body = parse_raw(xml).unwrap();
    let orig = [
        Block::Paragraph(para(0, vec![])),
        Block::Paragraph(para(1, vec![run("x", 0)])),
    ];
    let mut moved = run("x", 0);
    moved.source.part = "doc#1".into();
    let now = [
        Block::Paragraph(para(7, vec![])),
        Block::Paragraph(para(8, vec![moved])),
    ];
    let dec = Decisions::default();
    let out = text(blocks_xml(xml, "w:", "doc", &body.kids, &orig, &now, &dec, &[]).unwrap());
    let (head, tail) = out.split_once("</w:p>").unwrap();
    assert!(!head.contains("bookmarkStart"), "{out}");
    assert!(tail.contains("w:name=\"k\"/><w:r><w:t"), "{out}");
}

#[test]
fn empty_element_is_opened() {
    let xml = b"<a><w:p /></a>";
    let root = parse_raw(xml).unwrap();
    assert_eq!(open_tag_bytes(xml, &root.kids[0]), b"<w:p>");
}

#[test]
fn out_of_range_marks_are_refused() {
    use RevisionKind::*;
    let bad = [
        (Delete, 0, 1),
        (Delete, 3, 3),
        (Insert, 1, 1),
        (Insert, 0, 3),
        (Format, 1, 1),
        (Format, 0, 3),
    ];
    for (k, a, b) in bad {
        assert!(
            marked(vec![run("ab", 0)], vec![mark(k, a, b)]).is_err(),
            "{k:?} {a} {b}"
        );
    }
    let mut m = mark(Format, 0, 1);
    m.old_format = None;
    assert!(marked(vec![run("ab", 0)], vec![m]).is_err());
}

#[test]
fn deleted_text_takes_the_neighbour_format() {
    let mut r = run("ab", 0);
    (r.bold, r.italic) = (true, true);
    let mut m = mark(RevisionKind::Delete, 1, 1);
    m.text = "x".into();
    let out = marked(vec![r], vec![m]).unwrap();
    let del = out.split("<w:del ").nth(1).unwrap();
    let del = del.split("</w:del>").next().unwrap();
    assert!(del.contains("<w:b/>") && del.contains("<w:i/>"), "{out}");
}

#[test]
fn marks_split_runs_only_where_needed() {
    use RevisionKind::*;
    // ランの境目にある切れ目で挿入の印を閉じて開き直さない
    let out = marked(
        vec![run("ab", 0), run("cd", 1)],
        vec![mark(Insert, 0, 4), mark(Format, 2, 3)],
    )
    .unwrap();
    assert_eq!(out.matches("<w:ins ").count(), 1, "{out}");
    // 書式の印は範囲の中の断片だけ
    let out = marked(vec![run("abc", 0)], vec![mark(Format, 1, 2)]).unwrap();
    assert_eq!(out.matches("<w:rPrChange ").count(), 1, "{out}");
    // 文字の無いラン（脚注の参照）には印を付けない
    let mut note = run("", 1);
    note.note_ref = Some(NoteRef {
        id: 1,
        endnote: false,
    });
    let out = marked(
        vec![run("ab", 0), note, run("cd", 2)],
        vec![mark(Insert, 0, 4), mark(Format, 0, 4)],
    )
    .unwrap();
    assert_eq!(out.matches("<w:rPrChange ").count(), 2, "{out}");
    assert_eq!(out.matches("<w:ins ").count(), 2, "{out}");
}

#[test]
fn paragraph_property_only_change_keeps_the_runs() {
    // 読み込んだ削除のある段落（`w:r` がモデルのランより多い）の揃えだけ変える
    let del = "<w:del w:id=\"1\"><w:r><w:delText>c</w:delText></w:r></w:del>";
    let xml = format!("<w:p><w:r><w:t>a</w:t></w:r>{del}</w:p>");
    let o = para(0, vec![run("a", 0)]);
    let mut p = o.clone();
    p.props.align = Some(Align::Center);
    let out = save(&xml, &o, &p);
    assert!(out.contains(del) && out.contains("center"), "{out}");
    // 空の段落は開いてから pPr を入れる
    let o = para(0, vec![]);
    let mut p = o.clone();
    p.props.align = Some(Align::Center);
    let out = save("<w:p/>", &o, &p);
    assert!(
        parse_raw(out.as_bytes()).unwrap().kid("pPr").is_some(),
        "{out}"
    );
}

#[test]
fn stale_source_index_is_written_as_new() {
    let xml = b"<w:body><w:p/><w:p/></w:body>";
    let body = parse_raw(xml).unwrap();
    let orig = [Block::Paragraph(para(0, vec![]))];
    let now = [Block::Paragraph(para(1, vec![run("n", 0)]))];
    let dec = Decisions::default();
    let out = blocks_xml(xml, "w:", "doc", &body.kids, &orig, &now, &dec, &[]).unwrap();
    assert!(text(out).contains(">n</w:t>"));
    // XML の子より多い元の本文があっても、XML に無い番号は新しい段落
    let two = [orig[0].clone(), orig[0].clone()];
    let out = blocks_xml(xml, "w:", "doc", &body.kids[..1], &two, &now, &dec, &[]).unwrap();
    assert!(text(out).contains(">n</w:t>"));
    assert!(
        body_xml(
            b"<w:document><w:body><w:p/></w:body></w:document>",
            "doc",
            &[],
            &[],
            &dec,
            &[]
        )
        .is_err()
    );
}

fn table(rows: &[&[usize]]) -> Table {
    Table {
        rows: rows
            .iter()
            .enumerate()
            .map(|(i, cells)| TableRow {
                cells: cells
                    .iter()
                    .map(|&n| vec![Block::Paragraph(para(n, vec![]))])
                    .collect(),
                cell_from: (0..cells.len()).map(|c| vec![(i, c)]).collect(),
                source: src(i),
                ..Default::default()
            })
            .collect(),
        layout: TableLayout::default(),
        source: src(0),
    }
}

fn save_table(xml: &str, o: &Table, t: &Table) -> String {
    let raw = parse_raw(xml.as_bytes()).unwrap();
    let dec = Decisions::default();
    text(table_xml(xml.as_bytes(), "w:", "doc", t, Some((o, &raw)), &dec).unwrap())
}

#[test]
fn a_changed_table_keeps_its_own_settings() {
    let tc = "<w:tc><w:tcPr><w:noWrap/></w:tcPr><w:p/></w:tc>";
    let head = "<w:tbl><w:tblPr><w:tblStyle w:val=\"S\"/></w:tblPr>";
    let one = format!("{head}<w:tr w:rsidR=\"1\">{tc}</w:tr></w:tbl>");
    let mut o = table(&[&[1]]);
    assert_eq!(save_table(&one, &o, &o), one);
    // 行を足しても、元の行と表の設定は元のバイト列
    let mut t = o.clone();
    t.rows.push(TableRow {
        cells: vec![vec![]],
        ..Default::default()
    });
    let out = save_table(&one, &o, &t);
    assert!(
        out.starts_with(&one[..one.len() - "</w:tbl>".len()]),
        "{out}"
    );
    assert_eq!(out.matches("<w:tr").count(), 2);
    // 行の元が引けなければ新しい行として書く
    let mut t = o.clone();
    t.rows[0].source = src(5);
    assert_eq!(save_table(&one, &o, &t).matches("rsidR").count(), 0);
    // XML のセルの数がモデルと合わなければ断る
    o.rows[0].cell_from.push(vec![(0, 1)]);
    o.rows[0].cells.push(vec![]);
    let raw = parse_raw(one.as_bytes()).unwrap();
    let dec = Decisions::default();
    assert!(table_xml(one.as_bytes(), "w:", "doc", &o, Some((&o, &raw)), &dec).is_err());
}

#[test]
fn new_table_widths_and_cell_paragraphs() {
    let mut t = table(&[&[0, 0]]);
    t.rows[0].cells[1].clear();
    let dec = Decisions::default();
    let out = text(table_xml(b"", "w:", "doc", &t, None, &dec).unwrap());
    assert!(out.contains("<w:gridCol w:w=\"4500\"/>"), "{out}");
    // 段落で終わるセルには足さず、空のセルにだけ足す
    assert_eq!(out.matches("<w:p/>").count(), 1, "{out}");
    assert!(!out.contains("</w:p><w:p/>"), "{out}");
}

#[test]
fn markers_and_characters_survive_resolving() {
    let xml = b"<w:ins><w:bookmarkStart w:id=\"1\"/><w:r/></w:ins>";
    let root = parse_raw(xml).unwrap();
    assert_eq!(markers(xml, &root), b"<w:bookmarkStart w:id=\"1\"/>");
    // ランの分け方と元が違っても、文字と書式が同じなら同じ
    let one = para(0, vec![run("ab", 0)]);
    let two = para(0, vec![run("a", 1), run("b", 2)]);
    assert_eq!(formatted_chars(&one), formatted_chars(&two));
    assert_eq!(formatted_chars(&one).len(), 2);
    let mut img = two.clone();
    img.runs[0].new_image = Some(NewImage {
        id: 1,
        ext: "png".into(),
        bytes: vec![],
        cx: 1,
        cy: 1,
        wrap: None,
    });
    assert_eq!(formatted_chars(&one), formatted_chars(&img));
}

#[test]
fn rpr_change_goes_into_the_run() {
    let inject = |run: &str, pfx: &str| text(inject_rpr_change(run.into(), pfx, "C"));
    assert_eq!(
        inject("<w:x/><w:r><w:t/></w:r>", "w:"),
        "<w:x/><w:r><w:rPr>C</w:rPr><w:t/></w:r>"
    );
    assert_eq!(inject("<r><t/></r>", ""), "<r><rPr>C</rPr><t/></r>");
}

#[test]
fn text_in_a_formula_paragraph_is_not_rewritten() {
    let xml =
        "<w:p><m:oMath><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num></m:f></m:oMath></w:p>";
    let raw = parse_raw(xml.as_bytes()).unwrap();
    let o = para(0, vec![run("a/", 0)]);
    let dec = Decisions::default();
    let sib = Siblings {
        removed: &[],
        decisions: &dec,
        orig: &[],
        raw: &[],
        now: &[],
        index: None,
        scan: None,
    };
    let p = para(0, vec![run("a/b", 0)]);
    let got = paragraph_xml(xml.as_bytes(), "w:", &p, Some((&o, &raw)), sib);
    assert!(matches!(got, Err(SaveError::Unsupported(_))));
}
