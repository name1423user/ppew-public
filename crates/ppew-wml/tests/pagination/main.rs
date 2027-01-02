//! ページ割りの数値固定テスト（行の高さを直接与える。仮の期待値で Word との一致ではない）。
mod align;
mod caret;

use ppew_core::display_list::DisplayItem;
use ppew_wml::model::{Document, HeaderFooter, HeaderFooterKind, HeaderFooterScope, Section, Wrap};
use ppew_wml::page_display::{layout_body, layout_body_with, page_display, paginate_body};
use ppew_wml::pagination::{
    Block, Note, ParaFormat, ParaLines, Placement::*, RowItem, SectionFlow, figure_block, paginate,
    paginate_from, paginate_sections, paginate_with_notes,
};

fn para(n: usize, fmt: ParaFormat) -> Block {
    Block::Para(ParaLines {
        fmt,
        heights: vec![10.0; n],
        ranges: vec![0..0; n],
        break_after: vec![],
    })
}

fn p(n: usize) -> Block {
    para(n, ParaFormat::default())
}

fn para_at(l: &[(usize, usize, f32)]) -> Vec<(usize, usize, f32)> {
    l.to_vec()
}

fn summary(pages: &[ppew_wml::pagination::Page]) -> Vec<Vec<(usize, usize, f32)>> {
    pages
        .iter()
        .map(|pg| {
            pg.placements
                .iter()
                .map(|pl| match pl {
                    Para { block, lines, y } => (*block, lines.len(), *y),
                    Rows { block, rows, y, .. } => (*block, rows.len(), *y),
                })
                .collect()
        })
        .collect()
}

#[test]
fn pagination_splits_lines_at_page_height() {
    // 高さ 100pt、10pt の行 25 本 → 10・10・5
    let pg = paginate(&[p(25)], 100.0);
    assert_eq!(
        summary(&pg),
        [
            para_at(&[(0, 10, 0.0)]),
            para_at(&[(0, 10, 0.0)]),
            para_at(&[(0, 5, 0.0)])
        ]
    );
    assert_eq!(
        pg[1].placements[0],
        Para {
            block: 0,
            lines: 10..20,
            y: 0.0
        }
    );
}

#[test]
fn pagination_spacing_and_exact_fit() {
    let fmt = ParaFormat {
        space_before: 5.0,
        space_after: 7.0,
        ..Default::default()
    };
    // 5+30+7=42 → 2つ目は y=42、3つ目は 84+5+30=119 > 100 で次のページ。
    let pg = paginate(
        &[para(3, fmt.clone()), para(3, fmt.clone()), para(3, fmt)],
        100.0,
    );
    assert_eq!(
        summary(&pg),
        [
            para_at(&[(0, 3, 0.0), (1, 3, 42.0)]),
            // 自然な改ページの直後は段落前の間隔を消す: 次のページの y は 0。
            para_at(&[(2, 3, 0.0)])
        ]
    );
    // ちょうど収まる（10 行 = 100pt）なら 1 ページ。
    assert_eq!(paginate(&[p(10)], 100.0).len(), 1);
    assert_eq!(paginate(&[p(11)], 100.0).len(), 2);
}

#[test]
fn pagination_widow_and_orphan() {
    // 9 行で 1 ページ 10 行 → 2 行目以降が余る。先に 8 行置いた後、4 行の段落:
    // 残り 2 行に 4 行は入らず 2 行入る → 後ろは 2 行で OK。
    let pg = paginate(&[p(8), p(4)], 100.0);
    assert_eq!(
        summary(&pg),
        [
            para_at(&[(0, 8, 0.0), (1, 2, 80.0)]),
            para_at(&[(1, 2, 0.0)])
        ]
    );
    // 3 行の段落: 2 行入るが後ろが 1 行（ウィドウ）→ 1 行に減らすとオーファン → 全部次のページ。
    let pg = paginate(&[p(8), p(3)], 100.0);
    assert_eq!(
        summary(&pg),
        [para_at(&[(0, 8, 0.0)]), para_at(&[(1, 3, 0.0)])]
    );
    // 9 行置いた後の 1 行分の空き: 3 行の段落はオーファンで次のページへ。
    let pg = paginate(&[p(9), p(3)], 100.0);
    assert_eq!(
        summary(&pg),
        [para_at(&[(0, 9, 0.0)]), para_at(&[(1, 3, 0.0)])]
    );
    // 制御を切ると 1 行だけ置く。
    let off = ParaFormat {
        widow_control: false,
        ..Default::default()
    };
    let pg = paginate(&[p(9), para(3, off)], 100.0);
    assert_eq!(
        summary(&pg),
        [
            para_at(&[(0, 9, 0.0), (1, 1, 90.0)]),
            para_at(&[(1, 2, 0.0)])
        ]
    );
}

