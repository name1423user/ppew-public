//! SL-M10-3・4: 動画・音声の参照（`a:videoFile`・`a:audioFile`・`p14:media`）の読み込みと保存での保持。
//! 見本は `scripts/make_fixtures.py` の `media_embedded()`・`media_external()` が作る。
#![allow(clippy::disallowed_methods)]

mod common;

use ppew_core::model::{Media, MediaKind, Presentation, ShapeKind};
use ppew_core::package::{Limits, open_package, open_package_bytes};
use ppew_ooxml::{PartChanges, load_presentation, save_unchanged_to_vec, save_with_changes_to_vec};

fn media_in(p: &Presentation) -> Vec<Media> {
    p.slides[0]
        .shapes
        .iter()
        .filter_map(|s| match &s.kind {
            ShapeKind::Picture(pic) => pic.media.clone(),
            _ => None,
        })
        .collect()
}

fn media_of(name: &str) -> Vec<Media> {
    let pkg = open_package(common::fixture(name), &Limits::default()).unwrap();
    media_in(&load_presentation(&pkg).unwrap())
}

/// 読んで保存しても（別の図形を編集しても）部品も `p:nvPr` も同一バイトで残る。
#[test]
fn media_roundtrip() {
    assert_eq!(
        media_of("media_embedded.pptx"),
        [
            Media {
                kind: MediaKind::Video,
                part: Some("/ppt/media/media1.mp4".into()),
                external: false
            },
            Media {
                kind: MediaKind::Audio,
                part: Some("/ppt/media/media2.mp3".into()),
                external: false
            },
        ]
    );

    let pkg = open_package(common::fixture("media_embedded.pptx"), &Limits::default()).unwrap();
    let slide = "/ppt/slides/slide1.xml";
    let xml = String::from_utf8(pkg.read_part(slide).unwrap()).unwrap();
    let nv = |x: &str| -> Vec<String> {
        x.split("<p:nvPr>")
            .skip(1)
            .map(|t| t.split("</p:nvPr>").next().unwrap_or("").to_owned())
            .collect()
    };
    assert_eq!(nv(&xml).len(), 2);
    let edited = xml.replace("動画のスライド", "動画のスライド（編集）");
    assert_ne!(edited, xml);
    let changes = PartChanges::from([(slide.to_owned(), edited.into_bytes())]);
    for bytes in [
        save_unchanged_to_vec(&pkg).unwrap(),
        save_with_changes_to_vec(&pkg, &changes).unwrap(),
    ] {
        let saved = open_package_bytes(bytes, &Limits::default()).unwrap();
        for part in ["/ppt/media/media1.mp4", "/ppt/media/media2.mp3"] {
            assert_eq!(saved.read_part(part).unwrap(), pkg.read_part(part).unwrap());
        }
        let sx = String::from_utf8(saved.read_part(slide).unwrap()).unwrap();
        assert_eq!(nv(&sx), nv(&xml));
        assert_eq!(media_in(&load_presentation(&saved).unwrap()).len(), 2);
    }
}

/// 外部の動画は external=true・part=None。読み込みはパッケージの中だけを見る（何も取りに行かない）。
#[test]
fn external_media() {
    assert_eq!(
        media_of("media_external.pptx"),
        [Media {
            kind: MediaKind::Video,
            part: None,
            external: true
        }]
    );
}

/// 関係の無い参照はエラーにせず part=None（外部でもない）。
#[test]
fn media_with_missing_relationship() {
    let pkg = open_package(common::fixture("media_embedded.pptx"), &Limits::default()).unwrap();
    let slide = "/ppt/slides/slide1.xml";
    let x = String::from_utf8(pkg.read_part(slide).unwrap()).unwrap();
    let broken = x
        .replace("r:link=\"rId3\"", "r:link=\"rId98\"")
        .replace("r:embed=\"rId2\"", "r:embed=\"rId97\"");
    assert_ne!(broken, x);
    let changes = PartChanges::from([(slide.to_owned(), broken.into_bytes())]);
    let saved = open_package_bytes(
        save_with_changes_to_vec(&pkg, &changes).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    let m = media_in(&load_presentation(&saved).unwrap());
    assert_eq!((m[0].part.clone(), m[0].external), (None, false));
    assert!(m[1].part.is_some());
}
