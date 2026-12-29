//! 段落の文字の編集（PD-M1-7b、POC-003）。見本は自作（`fixtures.rs`）。

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

#[path = "fixtures.rs"]
mod fx;

use ppew_pdfcore::load::{Limits, open_hayro};
use ppew_pdfcore::save::SaveError;
use ppew_pdfcore::text_edit::{
    EditResult, EditUnit, RESIDUE_NOTICE, TextBlock, TextStyle, edit_block, edit_block_checked,
    edit_block_reporting, page_text_blocks,
};

const P1: [&str; 4] = [
    "the quick brown fox jumps over",
    "a lazy dog and then runs into",
    "the forest where owls are still",
    "awake",
];

fn blocks(pdf: &[u8]) -> Vec<TextBlock> {
    let l = Limits::default();
    page_text_blocks(&open_hayro(pdf.to_vec(), "", &l).unwrap(), 0, &l).unwrap()
}

fn texts(b: &TextBlock) -> Vec<&str> {
    b.lines.iter().map(|l| l.text.as_str()).collect()
}

fn para() -> Vec<u8> {
    fx::text_page(&fx::lines_at(50, 780, 12, 16, &P1))
}

#[test]
fn text_edit_poc_edit_replaces_text_and_keeps_original_bytes() {
    let src = para();
    let b = blocks(&src);
    let out = edit_block(&src, 0, &b[0], "short new text", &Limits::default()).unwrap();
    assert_eq!(&out[..src.len()], src.as_slice());
    let after = blocks(&out);
    assert_eq!(after.len(), 1);
    assert_eq!(texts(&after[0]), vec!["short new text"]);
    assert!((after[0].lines[0].baseline - b[0].lines[0].baseline).abs() < 0.5);
    assert!((after[0].lines[0].x0 - 50.0).abs() < 1.0);
    // pdftotext があれば、新しい文字が取れる（CI には無いので飛ばす）。
    let dir = env!("CARGO_TARGET_TMPDIR");
    let path = format!("{dir}/text_edit_pdftotext.pdf");
    std::fs::write(&path, &out).unwrap();
    if let Some(s) = fx::pdftotext(std::path::Path::new(&path)) {
        assert!(s.contains("short new text"), "{s}");
    } else {
        eprintln!("pdftotext が無いので飛ばす");
    }
}

#[test]
fn text_edit_poc_edit_wraps_to_paragraph_width() {
    let src = para();
    let b = blocks(&src);
    let long = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen";
    let out = edit_block(&src, 0, &b[0], long, &Limits::default()).unwrap();
    let after = blocks(&out);
    assert_eq!(after.len(), 1, "{after:?}");
    let right = b[0].lines.iter().map(|l| l.x1).fold(0.0, f64::max);
    assert!(after[0].lines.len() > 2);
    assert!(after[0].lines.iter().all(|l| l.x1 <= right + 1.0));
    assert_eq!(texts(&after[0]).join(" "), long);
    // 行間は元のまま。
    let gap = |b: &TextBlock| b.lines[1].baseline - b.lines[0].baseline;
    assert!((gap(&after[0]) - gap(&b[0])).abs() < 0.5);
}

#[test]
fn text_edit_poc_edit_keeps_other_paragraphs_and_can_delete() {
    let a = fx::lines_at(50, 780, 12, 16, &P1);
    let other = fx::lines_at(50, 500, 12, 16, &["a separate paragraph", "stays here"]);
    let src = fx::text_page(&format!("{a}{other}"));
    let b = blocks(&src);
    assert_eq!(b.len(), 2);
    let out = edit_block(&src, 0, &b[0], "", &Limits::default()).unwrap();
    let after = blocks(&out);
    assert_eq!(after.len(), 1);
    assert_eq!(texts(&after[0]), vec!["a separate paragraph", "stays here"]);
    // 改行（段落内）は行を分ける。
    let out = edit_block(&src, 0, &b[1], "x\ny", &Limits::default()).unwrap();
    assert_eq!(texts(&blocks(&out)[1]), vec!["x", "y"]);
}

#[test]
fn text_edit_poc_single_line_does_not_wrap() {
    let src = fx::text_page(
        "BT /F1 12 Tf 50 780 Td (left) Tj ET\nBT /F1 12 Tf 400 780 Td (right) Tj ET\n",
    );
    let b = blocks(&src);
    assert!(b.iter().all(|b| b.unit == EditUnit::SingleLine));
    let long = "a very long single line, not wrapped";
    let out = edit_block(&src, 0, &b[0], long, &Limits::default()).unwrap();
    let after = blocks(&out);
    let edited = after
        .iter()
        .find(|b| b.lines[0].text.starts_with("a very"))
        .unwrap();
    assert_eq!(edited.lines.len(), 1);
    assert_eq!(edited.lines[0].text, long);
    assert!(after.iter().any(|b| b.lines[0].text == "right"));
    assert_eq!(
        edit_block(&src, 0, &b[0], "a\nb", &Limits::default()),
        Err(SaveError::Invalid)
    );
}

