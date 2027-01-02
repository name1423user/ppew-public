//! 本文・番号・ヘッダーフッター・縦書きの描画命令の座標を固定する（ミュータント検査の抜け）。
use ppew_core::display_list::{DisplayItem, DisplayList};
use ppew_wml::model::*;
use ppew_wml::page_display::{
    BodyLayout, layout_body, layout_body_with, page_cells, page_display, paginate_body,
};
use ppew_wml::revisions::RevisionView;
use ppew_wml::{edit::Pos, pagination::CaretMap};

fn run(text: &str) -> Run {
    Run {
        text: text.into(),
        ..Default::default()
    }
}

fn para(runs: Vec<Run>, props: ParaProps) -> Block {
    Block::Paragraph(Paragraph {
        runs: runs.into(),
        props,
        ..Default::default()
    })
}

fn plain(text: &str) -> Block {
    para(vec![run(text)], ParaProps::default())
}

/// 10pt の A4（余白 72pt、版面の幅 451.3pt）。
fn doc(body: Vec<Block>) -> Document {
    Document {
        default_size: Some(20),
        body,
        ..Default::default()
    }
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.01, "{a} != {b}");
}

fn first_page(b: &BodyLayout) -> DisplayList {
    page_display(b, &paginate_body(b)[0])
}

/// 描いた文字の（文字, 左端, ベースライン, 大きさ, 命令の順番）。
fn texts(dl: &DisplayList) -> Vec<(String, f32, f32, f32, usize)> {
    dl.items
        .iter()
        .enumerate()
        .filter_map(|(n, i)| match i {
            DisplayItem::Glyphs {
                text,
                origin,
                glyphs,
                size,
                ..
            } => Some((
                text.clone(),
                origin.x + glyphs[0].x,
                origin.y + glyphs[0].y,
                *size,
                n,
            )),
            _ => None,
        })
        .collect()
}

/// 本文の `block` 番目の1行目の（高さ, ベースライン）。
fn line(b: &BodyLayout, block: usize) -> (f32, f32) {
    let gl = b.glyphs[block].as_ref().unwrap();
    (gl.para.heights[0], gl.lines[0].baseline)
}

fn numbered(mut d: Document, level: u32) -> Document {
    d.numbering = Numbering {
        abstracts: vec![AbstractNum {
            id: 0,
            levels: (0..2)
                .map(|level| NumLevel {
                    level,
                    start: 1,
                    fmt: "decimal".into(),
                    text: "1.".into(),
                })
                .collect(),
        }],
        nums: vec![Num {
            id: 1,
            abstract_id: 0,
        }],
        ..Default::default()
    };
    for b in &mut d.body {
        if let Block::Paragraph(p) = b {
            p.numbering = Some(NumRef { num_id: 1, level });
        }
    }
    d
}

#[test]
fn label_takes_run_size_and_level_indent() {
    let big = Run {
        size: Some(40),
        ..run("あ")
    };
    let d = numbered(doc(vec![para(vec![big], ParaProps::default())]), 1);
    let t = texts(&first_page(&layout_body(&d)));
    // 2段目: 字下げ 72pt、ぶら下げ 18pt。記号はランの大きさ（20pt）。
    assert_eq!(t[0].3, 20.0);
    near(t[0].1, 72.0 + 72.0 - 18.0);
}

#[test]
fn label_keeps_paragraph_indent_when_either_is_set() {
    let x = |props: ParaProps| {
        let d = numbered(doc(vec![para(vec![run("あ")], props)]), 0);
        texts(&first_page(&layout_body(&d)))[0].1
    };
    near(
        x(ParaProps {
            left: Some(1000),
            ..Default::default()
        }),
        122.0,
    );
    near(
        x(ParaProps {
            first_line: Some(400),
            ..Default::default()
        }),
        92.0,
    );
}

#[test]
fn footnote_is_matched_by_id_and_kind() {
    let reference = Run {
        note_ref: Some(NoteRef {
            id: 1,
            endnote: false,
        }),
        ..Default::default()
    };
    let mut d = doc(vec![para(vec![run("あ"), reference], ParaProps::default())]);
    let note = |id, text: &str| Footnote {
        id,
        endnote: false,
        blocks: vec![plain(text)],
        source: Default::default(),
    };
    d.footnotes = vec![note(2, "別"), note(1, "注")];
    let t = texts(&first_page(&layout_body(&d)));
    assert_eq!(t.last().unwrap().0, "注");
}

