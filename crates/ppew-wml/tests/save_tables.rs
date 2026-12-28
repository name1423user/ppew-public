//! UI-2j: 表の列の幅・結合・罫線・塗りを保存し、開き直して同じ見た目になること（AC-009）。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::display_list::DisplayItem;
use ppew_core::package::{Limits, Package, open_package_bytes};
use ppew_wml::cell_edit::CellAt;
use ppew_wml::docx::load_package;
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::numbering::labels;
use ppew_wml::page_display::{layout_body, page_cells, page_display, paginate_body};
use ppew_wml::save::{save_edited, save_new};

fn open(bytes: Vec<u8>) -> (Package, Editor) {
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let e = Editor::new(load_package(&pkg).unwrap());
    (pkg, e)
}

fn table(d: &Document, block: usize) -> &Table {
    match &d.body[block] {
        Block::Table(t) => t,
        b => panic!("{b:?}"),
    }
}

fn text(blocks: &[Block]) -> String {
    let mut out = vec![];
    for b in blocks {
        if let Block::Paragraph(p) = b {
            out.push(p.runs.iter().map(|r| r.text.as_str()).collect::<String>());
        }
    }
    out.join("/")
}

/// 画面に出る表: セルの位置と大きさ（0.1pt）・文字・塗り・罫線。
fn look(d: &Document) -> Vec<String> {
    let body = layout_body(d);
    let mut out = vec![];
    for page in paginate_body(&body) {
        for c in page_cells(&body, &page) {
            let t = table(d, c.block);
            let r = [c.rect.x, c.rect.y, c.rect.width, c.rect.height];
            let r = r.map(|v| (v * 10.0).round() as i64);
            let fill = t
                .layout
                .fills
                .iter()
                .find(|f| (f.0, f.1) == (c.row, c.cell));
            let border = t.layout.border.clone().unwrap_or(Border {
                width: 4,
                color: "000000".into(),
            });
            out.push(format!(
                "{:?} {r:?} {} {:?} {border:?}",
                (c.row, c.cell),
                text(&t.rows[c.row].cells[c.cell]),
                fill.map(|f| &f.2)
            ));
        }
    }
    out
}

/// 1pt の丸めの差は見ない（幅は twip の整数で書く）。
fn same(what: &str, a: &Document, b: &Document) {
    let (a, b) = (look(a), look(b));
    assert!(!a.is_empty());
    assert_eq!(a.len(), b.len(), "{what}\n{a:#?}\n{b:#?}");
    for (x, y) in a.iter().zip(&b) {
        let split = |s: &str| {
            let (i, j) = (s.find('[').unwrap(), s.find(']').unwrap());
            let n: Vec<i64> = s[i + 1..j]
                .split(", ")
                .map(|v| v.parse().unwrap())
                .collect();
            (format!("{}{}", &s[..i], &s[j..]), n)
        };
        let ((s, n), (t, m)) = (split(x), split(y));
        assert_eq!(s, t, "{what}");
        assert!(
            n.iter().zip(&m).all(|(a, b)| (a - b).abs() <= 10),
            "{what}: {x} {y}"
        );
    }
}

/// 子の並びが ECMA-376 の順で、重なりが無いこと。
fn ordered(xml: &str) {
    for (tag, order) in [
        (
            "tblPr",
            "tblStyle tblpPr tblOverlap bidiVisual tblStyleRowBandSize tblStyleColBandSize tblW jc tblCellSpacing tblInd tblBorders shd tblLayout tblCellMar tblLook tblCaption",
        ),
        (
            "tcPr",
            "cnfStyle tcW gridSpan vMerge tcBorders shd noWrap tcMar textDirection tcFitText vAlign hideMark",
        ),
    ] {
        let order: Vec<&str> = order.split(' ').collect();
        for pr in xml.split(&format!("<w:{tag}>")).skip(1) {
            let pr = pr.split(&format!("</w:{tag}>")).next().unwrap();
            let at: Vec<usize> = pr
                .split("<w:")
                .filter_map(|s| {
                    let name = s.split([' ', '/', '>']).next().unwrap();
                    order.iter().position(|o| *o == name)
                })
                .collect();
            assert!(at.windows(2).all(|w| w[0] < w[1]), "{pr}");
        }
    }
    // 行の `tc` の幅の合計が、表の格子とそろう
    for t in xml.split("<w:tbl>").skip(1) {
        let t = t.split("</w:tbl>").next().unwrap();
        let cols = t.matches("<w:gridCol ").count();
        for r in t.split("</w:tr>").filter(|r| r.contains("<w:tr")) {
            let num = |k: &str| -> usize {
                let key = format!("<w:{k} w:val=\"");
                let v = r.split(&key).skip(1);
                v.map(|s| s.split('"').next().unwrap().parse::<usize>().unwrap())
                    .sum()
            };
            let tcs = r.matches("<w:tc>").count() + r.matches("<w:tc ").count();
            let spans = r.matches("<w:gridSpan ").count();
            let n = tcs - spans + num("gridSpan") + num("gridBefore") + num("gridAfter");
            assert_eq!(n, cols, "{r}");
        }
    }
}

