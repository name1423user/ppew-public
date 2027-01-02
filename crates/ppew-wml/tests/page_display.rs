//! ページ割りの結果から作る描画命令の数値固定テスト（WR-M1-8a）。
#![allow(clippy::disallowed_methods)]
use ppew_core::display_list::{DisplayItem, DisplayList, PathEl};
use ppew_core::model::Color;
use ppew_wml::docx::{load_docx, load_docx_bytes};
use ppew_wml::model::{
    Block, CellMerge, Document, HeaderFooter, HeaderFooterKind, HeaderFooterScope, Paragraph, Run,
    Section, SectionBreak, Source, Table, TableRow,
};
use ppew_wml::page_display::{
    CellRect, layout_body, page_cells, page_display, page_displays, paginate_body,
};

mod common;

fn doc(texts: &[&str]) -> Document {
    Document {
        // 10pt
        default_size: Some(20),
        body: texts
            .iter()
            .map(|t| {
                Block::Paragraph(Paragraph {
                    runs: vec![Run {
                        text: (*t).into(),
                        ..Default::default()
                    }]
                    .into(),
                    ..Default::default()
                })
            })
            .collect(),
        ..Default::default()
    }
}

#[test]
fn page_display_places_glyphs_at_margins() {
    let body = layout_body(&doc(&["あいう"]));
    let laid = paginate_body(&body);
    assert_eq!(laid.len(), 1);
    let dl = page_display(&body, &laid[0]);
    // A4 = 595.3 x 841.9pt（11906/20 x 16838/20）
    assert_eq!((dl.size.width, dl.size.height), (595.3, 841.9));
    assert_eq!(dl.items.len(), 2);
    assert!(matches!(dl.items[0], DisplayItem::Fill { .. }));
    let DisplayItem::Glyphs {
        origin,
        text,
        glyphs,
        size,
        ..
    } = &dl.items[1]
    else {
        panic!("glyphs expected")
    };
    assert_eq!((origin.x, text.as_str(), *size), (72.0, "あいう", 10.0));
    // ベースラインは上余白（72pt）より下で、1行の高さの中。
    assert!(origin.y > 72.0 && origin.y < 72.0 + 20.0, "{}", origin.y);
    let xs: Vec<f32> = glyphs.iter().map(|g| g.x).collect();
    assert_eq!(xs, [0.0, 10.0, 20.0]);
    assert!(glyphs.iter().all(|g| g.advance == 10.0));
    assert_eq!(glyphs[2].text_range, 6..9);
    assert_eq!(dl.fonts.len(), 1);
}

#[test]
fn page_display_second_line_is_one_line_height_below() {
    let body = layout_body(&doc(&["あ", "い"]));
    let dl = page_display(&body, &paginate_body(&body)[0]);
    let ys: Vec<f32> = dl
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { origin, .. } => Some(origin.y),
            _ => None,
        })
        .collect();
    assert_eq!(ys.len(), 2);
    let h = ppew_wml_line_height(&body);
    assert!((ys[1] - ys[0] - h).abs() < 1e-3);
}

fn ppew_wml_line_height(body: &ppew_wml::page_display::BodyLayout) -> f32 {
    body.glyphs[0].as_ref().unwrap().para.heights[0]
}

#[test]
fn page_display_30pages_first_page_first() {
    let d = load_docx(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/30pages.docx"),
    )
    .unwrap();
    let body = layout_body(&d);
    let laid = paginate_body(&body);
    assert!(laid.len() > 1);
    let mut it = page_displays(&body, &laid);
    let first = it.next().unwrap();
    assert!(first.items.len() > 1);
    assert_eq!(it.count(), laid.len() - 1);
}

