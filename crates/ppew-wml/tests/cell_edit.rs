//! 表のセルの中の編集（UI-2i）: 本文と同じ編集・元に戻す・保存の往復・キャレットと点の行き来。
#![allow(clippy::disallowed_methods)]
use ppew_core::display_list::DisplayItem;
use ppew_core::package::{Limits, Package, open_package_bytes};
use ppew_wml::cell_edit::{CellAt, cell_range};
use ppew_wml::docx::load_package;
use ppew_wml::edit::{Edit, EditError, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::page_display::{
    BodyLayout, layout_body_view, page_cells, page_display, paginate_body,
};
use ppew_wml::pagination::{CaretMap, LaidPage};
use ppew_wml::revisions::{RevisionView, list};
use ppew_wml::save::save_edited;

mod common;
use common::{assert_wellformed_docx, mini_docx, part_text};

/// 2つ目のセルは書式の違うラン・複数の段落・`tcPr`、ほかのセルは空白や知らない要素を含む。
const TABLE: &str = "<w:tbl>\n <w:tblPr><w:tblStyle w:val=\"X\"/></w:tblPr>\n <w:tr>\n  <w:tc>\n   <w:tcPr><w:shd w:fill=\"FFFF00\"/></w:tcPr>\n   <w:p><w:r><w:t>左</w:t></w:r><w:smartTag/></w:p>\n  </w:tc><w:tc><w:tcPr><w:tcW w:w=\"5\" w:type=\"dxa\"/><w:vAlign w:val=\"center\"/></w:tcPr><w:p><w:pPr><w:jc w:val=\"center\"/><w:textAlignment w:val=\"top\"/></w:pPr><w:r><w:t>あい</w:t></w:r><w:r><w:rPr><w:b/><w:lang w:val=\"ja\"/></w:rPr><w:t>うえ</w:t></w:r></w:p><w:p><w:bookmarkStart w:id=\"7\" w:name=\"k\"/><w:r><w:rPr><w:i/></w:rPr><w:t>二段落</w:t></w:r><w:bookmarkEnd w:id=\"7\"/></w:p></w:tc></w:tr></w:tbl>";

const AT: CellAt = CellAt {
    block: 1,
    row: 0,
    cell: 1,
};

fn open(body: &str) -> (Package, Editor) {
    let pkg = open_package_bytes(mini_docx(body, &[], "", ""), &Limits::default()).unwrap();
    let doc = load_package(&pkg).unwrap();
    (pkg, Editor::new(doc))
}

fn sample() -> (Package, Editor) {
    open(&format!("<w:p><w:r><w:t>前</w:t></w:r></w:p>{TABLE}<w:p/>"))
}

/// 保存した `document.xml` と、開き直した文書。
fn save(pkg: &Package, e: &Editor) -> (String, Document) {
    let bytes = save_edited(pkg, e).unwrap();
    assert_wellformed_docx(&bytes);
    let xml = part_text(&bytes, "word/document.xml");
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    (xml, load_package(&pkg).unwrap())
}

/// セルの段落ごとの（文字, 太字, 斜体）。同じ書式の続きはつなぐ。
fn look(d: &Document, at: CellAt) -> Vec<Vec<(String, bool, bool)>> {
    let paras = at.blocks(d).unwrap().iter().filter_map(|b| match b {
        Block::Paragraph(p) => Some(p),
        _ => None,
    });
    paras
        .map(|p| {
            let mut out: Vec<(String, bool, bool)> = vec![];
            for r in p.runs.iter().filter(|r| !r.text.is_empty()) {
                match out.last_mut() {
                    Some(l) if (l.1, l.2) == (r.bold, r.italic) => l.0.push_str(&r.text),
                    _ => out.push((r.text.clone(), r.bold, r.italic)),
                }
            }
            out
        })
        .collect()
}

fn run(t: &str, b: bool, i: bool) -> (String, bool, bool) {
    (t.into(), b, i)
}

fn pos(block: usize, offset: usize) -> Pos {
    Pos { block, offset }
}

fn ins(pos: Pos, text: &str) -> Edit {
    Edit::InsertText {
        pos,
        text: text.into(),
    }
}

#[test]
fn every_edit_works_in_a_cell_and_undoes_and_round_trips() {
    let bold = Edit::SetRunFormat {
        from: pos(1, 0),
        to: pos(1, 1),
        bold: Some(true),
        italic: None,
    };
    let del = |from, to| Edit::DeleteRange { from, to };
    let split = Edit::SplitParagraph { pos: pos(1, 3) };
    let two = vec![run("二段落", false, true)];
    let cases = [
        (
            ins(pos(1, 4), "お"),
            vec![
                vec![run("あい", false, false), run("うえお", true, false)],
                two.clone(),
            ],
        ),
        (
            bold,
            vec![
                vec![
                    run("あ", true, false),
                    run("い", false, false),
                    run("うえ", true, false),
                ],
                two.clone(),
            ],
        ),
        (
            split,
            vec![
                vec![run("あい", false, false), run("う", true, false)],
                vec![run("え", true, false)],
                two.clone(),
            ],
        ),
        (
            del(pos(1, 1), pos(1, 3)),
            vec![
                vec![run("あ", false, false), run("え", true, false)],
                two.clone(),
            ],
        ),
        // 段落の結合
        (
            del(pos(1, 4), pos(2, 0)),
            vec![vec![
                run("あい", false, false),
                run("うえ", true, false),
                run("二段落", false, true),
            ]],
        ),
    ];
    for (edit, want) in cases {
        let (pkg, mut e) = sample();
        let before = e.document().clone();
        e.apply_in_cell(AT, edit.clone()).unwrap();
        assert_eq!(look(e.document(), AT), want, "{edit:?}");
        let (xml, back) = save(&pkg, &e);
        assert_eq!(look(&back, AT), want, "{edit:?}");
        // 触っていないセル・表の設定・このセルの設定と、書き換えた段落の知らない要素
        let left =
            &TABLE[TABLE.find("<w:tbl>").unwrap()..TABLE.find("<w:tc><w:tcPr><w:tcW").unwrap()];
        assert!(xml.contains(left), "{xml}");
        assert!(
            xml.contains("<w:vAlign w:val=\"center\"/></w:tcPr><w:p>"),
            "{xml}"
        );
        assert!(xml.contains("<w:textAlignment w:val=\"top\"/>"), "{xml}");
        assert!(xml.contains("<w:lang w:val=\"ja\"/>"), "{xml}");
        assert!(xml.contains("w:name=\"k\""), "{xml}");
        let after = e.document().clone();
        assert!(e.undo() && !e.can_undo());
        assert_eq!(e.document(), &before);
        assert!(!e.is_modified());
        assert!(e.redo());
        assert_eq!(e.document(), &after);
    }
}

#[test]
fn editing_one_paragraph_keeps_the_other_byte_for_byte() {
    let (pkg, mut e) = sample();
    e.apply_in_cell(AT, ins(pos(1, 0), "x")).unwrap();
    let (xml, _) = save(&pkg, &e);
    let second = &TABLE[TABLE.find("<w:p><w:bookmarkStart").unwrap()..];
    assert!(xml.contains(second), "{xml}");
}

#[test]
fn paste_copy_cut_and_state_work_in_a_cell() {
    let (pkg, mut e) = sample();
    let clip = e.copy_in_cell(AT, pos(1, 1), pos(2, 1)).unwrap();
    assert_eq!(clip.plain_text(), "いうえ\n二");
    e.paste_in_cell(AT, pos(2, 3), &clip).unwrap();
    assert_eq!(look(e.document(), AT).len(), 3);
    assert_eq!(look(e.document(), AT)[2], [run("二", false, true)]);
    e.paste_text_in_cell(AT, pos(1, 4), "K\nL").unwrap();
    assert_eq!(look(e.document(), AT)[0][1], run("うえK", true, false));
    assert_eq!(look(e.document(), AT)[1], [run("L", true, false)]);
    let want = look(e.document(), AT);
    assert_eq!(look(&save(&pkg, &e).1, AT), want);
    assert!(e.undo() && e.undo() && !e.can_undo());

    let cut = e.cut_in_cell(AT, pos(1, 0), pos(1, 2)).unwrap();
    assert_eq!(cut.plain_text(), "あい");
    e.apply_in_cell(
        AT,
        Edit::SetRunEffects {
            from: pos(1, 0),
            to: pos(1, 2),
            underline: Some(true),
            strike: None,
            vert_align: None,
        },
    )
    .unwrap();
    let fx = |to| e.run_effects_in_cell(AT, pos(1, 0), to).unwrap().underline;
    assert!(fx(pos(1, 2)) && !fx(pos(2, 1)));
    let align = |a, b| e.align_in_cell(AT, a, b).unwrap();
    assert_eq!(align(pos(1, 0), pos(1, 1)), Some(Align::Center));
    assert_eq!(align(pos(1, 0), pos(2, 1)), None);
}

#[test]
fn set_cell_text_keeps_settings_and_formatting() {
    let (pkg, mut e) = sample();
    e.set_cell_text(1, 0, 1, "新").unwrap();
    assert_eq!(look(e.document(), AT), [[run("新", false, false)]]);
    let (xml, back) = save(&pkg, &e);
    assert!(xml.contains("<w:vAlign w:val=\"center\"/>") && xml.contains("w:name=\"k\""));
    let Block::Paragraph(p) = &AT.blocks(&back).unwrap()[1] else {
        panic!()
    };
    assert_eq!(p.props.align, Some(Align::Center));
    assert!(e.undo() && !e.can_undo());
    e.set_cell_text(1, 0, 1, "").unwrap();
    assert_eq!(look(e.document(), AT), [vec![]]);
    // 同じ中身にするだけなら履歴に積まない
    e.set_cell_text(1, 0, 1, "").unwrap();
    assert!(e.undo() && !e.can_undo());
}

#[test]
fn tracked_typing_uses_ids_unique_in_the_document() {
    let ins_mark =
        "<w:p><w:ins w:id=\"4\" w:author=\"A\" w:date=\"d\"><w:r><w:t>前</w:t></w:r></w:ins></w:p>";
    let (pkg, mut e) = open(&format!("{ins_mark}{TABLE}<w:p/>"));
    e.set_tracking("B", "2026-12-22T00:00:00Z");
    e.apply_in_cell(AT, ins(pos(1, 1), "x")).unwrap();
    e.apply_in_cell(AT, ins(pos(1, 2), "y")).unwrap();
    e.apply_in_cell(
        AT,
        Edit::DeleteRange {
            from: pos(2, 0),
            to: pos(2, 1),
        },
    )
    .unwrap();
    let ids = |d: &Document| -> Vec<(i32, String)> {
        let l = list(d);
        l.into_iter().map(|r| (r.mark.id, r.mark.text)).collect()
    };
    let want = [(4, "前".into()), (5, "xy".into()), (6, "二".into())];
    assert_eq!(ids(e.document()), want);
    let (xml, back) = save(&pkg, &e);
    assert_eq!(ids(&back), want);
    assert!(xml.contains("<w:delText xml:space=\"preserve\">二</w:delText>"));
    e.reject_revision(5).unwrap();
    assert_eq!(look(e.document(), AT)[0][0], run("あい", false, false));
}

#[test]
fn splitting_is_not_confused_by_a_section_at_the_same_index() {
    // 本文の1番目の段落に節の区切り。セルの中の1番目の段落と同じ番号になる。
    let sect = "<w:p><w:pPr><w:sectPr><w:pgSz w:w=\"9000\" w:h=\"9000\"/></w:sectPr></w:pPr></w:p>";
    let (pkg, mut e) = open(&format!("<w:p/>{sect}{TABLE}<w:p/>"));
    let at = CellAt { block: 2, ..AT };
    e.apply_in_cell(at, Edit::SplitParagraph { pos: pos(1, 2) })
        .unwrap();
    let (xml, back) = save(&pkg, &e);
    assert_eq!(back.sections.len(), 2);
    // 段落の元は前の段落に残る（前の段落に `textAlignment` がある）
    let first = &xml[xml.find("<w:vAlign").unwrap()..xml.find("あい").unwrap()];
    assert!(first.contains("textAlignment"), "{xml}");
}

#[test]
fn pictures_follow_their_run_through_two_splits() {
    let draw = "<w:r><w:drawing><wp:inline xmlns:wp=\"wp\"><wp:extent cx=\"9\" cy=\"9\"/></wp:inline></w:drawing></w:r>";
    let cell = format!(
        "<w:tbl><w:tr><w:tc><w:p><w:r><w:t>ab</w:t></w:r><w:r><w:t>cd</w:t></w:r>{draw}<w:r><w:t>ef</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"
    );
    let (_, mut e) = open(&cell);
    let at = CellAt {
        block: 0,
        row: 0,
        cell: 0,
    };
    e.apply_in_cell(at, Edit::SplitParagraph { pos: pos(0, 2) })
        .unwrap();
    e.apply_in_cell(at, Edit::SplitParagraph { pos: pos(1, 1) })
        .unwrap();
    let cell = at.blocks(e.document()).unwrap();
    let images: Vec<Vec<usize>> = cell
        .iter()
        .map(|b| match b {
            Block::Paragraph(p) => p.images.clone(),
            _ => vec![],
        })
        .collect();
    assert_eq!(images, [vec![], vec![], vec![0]]);
}

#[test]
fn refuses_what_a_cell_cannot_do() {
    let nested = "<w:tbl><w:tr><w:tc><w:p/><w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/></w:tc></w:tr></w:tbl>";
    let (_, mut e) = open(nested);
    let at = CellAt {
        block: 0,
        row: 0,
        cell: 0,
    };
    let across = Edit::DeleteRange {
        from: pos(0, 0),
        to: pos(2, 0),
    };
    assert_eq!(e.apply_in_cell(at, across), Err(EditError::NotParagraph));
    assert_eq!(
        e.apply_in_cell(at, ins(pos(1, 0), "x")),
        Err(EditError::NotParagraph)
    );
    let all = Edit::Replace {
        at: 0,
        remove: 3,
        with: vec![],
    };
    assert_eq!(e.apply_in_cell(at, all), Err(EditError::OutOfRange));
    let out = CellAt { cell: 1, ..at };
    assert_eq!(
        e.apply_in_cell(out, ins(pos(0, 0), "x")),
        Err(EditError::OutOfRange)
    );
    assert!(!e.can_undo());
    e.apply_in_cell(at, ins(pos(2, 0), "後")).unwrap();
}

/// 段落の無いセル（壊れたファイル）にも打てる。
#[test]
fn typing_into_a_cell_without_a_paragraph() {
    let (pkg, mut e) = open("<w:tbl><w:tr><w:tc><w:tcPr/></w:tc></w:tr></w:tbl><w:p/>");
    let at = CellAt {
        block: 0,
        row: 0,
        cell: 0,
    };
    let (start, _) = cell_range(at.blocks(e.document()).unwrap());
    e.apply_in_cell(at, ins(start, "x")).unwrap();
    assert_eq!(look(&save(&pkg, &e).1, at), [[run("x", false, false)]]);
}

fn lay(d: &Document) -> (BodyLayout, Vec<LaidPage>) {
    let b = layout_body_view(d, false, RevisionView::AllMarkup);
    let l = paginate_body(&b);
    (b, l)
}

fn cell_map<'a>(d: &'a Document, b: &'a BodyLayout, l: &'a [LaidPage], at: CellAt) -> CaretMap<'a> {
    CaretMap::for_cell(d, b, l, RevisionView::AllMarkup, at).unwrap()
}

