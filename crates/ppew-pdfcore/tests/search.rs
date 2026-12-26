//! 全文検索（PD-M2-4a、AC-004）。見本は自作（`fixtures.rs`）。

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

#[path = "fixtures.rs"]
mod fx;

use ppew_pdfcore::load::{Limit, Limits, OpenError, open_hayro};
use ppew_pdfcore::search::{SearchOptions, search};

fn run(
    pdf: Vec<u8>,
    q: &str,
    o: &SearchOptions,
) -> Result<Vec<ppew_pdfcore::search::SearchHit>, OpenError> {
    let l = Limits::default();
    search(&open_hayro(pdf, "", &l).unwrap(), q, o, &l)
}

fn en() -> Vec<u8> {
    fx::text_page(&fx::lines_at(
        50,
        700,
        12,
        20,
        &["Hello World", "hello again, HELLO"],
    ))
}

#[test]
fn search_case_options() {
    let o = SearchOptions::default();
    let h = run(en(), "hello", &o).unwrap();
    assert_eq!(h.len(), 3);
    assert!(h.iter().all(|x| x.page == 0));
    assert!(h[0].y0 < h[1].y0 && h[0].x0 < h[0].x1);
    assert_eq!((h[0].start, h[0].end), (0, 5));
    let cs = SearchOptions {
        case_sensitive: true,
        ..o
    };
    assert_eq!(run(en(), "hello", &cs).unwrap().len(), 1);
    assert_eq!(run(en(), "World", &cs).unwrap().len(), 1);
}

#[test]
fn search_none_and_empty() {
    let o = SearchOptions::default();
    assert!(run(en(), "zzz", &o).unwrap().is_empty());
    assert!(run(en(), "", &o).unwrap().is_empty());
    let long = "a".repeat(1001);
    assert_eq!(run(en(), &long, &o), Err(OpenError::Invalid));
    // ちょうど上限の長さは通る（当たりは無い）
    assert!(run(en(), &"a".repeat(1000), &o).unwrap().is_empty());
}

#[test]
fn search_japanese() {
    let pdf = fx::text_ja_lines(&["こんにちは世界", "世界の果て"], 14, 24);
    let h = run(pdf, "世界", &SearchOptions::default()).unwrap();
    assert_eq!(h.len(), 2);
    assert_eq!((h[0].start, h[0].end), (5, 7));
    assert_eq!((h[1].start, h[1].end), (0, 2));
    assert!(h[0].x0 > 50.0);
}

#[test]
fn search_across_pages() {
    let h = run(fx::pages(3), "Page", &SearchOptions::default()).unwrap();
    let pages: Vec<usize> = h.iter().map(|x| x.page).collect();
    assert_eq!(pages, vec![0, 1, 2]);
}

#[test]
fn search_limits_are_exact() {
    let at = |n| SearchOptions {
        max_hits: n,
        ..SearchOptions::default()
    };
    assert_eq!(run(en(), "hello", &at(3)).unwrap().len(), 3);
    assert_eq!(
        run(en(), "hello", &at(2)),
        Err(OpenError::TooLarge(Limit::SearchHits))
    );
    // 調べる文字: 11 + 18 = 29
    let ch = |n| SearchOptions {
        max_total_chars: n,
        ..SearchOptions::default()
    };
    assert!(run(en(), "hello", &ch(29)).is_ok());
    assert_eq!(
        run(en(), "hello", &ch(28)),
        Err(OpenError::TooLarge(Limit::SearchHits))
    );
}

/// ページは並列に調べる。組（最大 32 ページ）をまたいでもページ順で、上限は全ページの合計で数える。
#[test]
fn search_many_pages_keeps_order_and_limits() {
    let h = run(fx::pages(70), "Page", &SearchOptions::default()).unwrap();
    let pages: Vec<usize> = h.iter().map(|x| x.page).collect();
    assert_eq!(pages, (0..70).collect::<Vec<_>>());
    let at = |n| SearchOptions {
        max_hits: n,
        ..SearchOptions::default()
    };
    assert!(run(fx::pages(70), "Page", &at(70)).is_ok());
    assert_eq!(
        run(fx::pages(70), "Page", &at(69)),
        Err(OpenError::TooLarge(Limit::SearchHits))
    );
}

/// PD-M2-9a: pdftotext で数えた語の件数と search の当たりの数が一致する（無ければ飛ばす）。
#[test]
fn search_count_matches_pdftotext() {
    let dir = env!("CARGO_TARGET_TMPDIR");
    for (name, pdf, q) in [
        ("search_en", en(), "hello"),
        ("search_pages", fx::pages(3), "page"),
    ] {
        let path = std::path::PathBuf::from(format!("{dir}/{name}_pdftotext.pdf"));
        std::fs::write(&path, &pdf).unwrap();
        let Some(text) = fx::pdftotext(&path) else {
            eprintln!("pdftotext が無いので飛ばす");
            return;
        };
        let expect = text.to_lowercase().matches(q).count();
        assert!(expect > 0, "{name}: 見本に語が無い");
        let hits = run(pdf, q, &SearchOptions::default()).unwrap().len();
        assert_eq!(hits, expect, "{name}");
    }
}