#[test]
fn layout_body_uses_section_vertical_distance_and_figures() {
    use ppew_wml::model::{
        HeaderFooter, HeaderFooterKind, HeaderFooterRef, HeaderFooterScope, Image, ImagePlacement,
        Wrap,
    };
    let mut d = doc(&["あ"]);
    d.sections = vec![Section {
        vertical: true,
        footer_distance: Some(400),
        columns: 1,
        header_footer_refs: vec![
            HeaderFooterRef {
                kind: HeaderFooterKind::Header,
                scope: HeaderFooterScope::First,
                rel_id: "r".into(),
                part: Some("/word/header1.xml".into()),
            },
            HeaderFooterRef {
                kind: HeaderFooterKind::Header,
                scope: HeaderFooterScope::Default,
                rel_id: "r".into(),
                part: Some("/word/header1.xml".into()),
            },
        ],
        ..Default::default()
    }];
    d.headers_footers = vec![HeaderFooter {
        kind: HeaderFooterKind::Header,
        scope: HeaderFooterScope::First,
        blocks: vec![],
        wrapped: vec![],
        source: Source {
            part: "/word/header1.xml".into(),
            index: 0,
        },
    }];
    d.images = vec![Image {
        crop: [0; 4],
        rel_id: None,
        wrap: Wrap::TopAndBottom,
        size: Some((0, 127000)),
        offset: None,
        part: None,
        placement: ImagePlacement::Floating,
        source: Default::default(),
    }];
    if let Block::Paragraph(p) = &mut d.body[0] {
        p.images = vec![0];
    }
    let b = layout_body(&d);
    assert!(b.vertical);
    assert_eq!(b.sections[0].footer_distance, 20.0);
    assert_eq!(b.sections[0].header_distance, 36.0);
    // 段落 + 図（高さ 10pt）
    assert_eq!(b.blocks.len(), 2);
    assert_eq!(b.glyphs.len(), 2);
    // 同じ部品が既定と先頭ページの両方に使われる
    assert_eq!(b.sections[0].header_footers.len(), 2);
    assert_eq!(
        b.sections[0].header_footers[0].scope,
        HeaderFooterScope::First
    );
    assert_eq!(
        b.sections[0].header_footers[1].scope,
        HeaderFooterScope::Default
    );
}

fn glyph_items(d: &Document, vertical: bool) -> Vec<DisplayItem> {
    use ppew_wml::page_display::layout_body_with;
    let body = layout_body_with(d, vertical);
    page_display(&body, &paginate_body(&body)[0]).items
}

#[test]
fn run_size_and_color_reach_display_items() {
    use ppew_core::model::Color;
    let mut d = doc(&[""]);
    d.body = vec![Block::Paragraph(Paragraph {
        runs: vec![
            Run {
                text: "あ".into(),
                ..Default::default()
            },
            Run {
                text: "い".into(),
                size: Some(40),
                color: Some("FF0000".into()),
                font: Some("MS Mincho".into()),
                ..Default::default()
            },
        ]
        .into(),
        ..Default::default()
    })];
    let g: Vec<(f32, Color, f32)> = glyph_items(&d, false)
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs {
                size,
                color,
                glyphs,
                ..
            } => Some((*size, *color, glyphs[0].advance)),
            _ => None,
        })
        .collect();
    assert_eq!(
        g,
        [
            (10.0, Color::BLACK, 10.0),
            (20.0, Color::rgb(255, 0, 0), 20.0)
        ]
    );
}

#[test]
fn vertical_rotates_ascii_and_keeps_kana_upright() {
    let items = glyph_items(&doc(&["あAB。"]), true);
    let texts: Vec<&str> = items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["あ", "AB", "。"]);
    let rot: Vec<&[f32; 6]> = items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::PushTransform(a) => Some(&a.0),
            _ => None,
        })
        .collect();
    assert_eq!(rot.len(), 1);
    // 90 度回転、開始位置は「あ」1字分（10pt）下
    assert_eq!(rot[0][..4], [0.0, 1.0, -1.0, 0.0]);
    assert_eq!(rot[0][5], 72.0 + 10.0);
}

