//! 壊れた・危ない .pptx を資料モデルにするときに落ちず、外にも出ないこと（AC-024, 025, 027, 028）。
#![allow(clippy::disallowed_methods)]

mod common;

use std::io::{Cursor, Read, Write};

use ppew_core::model::{Color, Emu, Line, Presentation, ShapeKind, VerticalAnchor};
use ppew_core::package::{Limits, OpenError, open_package_bytes};
use ppew_ooxml::{LoadError, load_presentation};

/// basic.pptx の部品を差し替えた（`None` は削除）zip を作る。
fn patched(changes: &[(&str, Option<&str>)]) -> Vec<u8> {
    let src = std::fs::read(common::fixture("basic.pptx")).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(src)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).unwrap();
        let name = f.name().unwrap().into_owned();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        match changes.iter().find(|(n, _)| *n == name) {
            Some((_, None)) => continue,
            Some((_, Some(new))) => data = new.as_bytes().to_vec(),
            None => {}
        }
        out.start_file(name, opts).unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn load(changes: &[(&str, Option<&str>)]) -> Result<Presentation, LoadError> {
    let pkg = open_package_bytes(patched(changes), &Limits::default()).unwrap();
    load_presentation(&pkg)
}

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006""#;

fn slide(tree: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><p:sld {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{tree}</p:spTree></p:cSld></p:sld>"#
    )
}

fn pic(id: &str, attr: &str) -> String {
    format!(
        r#"<p:pic><p:nvPicPr><p:cNvPr id="{id}" name="p"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip {attr}/></p:blipFill><p:spPr><a:xfrm><a:off x="1" y="2"/><a:ext cx="3" cy="4"/></a:xfrm></p:spPr></p:pic>"#
    )
}

/// M3-T06: セルの余白・縦の配置・罫線は a:tcPr から読む（a:noFill は線なし）。
#[test]
fn table_cell_props_are_read() {
    let src = std::fs::read(common::fixture("basic.pptx")).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(src)).unwrap();
    let mut xml = String::new();
    archive
        .by_name("ppt/slides/slide4.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let tc_pr = r#"<a:tcPr marL="1" marR="2" marT="3" marB="4" anchor="ctr"><a:lnL w="25400"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:lnL><a:lnR><a:noFill/></a:lnR></a:tcPr>"#;
    let xml = xml.replacen("<a:tcPr/>", tc_pr, 1);
    let p = load(&[("ppt/slides/slide4.xml", Some(&xml))]).unwrap();
    let ShapeKind::Table(t) = &p.slides[3].shapes[0].kind else {
        panic!("表ではありません")
    };
    let cell = &t.rows[0].cells[0];
    assert_eq!(cell.text.insets, [Emu(1), Emu(3), Emu(2), Emu(4)]);
    assert_eq!(cell.text.anchor, VerticalAnchor::Middle);
    assert_eq!(
        cell.borders[0],
        Some(Line {
            dash: Default::default(),
            color: Color::rgb(255, 0, 0),
            width: Emu(25_400)
        })
    );
    assert_eq!(cell.borders[2], None);
    // 表の様式があるので、指定の無い辺に黒線は足さない
    assert!(t.style.is_some());
    assert_eq!(cell.borders[1], None);
}

#[test]
fn outside_and_external_targets_are_not_followed() {
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../../../../etc/passwd"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="https://example.invalid/a.png" TargetMode="External"/><Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="C:\x.png"/></Relationships>"#;
    let s = slide(
        &[
            pic("2", r#"r:embed="rId2""#),
            pic("3", r#"r:link="rId3""#),
            pic("4", r#"r:embed="rId3""#),
            pic("5", r#"r:embed="rId4""#),
        ]
        .concat(),
    );
    let p = load(&[
        ("ppt/slides/slide1.xml", Some(&s)),
        ("ppt/slides/_rels/slide1.xml.rels", Some(rels)),
    ])
    .unwrap();
    let shapes = &p.slides[0].shapes;
    assert_eq!(shapes.len(), 4);
    for s in shapes {
        assert!(matches!(s.kind, ShapeKind::Unsupported { fallback: None }));
    }
}

#[test]
fn alternate_content_uses_fallback() {
    let sp = |id: &str| {
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/></p:sp>"#
        )
    };
    let s = slide(&format!(
        r#"<mc:AlternateContent><mc:Choice Requires="p14">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>"#,
        sp("7"),
        sp("8")
    ));
    let p = load(&[("ppt/slides/slide1.xml", Some(&s))]).unwrap();
    let shapes = &p.slides[0].shapes;
    assert_eq!(shapes.len(), 1);
    assert_eq!(shapes[0].id, 8);
    assert_eq!(shapes[0].source.path, vec![0, 0, 2, 1, 0]);
}

#[test]
fn broken_parts_are_errors_not_panics() {
    let cases: Vec<(&str, Option<String>)> = vec![
        ("ppt/slides/slide1.xml", Some("<p:sld><p:cSld>".into())),
        ("ppt/slides/slide1.xml", Some("not xml at all".into())),
        ("ppt/slides/slide1.xml", Some(String::new())),
        (
            "ppt/slides/slide1.xml",
            Some(r#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY a "aaaa">]><x>&a;</x>"#.into()),
        ),
        (
            "ppt/slides/slide1.xml",
            Some(slide(&"<p:grpSp>".repeat(300))),
        ),
        ("ppt/slides/slide1.xml", None),
        ("ppt/presentation.xml", None),
        ("ppt/theme/theme1.xml", None),
        ("ppt/slides/_rels/slide1.xml.rels", None),
        ("_rels/.rels", None),
    ];
    for (name, data) in &cases {
        let r = load(&[(name, data.as_deref())]);
        assert!(r.is_err(), "{name} が壊れていても読めてしまいました");
    }
    let dtd = slide("").replace("<?xml version=\"1.0\"?>", "<!DOCTYPE p:sld>");
    assert!(matches!(
        load(&[("ppt/slides/slide1.xml", Some(&dtd))]),
        Err(LoadError::Open(OpenError::DtdForbidden))
    ));
}

#[test]
fn odd_values_do_not_panic() {
    let sp = r#"<p:sp><p:nvSpPr><p:cNvPr id="-5" name="s"/><p:cNvSpPr/><p:nvPr><p:ph type="title" idx="99999999999999999999"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm rot="99999999999"><a:off x="9223372036854775807" y="-9223372036854775808"/><a:ext cx="abc" cy="1"/></a:xfrm><a:custGeom><a:pathLst><a:path w="1" h="0"><a:moveTo><a:pt x="9223372036854775807" y="1"/></a:moveTo><a:quadBezTo><a:pt x="-9223372036854775808" y="0"/><a:pt x="9223372036854775807" y="0"/></a:quadBezTo><a:lnTo/><a:close/></a:path></a:pathLst></a:custGeom><a:solidFill><a:srgbClr val="ZZ"/></a:solidFill></p:spPr><p:style><a:fillRef idx="-9223372036854775808"/><a:lnRef idx="0"/></p:style><p:txBody><a:bodyPr lIns="x"/><a:p><a:pPr lvl="200"><a:lnSpc><a:spcPts val="9223372036854775807"/></a:lnSpc><a:spcBef><a:spcPct val="9223372036854775807"/></a:spcBef></a:pPr><a:r><a:rPr sz="-1"/><a:t>x</a:t></a:r></a:p></p:txBody></p:sp>"#;
    let p = load(&[("ppt/slides/slide1.xml", Some(&slide(sp)))]).unwrap();
    assert_eq!(p.slides[0].shapes.len(), 1);
}
