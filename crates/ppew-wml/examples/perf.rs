//! 速さの計測。`cargo run --release -p ppew-wml --example perf -- <file.docx>`。開く・打鍵1回の組み直し・保存を測る。
#![allow(clippy::disallowed_methods)]
use std::time::Instant;

use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::cell_edit::{CellAt, cell_range};
use ppew_wml::docx::load_docx_bytes;
use ppew_wml::edit::Pos;
use ppew_wml::edit::{Edit, Editor, UNDO_LIMIT};
use ppew_wml::find_replace::FindOptions;
use ppew_wml::model::Block;
use ppew_wml::page_display::{layout_body_again, page_display, paginate_body};
use ppew_wml::pagination::Fonts;
use ppew_wml::revisions::RevisionView;
use ppew_wml::save::{SaveCheck, save_edited};

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn rss(label: &str) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let get = |k: &str| {
        status
            .lines()
            .find_map(|l| l.strip_prefix(k))
            .map_or("?", str::trim)
    };
    println!(
        "rss {label:11} {:>10}  peak {:>10}",
        get("VmRSS:"),
        get("VmHWM:")
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: perf <file.docx>")?;
    let bytes = std::fs::read(path)?;
    // `--edit`: 組版を飛ばして、読み込み・編集・保存だけを測る
    let layout = !matches!(
        std::env::args().nth(2).as_deref(),
        Some("--edit" | "--bulk")
    );
    rss("start");
    let t = Instant::now();
    let doc = load_docx_bytes(bytes.clone()).map_err(|e| format!("{e:?}"))?;
    println!(
        "load            {:8.2} ms ({} blocks)",
        ms(t),
        doc.body.len()
    );
    rss("loaded");
    let mut fonts = Fonts::default();
    if layout {
        let t = Instant::now();
        let body = layout_body_again(&mut fonts, &doc, false, RevisionView::Final);
        println!("layout cold     {:8.2} ms", ms(t));
        let t = Instant::now();
        let laid = paginate_body(&body);
        println!("paginate        {:8.2} ms ({} pages)", ms(t), laid.len());
        let t = Instant::now();
        std::hint::black_box(page_display(&body, &laid[0]));
        println!("page_display 1  {:8.2} ms", ms(t));
    }

    let block = doc
        .body
        .iter()
        .position(|b| matches!(b, Block::Paragraph(_)))
        .ok_or("no paragraph")?;
    let t = Instant::now();
    let mut ed = Editor::new(doc);
    println!("editor new      {:8.2} ms", ms(t));
    rss("editor");
    let (mut a, mut l, mut p) = (vec![], vec![], vec![]);
    let keys = if layout { 30 } else { UNDO_LIMIT };
    for _ in 0..keys {
        let t = Instant::now();
        ed.apply(Edit::InsertText {
            pos: Pos { block, offset: 0 },
            text: "a".into(),
        })
        .map_err(|e| format!("{e:?}"))?;
        a.push(ms(t));
        if layout {
            let t = Instant::now();
            let body = layout_body_again(&mut fonts, ed.document(), false, RevisionView::Final);
            l.push(ms(t));
            let t = Instant::now();
            std::hint::black_box(paginate_body(&body));
            p.push(ms(t));
        }
    }
    for (name, mut v) in [("key apply", a), ("key layout", l), ("key paginate", p)] {
        v.sort_by(f64::total_cmp);
        if let Some(m) = v.get(v.len() / 2) {
            println!("{name:15} {m:8.3} ms (median of {})", v.len());
        }
    }
    let t = Instant::now();
    for _ in 0..50 {
        ed.apply(Edit::SplitParagraph {
            pos: Pos { block, offset: 1 },
        })
        .map_err(|e| format!("{e:?}"))?;
    }
    println!("split x50       {:8.2} ms", ms(t));
    for _ in 0..50 {
        ed.undo();
    }
    rss("edited");
    let cell = ed.document().body.iter().enumerate().find_map(|(i, b)| {
        let Block::Table(t) = b else { return None };
        (!t.rows.first()?.cells.first()?.is_empty()).then_some(CellAt {
            block: i,
            row: 0,
            cell: 0,
        })
    });
    if let Some(at) = cell {
        let pos = cell_range(at.blocks(ed.document()).ok_or("no cell")?).0;
        let t = Instant::now();
        for _ in 0..50 {
            ed.apply_in_cell(
                at,
                Edit::InsertText {
                    pos,
                    text: "a".into(),
                },
            )
            .map_err(|e| format!("{e:?}"))?;
        }
        println!("cell key        {:8.3} ms (mean of 50)", ms(t) / 50.0);
        for _ in 0..50 {
            ed.undo();
        }
    }
    ed.set_tracking("perf", "2026-01-01T00:00:00Z");
    let t = Instant::now();
    for _ in 0..50 {
        ed.apply(Edit::InsertText {
            pos: Pos { block, offset: 0 },
            text: "a".into(),
        })
        .map_err(|e| format!("{e:?}"))?;
    }
    println!("tracked key     {:8.3} ms (mean of 50)", ms(t) / 50.0);
    for _ in 0..50 {
        ed.undo();
    }
    ed.stop_tracking();
    // `--bulk`: 全段落を太字にしてから保存する（変えた段落が多いときの保存の伸び方を見る。表の無い文書）
    if std::env::args().nth(2).as_deref() == Some("--bulk") {
        let last = ed.document().body.len() - 2;
        let t = Instant::now();
        ed.apply(Edit::SetRunFormat {
            from: Pos {
                block: 0,
                offset: 0,
            },
            to: Pos {
                block: last,
                offset: 1,
            },
            bold: Some(true),
            italic: Some(true),
        })
        .map_err(|e| format!("{e:?}"))?;
        println!("bold all        {:8.2} ms", ms(t));
        rss("bold all");
        let t = Instant::now();
        let n = ed
            .replace_all("本文", "ほんぶん", &FindOptions::default())
            .map_err(|e| format!("{e:?}"))?;
        println!("replace all     {:8.2} ms ({n} hits)", ms(t));
        ed.undo();
    }
    let pkg = open_package_bytes(bytes, &Limits::default())?;
    let t = Instant::now();
    let out = save_edited(&pkg, &ed).map_err(|e| format!("{e:?}"))?;
    println!("save            {:8.2} ms ({} bytes)", ms(t), out.len());
    rss("saved");
    let t = Instant::now();
    let check = SaveCheck::new(&pkg, &ed.document().main_part).ok_or("no body")?;
    println!("savecheck new   {:8.2} ms", ms(t));
    let t = Instant::now();
    check.check(&ed).map_err(|e| format!("{e:?}"))?;
    println!("savecheck       {:8.2} ms", ms(t));
    // 出力が変わらないことを確かめるための控え
    if let Some(to) = std::env::var_os("PERF_OUT") {
        std::fs::write(to, out)?;
    }
    Ok(())
}
