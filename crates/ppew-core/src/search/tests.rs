use super::*;
use crate::edit::{Change, History};
use crate::model::{
    Chart, ChartRef, ChartSeries, Emu, Geometry, Run, RunProps, Slide, SourceRef, Table, TableCell,
    TableRow, TextBody, Transform,
};

fn run(t: &str, bold: bool) -> Run {
    Run {
        text: t.into(),
        props: RunProps {
            bold,
            ..RunProps::default()
        },
    }
}

fn body(paras: &[&[Run]]) -> TextBody {
    TextBody {
        paragraphs: paras
            .iter()
            .map(|runs| Paragraph {
                runs: runs.to_vec(),
                ..Paragraph::default()
            })
            .collect(),
        ..TextBody::default()
    }
}

fn shape(id: u32, kind: ShapeKind) -> Shape {
    Shape {
        id,
        name: String::new(),
        transform: Transform::default(),
        kind,
        source: SourceRef {
            part: "/ppt/slides/slide1.xml".into(),
            path: vec![2, id],
        },
        inherited: false,
        hyperlink: None,
        placeholder: None,
    }
}

fn text(id: u32, paras: &[&[Run]]) -> Shape {
    shape(
        id,
        ShapeKind::Geometry(Geometry {
            text: Some(body(paras)),
            ..Geometry::default()
        }),
    )
}

fn cell(t: &str, merged: bool) -> TableCell {
    TableCell {
        text: body(&[&[run(t, false)]]),
        merged,
        ..TableCell::default()
    }
}

fn pres() -> Presentation {
    let table = shape(
        2,
        ShapeKind::Table(Table {
            style: None,
            band_row: false,
            first_row: false,
            column_widths: vec![Emu(1), Emu(1)],
            column_sources: vec![None, None],
            rows: vec![TableRow {
                height: Emu(1),
                cells: vec![cell("売上 Ｑ３", false), cell("q3", true)],
                source: None,
            }],
        }),
    );
    let chart = shape(
        3,
        ShapeKind::Chart(ChartRef {
            part: "/ppt/charts/chart1.xml".into(),
            chart: Some(Chart {
                title: Some("Q3 の売上".into()),
                categories: vec!["東".into(), "q3".into()],
                series: vec![ChartSeries {
                    name: "Ｑ３".into(),
                    ..ChartSeries::default()
                }],
                ..Chart::default()
            }),
        }),
    );
    let group = shape(
        4,
        ShapeKind::Group {
            child_rect: Default::default(),
            children: vec![text(5, &[&[run("forma", false)]])],
        },
    );
    let diagram = shape(
        6,
        ShapeKind::Diagram {
            children: vec![text(7, &[&[run("Forma", false)]])],
        },
    );
    let decor = Shape {
        inherited: true,
        ..text(8, &[&[run("FORMA", false)]])
    };
    let slide = |n: usize, shapes| Slide {
        shapes,
        source: SourceRef {
            part: format!("/ppt/slides/slide{n}.xml"),
            path: vec![],
        },
        ..Slide::default()
    };
    Presentation {
        slide_size: (Emu(1), Emu(1)),
        slides: vec![
            slide(
                1,
                vec![text(
                    1,
                    &[
                        &[run("Forma の", false), run("紹介 forma", true)],
                        &[run("ＦＯＲＭＡ", false)],
                    ],
                )],
            ),
            slide(2, vec![table, chart]),
            slide(3, vec![]),
            slide(4, vec![group, diagram, decor]),
        ],
        fonts_used: Vec::new(),
        layouts: Vec::new(),
        ..Presentation::default()
    }
}

fn text_hit(slide: usize, path: &[usize], cell: Option<(usize, usize)>, p: usize) -> Place {
    Place::Text {
        target: TextTarget {
            shape: ShapeAddr {
                slide,
                path: path.to_vec(),
            },
            cell,
        },
        paragraph: p,
    }
}