/// セルのすべての位置で、キャレットの点を押すと同じ位置に戻り、キャレットは描いたセルの中にある。
fn round_trip(d: &Document, at: CellAt) -> Vec<usize> {
    let (b, l) = lay(d);
    let m = cell_map(d, &b, &l, at);
    let mut pages = vec![];
    for (i, block) in at.blocks(d).unwrap().iter().enumerate() {
        let Block::Paragraph(p) = block else { continue };
        let n: usize = p.runs.iter().map(|r| r.text.chars().count()).sum();
        for offset in 0..=n {
            let (page, r) = m.caret(pos(i, offset)).unwrap();
            assert_eq!(m.hit(page, r.x, r.y + r.height / 2.0), Some(pos(i, offset)));
            let inside = page_cells(&b, &l[page]).into_iter().any(|c| {
                (c.block, c.row, c.cell) == (at.block, at.row, at.cell)
                    && (c.rect.x..c.rect.x + c.rect.width).contains(&r.x)
                    && (c.rect.y..c.rect.y + c.rect.height).contains(&r.y)
            });
            assert!(inside, "{i}:{offset}");
            pages.push(page);
        }
    }
    pages.dedup();
    pages
}

#[test]
fn caret_and_points_agree_with_the_drawn_cell() {
    let (_, e) = sample();
    assert_eq!(round_trip(e.document(), AT), [0]);
    let (b, l) = lay(e.document());
    let m = cell_map(e.document(), &b, &l, AT);
    // 中央揃えの「あ」の描いた原点と、キャレットの左端が同じ。
    let page = page_display(&b, &l[0]);
    let drawn = page.items.iter().find_map(|i| match i {
        DisplayItem::Glyphs {
            text,
            origin,
            glyphs,
            ..
        } if text.starts_with('あ') => Some(origin.x + glyphs[0].x),
        _ => None,
    });
    let caret = m.caret(pos(1, 0)).unwrap().1;
    assert!((drawn.unwrap() - caret.x).abs() < 0.01);
    // 2段落にまたがる選択: 1段落目の文字・改行の分・2段落目の文字。
    let sel = m.selection_rects(pos(2, 1), pos(1, 1));
    assert_eq!(sel.len(), 3);
    assert_eq!(sel[0].1.x, m.caret(pos(1, 1)).unwrap().1.x);
    assert!(sel[2].1.y > sel[0].1.y);
}

