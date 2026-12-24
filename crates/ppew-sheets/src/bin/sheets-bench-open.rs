//! 開く速さ・保存の速さ・スクロール計算の計測（Sheets AC-001, 002, 003）。ウィンドウは開かない。
//! 使い方: `cargo run -p ppew-sheets --release --bin sheets-bench-open -- <file.xlsx>`
//! 開く = 上限つき検証 + IronCalc 読み込み、続けて全体の再計算までを 5 回測り中央値を出す。

#[path = "../grid.rs"]
#[allow(dead_code)]
mod grid;
#[path = "../render_format.rs"]
#[allow(dead_code)]
mod render_format;

use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

const RUNS: usize = 5;
const SCROLLS: usize = 1000;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// 自プロセスの現在の RSS（KB）。ps は macOS / Linux 共通。取れなければ 0。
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
    // 開く・再計算・捨てるは数式の木をたどるので大きなスタックで（D-083）。
    ppew_sml::on_calc_stack(run).unwrap_or(ExitCode::FAILURE)
}

/// 何も変えない保存と、1セル（B1）を変えた保存を 5 回測る（画面の自動保存が呼ぶ往復保存）。
fn bench_save(bytes: &[u8]) -> Result<(), String> {
    let mut wb = ppew_sml::open_xlsx_bytes(bytes).map_err(|e| format!("{e:?}"))?;
    for (label, edit) in [("変更なし", false), ("1セル変更", true)] {
        if edit {
            wb.set_input(0, 1, 2, "12345")
                .map_err(|e| format!("{e:?}"))?;
        }
        let (mut times, mut copies) = (vec![], vec![]);
        let mut len = 0;
        for _ in 0..RUNS {
            // 画面の保存は、画面のスレッドで本の写しを作ってから裏でバイト列を作る
            let t = Instant::now();
            drop(wb.save_copy().map_err(|e| format!("{e:?}"))?);
            copies.push(t.elapsed());
            let t = Instant::now();
            len = ppew_sml::save_xlsx_preserving(bytes, &wb)
                .map_err(|e| format!("{e:?}"))?
                .len();
            times.push(t.elapsed());
        }
        println!(
            "保存（{label}）: 中央値 {:.1} ms（{len} バイト）、写し {:.1} ms（作って捨てる）",
            ms(median(&mut times)),
            ms(median(&mut copies))
        );
    }
    Ok(())
}

fn run() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("使い方: sheets-bench-open <file.xlsx>");
        return ExitCode::FAILURE;
    };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("読めません: {e}");
            return ExitCode::FAILURE;
        }
    };
    let (mut loads, mut calcs, mut totals) = (vec![], vec![], vec![]);
    let mut max_rss = 0;
    for run in 1..=RUNS {
        let t0 = Instant::now();
        let mut wb = match ppew_sml::open_xlsx_bytes(&bytes) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("{e:?}");
                return ExitCode::FAILURE;
            }
        };
        let t1 = Instant::now();
        if wb.recalculate().is_err() {
            eprintln!("再計算で内部エラー");
            return ExitCode::FAILURE;
        }
        let t2 = Instant::now();
        max_rss = max_rss.max(rss_kb());
        println!(
            "{run}回目: 読み込み {:.1} ms、再計算 {:.1} ms、合計 {:.1} ms",
            ms(t1 - t0),
            ms(t2 - t1),
            ms(t2 - t0)
        );
        loads.push(t1 - t0);
        calcs.push(t2 - t1);
        totals.push(t2 - t0);
    }
    println!(
        "中央値: 読み込み {:.1} ms、再計算 {:.1} ms、合計 {:.1} ms、最大 RSS {:.1} MB",
        ms(median(&mut loads)),
        ms(median(&mut calcs)),
        ms(median(&mut totals)),
        max_rss as f64 / 1024.0
    );
    if let Err(e) = bench_save(&bytes) {
        eprintln!("保存の計測に失敗: {e}");
        return ExitCode::FAILURE;
    }
    // スクロール: 可視範囲の計算（行・列）を 1000 回。1 回が 16ms（AC-003）よりどれだけ小さいか。
    let t = Instant::now();
    let mut acc = 0usize;
    let (ax, ay) = (
        grid::Axis::new(5000, 24.0, &[]),
        grid::Axis::new(20, 100.0, &[]),
    );
    for i in 0..SCROLLS {
        let y = std::hint::black_box(i as f32 * 37.0);
        acc += ax.range(y, 800.0).len() + ay.range(y, 1400.0).len();
    }
    let d = t.elapsed();
    println!(
        "スクロール: 可視範囲 {SCROLLS} 回 {:.3} ms（1回 {:.4} ms、検算 {acc}）",
        ms(d),
        ms(d) / SCROLLS as f64
    );
    ExitCode::SUCCESS
}