fn save(pkg: Option<&Package>, e: &Editor) -> Vec<u8> {
    let out = match pkg {
        Some(p) => save_edited(p, e),
        None => save_new(e.document()),
    }
    .unwrap();
    assert_wellformed_docx(&out);
    ordered(&part_text(&out, "word/document.xml"));
    out
}

fn first_table(e: &Editor) -> usize {
    let mut b = e.document().body.iter();
    b.position(|b| matches!(b, Block::Table(_))).unwrap()
}

type Op = (&'static str, fn(&mut Editor, usize));

const BORDER: fn() -> Option<Border> = || {
    Some(Border {
        width: 12,
        color: "00AA00".into(),
    })
};

/// 4 行 × 4 列の `r行c列` の文字の表に行う操作。
const OPS: &[Op] = &[
    ("幅", |e, b| e.set_col_width(b, 1, 900).unwrap()),
    ("塗り", |e, b| {
        e.set_cell_fill(b, 1, 1, Some("FFEE00")).unwrap()
    }),
    ("罫線", |e, b| e.set_table_border(b, BORDER()).unwrap()),
    ("罫線なし", |e, b| {
        let width = 0;
        let color = "000000".into();
        e.set_table_border(b, Some(Border { width, color }))
            .unwrap()
    }),
    ("右と結合", |e, b| e.merge_cells(b, 0, 1, 1, 2).unwrap()),
    ("下と結合", |e, b| e.merge_cells(b, 1, 0, 2, 1).unwrap()),
    ("四角に結合", |e, b| {
        e.merge_cells(b, 1, 1, 3, 2).unwrap()
    }),
    ("結合の先頭の行を消す", |e, b| {
        e.set_cell_fill(b, 1, 1, Some("00FFEE")).unwrap();
        e.merge_cells(b, 1, 1, 2, 2).unwrap();
        e.delete_row(b, 1).unwrap();
        assert!(text(&table(e.document(), b).rows[1].cells[1]).contains("r1c1"));
    }),
    ("結合の先頭の列を消す", |e, b| {
        e.merge_cells(b, 1, 1, 2, 2).unwrap();
        e.delete_col(b, 1).unwrap();
        assert!(text(&table(e.document(), b).rows[1].cells[1]).contains("r1c1"));
    }),
    ("結合の中に行と列を足す", |e, b| {
        e.merge_cells(b, 1, 1, 2, 2).unwrap();
        e.insert_row(b, 2).unwrap();
        e.insert_col(b, 2).unwrap();
        e.set_cell_text(b, 0, 2, "新しい列").unwrap();
    }),
    ("行と列を足す・消す", |e, b| {
        e.insert_col(b, 0).unwrap();
        e.insert_row(b, 4).unwrap();
        e.delete_col(b, 3).unwrap();
        e.delete_row(b, 0).unwrap();
        e.set_cell_text(b, 3, 0, "足した行").unwrap();
    }),
    ("結合して解く", |e, b| {
        e.merge_cells(b, 0, 0, 2, 2).unwrap();
        e.unmerge_cells(b, 0, 0).unwrap();
        e.set_cell_text(b, 0, 1, "後から").unwrap();
    }),
];

/// `r行c列` の 4×4 の表のある文書。`loaded` なら保存して開き直した物。
fn grid(loaded: bool) -> (Option<Package>, Editor, usize) {
    let mut e = Editor::new(Document::new_blank());
    e.insert_table(0, 4, 4).unwrap();
    for r in 0..4 {
        for c in 0..4 {
            e.set_cell_text(0, r, c, &format!("r{r}c{c}")).unwrap();
        }
    }
    if !loaded {
        return (None, e, 0);
    }
    let (pkg, e) = open(save(None, &e));
    (Some(pkg), e, 0)
}

#[test]
fn each_table_operation_survives_save_and_reopen() {
    for loaded in [false, true] {
        for (name, op) in OPS {
            let (pkg, mut e, b) = grid(loaded);
            op(&mut e, b);
            let (_, back) = open(save(pkg.as_ref(), &e));
            same(&format!("{loaded} {name}"), e.document(), back.document());
        }
    }
}

/// 操作を順に重ね、そのたびに保存して開き直す。読み込んだ結合をさらに変えることになる。
#[test]
fn operations_on_reopened_merges_survive() {
    let (pkg, mut e, b) = grid(false);
    let mut pkg = pkg;
    let steps: &[Op] = &[
        ("結合", |e, b| {
            e.merge_cells(b, 0, 0, 2, 2).unwrap();
            e.merge_cells(b, 2, 1, 1, 3).unwrap();
        }),
        ("列を足す", |e, b| e.insert_col(b, 1).unwrap()),
        ("解いて別の結合", |e, b| {
            e.unmerge_cells(b, 0, 0).unwrap();
            e.set_cell_text(b, 1, 1, "x").unwrap();
            e.merge_cells(b, 0, 2, 3, 1).unwrap_err();
            e.merge_cells(b, 0, 1, 2, 2).unwrap();
        }),
        ("先頭を消す", |e, b| {
            e.delete_row(b, 0).unwrap();
            e.delete_col(b, 1).unwrap();
        }),
        ("塗りと罫線", |e, b| {
            e.set_cell_fill(b, 1, 0, Some("123456")).unwrap();
            e.set_table_border(b, BORDER()).unwrap();
            e.set_col_width(b, 0, 3000).unwrap();
        }),
    ];
    for (name, op) in steps {
        op(&mut e, b);
        let out = save(pkg.as_ref(), &e);
        let (p, back) = open(out);
        same(name, e.document(), back.document());
        (pkg, e) = (Some(p), back);
    }
}

#[test]
fn tables_in_the_fixtures_take_every_operation() {
    let mut seen = 0;
    for name in ["writer_basic.docx", "writer_poc.docx", "writer_layout.docx"] {
        let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        let bytes = std::fs::read(path).unwrap();
        let (_, e) = open(bytes.clone());
        if !e
            .document()
            .body
            .iter()
            .any(|b| matches!(b, Block::Table(_)))
        {
            continue;
        }
        seen += 1;
        let ops: &[Op] = &[
            ("幅", |e, b| e.set_col_width(b, 0, 1500).unwrap()),
            ("塗り", |e, b| {
                e.set_cell_fill(b, 0, 0, Some("FFEE00")).unwrap()
            }),
            ("罫線", |e, b| e.set_table_border(b, BORDER()).unwrap()),
            ("行", |e, b| e.insert_row(b, 1).unwrap()),
            ("列", |e, b| e.insert_col(b, 1).unwrap()),
            ("行を消す", |e, b| e.delete_row(b, 1).unwrap()),
            ("結合", |e, b| {
                e.insert_row(b, 0).unwrap();
                e.merge_cells(b, 0, 0, 1, 2).unwrap()
            }),
        ];
        for (op_name, op) in ops {
            let (pkg, mut e) = open(bytes.clone());
            let b = first_table(&e);
            op(&mut e, b);
            let (_, back) = open(save(Some(&pkg), &e));
            same(&format!("{name} {op_name}"), e.document(), back.document());
        }
    }
    assert!(seen > 0);
}

/// 元の表の設定のうち、変えた所だけが変わる。
#[test]
fn untouched_table_properties_stay_as_they_were() {
    let tc = |pr: &str, t: &str| {
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/>{pr}<w:vAlign w:val=\"center\"/></w:tcPr><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:tc>"
        )
    };
    let edge = "<w:tcBorders><w:top w:val=\"double\" w:sz=\"6\"/><w:tl2br w:val=\"single\" w:sz=\"4\"/></w:tcBorders>";
    let body = format!(
        "<w:tbl><w:tblPr><w:tblStyle w:val=\"T\"/><w:tblW w:w=\"4000\" w:type=\"dxa\"/><w:jc w:val=\"center\"/><w:tblLook w:val=\"04A0\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid><w:tr w:rsidR=\"00A1\"><w:trPr><w:trHeight w:val=\"600\"/></w:trPr>{}{}</w:tr><w:bookmarkStart w:id=\"7\" w:name=\"k\"/><w:tr>{}{}</w:tr><w:bookmarkEnd w:id=\"7\"/></w:tbl><w:p/>",
        tc(edge, "a"),
        tc("<w:tcMar><w:left w:w=\"1\" w:type=\"dxa\"/></w:tcMar>", "b"),
        tc("", "c"),
        tc(
            "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"abcdef\"/>",
            "d"
        ),
    );
    let bytes = mini_docx(&body, &[], "", "");
    let (pkg, mut e) = open(bytes.clone());
    let l = &table(e.document(), 0).layout;
    assert_eq!(l.fills, [(1, 1, "ABCDEF".to_string())]);
    assert_eq!(l.col_widths, [Some(2000), Some(2000)]);
    let before = part_text(&bytes, "word/document.xml");

    // 塗り: そのセルの shd だけ
    e.set_cell_fill(0, 0, 0, Some("111111")).unwrap();
    let x = part_text(&save(Some(&pkg), &e), "word/document.xml");
    let shd = "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"111111\"/>";
    assert_eq!(
        x,
        before.replacen("</w:tcBorders>", &format!("</w:tcBorders>{shd}"), 1)
    );
    e.set_cell_fill(0, 0, 0, None).unwrap();
    let x = part_text(&save(Some(&pkg), &e), "word/document.xml");
    assert_eq!(x, before);

    // 行を足して幅と罫線を変えても、行の高さ・揃え・スタイル・ブックマーク・斜線は残る
    e.insert_row(0, 1).unwrap();
    e.set_col_width(0, 0, 3000).unwrap();
    e.set_table_border(0, BORDER()).unwrap();
    let x = part_text(&save(Some(&pkg), &e), "word/document.xml");
    for keep in [
        "<w:tblStyle w:val=\"T\"/><w:tblW w:w=\"5000\"",
        "<w:jc w:val=\"center\"/><w:tblBorders>",
        "<w:tblLook ",
        "<w:tr w:rsidR=\"00A1\"><w:trPr><w:trHeight w:val=\"600\"/></w:trPr>",
        "<w:tcBorders><w:tl2br w:val=\"single\" w:sz=\"4\"/></w:tcBorders>",
        "<w:tcMar>",
        "w:fill=\"abcdef\"",
        "<w:bookmarkStart ",
        "<w:bookmarkEnd ",
    ] {
        assert_eq!(x.matches(keep).count(), 1, "{keep}: {x}");
    }
    assert_eq!(x.matches("<w:vAlign ").count(), 4);
    assert!(!x.contains("double"));
}