/// `rows` 行2列。1列目の先頭のセルに `lines` 個の段落、2列目は番号。
fn long_table(rows: usize, lines: usize) -> Editor {
    let mut e = Editor::new(Document::new_blank());
    e.insert_table(0, rows, 2).unwrap();
    for r in 0..rows {
        e.set_cell_text(0, r, 1, &format!("{r}")).unwrap();
    }
    let text: Vec<String> = (0..lines).map(|i| format!("行{i}")).collect();
    let at = CellAt {
        block: 0,
        row: 0,
        cell: 0,
    };
    e.paste_text_in_cell(at, pos(0, 0), &text.join("\n"))
        .unwrap();
    e
}

#[test]
fn a_plain_cell_on_the_second_page() {
    let e = long_table(80, 1);
    let at = CellAt {
        block: 0,
        row: 70,
        cell: 1,
    };
    assert_eq!(round_trip(e.document(), at), [1]);
}

#[test]
fn a_merged_cell_continues_on_the_next_page() {
    let mut e = long_table(80, 70);
    e.merge_cells(0, 0, 0, 80, 1).unwrap();
    let at = CellAt {
        block: 0,
        row: 0,
        cell: 0,
    };
    let d = e.document();
    assert_eq!(round_trip(d, at), [0, 1]);
    let (b, l) = lay(d);
    let of = |page: usize| -> Vec<_> {
        let cells = page_cells(&b, &l[page]).into_iter();
        cells.filter(|c| (c.row, c.cell) == (0, 0)).collect()
    };
    let (one, two) = (of(0), of(1));
    assert_eq!((one.len(), two.len()), (1, 1));
    // 紙の本文の高さに収まり、続きは2ページ目の上端から始まる。
    let g = &b.geo;
    assert!(one[0].rect.height <= g.column_height() + 0.01);
    assert_eq!(two[0].rect.y, g.margins[0]);
    // 描いた行は重ならず、欠けない。
    let texts = |page: usize| -> Vec<String> {
        let items = page_display(&b, &l[page]).items.into_iter();
        items
            .filter_map(|i| match i {
                DisplayItem::Glyphs { text, .. } if text.starts_with('行') => Some(text),
                _ => None,
            })
            .collect()
    };
    let all: Vec<String> = [texts(0), texts(1)].concat();
    assert_eq!(all, (0..70).map(|i| format!("行{i}")).collect::<Vec<_>>());
    // 隠れたセルは編集もキャレットも無い。
    let hidden = CellAt { row: 3, ..at };
    assert_eq!(
        e.clone().apply_in_cell(hidden, ins(pos(0, 0), "x")),
        Err(EditError::OutOfRange)
    );
    assert!(CaretMap::for_cell(d, &b, &l, RevisionView::AllMarkup, hidden).is_none());
}

