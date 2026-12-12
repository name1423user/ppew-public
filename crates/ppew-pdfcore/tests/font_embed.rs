//! 部分化フォントの追記（PD-M1-7a）。見本は自作（`fixtures.rs`）。フォントは同梱の Noto Sans JP（D-006）。

#![allow(dead_code)]

#[path = "fixtures.rs"]
mod fx;

use ppew_pdfcore::font_embed::{append_font, embed_subset};
use ppew_pdfcore::load::{Limits, open_hayro, open_lopdf};
use ppew_pdfcore::save::SaveError;

static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

const TEXT: &str = "Hello, 日本語のテキスト";

fn content(f: &ppew_pdfcore::font_embed::EmbeddedFont, text: &str) -> Vec<u8> {
    format!(
        "BT /{} 18 Tf 50 600 Td {} ET\n",
        f.resource_name(),
        f.show(text).unwrap()
    )
    .into_bytes()
}

#[test]
fn font_embed_appends_a_subset_font_with_japanese_and_english() {
    let l = Limits::default();
    let f = embed_subset(FONT, "NotoSansJP-Regular", TEXT).unwrap();
    assert!(f.base_font.len() > 7 && f.base_font.as_bytes()[6] == b'+');
    assert!(f.base_font[..6].bytes().all(|b| b.is_ascii_uppercase()));
    assert!(f.data.len() * 20 < FONT.len(), "{} bytes", f.data.len());
    for original in [fx::text_en(), fx::text_ja()] {
        let saved = append_font(&original, 0, &f, &content(&f, TEXT), &l).unwrap();
        assert_eq!(&saved[..original.len()], original.as_slice());
        open_hayro(saved.clone(), "", &l).unwrap();
        let doc = open_lopdf(&saved, "", &l).unwrap();
        let page = doc.get_pages()[&1];
        assert!(
            doc.get_page_fonts(page)
                .unwrap()
                .contains_key(f.resource_name().as_bytes())
        );
        if let Ok(dir) = std::env::var("PPEW_WRITE_PDF_FIXTURES") {
            let _ = std::fs::write(format!("{dir}/font_embed.pdf"), &saved);
        }
    }
}

#[test]
fn font_embed_text_is_extractable_with_pdftotext() {
    let dir = env!("CARGO_TARGET_TMPDIR");
    std::fs::create_dir_all(dir).unwrap();
    let f = embed_subset(FONT, "NotoSansJP-Regular", TEXT).unwrap();
    let saved = append_font(
        &fx::text_en(),
        0,
        &f,
        &content(&f, TEXT),
        &Limits::default(),
    )
    .unwrap();
    let path = format!("{dir}/font_embed_pdftotext.pdf");
    std::fs::write(&path, saved).unwrap();
    let Ok(out) = std::process::Command::new("pdftotext")
        .args([&path, "-"])
        .output()
    else {
        return; // pdftotext が無い環境（CI）では飛ばす
    };
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Hello, 日本語のテキスト"), "{text}");
    assert!(text.contains("quick brown fox"), "元の文字も残る");
}

#[test]
fn font_embed_glyphless_characters_are_refused() {
    assert_eq!(
        embed_subset(FONT, "NotoSansJP-Regular", "a\u{E000}").unwrap_err(),
        SaveError::NoGlyph('\u{E000}')
    );
    let f = embed_subset(FONT, "NotoSansJP-Regular", "abc").unwrap();
    assert_eq!(f.show("abd").unwrap_err(), SaveError::NoGlyph('d'));
    assert_eq!(embed_subset(FONT, "X", "").unwrap_err(), SaveError::Invalid);
    assert_eq!(
        embed_subset(FONT, "bad name", "a").unwrap_err(),
        SaveError::Font
    );
    assert_eq!(
        embed_subset(b"junk", "X", "a").unwrap_err(),
        SaveError::Font
    );
}

#[test]
fn font_embed_bad_pages_are_refused() {
    let f = embed_subset(FONT, "NotoSansJP-Regular", "a").unwrap();
    let l = Limits::default();
    assert_eq!(
        append_font(&fx::text_en(), 5, &f, b"", &l).unwrap_err(),
        SaveError::NoPage
    );
    assert_eq!(
        append_font(b"junk", 0, &f, b"", &l).unwrap_err(),
        SaveError::Unsupported
    );
}
