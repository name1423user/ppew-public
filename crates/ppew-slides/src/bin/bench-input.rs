//! 入力反映の計測（AC-029）とメモリの計測（AC-030）。ウィンドウは開かない。
//! 使い方: `cargo run --release --bin bench-input -- [file.pptx]`（省略時は tests/fixtures/50slides.pptx）
//!
//! 測るのは画面（`viewer.rs`）が1回の入力で行う「資料モデル更新 → 配置 → 描画命令」まで。
//! - 文字入力: `TextEditor::insert`（`Arc::make_mut` 込み）→ そのスライドの `layout_slide` → 文字の枠の `layout_text_box`
//! - ドラッグ中: `Gesture::update` → `preview`（途中は配置し直さず枠だけ描く）
//! - ドラッグの手を離す: `transform_ops` → `History::apply_group` → `layout_slide`
//!
//! どちらも最後に `PreparedSlide::new` のうちウィンドウ無しでできる画像の準備（`FontRegistry::images`）を含む。
//! GPUI 側（フォントの登録・画像のデコード・GPU への描画と画面への反映）は含まない。M1 で手動で測る。
//! メモリ: 開いて全スライドの描画命令を1回ずつ作り、全部持ったときの最大常駐（Linux の VmHWM）。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ppew_core::display_list::Size;
use ppew_core::edit::{History, ShapeAddr, TextPos, TextTarget, text_body};
use ppew_core::layout::{FontSystem, layout_slide, layout_text_box};
use ppew_core::model::{Presentation, ShapeKind};
use ppew_slides::canvas::paint::FontRegistry;
use ppew_slides::selection_transform::{Gesture, Selection, transform_ops};
use ppew_slides::slide_ops::Effects;
use ppew_slides::text_editing::{EditCtx, TextEditor};

const KEYS: usize = 200;
const MOVES: usize = 200;
const DROPS: usize = 50;
/// AC-029 の目標（画面反映まで）。ここで測るのはその手前までなので、余裕が要る。
const BUDGET_MS: f64 = 16.0;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn report(name: &str, mut t: Vec<Duration>) {
    if t.is_empty() {
        println!("{name}: 対象なし");
        return;
    }
    t.sort();
    let p = |q: f64| ms(t[((t.len() as f64 * q).ceil() as usize).clamp(1, t.len()) - 1]);
    let p95 = p(0.95);
    println!(
        "{name}: {} 回 中央値 {:.2} ms / 95% {:.2} ms / 最大 {:.2} ms {}",
        t.len(),
        p(0.5),
        p95,
        p(1.0),
        if p95 <= BUDGET_MS { "OK" } else { "超過" }
    );
}

/// Linux の最大常駐（VmHWM）と今の常駐（VmRSS）の MB。他の OS では `None`。
fn memory_mb() -> Option<(f64, f64)> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb = |key: &str| -> Option<f64> {
        let line = s.lines().find(|l| l.starts_with(key))?;
        line.split_whitespace().nth(1)?.parse::<f64>().ok()
    };
    Some((kb("VmHWM:")? / 1024.0, kb("VmRSS:")? / 1024.0))
}

fn print_memory(label: &str) {
    match memory_mb() {
        Some((hwm, rss)) => println!("メモリ（{label}）: 最大常駐 {hwm:.1} MB / 今 {rss:.1} MB"),
        None => println!("メモリ（{label}）: この OS では測れません（OS の計測ツールで）"),
    }
}

/// 文字のある図形（スライド直下・表でない）を、真ん中のスライドから探す。
fn text_target(p: &Presentation) -> Option<TextTarget> {
    let n = p.slides.len();
    (0..n).map(|k| (n / 2 + k) % n).find_map(|s| {
        let i = p.slides[s]
            .shapes
            .iter()
            .position(|sh| !sh.inherited && matches!(sh.kind, ShapeKind::Geometry(_)))?;
        let t = TextTarget {
            shape: ShapeAddr::top(s, i),
            cell: None,
        };
        text_body(p, &t).is_some().then_some(t)
    })
}

fn pt(e: ppew_core::model::Emu) -> f32 {
    e.0 as f32 / 12_700.0
}

