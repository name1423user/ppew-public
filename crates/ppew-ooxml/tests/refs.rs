//! M2-T07: マクロ（AC-026）と外部参照（AC-027）の扱い。
//! `cargo test -p ppew-ooxml -- macro_preserved external_refs`
//!
//! 見本は自作の basic.pptx を元に、テストの中で vbaProject 部品・外部の画像・外部のリンクを足して作る。
#![allow(clippy::disallowed_methods)]

mod common;

use std::io::{Cursor, Read, Write};

use ppew_core::model::{Shape, ShapeKind};
use ppew_core::package::{Limits, Package, open_package_bytes};
use ppew_ooxml::{PartChanges, load_presentation, save_unchanged_to_vec, save_with_changes_to_vec};
use zip::ZipArchive;
use zip::write::{SimpleFileOptions, ZipWriter};

const VBA: &str = "ppt/vbaProject.bin";
/// 中身は解釈しないので、CFB の署名の後に適当なバイトを置いたもので足りる。
const VBA_BYTES: &[u8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1 not a real macro, never executed";
const URL_IMAGE: &str = "http://example.invalid/tracker.png";
const URL_LINK: &str = "https://example.invalid/page";
const URL_SHAPE_LINK: &str = "mailto:someone@example.invalid";

/// basic.pptx の部品を `edit(name, bytes)` で書き換え、`extra` を足した zip を作る。
fn build(edit: impl Fn(&str, Vec<u8>) -> Vec<u8>, extra: &[(&str, &[u8])]) -> Vec<u8> {
    let src = std::fs::read(common::fixture("basic.pptx")).unwrap();
    let mut zin = ZipArchive::new(Cursor::new(src)).unwrap();
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).unwrap();
        let name = f.name().unwrap().into_owned();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        out.start_file(name.as_str(), SimpleFileOptions::default())
            .unwrap();
        out.write_all(&edit(&name, data)).unwrap();
    }
    for (name, data) in extra {
        out.start_file(*name, SimpleFileOptions::default()).unwrap();
        out.write_all(data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn replace(data: Vec<u8>, from: &str, to: &str) -> Vec<u8> {
    let s = String::from_utf8(data).unwrap();
    assert!(s.contains(from), "見本に {from} がありません");
    s.replacen(from, to, 1).into_bytes()
}

fn open(bytes: Vec<u8>) -> Package {
    open_package_bytes(bytes, &Limits::default()).unwrap()
}

/// basic.pptx に vbaProject 部品を足した .pptm。
fn pptm() -> Package {
    open(build(
        |name, data| match name {
            "[Content_Types].xml" => replace(
                replace(
                    data,
                    "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml",
                    "application/vnd.ms-powerpoint.presentation.macroEnabled.main+xml",
                ),
                "</Types>",
                "<Override PartName=\"/ppt/vbaProject.bin\" ContentType=\"application/vnd.ms-office.vbaProject\"/></Types>",
            ),
            "ppt/_rels/presentation.xml.rels" => replace(
                data,
                "</Relationships>",
                "<Relationship Id=\"rIdVba\" Type=\"http://schemas.microsoft.com/office/2006/relationships/vbaProject\" Target=\"vbaProject.bin\"/></Relationships>",
            ),
            _ => data,
        },
        &[(VBA, VBA_BYTES)],
    ))
}

#[test]
fn macro_preserved() {
    let pkg = pptm();
    let pres = load_presentation(&pkg).expect(".pptm が開けません");
    assert_eq!(pres.slides.len(), 5);

    // 何も変えない保存と、スライドを書き換えた保存の両方で vbaProject 部品がそのまま残る
    let slide = "/ppt/slides/slide1.xml";
    let changed = replace(
        pkg.read_part(slide).unwrap(),
        "Forma 見本",
        "Forma 見本（編集）",
    );
    let changes = PartChanges::from([(slide.to_owned(), changed.clone())]);
    for bytes in [
        save_unchanged_to_vec(&pkg).unwrap(),
        save_with_changes_to_vec(&pkg, &changes).unwrap(),
    ] {
        let saved = open(bytes);
        assert_eq!(saved.read_part("/ppt/vbaProject.bin").unwrap(), VBA_BYTES);
        for part in ["/[Content_Types].xml", "/ppt/_rels/presentation.xml.rels"] {
            assert_eq!(saved.read_part(part).unwrap(), pkg.read_part(part).unwrap());
        }
        load_presentation(&saved).expect("保存した .pptm が開けません");
    }
}

/// 3枚目の画像を外部の画像（`r:link`）に、2枚目の文字に外部のリンクを付けた資料。
fn with_external_refs() -> Package {
    let ext = |id: &str, ty: &str, url: &str| {
        format!(
            "<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{ty}\" Target=\"{url}\" TargetMode=\"External\"/></Relationships>"
        )
    };
    open(build(
        |name, data| match name {
            "ppt/slides/_rels/slide3.xml.rels" => {
                replace(data, "</Relationships>", &ext("rIdExt", "image", URL_IMAGE))
            }
            "ppt/slides/slide3.xml" => replace(data, "r:embed=\"rId2\"", "r:link=\"rIdExt\""),
            "ppt/slides/_rels/slide2.xml.rels" => replace(
                replace(
                    data,
                    "</Relationships>",
                    &ext("rIdLink", "hyperlink", URL_LINK),
                ),
                "</Relationships>",
                &ext("rIdShape", "hyperlink", URL_SHAPE_LINK),
            ),
            "ppt/slides/slide2.xml" => replace(
                replace(
                    data,
                    "<a:r><a:t>日本語",
                    "<a:r><a:rPr><a:hlinkClick r:id=\"rIdLink\"/></a:rPr><a:t>日本語",
                ),
                "<p:cNvPr id=\"2\" name=\"TextBox 1\"/>",
                // 図形のリンク
                "<p:cNvPr id=\"2\" name=\"TextBox 1\"><a:hlinkClick r:id=\"rIdShape\"/></p:cNvPr>",
            ),
            _ => data,
        },
        &[],
    ))
}

fn pictures(shapes: &[Shape]) -> Vec<&Shape> {
    shapes
        .iter()
        .filter(|s| s.name == "Picture 4")
        .collect::<Vec<_>>()
}

#[test]
fn external_refs() {
    let pkg = with_external_refs();
    // 読み込みは外部の関係を辿らない（このテストは通信できない URL を使い、開けることを確かめる）
    let pres = load_presentation(&pkg).expect("外部参照のある資料が開けません");

    // 外部の画像は取りに行かず、元の位置と大きさの枠（代わりの画像なし）になる
    let pic = pictures(&pres.slides[2].shapes);
    assert_eq!(pic.len(), 1);
    assert!(matches!(
        pic[0].kind,
        ShapeKind::Unsupported { fallback: None }
    ));
    assert_eq!(pic[0].transform.rect.x.0, 4_572_000);
    assert_eq!(pic[0].transform.rect.width.0, 1_828_800);

    // リンクの付いた文字はそのまま読める
    let text: String = pres.slides[1]
        .shapes
        .iter()
        .filter_map(|s| match &s.kind {
            ShapeKind::Geometry(g) => g.text.as_ref(),
            _ => None,
        })
        .flat_map(|t| t.paragraphs.iter().flat_map(|p| p.runs.iter()))
        .map(|r| r.text.as_str())
        .collect();
    assert!(text.contains("日本語と English"));

    // リンクの URL は文字と図形に入る（開くのは画面で確認した後だけ）
    let shape = &pres.slides[1]
        .shapes
        .iter()
        .find(|s| s.name == "TextBox 1")
        .unwrap();
    assert_eq!(shape.hyperlink.as_deref(), Some(URL_SHAPE_LINK));
    let ShapeKind::Geometry(g) = &shape.kind else {
        panic!("図形ではありません");
    };
    let runs: Vec<_> = g
        .text
        .iter()
        .flat_map(|t| &t.paragraphs)
        .flat_map(|p| &p.runs)
        .collect();
    let linked = runs.iter().find(|r| r.text.starts_with("日本語")).unwrap();
    assert_eq!(linked.props.hyperlink.as_deref(), Some(URL_LINK));
    assert!(
        runs.iter()
            .filter(|r| !r.text.starts_with("日本語"))
            .all(|r| r.props.hyperlink.is_none())
    );
    // 外部の画像の関係はリンクとして拾わない
    assert!(pres.slides[2].shapes.iter().all(|s| s.hyperlink.is_none()));

    // 外部の関係は保存しても消さない（触っていない部品はバイト一致）
    let saved = open(save_unchanged_to_vec(&pkg).unwrap());
    for part in [
        "/ppt/slides/_rels/slide2.xml.rels",
        "/ppt/slides/_rels/slide3.xml.rels",
    ] {
        assert_eq!(saved.read_part(part).unwrap(), pkg.read_part(part).unwrap());
    }
    let rels = String::from_utf8(
        saved
            .read_part("/ppt/slides/_rels/slide3.xml.rels")
            .unwrap(),
    )
    .unwrap();
    assert!(rels.contains(URL_IMAGE));
}
