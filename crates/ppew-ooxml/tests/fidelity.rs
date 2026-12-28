//! M2-T01: 表示の再現度（影・グラデーション・切り抜き・形・弧・SmartArt・無いフォント）。
//! 見本は `scripts/make_fixtures.py` の `fidelity()` が作る。
#![allow(clippy::disallowed_methods)]

mod common;

use ppew_core::display_list::DisplayItem;
use ppew_core::edit::{History, new_slide_from_layout_op};
use ppew_core::layout::{FontSystem, layout_slide};
use ppew_core::model::{
    Emu, Fill, Geometry, LoadWarning, LoadWarningKind, PathCommand, Presentation, Shape, ShapeKind,
};
use ppew_core::package::{Limits, Package, open_package, open_package_bytes};
use ppew_ooxml::{load_presentation, save_presentation_to_vec, save_unchanged_to_vec};

fn load() -> Presentation {
    let pkg = open_package(common::fixture("fidelity.pptx"), &Limits::default()).unwrap();
    load_presentation(&pkg).unwrap()
}

fn geom(s: &Shape) -> &Geometry {
    match &s.kind {
        ShapeKind::Geometry(g) => g,
        k => panic!("図形ではありません: {k:?}"),
    }
}

#[test]
fn fidelity_shadow_gradient_crop_presets() {
    let p = load();
    let shapes = &p.slides[0].shapes;

    // 影: dist 3pt・右下45度・ぼかし 4pt・不透明度40%
    let sh = geom(&shapes[0]).shadow.unwrap();
    assert_eq!((sh.offset_x, sh.offset_y), (Emu(26_941), Emu(26_941)));
    assert_eq!(sh.blur, Emu(50_800));
    assert_eq!(sh.color.a, 102);
    // 自分の指定が無い図形は、テーマの効果の様式（effectRef idx=2: 真下に dist 23000）
    let theme = geom(&shapes[3]).shadow.unwrap();
    assert_eq!((theme.offset_x, theme.offset_y), (Emu(0), Emu(23_000)));

    assert!(matches!(
        &geom(&shapes[1]).fill,
        Some(Fill::LinearGradient { stops, angle: 16_200_000 }) if stops.len() == 2
    ));

    let ShapeKind::Picture(pic) = &shapes[2].kind else {
        panic!("画像ではありません");
    };
    assert_eq!(pic.crop, [10_000, 0, 10_000, 0]);

    assert_eq!(geom(&shapes[3]).preset.as_deref(), Some("chevron"));
    assert_eq!(geom(&shapes[4]).preset.as_deref(), Some("rightArrow"));
    assert_eq!(geom(&shapes[5]).preset.as_deref(), Some("bentConnector3"));

    // 弧（arcTo）はベジェになり、終点は右下（半円）
    let arc = &geom(&shapes[6]).custom_path;
    let curves: Vec<_> = arc
        .iter()
        .filter_map(|c| match c {
            PathCommand::CubicTo(.., x, y) => Some((x.0, y.0)),
            _ => None,
        })
        .collect();
    assert_eq!(curves.len(), 2);
    assert_eq!(curves[1], (1_828_800, 914_400));
}

#[test]
fn fidelity_missing_font_is_reported_and_kept() {
    let p = load();
    assert!(p.fonts_used.iter().any(|f| f == "Forma Missing Font"));
    let mut fonts = FontSystem::bundled_only();
    layout_slide(&p.slides[0], p.slide_size, &mut fonts);
    assert_eq!(
        fonts
            .substitutions()
            .get("Forma Missing Font")
            .map(String::as_str),
        Some("Noto Sans JP")
    );
    assert_eq!(
        fonts
            .substitutions()
            .get("Forma Missing EA")
            .map(String::as_str),
        Some("Noto Sans JP")
    );
    // 資料モデルの名前は元のまま（保存は触っていない部品をそのまま書き戻す）
    let text = geom(&p.slides[0].shapes[7]).text.as_ref().unwrap();
    assert_eq!(
        text.paragraphs[0].runs[0].props.latin_font,
        "Forma Missing Font"
    );
}