#[test]
fn text_edit_poc_edit_japanese() {
    let src = fx::text_ja_lines(
        &["日本語の段落の最初の行です。", "二行目もほぼ同じ長さです"],
        14,
        20,
    );
    let b = blocks(&src);
    assert_eq!(b.len(), 1);
    let new = "日本語の文章を書き直しました。折り返しも日本語の文字の間で行われます。";
    let out = edit_block(&src, 0, &b[0], new, &Limits::default()).unwrap();
    assert_eq!(&out[..src.len()], src.as_slice());
    let after = blocks(&out);
    assert_eq!(after.len(), 1, "{after:?}");
    assert!(after[0].lines.len() >= 2);
    assert_eq!(texts(&after[0]).concat(), new);
}

#[test]
fn text_edit_poc_edit_rejects_bad_input() {
    let src = para();
    let b = blocks(&src);
    let l = Limits::default();
    assert_eq!(
        edit_block(&src, 0, &b[0], "a\u{E000}", &l),
        Err(SaveError::NoGlyph('\u{E000}'))
    );
    assert_eq!(edit_block(&src, 5, &b[0], "x", &l), Err(SaveError::NoPage));
    let mut stale = b[0].clone();
    stale.lines[0].baseline = 400.0;
    stale.lines.truncate(1);
    assert_eq!(
        edit_block(&src, 0, &stale, "x", &l),
        Err(SaveError::Unsupported)
    );
    let tiny = Limits {
        max_text_chars: 3,
        ..Limits::default()
    };
    assert!(edit_block(&src, 0, &b[0], "abcd", &tiny).is_err());
    assert!(edit_block(&src, 0, &b[0], "abc", &tiny).is_ok());
    assert!(edit_block(b"junk", 0, &b[0], "x", &l).is_err());
}

/// 新しい版のページの内容ストリーム（文字列は読める形）。
fn page_content(pdf: &[u8]) -> String {
    let d = lopdf::Document::load_mem(pdf).unwrap();
    let id = *d.get_pages().get(&1).unwrap();
    String::from_utf8_lossy(&d.get_page_content(id)).into_owned()
}

/// `text` で始まるブロックの (x0, baseline)。
fn at(pdf: &[u8], text: &str) -> (f64, f64) {
    let b = blocks(pdf);
    let l = &b
        .iter()
        .find(|b| b.lines[0].text.starts_with(text))
        .unwrap_or_else(|| panic!("{text}: {b:?}"))
        .lines[0];
    (l.x0, l.baseline)
}