/// 隠れるセルの文字・画像・リンクは、結合すると先頭のセルに移り、元の XML のまま残る。
#[test]
fn merging_moves_the_hidden_content_with_its_xml() {
    let link = "<w:p><w:hyperlink w:anchor=\"k\"><w:r><w:t>リンク</w:t></w:r></w:hyperlink></w:p>";
    let sym = "<w:p><w:r><w:sym w:font=\"Wingdings\" w:char=\"F04A\"/></w:r><w:r><w:t>q</w:t></w:r></w:p>";
    let mark = "<w:bookmarkStart w:id=\"1\" w:name=\"k\"/><w:bookmarkEnd w:id=\"1\"/>";
    let tc = |x: &str| format!("<w:tc><w:tcPr><w:noWrap/></w:tcPr>{x}</w:tc>");
    let body = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl><w:p/>",
        tc("<w:p/>"),
        tc(link),
        tc(&format!("<w:p/>{mark}")),
        tc(sym),
    );
    let (pkg, mut e) = open(mini_docx(&body, &[], "", ""));
    e.merge_cells(0, 0, 0, 2, 2).unwrap();
    let at = CellAt {
        block: 0,
        row: 0,
        cell: 0,
    };
    let x = part_text(&save(Some(&pkg), &e), "word/document.xml");
    assert!(x.contains(&format!("{link}{mark}{sym}")), "{x}");
    assert_eq!(x.matches("<w:tc>").count(), 2);
    // 移した段落をさらに直す・分ける
    let i = at.blocks(e.document()).unwrap();
    let i = i
        .iter()
        .rposition(|b| matches!(b, Block::Paragraph(_)))
        .unwrap();
    let pos = Pos {
        block: i,
        offset: 1,
    };
    let text = "z".to_string();
    e.apply_in_cell(at, Edit::InsertText { pos, text }).unwrap();
    e.apply_in_cell(at, Edit::SplitParagraph { pos }).unwrap();
    let out = save(Some(&pkg), &e);
    let x = part_text(&out, "word/document.xml");
    assert!(x.contains("w:char=\"F04A\"") && x.contains(link), "{x}");
    let (_, back) = open(out);
    same("移した後", e.document(), back.document());
}