#[test]
fn pagination_keep_lines_and_keep_next() {
    let kl = ParaFormat {
        keep_lines: true,
        ..Default::default()
    };
    let pg = paginate(&[p(7), para(5, kl)], 100.0);
    assert_eq!(
        summary(&pg),
        [para_at(&[(0, 7, 0.0)]), para_at(&[(1, 5, 0.0)])]
    );
    // 見出し（1 行・keep_next）が 9 行の後ろ（残り 10pt）: 次の段落の最初の行が入らないので見出しごと次へ。
    let kn = ParaFormat {
        keep_next: true,
        ..Default::default()
    };
    let pg = paginate(&[p(9), para(1, kn), p(2)], 100.0);
    assert_eq!(
        summary(&pg),
        [
            para_at(&[(0, 9, 0.0)]),
            para_at(&[(1, 1, 0.0), (2, 2, 10.0)])
        ]
    );
}

#[test]
fn pagination_page_breaks() {
    let pbb = ParaFormat {
        page_break_before: true,
        ..Default::default()
    };
    let pg = paginate(&[p(2), para(2, pbb.clone()), para(2, pbb)], 100.0);
    assert_eq!(
        summary(&pg),
        [
            para_at(&[(0, 2, 0.0)]),
            para_at(&[(1, 2, 0.0)]),
            para_at(&[(2, 2, 0.0)])
        ]
    );
    // 文書の先頭の段落前改ページは空のページを作らない。
    assert_eq!(
        paginate(
            &[para(
                2,
                ParaFormat {
                    page_break_before: true,
                    ..Default::default()
                }
            )],
            100.0
        )
        .len(),
        1
    );
    // 改ページ文字（2 行目の中）: 3 行の段落が 2 行 + 1 行に分かれる。
    let Block::Para(mut l) = p(3) else {
        unreachable!()
    };
    l.break_after = vec![1];
    let pg = paginate(&[Block::Para(l), p(1)], 100.0);
    assert_eq!(
        summary(&pg),
        [
            para_at(&[(0, 2, 0.0)]),
            para_at(&[(0, 1, 0.0), (1, 1, 10.0)])
        ]
    );
    // 改ページ文字が段落の最後の行: 次の段落は新しいページ。
    let Block::Para(mut l) = p(2) else {
        unreachable!()
    };
    l.break_after = vec![1];
    let pg = paginate(&[Block::Para(l), p(1)], 100.0);
    assert_eq!(
        summary(&pg),
        [para_at(&[(0, 2, 0.0)]), para_at(&[(1, 1, 0.0)])]
    );
}

#[test]
fn pagination_table_splits_and_repeats_header() {
    let rows: Vec<RowItem> = (0..12)
        .map(|i| RowItem {
            height: 20.0,
            is_header: i == 0,
        })
        .collect();
    // ページ高 100: 1 ページ目に 5 行（0..5）、2 ページ目は見出し 20 + 4 行、3 ページ目は見出し + 3 行。
    let pg = paginate(&[Block::Table(rows)], 100.0);
    assert_eq!(pg.len(), 3);
    assert_eq!(
        pg[0].placements,
        [Rows {
            block: 0,
            rows: 0..5,
            repeated: 0..0,
            y: 0.0
        }]
    );
    assert_eq!(
        pg[1].placements,
        [Rows {
            block: 0,
            rows: 5..9,
            repeated: 0..1,
            y: 0.0
        }]
    );
    assert_eq!(
        pg[2].placements,
        [Rows {
            block: 0,
            rows: 9..12,
            repeated: 0..1,
            y: 0.0
        }]
    );
}

