//! 速さとメモリの計測（SH-M5-4。Sheets AC-009・032・033、元に戻す 200 回）。ウィンドウは開かない。
//! 普段の検証では回さない（`#[ignore]`）。回し方:
//! `cargo test -p ppew-sheets --release perf:: -- --ignored --nocapture --test-threads=1`

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use ppew_sml::{Edit, FormatChange};

use crate::grid::CellSource;
use crate::sheet_view::{Book, load};

/// 計る本。`PPEW_PERF_XLSX` があればそれ、無ければ 5,000 行×20 列（AC-001 の形）を作って使う。
fn path() -> PathBuf {
    if let Some(p) = std::env::var_os("PPEW_PERF_XLSX") {
        return PathBuf::from(p);
    }
    static WIDE: OnceLock<PathBuf> = OnceLock::new();
    WIDE.get_or_init(wide).clone()
}

/// 見本の 5000rows.xlsx（10 列。数式 4 列）に、数式 5 列・定数 5 列を足して保存し直す。
fn wide() -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/5000rows.xlsx");
    let bytes = std::fs::read(src).unwrap_or_else(|e| panic!("{e}"));
    let mut wb = ppew_sml::open_bytes(&bytes).unwrap_or_else(|e| panic!("{e:?}"));
    for col in 11..=20 {
        let cells = (1..=5000)
            .map(|r| {
                let t = match col {
                    11 => format!("{}", r * 3),
                    12 => format!("=K{r}*2"),
                    13 => format!("=SUM(K{r}:L{r})"),
                    14 => format!("t{}", r % 3),
                    15 => format!("=IF(K{r}>100,\"big\",\"small\")"),
                    16 => format!("{}", f64::from(r) / 7.0),
                    17 => format!("=P{r}+A{r}"),
                    18 => format!("=ROUND(Q{r},1)"),
                    19 => format!("{}", r % 97),
                    _ => format!("=S{r}*I{r}"),
                };
                (r, col, t)
            })
            .collect();
        wb.apply(Edit::SetInputs { sheet: 0, cells })
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let out = std::env::temp_dir().join(format!("ppew-perf-5000x20-{}.xlsx", std::process::id()));
    let bytes = ppew_sml::save_xlsx_new(&wb).unwrap_or_else(|e| panic!("{e:?}"));
    ppew_ui::files::write_scratch(&out, &bytes).unwrap_or_else(|e| panic!("{e}"));
    out
}

fn book() -> Book {
    let (grids, w, f, prints, doc) = load(&path()).unwrap_or_else(|e| panic!("{e}"));
    let sheets = grids
        .into_iter()
        .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
        .collect();
    Book::from_parts(sheets, &w, f, prints, Some(doc)).unwrap_or_else(|| panic!("開けるはず"))
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// 自プロセスの今の RSS（MB）。
fn rss_mb() -> f64 {
    Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<f64>()
                .ok()
        })
        .unwrap_or(0.0)
        / 1024.0
}

fn p95(v: &mut [Duration]) -> Duration {
    v.sort();
    v[(v.len() * 95 / 100).min(v.len() - 1)]
}

#[test]
#[ignore]
fn perf_open() {
    let mut v = vec![];
    for _ in 0..5 {
        let t = Instant::now();
        let b = book();
        v.push(t.elapsed());
        drop(b);
    }
    v.sort();
    println!(
        "開く（読み込み＋再計算＋全シートの写し）: 中央値 {:.0} ms、RSS {:.0} MB",
        ms(v[2]),
        rss_mb()
    );
}