#[test]
fn text_edit_removes_text_and_keeps_following_text_in_place() {
    // 同じ BT で移動なしに続く文字表示。`secret` だけを消し、後ろの `after`・`tail` は元の位置のまま。
    for (state, show) in [
        ("", "(secret) Tj [-20000] TJ"),
        ("", "[(sec) -100 (ret) -20000] TJ"),
        ("2 Tc 5 Tw 80 Tz", "(secret x) Tj [-20000] TJ"),
        ("14 TL", "(secret) ' [-20000] TJ"),
        ("14 TL", "3 1 (secret) \" [-20000] TJ"),
    ] {
        let src = fx::text_page(&format!(
            "BT /F1 12 Tf {state} 50 780 Td {show} (after) Tj (tail) Tj ET\n"
        ));
        let b = blocks(&src);
        let target = b
            .iter()
            .find(|b| b.lines[0].text.starts_with("sec"))
            .unwrap();
        let out = edit_block_reporting(&src, 0, target, "", &Limits::default()).unwrap();
        assert_eq!(out.notice.filter(|n| *n == RESIDUE_NOTICE), None, "{show}");
        let c = page_content(&out.bytes);
        assert!(!c.contains("sec") && !c.contains("3 Tr"), "{show}: {c}");
        assert!(c.contains("(after)"), "{show}: {c}");
        let (before, after) = (at(&src, "after"), at(&out.bytes, "after"));
        assert!(
            (before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01,
            "{show}: {before:?} {after:?}"
        );
    }
}

#[test]
fn text_edit_removes_two_runs_in_the_middle_of_a_chain() {
    // 下見の2件目以降と、1つの続きの中の2つの削除。
    let src = fx::text_page(
        "BT /F1 12 Tf 50 780 Td (keep) Tj [-20000] TJ (sec) Tj (ret) Tj [-20000] TJ (after) Tj ET\n",
    );
    let b = blocks(&src);
    let target = b.iter().find(|b| b.lines[0].text == "secret").unwrap();
    let out = edit_block_reporting(&src, 0, target, "", &Limits::default()).unwrap();
    assert_eq!(out.notice.filter(|n| *n == RESIDUE_NOTICE), None);
    let c = page_content(&out.bytes);
    assert!(
        !c.contains("(sec)") && !c.contains("(ret)") && !c.contains("3 Tr"),
        "{c}"
    );
    for t in ["keep", "after"] {
        let (a, z) = (at(&src, t), at(&out.bytes, t));
        assert!(
            (a.0 - z.0).abs() < 0.01 && (a.1 - z.1).abs() < 0.01,
            "{t}: {a:?} {z:?}"
        );
    }
}

#[test]
fn text_edit_removes_the_later_part_of_a_chain() {
    let src = fx::text_page("BT /F1 12 Tf 50 780 Td (first) Tj [-20000] TJ (second) Tj ET\n");
    let b = blocks(&src);
    let target = b.iter().find(|b| b.lines[0].text == "second").unwrap();
    let out = edit_block(&src, 0, target, "new", &Limits::default()).unwrap();
    let c = page_content(&out);
    assert!(c.contains("(first)") && !c.contains("second"), "{c}");
    assert_eq!(at(&out, "new"), at(&src, "second"));
}

#[test]
fn text_edit_removes_actual_text_of_removed_glyphs() {
    let src = fx::text_page(
        "/Span << /ActualText (secret) >> BDC BT /F1 12 Tf 50 780 Td (secret) Tj ET EMC\n\
         /Span << /ActualText (kept) >> BDC BT /F1 12 Tf 50 700 Td (kept) Tj ET EMC\n",
    );
    let b = blocks(&src);
    let out = edit_block(&src, 0, &b[0], "", &Limits::default()).unwrap();
    let c = page_content(&out);
    assert!(!c.contains("secret") && c.contains("(kept)>>"), "{c}");
}

/// 読めないフォントは送り幅が測れないので、不可視で残して知らせる。
#[test]
fn text_edit_reports_text_it_could_not_remove() {
    let src = para();
    let b = blocks(&src);
    let out = edit_block_reporting(&src, 0, &b[0], "x", &Limits::default()).unwrap();
    assert_eq!(out.notice, None);
    let src = fx::text_page("BT 50 780 Td (\\200\\201) Tj (b) Tj ET\n");
    let mut block = b[0].clone();
    block.lines.truncate(1);
    let out = edit_block_reporting(&src, 0, &block, "x", &Limits::default()).unwrap();
    assert_eq!(out.notice, Some(RESIDUE_NOTICE));
    assert!(page_content(&out.bytes).contains("3 Tr"));
}

#[test]
fn text_edit_poc_reports_substituted_chars() {
    let src = para();
    let b = blocks(&src);
    // 元の段落にある文字だけなら代わりは無し。
    let same = ppew_pdfcore::text_edit::edit_block_reporting(
        &src,
        0,
        &b[0],
        "the fox",
        &Limits::default(),
    )
    .unwrap();
    assert!(same.substituted.is_empty());
    // 元に無い文字（Z・日）は重複なしで返る。
    let o = ppew_pdfcore::text_edit::edit_block_reporting(
        &src,
        0,
        &b[0],
        "the Z 日日 Z",
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(o.substituted, vec!['Z', '日']);
    assert_eq!(o.font, "Noto Sans JP");
    assert_eq!(&o.bytes[..src.len()], src.as_slice());
}

mod ops {
    use super::*;
    use ppew_pdfcore::text_edit::{
        EditResult, TextStyle, block_text, delete_range, edit_block_checked, replace_range,
        replace_text,
    };

    fn applied(r: Result<EditResult, SaveError>) -> ppew_pdfcore::text_edit::EditOutcome {
        match r.unwrap() {
            EditResult::Applied(o) => o,
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn text_edit_ops_delete_and_replace_range() {
        let src = para();
        let b = &blocks(&src)[0];
        let full = block_text(b);
        assert!(full.starts_with("the quick brown fox"));
        let l = Limits::default();
        let st = TextStyle::default();
        // 消す: "quick " (4..10)
        let o = applied(delete_range(&src, 0, b, 4..10, st, &l));
        assert_eq!(&o.bytes[..src.len()], src.as_slice());
        let t = blocks(&o.bytes)[0]
            .lines
            .iter()
            .map(|l| l.text.clone())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            t.starts_with("the brown fox") && !t.contains("quick"),
            "{t}"
        );
        // 置き換える
        let o = applied(replace_range(&src, 0, b, 4..9, "slow", st, &l));
        let t = blocks(&o.bytes)[0]
            .lines
            .iter()
            .map(|l| l.text.clone())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(t.starts_with("the slow brown"), "{t}");
        let o = applied(replace_text(&src, 0, b, "owls", "bats", st, &l));
        assert!(o.substituted_font && o.notice.is_none());
        let t = blocks(&o.bytes)[0]
            .lines
            .iter()
            .map(|l| l.text.clone())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(t.contains("bats") && !t.contains("owls"), "{t}");
        let path = format!("{}/text_edit_ops.pdf", env!("CARGO_TARGET_TMPDIR"));
        std::fs::write(&path, &o.bytes).unwrap();
        if let Some(s) = fx::pdftotext(std::path::Path::new(&path)) {
            assert!(s.contains("bats"), "{s}");
        }
    }

    #[test]
    fn text_edit_ops_range_bounds_exact_and_one_over() {
        let src = para();
        let b = &blocks(&src)[0];
        let n = block_text(b).chars().count();
        let (l, st) = (Limits::default(), TextStyle::default());
        assert!(delete_range(&src, 0, b, n..n, st, &l).is_ok());
        assert!(matches!(
            delete_range(&src, 0, b, 0..n + 1, st, &l),
            Err(SaveError::Invalid)
        ));
        assert!(matches!(
            delete_range(&src, 0, b, std::ops::Range { start: 3, end: 2 }, st, &l),
            Err(SaveError::Invalid)
        ));
        assert!(matches!(
            replace_text(&src, 0, b, "", "x", st, &l),
            Err(SaveError::Invalid)
        ));
    }

    #[test]
    fn text_edit_ops_style_size_color_and_japanese() {
        let src = para();
        let b = &blocks(&src)[0];
        let l = Limits::default();
        let st = TextStyle {
            font_size: Some(20.0),
            color: Some([1.0, 0.0, 0.0]),
            ..Default::default()
        };
        let o = applied(edit_block_checked(&src, 0, b, "赤い文字", st, &l));
        let after = blocks(&o.bytes);
        assert!((after[0].lines[0].font_size - 20.0).abs() < 0.5);
        assert!(o.substituted.contains(&'赤'));
        for bad in [
            TextStyle {
                font_size: Some(0.0),
                color: None,
                ..Default::default()
            },
            TextStyle {
                font_size: Some(1000.1),
                color: None,
                ..Default::default()
            },
            TextStyle {
                font_size: Some(f64::NAN),
                color: None,
                ..Default::default()
            },
            TextStyle {
                font_size: None,
                color: Some([1.1, 0.0, 0.0]),
                ..Default::default()
            },
        ] {
            assert!(matches!(
                edit_block_checked(&src, 0, b, "x", bad, &l),
                Err(SaveError::Invalid)
            ));
        }
        let ok = TextStyle {
            font_size: Some(1000.0),
            color: Some([1.0, 1.0, 1.0]),
            ..Default::default()
        };
        assert!(matches!(
            edit_block_checked(&src, 0, b, "x", ok, &l),
            Ok(EditResult::Overflow { .. }) | Ok(EditResult::Applied(_))
        ));
        let path = format!("{}/text_edit_ops_jp.pdf", env!("CARGO_TARGET_TMPDIR"));
        std::fs::write(&path, &o.bytes).unwrap();
        if let Some(s) = fx::pdftotext(std::path::Path::new(&path)) {
            assert!(s.contains("赤い文字"), "{s}");
        }
    }

    #[test]
    fn text_edit_ops_overflow_does_not_apply() {
        let src = para();
        let b = &blocks(&src)[0];
        let l = Limits::default();
        let st = TextStyle::default();
        // 同じ文なら収まる。
        let same = block_text(b);
        assert!(matches!(
            edit_block_checked(&src, 0, b, &same, st, &l),
            Ok(EditResult::Applied(_))
        ));
        // 大きくすると行が増えてあふれる。
        let big = TextStyle {
            font_size: Some(36.0),
            color: None,
            ..Default::default()
        };
        match edit_block_checked(&src, 0, b, &same, big, &l).unwrap() {
            EditResult::Overflow {
                lines_needed,
                lines_available,
            } => {
                assert_eq!(lines_available, 4);
                assert!(lines_needed > 4);
            }
            o => panic!("{o:?}"),
        }
        // 長い文もあふれ、行数ちょうどなら適用される。
        let long = "word ".repeat(60);
        assert!(matches!(
            edit_block_checked(&src, 0, b, &long, st, &l),
            Ok(EditResult::Overflow { .. })
        ));
    }

    #[test]
    fn text_edit_ops_single_line_notice() {
        let src = fx::text_page(
            "BT /F1 12 Tf 50 780 Td (left) Tj ET\nBT /F1 12 Tf 400 780 Td (right) Tj ET\n",
        );
        let b = &blocks(&src)[0];
        let o = applied(edit_block_checked(
            &src,
            0,
            b,
            "changed",
            TextStyle::default(),
            &Limits::default(),
        ));
        assert_eq!(o.notice, Some(ppew_pdfcore::text_edit::SINGLE_LINE_NOTICE));
    }
}

const FONT: &str = "/Type /Font /Subtype /Type1 /BaseFont /Helvetica";

fn lines(pdf: &[u8]) -> Vec<ppew_pdfcore::text_edit::TextLine> {
    blocks(pdf).into_iter().flat_map(|b| b.lines).collect()
}

#[test]
fn text_edit_skips_tiny_glyphs() {
    let src = fx::text_page("BT /F1 0.05 Tf 50 700 Td (abc) Tj ET\n");
    assert!(blocks(&src).is_empty());
}

#[test]
fn text_edit_degenerate_or_skewed_text_is_single_line() {
    // d = 0（つぶれた行列）と、傾きがちょうど 2%（b = 0.02 a）。
    for m in ["1 0 1 0", "50 1 0 50"] {
        let size = if m.starts_with("50") { 1000 } else { 12 };
        let src = fx::text_page(&format!("BT /F1 {size} Tf {m} 50 100 Tm (ab) Tj ET\n"));
        let b = blocks(&src);
        assert_eq!(b.len(), 1, "{m}");
        assert_eq!(b[0].unit, EditUnit::SingleLine, "{m}");
    }
}

#[test]
fn text_edit_glyph_right_edges() {
    // 空白は輪郭が無いので 0.25 em。
    for x in [50.0, 0.0] {
        let src = fx::text_page(&format!("BT /F1 12 Tf {x} 700 Td ( ) Tj ET\n"));
        let l = &lines(&src)[0];
        assert!((l.x1 - (x + 3.0)).abs() < 1e-6, "{l:?}");
    }
    // 最後の字は輪郭の右端（W は 0.25 em よりずっと広い）。
    let src = fx::text_page("BT /F1 12 Tf 50 700 Td (W) Tj ET\n");
    let w = lines(&src)[0].x1 - 50.0;
    assert!(w > 9.0 && w < 12.0, "{w}");
    // 送り幅 0 の字は、次の字の原点（同じ所）で幅を置き換えない。
    let narrow = format!("{FONT} /FirstChar 87 /LastChar 87 /Widths [0]");
    let src = fx::page_with("BT /F1 12 Tf 50 700 Td (W.) Tj ET\n", &narrow, "");
    let x1 = lines(&src)[0].x1;
    assert!((x1 - (50.0 + w)).abs() < 1e-6, "{x1} {w}");
}

#[test]
fn text_edit_type3_last_glyph_is_half_an_em() {
    let font = "/Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] \
                /CharProcs << >> /Encoding << /Differences [97 /a] >> /FirstChar 97 /LastChar 97 /Widths [1000]";
    let src = fx::page_with("BT /F1 12 Tf 50 700 Td (a) Tj ET\n", font, "");
    let l = &lines(&src)[0];
    assert!(
        (l.x0 - 50.0).abs() < 1e-6 && (l.x1 - 56.0).abs() < 1e-6,
        "{l:?}"
    );
}

#[test]
fn text_edit_rotated_and_cropped_pages_keep_the_place() {
    let l = Limits::default();
    let text = fx::lines_at(50, 500, 12, 16, &P1);
    // 画面で正しい向きに見えるように、ページの回転の分だけ内容を逆に回す。
    for (cm, page) in [
        ("1 0 0 1 0 0", "/Rotate 360"),
        ("0 1 -1 0 600 0", "/Rotate 90"),
        ("-1 0 0 -1 600 700", "/Rotate 180"),
        ("0 -1 1 0 0 700", "/Rotate 270"),
        ("1 0 0 1 0 0", "/CropBox [20 30 500 700]"),
    ] {
        let content = format!("q {cm} cm\n{text}\nQ\n");
        let src = fx::page_with(&content, FONT, page);
        let b = blocks(&src);
        assert_eq!(b[0].unit, EditUnit::Paragraph, "{page}");
        let out = edit_block(&src, 0, &b[0], "xyz", &l).unwrap();
        let after = blocks(&out);
        assert_eq!(after.len(), 1, "{page}");
        assert_eq!(after[0].lines[0].text, "xyz", "{page}");
        let (old, new) = (&b[0].lines[0], &after[0].lines[0]);
        assert!(
            (old.x0 - new.x0).abs() < 0.01 && (old.baseline - new.baseline).abs() < 0.01,
            "{page}: {old:?} {new:?}"
        );
    }
}

#[test]
fn text_edit_line_limit_exact_and_one_over() {
    let src = para();
    let b = blocks(&src);
    let limit = |n| Limits {
        max_text_lines: n,
        ..Limits::default()
    };
    assert!(edit_block(&src, 0, &b[0], "x\ny\nz", &limit(3)).is_ok());
    assert!(edit_block(&src, 0, &b[0], "x\ny\nz", &limit(1)).is_err());
}

#[test]
fn text_edit_line_spacing_scales_with_the_new_size() {
    use ppew_pdfcore::text_edit::{EditResult, TextStyle, edit_block_checked};
    let src = para();
    let b = blocks(&src);
    let st = TextStyle {
        font_size: Some(24.0),
        color: None,
        ..Default::default()
    };
    let r = edit_block_checked(&src, 0, &b[0], "x\ny", st, &Limits::default()).unwrap();
    let EditResult::Applied(o) = r else {
        panic!("{r:?}")
    };
    let y: Vec<f64> = lines(&o.bytes).iter().map(|l| l.baseline).collect();
    assert_eq!(y.len(), 2);
    assert!((y[1] - y[0] - 32.0).abs() < 0.01, "{y:?}");
}

#[test]
fn text_edit_leading_is_restored_by_q() {
    let src = fx::text_page(
        "16 TL q 40 TL Q BT /F1 12 Tf 50 716 Td T* (abc) Tj ET\nBT /F1 12 Tf 50 500 Td (other) Tj ET\n",
    );
    let b = blocks(&src);
    assert!((b[0].lines[0].baseline - 142.0).abs() < 0.5, "{b:?}");
    let out = edit_block(&src, 0, &b[0], "x", &Limits::default()).unwrap();
    let after: Vec<String> = lines(&out).into_iter().map(|l| l.text).collect();
    assert_eq!(after, ["x", "other"]);
}

#[test]
fn text_edit_one_line_paragraph_leading_is_1_2_times_size() {
    let src = fx::text_page(&fx::lines_at(50, 780, 12, 16, &P1[..1]));
    let mut b = blocks(&src).remove(0);
    b.unit = EditUnit::Paragraph;
    let out = edit_block(&src, 0, &b, "x\ny", &Limits::default()).unwrap();
    // 2 行目は 1 行目の基線から 12pt × 1.2 下。
    let gap = lines(&out)[1].baseline - b.lines[0].baseline;
    assert!((gap - 14.4).abs() < 0.01, "{gap}");
}

#[test]
fn text_edit_keeps_bold_italic_and_lets_the_caller_choose() {
    use ppew_pdfcore::text_edit::{
        EditResult, FONT_CHOICES, FontChoice, TextStyle, edit_block_with_font,
    };
    let original = fx::page_with(
        "BT /F1 12 Tf 72 700 Td (hello) Tj ET",
        "/Type /Font /Subtype /Type1 /BaseFont /Helvetica-BoldOblique",
        "",
    );
    let block = blocks(&original)[0].clone();
    let limits = Limits::default();
    let run = |choice| {
        let EditResult::Applied(o) = edit_block_with_font(
            &original,
            0,
            &block,
            "hi",
            TextStyle::default(),
            choice,
            &limits,
        )
        .unwrap() else {
            panic!("overflow")
        };
        o
    };
    let auto = run(FontChoice::Auto);
    assert_eq!(auto.font, "Noto Sans JP Bold Italic");
    assert!(page_content(&auto.bytes).contains("1 0 0.21 1 72"));
    assert_eq!(texts(&blocks(&auto.bytes)[0]), ["hi"]);
    // 書き直した文字をもう一度直しても、太字・斜体のまま。
    let again = edit_block_reporting(&auto.bytes, 0, &blocks(&auto.bytes)[0], "ho", &limits);
    assert_eq!(again.unwrap().font, "Noto Sans JP Bold Italic");
    for (choice, _) in &FONT_CHOICES[1..] {
        assert!(!run(*choice).bytes.is_empty());
    }
    assert_eq!(run(FontChoice::Regular).font, "Noto Sans JP");
}

#[test]
fn text_edit_picks_an_installed_serif_font_or_falls_back_to_noto() {
    use ppew_pdfcore::system_fonts::{Family, available};
    use ppew_pdfcore::text_edit::{
        EditResult, FontChoice, TextStyle, edit_block_with_font, font_choices,
    };
    let limits = Limits::default();
    let run = |base: &str, text: &str, choice| {
        let original = fx::page_with(
            "BT /F1 12 Tf 72 700 Td (hello hello hello) Tj ET",
            &format!("/Type /Font /Subtype /Type1 /BaseFont /{base}"),
            "",
        );
        let block = blocks(&original)[0].clone();
        let EditResult::Applied(o) = edit_block_with_font(
            &original,
            0,
            &block,
            text,
            TextStyle::default(),
            choice,
            &limits,
        )
        .unwrap() else {
            panic!("overflow")
        };
        o
    };
    // 元がセリフ体でなければ今まで通り Noto Sans JP。
    assert_eq!(
        run("Helvetica", "hi", FontChoice::Auto).font,
        "Noto Sans JP"
    );
    // OS に書体が無いときも同じ（一覧は決まった候補だけ）。
    assert_eq!(font_choices().len(), 5 + available().len());
    let Some(serif) = available().into_iter().find(|f| f.family == Family::Serif) else {
        assert_eq!(
            run("Times-Roman", "hi", FontChoice::Auto).font,
            "Noto Sans JP"
        );
        return;
    };
    let auto = run("Times-Roman", "hi", FontChoice::Auto);
    assert_eq!(auto.font, serif.label);
    assert!(auto.substituted_font);
    assert_eq!(texts(&blocks(&auto.bytes)[0]), ["hi"]);
    // 選んだ書体でも入る。書体に無い文字（日本語）が混ざると Noto Sans JP に戻る。
    assert_eq!(
        run("Helvetica", "hi", FontChoice::System(0)).font,
        available()[0].label
    );
    assert_eq!(
        run("Times-Roman", "日本", FontChoice::System(0)).font,
        "Noto Sans JP"
    );
    // 範囲外の番号も Noto。
    assert_eq!(
        run("Helvetica", "hi", FontChoice::System(99)).font,
        "Noto Sans JP"
    );
}

/// Mac の日本語明朝（.ttc の OpenType/CFF）が、元が明朝のとき選ばれ、CID(CFF)として埋め込まれる（D-141）。
/// 無い環境（Windows・CI の Linux など）は飛ばす。
#[test]
fn text_edit_embeds_cff_collection_font_when_installed() {
    use ppew_pdfcore::system_fonts::available;
    use ppew_pdfcore::text_edit::{
        EditResult, FontChoice, TextStyle, edit_block_with_font, font_choices,
    };
    let Some(i) = available().iter().position(|f| f.label.contains("明朝")) else {
        eprintln!("日本語の明朝が無いので飛ばす");
        return;
    };
    assert!(font_choices().len() > i);
    let original = fx::page_with(
        "BT /F1 12 Tf 72 700 Td (hello hello hello) Tj ET",
        "/Type /Font /Subtype /Type1 /BaseFont /Times-Roman",
        "",
    );
    let block = blocks(&original)[0].clone();
    for choice in [FontChoice::Auto, FontChoice::System(i)] {
        let EditResult::Applied(o) = edit_block_with_font(
            &original,
            0,
            &block,
            "日本語の明朝",
            TextStyle::default(),
            choice,
            &Limits::default(),
        )
        .unwrap() else {
            panic!("overflow")
        };
        assert!(o.font.contains("明朝"), "{}", o.font);
        assert!(o.bytes.len() < original.len() + 400_000, "部分化されている");
        assert_eq!(texts(&blocks(&o.bytes)[0]), ["日本語の明朝"]);
        let path = format!("{}/cff_mincho_{i}.pdf", env!("CARGO_TARGET_TMPDIR"));
        std::fs::write(&path, &o.bytes).unwrap();
        let p = std::path::Path::new(&path);
        if let Some(t) = fx::pdftotext(p) {
            assert!(t.contains("日本語の明朝"), "{t}");
        }
        if let Ok(out) = std::process::Command::new("pdffonts").arg(p).output() {
            let t = String::from_utf8_lossy(&out.stdout);
            assert!(t.contains("CID Type 0C"), "{t}");
        }
    }
}

#[test]
fn text_edit_one_line_paragraph_can_grow_up_to_the_right_margin() {
    use ppew_pdfcore::text_edit::{EditResult, edit_block_checked};
    let l = Limits::default();
    let src = fx::text_page(&fx::lines_at(
        72,
        700,
        12,
        16,
        &["The fee is 100 yen per month."],
    ));
    let b = blocks(&src);
    assert_eq!(b[0].unit, EditUnit::Paragraph);
    let apply = |t: &str| edit_block_checked(&src, 0, &b[0], t, Default::default(), &l);
    let longer = "The fee is 100,000 yen per month, paid in advance.";
    let Ok(EditResult::Applied(o)) = apply(longer) else {
        panic!("伸ばせない");
    };
    assert_eq!(texts(&blocks(&o.bytes)[0]), vec![longer]);
    // 余白を超えるほど長ければ、今までどおり断る。
    assert!(matches!(
        apply(&longer.repeat(3)),
        Ok(EditResult::Overflow { .. })
    ));
}

/// `para()` の `/Resources` と `/Font` を間接参照に（`inherit` なら親のページの木に）移した物。
fn with_indirect_resources(inherit: bool) -> Vec<u8> {
    use lopdf::Object;
    let mut doc = lopdf::Document::load_mem(&para()).unwrap();
    let page = doc.page_iter().next().unwrap();
    let dict = doc.get_dictionary_mut(page).unwrap();
    let mut res = dict
        .remove(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .clone();
    let parent = dict.get(b"Parent").unwrap().as_reference().unwrap();
    let font = res.remove(b"Font").unwrap();
    let font = doc.add_object(font);
    res.set("Font", font);
    let res = Object::Reference(doc.add_object(res));
    let owner = if inherit { parent } else { page };
    doc.get_dictionary_mut(owner).unwrap().set("Resources", res);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn text_edit_works_with_indirect_and_inherited_resources() {
    let l = Limits::default();
    for inherit in [false, true] {
        let src = with_indirect_resources(inherit);
        let b = blocks(&src);
        let out = edit_block(&src, 0, &b[0], "new words", &l).unwrap();
        assert_eq!(&out[..src.len()], src.as_slice());
        assert_eq!(texts(&blocks(&out)[0]), vec!["new words"], "{inherit}");
    }
}

#[test]
fn text_edit_ignores_annotation_text() {
    // 記入欄などの注釈の文字はページの内容に無い。直す対象に混ぜない（混ざると二重になる）。
    use lopdf::{Object, Stream, dictionary};
    let mut d = lopdf::Document::load_mem(&fx::text_page(
        "BT /F1 12 Tf 50 780 Td (label) Tj (tail) Tj ET\n",
    ))
    .unwrap();
    let page = *d.get_pages().get(&1).unwrap();
    let font = d.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica"
    });
    let ap = d.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 100.into(), 20.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "H" => font } },
        },
        b"BT /H 12 Tf 2 5 Td (value) Tj ET".to_vec(),
    ));
    let annot = d.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Stamp",
        "Rect" => vec![120.into(), 775.into(), 220.into(), 795.into()],
        "AP" => dictionary! { "N" => ap },
    });
    d.get_dictionary_mut(page)
        .unwrap()
        .set("Annots", vec![Object::Reference(annot)]);
    let mut src = Vec::new();
    d.save_to(&mut src).unwrap();

    let b = blocks(&src);
    assert_eq!(b.len(), 1, "{b:?}");
    assert_eq!(texts(&b[0]), ["labeltail"]);
    let out = edit_block(&src, 0, &b[0], "changed", &Limits::default()).unwrap();
    assert_eq!(texts(&blocks(&out)[0]), ["changed"]);
}