#[test]
fn pagination_table_after_paragraph_and_oversized_row() {
    let rows = vec![
        RowItem {
            height: 30.0,
            is_header: false,
        },
        RowItem {
            height: 150.0,
            is_header: false,
        },
    ];
    let pg = paginate(&[p(8), Block::Table(rows)], 100.0);
    // 段落 80pt の後ろに 30pt の行は入らない → 次のページ。150pt の行は次のページに置いてはみ出す。
    assert_eq!(pg.len(), 3);
    assert_eq!(
        pg[1].placements,
        [Rows {
            block: 1,
            rows: 0..1,
            repeated: 0..0,
            y: 0.0
        }]
    );
    assert_eq!(
        pg[2].placements,
        [Rows {
            block: 1,
            rows: 1..2,
            repeated: 0..0,
            y: 0.0
        }]
    );
}

fn note(line: usize, height: f32) -> Note {
    Note {
        block: 0,
        line,
        heights: vec![height],
        sep: 0.0,
    }
}

#[test]
fn pagination_footnote_separator_takes_room_once_per_page() {
    // 区切り線 10pt は、ページの最初の脚注の時だけ: 脚注 2つ(10+10)+線で 30pt、残り 7行。
    let with_sep = |line| Note {
        sep: 10.0,
        ..note(line, 10.0)
    };
    let pg = paginate_with_notes(&[p(15)], &[with_sep(1), with_sep(2)], 100.0);
    assert_eq!(pg[0].notes, [0, 1]);
    assert_eq!(pg[0].notes_h, 30.0);
    assert!(matches!(
        &pg[0].placements[0],
        ppew_wml::pagination::Placement::Para { lines, .. } if *lines == (0..7)
    ));
}

#[test]
fn pagination_footnote_pushes_lines_off_page() {
    // 3行目の脚注 20pt: 1ページ目は 80pt ぶん（8行）+ 脚注、残り 7 行。
    let pg = paginate_with_notes(&[p(15)], &[note(3, 20.0)], 100.0);
    assert_eq!(
        summary(&pg),
        [para_at(&[(0, 8, 0.0)]), para_at(&[(0, 7, 0.0)])]
    );
    assert_eq!((pg[0].notes.clone(), pg[0].notes_h), (vec![0], 20.0));
    assert_eq!((pg[1].notes.clone(), pg[1].notes_h), (vec![], 0.0));
}

#[test]
fn pagination_footnote_follows_its_line_to_next_page() {
    // 参照が 2 ページ目の行（9行目）にあれば、脚注も 2 ページ目。
    let pg = paginate_with_notes(&[p(15)], &[note(12, 20.0)], 100.0);
    assert_eq!(
        summary(&pg),
        [para_at(&[(0, 10, 0.0)]), para_at(&[(0, 5, 0.0)])]
    );
    assert!(pg[0].notes.is_empty());
    assert_eq!((pg[1].notes.clone(), pg[1].notes_h), (vec![0], 20.0));
}

#[test]
fn pagination_footnote_with_orphan_rule_and_exact_fit() {
    // 10 行・最終行に 20pt の脚注: 9 行しか入らず、ウィドウ規則で 8 行 + 2 行に分かれ、脚注は 2 ページ目。
    let pg = paginate_with_notes(&[p(10)], &[note(9, 20.0)], 100.0);
    assert_eq!(
        summary(&pg),
        [para_at(&[(0, 8, 0.0)]), para_at(&[(0, 2, 0.0)])]
    );
    assert_eq!(pg[1].notes_h, 20.0);
    // ちょうど入る（9行 + 10pt の脚注 = 100pt）なら分けない。
    let pg = paginate_with_notes(&[p(9)], &[note(8, 10.0)], 100.0);
    assert_eq!(summary(&pg), [para_at(&[(0, 9, 0.0)])]);
    assert_eq!(pg[0].notes_h, 10.0);
}