#[test]
fn pressing_an_empty_continuation_gives_the_end_of_the_cell() {
    let mut e = long_table(80, 1);
    e.merge_cells(0, 0, 0, 80, 1).unwrap();
    let at = CellAt {
        block: 0,
        row: 0,
        cell: 0,
    };
    let (b, l) = lay(e.document());
    let m = cell_map(e.document(), &b, &l, at);
    assert_eq!(m.hit(1, 100.0, 100.0), Some(pos(0, 2)));
    let other = CellAt { cell: 1, ..at };
    assert_eq!(
        cell_map(e.document(), &b, &l, other).hit(1, 100.0, 100.0),
        None
    );
}

#[test]
fn a_repeated_header_can_be_pressed_but_the_caret_stays_on_the_first_page() {
    let mut d = long_table(80, 1).into_document();
    if let Block::Table(t) = &mut d.body[0] {
        t.rows[0].is_header = true;
    }
    let at = CellAt {
        block: 0,
        row: 0,
        cell: 0,
    };
    assert_eq!(round_trip(&d, at), [0]);
    let (b, l) = lay(&d);
    let m = cell_map(&d, &b, &l, at);
    let c = page_cells(&b, &l[1])[0].rect;
    assert_eq!(m.hit(1, c.x + c.width - 1.0, c.y + 1.0), Some(pos(0, 2)));
    let sel = m.selection_rects(pos(0, 0), pos(0, 2));
    assert!(sel.iter().all(|s| s.0 == 0) && !sel.is_empty());
}

