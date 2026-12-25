//! 揃えと上付き・下付きの配置（WR-M3-11b-4c）。10pt の全角は幅 10pt。
use ppew_core::display_list::{DisplayItem, PathEl};
use ppew_wml::edit::Pos;
use ppew_wml::model::{Align, Block, Document, Paragraph, Run, VertAlign};
use ppew_wml::page_display::{layout_body_view, page_display, paginate_body};
use ppew_wml::pagination::{CaretMap, Fonts, GlyphLayout, ParaFormat, layout_glyphs};
use ppew_wml::revisions::RevisionView;

fn run(text: &str, vert_align: Option<VertAlign>) -> Run {
    Run {
        text: text.into(),
        size: Some(20),
        vert_align,
        ..Default::default()
    }
}

fn lay(text: &str, width: f32, align: Align, first_line: f32) -> GlyphLayout {
    let fmt = ParaFormat {
        align,
        first_line,
        ..Default::default()
    };
    let mut f = Fonts::default();
    layout_glyphs(&mut f, &[run(text, None)], 10.0, width, &fmt)
}

/// 行ごとのグリフの（左端, 送り）。
fn xs(l: &GlyphLayout, line: usize) -> Vec<(f32, f32)> {
    l.lines[line]
        .runs
        .iter()
        .flat_map(|r| &r.glyphs)
        .map(|g| (g.x, g.advance))
        .collect()
}

fn near(got: Vec<(f32, f32)>, want: &[(f32, f32)]) {
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (g, w) in got.iter().zip(want) {
        assert!(
            (g.0 - w.0).abs() < 0.01 && (g.1 - w.1).abs() < 0.01,
            "{got:?}"
        );
    }
}

#[test]
fn align_positions_glyphs() {
    let t = "あいうえお";
    let l = lay(t, 35.0, Align::Center, 0.0);
    near(xs(&l, 0), &[(2.5, 10.0), (12.5, 10.0), (22.5, 10.0)]);
    near(xs(&l, 1), &[(7.5, 10.0), (17.5, 10.0)]);
    let l = lay(t, 35.0, Align::Right, 0.0);
    near(xs(&l, 0), &[(5.0, 10.0), (15.0, 10.0), (25.0, 10.0)]);
    near(xs(&l, 1), &[(15.0, 10.0), (25.0, 10.0)]);
    // 両端揃えは最後の行を左に残す。
    let l = lay(t, 35.0, Align::Justify, 0.0);
    near(xs(&l, 0), &[(0.0, 12.5), (12.5, 12.5), (25.0, 10.0)]);
    near(xs(&l, 1), &[(0.0, 10.0), (10.0, 10.0)]);
    let l = lay(t, 35.0, Align::Distribute, 0.0);
    near(xs(&l, 1), &[(0.0, 25.0), (25.0, 10.0)]);
    near(
        xs(&lay("あ", 30.0, Align::Distribute, 0.0), 0),
        &[(10.0, 10.0)],
    );
    // 1行目の字下げの内側で揃える。
    let l = lay("あ", 50.0, Align::Center, 10.0);
    near(xs(&l, 0), &[(25.0, 10.0)]);
}

#[test]
fn justify_latin_widens_only_spaces() {
    let left = lay("ab cd efghij", 45.0, Align::Left, 0.0);
    let just = lay("ab cd efghij", 45.0, Align::Justify, 0.0);
    assert_eq!(left.para.ranges, just.para.ranges);
    let (a, b) = (xs(&left, 0), xs(&just, 0));
    // "ab cd " の行: 2 番目（空白）だけが広がり、行末の空白の手前で右端に届く。
    assert_eq!(a.len(), 6);
    assert_eq!(a[..3].iter().map(|g| g.0).collect::<Vec<_>>(), {
        b[..3].iter().map(|g| g.0).collect::<Vec<_>>()
    });
    assert!((a[0].1 - b[0].1).abs() < 0.01 && b[2].1 > a[2].1 + 1.0);
    assert!((b[4].0 + b[4].1 - 45.0).abs() < 0.01, "{b:?}");
}