fn flow(blocks: Vec<Block>, columns: usize) -> SectionFlow {
    SectionFlow {
        blocks,
        notes: vec![],
        col_h: 100.0,
        columns,
    }
}

#[test]
fn pagination_two_columns_fill_left_then_right() {
    let pages = paginate_sections(&[flow(vec![p(25)], 2)]);
    let shape: Vec<(usize, Vec<usize>)> = pages
        .iter()
        .map(|pg| {
            (
                pg.section,
                pg.columns
                    .iter()
                    .map(|c| match &c.placements[0] {
                        Para { lines, .. } => lines.len(),
                        _ => 0,
                    })
                    .collect(),
            )
        })
        .collect();
    assert_eq!(shape, [(0, vec![10, 10]), (0, vec![5])]);
}

#[test]
fn pagination_sections_start_new_pages_with_own_columns() {
    let pages = paginate_sections(&[flow(vec![p(3)], 1), flow(vec![p(25)], 3)]);
    assert_eq!(pages.len(), 2);
    assert_eq!((pages[0].section, pages[0].columns.len()), (0, 1));
    assert_eq!((pages[1].section, pages[1].columns.len()), (1, 3));
    assert_eq!(pages[1].columns[2].placements.len(), 1);
}

#[test]
fn incremental_pagination_equals_full_after_edit() {
    let fmts = |i: usize| ParaFormat {
        space_before: if i.is_multiple_of(3) { 4.0 } else { 0.0 },
        keep_next: i.is_multiple_of(5),
        page_break_before: i == 9,
        ..Default::default()
    };
    let base: Vec<Block> = (0..14).map(|i| para(3 + i % 4, fmts(i))).collect();
    let prev = paginate(&base, 100.0);
    assert!(prev.len() >= 4, "{}", prev.len());
    for edited in 0..14 {
        for lines in [1, 4, 12, 25] {
            let mut b = base.clone();
            b[edited] = para(lines, fmts(edited));
            assert_eq!(
                paginate_from(&b, &[], 100.0, &prev, edited),
                paginate(&b, 100.0),
                "edited={edited} lines={lines}"
            );
        }
    }
}

#[test]
fn incremental_pagination_keeps_pages_before_the_edit() {
    let base: Vec<Block> = (0..10).map(|_| p(5)).collect();
    let prev = paginate(&base, 100.0);
    let mut b = base.clone();
    b[8] = p(30);
    let now = paginate_from(&b, &[], 100.0, &prev, 8);
    assert_eq!(now[..3], prev[..3]);
    assert_eq!(now, paginate(&b, 100.0));
    // 末尾に足す・先頭を変えるときも同じ
    b.push(p(2));
    assert_eq!(
        paginate_from(&b, &[], 100.0, &prev, 10),
        paginate(&b, 100.0)
    );
    b[0] = p(1);
    assert_eq!(paginate_from(&b, &[], 100.0, &prev, 0), paginate(&b, 100.0));
}

#[test]
fn pagination_match_figure_wrap_takes_height_only_inline_and_top_bottom() {
    assert!(figure_block(&Wrap::Behind, 50.0).is_none());
    assert!(figure_block(&Wrap::InFront, 50.0).is_none());
    assert!(figure_block(&Wrap::Square, 50.0).is_none());
    let blocks = |w: &Wrap| {
        let mut v = vec![p(5)];
        v.extend(figure_block(w, 60.0));
        v.push(p(3));
        v
    };
    // 50 + 60 は 100 に入らない → 図は次のページ、後ろの段落もそこに続く
    let pg = paginate(&blocks(&Wrap::TopAndBottom), 100.0);
    assert_eq!(
        summary(&pg),
        [
            para_at(&[(0, 5, 0.0)]),
            para_at(&[(1, 1, 0.0), (2, 3, 60.0)])
        ]
    );
    assert_eq!(paginate(&blocks(&Wrap::Inline), 100.0), pg);
    assert_eq!(paginate(&blocks(&Wrap::Behind), 100.0).len(), 1);
}