/// 描いた文字と左端（原点の x + 最初の字の x）・ベースライン。
fn texts_at(d: &Document) -> Vec<(String, f32, f32)> {
    let body = layout_body(d);
    page_display(&body, &paginate_body(&body)[0])
        .items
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

#[test]
fn list_labels_hang_left_of_text_and_leave_offsets_alone() {
    use ppew_wml::edit::Pos;
    use ppew_wml::pagination::CaretMap;
    use ppew_wml::revisions::RevisionView;
    let mut d = doc(&["あ", "い"]);
    d.numbering = ppew_wml::model::Numbering {
        abstracts: vec![ppew_wml::model::AbstractNum {
            id: 0,
            levels: vec![ppew_wml::model::NumLevel {
                level: 0,
                start: 1,
                fmt: "decimal".into(),
                text: "%1.".into(),
            }],
        }],
        nums: vec![ppew_wml::model::Num {
            id: 1,
            abstract_id: 0,
        }],
        ..Default::default()
    };
    for b in &mut d.body {
        let Block::Paragraph(p) = b else { continue };
        p.numbering = Some(ppew_wml::model::NumRef {
            num_id: 1,
            level: 0,
        });
    }
    // 左余白 72pt。既定の字下げ 36pt、ぶら下げ 18pt。
    let t = texts_at(&d);
    let x: Vec<(&str, f32)> = t.iter().map(|t| (t.0.as_str(), t.1)).collect();
    assert_eq!(
        x,
        [("1.", 90.0), ("あ", 108.0), ("2.", 90.0), ("い", 108.0)]
    );
    assert_eq!(t[0].2, t[1].2);

    let body = layout_body(&d);
    let laid = paginate_body(&body);
    let map = CaretMap::new(&d, &body, &laid, RevisionView::Final);
    let start = Pos {
        block: 0,
        offset: 0,
    };
    assert_eq!(map.caret(start).unwrap().1.x, 108.0);
    assert_eq!(map.hit(0, 90.0, t[0].2 - 3.0), Some(start));
}

#[test]
fn table_draws_borders_text_and_grows_rows_without_moving_the_caret() {
    use ppew_core::display_list::PathEl;
    use ppew_wml::edit::Pos;
    use ppew_wml::model::{Table, TableRow};
    use ppew_wml::pagination::CaretMap;
    use ppew_wml::revisions::RevisionView;
    let para = |t: &str| doc(&[t]).body.remove(0);
    let mut d = doc(&["あと"]);
    // 版面の幅 451.3pt を2列に等分。
    let row = |a: &str, b: &str| TableRow {
        cells: vec![vec![para(a)], vec![para(b)]],
        ..Default::default()
    };
    let long = "あ".repeat(30);
    d.body.insert(
        0,
        Block::Table(Table {
            rows: vec![row("い", "う"), row(&long, "え")],
            ..Default::default()
        }),
    );
    let body = layout_body(&d);
    let laid = paginate_body(&body);
    let dl = page_display(&body, &laid[0]);
    // 罫線の左上と右下。
    let boxes: Vec<(f32, f32, f32, f32)> = dl
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Stroke { path, .. } => match (path.0[0], path.0[2]) {
                (PathEl::MoveTo(a), PathEl::LineTo(b)) => Some((a.x, a.y, b.x, b.y)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(boxes.len(), 4);
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    let (first, second) = (boxes[0], boxes[2]);
    assert_eq!((first.0, first.1), (72.0, 72.0));
    assert!(near(first.2, 72.0 + 225.65) && near(boxes[1].2, 72.0 + 451.3));
    let one = first.3 - first.1;
    // 2行目は 30 字が 214.85pt で 2 行になり、高さが倍。
    assert!(near(second.1, first.3) && near(second.3 - second.1, one * 2.0));
    let t = texts_at(&d);
    assert_eq!((t[0].0.as_str(), t[1].0.as_str()), ("い", "う"));
    assert!(near(t[0].1, 77.4) && near(t[1].1, 72.0 + 225.65 + 5.4));
    // 表の後ろの段落は罫線の下から始まり、キャレットも同じ所。
    let map = CaretMap::new(&d, &body, &laid, RevisionView::Final);
    let caret = map
        .caret(Pos {
            block: 1,
            offset: 0,
        })
        .unwrap()
        .1;
    assert!(near(caret.y, second.3), "{} {}", caret.y, second.3);
}

/// 画像の（左, 上, 幅, 高さ, 中身）と、描画命令の中の順番。
type Pictures = Vec<(usize, f32, f32, f32, f32, Vec<u8>)>;

fn pictures(dl: &ppew_core::display_list::DisplayList) -> Pictures {
    dl.items
        .iter()
        .enumerate()
        .filter_map(|(n, i)| match i {
            DisplayItem::Image {
                image,
                origin,
                size,
            } => Some((
                n,
                origin.x,
                origin.y,
                size.width,
                size.height,
                dl.images[image.0 as usize].to_vec(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn images_are_drawn_inline_and_floating() {
    use ppew_wml::model::{Align, Image, ImagePlacement, NewImage, Source, Wrap};
    let mut d = doc(&["あ", "い"]);
    let image = |wrap, offset| Image {
        crop: [0; 4],
        rel_id: None,
        wrap,
        size: Some((127_0000, 63_5000)), // 100 x 50pt
        offset,
        part: Some("/word/media/a.png".into()),
        placement: ImagePlacement::Inline,
        source: Source::default(),
    };
    d.media.insert("/word/media/a.png".into(), vec![1u8].into());
    // 1つ目の段落に背面の図（段落から右 10pt・下 20pt）、2つ目に中央揃えの新しい行内画像。
    d.images = vec![image(Wrap::Behind, Some((127_000, 254_000)))];
    let Block::Paragraph(p) = &mut d.body[0] else {
        panic!("paragraph")
    };
    p.images = vec![0];
    let Block::Paragraph(p) = &mut d.body[1] else {
        panic!("paragraph")
    };
    p.props.align = Some(Align::Center);
    p.runs[0].new_image = Some(NewImage {
        bytes: vec![2],
        cx: 127_0000,
        cy: 63_5000,
        ..Default::default()
    });
    let body = layout_body(&d);
    let dl = page_display(&body, &paginate_body(&body)[0]);
    let got = pictures(&dl);
    let h = ppew_wml_line_height(&body);
    assert_eq!(got.len(), 2);
    // 背面の図は文字より前の命令。
    assert_eq!(got[0], (1, 82.0, 92.0, 100.0, 50.0, vec![1]), "背面の図");
    let (_, x, y, ..) = got[1];
    assert!((x - (72.0 + (451.3 - 100.0) / 2.0)).abs() < 0.01, "{x}");
    assert!((y - (72.0 + h * 2.0)).abs() < 0.01, "{y}");
}

#[test]
fn loaded_docx_keeps_image_bytes() {
    use ppew_wml::docx::load_docx_bytes;
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    let parts: [(&str, &[u8]); 5] = [
        (
            "[Content_Types].xml",
            br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/></Types>"#,
        ),
        (
            "_rels/.rels",
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        (
            "word/_rels/document.xml.rels",
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/a.png"/></Relationships>"#,
        ),
        (
            "word/document.xml",
            br#"<w:document xmlns:w="w" xmlns:wp="wp" xmlns:a="a" xmlns:r="r"><w:body><w:p><w:r><w:drawing><wp:inline><wp:extent cx="127000" cy="127000"/><a:blip r:embed="rId5"/></wp:inline></w:drawing></w:r></w:p></w:body></w:document>"#,
        ),
        ("word/media/a.png", &[7, 8, 9]),
    ];
    for (name, data) in parts {
        z.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(data).unwrap();
    }
    let d = load_docx_bytes(z.finish().unwrap().into_inner()).unwrap();
    let body = layout_body(&d);
    let dl = page_display(&body, &paginate_body(&body)[0]);
    let got = pictures(&dl);
    assert_eq!(got.len(), 1);
    assert_eq!(
        (got[0].3, got[0].4, &got[0].5[..]),
        (10.0, 10.0, &[7u8, 8, 9][..])
    );
}

#[test]
fn footnotes_sit_at_the_page_bottom_and_endnotes_follow_the_body() {
    use ppew_wml::edit::Pos;
    use ppew_wml::model::{Footnote, NoteRef};
    use ppew_wml::pagination::CaretMap;
    use ppew_wml::revisions::RevisionView;
    let mut d = doc(&["あい"]);
    let note = |id, endnote, text: &str| Footnote {
        id,
        endnote,
        blocks: doc(&[text]).body,
        source: Default::default(),
    };
    d.footnotes = vec![note(1, false, "注"), note(2, true, "末")];
    let Block::Paragraph(p) = &mut d.body[0] else {
        panic!("paragraph")
    };
    let reference = |id, endnote| Run {
        note_ref: Some(NoteRef { id, endnote }),
        ..Default::default()
    };
    p.runs = vec![
        Run {
            text: "あ".into(),
            ..Default::default()
        },
        reference(1, false),
        Run {
            text: "い".into(),
            ..Default::default()
        },
        reference(2, true),
    ]
    .into();
    let t = texts_at(&d);
    let got: Vec<&str> = t.iter().map(|t| t.0.as_str()).collect();
    // 脚注と文末脚注の区切り線は1本ずつ。
    let rules = |d: &Document| {
        let body = layout_body(d);
        page_display(&body, &paginate_body(&body)[0])
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Fill { .. }))
            .count()
    };
    // 残りの1つは紙の地。
    assert_eq!(rules(&d), 3);
    // 番号、本文、文末脚注の段落、ページ下の脚注の順。
    assert_eq!(got, ["1", "i", "あい", "i", "末", "1", "注"]);
    let body = layout_body(&d);
    let h = ppew_wml_line_height(&body);
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    // 本文の番号は「あ」の直後、後ろの「い」は番号の幅だけ右へ。
    assert!(near(t[0].1, 82.0), "{}", t[0].1);
    let laid = paginate_body(&body);
    let dl = page_display(&body, &laid[0]);
    let xs: Vec<f32> = dl
        .items
        .iter()
        .find_map(|i| match i {
            DisplayItem::Glyphs { text, glyphs, .. } if text == "あい" => {
                Some(glyphs.iter().map(|g| g.x).collect())
            }
            _ => None,
        })
        .unwrap();
    assert!(xs[1] > 10.0 && near(t[1].1, 72.0 + xs[1] + 10.0), "{xs:?}");
    // 脚注は下余白の上端（841.9 - 72）にそろう。
    let bottom = 841.9 - 72.0;
    assert!(t[6].2 > bottom - h && t[6].2 < bottom, "{}", t[6].2);
    // キャレットは描いた字と同じ所。
    let map = CaretMap::new(&d, &body, &laid, RevisionView::Final);
    let caret = map
        .caret(Pos {
            block: 0,
            offset: 1,
        })
        .unwrap()
        .1;
    assert!(near(caret.x, 72.0 + xs[1]), "{}", caret.x);
}

/// 同梱フォントの既定は 100（極細）。ふつうの文字にも太さを渡さないと、画面と PDF が細くなる。
#[test]
fn plain_text_asks_for_regular_weight() {
    let items = glyph_items(&doc(&["ふつうの文字"]), false);
    assert!(!items.is_empty());
    for i in &items {
        if let DisplayItem::Glyphs { variations, .. } = i {
            assert_eq!(variations, &vec![(*b"wght", 400.0)]);
        }
    }
}

fn cell(text: &str) -> Vec<Block> {
    doc(&[text]).body
}

fn table(rows: &[usize], header: bool) -> Block {
    Block::Table(Table {
        rows: rows
            .iter()
            .enumerate()
            .map(|(i, &n)| TableRow {
                is_header: header && i == 0,
                cells: (0..n).map(|_| cell("あ")).collect(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    })
}

fn cells_of(d: &Document) -> Vec<Vec<CellRect>> {
    let body = layout_body(d);
    paginate_body(&body)
        .iter()
        .map(|p| page_cells(&body, p))
        .collect()
}

/// 中央の点を含むセル（1つだけのはず）。
fn at(cells: &[CellRect], x: f32, y: f32) -> Vec<(usize, usize, usize)> {
    cells
        .iter()
        .filter(|c| {
            (c.rect.x..c.rect.x + c.rect.width).contains(&x)
                && (c.rect.y..c.rect.y + c.rect.height).contains(&y)
        })
        .map(|c| (c.block, c.row, c.cell))
        .collect()
}

fn centers(cells: &[CellRect]) {
    for c in cells {
        let r = c.rect;
        assert_eq!(
            at(cells, r.x + r.width / 2.0, r.y + r.height / 2.0),
            [(c.block, c.row, c.cell)]
        );
    }
}

#[test]
fn page_cells_find_each_cell_by_its_body_index() {
    let mut d = doc(&["前"]);
    // 理解しないブロックがあっても、番号は `Document::body` のもの。
    d.body.insert(0, Block::Other(Default::default()));
    d.body.push(table(&[2, 2], false));
    let pages = cells_of(&d);
    let cells = &pages[0];
    let ids: Vec<_> = cells.iter().map(|c| (c.block, c.row, c.cell)).collect();
    assert_eq!(ids, [(2, 0, 0), (2, 0, 1), (2, 1, 0), (2, 1, 1)]);
    centers(cells);
    assert!(at(cells, 10.0, 10.0).is_empty());
    assert!(at(cells, 100.0, 500.0).is_empty());
}

#[test]
fn page_cells_keep_cell_indices_with_merges() {
    // 編集で作った結合: 隠れるセルは出ず、後ろのセルの添字は変わらない。
    let mut d = doc(&[]);
    d.body = vec![table(&[3, 3], false)];
    if let Block::Table(t) = &mut d.body[0] {
        t.layout.merges.push(CellMerge {
            row: 0,
            col: 0,
            row_span: 2,
            col_span: 2,
        });
    }
    let pages = cells_of(&d);
    let ids: Vec<_> = pages[0].iter().map(|c| (c.row, c.cell)).collect();
    assert_eq!(ids, [(0, 0), (0, 2), (1, 2)]);
    centers(&pages[0]);
    // 読み込んだ .docx の結合（gridSpan）: `tc` が少ない行になる。
    let tc = "<w:tc><w:p/></w:tc>";
    let wide = "<w:tc><w:tcPr><w:gridSpan w:val=\"2\"/></w:tcPr><w:p/></w:tc>";
    let xml = format!("<w:tbl><w:tr>{wide}</w:tr><w:tr>{tc}{tc}</w:tr></w:tbl>");
    let loaded = load_docx_bytes(common::mini_docx(&xml, &[], "", "")).unwrap();
    // `tcPr` はセルの中の `Block::Other` になる（画面はセルの文字を変えるときもこれを残す）。
    let Some(Block::Table(t)) = loaded.body.first() else {
        panic!("表")
    };
    assert!(matches!(t.rows[0].cells[0][0], Block::Other(_)));
    let pages = cells_of(&loaded);
    let ids: Vec<_> = pages[0].iter().map(|c| (c.row, c.cell)).collect();
    assert_eq!(ids, [(0, 0), (1, 0), (1, 1)]);
    centers(&pages[0]);
}

#[test]
fn page_cells_cover_the_second_page_and_repeated_header() {
    let mut d = doc(&[]);
    d.body = vec![table(&[2; 80], true)];
    let pages = cells_of(&d);
    assert!(pages.len() >= 2);
    let second = &pages[1];
    // 2ページ目の先頭は繰り返しの見出し行（行 0）、その次は続きの行。
    assert_eq!((second[0].row, second[0].cell), (0, 0));
    assert!(second[2].row > 1);
    assert_eq!(second[0].rect.y, pages[0][0].rect.y);
    centers(second);
}

#[test]
fn each_section_uses_its_own_paper_and_header() {
    let from = |index| Source {
        part: "word/document.xml".into(),
        index,
    };
    let para = |text: &str, index| {
        Block::Paragraph(Paragraph {
            runs: vec![Run {
                text: text.into(),
                ..Default::default()
            }]
            .into(),
            source: from(index),
            ..Default::default()
        })
    };
    let section = |size, index| Section {
        page_size: Some(size),
        source: from(index),
        ..Default::default()
    };
    let mut d = Document::new_blank();
    d.body = vec![para("一", 0), para("二", 1), para("三", 2)];
    d.sections = vec![
        section((11906, 16838), 0),
        section((16838, 11906), 1),
        // 用紙が同じ連続の区切りは改ページしない。
        Section {
            break_kind: SectionBreak::Continuous,
            ..section((16838, 11906), 9)
        },
    ];
    assert_eq!(d.block_sections(), [0, 1, 2]);
    let b = layout_body(&d);
    let pages: Vec<DisplayList> = page_displays(&b, &paginate_body(&b)).collect();
    let widths: Vec<u32> = pages.iter().map(|p| p.size.width.round() as u32).collect();
    assert_eq!(widths, [595, 842]);
    assert_eq!(
        (texts(&pages[0]), texts(&pages[1])),
        ("一".into(), "二三".into())
    );
}

fn texts(dl: &DisplayList) -> String {
    let items = dl.items.iter();
    items
        .filter_map(|i| match i {
            DisplayItem::Glyphs { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn markdown_links_are_underlined_and_images_get_a_framed_alt_text() {
    use ppew_wml::model::MdLink;
    let run = |text: &str, image: Option<bool>| Run {
        text: text.into(),
        md_link: image.map(|image| MdLink {
            url: "https://example.com/a.png".into(),
            image,
        }),
        ..Default::default()
    };
    let mut d = doc(&[""]);
    let Block::Paragraph(p) = &mut d.body[0] else {
        panic!("paragraph")
    };
    p.runs = vec![
        run("前", None),
        run("先", Some(false)),
        run("絵", Some(true)),
    ]
    .into();
    let b = layout_body(&d);
    let dl = page_display(&b, &paginate_body(&b)[0]);
    let colors: Vec<(&str, Color)> = dl
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { text, color, .. } => Some((text.as_str(), *color)),
            _ => None,
        })
        .collect();
    assert_eq!(
        colors,
        [
            ("前", Color::BLACK),
            ("先", Color::rgb(0x05, 0x63, 0xc1)),
            ("絵", Color::rgb(0x76, 0x76, 0x76)),
        ]
    );
    // 下線（開いた線）と枠（閉じた線）が1つずつ。画像は読まない。
    let closed: Vec<bool> = dl
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Stroke { path, .. } => Some(path.0.contains(&PathEl::Close)),
            _ => None,
        })
        .collect();
    assert_eq!(closed, [false, true]);
    assert!(dl.images.is_empty());
}

#[test]
fn numbers_and_images_show_in_table_cells_and_headers() {
    use ppew_wml::model::{
        AbstractNum, HeaderFooter, HeaderFooterKind, HeaderFooterScope, NewImage, Num, NumLevel,
        NumRef,
    };
    let numbered = |text: &str| Paragraph {
        runs: vec![Run {
            text: text.into(),
            ..Default::default()
        }]
        .into(),
        numbering: Some(NumRef {
            num_id: 1,
            level: 0,
        }),
        ..Default::default()
    };
    let mut d = Document::new_blank();
    d.numbering.abstracts = vec![AbstractNum {
        id: 0,
        levels: vec![NumLevel {
            level: 0,
            start: 1,
            fmt: "decimal".into(),
            text: "%1.".into(),
        }],
    }];
    d.numbering.nums = vec![Num {
        id: 1,
        abstract_id: 0,
    }];
    let mut cell = numbered("中");
    cell.runs[0].new_image = Some(NewImage {
        bytes: vec![1],
        cx: 127_000,
        cy: 127_000,
        ..Default::default()
    });
    let mut t = table(&[1], false);
    let Block::Table(tb) = &mut t else {
        panic!("table")
    };
    tb.rows[0].cells[0] = vec![Block::Paragraph(cell)];
    d.body = vec![t];
    d.headers_footers = vec![HeaderFooter {
        kind: HeaderFooterKind::Header,
        scope: HeaderFooterScope::Default,
        blocks: vec![
            Block::Paragraph(numbered("頭")),
            Block::Paragraph(numbered("次")),
        ],
        wrapped: vec![],
        source: Default::default(),
    }];
    let b = layout_body(&d);
    let dl = page_display(&b, &paginate_body(&b)[0]);
    // 本文（表）、ヘッダーの順。
    assert_eq!(texts(&dl), "1.中1.頭2.次");
    assert_eq!(pictures(&dl).len(), 1);
}

#[test]
fn loaded_header_images_are_drawn_from_the_header_rels() {
    let w = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
    let rel = |id: &str, kind: &str, target: &str| {
        format!(
            r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/>"#
        )
    };
    let rels = |body: String| {
        format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{body}</Relationships>"#
        )
    };
    let drawing = |id: &str| {
        format!(
            r#"<w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:extent cx="127000" cy="127000"/><a:blip xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" r:embed="{id}"/></wp:inline></w:drawing></w:r>"#
        )
    };
    // 本文とヘッダーが同じ ID で別の画像を指す。
    let parts = [
        (
            "[Content_Types].xml",
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/></Types>"#.to_string(),
        ),
        ("_rels/.rels", rels(rel("r1", "officeDocument", "word/document.xml"))),
        (
            "word/_rels/document.xml.rels",
            rels(rel("rId1", "image", "media/body.png") + &rel("rId2", "header", "header1.xml")),
        ),
        ("word/_rels/header1.xml.rels", rels(rel("rId1", "image", "media/head.png"))),
        (
            "word/document.xml",
            format!(
                r#"<w:document {w}><w:body><w:p>{}</w:p><w:sectPr><w:headerReference w:type="default" r:id="rId2"/></w:sectPr></w:body></w:document>"#,
                drawing("rId1")
            ),
        ),
        ("word/header1.xml", format!(r#"<w:hdr {w}><w:p>{}</w:p></w:hdr>"#, drawing("rId1"))),
        ("word/media/body.png", "body".to_string()),
        ("word/media/head.png", "head".to_string()),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in &parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut zip, data.as_bytes()).unwrap();
    }
    let d = ppew_wml::docx::load_docx_bytes(zip.finish().unwrap().into_inner()).unwrap();
    let b = layout_body(&d);
    let dl = page_display(&b, &paginate_body(&b)[0]);
    let drawn: Vec<Vec<u8>> = pictures(&dl).into_iter().map(|p| p.5).collect();
    assert_eq!(drawn, [b"body".to_vec(), b"head".to_vec()]);
}

#[test]
fn vertical_document_keeps_horizontal_glyphs_in_header() {
    use ppew_wml::page_display::layout_body_with;
    let mut d = doc(&["本文"]);
    d.headers_footers = vec![HeaderFooter {
        kind: HeaderFooterKind::Header,
        scope: HeaderFooterScope::Default,
        blocks: doc(&["ヘッダー。"]).body,
        wrapped: vec![],
        source: Source {
            part: "/word/header1.xml".into(),
            index: 0,
        },
    }];
    let ids = |vertical| -> Vec<u32> {
        let body = layout_body_with(&d, vertical);
        let gl = &body.sections[0].header_footers[0].paras[0].glyphs;
        gl.lines
            .iter()
            .flat_map(|l| &l.runs)
            .flat_map(|r| &r.glyphs)
            .map(|g| g.id)
            .collect()
    };
    assert_eq!(ids(true), ids(false));
}

#[test]
fn notes_in_table_cells_are_numbered_and_sit_on_the_rows_page() {
    use ppew_wml::model::{Footnote, NoteRef};
    let refer = |text: &str, id, endnote| {
        let mut b = doc(&[text]).body;
        let Block::Paragraph(p) = &mut b[0] else {
            panic!("paragraph")
        };
        p.runs.push(Run {
            note_ref: Some(NoteRef { id, endnote }),
            ..Default::default()
        });
        b
    };
    // 60 行の表の最後の行に脚注と文末脚注。その前の本文の段落に脚注。
    let mut d = doc(&[]);
    let mut t = table(&[1; 60], false);
    let Block::Table(tb) = &mut t else {
        panic!("table")
    };
    tb.rows[59].cells = vec![refer("表", 1, false), refer("末参照", 3, true)];
    d.body = refer("前", 2, false);
    d.body.push(t);
    d.footnotes = [
        (1, false, "表の注"),
        (2, false, "前の注"),
        (3, true, "表の末"),
    ]
    .map(|(id, endnote, text)| Footnote {
        id,
        endnote,
        blocks: doc(&[text]).body,
        source: Default::default(),
    })
    .to_vec();
    let body = layout_body(&d);
    let pages: Vec<String> = paginate_body(&body)
        .iter()
        .map(|p| {
            page_display(&body, p)
                .items
                .into_iter()
                .filter_map(|i| match i {
                    DisplayItem::Glyphs { text, .. } if text != "あ" => Some(text),
                    _ => None,
                })
                .collect()
        })
        .collect();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0], "1前1前の注");
    // 本文の番号（2・i）はセルの中、脚注はその行のページの下。
    assert_eq!(pages[1], "2表i末参照i表の末2表の注");
    // 消すのもセルの中の参照に届く。
    let mut e = ppew_wml::edit::Editor::new(d);
    e.set_note_text(1, false, "直し").unwrap();
    e.remove_note(1, false).unwrap();
    assert_eq!(e.document().footnotes.len(), 2);
    assert_eq!(ppew_wml::notes::display_numbers(e.document()).len(), 2);
}

#[test]
fn a_picture_is_found_where_it_is_drawn() {
    let mut e = ppew_wml::edit::Editor::new(doc(&["あい"]));
    let at = ppew_wml::edit::Pos {
        block: 0,
        offset: 2,
    };
    e.insert_image(at, "png", vec![0; 8], 914_400, 914_400)
        .unwrap();
    let body = layout_body(e.document());
    let laid = paginate_body(&body);
    let (origin, size) = page_display(&body, &laid[0])
        .items
        .iter()
        .find_map(|i| match i {
            DisplayItem::Image { origin, size, .. } => Some((*origin, *size)),
            _ => None,
        })
        .unwrap();
    let hit = |x, y| body.picture_at(&laid[0], x, y);
    assert_eq!(hit(origin.x + 1.0, origin.y + 1.0), Some((0, 1)));
    assert_eq!(hit(origin.x + size.width + 1.0, origin.y + 1.0), None);
}

#[test]
fn a_tall_header_pushes_the_body_down() {
    use ppew_wml::model::{HeaderFooter, HeaderFooterKind, HeaderFooterRef, HeaderFooterScope};
    let mut d = doc(&["あ"]);
    let part = "/word/header1.xml";
    d.sections = vec![Section {
        columns: 1,
        header_footer_refs: vec![HeaderFooterRef {
            kind: HeaderFooterKind::Header,
            scope: HeaderFooterScope::Default,
            rel_id: "r".into(),
            part: Some(part.into()),
        }],
        ..Default::default()
    }];
    d.headers_footers = vec![HeaderFooter {
        kind: HeaderFooterKind::Header,
        scope: HeaderFooterScope::Default,
        blocks: vec![Block::Paragraph(Paragraph::default()); 10],
        wrapped: vec![],
        source: Source {
            part: part.into(),
            index: 0,
        },
    }];
    let b = layout_body(&d);
    // 36pt の位置から 10 行ぶん下で本文が始まる。
    assert!(b.sections[0].geo.margins[0] > 136.0);
}
