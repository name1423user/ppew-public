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

/// 番号 1 から並べたオブジェクトで PDF を組む（1 Catalog、2 Pages、3 Page。残りは `rest`）。
fn pdf(page: &str, rest: &[&str]) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] {page} >>"),
    ];
    objects.extend(rest.iter().map(|s| s.to_string()));
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes(),
    );
    out
}

const STREAM: &str = "<< /Length 5 >>\nstream\nq Q q\nendstream";
const HELV: &str = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";

/// 追記して読み直し、(Contents の中身, Font の名前の一覧) を返す。
fn appended(data: &[u8]) -> Result<(Vec<lopdf::Object>, Vec<String>), SaveError> {
    let l = Limits::default();
    let f = embed_subset(FONT, "NotoSansJP-Regular", "a").unwrap();
    let saved = append_font(data, 0, &f, &content(&f, "a"), &l)?;
    assert_eq!(&saved[..data.len()], data);
    let doc = open_lopdf(&saved, "", &l).unwrap();
    let page = doc.get_pages()[&1];
    let contents = doc.get_dictionary(page).unwrap().get(b"Contents").unwrap();
    let items = contents
        .as_array()
        .cloned()
        .unwrap_or_else(|_| vec![contents.clone()]);
    let fonts = doc
        .get_page_fonts(page)
        .unwrap()
        .keys()
        .map(|k| String::from_utf8_lossy(k).into_owned())
        .collect();
    assert!(
        doc.get_page_fonts(page)
            .unwrap()
            .contains_key(f.resource_name().as_bytes())
    );
    Ok((items, fonts))
}

fn ids(items: &[lopdf::Object]) -> Vec<u32> {
    items
        .iter()
        .map(|o| o.as_reference().map_or(0, |r| r.0))
        .collect()
}

#[test]
fn font_embed_plain_contents_stream_keeps_it_and_existing_fonts() {
    let data = pdf(
        "/Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >>",
        &[STREAM, HELV],
    );
    let (items, fonts) = appended(&data).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(ids(&items)[0], 4);
    assert!(ids(&items)[1] > 5);
    assert!(fonts.contains(&"F1".to_string()), "{fonts:?}");
    assert_eq!(fonts.len(), 2);
}

#[test]
fn font_embed_array_contents_gets_the_new_stream_last() {
    let data = pdf(
        "/Contents [4 0 R 5 0 R] /Resources << >>",
        &[STREAM, STREAM],
    );
    let (items, fonts) = appended(&data).unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(&ids(&items)[..2], &[4, 5]);
    assert!(ids(&items)[2] > 5);
    assert_eq!(fonts.len(), 1); // Resources に /Font が無くても作る
}

#[test]
fn font_embed_missing_contents_becomes_the_new_stream() {
    let (items, _) = appended(&pdf("/Resources << >>", &[])).unwrap();
    assert_eq!(items.len(), 1);
    assert!(ids(&items)[0] > 3);
}

/// 間接参照先が配列のとき（直接のストリームでない）は断る。後ろに番号が似た別のオブジェクトがあっても同じ。
#[test]
fn font_embed_indirect_array_contents_is_refused() {
    let page = "/Contents 4 0 R /Resources << >>";
    let data = pdf(page, &["[5 0 R]", STREAM]);
    assert_eq!(appended(&data).unwrap_err(), SaveError::Unsupported);
    // 末尾に「15 0 obj」（文字列 "5 0 obj" を含む辞書）を置く。直前が空白でない一致は数えない
    let mut rest = vec!["null", "[6 0 R]", STREAM];
    rest.extend(["null"; 8]);
    rest.push("<< /X 1 >>");
    let data = pdf("/Contents 5 0 R /Resources << >>", &rest);
    assert!(String::from_utf8_lossy(&data).contains("\n15 0 obj\n<<"));
    assert_eq!(appended(&data).unwrap_err(), SaveError::Unsupported);
}