/// 大きな `gridSpan`・`gridBefore` で大量のセルを作らせない。
#[test]
fn huge_spans_are_not_expanded() {
    let tc = "<w:tc><w:tcPr><w:gridSpan w:val=\"4000000000\"/></w:tcPr><w:p/></w:tc>";
    let body = format!(
        "<w:tbl><w:tr><w:trPr><w:gridBefore w:val=\"4000000000\"/></w:trPr>{tc}{tc}</w:tr></w:tbl><w:p/>"
    );
    let (_, e) = open(mini_docx(&body, &[], "", ""));
    assert_eq!(table(e.document(), 0).rows[0].cells.len(), 2);
    let row = "<w:tr><w:tc><w:tcPr><w:gridSpan w:val=\"63\"/></w:tcPr><w:p/></w:tc></w:tr>";
    let many = format!("<w:tbl>{}</w:tbl>", row.repeat(2000));
    let (_, e) = open(mini_docx(&format!("{many}{many}<w:p/>"), &[], "", ""));
    assert_eq!(table(e.document(), 0).rows[0].cells.len(), 63);
    assert_eq!(table(e.document(), 1).rows[0].cells.len(), 1);
}

/// 行ごとにセルの数が違う .rtf の表。
#[test]
fn uneven_rtf_rows_look_the_same_after_saving() {
    let rtf = br"{\rtf1\ansi \trowd\cellx100\cellx200\cellx300\intbl a\cell b\cell c\cell\row\trowd\cellx300\intbl d\cell\row \pard z\par}";
    let d = ppew_wml::rtf::load_rtf_bytes(rtf).unwrap().doc;
    let e = Editor::new(d);
    let (_, back) = open(save(None, &e));
    same("rtf", e.document(), back.document());
    assert_eq!(table(back.document(), 0).layout.merges[0].col_span, 3);
}