#[test]
fn text_edit_new_text_is_not_affected_by_unclosed_state() {
    // 内容が `cm` を閉じないままでも、足した文字は元の位置に出る。
    let src = fx::text_page("0.001 0 0 0.001 0 0 cm BT /F1 12000 Tf 50000 780000 Td (old) Tj ET\n");
    let l = Limits::default();
    let out = edit_block(&src, 0, &blocks(&src)[0], "new", &l).unwrap();
    let (x, y) = at(&out, "new");
    let (x0, y0) = at(&src, "old");
    assert!(
        (x - x0).abs() < 1.0 && (y - y0).abs() < 1.0,
        "{x},{y} {x0},{y0}"
    );
}

#[test]
fn text_edit_refuses_when_a_neighbor_would_be_lost() {
    // LaTeX のロゴのように字が重なる所は、片方を直すと隣も消える。黙って失わないよう断る。
    let src = fx::text_page(
        "BT /F1 12 Tf 50 780 Td (L) Tj ET BT /F1 8 Tf 54 782.5 Td (A) Tj \
         /F1 12 Tf 4 -2.5 Td (TEX) Tj ET\n",
    );
    let l = Limits::default();
    for b in blocks(&src) {
        let text: String = b.lines.iter().map(|l| l.text.clone()).collect();
        if let Ok(out) = edit_block(&src, 0, &b, &format!("{text}z"), &l) {
            let after: String = blocks(&out)
                .iter()
                .flat_map(|b| b.lines.iter().map(|l| l.text.clone()))
                .collect();
            let mut got: Vec<char> = after.replace(' ', "").chars().collect();
            got.sort_unstable();
            assert_eq!(got, ['A', 'E', 'L', 'T', 'X', 'z'], "{text}");
        }
    }
}

