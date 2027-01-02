//! 動画・音声の枠の描画（M10-T03）のスナップショット。
#![allow(clippy::disallowed_methods)]

mod common;
use common::{check_snapshot, summarize};
use ppew_core::layout::{FontSystem, layout_slide};
use ppew_core::model::*;
use std::sync::Arc;

fn render(kind: MediaKind, external: bool, poster: bool) -> String {
    let data: Arc<[u8]> = if poster {
        Arc::from(&b"png"[..])
    } else {
        Arc::from(&b""[..])
    };
    let shape = Shape {
        id: 1,
        name: String::new(),
        transform: Transform {
            rect: Rect {
                x: Emu(914_400),
                y: Emu(914_400),
                width: Emu(3_048_000),
                height: Emu(1_714_500),
            },
            ..Transform::default()
        },
        kind: ShapeKind::Picture(Picture {
            shown: None,
            line: None,
            descr: String::new(),
            image: Image {
                part: "ppt/media/p.png".into(),
                data,
            },
            crop: [0; 4],
            shadow: None,
            media: Some(Media {
                kind,
                part: None,
                external,
            }),
        }),
        source: SourceRef::default(),
        inherited: false,
        hyperlink: None,
        placeholder: None,
    };
    let slide = Slide {
        shapes: vec![shape],
        ..Slide::default()
    };
    summarize(&layout_slide(
        &slide,
        (Emu(12_192_000), Emu(6_858_000)),
        &mut FontSystem::bundled_only(),
    ))
}

#[test]
fn snapshot_media_video() {
    check_snapshot("media_video", &render(MediaKind::Video, false, true));
}

#[test]
fn snapshot_media_video_external() {
    check_snapshot(
        "media_video_external",
        &render(MediaKind::Video, true, true),
    );
}

#[test]
fn snapshot_media_audio_icon() {
    check_snapshot("media_audio_icon", &render(MediaKind::Audio, false, false));
}

#[test]
fn snapshot_media_audio_external() {
    check_snapshot(
        "media_audio_external",
        &render(MediaKind::Audio, true, true),
    );
}