#[test]
#[ignore]
fn perf_input() {
    let mut b = book();
    let (mut all, mut calc, mut ui) = (vec![], vec![], vec![]);
    let (mut eval, mut rebuild) = (vec![], vec![]);
    for i in 0..60usize {
        let r = i * 70 % 5000;
        b.sel.collapse();
        b.state.sel = (r, 0);
        b.type_text(None, &format!("{}", i + 7));
        let t = Instant::now();
        assert!(b.commit_edit());
        all.push(t.elapsed());
        // 内訳: 再計算込みの apply と、写しを直す所（changed_values）。
        let Some(doc) = &mut b.doc else { panic!("doc") };
        let t = Instant::now();
        let a = doc
            .wb
            .apply(Edit::SetInput {
                sheet: 0,
                row: r as i32 + 1,
                col: 1,
                text: format!("{}", i + 8),
            })
            .unwrap_or_else(|e| panic!("{e}"));
        calc.push(t.elapsed());
        let t = Instant::now();
        b.changed_values(&a);
        ui.push(t.elapsed());
        assert_eq!(b.src().input(r, 0), format!("{}", i + 8));
        // 参考: 再計算だけ（IronCalc の evaluate）と、写しを全部作り直したとき（直す前のやり方）。
        let Some(doc) = &mut b.doc else { panic!("doc") };
        let t = Instant::now();
        doc.wb.recalculate().unwrap_or_else(|_| panic!("再計算"));
        eval.push(t.elapsed());
        let t = Instant::now();
        let g = crate::book::SheetGrid::from_sheet(&doc.wb, 0, &mut doc.fonts);
        rebuild.push(t.elapsed());
        drop(g);
    }
    println!(
        "入力の確定: p95 {:.1} ms（内訳 p95: apply＋再計算 {:.1} ms、写しを直す {:.1} ms）。\
         参考 p95: 再計算だけ {:.1} ms、写しを全部作り直す {:.1} ms",
        ms(p95(&mut all)),
        ms(p95(&mut calc)),
        ms(p95(&mut ui)),
        ms(p95(&mut eval)),
        ms(p95(&mut rebuild))
    );
}

#[test]
#[ignore]
fn perf_structure_undo_memory() {
    let mut b = book();
    let before = rss_mb();
    let t = Instant::now();
    for _ in 0..200 {
        assert!(b.apply_structure(Edit::InsertRows {
            sheet: 0,
            at: 2,
            count: 1
        }));
    }
    let ins = t.elapsed();
    let after = rss_mb();
    let t = Instant::now();
    for _ in 0..200 {
        b.undo_redo(false, (800.0, 600.0));
    }
    println!(
        "行の挿入 200 歩: {:.0} ms（1歩 {:.1} ms）、RSS {:.0} → {:.0} MB（+{:.0} MB）、元に戻す 200 歩 {:.0} ms",
        ms(ins),
        ms(ins) / 200.0,
        before,
        after,
        after - before,
        ms(t.elapsed())
    );
    assert_eq!(b.src().input(1, 0), "2");
}