#[test]
fn text_edit_right_aligned_number_keeps_its_right_edge() {
    // Helvetica の数字は 0.556 em。右端を 400 にそろえた金額の列と、その左の品名。
    let at = |text: &str, y: u32| {
        let x = 400.0 - 0.556 * 12.0 * text.len() as f64;
        format!("BT /F1 12 Tf {x} {y} Td ({text}) Tj ET\n")
    };
    let src = fx::text_page(&format!(
        "{}{}{}BT /F1 12 Tf 300 780 Td (item) Tj ET\n",
        at("960", 780),
        at("12000", 750),
        at("85", 720)
    ));
    let b = blocks(&src);
    let cell = b.iter().find(|b| b.lines[0].text == "960").unwrap();
    let edit = |text: &str| {
        let l = Limits::default();
        let style = TextStyle::default();
        edit_block_checked(&src, 0, cell, text, style, &l).unwrap()
    };
    let EditResult::Applied(o) = edit("9,600,000") else {
        panic!("収まるはず");
    };
    let after = blocks(&o.bytes);
    let new = after
        .iter()
        .find(|b| b.lines[0].text == "9,600,000")
        .unwrap();
    assert!((new.lines[0].x1 - cell.lines[0].x1).abs() < 2.0, "{new:?}");
    assert!(new.lines[0].x0 < cell.lines[0].x0);
    // 左の品名にかかる長さは知らせる。
    assert!(matches!(
        edit("9,600,000,000,000"),
        EditResult::Overflow { .. }
    ));
}

