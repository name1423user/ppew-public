//! 1ページの描画（PD-M1-2b、D-117・D-119）。見本はすべてここで作る。
#![allow(clippy::disallowed_methods)]

use ppew_pdfcore::load::{Limit, Limits, OpenError, open_hayro};
use ppew_pdfcore::render::{Tile, page_size, render_page, render_tile};

#[allow(dead_code)]
#[path = "fixtures.rs"]
mod fx;

fn build(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.extend(body);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes(),
    );
    out
}

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend(data);
    out.extend(b"\nendstream");
    out
}

/// 200×100 の1ページ。内容は `content`、4 番からに `extra` を足す。
fn doc(content: &[u8], resources: &str, extra: Vec<Vec<u8>>) -> Vec<u8> {
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R \
         /Resources << {resources} >> >>"
    );
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        page.into_bytes(),
        stream("", content),
    ];
    objects.extend(extra);
    build(&objects)
}

fn open(data: Vec<u8>) -> hayro_syntax::Pdf {
    open_hayro(data, "", &Limits::default()).unwrap()
}

fn pixels(w: u64, h: u64) -> Limits {
    Limits {
        max_image_pixels: w * h,
        ..Limits::default()
    }
}

#[test]
fn render_page_size_follows_media_box_and_scale() {
    let pdf = open(doc(b"1 0 0 rg 0 0 100 100 re f", "", vec![]));
    let l = Limits::default();
    let p = render_page(&pdf, 0, 1.5, &l).unwrap();
    assert_eq!((p.width, p.height), (300, 150));
    assert_eq!(p.rgba.len(), 300 * 150 * 4);
    assert_eq!(page_size(&pdf, 0, 1.5), Ok((300, 150)));
    // 左半分は赤、右半分は白（不透明）。
    let at = |x: usize, y: usize| &p.rgba[(y * 300 + x) * 4..][..4];
    assert_eq!(at(10, 10), [255, 0, 0, 255]);
    assert_eq!(at(250, 10), [255, 255, 255, 255]);
}

#[test]
fn render_page_tile_matches_the_same_area_of_the_whole() {
    let pdf = open(doc(b"1 0 0 rg 0 0 100 100 re f", "", vec![]));
    let l = Limits::default();
    let whole = render_page(&pdf, 0, 1.0, &l).unwrap();
    let t = Tile {
        x: 90,
        y: 40,
        width: 20,
        height: 10,
    };
    let tile = render_tile(&pdf, 0, 1.0, t, &l).unwrap();
    assert_eq!((tile.width, tile.height), (20, 10));
    for y in 0..10usize {
        let w = &whole.rgba[((40 + y) * 200 + 90) * 4..][..80];
        assert_eq!(&tile.rgba[y * 80..][..80], w);
    }
    let out = Tile { x: 190, ..t };
    assert_eq!(render_tile(&pdf, 0, 1.0, out, &l), Err(OpenError::Invalid));
}

#[test]
fn render_page_rejects_bad_index_and_scale() {
    let pdf = open(doc(b"", "", vec![]));
    let l = Limits::default();
    assert_eq!(render_page(&pdf, 1, 1.0, &l), Err(OpenError::Invalid));
    assert_eq!(
        render_page(&pdf, usize::MAX, 1.0, &l),
        Err(OpenError::Invalid)
    );
    for s in [0.0, -1.0, f32::NAN, f32::INFINITY, 1e9] {
        assert_eq!(render_page(&pdf, 0, s, &l), Err(OpenError::Invalid), "{s}");
    }
}

#[test]
fn render_page_tile_pixels_are_limited() {
    let pdf = open(doc(b"", "", vec![]));
    // 200×100 = 20000
    assert!(render_page(&pdf, 0, 1.0, &pixels(200, 100)).is_ok());
    assert_eq!(
        render_page(&pdf, 0, 1.0, &pixels(200, 99)),
        Err(OpenError::TooLarge(Limit::ImagePixels))
    );
}

fn inline_image(w: u32, h: u32) -> Vec<u8> {
    let mut c = format!("q 50 0 0 50 10 10 cm BI /W {w} /H {h} /BPC 8 /CS /G ID ").into_bytes();
    c.extend(vec![128u8; (w * h) as usize]);
    c.extend(b"\nEI Q");
    c
}