/// セルの中の番号・記号と画像も描く。番号は本文と続けて、文書の順に数える。
#[test]
fn labels_and_images_in_cells_are_drawn() {
    let mut e = Editor::new(Document::new_blank());
    e.insert_table(0, 1, 2).unwrap();
    e.set_cell_text(0, 0, 0, "項目").unwrap();
    let texts = |d: &Document| {
        let body = layout_body(d);
        let page = &paginate_body(&body)[0];
        let items = page_display(&body, page).items;
        let runs = |i: &&DisplayItem| matches!(i, DisplayItem::Glyphs { .. });
        let images: Vec<_> = items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::Image { origin, size, .. } => Some((*origin, *size)),
                _ => None,
            })
            .collect();
        let cells = page_cells(&body, page);
        (items.iter().filter(runs).count(), images, cells[0].rect)
    };
    let (plain, images, cell) = texts(e.document());
    assert!(images.is_empty());

    e.start_list(1, 1, true).unwrap();
    let mut d = e.document().clone();
    let number = match &d.body[1] {
        Block::Paragraph(p) => p.numbering.clone(),
        _ => None,
    };
    assert!(number.is_some());
    let before = texts(&d).0;
    let Block::Table(t) = &mut d.body[0] else {
        panic!()
    };
    let Block::Paragraph(p) = &mut t.rows[0].cells[0][0] else {
        panic!()
    };
    p.numbering = number;
    assert_eq!(texts(&d).0, before + 1);
    assert!(before >= plain);
    assert_eq!(labels(&d)[1].as_deref(), Some("2."));

    // 40pt × 30pt の行内の画像: セルの中に置き、行がその分だけ高くなる
    let image = |wrap| Run {
        new_image: Some(NewImage {
            id: 0,
            ext: "png".into(),
            bytes: vec![1],
            cx: 40 * 12700,
            cy: 30 * 12700,
            wrap,
        }),
        ..Default::default()
    };
    let with = |wrap| {
        let mut d = d.clone();
        let Block::Table(t) = &mut d.body[0] else {
            panic!()
        };
        let Block::Paragraph(p) = &mut t.rows[0].cells[0][0] else {
            panic!()
        };
        p.runs.push(image(wrap));
        d
    };
    let (_, images, tall) = texts(&with(None));
    assert_eq!(images.len(), 1);
    let (at, size) = images[0];
    assert!((tall.height - cell.height - 30.0).abs() < 0.1);
    assert!(at.x >= tall.x && at.x + size.width <= tall.x + tall.width);
    assert!((at.y + size.height - tall.y - tall.height).abs() < 0.1);
    let (_, images, floating) = texts(&with(Some(Wrap::InFront)));
    assert_eq!((images.len(), images[0].0.y), (1, floating.y));
    assert_eq!(floating.height, cell.height);

    // 保存して開き直しても、画像はセルの中に残る
    let e = Editor::new(with(None));
    let (_, back) = open(save(None, &e));
    let blocks = &table(back.document(), 0).rows[0].cells[0];
    let n = |b: &Block| match b {
        Block::Paragraph(p) => p.images.len(),
        _ => 0,
    };
    assert_eq!(blocks.iter().map(n).sum::<usize>(), 1);
    same("画像", e.document(), back.document());
}

