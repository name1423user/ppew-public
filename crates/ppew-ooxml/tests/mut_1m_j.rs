//! SH-M5-1m-j: ミュータント検査（ppew-ooxml の pml・chart）で missed だった所を値で確かめる。
#![allow(clippy::disallowed_methods)]

mod common;

use std::io::{Cursor, Read, Write};

use ppew_core::edit::Change;
use ppew_core::model::{Fill, Presentation, ShapeKind, SourceRef, VerticalAnchor};
use ppew_core::package::{Limits, open_package, open_package_bytes};
use ppew_ooxml::{chart_part_changes, load_presentation};

/// 見本 `name` の部品を差し替えて読み込む。
fn load_patched(name: &str, changes: &[(&str, &str)]) -> Presentation {
    let src = std::fs::read(common::fixture(name)).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(src)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).unwrap();
        let part = f.name().unwrap().into_owned();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        if let Some((_, new)) = changes.iter().find(|(n, _)| *n == part) {
            data = new.as_bytes().to_vec();
        }
        out.start_file(part, opts).unwrap();
        out.write_all(&data).unwrap();
    }
    let bytes = out.finish().unwrap().into_inner();
    load_presentation(&open_package_bytes(bytes, &Limits::default()).unwrap()).unwrap()
}

fn part_text(name: &str, part: &str) -> String {
    let src = std::fs::read(common::fixture(name)).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(src)).unwrap();
    let mut s = String::new();
    archive
        .by_name(part)
        .unwrap()
        .read_to_string(&mut s)
        .unwrap();
    s
}

/// 表のセルの `anchor="b"` は下揃え。
#[test]
fn table_cell_anchor_bottom() {
    let xml = part_text("basic.pptx", "ppt/slides/slide4.xml").replacen(
        "<a:tcPr/>",
        r#"<a:tcPr anchor="b"/>"#,
        1,
    );
    let p = load_patched("basic.pptx", &[("ppt/slides/slide4.xml", &xml)]);
    let ShapeKind::Table(t) = &p.slides[3].shapes[0].kind else {
        panic!("表ではありません")
    };
    assert_eq!(t.rows[0].cells[0].text.anchor, VerticalAnchor::Bottom);
    assert_eq!(t.rows[0].cells[1].text.anchor, VerticalAnchor::Top);
}

/// スライドの使うレイアウトの番号は `layouts` の中の、そのスライドの関係先のレイアウトを指す。
#[test]
fn slide_layout_index_points_to_its_layout() {
    // マスターの sldLayoutIdLst を外し、スライドで初めて出会ったレイアウトを順に足させる
    let master = part_text("basic.pptx", "ppt/slideMasters/slideMaster1.xml");
    let (a, b) = (
        master.find("<p:sldLayoutIdLst>").unwrap(),
        master.find("</p:sldLayoutIdLst>").unwrap() + "</p:sldLayoutIdLst>".len(),
    );
    let master = format!("{}{}", &master[..a], &master[b..]);
    let p = load_patched(
        "basic.pptx",
        &[("ppt/slideMasters/slideMaster1.xml", &master)],
    );
    let layout = |i: usize| p.layouts[p.slides[i].layout.unwrap()].part.clone();
    // 1枚目は slideLayout1（最初に足すので 0 番）、2枚目は slideLayout7（1 番）
    assert_eq!(p.layouts.len(), 2);
    assert_eq!(p.slides[0].layout, Some(0));
    assert_eq!(layout(0), "/ppt/slideLayouts/slideLayout1.xml");
    assert_eq!(p.slides[1].layout, Some(1));
    assert_eq!(layout(1), "/ppt/slideLayouts/slideLayout7.xml");
    assert_eq!(layout(2), "/ppt/slideLayouts/slideLayout7.xml");
}

/// 背景の `bgRef` の 1001 以上は `bgFillStyleLst` の (idx - 1000) 番目。basic.pptx のテーマは
/// 1 番が単色、2 番が3色の、3 番が2色のグラデーション。
#[test]
fn background_ref_picks_bg_fill_style() {
    let bg = |idx: &str| {
        let xml = part_text("basic.pptx", "ppt/slides/slide1.xml").replacen(
            "<p:cSld><p:spTree>",
            &format!(
                r#"<p:cSld><p:bg><p:bgRef idx="{idx}"><a:schemeClr val="accent1"/></p:bgRef></p:bg><p:spTree>"#
            ),
            1,
        );
        load_patched("basic.pptx", &[("ppt/slides/slide1.xml", &xml)]).slides[0]
            .background
            .clone()
    };
    let stops = |f: Option<Fill>| match f {
        Some(Fill::LinearGradient { stops, .. }) => stops.iter().map(|s| s.0).collect::<Vec<u32>>(),
        other => panic!("{other:?}"),
    };
    assert!(matches!(bg("1001"), Some(Fill::Solid(_))));
    assert_eq!(stops(bg("1002")), vec![0, 40_000, 100_000]);
    assert_eq!(stops(bg("1003")), vec![0, 100_000]);
}

/// 複製したスライド（`source` が空）が前にあっても、グラフの値は元のスライドのグラフと比べる。
#[test]
fn chart_part_changes_prefers_original_slide() {
    let before = open_package(common::fixture("charts.pptx"), &Limits::default()).unwrap();
    let pres = load_presentation(&before).unwrap();
    let (si, i, part) = pres
        .slides
        .iter()
        .enumerate()
        .find_map(|(si, s)| {
            s.shapes
                .iter()
                .enumerate()
                .find_map(|(i, sh)| match &sh.kind {
                    ShapeKind::Chart(c) => Some((si, i, c.part.clone())),
                    _ => None,
                })
        })
        .unwrap();
    assert!(!pres.slides[si].source.part.is_empty());
    let set = |slide: &mut ppew_core::model::Slide, v: f64| {
        if let ShapeKind::Chart(c) = &mut slide.shapes[i].kind {
            c.chart.as_mut().unwrap().series[0].values[0] = Some(v);
        }
    };
    let changed = [Change::Chart { part: part.clone() }];

    // 複製だけ値を変える: 元のスライドのグラフは元のままなので、書く部品は無い
    let mut copy = pres.slides[si].clone();
    copy.source = SourceRef::default();
    set(&mut copy, 77.0);
    let mut p = pres.clone();
    p.slides.insert(0, copy);
    assert!(
        chart_part_changes(&before, &p, &changed)
            .unwrap()
            .is_empty()
    );

    // 元のスライドの値を変える: 前に複製があっても元の値を書く
    let mut p = pres.clone();
    set(&mut p.slides[si], 55.0);
    let mut copy = pres.slides[si].clone();
    copy.source = SourceRef::default();
    p.slides.insert(0, copy);
    let out = chart_part_changes(&before, &p, &changed).unwrap();
    let xml = String::from_utf8(out[part.as_str()].clone()).unwrap();
    assert!(xml.contains("<c:v>55</c:v>"), "{xml}");
}
