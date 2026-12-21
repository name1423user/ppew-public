//! 開く時間の計測（WR-M1-8c、WD-12）。`writer-bench-open <file.docx> [回数]`（既定 5 回）。
//! 開く〜1ページ目の描画命令までの中央値を出す。ファイルは読むだけで、ネットワークは使わない。
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("使い方: writer-bench-open <file.docx> [回数]");
        return ExitCode::from(2);
    };
    let n = args.next().and_then(|a| a.parse().ok()).unwrap_or(5);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("読めません: {e}");
            return ExitCode::FAILURE;
        }
    };
    match ppew_wml::bench::median_open(&bytes, n) {
        Ok(Some(s)) => {
            println!(
                "open_to_first_page median of {n}: {:.1} ms ({} pages)",
                s.elapsed.as_secs_f64() * 1000.0,
                s.pages
            );
            ExitCode::SUCCESS
        }
        Ok(None) => {
            eprintln!("回数は 1 以上にしてください");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("開けません: {e}");
            ExitCode::FAILURE
        }
    }
}
