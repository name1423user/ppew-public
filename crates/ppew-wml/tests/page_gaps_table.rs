//! 表・段組み・箇条書き・用紙の描画命令とセルの座標を数値で固定する（ミュータント検査の抜け）。
use ppew_core::display_list::{DisplayItem, DisplayList};
use ppew_wml::docx::load_docx_bytes;
use ppew_wml::model::{
    AbstractNum, Block, Border, CellMerge, Document, Num, NumLevel, NumRef, Numbering, Paragraph,
    Run, Section, Table, TableRow,
};
use ppew_wml::page_display::{
    BodyLayout, CellRect, PageGeometry, layout_body, layout_body_view, layout_body_with,
    page_cells, page_display, paginate_body,
};
use ppew_wml::revisions::RevisionView;

mod common;

fn para(text: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run {
            text: text.into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn cell(text: &str) -> Vec<Block> {
    vec![Block::Paragraph(para(text))]
}

/// 10pt の文書。
fn doc(body: Vec<Block>) -> Document {
    Document {
        default_size: Some(20),
        body,
        ..Default::default()
    }
}

fn table(rows: Vec<Vec<Vec<Block>>>) -> Table {
    Table {
        rows: rows
            .into_iter()
            .map(|cells| TableRow {
                cells,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

/// 1ページ目の描画命令とセル。
fn draw(d: &Document) -> (DisplayList, Vec<CellRect>) {
    let body = layout_body(d);
    let laid = paginate_body(&body);
    (page_display(&body, &laid[0]), page_cells(&body, &laid[0]))
}

/// （文字, 左端, ベースライン）。
fn texts(dl: &DisplayList) -> Vec<(String, f32, f32)> {
    dl.items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs {
                origin,
                text,
                glyphs,
                ..
            } => Some((text.clone(), origin.x + glyphs[0].x, origin.y)),
            _ => None,
        })
        .collect()
}

/// 10pt の1行の高さ。
fn line_height() -> f32 {
    let b: BodyLayout = layout_body(&doc(cell("あ")));
    b.glyphs[0].as_ref().unwrap().para.heights[0]
}

#[track_caller]
fn near(got: f32, want: f32) {
    assert!((got - want).abs() < 0.01, "{got} != {want}");
}

#[test]
fn page_geometry_in_points() {
    let g = PageGeometry::from_section(&Section {
        page_size: Some((12000, 16000)),
        margins: Some([1000, 800, 600, 400]),
        columns: 3,
        column_space: 500,
        ..Default::default()
    });
    assert_eq!((g.width, g.height), (600.0, 800.0));
    assert_eq!(g.margins, [50.0, 40.0, 30.0, 20.0]);
    assert_eq!((g.columns, g.column_gap), (3, 25.0));
    // (600 - 40 - 20 - 25 * 2) / 3
    near(g.column_width(), 490.0 / 3.0);
}

#[test]
fn equal_columns_fills_and_borders() {
    let mut t = table(vec![vec![cell("a"), cell("b"), cell("c")]]);
    t.layout.fills = vec![(0, 1, "FF0000".into())];
    let third = 451.3 / 3.0;
    let h = line_height();
    let (dl, cells) = draw(&doc(vec![Block::Table(t.clone())]));
    assert_eq!(cells.len(), 3);
    for (i, c) in cells.iter().enumerate() {
        near(c.rect.x, 72.0 + third * i as f32);
        near(c.rect.width, third);
        near(c.rect.y, 72.0);
        near(c.rect.height, h);
    }
    let fills = |dl: &DisplayList| {
        dl.items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Fill { .. }))
            .count()
    };
    // 用紙の白 + 塗ったセル1つ。
    assert_eq!(fills(&dl), 2);
    let strokes = |width: Option<u32>| {
        let mut t = t.clone();
        t.layout.border = width.map(|width| Border {
            width,
            color: "000000".into(),
        });
        draw(&doc(vec![Block::Table(t)]))
            .0
            .items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::Stroke { width, .. } => Some(*width),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(strokes(None), [0.5; 3]);
    assert_eq!(strokes(Some(12)), [1.5; 3]);
    assert!(strokes(Some(0)).is_empty());
}

#[test]
fn cell_text_wraps_inside_the_padding() {
    // 幅 100pt の列。余白を除いた 89.2pt には 10pt の字が8つ。
    let mut t = table(vec![vec![cell(&"あ".repeat(9))]]);
    t.layout.col_widths = vec![Some(2000)];
    let (dl, cells) = draw(&doc(vec![Block::Table(t)]));
    near(cells[0].rect.width, 100.0);
    near(cells[0].rect.height, line_height() * 2.0);
    assert_eq!(texts(&dl).len(), 2);
}

#[test]
fn cell_lines_follow_indent_and_spacing() {
    let h = line_height();
    let (plain, _) = draw(&doc(vec![Block::Table(table(vec![vec![cell("あ")]]))]));
    let base = texts(&plain)[0].2;
    let mut p = para(&"あ".repeat(12));
    p.props.left = Some(400);
    p.props.before = Some(200);
    p.props.after = Some(100);
    // 幅 100pt、字下げ 20pt で1行6字。
    let mut t = table(vec![vec![vec![
        Block::Paragraph(p.clone()),
        Block::Paragraph(p),
    ]]]);
    t.layout.col_widths = vec![Some(2000)];
    let (dl, cells) = draw(&doc(vec![Block::Table(t)]));
    let got = texts(&dl);
    assert_eq!(got.len(), 4);
    // 段落は 前10 + 2行 + 後5。
    let second = 10.0 + h * 2.0 + 5.0;
    for (line, dy) in [10.0, 10.0 + h, second + 10.0, second + 10.0 + h]
        .into_iter()
        .enumerate()
    {
        near(got[line].1, 72.0 + 5.4 + 20.0);
        near(got[line].2, base + dy);
    }
    near(cells[0].rect.height, second * 2.0);
}

#[test]
fn cell_shows_the_text_of_the_revision_view() {
    let tbl = "<w:tbl><w:tr><w:tc><w:p><w:r><w:t>残</w:t></w:r><w:del w:id=\"1\" w:author=\"a\"><w:r><w:delText>消</w:delText></w:r></w:del></w:p></w:tc></w:tr></w:tbl>";
    let d = load_docx_bytes(common::mini_docx(tbl, &[], "", "")).unwrap();
    let shown = |view| {
        let body = layout_body_view(&d, false, view);
        texts(&page_display(&body, &paginate_body(&body)[0]))
            .into_iter()
            .map(|t| t.0)
            .collect::<String>()
    };
    assert_eq!(shown(RevisionView::Final), "残");
    assert_eq!(shown(RevisionView::Original), "残消");
}

/// 左の列の先頭 `span` 行を結合して `lines` 段落入れた、`rows` 行の表の行の高さ（行の高さ単位）。
fn merged_heights(rows: usize, span: usize, lines: usize) -> Vec<f32> {
    let mut t = table((0..rows).map(|_| vec![cell("い"), cell("う")]).collect());
    t.rows[0].cells[0] = (0..lines).flat_map(|_| cell("あ")).collect();
    t.layout.merges = vec![CellMerge {
        row: 0,
        col: 0,
        row_span: span,
        col_span: 1,
    }];
    let h = line_height();
    draw(&doc(vec![Block::Table(t)]))
        .1
        .iter()
        .filter(|c| c.cell == 1)
        .map(|c| (c.rect.height / h * 100.0).round() / 100.0)
        .collect()
}

#[test]
fn tall_vertical_merge_grows_only_its_last_row() {
    assert_eq!(merged_heights(3, 2, 5), [1.0, 4.0, 1.0]);
    assert_eq!(merged_heights(4, 3, 5), [1.0, 1.0, 3.0, 1.0]);
    // 収まるときは伸ばさない。
    assert_eq!(merged_heights(3, 2, 1), [1.0, 1.0, 1.0]);
}

#[test]
fn cells_sit_below_text_and_in_the_second_column() {
    let h = line_height();
    let t = table(vec![vec![cell("あ")]]);
    let (_, cells) = draw(&doc(vec![Block::Paragraph(para("前")), Block::Table(t)]));
    near(cells[0].rect.y, 72.0 + h);

    let mut d = doc(vec![Block::Table(table(
        (0..80).map(|_| vec![cell("あ")]).collect(),
    ))]);
    d.sections = vec![Section {
        columns: 2,
        column_space: 400,
        ..Default::default()
    }];
    let (dl, cells) = draw(&d);
    // 段の幅 (595.3 - 144 - 20) / 2
    let width = 215.65;
    let second: Vec<_> = cells.iter().filter(|c| c.rect.x > 100.0).collect();
    assert!(!second.is_empty());
    near(second[0].rect.x, 72.0 + width + 20.0);
    near(second[0].rect.y, 72.0);
    near(second[0].rect.width, width);
    let right = texts(&dl).into_iter().find(|t| t.1 > 100.0).unwrap();
    near(right.1, 72.0 + width + 20.0 + 5.4);
}

#[test]
fn long_list_label_pushes_the_first_line() {
    let mut p = para("い");
    p.numbering = Some(NumRef {
        num_id: 1,
        level: 0,
    });
    let mut d = doc(vec![Block::Paragraph(p)]);
    d.numbering = Numbering {
        abstracts: vec![AbstractNum {
            id: 0,
            levels: vec![NumLevel {
                level: 0,
                start: 1,
                fmt: "bullet".into(),
                text: "ああああ".into(),
            }],
        }],
        nums: vec![Num {
            id: 1,
            abstract_id: 0,
        }],
        ..Default::default()
    };
    let got = texts(&draw(&d).0);
    // 記号は 36 - 18 の所。幅 40pt の後ろに 4pt 空けて本文。
    near(got[0].1, 72.0 + 18.0);
    near(got[1].1, 72.0 + 18.0 + 40.0 + 4.0);
}

#[test]
fn vertical_page_holds_lines_for_the_width_between_margins() {
    let mut d = doc((0..40).flat_map(|_| cell("あ")).collect());
    // 200pt 幅、左右の余白 10pt と 50pt。行を並べられるのは 140pt。
    d.sections = vec![Section {
        page_size: Some((4000, 16838)),
        margins: Some([1440, 200, 1440, 1000]),
        columns: 1,
        ..Default::default()
    }];
    let body = layout_body_with(&d, true);
    let h = body.glyphs[0].as_ref().unwrap().para.heights[0];
    let first = paginate_body(&body)[0].columns[0].placements.len();
    assert_eq!(first, (140.0 / h) as usize);
}