#[test]
fn loaded_vertical_merges_point_to_the_first_cell() {
    let c = |pr: &str, t: &str| {
        format!("<w:tc><w:tcPr>{pr}</w:tcPr><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:tc>")
    };
    let restart = "<w:vMerge w:val=\"restart\"/>";
    let go = "<w:vMerge/>";
    // 2列目（格子）が縦に続く。2行目は1列目を `gridBefore` で飛ばし、3行目は別の結合を始める。
    let body = format!(
        "<w:tbl><w:tr>{}{}</w:tr><w:tr><w:trPr><w:gridBefore w:val=\"1\"/></w:trPr>{}</w:tr><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl><w:p/>",
        c("", "a"),
        c(restart, "頭"),
        c("<w:vMerge w:val=\"continue\"/>", ""),
        c(go, "x"),
        c(restart, "b"),
        c("<w:gridSpan w:val=\"2\"/>", "c"),
        c(go, "d"),
    );
    let (pkg, mut e) = open(&body);
    let Block::Table(t) = &e.document().body[0] else {
        panic!()
    };
    let m = |row, col, row_span, col_span| CellMerge {
        row,
        col,
        row_span,
        col_span,
    };
    // 上と幅の違う縦の続き（4行目の2つ目）は、つながない
    assert_eq!(t.layout.merges, [m(0, 1, 2, 1), m(3, 0, 1, 2)]);
    let (b, l) = lay(e.document());
    let heads: Vec<_> = page_cells(&b, &l[0])
        .iter()
        .map(|c| (c.row, c.cell))
        .collect();
    assert_eq!(heads, [(0, 0), (0, 1), (2, 0), (2, 1), (3, 0), (3, 2)]);
    let at = |row, cell| CellAt {
        block: 0,
        row,
        cell,
    };
    assert_eq!(
        e.apply_in_cell(at(1, 1), ins(pos(1, 0), "x")),
        Err(EditError::OutOfRange)
    );
    assert!(e.apply_in_cell(at(1, 0), ins(pos(0, 0), "x")).is_err());
    assert_eq!(e.merge_cells(0, 0, 0, 1, 2), Err(EditError::OutOfRange));
    // 先頭のセルを変えても結合は残る。
    e.apply_in_cell(at(0, 1), ins(pos(1, 1), "!")).unwrap();
    let (xml, back) = save(&pkg, &e);
    assert_eq!(
        xml.matches("vMerge").count(),
        body.matches("vMerge").count()
    );
    assert_eq!(look(&back, at(0, 1)), [[run("頭!", false, false)]]);
    // 結合の中に行を足すと、結合が伸びて保存でも残る。消せば元の XML に戻る。
    e.insert_row(0, 1).unwrap();
    let (_, back) = save(&pkg, &e);
    let Block::Table(t) = &back.body[0] else {
        panic!()
    };
    assert_eq!(t.layout.merges, [m(0, 1, 3, 1), m(4, 0, 1, 2)]);
    e.delete_row(0, 1).unwrap();
    assert_eq!(save(&pkg, &e).0, xml);
}

