//! 描画命令の座標と行分けの数値固定テスト（ミュータント検査の抜け: column_items・push_marks・
//! push_spans・picture_items・pagination/lines.rs）。
use ppew_core::display_list::{DisplayItem, DisplayList, PathEl};
use ppew_core::model::Color;
use ppew_wml::edit::Pos;
use ppew_wml::model::{
    Align, Block, Document, Footnote, Image, ImagePlacement, NoteRef, Paragraph, RevisionKind,
    RevisionMark, Run, Source, Table, TableRow, VertAlign, Wrap,
};
use ppew_wml::page_display::{
    BodyLayout, layout_body, layout_body_view, page_display, paginate_body,
};
use ppew_wml::pagination::{CaretMap, Fonts, GlyphLayout, ParaFormat, layout_glyphs};
use ppew_wml::revisions::RevisionView;

/// 上余白（A4・25.4mm の既定）。左余白も同じ。
const M: f32 = 72.0;
const BOTTOM: f32 = 841.9 - 72.0;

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

fn doc(paras: Vec<Paragraph>) -> Document {
    Document {
        default_size: Some(20), // 10pt
        body: paras.into_iter().map(Block::Paragraph).collect(),
        ..Default::default()
    }
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.01, "{a} != {b}");
}

fn pages(d: &Document) -> (BodyLayout, Vec<DisplayList>) {
    let body = layout_body(d);
    let dl = paginate_body(&body)
        .iter()
        .map(|p| page_display(&body, p))
        .collect();
    (body, dl)
}

/// 描いた文字と、原点の x・ベースライン。
fn texts(dl: &DisplayList) -> Vec<(String, f32, f32)> {
    dl.items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { origin, text, .. } => Some((text.clone(), origin.x, origin.y)),
            _ => None,
        })
        .collect()
}