fn with_picture(align: Align, wrap: Wrap) -> DisplayList {
    let mut d = doc(vec![para(
        vec![run("あ")],
        ParaProps {
            left: Some(1000),
            align: Some(align),
            ..Default::default()
        },
    )]);
    d.media.insert("/word/media/a.png".into(), vec![1u8].into());
    d.images = vec![Image {
        crop: [0; 4],
        rel_id: None,
        wrap,
        size: Some((1_270_000, 635_000)),
        offset: None,
        part: Some("/word/media/a.png".into()),
        placement: ImagePlacement::Floating,
        source: Default::default(),
    }];
    if let Block::Paragraph(p) = &mut d.body[0] {
        p.images = vec![0];
    }
    first_page(&layout_body(&d))
}

fn picture(dl: &DisplayList) -> (usize, f32) {
    dl.items
        .iter()
        .enumerate()
        .find_map(|(n, i)| match i {
            DisplayItem::Image { origin, .. } => Some((n, origin.x)),
            _ => None,
        })
        .unwrap()
}

#[test]
fn flowing_picture_follows_alignment_inside_indent() {
    // 空きは 451.3 - 字下げ 50 - 図 100 = 301.3。
    near(
        picture(&with_picture(Align::Right, Wrap::TopAndBottom)).1,
        72.0 + 50.0 + 301.3,
    );
    near(
        picture(&with_picture(Align::Center, Wrap::TopAndBottom)).1,
        72.0 + 50.0 + 150.65,
    );
}

#[test]
fn flowing_and_front_pictures_are_drawn_after_text() {
    for wrap in [Wrap::TopAndBottom, Wrap::InFront] {
        let dl = with_picture(Align::Left, wrap);
        assert!(picture(&dl).0 > texts(&dl)[0].4);
    }
}

fn hf_doc() -> Document {
    let part = |kind: HeaderFooterKind, part: &str, blocks| HeaderFooter {
        kind,
        scope: HeaderFooterScope::Default,
        blocks,
        wrapped: vec![],
        source: Source {
            part: part.into(),
            index: 0,
        },
    };
    let mut d = doc(vec![plain("本")]);
    d.sections = vec![Section {
        margins: Some([1440, 1000, 1440, 1440]),
        header_distance: Some(400),
        footer_distance: Some(600),
        columns: 1,
        ..Default::default()
    }];
    let right = ParaProps {
        align: Some(Align::Right),
        ..Default::default()
    };
    let indented = || ParaProps {
        left: Some(200),
        ..Default::default()
    };
    d.headers_footers = vec![
        part(
            HeaderFooterKind::Header,
            "h",
            vec![para(vec![run("頭")], right)],
        ),
        part(
            HeaderFooterKind::Footer,
            "f",
            vec![
                para(vec![run("一")], indented()),
                para(vec![run("二")], indented()),
            ],
        ),
    ];
    d
}

#[test]
fn header_and_footer_positions() {
    let b = layout_body(&hf_doc());
    let (h, base) = line(&b, 0);
    let t = texts(&first_page(&b));
    let of = |s: &str| t.iter().find(|t| t.0 == s).unwrap();
    // 版面の幅 595.3 - 50 - 72。右揃えの 10pt の字。
    near(of("頭").1, 72.0 + 473.3 - 10.0);
    near(of("頭").2, 20.0 + base);
    let top = 841.9 - 30.0 - h * 2.0;
    near(of("一").1, 72.0 + 10.0);
    near(of("二").1, 72.0 + 10.0);
    near(of("一").2, top + base);
    near(of("二").2, top + h + base);
}

fn note_ref() -> Run {
    Run {
        note_ref: Some(NoteRef {
            id: 1,
            endnote: false,
        }),
        ..Default::default()
    }
}

#[test]
fn note_number_is_superscript_and_pushes_following_runs() {
    let big = Run {
        size: Some(40),
        ..run("いう")
    };
    let d = doc(vec![para(
        vec![run("あ"), note_ref(), big],
        ParaProps::default(),
    )]);
    let b = layout_body(&d);
    let dl = first_page(&b);
    let t = texts(&dl);
    let (mark, body) = (&t[0], &t[1..]);
    assert_eq!((mark.0.as_str(), body[0].0.as_str()), ("1", "あ"));
    near(mark.1, 82.0);
    // 上付き: 小さく、本文のベースラインより上。
    assert!(mark.3 < 10.0 && mark.2 < body[0].2, "{mark:?}");
    let width: f32 = dl
        .items
        .iter()
        .find_map(|i| match i {
            DisplayItem::Glyphs { text, glyphs, .. } if text == "1" => Some(glyphs[0].advance),
            _ => None,
        })
        .unwrap();
    near(body[1].1, 82.0 + width);
}