fn para_runs(pres: &Presentation, slide: usize, p: usize) -> Vec<(String, bool)> {
    let t = TextTarget {
        shape: ShapeAddr::top(slide, 0),
        cell: None,
    };
    text_body(pres, &t)
        .map(|b| {
            b.paragraphs[p]
                .runs
                .iter()
                .map(|r| (r.text.clone(), r.props.bold))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn search_finds_text_cells_labels_in_order() {
    let p = pres();
    let hits = find(&p, " FORMA ");
    let got: Vec<(usize, Place, Range<usize>, bool)> = hits
        .iter()
        .map(|h| (h.slide, h.place.clone(), h.range.clone(), h.editable))
        .collect();
    let f = "Forma の紹介 ".len();
    assert_eq!(
        got,
        vec![
            (0, text_hit(0, &[0], None, 0), 0..5, true),
            (0, text_hit(0, &[0], None, 0), f..f + 5, true),
            // 全角は元の文字列のバイト数で返す
            (0, text_hit(0, &[0], None, 1), 0..15, true),
            (3, text_hit(3, &[0, 0], None, 0), 0..5, true),
            // SmartArt の中とマスター由来は見つかるが置換できない
            (3, text_hit(3, &[1, 0], None, 0), 0..5, false),
            (3, text_hit(3, &[2], None, 0), 0..5, false),
        ]
    );
    assert_eq!(hit_slides(&hits), [0, 3]);

    let q3: Vec<(Place, bool)> = find(&p, "q3")
        .into_iter()
        .map(|h| (h.place, h.editable))
        .collect();
    let label = |label| Place::ChartLabel {
        shape: ShapeAddr::top(1, 1),
        label,
    };
    // 結合で隠れたセル（"q3"）は探さない
    assert_eq!(
        q3,
        vec![
            (text_hit(1, &[0], Some((0, 0)), 0), true),
            (label(ChartLabel::Title), false),
            (label(ChartLabel::Category(1)), false),
            (label(ChartLabel::Series(0)), false),
        ]
    );
    assert!(find(&p, "").is_empty());
    assert!(find(&p, " \u{3000}").is_empty());
    assert!(find(&p, "無い言葉").is_empty());
}

#[test]
fn search_spans_runs_and_paragraph_bounds() {
    let p = pres();
    // ランをまたいで当たる
    let h = find(&p, "の紹介");
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].range, "Forma ".len().."Forma の紹介".len());
    // 段落ちょうどの長さは当たり、1文字超えると当たらない
    assert_eq!(find(&p, "Forma の紹介 forma").len(), 1);
    assert!(find(&p, "Forma の紹介 formax").is_empty());
    // 段落をまたいでは当たらない
    assert!(find(&p, "forma\nＦ").is_empty());
}

#[test]
fn search_normalize_keeps_original_offsets() {
    // 小文字にすると2文字になる文字（İ）も、元の文字1つ分の範囲で返す
    assert_eq!(matches("aİb", "i"), vec![1..3]);
    assert_eq!(matches("aİb", "i\u{307}b"), vec![1..4]);
    assert_eq!(matches("Ａ　Ｂ", "a b"), vec![0..9]);
    assert_eq!(matches("aaaa", "aa"), vec![0..2, 2..4]);
    assert!(matches("", "a").is_empty());
}

#[test]
fn search_replace_one_keeps_runs() -> Result<(), EditError> {
    let mut p = pres();
    let mut h = History::new();
    // 「の紹」はランをまたぐ。先頭の文字のラン（太字でない）の書式になり、後ろのランは残りだけになる。
    let hit = find(&p, "の紹")[0].clone();
    let op = replace_op(&p, &hit, "を")?;
    h.apply(&mut p, op)?;
    assert_eq!(
        para_runs(&p, 0, 0),
        [
            ("Forma を".to_string(), false),
            ("介 forma".to_string(), true)
        ]
    );
    // 空に置き換えるとランが消える
    let hit = find(&p, "介 forma")[0].clone();
    let op = replace_op(&p, &hit, "")?;
    h.apply(&mut p, op)?;
    assert_eq!(para_runs(&p, 0, 0), [("Forma を".to_string(), false)]);
    assert_eq!(
        h.take_changes(),
        [Change::Shape {
            slide_part: "/ppt/slides/slide1.xml".into(),
            shape: SourceRef {
                part: "/ppt/slides/slide1.xml".into(),
                path: vec![2, 1],
            },
        }]
    );
    while h.undo(&mut p)? {}
    assert_eq!(p, pres());
    Ok(())
}

#[test]
fn search_replace_rejects_locked_labels_and_bad_ranges() {
    let p = pres();
    let hits = find(&p, "forma");
    let locked = hits.iter().find(|h| !h.editable).cloned();
    assert_eq!(
        locked.map(|h| replace_op(&p, &h, "x")),
        Some(Err(EditError::Locked(ShapeAddr {
            slide: 3,
            path: vec![1, 0]
        })))
    );
    let label = find(&p, "東")[0].clone();
    assert_eq!(replace_op(&p, &label, "西"), Err(EditError::WrongTarget));
    let mut bad = hits[0].clone();
    // 段落の終わりちょうどは通り、1バイト超えは断る
    let len = "Forma の紹介 forma".len();
    bad.range = len - 5..len;
    assert!(replace_op(&p, &bad, "x").is_ok());
    bad.range = len - 5..len + 1;
    assert_eq!(replace_op(&p, &bad, "x"), Err(EditError::BadOffset));
    // 文字の途中
    bad.range = "Forma ".len() + 1.."Forma の".len();
    assert_eq!(replace_op(&p, &bad, "x"), Err(EditError::BadOffset));
    bad.range = 3..3;
    assert_eq!(replace_op(&p, &bad, "x"), Err(EditError::BadOffset));
}

#[test]
fn edit_undo_search_replace_all_is_one_step() -> Result<(), EditError> {
    let mut p = pres();
    let orig = p.clone();
    let mut h = History::new();
    let ops = replace_all_ops(&p, "forma", "Slides")?;
    // 段落ごとに1つ（1段落目は2件をまとめる）。置換できない2件は入らない。
    assert_eq!(ops.len(), 3);
    h.apply_group(&mut p, ops)?;
    assert_eq!(
        para_runs(&p, 0, 0),
        [
            ("Slides の".to_string(), false),
            ("紹介 Slides".to_string(), true)
        ]
    );
    assert_eq!(para_runs(&p, 0, 1), [("Slides".to_string(), false)]);
    assert_eq!(find(&p, "forma").len(), 2);
    assert!(h.undo(&mut p)?);
    assert_eq!(p, orig);
    assert!(!h.can_undo());
    assert!(h.redo(&mut p)?);
    assert_eq!(find(&p, "slides").len(), 4);
    // 当たりが無ければ操作も履歴も増えない
    let none = replace_all_ops(&p, "無い言葉", "x")?;
    assert!(none.is_empty());
    h.apply_group(&mut p, none)?;
    assert!(h.can_undo());
    assert!(h.undo(&mut p)?);
    assert!(!h.can_undo());
    Ok(())
}

#[test]
fn search_replace_ranges_run_and_char_bounds() -> Result<(), EditError> {
    let p = Paragraph {
        runs: vec![run("ab", false), run("cd", true)],
        ..Paragraph::default()
    };
    let texts = |q: &Paragraph| q.runs.iter().map(|r| r.text.clone()).collect::<Vec<_>>();
    // 当たりがランの境目ちょうどから始まると、後ろのランにだけ入る（前のランの末尾に重ねて入れない）
    assert_eq!(
        texts(&replace_ranges(&p, std::slice::from_ref(&(2..3)), "X")?),
        ["ab", "Xd"]
    );
    // 境目ちょうどで終わると、後ろのランはそのまま
    assert_eq!(
        texts(&replace_ranges(&p, std::slice::from_ref(&(0..2)), "X")?),
        ["X", "cd"]
    );
    // 終わりが文字の途中（段落の中）は断る
    let jp = Paragraph {
        runs: vec![run("あい", false)],
        ..Paragraph::default()
    };
    assert_eq!(
        replace_ranges(&jp, std::slice::from_ref(&(0..1)), "x"),
        Err(EditError::BadOffset)
    );
    Ok(())
}

#[test]
fn search_finds_and_replaces_notes() -> Result<(), EditError> {
    let mut p = pres();
    p.slides[0].notes = Some(body(&[&[run("x", false)], &[run("Forma を見せる", false)]]));
    p.slides[1].notes = Some(body(&[&[run("ｆｏｒｍａ", false)]]));
    p.slides[2].notes = Some(body(&[&[run("forma", true)]]));
    let orig = p.clone();
    let all = find(&p, "forma");
    let notes = |slide, paragraph, range| Hit {
        slide,
        place: Place::Notes { paragraph },
        range,
        editable: true,
    };
    let want = [notes(0, 1, 0..5), notes(1, 0, 0..15), notes(2, 0, 0..5)];
    let got: Vec<Hit> = all
        .iter()
        .filter(|h| matches!(h.place, Place::Notes { .. }))
        .cloned()
        .collect();
    assert_eq!(got, want);
    // ノートはそのスライドの図形の後
    let last0 = all.iter().rposition(|h| h.slide == 0);
    assert_eq!(last0.map(|i| &all[i]), Some(&want[0]));
    assert!(all.iter().filter(|h| h.slide == 0).count() > 1);

    let mut h = History::new();
    let op = replace_op(&p, &want[2], "Slides")?;
    h.apply(&mut p, op)?;
    assert_eq!(
        h.changes(),
        &[Change::Notes {
            slide_part: "/ppt/slides/slide3.xml".into()
        }]
    );
    assert!(h.undo(&mut p)?);
    // すべて置換: 隣り合う別のスライドの同じ段落番号を1つにまとめない
    let ops = replace_all_ops(&p, "forma", "Slides")?;
    h.apply_group(&mut p, ops)?;
    let text = |p: &Presentation, s: usize, i: usize| {
        text_body(p, &TextTarget::notes(s)).map(|b| b.paragraphs[i].runs[0].text.clone())
    };
    assert_eq!(text(&p, 0, 1), Some("Slides を見せる".into()));
    assert_eq!(text(&p, 1, 0), Some("Slides".into()));
    assert_eq!(text(&p, 2, 0), Some("Slides".into()));
    assert!(h.undo(&mut p)?);
    assert_eq!(p, orig);
    Ok(())
}
