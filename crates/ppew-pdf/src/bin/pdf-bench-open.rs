//! 開く速さの計測（PDF AC-001・002）。ウィンドウは開かない。
//! 使い方: `cargo run -p ppew-pdf --release --bin pdf-bench-open -- <file.pdf>`
//! 開く = ファイル読み込み + 解釈 + 1ページ目の描画（画面に渡す BMP まで）を 5 回測り中央値を出す。
//! 出すのはページ数・時間・RSS だけ（資料の文字は出さない）。

#![cfg_attr(test, allow(clippy::disallowed_methods))]

#[path = "../page_view/mod.rs"]
#[allow(dead_code)]
mod page_view;

use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

const RUNS: usize = 5;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// 自プロセスの現在の RSS（KB）。取れなければ 0。
fn rss_kb() -> u64 {
    Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .unwrap_or(0)
}

fn median(v: &mut [Duration]) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("使い方: pdf-bench-open <file.pdf>");
        return ExitCode::FAILURE;
    };
    let path = std::path::PathBuf::from(path);
    let mut totals = vec![];
    let mut max_rss = 0;
    for run in 1..=RUNS {
        let t0 = Instant::now();
        let page = match page_view::open_first_page(&path) {
            Ok(p) => p,
            Err(msg) => {
                eprintln!("{msg}");
                return ExitCode::FAILURE;
            }
        };
        let d = t0.elapsed();
        max_rss = max_rss.max(rss_kb());
        println!(
            "{run}回目: 開く〜1ページ目 {:.1} ms（{}x{} px）",
            ms(d),
            page.width,
            page.height
        );
        totals.push(d);
    }
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    println!(
        "中央値: 開く〜1ページ目 {:.1} ms、最大 RSS {:.1} MB（ファイル {:.1} MB。目標 Mac 1000 ms・Windows 2000 ms）",
        ms(median(&mut totals)),
        max_rss as f64 / 1024.0,
        size as f64 / 1048576.0
    );
    ExitCode::SUCCESS
}