#[test]
fn note_number_alone_sits_at_first_line_indent() {
    let props = ParaProps {
        first_line: Some(400),
        ..Default::default()
    };
    let d = doc(vec![para(vec![note_ref()], props.clone())]);
    let t = texts(&first_page(&layout_body(&d)));
    near(t[0].1, 92.0);
    // 2行目以降は1行目の字下げを使わない。
    let d = doc(vec![para(vec![run("あ\n\n"), note_ref()], props)]);
    let t = texts(&first_page(&layout_body(&d)));
    let mark = t.iter().find(|t| t.0 == "1").unwrap();
    near(mark.1, 72.0);
}

#[test]
fn cell_height_includes_paragraph_spacing() {
    let height = |props: ParaProps| {
        let d = doc(vec![Block::Table(Table {
            rows: vec![TableRow {
                cells: vec![vec![para(vec![run("あ")], props)]],
                ..Default::default()
            }],
            ..Default::default()
        })]);
        let b = layout_body(&d);
        page_cells(&b, &paginate_body(&b)[0])[0].rect.height
    };
    let spaced = ParaProps {
        before: Some(100),
        after: Some(200),
        ..Default::default()
    };
    near(height(spaced) - height(ParaProps::default()), 15.0);
}

/// 縦書きの描画命令の（文字, 回転の原点 or 字の原点, 字の位置, バイト範囲）。
type Vert = (
    String,
    bool,
    (f32, f32),
    Vec<(f32, f32)>,
    Vec<std::ops::Range<usize>>,
);

fn vertical(dl: &DisplayList) -> Vec<Vert> {
    let mut turned = None;
    let mut out = vec![];
    for i in &dl.items {
        match i {
            DisplayItem::PushTransform(a) => turned = Some((a.0[4], a.0[5])),
            DisplayItem::Pop => turned = None,
            DisplayItem::Glyphs {
                text,
                origin,
                glyphs,
                ..
            } => out.push((
                text.clone(),
                turned.is_some(),
                turned.unwrap_or((origin.x, origin.y)),
                glyphs.iter().map(|g| (g.x, g.y)).collect(),
                glyphs.iter().map(|g| g.text_range.clone()).collect(),
            )),
            _ => {}
        }
    }
    out
}

#[test]
fn vertical_parts_are_placed_down_the_column() {
    let b = layout_body_with(&doc(vec![plain("AあいBC")]), true);
    let (h, _) = line(&b, 0);
    let gl = b.glyphs[0].as_ref().unwrap();
    let x: Vec<f32> = gl.lines[0]
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .map(|g| g.x)
        .collect();
    let center = 595.3 - 72.0 - h / 2.0;
    let v = vertical(&first_page(&b));
    assert_eq!(v.len(), 3);
    let (_, rot, at, glyphs, ranges) = &v[1];
    assert!(!rot);
    near(at.0, center - 5.0);
    near(at.1, 72.0 + x[1]);
    near(glyphs[0].1, 8.8);
    near(glyphs[1].1, 18.8);
    assert_eq!(ranges, &[0..3, 3..6]);
    let (text, rot, at, glyphs, ranges) = &v[2];
    assert!(*rot && text == "BC");
    near(at.0, center - 3.5);
    near(at.1, 72.0 + x[3]);
    near(glyphs[0].0, 0.0);
    near(glyphs[1].0, x[4] - x[3]);
    assert_eq!(ranges, &[0..1, 1..2]);
}

