use std::sync::Arc;

use super::*;
use crate::text_edit_ui::tests::text_pdf;

fn line(text: &str) -> Line {
    Line {
        text: text.into(),
        x: 0.1,
        y: 0.7,
        width: 0.5,
        height: 0.1,
    }
}

#[test]
fn ocr_ui_converts_bottom_left_to_top_left() {
    let got = to_ocr_lines(vec![line("a")], (200.0, 100.0));
    let l = &got[0];
    for (a, b) in [(l.x0, 20.0), (l.y0, 20.0), (l.x1, 120.0), (l.y1, 30.0)] {
        assert!((a - b).abs() < 1e-9, "{a} {b}");
    }
    assert_eq!(ocr_scale((595.0, 842.0)), 200.0 / 72.0);
    assert_eq!(ocr_scale((8000.0, 10.0)), 0.5);
}

#[test]
fn ocr_ui_range_and_progress() {
    assert_eq!(Range::Current.pages(2, 5), 2..3);
    assert_eq!(Range::All.pages(2, 5), 0..5);
    assert!(Range::Current.pages(0, 0).is_empty());
    let p = Progress {
        done: 1,
        total: 4,
        page: 1,
    };
    assert_eq!(p.percent(), 25);
    assert_eq!(p.label(true), "2ページを読み取っています（2 / 4）");
    assert_eq!(Progress::default().percent(), 0);
    assert_eq!(Progress::default().label(false), PREPARING_TEXT);
    assert_eq!(Progress::default().label(true), "読み込み中…");
}

#[test]
fn ocr_ui_messages() {
    assert_eq!(
        fatal(&Error::NoJapanese).as_deref(),
        Some("日本語の文字認識には Windows の日本語言語パックが必要です")
    );
    assert!(fatal(&Error::Unsupported).is_some());
    assert_eq!(fatal(&Error::Failed), None);
    assert!(summary(2, 0, 0).starts_with("2 ページに"));
    assert!(!summary(2, 0, 0).contains("飛ばし"));
    let none = summary(0, 3, 1);
    assert!(none.contains("ありませんでした") && none.contains("3 ページは飛ばし"));
    assert!(none.contains("1 ページは足せません"));
}

#[test]
fn ocr_ui_adds_a_layer_once() {
    let blank = Arc::new(text_pdf(""));
    let size = (595.0, 842.0);
    assert_eq!(add_page(&blank, 0, vec![line("  ")], size), Page::Skipped);
    assert_eq!(add_page(&blank, 9, vec![line("word")], size), Page::Failed);
    let Page::Added(bytes, added) = add_page(&blank, 0, vec![line("invoice")], size) else {
        panic!("足せない");
    };
    assert_eq!(added.len(), 1);
    assert!(bytes.starts_with(&blank));
    // 層がもうあるページには重ねない（認識を呼ぶ前に飛ばす）。
    assert!(layered_pages(&blank).unwrap().is_empty());
    let layered = layered_pages(&bytes).unwrap();
    assert!(layered.contains(&0));
    let bytes = Arc::new(bytes);
    let doc = page_view::document(Arc::clone(&bytes)).unwrap();
    assert_eq!(
        process(&doc, &bytes, 0, &layered, Languages::default()),
        Ok(Page::Skipped)
    );
    // 文字の選択にも見えない層の文字が使える。
    let lines = (doc.text_lines)(0).unwrap();
    assert!(lines.iter().any(|l| l.text.contains("invoice")));
}

/// 画面が渡す BMP を Mac の Vision が読めること。
#[cfg(target_os = "macos")]
#[test]
fn ocr_ui_recognizes_the_rendered_bmp() {
    let data = Arc::new(text_pdf("BT /F1 48 Tf 50 700 Td (Hello World) Tj ET"));
    let doc = page_view::document(data).unwrap();
    let image = (doc.render)(0, ocr_scale(doc.sizes[0])).unwrap();
    let lines = ppew_ocr::recognize(&page_view::to_bmp(&image), Languages::English).unwrap();
    assert!(lines.iter().any(|l| l.text.contains("Hello")));
}
