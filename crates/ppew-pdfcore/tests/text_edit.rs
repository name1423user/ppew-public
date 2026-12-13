//! 段落の文字の編集（PD-M1-7b、POC-003）。見本は自作（`fixtures.rs`）。

#![allow(dead_code)]

#[path = "fixtures.rs"]
mod fx;

use ppew_pdfcore::load::{Limits, open_hayro};
use ppew_pdfcore::save::SaveError;
use ppew_pdfcore::text_edit::{EditUnit, TextBlock, edit_block, page_text_blocks};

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
    if let Ok(o) = std::process::Command::new("pdftotext")
        .args([&path, "-"])
        .output()
    {
        assert!(String::from_utf8_lossy(&o.stdout).contains("short new text"));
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

#[test]
fn text_edit_poc_edit_keeps_following_text_in_place_when_ops_are_chained() {
    // 同じ BT で移動なしに続く Tj: 先の文字を消すと後ろがずれるので、不可視にして残す。
    let src = fx::text_page(
        "BT /F1 12 Tf 50 780 Td (aaaa bbbb) Tj (cccc) Tj ET\nBT /F1 12 Tf 50 700 Td (other) Tj ET\n",
    );
    let b = blocks(&src);
    let out = edit_block(&src, 0, &b[0], "new", &Limits::default()).unwrap();
    let after: Vec<_> = blocks(&out)
        .iter()
        .map(|b| b.lines[0].text.clone())
        .collect();
    assert_eq!(after, vec!["new", "other"]);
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
