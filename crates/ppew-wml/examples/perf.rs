//! 速さの計測。`cargo run --release -p ppew-wml --example perf -- <file.docx>`。開く・打鍵1回の組み直し・保存を測る。
use std::time::Instant;

use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::load_docx_bytes;
use ppew_wml::edit::Pos;
use ppew_wml::edit::{Edit, Editor};
use ppew_wml::model::Block;
use ppew_wml::page_display::{layout_body_again, page_display, paginate_body};
use ppew_wml::pagination::Fonts;
use ppew_wml::revisions::RevisionView;
use ppew_wml::save::save_edited;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: perf <file.docx>")?;
    let bytes = std::fs::read(path)?;
    let t = Instant::now();
    let doc = load_docx_bytes(bytes.clone()).map_err(|e| format!("{e:?}"))?;
    println!(
        "load            {:8.2} ms ({} blocks)",
        ms(t),
        doc.body.len()
    );
    let mut fonts = Fonts::default();
    let t = Instant::now();
    let body = layout_body_again(&mut fonts, &doc, false, RevisionView::Final);
    println!("layout cold     {:8.2} ms", ms(t));
    let t = Instant::now();
    let laid = paginate_body(&body);
    println!("paginate        {:8.2} ms ({} pages)", ms(t), laid.len());
    let t = Instant::now();
    std::hint::black_box(page_display(&body, &laid[0]));
    println!("page_display 1  {:8.2} ms", ms(t));

    let block = doc
        .body
        .iter()
        .position(|b| matches!(b, Block::Paragraph(_)))
        .ok_or("no paragraph")?;
    let mut ed = Editor::new(doc);
    let (mut a, mut l, mut p) = (vec![], vec![], vec![]);
    for _ in 0..30 {
        let t = Instant::now();
        ed.apply(Edit::InsertText {
            pos: Pos { block, offset: 0 },
            text: "a".into(),
        })
        .map_err(|e| format!("{e:?}"))?;
        a.push(ms(t));
        let t = Instant::now();
        let body = layout_body_again(&mut fonts, ed.document(), false, RevisionView::Final);
        l.push(ms(t));
        let t = Instant::now();
        std::hint::black_box(paginate_body(&body));
        p.push(ms(t));
    }
    for (name, mut v) in [("key apply", a), ("key layout", l), ("key paginate", p)] {
        v.sort_by(f64::total_cmp);
        println!("{name:15} {:8.2} ms (median of 30)", v[15]);
    }
    let pkg = open_package_bytes(bytes, &Limits::default())?;
    let t = Instant::now();
    let out = save_edited(&pkg, &ed).map_err(|e| format!("{e:?}"))?;
    println!("save            {:8.2} ms ({} bytes)", ms(t), out.len());
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    if let Some(l) = status.lines().find(|l| l.starts_with("VmHWM")) {
        println!("peak rss        {l}");
    }
    Ok(())
}
