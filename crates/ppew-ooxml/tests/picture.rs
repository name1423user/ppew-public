//! もらった資料の画像の見た目（効果・枠）を読む。
#![allow(clippy::disallowed_methods)]

use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use ppew_core::model::{
    Emu, Image, Picture, Presentation, Rect, Shape, ShapeKind, Slide, SourceRef, Transform,
};
use ppew_core::package::{Limits, open_package_bytes};
use ppew_ooxml::{load_presentation, save_presentation_new};

/// 画像1枚の資料を作り、`<a:blip …/>` と `</p:spPr>` を書き換えて読み直す。
fn received(blip_kids: &str, sp_pr_end: &str) -> Picture {
    // 1×1 の赤い PNG
    let png: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 0,
        3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let pres = Presentation {
        slides: vec![Slide {
            shapes: vec![Shape {
                id: 2,
                name: "p".into(),
                transform: Transform {
                    rect: Rect {
                        width: Emu(100),
                        height: Emu(100),
                        ..Rect::default()
                    },
                    ..Transform::default()
                },
                kind: ShapeKind::Picture(Picture {
                    image: Image {
                        part: String::new(),
                        data: Arc::from(png),
                    },
                    crop: [0; 4],
                    shadow: None,
                    media: None,
                    descr: String::new(),
                    shown: None,
                    line: None,
                }),
                source: SourceRef::default(),
                inherited: false,
                hyperlink: None,
                placeholder: None,
            }],
            ..Slide::default()
        }],
        ..Presentation::default()
    };
    let dir = std::env::temp_dir().join(format!(
        "ppew-picture-{}-{}",
        std::process::id(),
        blip_kids.len() * 1000 + sp_pr_end.len()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.pptx");
    save_presentation_new(&pres, &path, ppew_core::fsio::Existing::Own).unwrap();
    let mut zin = zip::ZipArchive::new(Cursor::new(std::fs::read(&path).unwrap())).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).unwrap();
        let name = f.name().unwrap().into_owned();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        if name == "ppt/slides/slide1.xml" {
            let xml = String::from_utf8(data).unwrap();
            let at = xml.find("<a:blip ").unwrap();
            let end = at + xml[at..].find("/>").unwrap();
            let xml = format!("{}>{blip_kids}</a:blip>{}", &xml[..end], &xml[end + 2..]);
            data = xml
                .replace(
                    "</p:spPr></p:pic>",
                    &format!("{sp_pr_end}</p:spPr></p:pic>"),
                )
                .into_bytes();
        }
        out.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(&data).unwrap();
    }
    let bytes = out.finish().unwrap().into_inner();
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let pres = load_presentation(&pkg).unwrap();
    match &pres.slides[0].shapes[0].kind {
        ShapeKind::Picture(p) => p.clone(),
        k => panic!("{k:?}"),
    }
}

#[test]
fn blip_effects_are_applied_to_what_is_drawn() {
    let p = received("<a:grayscl/>", "");
    assert!(p.shown.is_some_and(|s| s != p.image.data));
    assert!(received("<a:alphaModFix/>", "").shown.is_none());
}

#[test]
fn picture_outline_is_read() {
    let ln = r#"<a:ln w="25400"><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill></a:ln>"#;
    let line = received("", ln).line.unwrap();
    assert_eq!(line.width, Emu(25_400));
}