/// セルの中の下線・取り消し線と、変更履歴の線も描く。
#[test]
fn underline_and_revision_marks_are_drawn_in_cells() {
    let strokes = |e: &Editor| {
        let (b, l) = lay(e.document());
        let items = page_display(&b, &l[0]).items;
        let n = items.iter();
        n.filter(|i| matches!(i, DisplayItem::Stroke { .. }))
            .count()
    };
    let (_, mut e) = sample();
    let before = strokes(&e);
    e.apply_in_cell(
        AT,
        Edit::SetRunEffects {
            from: pos(2, 0),
            to: pos(2, 1),
            underline: Some(true),
            strike: None,
            vert_align: None,
        },
    )
    .unwrap();
    assert_eq!(strokes(&e), before + 1);
    e.set_tracking("B", "d");
    e.apply_in_cell(AT, ins(pos(1, 0), "x")).unwrap();
    assert_eq!(strokes(&e), before + 2);
}

#[test]
fn find_and_replace_reach_cells_in_document_order() {
    use ppew_wml::find_replace::FindOptions;
    let (pkg, mut e) = open(&format!(
        "<w:p><w:r><w:t>あ前</w:t></w:r></w:p>{TABLE}<w:p><w:r><w:t>後あ</w:t></w:r></w:p>"
    ));
    let o = FindOptions::default();
    let hits = e.find_all("あ", &o).unwrap();
    let at: Vec<_> = hits.iter().map(|m| (m.cell, m.from)).collect();
    assert_eq!(
        at,
        [
            (None, pos(0, 0)),
            (Some(AT), pos(at[1].1.block, 0)),
            (None, pos(2, 1))
        ]
    );
    // 段落の切れ目やラン違いをまたぐ該当は、段落の中だけ。
    assert_eq!(e.find_all("いう", &o).unwrap()[0].cell, Some(AT));
    assert!(e.find_all("え二", &o).unwrap().is_empty());
    let before = e.document().clone();
    assert_eq!(e.replace_all("あ", "ア", &o), Ok(3));
    let (xml, doc) = save(&pkg, &e);
    assert_eq!(
        look(&doc, AT),
        [
            vec![run("アい", false, false), run("うえ", true, false)],
            vec![run("二段落", false, true)]
        ]
    );
    for keep in [
        "<w:shd w:fill=\"FFFF00\"/>",
        "<w:smartTag/>",
        "w:name=\"k\"",
    ] {
        assert!(xml.contains(keep), "{keep}: {xml}");
    }
    assert!(e.undo());
    assert_eq!(e.document(), &before);
    // 記録中のセルの置換は削除と挿入の印になる。
    e.set_tracking("A", "2026-01-01T00:00:00Z");
    let m = e.find_all("いう", &o).unwrap()[0];
    e.replace_match(m, "X").unwrap();
    assert_eq!(list(e.document()).len(), 2);
    save(&pkg, &e);
}