/// AC-019: 無いフォントを代わりで表示したあと何も変えずに保存しても、XML の typeface は元の名前のまま。
#[test]
fn fidelity_missing_font_name_survives_save() {
    let pkg = open_package(common::fixture("fidelity.pptx"), &Limits::default()).unwrap();
    let pres = load_presentation(&pkg).unwrap();
    let mut fonts = FontSystem::bundled_only();
    layout_slide(&pres.slides[0], pres.slide_size, &mut fonts);
    assert!(!fonts.substitutions().is_empty());
    let saved = save_unchanged_to_vec(&pkg).unwrap();
    let again = open_package_bytes(saved, &Limits::default()).unwrap();
    let xml = String::from_utf8(again.read_part("/ppt/slides/slide1.xml").unwrap()).unwrap();
    assert!(xml.contains(r#"<a:latin typeface="Forma Missing Font"/>"#));
    assert!(xml.contains(r#"<a:ea typeface="Forma Missing EA"/>"#));
    assert!(!xml.contains("Noto Sans JP"));
}

#[test]
fn fidelity_smartart_uses_drawn_shapes() {
    let p = load();
    let frame = &p.slides[1].shapes[0];
    let ShapeKind::Diagram { children } = &frame.kind else {
        panic!(
            "SmartArt が描画済みの図形になっていません: {:?}",
            frame.kind
        );
    };
    assert_eq!(children.len(), 3);
    assert_eq!(children[1].transform.rect.x, Emu(1_600_000));
    assert_eq!(geom(&children[0]).preset.as_deref(), Some("chevron"));
    assert_eq!(children[0].source.part, "/ppt/diagrams/drawing1.xml");

    let list = layout_slide(&p.slides[1], p.slide_size, &mut FontSystem::bundled_only());
    let texts: Vec<&str> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts.concat(), "手順1手順2手順3");
}

type Edit = (&'static str, fn(&str) -> String);

/// 見本の部品を書き換える（無い部品は空の文字列から作って足す）。
fn patch_zip(src: &[u8], edits: &[Edit]) -> Vec<u8> {
    use std::io::{Cursor, Read, Write};
    let mut zin = zip::ZipArchive::new(Cursor::new(src)).unwrap();
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut done = Vec::new();
    for i in 0..zin.len() {
        let mut file = zin.by_index(i).unwrap();
        let n = file.name().unwrap().into_owned();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        if let Some((name, f)) = edits.iter().find(|(name, _)| *name == n) {
            data = f(std::str::from_utf8(&data).unwrap()).into_bytes();
            done.push(*name);
        }
        zout.start_file(n, zip::write::SimpleFileOptions::default())
            .unwrap();
        zout.write_all(&data).unwrap();
    }
    for (name, f) in edits.iter().filter(|(name, _)| !done.contains(name)) {
        zout.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zout.write_all(f("").as_bytes()).unwrap();
    }
    zout.finish().unwrap().into_inner()
}

fn open_patched(edits: &[Edit]) -> Package {
    let src = std::fs::read(common::fixture("fidelity.pptx")).unwrap();
    open_package_bytes(patch_zip(&src, edits), &Limits::default()).unwrap()
}

fn half(s: &str) -> String {
    s[..s.len() / 2].to_owned()
}

const BROKEN_DIAGRAM: LoadWarning = LoadWarning {
    kind: LoadWarningKind::BrokenDiagram,
    slide: Some(1),
};

/// SH-M5-5s18: SmartArt のデータ・描画の部品か描画の関係が壊れていたら、未対応の枠で開いて警告を1件積む
/// （資料は開く）。触らずに保存すれば元の部品のまま。
#[test]
fn fidelity_smartart_broken_drawing_warns() {
    let rels: fn(&str) -> String = |_| "<Relationships".to_owned();
    for edit in [
        ("ppt/diagrams/drawing1.xml", half as fn(&str) -> String),
        ("ppt/diagrams/data1.xml", half),
        ("ppt/diagrams/_rels/drawing1.xml.rels", rels),
    ] {
        let pkg = open_patched(&[edit]);
        let p = load_presentation(&pkg).unwrap();
        assert!(
            matches!(p.slides[1].shapes[0].kind, ShapeKind::Unsupported { .. }),
            "{}",
            edit.0
        );
        assert_eq!(p.warnings, vec![BROKEN_DIAGRAM], "{}", edit.0);
        let saved = save_presentation_to_vec(&pkg, &p, &p);
        let saved = open_package_bytes(saved.expect(edit.0), &Limits::default()).unwrap();
        // 壊れた関係の部品は辿らず、そのまま残す（5s28）
        for part in [
            "/ppt/slides/slide2.xml",
            "/ppt/diagrams/data1.xml",
            "/ppt/diagrams/drawing1.xml",
            "/ppt/diagrams/_rels/drawing1.xml.rels",
        ] {
            assert_eq!(
                saved.read_part(part).ok(),
                pkg.read_part(part).ok(),
                "{part}"
            );
        }
    }
}

/// 同じスライドに壊れた SmartArt が2つあっても警告は1件。
#[test]
fn fidelity_smartart_broken_twice_warns_once() {
    let twice: fn(&str) -> String = |s| {
        let start = s.find("<p:graphicFrame>").unwrap();
        let end = s.find("</p:graphicFrame>").unwrap() + "</p:graphicFrame>".len();
        let frame = &s[start..end];
        s.replace(frame, &format!("{frame}{frame}"))
    };
    let pkg = open_patched(&[
        ("ppt/slides/slide2.xml", twice),
        ("ppt/diagrams/drawing1.xml", half),
    ]);
    let p = load_presentation(&pkg).unwrap();
    assert_eq!(p.slides[1].shapes.len(), 2);
    assert_eq!(p.warnings, vec![BROKEN_DIAGRAM]);
}

/// 描画（dataModelExt）を持たない普通の SmartArt は、警告なしで未対応の枠になる。
#[test]
fn fidelity_smartart_without_drawing_is_silent() {
    let pkg = open_patched(&[("ppt/diagrams/data1.xml", |s| {
        s.replace("dsp:dataModelExt", "dsp:otherExt")
    })]);
    let p = load_presentation(&pkg).unwrap();
    assert!(matches!(
        p.slides[1].shapes[0].kind,
        ShapeKind::Unsupported { .. }
    ));
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    assert!(load().warnings.is_empty());
}

/// SH-M5-5s28: sldIdLst に同じ r:id の項目が2つあると、読み込みは2つ目を飛ばして警告し、並べ替えの保存でも
/// 元の2つ目の項目を消さない。
#[test]
fn fidelity_duplicate_slide_entry_survives_reorder() {
    let dup: fn(&str) -> String = |s| {
        s.replace(
            r#"<p:sldId id="257" r:id="rId8"/>"#,
            r#"<p:sldId id="257" r:id="rId8"/><p:sldId id="258" r:id="rId8"/>"#,
        )
    };
    let pkg = open_patched(&[("ppt/presentation.xml", dup)]);
    let p = load_presentation(&pkg).unwrap();
    assert_eq!(p.slides.len(), 2);
    assert!(
        p.warnings
            .iter()
            .any(|w| w.kind == LoadWarningKind::DuplicateSlide)
    );
    let mut moved = p.clone();
    moved.slides.reverse();
    let saved = save_presentation_to_vec(&pkg, &p, &moved).unwrap();
    let saved = open_package_bytes(saved, &Limits::default()).unwrap();
    let xml =
        String::from_utf8(saved.read_part("/ppt/presentation.xml").unwrap().to_vec()).unwrap();
    assert_eq!(xml.matches(r#"r:id="rId8""#).count(), 2, "{xml}");
}

/// レイアウトに同じ種類と番号の枠が2つあっても（LibreOffice の資料にある）、保存して開き直して重ならない。
#[test]
fn twin_placeholders_keep_their_positions_after_save() {
    // 本文の枠を写して、位置だけ変えた2つ目を足す
    let twin: Edit = ("ppt/slideLayouts/slideLayout2.xml", |s| {
        let end = s.find("</p:sp>").unwrap() + "</p:sp>".len();
        let start = end + s[end..].find("<p:sp>").unwrap();
        let stop = start + s[start..].find("</p:sp>").unwrap() + "</p:sp>".len();
        let second = s[start..stop].replace(
            "<p:spPr/>",
            "<p:spPr><a:xfrm><a:off x=\"100000\" y=\"200000\"/><a:ext cx=\"300000\" cy=\"400000\"/></a:xfrm></p:spPr>",
        );
        format!("{}{second}{}", &s[..stop], &s[stop..])
    });
    let src = std::fs::read(common::fixture("basic.pptx")).unwrap();
    let pkg = open_package_bytes(patch_zip(&src, &[twin]), &Limits::default()).unwrap();
    let base = load_presentation(&pkg).unwrap();
    let layout = base
        .layouts
        .iter()
        .position(|l| l.placeholders.len() > 2 && l.placeholders[1].idx == l.placeholders[2].idx)
        .unwrap();
    let mut pres = base.clone();
    let op = new_slide_from_layout_op(&pres, layout, 0).unwrap();
    History::new().apply(&mut pres, op).unwrap();
    let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    let back = load_presentation(&open_package_bytes(bytes, &Limits::default()).unwrap()).unwrap();
    let rects = |p: &Presentation| -> Vec<_> {
        let own = p.slides[0].shapes.iter().filter(|s| !s.inherited);
        own.map(|s| s.transform.rect).collect()
    };
    assert_eq!(rects(&back), rects(&pres));
}

/// テーマの様式の画像（背景の `bgRef`）は、テーマ部品の関係で引く（使う側の部品の rId ではない）。
#[test]
fn theme_background_picture_is_read_from_the_theme() {
    let src = std::fs::read(common::fixture("basic.pptx")).unwrap();
    let theme: Edit = ("ppt/theme/theme1.xml", |s| {
        let at = s.find("<a:bgFillStyleLst>").unwrap() + "<a:bgFillStyleLst>".len();
        let blip = "<a:blipFill><a:blip xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:embed=\"rId1\"/><a:stretch/></a:blipFill>";
        format!("{}{blip}{}", &s[..at], &s[at..])
    });
    let rels: Edit = ("ppt/theme/_rels/theme1.xml.rels", |_| {
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/themebg.png\"/></Relationships>".to_owned()
    });
    let image: Edit = ("ppt/media/themebg.png", |_| "THEME".to_owned());
    let bytes = patch_zip(&src, &[theme, rels, image]);
    let pres = load_presentation(&open_package_bytes(bytes, &Limits::default()).unwrap()).unwrap();
    let Some(Fill::Image(i)) = &pres.slides[0].background else {
        panic!("背景が画像ではありません: {:?}", pres.slides[0].background);
    };
    assert_eq!(&i.data[..], b"THEME");
}

#[test]
fn slide_number_field_shows_the_current_position() {
    let src = std::fs::read(common::fixture("basic.pptx")).unwrap();
    let edit: Edit = ("ppt/slides/slide1.xml", |s| {
        let at = s.find("<a:r>").unwrap();
        let field = "<a:fld id=\"{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}\" type=\"slidenum\"><a:t>9</a:t></a:fld>";
        format!("{}{field}{}", &s[..at], &s[at..])
    });
    let bytes = patch_zip(&src, &[edit]);
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let pres = load_presentation(&pkg).unwrap();
    let text = |slide: &ppew_core::model::Slide| {
        format!("{:?}", slide.shapes).matches("text: \"1\"").count()
    };
    assert_eq!(text(&pres.slides[0]), 0);
    assert_eq!(text(&pres.shown_slide(0).unwrap()), 1);
    // 保存ではファイルの欄を書き換えない。
    let saved = save_presentation_to_vec(&pkg, &pres, &pres).unwrap();
    let again = open_package_bytes(saved, &Limits::default()).unwrap();
    assert_eq!(load_presentation(&again).unwrap().slides, pres.slides);
}

#[test]
fn formatting_half_of_a_field_still_saves_it() {
    let src = std::fs::read(common::fixture("basic.pptx")).unwrap();
    let edit: Edit = ("ppt/slides/slide1.xml", |s| {
        let at = s.find("<a:r>").unwrap();
        let field = "<a:fld id=\"{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}\" type=\"datetime1\"><a:t>2026/1/2</a:t></a:fld>";
        format!("{}{field}{}", &s[..at], &s[at..])
    });
    let bytes = patch_zip(&src, &[edit]);
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let base = load_presentation(&pkg).unwrap();
    let mut pres = base.clone();
    'outer: for shape in &mut pres.slides[0].shapes {
        let ppew_core::model::ShapeKind::Geometry(g) = &mut shape.kind else {
            continue;
        };
        for p in g.text.iter_mut().flat_map(|t| &mut t.paragraphs) {
            if let Some(i) = p.runs.iter().position(|r| r.text == "2026/1/2") {
                let mut tail = p.runs[i].clone();
                p.runs[i].text = "2026".into();
                tail.text = "/1/2".into();
                tail.props.bold = !tail.props.bold;
                p.runs.insert(i + 1, tail);
                break 'outer;
            }
        }
    }
    assert_ne!(pres, base);
    let saved = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
    let again = open_package_bytes(saved, &Limits::default()).unwrap();
    let shapes = format!("{:?}", load_presentation(&again).unwrap().slides[0].shapes);
    assert_eq!(shapes.matches("2026/1/2").count(), 1, "{shapes}");
}

/// 色の停止点の無い `a:gradFill` は様式の塗りを使う（向きは図形側）。太さの無い `a:ln` は様式の太さ。
#[test]
fn empty_gradient_and_widthless_line_fall_back_to_shape_style() {
    let pkg = open_patched(&[("ppt/slides/slide1.xml", |s| {
        s.replacen(
            r#"<a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill>"#,
            r#"<a:gradFill><a:lin ang="2700000"/></a:gradFill><a:ln><a:solidFill><a:srgbClr val="102030"/></a:solidFill></a:ln>"#,
            1,
        )
    })]);
    let p = load_presentation(&pkg).unwrap();
    let g = geom(&p.slides[0].shapes[0]);
    assert!(matches!(
        &g.fill,
        Some(Fill::LinearGradient { stops, angle: 2_700_000 }) if stops.len() > 1
    ));
    let line = g.line.as_ref().unwrap();
    assert_eq!((line.width, line.color.r), (Emu(9_525), 0x10));
}

/// 淡色スタイル2の表は、見出し行がテーマの色で、本文は塗らない。
#[test]
fn light_style_2_table_has_accent_header_and_clear_body() {
    let pkg = open_patched(&[("ppt/slides/slide1.xml", |s| {
        let cell = "<a:tc><a:txBody><a:bodyPr/><a:p/></a:txBody><a:tcPr/></a:tc>";
        let row = format!(r#"<a:tr h="370840">{cell}</a:tr>"#);
        let table = format!(
            r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="90" name="t"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="741680"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr firstRow="1" bandRow="1"><a:tableStyleId>{{69012ECD-51FC-41F1-AA8D-1B2483CD663E}}</a:tableStyleId></a:tblPr><a:tblGrid><a:gridCol w="914400"/></a:tblGrid>{row}{row}</a:tbl></a:graphicData></a:graphic></p:graphicFrame></p:spTree>"#
        );
        s.replace("</p:spTree>", &table)
    })]);
    let p = load_presentation(&pkg).unwrap();
    let t = p.slides[0]
        .shapes
        .iter()
        .find_map(|s| match &s.kind {
            ShapeKind::Table(t) => Some(t),
            _ => None,
        })
        .unwrap();
    let style = t.style.expect("様式");
    assert_eq!((style.accent.a, style.band.a, style.base.a), (255, 0, 0));
    assert!(t.rows[1].cells[0].borders.iter().all(Option::is_none));
}
