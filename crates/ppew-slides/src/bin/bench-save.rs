//! 保存・自動保存の計測。開いて1文字入力し、画面の自動保存と同じ経路で写し先へ5回保存して中央値を出す。
//! 使い方: `cargo run --release --bin bench-save -- <file.pptx>`（元のファイルは書き換えない）。
//! 控え（開いた直後の写し）の時間も測る。最大常駐は Linux の VmHWM（他の OS では OS の計測ツールで）。
#![allow(clippy::disallowed_methods)]

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use ppew_core::edit::{History, ShapeAddr, TextPos, TextTarget, text_body};
use ppew_core::model::{Presentation, ShapeKind};
use ppew_slides::external::{self as ex, Stamp};
use ppew_slides::slide_ops::Effects;
use ppew_slides::text_editing::{EditCtx, TextEditor};

const RUNS: usize = 5;

fn status_mb(key: &str) -> Option<f64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = s.lines().find(|l| l.starts_with(key))?;
    Some(line.split_whitespace().nth(1)?.parse::<f64>().ok()? / 1024.0)
}

fn memory(label: &str) {
    if let (Some(hwm), Some(rss)) = (status_mb("VmHWM:"), status_mb("VmRSS:")) {
        println!("メモリ（{label}）: 最大常駐 {hwm:.1} MB / 今 {rss:.1} MB");
    }
}

fn report(name: &str, mut t: Vec<Duration>) {
    t.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!(
        "{name}: 中央値 {:.1} ms（最小 {:.1} / 最大 {:.1}）",
        ms(t[t.len() / 2]),
        ms(t[0]),
        ms(t[t.len() - 1])
    );
}

/// 最初の文字のある図形の末尾に1文字足す。
fn type_one(pres: &mut Arc<Presentation>) -> Result<(), String> {
    let target = (0..pres.slides.len())
        .find_map(|s| {
            let i = pres.slides[s]
                .shapes
                .iter()
                .position(|sh| !sh.inherited && matches!(sh.kind, ShapeKind::Geometry(_)))?;
            let t = TextTarget {
                shape: ShapeAddr::top(s, i),
                cell: None,
            };
            text_body(pres, &t).is_some().then_some(t)
        })
        .ok_or("文字のある図形がありません")?;
    let end = text_body(pres, &target).map_or(TextPos::default(), |b| TextPos {
        paragraph: b.paragraphs.len().saturating_sub(1),
        offset: b
            .paragraphs
            .last()
            .map_or(0, |p| p.runs.iter().map(|r| r.text.len()).sum()),
    });
    let mut ctx = EditCtx {
        pres: Arc::make_mut(pres),
        history: &mut History::new(),
        effects: &mut Effects::default(),
    };
    TextEditor::new(target, end)
        .insert(&mut ctx, "あ", 0)
        .map(drop)
        .map_err(|e| e.to_string())
}

fn run(src: &Path, dir: &Path) -> Result<(), String> {
    let path = dir.join("work.pptx");
    std::fs::copy(src, &path).map_err(|e| e.to_string())?;
    let opened = ppew_slides::open::open_first(&path).map_err(|e| e.to_string())?;
    let pkg = opened.package.ok_or(".pptx を指定してください")?;
    let mut pres = Arc::new(opened.presentation);
    let base = pres.clone();
    type_one(&mut pres)?;
    memory("開いて1文字入力");

    let backups = dir.join("backups");
    let mut times = Vec::new();
    for i in 0..RUNS {
        let t = Instant::now();
        let now = SystemTime::now() + Duration::from_secs(i as u64);
        ppew_slides::autosave::backup_in(&backups, &path, now, "slides", "pptx")
            .map_err(|e| e.to_string())?;
        times.push(t.elapsed());
    }
    report("控え", times);

    // 最大常駐を今の値に戻して、保存の分だけを見る（Linux だけ。できなくても続ける）。
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    memory("保存の前");
    let mut times = Vec::new();
    for _ in 0..RUNS {
        let t = Instant::now();
        ex::save_unless_changed(Stamp::read(&path), &path, |check| {
            ppew_ooxml::save_presentation_linked(
                &pkg,
                &base,
                &pres,
                None,
                &path,
                ppew_ui::files::Existing::Own,
                check,
            )
        })
        .map_err(|e| e.to_string())?;
        times.push(t.elapsed());
    }
    report("保存", times);
    memory("保存の後");
    Ok(())
}

fn main() -> ExitCode {
    let Some(src) = std::env::args_os().nth(1) else {
        eprintln!("使い方: bench-save <file.pptx>");
        return ExitCode::FAILURE;
    };
    let src = std::path::PathBuf::from(src);
    // 写し先は元と同じディスクに置く（書き込みの速さをそろえる）。
    let dir = src.with_file_name(format!("bench-save-{}", std::process::id()));
    let result = std::fs::create_dir(&dir)
        .map_err(|e| e.to_string())
        .and_then(|()| {
            let r = run(&src, &dir);
            let _ = std::fs::remove_dir_all(&dir);
            r
        });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
