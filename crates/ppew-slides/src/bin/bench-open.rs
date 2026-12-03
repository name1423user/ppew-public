//! 開く速さの計測（AC-001, 002）。ファイルを開いて1枚目の描画命令ができるまでを5回測り、中央値を出す。
//! ウィンドウは開かない。使い方: `cargo run --release --bin bench-open -- <file.pptx>`

use std::process::ExitCode;
use std::time::{Duration, Instant};

const RUNS: usize = 5;

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("使い方: bench-open <file.pptx>");
        return ExitCode::FAILURE;
    };
    let path = std::path::PathBuf::from(path);
    let mut times: Vec<Duration> = Vec::with_capacity(RUNS);
    for run in 1..=RUNS {
        let start = Instant::now();
        match ppew_slides::open::open_first(&path) {
            Ok(opened) => {
                let t = start.elapsed();
                let items = opened.first.as_ref().map_or(0, |d| d.items.len());
                println!(
                    "{run}回目: {:.1} ms（スライド {} 枚、1枚目の描画命令 {items} 個）",
                    t.as_secs_f64() * 1000.0,
                    opened.presentation.slides.len()
                );
                times.push(t);
            }
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    }
    times.sort();
    let median = times[RUNS / 2];
    println!("中央値: {:.1} ms", median.as_secs_f64() * 1000.0);
    ExitCode::SUCCESS
}