#[test]
fn render_page_inline_image_limit_is_exact() {
    let pdf = open(doc(&inline_image(10, 10), "", vec![]));
    // タイルの画素数（20000）が先に当たらないよう、画像の検査だけを見る。
    let ok = Limits {
        max_image_pixels: 20_000,
        ..Limits::default()
    };
    assert!(render_page(&pdf, 0, 1.0, &ok).is_ok());
    let pdf = open(doc(&inline_image(200, 101), "", vec![]));
    assert_eq!(
        render_page(&pdf, 0, 1.0, &ok),
        Err(OpenError::TooLarge(Limit::ImagePixels))
    );
    let pdf = open(doc(&inline_image(200, 100), "", vec![]));
    assert!(render_page(&pdf, 0, 1.0, &ok).is_ok());
}

#[test]
fn render_page_xobject_image_limit_is_exact() {
    let img = stream(
        "/Type /XObject /Subtype /Image /Width 200 /Height 100 /BitsPerComponent 8 \
         /ColorSpace /DeviceGray",
        &vec![200u8; 20_000],
    );
    let pdf = open(doc(
        b"q 50 0 0 50 0 0 cm /I Do Q",
        "/XObject << /I 5 0 R >>",
        vec![img],
    ));
    let mut l = pixels(200, 100);
    assert!(render_page(&pdf, 0, 1.0, &l).is_ok());
    l.max_image_pixels = 19_999;
    assert_eq!(
        render_page(&pdf, 0, 0.5, &l),
        Err(OpenError::TooLarge(Limit::ImagePixels))
    );
}

#[test]
fn render_page_broken_content_does_not_panic() {
    let junk: [&[u8]; 5] = [
        b"q q q Q Q Q Q Q 1 2 3 re re f f BT /F1 Tf (x) Tj",
        b"BI /W 99999999 /H 99999999 /BPC 8 /CS /G ID abc EI",
        b"/Nope Do 1 0 0 1 cm [ ( << >> ET",
        b"\x00\xff\xfe stream endstream 0 0 m 1e400 1e400 l S",
        b"/I Do",
    ];
    for c in junk {
        let pdf = open(doc(c, "/XObject << /I 99 0 R >>", vec![]));
        // 描けても断ってもよいが、落ちない・画像の大きさの申告で巨大な確保をしない。
        match render_page(&pdf, 0, 1.0, &Limits::default()) {
            Ok(p) => assert_eq!((p.width, p.height), (200, 100)),
            Err(e) => assert!(matches!(e, OpenError::Invalid | OpenError::TooLarge(_))),
        }
    }
}

#[test]
fn render_page_geometry_reports_origin_and_rotation() {
    let mut d = lopdf::Document::load_mem(&fx::text_en()).unwrap();
    let id = d.get_pages()[&1];
    let page = d.get_dictionary_mut(id).unwrap();
    page.set(
        "MediaBox",
        vec![10.into(), 20.into(), 210.into(), 120.into()],
    );
    page.set("Rotate", 270);
    let mut data = Vec::new();
    d.save_to(&mut data).unwrap();
    let pdf = ppew_pdfcore::load::open_hayro(data, "", &Default::default()).unwrap();
    let g = ppew_pdfcore::render::page_geometry(&pdf, 0).unwrap();
    assert_eq!(
        (g.origin, g.width, g.height, g.rotation),
        ([10.0, 20.0], 200.0, 100.0, 270)
    );
    assert!(ppew_pdfcore::render::page_geometry(&pdf, 9).is_err());
}

#[test]
fn render_page_size_rejects_when_only_one_side_is_too_long() {
    let pdf = open(doc(b"", "", vec![]));
    // 200×100 の400倍。高さ 40000 は収まるが幅 80000 は u16 を超える。
    assert_eq!(page_size(&pdf, 0, 400.0), Err(OpenError::Invalid));
}

#[test]
fn japanese_without_embedded_font_is_drawn_and_searchable() {
    let l = Limits::default();
    // 画素の暗い量。用紙の上端の行だけを見る。
    let ink = |text: &str| -> u64 {
        let pdf = open_hayro(fx::text_ja_unijis(text), "", &l).unwrap();
        let page = render_page(&pdf, 0, 2.0, &l).unwrap();
        page.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u64::from(255 - p[0]))
            .sum::<u64>()
            / 255
    };
    // 1字ごとに字形があり、太さは Regular（同梱フォントの既定の Thin では足りない）。
    let (one, kanji) = (ink("一"), ink("鬱"));
    assert!(one > 100 && kanji > one * 3, "{one} {kanji}");
    assert!(kanji > 500, "{kanji}");
    let pdf = open_hayro(fx::text_ja_unijis("日本語の本文"), "", &l).unwrap();
    let hits = ppew_pdfcore::search::search(&pdf, "本語", &Default::default(), &l).unwrap();
    assert_eq!(hits.len(), 1);
}