#[test]
fn vertical_labels_and_columns() {
    let d = numbered(doc(vec![plain("あ"), plain("い")]), 0);
    let b = layout_body_with(&d, true);
    let (h, _) = line(&b, 0);
    let v = vertical(&first_page(&b));
    let got: Vec<&str> = v.iter().map(|v| v.0.as_str()).collect();
    assert_eq!(got, ["1", ".", "あ", "1", ".", "い"]);
    for (i, block) in [(0, 0), (3, 1)] {
        let center = 595.3 - 72.0 - h * block as f32 - h / 2.0;
        // 記号は 36 - 18 = 18pt 下。
        near(v[i].2.0, center - 3.5);
        near(v[i].2.1, 72.0 + 18.0);
        near(v[i + 1].2.0, center - 5.0);
        let first = b.glyphs[block].as_ref().unwrap().lines[0].runs[0].glyphs[0].x;
        near(v[i + 2].2.0, center - 5.0);
        near(v[i + 2].2.1, 72.0 + 36.0 + first);
    }
}

#[test]
fn vertical_part_ranges_start_at_their_own_text() {
    let b = layout_body_with(&doc(vec![plain("AB-CD")]), true);
    let v = vertical(&first_page(&b));
    let got: Vec<_> = v.iter().map(|v| (v.0.as_str(), v.4.clone())).collect();
    assert_eq!(
        got,
        [
            ("AB", vec![0..1, 1..2]),
            ("-", std::iter::once(0..1).collect()),
            ("CD", vec![0..1, 1..2]),
        ]
    );
}

fn new_page_sections(mut d: Document) -> Document {
    d.sections = vec![
        Section {
            columns: 1,
            ..Default::default()
        };
        2
    ];
    // 1つ目の節は、同じ `source` の段落（先頭）で終わる。
    let source = Source {
        part: "d".into(),
        index: 0,
    };
    d.sections[0].source = source.clone();
    if let Block::Paragraph(p) = &mut d.body[0] {
        p.source = source;
    }
    d
}

#[test]
fn next_page_section_with_the_same_paper_starts_a_new_page() {
    let d = new_page_sections(doc(vec![plain("一"), plain("二")]));
    assert_eq!(paginate_body(&layout_body(&d)).len(), 2);
}

#[test]
fn footnotes_stay_with_their_reference_in_the_second_section() {
    let refer = |id| Run {
        note_ref: Some(NoteRef { id, endnote: false }),
        ..Default::default()
    };
    let mut d = new_page_sections(doc(vec![
        para(vec![run("あ"), refer(1)], ParaProps::default()),
        para(vec![run("い"), refer(2)], ParaProps::default()),
    ]));
    d.footnotes = [(1, "甲"), (2, "乙")]
        .map(|(id, text)| Footnote {
            id,
            endnote: false,
            blocks: vec![plain(text)],
            source: Default::default(),
        })
        .into();
    let b = layout_body(&d);
    let pages = paginate_body(&b);
    let second = texts(&page_display(&b, &pages[1]));
    assert!(second.iter().any(|t| t.0 == "乙"), "{second:?}");
    assert!(second.iter().all(|t| t.0 != "甲"), "{second:?}");
}

#[test]
fn first_page_header_is_not_also_the_default_header() {
    let mut d = hf_doc();
    d.headers_footers.truncate(1);
    d.sections[0].header_footer_refs = vec![HeaderFooterRef {
        kind: HeaderFooterKind::Header,
        scope: HeaderFooterScope::First,
        part: Some("h".into()),
        rel_id: String::new(),
    }];
    let b = layout_body(&d);
    let scopes: Vec<_> = b.sections[0]
        .header_footers
        .iter()
        .map(|h| h.scope.clone())
        .collect();
    assert_eq!(scopes, [HeaderFooterScope::First]);
}

#[test]
fn caret_after_a_page_field_longer_than_its_saved_value() {
    let field = Run {
        field: Some(FieldMark {
            id: 0,
            instr: "PAGE".into(),
            cached: "1".into(),
        }),
        ..run("1")
    };
    let mut d = doc(vec![para(vec![field, run("後")], ParaProps::default())]);
    d.sections = vec![Section {
        columns: 1,
        page_start: Some(10),
        ..Default::default()
    }];
    let b = layout_body(&d);
    let t = texts(&first_page(&b));
    assert_eq!(t[0].0, "10後");
    let laid = paginate_body(&b);
    let map = CaretMap::new(&d, &b, &laid, RevisionView::Final);
    let x = |offset| map.caret(Pos { block: 0, offset }).unwrap().1.x;
    // 「後」の前のキャレットは、2桁ぶんの後ろ。
    let advance: f32 = b.glyphs[0].as_ref().unwrap().lines[0]
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .take(2)
        .map(|g| g.advance)
        .sum();
    near(x(1) - x(0), advance);
}