#[test]
fn a_selection_across_a_table_colors_its_cells() {
    let (_, e) = sample();
    let d = e.document();
    let (b, l) = lay(d);
    let m = CaretMap::new(d, &b, &l, RevisionView::AllMarkup);
    let cells: Vec<_> = page_cells(&b, &l[0]).iter().map(|c| c.rect).collect();
    assert_eq!(cells.len(), 2);
    let colored = |from: Pos, to: Pos| -> usize {
        let sel = m.selection_rects(from, to);
        cells.iter().filter(|&&c| sel.contains(&(0, c))).count()
    };
    assert_eq!(colored(pos(0, 0), pos(2, 0)), 2);
    assert_eq!(colored(pos(2, 0), pos(0, 1)), 2);
    assert_eq!(colored(pos(0, 0), pos(0, 1)), 0);
}

/// 本文の段落と表の全セル（入れ子の表も）の、文字のあるランと段落。
fn every(blocks: &[Block], out: &mut Vec<Paragraph>) {
    for b in blocks {
        match b {
            Block::Paragraph(p) if p.runs.iter().any(|r| !r.text.is_empty()) => out.push(p.clone()),
            Block::Table(t) => t
                .rows
                .iter()
                .flat_map(|r| &r.cells)
                .for_each(|c| every(c, out)),
            _ => {}
        }
    }
}