/// コンテンツコントロールに包まれた行とセルも読め、直すと包みの中に書く。
#[test]
fn rows_and_cells_in_content_controls_are_read_and_kept_wrapped() {
    let tc = |t: &str| format!("<w:tc><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:tc>");
    let wrap = |x: String| format!("<w:sdt><w:sdtContent>{x}</w:sdtContent></w:sdt>");
    let cells = format!("<w:tr>{}</w:tr>", wrap(tc("b") + &tc("c")));
    let row = wrap(format!("<w:tr>{}{}</w:tr>", tc("d"), tc("e")));
    let body = format!(
        "<w:tbl><w:tblPr/><w:tr>{}{}</w:tr>{cells}{row}</w:tbl><w:p/>",
        tc("a"),
        tc("a")
    );
    let (pkg, mut e) = open(mini_docx(&body, &[], "", ""));
    let read = |d: &Document| -> Vec<String> {
        let rows = &table(d, 0).rows;
        rows.iter()
            .flat_map(|r| r.cells.iter().map(|c| text(c)))
            .collect()
    };
    assert_eq!(read(e.document()), ["a", "a", "b", "c", "d", "e"]);
    e.set_cell_text(0, 1, 0, "z").unwrap();
    e.set_cell_text(0, 2, 1, "y").unwrap();
    e.set_col_width(0, 0, 1500).unwrap();
    let out = save_edited(&pkg, &e).unwrap();
    let x = part_text(&out, "word/document.xml");
    assert_eq!(x.matches("<w:sdt><w:sdtContent>").count(), 2, "{x}");
    let (_, back) = open(out);
    assert_eq!(read(back.document()), ["a", "a", "z", "c", "d", "y"]);
}
