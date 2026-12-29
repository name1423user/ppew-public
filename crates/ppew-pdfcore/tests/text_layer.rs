//! OCR の見えない文字の層（PD-M1-8b、AC-018）。見本は自作（`fixtures.rs`）。

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

#[path = "fixtures.rs"]
mod fx;

use ppew_pdfcore::load::{Limit, Limits, OpenError, open_hayro};
use ppew_pdfcore::render::render_page;
use ppew_pdfcore::save::SaveError;
use ppew_pdfcore::text_layer::{OcrLine, add_text_layer};

fn line(text: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> OcrLine {
    OcrLine {
        text: text.into(),
        x0,
        y0,
        x1,
        y1,
    }
}

/// 画像（塗りつぶし）だけのページ。
fn scan() -> Vec<u8> {
    fx::text_page("0.8 g 20 20 400 700 re f 0 g 100 100 200 50 re f")
}

fn two() -> Vec<OcrLine> {
    vec![
        line("こんにちは世界", 50.0, 100.0, 250.0, 130.0),
        line("Hello OCR", 50.0, 150.0, 200.0, 170.0),
    ]
}

fn pixels(pdf: &[u8]) -> Vec<u8> {
    let l = Limits::default();
    render_page(&open_hayro(pdf.to_vec(), "", &l).unwrap(), 0, 1.0, &l)
        .unwrap()
        .rgba
}

#[test]
fn text_layer_keeps_bytes_and_looks_the_same() {
    let src = scan();
    let out = add_text_layer(&src, 0, &two(), &Limits::default()).unwrap();
    assert_eq!(&out[..src.len()], src.as_slice());
    assert!(out.len() > src.len());
    assert_eq!(pixels(&src), pixels(&out));
}

#[test]
fn text_layer_text_is_extractable() {
    let out = add_text_layer(&scan(), 0, &two(), &Limits::default()).unwrap();
    // 内容の検査: 描画モード 3 と ToUnicode の対応が入っている。
    let doc = lopdf::Document::load_mem(&out).unwrap();
    let id = *doc.get_pages().get(&1).unwrap();
    let content = String::from_utf8_lossy(&doc.get_page_content(id)).into_owned();
    assert!(content.contains("3 Tr") && content.contains(" Tz "));
    // pdftotext があれば文字が取れる（CI には無いので飛ばす）。
    let path = format!("{}/text_layer_pdftotext.pdf", env!("CARGO_TARGET_TMPDIR"));
    std::fs::write(&path, &out).unwrap();
    if let Some(s) = fx::pdftotext(std::path::Path::new(&path)) {
        assert!(
            s.contains("こんにちは世界") && s.contains("Hello OCR"),
            "{s}"
        );
    }
}

#[test]
fn text_layer_rejects_bad_input() {
    let l = Limits::default();
    let src = scan();
    // グリフ無し（私用領域）。
    assert!(matches!(
        add_text_layer(&src, 0, &[line("a\u{E000}", 0.0, 0.0, 10.0, 10.0)], &l),
        Err(SaveError::NoGlyph(_))
    ));
    // 空・空白だけ・枠が潰れている。
    assert_eq!(add_text_layer(&src, 0, &[], &l), Err(SaveError::Invalid));
    assert_eq!(
        add_text_layer(&src, 0, &[line("  ", 0.0, 0.0, 10.0, 10.0)], &l),
        Err(SaveError::Invalid)
    );
    assert_eq!(
        add_text_layer(&src, 0, &[line("a", 10.0, 0.0, 10.0, 10.0)], &l),
        Err(SaveError::Invalid)
    );
    assert_eq!(
        add_text_layer(&src, 0, &[line("a", 0.0, 0.0, f64::NAN, 10.0)], &l),
        Err(SaveError::Invalid)
    );
    assert_eq!(add_text_layer(&src, 3, &two(), &l), Err(SaveError::NoPage));
}

#[test]
fn text_layer_limits_are_exact() {
    let src = scan();
    let l = |lines, chars| Limits {
        max_text_lines: lines,
        max_text_chars: chars,
        ..Limits::default()
    };
    // 2行・合計16文字ちょうど。
    assert!(add_text_layer(&src, 0, &two(), &l(2, 16)).is_ok());
    assert_eq!(
        add_text_layer(&src, 0, &two(), &l(1, 16)),
        Err(OpenError::TooLarge(Limit::TextLines).into())
    );
    assert_eq!(
        add_text_layer(&src, 0, &two(), &l(2, 15)),
        Err(OpenError::TooLarge(Limit::TextChars).into())
    );
}

/// 検索は OCR の層に当たり、編集するブロックには出ない（PD-M4-5c）。
#[test]
fn text_layer_is_searchable_but_not_editable() {
    use ppew_pdfcore::search::{SearchOptions, search};
    use ppew_pdfcore::text_edit::{page_text_blocks, page_text_blocks_with_invisible};
    let l = Limits::default();
    let out = add_text_layer(&scan(), 0, &two(), &l).unwrap();
    let pdf = open_hayro(out, "", &l).unwrap();
    for q in ["こんにちは世界", "Hello OCR"] {
        let h = search(&pdf, q, &SearchOptions::default(), &l).unwrap();
        assert_eq!(h.len(), 1, "{q}");
    }
    assert!(page_text_blocks(&pdf, 0, &l).unwrap().is_empty());
    assert_eq!(
        page_text_blocks_with_invisible(&pdf, 0, &l).unwrap().len(),
        2
    );
}

/// 同じ場所の見える文字と見えない文字は、互いの行を崩さず、上から順に並ぶ。
#[test]
fn text_layer_invisible_lines_do_not_break_visible_ones() {
    use ppew_pdfcore::text_edit::{EditUnit, page_text_blocks_with_invisible};
    let l = Limits::default();
    let src = fx::text_page(
        "BT /F1 12 Tf 3 Tr 50 700 Td (under) Tj ET\n\
         BT /F1 12 Tf 0 Tr 50 700 Td (over) Tj ET\n\
         BT /F1 12 Tf 3 Tr 50 750 Td (top) Tj ET\n",
    );
    let b = page_text_blocks_with_invisible(&open_hayro(src, "", &l).unwrap(), 0, &l).unwrap();
    let got: Vec<_> = b.iter().map(|b| b.lines[0].text.as_str()).collect();
    assert_eq!(got, ["top", "over", "under"]);
    assert!(b.iter().all(|b| b.unit == EditUnit::Paragraph));
}

/// 回転の印があるページでも層を足せて、見えている向きの位置で検索に当たる。
#[test]
fn text_layer_works_on_rotated_pages() {
    use ppew_pdfcore::search::{SearchOptions, search};
    let l = Limits::default();
    for r in [90, 180, 270] {
        let src = fx::page_with(
            "",
            "/Type /Font /Subtype /Type1 /BaseFont /Helvetica",
            &format!("/Rotate {r}"),
        );
        let out = add_text_layer(&src, 0, &two(), &l).unwrap();
        let pdf = open_hayro(out, "", &l).unwrap();
        let h = search(&pdf, "Hello OCR", &SearchOptions::default(), &l).unwrap();
        assert_eq!(h.len(), 1, "{r}");
        let h = &h[0];
        assert!(
            (h.x0 - 50.0).abs() < 3.0 && (h.x1 - 200.0).abs() < 3.0,
            "{r} {h:?}"
        );
        assert!(h.y0 > 140.0 && h.y1 < 180.0, "{r} {h:?}");
    }
}
