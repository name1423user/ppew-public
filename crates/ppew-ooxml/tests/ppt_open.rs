//! M2-T05: .ppt を開く（AC-004）。
//! `PPEW_FIXTURES=~/ppew-fixtures cargo test -p ppew-ooxml ppt_open`
//!
//! 自作の .ppt（`tests/fixtures/*.ppt`）は、自作の .pptx を LibreOffice で変換したもの:
//! `soffice --headless --convert-to ppt --outdir tests/fixtures tests/fixtures/{basic,fidelity,50slides,charts}.pptx`
#![allow(clippy::disallowed_methods)]

mod common;

use std::path::PathBuf;

use ppew_core::layout::{FontSystem, layout_slide};
use ppew_core::model::{Color, Emu, Fill, Presentation, Shape, ShapeKind};
use ppew_ooxml::{LoadError, load_ppt};

fn load(name: &str) -> Presentation {
    load_ppt(&std::fs::read(common::fixture(name)).unwrap()).unwrap()
}

fn text(shape: &Shape) -> String {
    let ShapeKind::Geometry(g) = &shape.kind else {
        return String::new();
    };
    g.text
        .iter()
        .flat_map(|t| &t.paragraphs)
        .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// 既存の layout で全スライドを描画命令にできること（表示が同じ道を通る）。
fn lays_out(p: &Presentation) {
    let mut fonts = FontSystem::bundled_only();
    for s in &p.slides {
        let list = layout_slide(s, p.slide_size, &mut fonts);
        assert!(!list.items.is_empty());
    }
}

#[test]
fn ppt_open_basic() {
    let p = load("basic.ppt");
    assert_eq!(p.slide_size, (Emu(9_144_000), Emu(6_858_000)));
    assert_eq!(p.slides.len(), 5);
    // .ppt はレイアウトを読まない（M3-T08 のレイアウトから追加は .pptx だけ）
    assert!(p.layouts.is_empty() && p.slides.iter().all(|s| s.layout.is_none()));
    assert!(p.fonts_used.iter().any(|f| f == "Calibri"));

    let title = &p.slides[0].shapes[0];
    assert_eq!(text(title), "Forma 見本");
    assert_eq!(title.transform.rect.x, Emu(685_800));
    assert_eq!(title.transform.rect.width, Emu(7_772_400));

    // 書式（office_oxide の文字）: 2段落目は太字・赤・24pt
    let ShapeKind::Geometry(g) = &p.slides[1].shapes[0].kind else {
        panic!("図形ではありません")
    };
    let run = &g.text.as_ref().unwrap().paragraphs[1].runs[0];
    assert!(run.props.bold);
    assert_eq!(run.props.size, 2400);
    assert_eq!(run.props.color, Color::rgb(192, 0, 0));

    // 図形の塗りと画像
    let shapes = &p.slides[2].shapes;
    let ShapeKind::Geometry(rect) = &shapes[0].kind else {
        panic!()
    };
    assert_eq!(rect.fill, Some(Fill::Solid(Color::rgb(0x2F, 0x6F, 0xBF))));
    assert!(
        shapes.iter().any(
            |s| matches!(&s.kind, ShapeKind::Picture(p) if p.image.data.starts_with(b"\x89PNG"))
        )
    );

    // 表は .ppt では図形のグループ（セルの文字が位置つきで出る）
    let ShapeKind::Group { children, .. } = &p.slides[3].shapes[0].kind else {
        panic!("表がグループになっていません")
    };
    let cells: Vec<String> = children
        .iter()
        .map(text)
        .filter(|t| !t.is_empty())
        .collect();
    assert_eq!(cells.first().map(String::as_str), Some("R1C1"));
    assert_eq!(cells.len(), 9);
    lays_out(&p);
}

#[test]
fn ppt_open_own_fixtures() {
    for (name, slides) in [("fidelity.ppt", 2), ("50slides.ppt", 50), ("charts.ppt", 4)] {
        let p = load(name);
        assert_eq!(p.slides.len(), slides, "{name}");
        assert!(p.slides.iter().all(|s| !s.shapes.is_empty()), "{name}");
        lays_out(&p);
    }
    let p = load("fidelity.ppt");
    assert!(p.fonts_used.iter().any(|f| f == "Forma Missing Font"));
}

/// 壊れた .ppt（途中で切れた・バイトが化けた）でも落ちず、`Result` で返る（AC-028）。
#[test]
fn ppt_open_damaged() {
    let bytes = std::fs::read(common::fixture("basic.ppt")).unwrap();
    for n in (0..bytes.len()).step_by(4093) {
        let _ = load_ppt(&bytes[..n]);
    }
    let mut seed = 0x2545_F491_u32;
    for _ in 0..200 {
        let mut b = bytes.clone();
        for _ in 0..16 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let i = seed as usize % b.len();
            b[i] = (seed >> 24) as u8;
        }
        let _ = load_ppt(&b);
    }
    // .pptx を .ppt として開くと理由つきの失敗
    let pptx = std::fs::read(common::fixture("basic.pptx")).unwrap();
    let e = load_ppt(&pptx).unwrap_err();
    assert!(matches!(e, LoadError::Legacy(_)));
    assert!(e.to_string().contains("開けません"));
}

/// `PPEW_FIXTURES` の .ppt（人からもらった見本）。無ければ skip。
#[test]
fn ppt_open_external() {
    let Some(dir) = std::env::var_os("PPEW_FIXTURES") else {
        println!("skip ppt_open_external: PPEW_FIXTURES が設定されていません");
        return;
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("PPEW_FIXTURES を読めません")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ppt"))
        })
        .collect();
    files.sort();
    if files.is_empty() {
        println!("skip ppt_open_external: PPEW_FIXTURES に .ppt がありません");
    }
    for f in files {
        // 資料の中身はログに出さない（ファイル名と枚数だけ）
        let p = load_ppt(&std::fs::read(&f).unwrap())
            .unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        assert!(!p.slides.is_empty(), "{}", f.display());
        println!("{}: {} 枚", f.display(), p.slides.len());
        lays_out(&p);
    }
}
