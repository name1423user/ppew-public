//! M4-T02: .ppt から開いた資料を .pptx として書き出す（D-012）。
//! 書き出し → 自分の読み込みで読み直し、スライド数・図形・文字・表（.ppt ではセルのグループ）が一致すること。
#![allow(clippy::disallowed_methods)]

mod common;

use ppew_core::model::{Presentation, Shape, ShapeKind, SourceRef};
use ppew_core::package::{Limits, open_package_bytes};
use ppew_ooxml::{
    load_ppt, load_presentation, save_presentation_new, save_presentation_new_to_vec,
};

/// 比べない欄（写し元・マスター由来の印）を消す。
fn normalize(shapes: &mut [Shape]) {
    for s in shapes {
        s.source = SourceRef::default();
        s.inherited = false;
        if let ShapeKind::Group { children, .. } = &mut s.kind {
            normalize(children);
        }
    }
}

fn shapes_of(p: &Presentation) -> Vec<Vec<Shape>> {
    p.slides
        .iter()
        .map(|s| {
            let mut v = s.shapes.clone();
            normalize(&mut v);
            v
        })
        .collect()
}

fn export(name: &str) -> (Presentation, Presentation, usize, Vec<u8>) {
    let src = load_ppt(&std::fs::read(common::fixture(name)).unwrap()).unwrap();
    let (bytes, omitted) = save_presentation_new_to_vec(&src).unwrap();
    let pkg = open_package_bytes(bytes.clone(), &Limits::default()).unwrap();
    let back = load_presentation(&pkg).unwrap();
    (src, back, omitted, bytes)
}

fn assert_same(name: &str) {
    let (src, back, omitted, _) = export(name);
    assert_eq!(omitted, 0, "{name}");
    assert_eq!(back.slide_size, src.slide_size, "{name}");
    assert_eq!(back.slides.len(), src.slides.len(), "{name}");
    for (i, (a, b)) in shapes_of(&src).iter().zip(shapes_of(&back)).enumerate() {
        assert_eq!(a.len(), b.len(), "{name} slide {i}");
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x, y, "{name} slide {i}");
        }
    }
    for (a, b) in src.slides.iter().zip(&back.slides) {
        assert_eq!(a.background, b.background, "{name}");
        assert_eq!(a.hidden, b.hidden, "{name}");
    }
}

#[test]
fn ppt_export_basic() {
    assert_same("basic.ppt");
}

#[test]
fn ppt_export_fidelity() {
    assert_same("fidelity.ppt");
}

#[test]
fn ppt_export_50slides() {
    assert_same("50slides.ppt");
}

#[test]
fn ppt_export_charts() {
    assert_same("charts.ppt");
}

/// 中身を本当に比べていること（図形・画像・文字のある見本）。
#[test]
fn ppt_export_has_content() {
    let (_, back, _, bytes) = export("fidelity.ppt");
    let n: usize = back.slides.iter().map(|s| s.shapes.len()).sum();
    assert!(n > 0);
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    assert!(pkg.part_names().any(|p| p.starts_with("/ppt/media/")));
}

/// 読めたグラフは新しいグラフとして書き、読めなかったグラフだけ省いて数を返す（M5-T03）。
/// ファイルへの保存は差し替えで行う。
#[test]
fn export_writes_charts_and_file() {
    let pkg = open_package_bytes(
        std::fs::read(common::fixture("charts.pptx")).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    let src = load_presentation(&pkg).unwrap();
    fn charts(s: &[Shape], out: &mut Vec<Option<ppew_core::model::Chart>>) {
        for s in s {
            match &s.kind {
                ShapeKind::Chart(c) => out.push(c.chart.clone()),
                ShapeKind::Group { children, .. } => charts(children, out),
                _ => {}
            }
        }
    }
    let mut want = Vec::new();
    src.slides.iter().for_each(|s| charts(&s.shapes, &mut want));
    assert!(!want.is_empty());
    let unreadable = want
        .iter()
        .filter(|c| {
            c.as_ref()
                .is_none_or(|c| matches!(c.kind, ppew_core::model::ChartKind::Unsupported(_)))
        })
        .count();
    let dir = std::env::temp_dir().join(format!("ppew-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("out.pptx");
    assert_eq!(
        save_presentation_new(&src, &path, ppew_core::fsio::Existing::Own).unwrap(),
        unreadable
    );
    let back = load_presentation(
        &open_package_bytes(std::fs::read(&path).unwrap(), &Limits::default()).unwrap(),
    )
    .unwrap();
    assert_eq!(back.slides.len(), src.slides.len());
    let mut got = Vec::new();
    back.slides.iter().for_each(|s| charts(&s.shapes, &mut got));
    want.retain(|c| {
        c.as_ref()
            .is_some_and(|c| !matches!(c.kind, ppew_core::model::ChartKind::Unsupported(_)))
    });
    assert_eq!(got, want);
    std::fs::remove_dir_all(&dir).unwrap();
}