#[test]
#[ignore]
fn perf_format_wide_range() {
    // 行数は `PPEW_PERF_ROWS`（既定 10,000）。100,000 は ppew-sml の positions が 2 乗で終わらない（SH-M5-4 の報告）。
    let rows: i32 = std::env::var("PPEW_PERF_ROWS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000);
    let mut b = book();
    let before = rss_mb();
    let Some(doc) = &mut b.doc else { panic!("doc") };
    let t = Instant::now();
    let a = doc
        .wb
        .apply(Edit::SetFormat {
            sheet: 0,
            range: (1, 1, rows, 26),
            change: FormatChange {
                bold: Some(true),
                // 行を広げる大きさ（範囲の書式の行の高さを測る。SH-M5-4c3）
                size: std::env::var("PPEW_PERF_SIZE")
                    .ok()
                    .and_then(|v| v.parse().ok()),
                ..Default::default()
            },
        })
        .unwrap_or_else(|e| panic!("{e}"));
    let applied = t.elapsed();
    let t = Instant::now();
    b.changed(&a.warnings);
    let redraw = t.elapsed();
    let after = rss_mb();
    let Some(doc) = &b.doc else { panic!("doc") };
    let t = Instant::now();
    let h = crate::book::auto_heights(&doc.wb);
    let heights = t.elapsed();
    let t = Instant::now();
    let edited = doc.wb.edited_rows().len();
    let edited_ms = ms(t.elapsed());
    // 前後で同じ結果かを見る指紋（行の数と高さの合計）。
    let sum: f64 = h.iter().map(|x| f64::from(x.1) + x.2).sum();
    // 範囲の書式のある所に1つ入力して確定（写しを直す速い道）。
    b.sel.collapse();
    b.state.sel = (10, 0);
    b.type_text(None, "123");
    let t = Instant::now();
    assert!(b.commit_edit());
    let commit = t.elapsed();
    b.undo_redo(false, (800.0, 600.0)); // 入力を戻す
    let t = Instant::now();
    b.undo_redo(false, (800.0, 600.0));
    println!(
        "A1:Z{rows} 太字: apply {:.0} ms、写しの作り直し {:.0} ms、RSS +{:.0} MB、元に戻す {:.0} ms、auto_heights {:.0} ms・{} 行（指紋 {sum}）、うち edited_rows {edited_ms:.0} ms・{edited} 行、確定 {:.0} ms",
        ms(applied),
        ms(redraw),
        after - before,
        ms(t.elapsed()),
        ms(heights),
        h.len(),
        ms(commit)
    );
}

#[test]
#[ignore]
fn perf_save() {
    let mut b = book();
    b.sel.collapse();
    b.state.sel = (10, 0);
    b.type_text(None, "123");
    assert!(b.commit_edit());
    let Some(doc) = &b.doc else { panic!("doc") };
    let t = Instant::now();
    let h = crate::book::auto_heights(&doc.wb);
    let heights = t.elapsed();
    let t = Instant::now();
    let bytes = crate::autosave::xlsx_bytes(doc).unwrap_or_else(|e| panic!("{e:?}"));
    println!(
        "保存のバイト列: 合計 {:.0} ms（うち auto_heights {:.0} ms・{} 行）、{} KB",
        ms(t.elapsed()),
        ms(heights),
        h.len(),
        bytes.len() / 1024
    );
}

/// SH-M5-4e3: 保存のうち画面のスレッドに残る分（写し・行の高さ・書き方を決める）と、裏へ移した分。
#[test]
#[ignore]
fn perf_save_job() {
    let mut b = book();
    b.sel.collapse();
    b.state.sel = (10, 0);
    b.type_text(None, "123");
    assert!(b.commit_edit());
    let Some(doc) = &b.doc else { panic!("doc") };
    let mut ui: Vec<Duration> = Vec::new();
    let mut bg: Vec<Duration> = Vec::new();
    for _ in 0..10 {
        let t = Instant::now();
        let job = crate::csv_open::save_job(doc).unwrap_or_else(|e| panic!("{e:?}"));
        ui.push(t.elapsed());
        let t = Instant::now();
        std::thread::spawn(move || job.run().map(|b| b.len()))
            .join()
            .unwrap_or_else(|_| panic!("裏"))
            .unwrap_or_else(|e| panic!("{e:?}"));
        bg.push(t.elapsed());
    }
    let p = p95(&mut ui);
    bg.sort();
    println!(
        "保存（10回）: 画面のスレッド 中央値 {:.1} ms・p95 {:.1} ms、裏 中央値 {:.0} ms",
        ms(ui[5]),
        ms(p),
        ms(bg[5])
    );
}

#[test]
#[ignore]
fn perf_calc_stack_spawn() {
    // 確定1回で on_calc_stack を最大3回（入力規則の判定・apply・写しを直す。D-084）。その分だけを計る。
    let mut v: Vec<Duration> = (0..300)
        .map(|_| {
            let t = Instant::now();
            for _ in 0..3 {
                ppew_sml::on_calc_stack(|| std::hint::black_box(1))
                    .unwrap_or_else(|_| panic!("スレッド"));
            }
            t.elapsed()
        })
        .collect();
    println!(
        "on_calc_stack 3回（確定1回分のスレッドを作る費用）: p95 {:.3} ms、中央値 {:.3} ms",
        ms(p95(&mut v)),
        ms(v[v.len() / 2])
    );
}

/// SH-M5-5s7（M-1）: 結合の多い本で列全体に近い範囲の文字を大きくする。結合の数は `PPEW_PERF_MERGES`（既定 100,000）。
/// 前のやり方は（長方形の行 × 結合の数）をなめていた（100 万行 × 10 万 = 10^11 で終わらない）。
#[test]
#[ignore]
fn perf_wide_range_many_merges() {
    let n: i32 = std::env::var("PPEW_PERF_MERGES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100_000);
    let mut wb = ppew_sml::new_workbook().unwrap_or_else(|e| panic!("{e:?}"));
    let t = Instant::now();
    for i in 0..n {
        wb.apply(Edit::Merge {
            sheet: 0,
            range: (2 * i + 1, 1, 2 * i + 1, 2),
        })
        .unwrap_or_else(|e| panic!("{e}"));
    }
    let merged = t.elapsed();
    let t = Instant::now();
    wb.apply(Edit::SetFormat {
        sheet: 0,
        range: (1, 1, 1_048_575, 3), // 全行だと列の書式になる
        change: FormatChange {
            size: Some(20),
            ..Default::default()
        },
    })
    .unwrap_or_else(|e| panic!("{e}"));
    let applied = t.elapsed();
    assert!(!wb.range_formats(0).is_empty(), "長方形で持つ");
    let fonts = &mut ppew_core::layout::FontSystem::bundled_only();
    let t = Instant::now();
    let mut g = crate::book::SheetGrid::from_sheet(&wb, 0, fonts);
    let shown = t.elapsed();
    let t = Instant::now();
    let h = crate::book::auto_heights(&wb);
    let saved = t.elapsed();
    // 範囲の中に1つ入力して確定（写しを直す速い道）。
    let a = wb
        .apply(Edit::SetInput {
            sheet: 0,
            row: 12,
            col: 3,
            text: "123".into(),
        })
        .unwrap_or_else(|e| panic!("{e}"));
    let edited: Vec<_> = a
        .cells
        .iter()
        .map(|&(_, r, c)| ((r - 1) as usize, (c - 1) as usize))
        .collect();
    let t = Instant::now();
    assert!(g.refresh_values(&wb, 0, fonts, &edited));
    let commit = t.elapsed();
    println!(
        "結合 {n} 個の作成 {:.0} ms、A1:C1048575 に 20pt: apply {:.0} ms、写しの作り直し {:.0} ms、auto_heights {:.0} ms・{} 行、確定 {:.0} ms",
        ms(merged),
        ms(applied),
        ms(shown),
        ms(saved),
        h.len(),
        ms(commit)
    );
}

/// 見えている範囲の写し（`plan_grid`）を `n` 回作った1回あたりの時間（ms）とセルの数。
fn plan_ms(g: &crate::book::SheetGrid, top_row: usize, n: u32) -> (f64, usize) {
    use crate::{grid::GridState, sheet_view::plan_grid};
    let state = GridState {
        sel: (top_row, 0),
        scroll: (0.0, g.row_axis().start(top_row)),
    };
    let rect = crate::ui_layout::Rect {
        r0: top_row,
        c0: 0,
        r1: top_row,
        c1: 0,
    };
    let t = Instant::now();
    let mut cells = 0;
    for _ in 0..n {
        cells = plan_grid(g, &state, (0, 0), rect, (1280.0, 800.0))
            .cells
            .len();
    }
    (ms(t.elapsed()) / f64::from(n), cells)
}

/// SH-M5-5s10: 結合 10 万個の本でのスクロール1回分（見えている範囲の写しを作る時間）。
/// 結合は行 0, 2, 4, …（A:B）。後ろ寄り（行 150,000）を見る（前のやり方は見えるセルごとに結合を全部なめた）。
#[test]
#[ignore]
fn perf_scroll_many_merges() {
    let n: i32 = std::env::var("PPEW_PERF_MERGES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100_000);
    let mut wb = ppew_sml::new_workbook().unwrap_or_else(|e| panic!("{e:?}"));
    for i in 0..n {
        wb.apply(Edit::Merge {
            sheet: 0,
            range: (2 * i + 1, 1, 2 * i + 1, 2),
        })
        .unwrap_or_else(|e| panic!("{e}"));
    }
    // 結合の終わりまで行があるように、最後に1つ値を置く。
    wb.apply(Edit::SetInput {
        sheet: 0,
        row: 2 * n + 2,
        col: 3,
        text: "end".into(),
    })
    .unwrap_or_else(|e| panic!("{e}"));
    let fonts = &mut ppew_core::layout::FontSystem::bundled_only();
    let g = crate::book::SheetGrid::from_sheet(&wb, 0, fonts);
    let (t, cells) = plan_ms(&g, 150_000.min(2 * n as usize), 20);
    println!("結合 {n} 個・行 150,000 付近の写し {t:.2} ms（{cells} セル）");
}

/// SH-M5-5s10: はみ出しの計算（overflow_cols）が列の数に比例するか。A 列に長い文字、B〜最後の1つ前を幅 0、
/// 最後の列の1行目に値。列の数は `PPEW_PERF_COLS`（既定 16,384）。前のやり方は幅 0 の空のセルごとに右の列を全部なめた。
#[test]
#[ignore]
fn perf_scroll_hidden_cols() {
    let n: i32 = std::env::var("PPEW_PERF_COLS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(16_384);
    let mut wb = ppew_sml::new_workbook().unwrap_or_else(|e| panic!("{e:?}"));
    let long = "長い文字がはみ出す".repeat(20);
    let mut cells: Vec<_> = (1..=60).map(|r| (r, 1, long.clone())).collect();
    cells.push((1, n, "x".into()));
    wb.apply(Edit::SetInputs { sheet: 0, cells })
        .unwrap_or_else(|e| panic!("{e}"));
    wb.apply(Edit::HideColumns {
        sheet: 0,
        first: 2,
        last: n - 1,
        hidden: true,
    })
    .unwrap_or_else(|e| panic!("{e}"));
    let fonts = &mut ppew_core::layout::FontSystem::bundled_only();
    let g = crate::book::SheetGrid::from_sheet(&wb, 0, fonts);
    let (t, cells) = plan_ms(&g, 0, 3);
    println!(
        "列 {} 本（B から幅 0）・長い文字 60 行の写し {t:.2} ms（{cells} セル）",
        g.cols()
    );
}

/// SH-M5-5s17: 結合 10 万個の本で 2,000 セルを入れて確定する（`refresh_values`）。中身の無い 2,000 セルも
/// 編集したセルとして渡す（中身の無いセルは結合の左上かを引く。前のやり方はセルごとに結合を全部なめた）。
#[test]
#[ignore]
fn perf_scroll_commit_many_merges() {
    let n: i32 = std::env::var("PPEW_PERF_MERGES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100_000);
    let mut wb = ppew_sml::new_workbook().unwrap_or_else(|e| panic!("{e:?}"));
    for i in 0..n {
        wb.apply(Edit::Merge {
            sheet: 0,
            range: (2 * i + 1, 1, 2 * i + 1, 2),
        })
        .unwrap_or_else(|e| panic!("{e}"));
    }
    let fonts = &mut ppew_core::layout::FontSystem::bundled_only();
    let mut g = crate::book::SheetGrid::from_sheet(&wb, 0, fonts);
    let cells = (1..=2000).map(|r| (r, 4, r.to_string())).collect();
    let a = wb
        .apply(Edit::SetInputs { sheet: 0, cells })
        .unwrap_or_else(|e| panic!("{e}"));
    let mut edited: Vec<_> = a
        .cells
        .iter()
        .map(|&(_, r, c)| ((r - 1) as usize, (c - 1) as usize))
        .collect();
    edited.extend((0..2000).map(|r| (r, 5))); // 中身の無いセル
    let t = Instant::now();
    assert!(g.refresh_values(&wb, 0, fonts, &edited));
    println!(
        "結合 {n} 個・{} セル（中身の無い 2,000 を含む）の確定 {:.1} ms",
        edited.len(),
        ms(t.elapsed())
    );
}