fn text_para(t: &str, break_before: bool) -> ppew_wml::model::Block {
    use ppew_wml::model::{Block as B, ParaProps, Paragraph, Run};
    B::Paragraph(Paragraph {
        runs: vec![Run {
            text: t.into(),
            ..Default::default()
        }]
        .into(),
        props: ParaProps {
            page_break_before: Some(break_before),
            ..Default::default()
        },
        ..Default::default()
    })
}

fn hf(kind: HeaderFooterKind, scope: HeaderFooterScope, t: &str) -> HeaderFooter {
    HeaderFooter {
        kind,
        scope,
        blocks: vec![text_para(t, false)],
        wrapped: vec![],
        source: Default::default(),
    }
}

/// 各ページの文字列と、その最初のベースラインの y。
fn page_texts(doc: &Document) -> Vec<Vec<(String, f32)>> {
    let body = layout_body(doc);
    let laid = paginate_body(&body);
    laid.iter()
        .map(|l| {
            page_display(&body, l)
                .items
                .iter()
                .filter_map(|i| match i {
                    DisplayItem::Glyphs { text, origin, .. } => Some((text.clone(), origin.y)),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

#[test]
fn pagination_match_header_footer_first_and_even_odd() {
    use HeaderFooterKind::{Footer, Header};
    use HeaderFooterScope::{Default as D, Even, First};
    let mut doc = Document {
        default_size: Some(20),
        body: vec![
            text_para("a", false),
            text_para("b", true),
            text_para("c", true),
        ],
        sections: vec![Section::default()],
        headers_footers: vec![
            hf(Header, D, "HD"),
            hf(Header, First, "HF"),
            hf(Header, Even, "HE"),
            hf(Footer, D, "FD"),
        ],
        ..Default::default()
    };
    let names = |doc: &Document| -> Vec<Vec<String>> {
        page_texts(doc)
            .into_iter()
            .map(|p| p.into_iter().map(|t| t.0).collect())
            .collect()
    };
    // 指定なし: 既定だけ
    assert_eq!(
        names(&doc),
        [["a", "HD", "FD"], ["b", "HD", "FD"], ["c", "HD", "FD"]]
            .map(|r| r.map(String::from).to_vec())
    );
    doc.sections[0].title_pg = true;
    doc.even_odd_headers = true;
    // 1ページ目は先頭用、2ページ目は偶数用、3ページ目は既定。先頭用のフッターは無いので空
    assert_eq!(
        names(&doc),
        [vec!["a", "HF"], vec!["b", "HE"], vec!["c", "HD", "FD"]]
            .map(|r| r.into_iter().map(String::from).collect::<Vec<_>>())
    );
    // 上のヘッダーは本文より上、フッターは下
    let pg = page_texts(&doc);
    assert!(
        pg[2][1].1 < 72.0 && pg[2][2].1 > 841.9 - 72.0,
        "{:?}",
        pg[2]
    );
}

#[test]
fn vertical_text_stacks_upright_from_the_right_margin() {
    let doc = Document {
        default_size: Some(20),
        body: vec![text_para("あいう", false)],
        ..Default::default()
    };
    let body = layout_body_with(&doc, true);
    let thick = match &body.blocks[0] {
        Block::Para(p) => p.heights[0],
        _ => unreachable!(),
    };
    let laid = paginate_body(&body);
    let dl = page_display(&body, &laid[0]);
    let DisplayItem::Glyphs { origin, glyphs, .. } = &dl.items[1] else {
        panic!("glyphs expected");
    };
    assert!(
        (origin.x - (595.3 - 72.0 - thick / 2.0 - 5.0)).abs() < 1e-3,
        "{}",
        origin.x
    );
    assert_eq!(origin.y, 72.0);
    assert_eq!(glyphs.iter().map(|g| g.x).collect::<Vec<_>>(), [0.0; 3]);
    let ys: Vec<f32> = glyphs.iter().map(|g| g.y).collect();
    assert_eq!(ys, [8.8, 18.8, 28.8]);
}

#[test]
fn vertical_lines_flow_right_to_left_and_wrap_at_page_height() {
    // 上下の余白の内側は 841.9 - 144 = 697.9pt → 10pt の字は 69 字で折り返す
    let doc = Document {
        default_size: Some(20),
        body: vec![text_para(&"あ".repeat(100), false)],
        ..Default::default()
    };
    let body = layout_body_with(&doc, true);
    let dl = page_display(&body, &paginate_body(&body)[0]);
    let xs: Vec<f32> = dl
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { origin, glyphs, .. } => Some((origin.x, glyphs.len())),
            _ => None,
        })
        .map(|(x, n)| {
            assert!(n == 69 || n == 31, "{n}");
            x
        })
        .collect();
    assert_eq!(xs.len(), 2);
    assert!(xs[1] < xs[0]);
}

#[test]
fn pagination_match_square_wrap_narrows_lines_beside_the_figure() {
    use ppew_wml::model::{Block as B, Document, Image, ImagePlacement, Paragraph, Run, Source};
    use ppew_wml::page_display::layout_body;
    let para = |n: usize| {
        B::Paragraph(Paragraph {
            runs: vec![Run {
                text: "あ".repeat(n),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        })
    };
    // 図の左端の x（pt）を指定して、(行の文字数, 行の最初の字の x) を段落ごとに返す。
    let lay = |wrap: Wrap, x: i64| {
        let mut d = Document::new_blank();
        d.body = vec![para(100), para(100)];
        d.images = vec![Image {
            crop: [0; 4],
            rel_id: None,
            wrap,
            size: Some((200 * 12700, 40 * 12700)),
            offset: Some((x * 12700, 0)),
            part: None,
            placement: ImagePlacement::Floating,
            source: Source::default(),
        }];
        let B::Paragraph(p) = &mut d.body[0] else {
            panic!("paragraph")
        };
        p.images = vec![0];
        let body = layout_body(&d);
        let lines = |i: usize| -> Vec<(usize, f32)> {
            let gl = body.glyphs[i].as_ref().unwrap();
            let chars = gl.para.ranges.iter().map(|r| r.len() / 3);
            chars
                .zip(gl.lines.iter())
                .map(|(n, l)| (n, l.runs[0].glyphs[0].x))
                .collect()
        };
        (lines(0), lines(1))
    };
    let (plain, _) = lay(Wrap::Behind, 0);
    let (full, _) = plain[0];
    // 左の図: 右側に寄せる。
    let (a, b) = lay(Wrap::Square, 0);
    assert!(a[0].0 < full, "{a:?}");
    assert_eq!(a[0].1, 209.0, "{a:?}");
    // 図より下の行は元の幅。
    assert_eq!(*a.last().unwrap(), (a.last().unwrap().0, 0.0));
    assert_eq!(b[0], (full, 0.0));
    // 右の図: 左側に残す（ずれは無い）。
    let (c, _) = lay(Wrap::Tight, 250);
    assert!(c[0].0 < full && c[0].1 == 0.0, "{c:?}");
    // 左が狭ければ広い右側へ。
    let (d, _) = lay(Wrap::Square, 20);
    assert_eq!(d[0].1, 229.0, "{d:?}");
}

#[test]
fn pagination_footnote_longer_than_a_page_continues_on_the_next_pages() {
    // 100pt のページに 25 行の脚注（10pt ずつ）: 参照の行の下に入るだけ置き、残りは次のページへ。
    let long = Note {
        heights: vec![10.0; 25],
        ..note(2, 0.0)
    };
    let pg = paginate_with_notes(&[p(15)], &[long, note(12, 10.0)], 100.0);
    let shown: Vec<_> = pg
        .iter()
        .flat_map(|pg| pg.notes.iter().zip(&pg.note_lines))
        .map(|(&n, l)| (n, l.clone()))
        .collect();
    assert_eq!(shown, [(0, 0..7), (0, 7..17), (0, 17..25), (1, 0..1)]);
    assert!(pg.iter().all(|p| p.notes_h <= 100.0));
    let lines: usize = summary(&pg).iter().flatten().map(|l| l.1).sum();
    assert_eq!(lines, 15, "{pg:?}");
}
