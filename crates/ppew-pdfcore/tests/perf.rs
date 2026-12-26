//! 性能の計測（PD-perf-ci。AC-001・AC-004・AC-028 の pdfcore 層）。
//!
//! 画面（GPUI）を含まない。数十MB・100ページの自作 PDF（文字・図形・画像）で測り、数字を標準エラーに出す。
//! 時間がかかり debug では意味がないので `#[ignore]`。CI の macos が release で回す:
//! `cargo test --release -p ppew-pdfcore --test perf -- --ignored --nocapture --test-threads=1`
//! 閾値は SPEC の値のまま（中央値で判定）。
#![allow(clippy::disallowed_methods)]

#[path = "perf_fixture/mod.rs"]
mod perf_fixture;

use std::time::Instant;

use ppew_pdfcore::load::{Limits, open_hayro};
use ppew_pdfcore::render::render_page;
use ppew_pdfcore::search::{SearchOptions, search};

use perf_fixture::{PAGES, big_pdf};

const MIB: usize = 1 << 20;

/// いまの常駐メモリ（KiB→バイト）。`ps` は macOS・Linux にある。
fn rss() -> usize {
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse::<usize>().ok())
        .map_or(0, |k| k * 1024)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

#[test]
#[ignore = "計測。CI の macos が release で回す"]
fn perf_open_search_memory() {
    let data = big_pdf();
    let l = Limits::default();
    eprintln!(
        "PERF fixture_mib={:.1} pages={PAGES}",
        data.len() as f64 / MIB as f64
    );

    // AC-001: 開く + 1ページ目の描画（scale 2.0 = Retina 相当）。5回の中央値。
    let mut ms = Vec::new();
    for _ in 0..5 {
        let d = data.clone();
        let t = Instant::now();
        let pdf = open_hayro(d, "", &l).unwrap();
        let p = render_page(&pdf, 0, 2.0, &l).unwrap();
        ms.push(t.elapsed().as_secs_f64() * 1000.0);
        assert!(p.rgba.iter().any(|&b| b != 255));
    }
    let open_ms = median(ms.clone());
    eprintln!("PERF AC-001 open+render_page0 ms={ms:.0?} median={open_ms:.0} limit=1000");

    // AC-004: 100ページの全文検索（全件）。5回の中央値。
    let pdf = open_hayro(data.clone(), "", &l).unwrap();
    let mut ms = Vec::new();
    let mut hits = 0;
    for _ in 0..5 {
        let t = Instant::now();
        hits = search(&pdf, "NEEDLE", &SearchOptions::default(), &l)
            .unwrap()
            .len();
        ms.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let search_ms = median(ms.clone());
    eprintln!("PERF AC-004 search hits={hits} ms={ms:.0?} median={search_ms:.0} limit=1000");

    // AC-028: 全ページを1回ずつ描き、画像を捨てずに持つ（描画キャッシュ相当）。scale 1.0 と 2.0。
    let base = rss();
    let mut kept = Vec::new();
    let mut peak = base;
    for i in 0..PAGES {
        kept.push(render_page(&pdf, i, 1.0, &l).unwrap());
        peak = peak.max(rss());
    }
    let held = kept.iter().map(|p| p.rgba.len()).sum::<usize>();
    eprintln!(
        "PERF AC-028 scale1.0 base_mib={} peak_mib={} held_mib={}",
        base / MIB,
        peak / MIB,
        held / MIB
    );
    let peak1 = peak;
    drop(kept);
    // 2.0 は全部持つと 800MB を超える。上限つき（古い順に捨てる LRU）で、上限ごとのピークを見る。
    // 上限は小さい順（常駐は戻らないので、大きい上限のあとに小さいのを測ると偏る）。
    for cap_mib in [64, 100, 128, 200, 300, 500] {
        let cap = cap_mib * MIB;
        let mut kept: std::collections::VecDeque<_> = Default::default();
        let mut bytes = 0;
        let mut peak = rss();
        for i in 0..PAGES {
            let p = render_page(&pdf, i, 2.0, &l).unwrap();
            bytes += p.rgba.len();
            kept.push_back(p);
            while bytes > cap {
                bytes -= kept.pop_front().map_or(0, |p| p.rgba.len());
            }
            peak = peak.max(rss());
        }
        if cap_mib == 64 {
            // アプリの上限（ppew-pdf の MAX_CACHE_BYTES）。
            assert!(peak <= 500 * MIB, "AC-028 scale2.0 peak {}", peak / MIB);
        }
        eprintln!(
            "PERF AC-028 scale2.0_lru{cap_mib} peak_mib={} held_mib={}",
            peak / MIB,
            bytes / MIB
        );
    }

    assert!(open_ms <= 1000.0, "AC-001 {open_ms}ms");
    assert!(search_ms <= 1000.0, "AC-004 {search_ms}ms");
    assert!(hits >= PAGES * 40, "hits {hits}");
    assert!(peak1 <= 500 * MIB, "AC-028 scale1.0 peak {}", peak1 / MIB);
}