#[test]
fn text_edit_sideways_pages_keep_lines_reading_order_and_place() {
    use ppew_pdfcore::search::{SearchOptions, search};
    let l = Limits::default();
    let text = fx::lines_at(50, 500, 12, 16, &P1);
    // 中身は用紙に横書きのまま、ページだけ回す（「ページを右に回転」と同じ）。
    for (turn, page) in [
        (90, "/Rotate 90"),
        (180, "/Rotate 180"),
        (270, "/Rotate 270"),
    ] {
        let src = fx::page_with(&text, FONT, page);
        let b = blocks(&src);
        assert_eq!(b.len(), 1, "{page}");
        assert_eq!(b[0].unit, EditUnit::Paragraph, "{page}");
        assert_eq!(texts(&b[0]), P1, "{page}");
        let line = &b[0].lines[0];
        assert_eq!(line.turn, turn, "{page}");
        // 検索の印は見えている向きに付く。
        let pdf = open_hayro(src.clone(), "", &l).unwrap();
        let h = &search(&pdf, "quick", &SearchOptions::default(), &l).unwrap()[0];
        let (w, ht) = (h.x1 - h.x0, h.y1 - h.y0);
        assert_eq!(w > ht, turn == 180, "{page}: {h:?}");
        assert!(h.x0 >= 0.0 && h.y0 >= 0.0, "{page}: {h:?}");
        let out = edit_block(&src, 0, &b[0], "xyz", &l).unwrap();
        let after = blocks(&out);
        assert_eq!(after.len(), 1, "{page}");
        assert_eq!(texts(&after[0]), ["xyz"], "{page}");
        let new = &after[0].lines[0];
        assert_eq!(new.turn, turn, "{page}");
        assert!(
            (line.x0 - new.x0).abs() < 0.01 && (line.baseline - new.baseline).abs() < 0.01,
            "{page}: {line:?} {new:?}"
        );
    }
}