fn main() -> std::process::ExitCode {
    let path = std::env::args_os().nth(1).map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/50slides.pptx"),
        PathBuf::from,
    );
    let start = Instant::now();
    let opened = match ppew_slides::open::open_first(&path) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let mut fonts: FontSystem = opened.fonts;
    // 画面と同じく、資料モデルは Arc で持ち、base（保存で比べる元）と共有する。
    let mut pres = Arc::new(opened.presentation);
    let base = pres.clone();
    let size = pres.slide_size;
    println!(
        "開く: {:.1} ms（スライド {} 枚）",
        ms(start.elapsed()),
        pres.slides.len()
    );

    // AC-030: 全スライドの描画命令を作って持つ（画面は全枚の絵を持ち続ける）。
    let t = Instant::now();
    let lists: Vec<_> = pres
        .slides
        .iter()
        .map(|s| layout_slide(s, size, &mut fonts))
        .collect();
    let items: usize = lists.iter().map(|l| l.items.len()).sum();
    println!(
        "全スライドの配置: {:.1} ms（描画命令 {items} 個）",
        ms(t.elapsed())
    );
    // 画面は各枚の画像も GPUI の画像として持つ（デコードは描くときに GPUI が行う。ここには含まない）。
    let mut registry = FontRegistry::default();
    let t = Instant::now();
    let prepared: Vec<_> = lists.iter().map(|l| registry.images(l)).collect();
    println!("全スライドの画像の準備: {:.1} ms", ms(t.elapsed()));
    print_memory("開いて全スライドを配置");

    // 最初の編集は base と分かれるので資料モデルを丸ごと写す（M4-T02 の報告）。単独で測る。
    let t = Instant::now();
    let copy = Arc::make_mut(&mut pres);
    let first_copy = t.elapsed();
    std::hint::black_box(&copy);
    println!("最初の編集の資料モデルの写し: {:.2} ms", ms(first_copy));
    // 以降の計測は「写しが済んだ後」の毎回の入力。
    let mut history = History::new();
    let mut effects = Effects::default();

    // 文字入力
    let mut keys = Vec::with_capacity(KEYS);
    if let Some(target) = text_target(&pres) {
        let slide = target.shape.slide;
        let shape = target.shape.path[0];
        let end = text_body(&pres, &target).map_or(TextPos::default(), |b| TextPos {
            paragraph: b.paragraphs.len().saturating_sub(1),
            offset: b
                .paragraphs
                .last()
                .map_or(0, |p| p.runs.iter().map(|r| r.text.len()).sum()),
        });
        let mut editor = TextEditor::new(target.clone(), end);
        for k in 0..KEYS {
            let t = Instant::now();
            let mut ctx = EditCtx {
                pres: Arc::make_mut(&mut pres),
                history: &mut history,
                effects: &mut effects,
            };
            // 1秒あけて打つ（まとめずに1打ずつ履歴に積む、いちばん重い場合）
            if let Err(e) = editor.insert(
                &mut ctx,
                if k % 2 == 0 { "あ" } else { "a" },
                k as u64 * 1000,
            ) {
                eprintln!("文字入力に失敗: {e}");
                return std::process::ExitCode::FAILURE;
            }
            let list = layout_slide(&pres.slides[slide], size, &mut fonts);
            let r = pres.slides[slide].shapes[shape].transform.rect;
            let body = text_body(&pres, &target).cloned().unwrap_or_default();
            let geom = layout_text_box(
                &mut fonts,
                &body,
                Size {
                    width: pt(r.width),
                    height: pt(r.height),
                },
            );
            let images = registry.images(&list);
            keys.push(t.elapsed());
            std::hint::black_box((list, geom, images));
        }
        println!(
            "文字入力の対象: スライド {} の図形 {}",
            slide + 1,
            shape + 1
        );
    }
    report("文字入力（1打 → 配置・描画命令）", keys);

    // 図形のドラッグ
    let slide = pres.slides.len() / 2;
    let target = pres
        .slides
        .get(slide)
        .and_then(|s| s.shapes.iter().position(|sh| !sh.inherited));
    let (mut moves, mut drops) = (Vec::with_capacity(MOVES), Vec::with_capacity(DROPS));
    if let Some(i) = target {
        let mut sel = Selection::default();
        sel.click(Some(i), false);
        for d in 0..DROPS {
            let rects = sel.rects(&pres.slides[slide]);
            let mut g = Gesture::Move {
                start: (0, 0),
                now: (0, 0),
            };
            let mut preview = None;
            for m in 0..MOVES / DROPS {
                let t = Instant::now();
                g.update(((m as i64 + 1) * 12_700, (d as i64 % 3) * 12_700), false);
                preview = g.preview(&rects);
                moves.push(t.elapsed());
            }
            let t = Instant::now();
            let ops = preview
                .map(|r| transform_ops(&pres.slides[slide], slide, &sel, &r))
                .unwrap_or_default();
            if let Err(e) = history.apply_group(Arc::make_mut(&mut pres), ops.clone()) {
                eprintln!("移動に失敗: {e}");
                return std::process::ExitCode::FAILURE;
            }
            effects.applied(&ops);
            let list = layout_slide(&pres.slides[slide], size, &mut fonts);
            let images = registry.images(&list);
            drops.push(t.elapsed());
            std::hint::black_box((list, images));
        }
    }
    report("ドラッグ中（1回の動き → 枠）", moves);
    report("ドラッグを離す（適用 → 配置・描画命令）", drops);
    print_memory("入力の計測の後（base の写しと履歴を含む）");
    std::hint::black_box((&base, &lists, &prepared));
    std::process::ExitCode::SUCCESS
}