/// 線の (x0, x1, y, 色)。四角の罫線は左上の辺になる。
fn strokes(dl: &DisplayList) -> Vec<(f32, f32, f32, Color)> {
    dl.items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Stroke { path, paint, .. } => match (path.0[0], path.0[1], paint) {
                (
                    PathEl::MoveTo(a),
                    PathEl::LineTo(b),
                    ppew_core::display_list::Paint::Solid(c),
                ) => Some((a.x, b.x, a.y, *c)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn glyphs_of(body: &BodyLayout, block: usize) -> &GlyphLayout {
    body.glyphs[block].as_ref().unwrap()
}

#[test]
fn space_before_is_skipped_only_at_page_top_and_lines_and_table_stack() {
    let mut top = para(vec![run("一")]);
    top.props.before = Some(200); // 10pt
    let mut long = para(vec![run(&"あ".repeat(100))]); // 45 字で折り返して 3 行
    long.props.before = Some(200);
    let mut d = doc(vec![top, long]);
    d.body.push(Block::Table(Table {
        rows: vec![TableRow {
            cells: vec![vec![Block::Paragraph(para(vec![run("表")]))]],
            ..Default::default()
        }],
        ..Default::default()
    }));
    let (body, dl) = pages(&d);
    let lg = &glyphs_of(&body, 1).lines[0];
    let h = glyphs_of(&body, 1).para.heights.clone();
    assert_eq!(h.len(), 3);
    let t = texts(&dl[0]);
    // ページの先頭は段落前の間隔を省く。
    near(t[0].2, M + glyphs_of(&body, 0).lines[0].baseline);
    let h0: f32 = glyphs_of(&body, 0).para.heights[0];
    // 1段落目の高さ（配置上は前の間隔を含む）の後ろに、10pt あけて積む。
    let second = M + 10.0 + h0 + 10.0;
    near(t[1].2, second + lg.baseline);
    near(t[2].2, second + h[0] + lg.baseline);
    near(t[3].2, second + h[0] + h[1] + lg.baseline);
    near(strokes(&dl[0])[0].2, second + h.iter().sum::<f32>());
}

#[test]
fn footnote_marks_sit_on_the_text_baseline_and_note_lines_stack() {
    let reference = Run {
        note_ref: Some(NoteRef {
            id: 1,
            endnote: false,
        }),
        ..Default::default()
    };
    let mut d = doc(vec![
        para(vec![run("前")]),
        para(vec![run("あ"), reference]),
    ]);
    d.footnotes = vec![Footnote {
        id: 1,
        endnote: false,
        blocks: doc(vec![para(vec![run(&"注".repeat(100))])]).body,
        source: Default::default(),
    }];
    let (body, dl) = pages(&d);
    let t = texts(&dl[0]);
    assert_eq!(t[1].0, "1", "{t:?}");
    // 番号の原点のベースラインは本文と同じ（上付きのずれはグリフの y が持つ）。
    near(t[1].2, t[2].2);
    near(t[1].1, M + 10.0);
    let note = &body.note_glyphs[0];
    let h = &note.para.heights;
    assert!(h.len() >= 3, "{h:?}");
    let col = &paginate_body(&body)[0].columns[0];
    // 脚注の上には区切り線の行がある（左余白から 2 インチ）。
    let sep = col.notes_h - h.iter().sum::<f32>();
    assert!((10.0..30.0).contains(&sep), "{sep}");
    let line_y = BOTTOM - col.notes_h + sep * 0.6;
    assert!(dl[0].items.iter().any(|i| matches!(i, DisplayItem::Fill { path, .. }
        if matches!(path.0.first(), Some(PathEl::MoveTo(p)) if (p.x - M).abs() < 0.01 && (p.y - line_y).abs() < 0.01))));
    let mut y = BOTTOM - col.notes_h + sep;
    // 脚注の 1 行目は番号と本文で 2 塊になりうるので、行ごとのベースラインだけ見る。
    let mut ys: Vec<f32> = t[3..].iter().map(|t| t.2).collect();
    ys.dedup();
    assert_eq!(ys.len(), h.len());
    for (j, got) in ys.iter().enumerate() {
        near(*got, y + note.lines[j].baseline);
        y += h[j];
    }
}

#[test]
fn revision_lines_have_their_own_height_color_and_extent() {
    let mark = |kind, start, end, text: &str| RevisionMark {
        id: 1,
        kind,
        author: "a".into(),
        date: String::new(),
        start,
        end,
        text: text.into(),
        old_format: None,
        old_style: None,
    };
    let mut p = para(vec![run("あいう")]);
    // 「あい」を挿入し、そのすぐ後ろの「え」を削除。
    p.revisions = vec![
        mark(RevisionKind::Insert, 0, 2, ""),
        mark(RevisionKind::Delete, 2, 2, "え"),
    ];
    let mut d = doc(vec![p]);
    d.default_size = Some(40); // 20pt
    let body = layout_body_view(&d, false, RevisionView::AllMarkup);
    let dl = page_display(&body, &paginate_body(&body)[0]);
    let base = M + glyphs_of(&body, 0).lines[0].baseline;
    let s = strokes(&dl);
    assert_eq!(s.len(), 2, "{s:?}");
    let (ins, del) = (s[0], s[1]);
    near(ins.0, M);
    near(ins.1, M + 40.0);
    near(ins.2, base + 20.0 * 0.12);
    assert_eq!(ins.3, Color::rgb(0, 90, 200));
    near(del.0, M + 40.0);
    near(del.1, M + 60.0);
    near(del.2, base - 20.0 * 0.3);
    assert_eq!(del.3, Color::rgb(200, 30, 30));
}

#[test]
fn underline_splits_where_the_baseline_shift_changes() {
    let part = |t, v| Run {
        underline: true,
        vert_align: Some(v),
        ..run(t)
    };
    let d = doc(vec![para(vec![
        part("あ", VertAlign::Superscript),
        part("い", VertAlign::Subscript),
    ])]);
    let (body, dl) = pages(&d);
    let base = M + glyphs_of(&body, 0).lines[0].baseline;
    let s = strokes(&dl[0]);
    assert_eq!(s.len(), 2, "{s:?}");
    // 字は 6.5pt。ずれは元の 10pt に対する比。
    near(s[0].2, base - 3.5 + 6.5 * 0.12);
    near(s[1].2, base + 1.4 + 6.5 * 0.12);
    near(s[0].1, M + 6.5);
    near(s[1].0, M + 6.5);
}

fn with_picture(d: &mut Document, at: &[usize]) {
    d.media.insert("/word/media/a.png".into(), vec![1u8].into());
    d.images = vec![Image {
        crop: [0; 4],
        rel_id: None,
        wrap: Wrap::Behind,
        size: Some((127_000, 127_000)),
        offset: None,
        part: Some("/word/media/a.png".into()),
        placement: ImagePlacement::Floating,
        source: Source::default(),
    }];
    for &i in at {
        let Block::Paragraph(p) = &mut d.body[i] else {
            panic!("paragraph")
        };
        p.images = vec![0];
    }
}

fn picture_ys(dl: &DisplayList) -> Vec<f32> {
    dl.items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Image { origin, .. } => Some(origin.y),
            _ => None,
        })
        .collect()
}

#[test]
fn floating_picture_follows_the_first_line_of_its_paragraph() {
    let spaced = |t: &str| {
        let mut p = para(vec![run(t)]);
        p.props.before = Some(200);
        p
    };
    let mut d = doc(vec![spaced("一"), spaced("二")]);
    with_picture(&mut d, &[0, 1]);
    let (body, dl) = pages(&d);
    let t = texts(&dl[0]);
    let got = picture_ys(&dl[0]);
    assert_eq!(got.len(), 2);
    near(got[0], M);
    near(got[1], t[1].2 - glyphs_of(&body, 1).lines[0].baseline);
    assert!(got[1] > M + 20.0);
}

#[test]
fn picture_is_not_repeated_on_the_continuation_page() {
    let mut d = doc(vec![para(vec![run(&"あ".repeat(45 * 80))])]);
    with_picture(&mut d, &[0]);
    let (_, dl) = pages(&d);
    assert!(dl.len() >= 2);
    assert_eq!(picture_ys(&dl[0]).len(), 1);
    assert!(picture_ys(&dl[1]).is_empty());
}

fn lay(text: &str, width: f32, fmt: &ParaFormat) -> GlyphLayout {
    layout_glyphs(&mut Fonts::default(), &[run(text)], 10.0, width, fmt)
}

fn line_glyphs(l: &GlyphLayout, i: usize) -> Vec<(f32, f32)> {
    l.lines[i]
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .map(|g| (g.x, g.advance))
        .collect()
}

#[test]
fn run_color_keeps_all_three_channels() {
    let r = Run {
        color: Some("123456".into()),
        ..run("あ")
    };
    let l = layout_glyphs(
        &mut Fonts::default(),
        &[r],
        10.0,
        100.0,
        &ParaFormat::default(),
    );
    assert_eq!(l.lines[0].runs[0].color, Some(Color::rgb(0x12, 0x34, 0x56)));
}

#[test]
fn with_vertical_sets_the_flag() {
    assert!(Fonts::with_vertical(true).vertical);
}

#[test]
fn vertical_fonts_pick_vertical_glyph_forms() {
    let id = |mut f: Fonts| {
        let l = layout_glyphs(&mut f, &[run("ー")], 10.0, 100.0, &ParaFormat::default());
        l.lines[0].runs[0].glyphs[0].id
    };
    assert_ne!(id(Fonts::with_vertical(true)), id(Fonts::default()));
}

#[test]
fn every_line_has_the_same_line_relative_baseline() {
    let l = lay("あいうえ", 25.0, &ParaFormat::default());
    assert_eq!(l.lines.len(), 2);
    near(l.lines[1].baseline, l.lines[0].baseline);
    assert!(l.lines[0].baseline < l.para.heights[0]);
}

#[test]
fn blank_centered_first_line_counts_the_first_line_indent() {
    let fmt = |align| ParaFormat {
        first_line: 20.0,
        align,
        ..Default::default()
    };
    let left = line_glyphs(&lay(" ", 100.0, &fmt(Align::Left)), 0);
    let center = line_glyphs(&lay(" ", 100.0, &fmt(Align::Center)), 0);
    near(center[0].0 - left[0].0, (100.0 - 20.0) / 2.0);
}

#[test]
fn justify_widens_the_gap_between_latin_and_japanese() {
    let fmt = |align| ParaFormat {
        align,
        ..Default::default()
    };
    let left = line_glyphs(&lay("aaaaああああ", 48.0, &fmt(Align::Left)), 0);
    let just = line_glyphs(&lay("aaaaああああ", 48.0, &fmt(Align::Justify)), 0);
    assert_eq!((left.len(), just.len()), (6, 6));
    let extra: Vec<f32> = just.iter().zip(&left).map(|(j, l)| j.1 - l.1).collect();
    // 欧文どうしは広げず、欧文と和文の間と和文の字間を同じだけ広げる。
    near(extra[0], 0.0);
    near(extra[2], 0.0);
    assert!(extra[3] > 0.1, "{extra:?}");
    near(extra[3], extra[4]);
    near(just[5].0 + just[5].1, 48.0);
}

#[test]
fn caret_in_an_empty_centered_paragraph_counts_the_indent() {
    let mut p = para(vec![]);
    p.props.align = Some(Align::Center);
    p.props.first_line = Some(400); // 20pt
    let d = doc(vec![p]);
    let body = layout_body(&d);
    let laid = paginate_body(&body);
    let map = CaretMap::new(&d, &body, &laid, RevisionView::Final);
    let start = Pos {
        block: 0,
        offset: 0,
    };
    // 版面 451.3pt。字下げ 20pt の残りの中央。
    near(
        map.caret(start).unwrap().1.x,
        M + 20.0 + (451.3 - 20.0) / 2.0,
    );
}