#[test]
fn formats_across_a_table_reach_every_cell() {
    let nested = "<w:tc><w:tbl><w:tr><w:tc><w:p><w:r><w:t>内</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/></w:tc></w:tr></w:tbl>";
    let table = TABLE.replace("</w:tr></w:tbl>", nested);
    let (pkg, mut e) = open(&format!(
        "<w:p><w:r><w:t>前</w:t></w:r></w:p>{table}<w:p><w:r><w:t>後</w:t></w:r></w:p>"
    ));
    let before = e.document().clone();
    let (from, to) = (pos(0, 0), pos(2, 1));
    let edits = [
        Edit::SetRunFormat {
            from,
            to,
            bold: Some(true),
            italic: Some(true),
        },
        Edit::SetRunStyle {
            from,
            to,
            font: Some(Some("Arial".into())),
            size: Some(Some(40)),
            color: Some(Some("FF0000".into())),
        },
        Edit::SetRunEffects {
            from,
            to,
            underline: Some(true),
            strike: Some(true),
            vert_align: Some(Some(VertAlign::Superscript)),
        },
        Edit::SetAlign {
            from,
            to,
            align: Some(Align::Right),
        },
    ];
    let done = |d: &Document, i: usize| {
        let mut ps = vec![];
        every(&d.body, &mut ps);
        assert_eq!(ps.len(), 6, "{ps:?}");
        for p in &ps {
            for r in p.runs.iter().filter(|r| !r.text.is_empty()) {
                let ok = match i {
                    0 => r.bold && r.italic,
                    1 => {
                        r.font.as_deref() == Some("Arial")
                            && r.size == Some(40)
                            && r.color.as_deref() == Some("FF0000")
                    }
                    2 => r.underline && r.strike && r.vert_align == Some(VertAlign::Superscript),
                    _ => p.props.align == Some(Align::Right),
                };
                assert!(ok, "{i}: {r:?}");
            }
        }
    };
    for tracking in [false, true] {
        if tracking {
            e.set_tracking("A", "2026-01-01T00:00:00Z");
        }
        for (i, edit) in edits.iter().enumerate() {
            e.apply(edit.clone()).unwrap();
            done(e.document(), i);
            done(&save(&pkg, &e).1, i);
            match i {
                2 => assert!(e.run_effects(from, to).unwrap().underline),
                3 => assert_eq!(e.align(from, to), Ok(Some(Align::Right))),
                _ => {}
            }
            assert!(e.undo());
            assert_eq!(e.document(), &before, "{tracking} {i}");
        }
    }
}

#[test]
fn paragraph_styles_and_lists_across_a_table_do_not_fail() {
    let (pkg, mut e) = sample();
    e.apply_style(0, 2, None).unwrap();
    e.start_list(0, 2, false).unwrap();
    e.shift_list_level(0, 2, 1).unwrap();
    save(&pkg, &e);
    e.remove_list(0, 2).unwrap();
    save(&pkg, &e);
}