#[test]
fn super_and_subscript_shrink_and_shift() {
    let runs = [
        run("あ", None),
        run("い", Some(VertAlign::Superscript)),
        run("う", Some(VertAlign::Subscript)),
    ];
    let mut f = Fonts::default();
    let l = layout_glyphs(&mut f, &runs, 10.0, 100.0, &ParaFormat::default());
    let got: Vec<(f32, f32, f32)> = l.lines[0]
        .runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|g| (r.size, g.x, g.y)))
        .collect();
    let want = [(10.0, 0.0, 0.0), (6.5, 10.0, -3.5), (6.5, 16.5, 1.4)];
    assert_eq!(got.len(), 3);
    for (g, w) in got.iter().zip(want) {
        let d = (g.0 - w.0).abs() + (g.1 - w.1).abs() + (g.2 - w.2).abs();
        assert!(d < 0.01, "{got:?}");
    }
}

#[test]
fn caret_and_decorations_follow_alignment() {
    let mut d = Document::new_blank();
    let mut sup = run("い", Some(VertAlign::Superscript));
    sup.underline = true;
    let para = |runs| {
        let mut p = Paragraph {
            runs,
            ..Default::default()
        };
        p.props.align = Some(Align::Center);
        Block::Paragraph(p)
    };
    d.body = vec![para(vec![run("あ", None), sup].into()), para(vec![].into())];
    let b = layout_body_view(&d, false, RevisionView::AllMarkup);
    let l = paginate_body(&b);
    let m = CaretMap::new(&d, &b, &l, RevisionView::AllMarkup);
    let (left, width) = (b.geo.margins[3], b.geo.column_width());
    let start = left + (width - 16.5) / 2.0;
    let pos = |block, offset| Pos { block, offset };
    let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} != {b}");
    let r = m.caret(pos(0, 1)).expect("位置").1;
    near(r.x, start + 10.0);
    assert_eq!(m.hit(0, start + 15.0, r.y + 1.0), Some(pos(0, 2)));
    near(m.caret(pos(1, 0)).expect("空段落").1.x, left + width / 2.0);
    let line = page_display(&b, &l[0])
        .items
        .into_iter()
        .find_map(|i| match i {
            DisplayItem::Stroke { path, .. } => match path.0.as_slice() {
                [PathEl::MoveTo(a), PathEl::LineTo(z)] => Some((*a, *z)),
                _ => None,
            },
            _ => None,
        })
        .expect("下線");
    near(line.0.x, start + 10.0);
    near(line.1.x, start + 16.5);
    let base = b.geo.margins[0] + b.glyphs[0].as_ref().expect("段落").lines[0].baseline;
    near(line.0.y, base - 3.5 + 6.5 * 0.12);
}

/// 書式だけが違う隣のランは、それぞれの書式・文字・範囲を持つ（色だけ違うと先頭の色になっていた）。
#[test]
fn glyph_runs_split_where_run_format_differs() {
    type Got = (String, String, bool, bool, bool, bool);
    type Case = (&'static str, fn(&mut Run));
    let cases: [Case; 4] = [
        ("color", |r| r.color = Some("0000FF".into())),
        ("font", |r| r.font = Some("MS Mincho".into())),
        ("bold", |r| r.bold = true),
        ("italic", |r| r.italic = true),
    ];
    for (name, set) in cases {
        let mut runs = [run("ab", None), run("cd", None), run("ef", None)];
        set(&mut runs[1]);
        let mut f = Fonts::default();
        let l = layout_glyphs(&mut f, &runs, 10.0, 500.0, &ParaFormat::default());
        let got: Vec<Got> = l.lines[0]
            .runs
            .iter()
            .map(|r| {
                let ranges: Vec<_> = r
                    .glyphs
                    .iter()
                    .map(|g| &r.text[g.text_range.clone()])
                    .collect();
                (
                    ranges.concat(),
                    r.text.clone(),
                    r.color.is_some(),
                    r.font.is_some(),
                    r.bold,
                    r.italic,
                )
            })
            .collect();
        let plain = |t: &str| (t.to_string(), t.to_string(), false, false, false, false);
        let mid = (
            "cd".to_string(),
            "cd".to_string(),
            name == "color",
            name == "font",
            name == "bold",
            name == "italic",
        );
        assert_eq!(got, [plain("ab"), mid, plain("ef")], "{name}");
    }
}
