//! 画像の署名（PD-M4-2a）。画像はテストが作る。

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

#[path = "fixtures.rs"]
mod fx;

use lopdf::{Dictionary, Document};
use ppew_pdfcore::load::{Limits, open_hayro, open_lopdf};
use ppew_pdfcore::save::{Annotation, AnnotationKind, SaveError, append_image_stamp};

fn adler(d: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in d {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    b << 16 | a
}

/// 保存だけの zlib（圧縮しない）。
fn zlib(d: &[u8]) -> Vec<u8> {
    let mut o = vec![0x78, 0x01];
    let mut chunks = d.chunks(65535).peekable();
    while let Some(c) = chunks.next() {
        o.push(u8::from(chunks.peek().is_none()));
        o.extend((c.len() as u16).to_le_bytes());
        o.extend((!(c.len() as u16)).to_le_bytes());
        o.extend(c);
    }
    o.extend(adler(d).to_be_bytes());
    o
}

fn chunk(o: &mut Vec<u8>, t: &[u8], d: &[u8]) {
    o.extend((d.len() as u32).to_be_bytes());
    o.extend(t);
    o.extend(d);
    o.extend([0; 4]); // CRC は読む側が見ない
}

/// 8 ビット PNG。`color` は 2（RGB）か 6（RGBA）。`px(x, y)` が画素。filter は行ごとに 0〜4 を回す。
fn png(w: u32, h: u32, color: u8, px: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let ch = if color == 6 { 4 } else { 3 };
    let stride = w as usize * ch;
    let mut rows: Vec<Vec<u8>> = Vec::new();
    for y in 0..h {
        rows.push((0..w).flat_map(|x| px(x, y).into_iter().take(ch)).collect());
    }
    let mut raw = Vec::new();
    for (y, row) in rows.iter().enumerate() {
        let ft = (y % 5) as u8;
        raw.push(ft);
        for x in 0..stride {
            let a = if x >= ch { row[x - ch] } else { 0 };
            let b = if y > 0 { rows[y - 1][x] } else { 0 };
            let c = if y > 0 && x >= ch {
                rows[y - 1][x - ch]
            } else {
                0
            };
            let p = i16::from(a) + i16::from(b) - i16::from(c);
            let (pa, pb, pc) = (
                (p - i16::from(a)).abs(),
                (p - i16::from(b)).abs(),
                (p - i16::from(c)).abs(),
            );
            let pred = match ft {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                _ if pa <= pb && pa <= pc => a,
                _ if pb <= pc => b,
                _ => c,
            };
            raw.push(row[x].wrapping_sub(pred));
        }
    }
    let mut o = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, color, 0, 0, 0]);
    chunk(&mut o, b"IHDR", &ihdr);
    chunk(&mut o, b"IDAT", &zlib(&raw));
    chunk(&mut o, b"IEND", &[]);
    o
}

fn red(_: u32, _: u32) -> [u8; 4] {
    [220, 20, 20, 255]
}

fn stamp() -> Annotation {
    Annotation {
        kind: AnnotationKind::Stamp,
        rect: [100.0, 100.0, 200.0, 160.0],
        color: [0.0; 3],
        ..Default::default()
    }
}

fn last_annot(d: &Document) -> Dictionary {
    let id = d.get_pages()[&1];
    Dictionary::clone(d.get_page_annotations(id).unwrap().last().unwrap())
}

fn image_of(d: &Document, annot: &Dictionary) -> lopdf::Stream {
    let ap = d
        .get_object(
            annot
                .get(b"AP")
                .unwrap()
                .as_dict()
                .unwrap()
                .get(b"N")
                .unwrap()
                .as_reference()
                .unwrap(),
        )
        .unwrap()
        .as_stream()
        .unwrap()
        .clone();
    let xo = ap
        .dict
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"XObject")
        .unwrap()
        .as_dict()
        .unwrap();
    let id = xo.get(b"Im0").unwrap().as_reference().unwrap();
    d.get_object(id).unwrap().as_stream().unwrap().clone()
}

fn put(img: &[u8], transparent: bool, rot: f32, limits: &Limits) -> Result<Vec<u8>, SaveError> {
    append_image_stamp(&fx::text_en(), &stamp(), img, transparent, rot, limits)
}

#[test]
fn sign_image_png_embeds_image_and_keeps_original_bytes() {
    let original = fx::text_en();
    let saved = put(&png(5, 4, 2, red), false, 0.0, &Limits::default()).unwrap();
    assert_eq!(&saved[..original.len()], &original[..]);
    open_hayro(saved.clone(), "", &Limits::default()).unwrap();
    let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let a = last_annot(&d);
    assert_eq!(a.get(b"Subtype").unwrap().as_name().unwrap(), b"Stamp");
    let im = image_of(&d, &a);
    assert_eq!(
        im.dict.get(b"Subtype").unwrap().as_name().unwrap(),
        b"Image"
    );
    assert_eq!(im.dict.get(b"Width").unwrap().as_i64().unwrap(), 5);
    assert_eq!(im.dict.get(b"Height").unwrap().as_i64().unwrap(), 4);
    assert!(im.dict.get(b"SMask").is_err(), "不透明なら SMask なし");
    let px = im.decompressed_content().unwrap();
    assert_eq!(px.len(), 5 * 4 * 3);
    assert!(
        px.chunks(3).all(|p| p == [220, 20, 20]),
        "全 filter で元の画素に戻る"
    );
}

#[test]
fn sign_image_rgba_alpha_becomes_smask() {
    let img = png(4, 4, 6, |x, _| [10, 10, 10, if x < 2 { 0 } else { 255 }]);
    let saved = put(&img, false, 0.0, &Limits::default()).unwrap();
    let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let im = image_of(&d, &last_annot(&d));
    let sm = d
        .get_object(im.dict.get(b"SMask").unwrap().as_reference().unwrap())
        .unwrap()
        .as_stream()
        .unwrap();
    assert_eq!(sm.dict.get(b"Width").unwrap().as_i64().unwrap(), 4);
    let a = sm.decompressed_content().unwrap();
    assert_eq!(&a[..4], [0, 0, 255, 255]);
}

#[test]
fn sign_image_transparent_white_makes_background_alpha() {
    let img = png(4, 1, 2, |x, _| match x {
        0 => [255, 255, 255, 0],
        1 => [200, 200, 200, 0], // 中間
        2 => [0, 0, 0, 0],
        _ => [20, 20, 120, 0],
    });
    let saved = put(&img, true, 0.0, &Limits::default()).unwrap();
    let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let im = image_of(&d, &last_annot(&d));
    let sm = d
        .get_object(im.dict.get(b"SMask").unwrap().as_reference().unwrap())
        .unwrap()
        .as_stream()
        .unwrap();
    let a = sm.decompressed_content().unwrap();
    assert_eq!(a[0], 0, "白は透明");
    assert_eq!(a[1], (40u16 * 255 / 80) as u8, "中間は線形");
    assert_eq!(&a[2..], [255, 255], "黒・濃い色は不透明");
    // 色そのものは変えない
    assert_eq!(&im.decompressed_content().unwrap()[..3], [255, 255, 255]);
}

#[test]
fn sign_image_rotation_sets_matrix_and_bounding_rect() {
    let saved = put(&png(2, 2, 2, red), false, 90.0, &Limits::default()).unwrap();
    let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let a = last_annot(&d);
    let r: Vec<f32> = a
        .get(b"Rect")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_float().unwrap())
        .collect();
    // 100x60 の枠を 90 度回す → 中心 (150,130) のまま 60x100
    for (got, want) in r.iter().zip([120.0, 80.0, 180.0, 180.0]) {
        assert!((got - want).abs() < 0.01, "{r:?}");
    }
    let ap = d
        .get_object(
            a.get(b"AP")
                .unwrap()
                .as_dict()
                .unwrap()
                .get(b"N")
                .unwrap()
                .as_reference()
                .unwrap(),
        )
        .unwrap()
        .as_stream()
        .unwrap();
    let m: Vec<f32> = ap
        .dict
        .get(b"Matrix")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_float().unwrap())
        .collect();
    assert!(m[0].abs() < 1e-3 && (m[1] - 1.0).abs() < 1e-3, "{m:?}");
}

#[test]
fn sign_image_jpeg_is_embedded_as_dct() {
    // 先頭だけの JPEG（SOI・SOF0 8x8 RGB・EOI）。デコードはしないので構造だけ見る。
    let jpg = [
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x08, 0x00, 0x08, 0x03, 0x01, 0x22, 0x00,
        0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9,
    ];
    let saved = put(&jpg, false, 0.0, &Limits::default()).unwrap();
    let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let im = image_of(&d, &last_annot(&d));
    assert_eq!(
        im.dict.get(b"Filter").unwrap().as_name().unwrap(),
        b"DCTDecode"
    );
    assert_eq!(im.dict.get(b"Width").unwrap().as_i64().unwrap(), 8);
    assert_eq!(im.content, jpg, "そのまま");
    // 先頭だけの JPEG はデコードできないので、透明化は Invalid。
    assert_eq!(
        put(&jpg, true, 0.0, &Limits::default()),
        Err(SaveError::Invalid)
    );
}

#[test]
fn sign_image_jpeg_drops_exif_iptc_and_comments() {
    let seg = |m: u8, body: &[u8]| {
        let mut v = vec![0xFF, m];
        v.extend((body.len() as u16 + 2).to_be_bytes());
        v.extend(body);
        v
    };
    // SOI の直後に APP1・APP13・COM、EOI の後ろに付け足し。
    let mut jpg = JPEG_8X8[..2].to_vec();
    jpg.extend(seg(0xE1, b"Exif\0\0SECRET-GPS"));
    jpg.extend(seg(0xED, b"SECRET-IPTC"));
    jpg.extend(seg(0xFE, b"SECRET-COM"));
    jpg.extend(&JPEG_8X8[2..]);
    jpg.extend(b"SECRET-TRAILER");
    let saved = put(&jpg, false, 0.0, &Limits::default()).unwrap();
    let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let im = image_of(&d, &last_annot(&d));
    assert_eq!(im.content, JPEG_8X8, "付帯情報だけが落ちる");
}

/// 8x8（左半分が黒、右半分が白）の有効な JPEG（baseline・4:4:4）。テストの中でだけ持つ。
const JPEG_8X8: [u8; 291] = [
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00, 0x01,
    0x00, 0x01, 0x00, 0x00, 0xFF, 0xDB, 0x00, 0x43, 0x00, 0x03, 0x02, 0x02, 0x03, 0x02, 0x02, 0x03,
    0x03, 0x03, 0x03, 0x04, 0x03, 0x03, 0x04, 0x05, 0x08, 0x05, 0x05, 0x04, 0x04, 0x05, 0x0A, 0x07,
    0x07, 0x06, 0x08, 0x0C, 0x0A, 0x0C, 0x0C, 0x0B, 0x0A, 0x0B, 0x0B, 0x0D, 0x0E, 0x12, 0x10, 0x0D,
    0x0E, 0x11, 0x0E, 0x0B, 0x0B, 0x10, 0x16, 0x10, 0x11, 0x13, 0x14, 0x15, 0x15, 0x15, 0x0C, 0x0F,
    0x17, 0x18, 0x16, 0x14, 0x18, 0x12, 0x14, 0x15, 0x14, 0xFF, 0xDB, 0x00, 0x43, 0x01, 0x03, 0x04,
    0x04, 0x05, 0x04, 0x05, 0x09, 0x05, 0x05, 0x09, 0x14, 0x0D, 0x0B, 0x0D, 0x14, 0x14, 0x14, 0x14,
    0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14,
    0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14,
    0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0xFF, 0xC0,
    0x00, 0x11, 0x08, 0x00, 0x08, 0x00, 0x08, 0x03, 0x01, 0x11, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11,
    0x01, 0xFF, 0xC4, 0x00, 0x14, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0xFF, 0xC4, 0x00, 0x18, 0x10, 0x00, 0x02, 0x03, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0x47, 0x85,
    0xC4, 0xFF, 0xC4, 0x00, 0x14, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xC4, 0x00, 0x14, 0x11, 0x01, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xDA, 0x00,
    0x0C, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3F, 0x00, 0x11, 0x8C, 0xD9, 0x49, 0xBC,
    0x0F, 0xFF, 0xD9,
];

#[test]
fn sign_image_jpeg_transparent_white_becomes_smask() {
    let l = Limits::default();
    let saved = put(&JPEG_8X8, true, 0.0, &l).unwrap();
    let d = open_lopdf(&saved, "", &l).unwrap();
    let im = image_of(&d, &last_annot(&d));
    assert!(
        im.dict
            .get(b"Filter")
            .map_or(true, |f| f.as_name().ok() != Some(b"DCTDecode"))
    );
    assert_eq!(im.dict.get(b"Width").unwrap().as_i64().unwrap(), 8);
    let sm = d
        .get_object(im.dict.get(b"SMask").unwrap().as_reference().unwrap())
        .unwrap()
        .as_stream()
        .unwrap()
        .get_plain_content()
        .unwrap();
    assert_eq!(sm.len(), 64);
    // 左（黒）は不透明、右（白）は透明
    assert!(sm[0] > 250 && sm[8 * 3] > 250, "{sm:?}");
    assert!(sm[7] < 5 && sm[8 * 3 + 7] < 5, "{sm:?}");
    // 透明化しなければ従来どおり DCT のまま
    let plain = put(&JPEG_8X8, false, 0.0, &l).unwrap();
    let d = open_lopdf(&plain, "", &l).unwrap();
    let im = image_of(&d, &last_annot(&d));
    assert_eq!(
        im.dict.get(b"Filter").unwrap().as_name().unwrap(),
        b"DCTDecode"
    );
    assert_eq!(im.content, JPEG_8X8);
}

#[test]
fn sign_image_jpeg_transparent_rejects_truncated_and_oversize() {
    let l = Limits::default();
    // 途中で切れた（ヘッダは有効、本体が足りない）
    assert!(put(&JPEG_8X8[..JPEG_8X8.len() / 2], true, 0.0, &l).is_err());
    // 画素数の上限（8x8=64 画素に対し 63 まで）
    let tight = Limits {
        max_image_pixels: 63,
        ..Limits::default()
    };
    assert_eq!(put(&JPEG_8X8, true, 0.0, &tight), Err(SaveError::Invalid));
    // ちょうどは通る
    let exact = Limits {
        max_image_pixels: 64,
        ..Limits::default()
    };
    assert!(put(&JPEG_8X8, true, 0.0, &exact).is_ok());
    // 展開後の大きさ（64*4=256 バイト）
    let small = Limits {
        max_stream_bytes: 255,
        ..Limits::default()
    };
    assert_eq!(put(&JPEG_8X8, true, 0.0, &small), Err(SaveError::Invalid));
}

#[test]
fn sign_image_renders_with_pdftoppm() {
    let Ok(dir) = std::env::temp_dir().canonicalize() else {
        return;
    };
    let saved = put(&png(4, 4, 2, red), false, 0.0, &Limits::default()).unwrap();
    let pdf = dir.join("ppew_sign_image.pdf");
    let out = dir.join("ppew_sign_image_out");
    std::fs::write(&pdf, &saved).unwrap();
    let Ok(st) = std::process::Command::new("pdftoppm")
        .args(["-r", "72", "-f", "1", "-l", "1"])
        .arg(&pdf)
        .arg(&out)
        .status()
    else {
        return; // pdftoppm が無ければ飛ばす
    };
    assert!(st.success());
    let ppm = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("ppew_sign_image_out") && n.ends_with(".ppm"))
        });
    let ppm = ppm.unwrap();
    let bytes = std::fs::read(&ppm).unwrap();
    let _ = std::fs::remove_file(&ppm);
    let _ = std::fs::remove_file(&pdf);
    let reds = bytes.windows(3).filter(|p| *p == [220, 20, 20]).count();
    assert!(reds > 1000, "赤い画素が出る: {reds}");
}

#[test]
fn sign_image_limits_exact_and_one_over() {
    let img = png(4, 4, 2, red); // 画素16・展開 4*(12+1)=52・RGBA 64
    let ok = Limits {
        max_image_pixels: 16,
        max_input_bytes: img.len().max(fx::text_en().len()),
        max_stream_bytes: 64,
        ..Limits::default()
    };
    put(&img, false, 0.0, &ok).unwrap();
    for bad in [
        Limits {
            max_image_pixels: 15,
            ..ok.clone()
        },
        Limits {
            max_input_bytes: img.len() - 1,
            ..ok.clone()
        },
        Limits {
            max_stream_bytes: 63,
            ..ok.clone()
        },
    ] {
        assert!(put(&img, false, 0.0, &bad).is_err());
    }
}

#[test]
fn sign_image_rejects_broken_input() {
    let l = Limits::default();
    let good = png(4, 4, 2, red);
    assert!(put(b"", false, 0.0, &l).is_err());
    assert!(put(b"GIF89a....", false, 0.0, &l).is_err());
    for n in [8, 20, 40, good.len() - 20] {
        assert!(
            put(&good[..n], false, 0.0, &l).is_err(),
            "途中で切れた PNG {n}"
        );
    }
    // 宣言のサイズが画素の数と合わない（IHDR を 4x5 に書き換え）
    let mut bad = good.clone();
    bad[19] = 5;
    assert!(put(&bad, false, 0.0, &l).is_err());
    // 巨大な宣言（展開の前に断る）
    let mut huge = good.clone();
    huge[16..24].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    assert!(put(&huge, false, 0.0, &l).is_err());
    // 幅 0・不正な filter・短い JPEG
    let mut zero = good.clone();
    zero[16..20].copy_from_slice(&[0; 4]);
    assert!(put(&zero, false, 0.0, &l).is_err());
    assert!(put(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2], false, 0.0, &l).is_err());
    assert!(put(&[0xFF, 0xD8, 0xFF], false, 0.0, &l).is_err());
    // 注釈の種類・回転・枠
    let mut a = stamp();
    a.kind = AnnotationKind::Ink;
    assert_eq!(
        append_image_stamp(&fx::text_en(), &a, &good, false, 0.0, &l),
        Err(SaveError::Invalid)
    );
    assert_eq!(put(&good, false, f32::NAN, &l), Err(SaveError::Invalid));
    let mut a = stamp();
    a.rect = [10.0, 10.0, 10.0, 50.0];
    assert!(append_image_stamp(&fx::text_en(), &a, &good, false, 0.0, &l).is_err());
}

#[test]
fn sign_image_no_page_is_error() {
    // ページが無い
    let mut a = stamp();
    a.page = 99;
    assert_eq!(
        append_image_stamp(
            &fx::text_en(),
            &a,
            &png(2, 2, 2, red),
            false,
            0.0,
            &Limits::default()
        ),
        Err(SaveError::NoPage)
    );
}

// ---- PD-M4-3e: mutants の漏れ塞ぎ ----

/// 任意の IHDR と区画の PNG。`rows` はフィルタ 1 バイトつきの生の行。
fn png_raw(ihdr: &[u8], extra: &[(&[u8], &[u8])], rows: &[u8]) -> Vec<u8> {
    let mut o = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut o, b"IHDR", ihdr);
    for (t, d) in extra {
        chunk(&mut o, t, d);
    }
    chunk(&mut o, b"IDAT", &zlib(rows));
    chunk(&mut o, b"IEND", &[]);
    o
}

fn ihdr(w: u32, h: u32, tail: [u8; 5]) -> Vec<u8> {
    let mut v = [w.to_be_bytes(), h.to_be_bytes()].concat();
    v.extend(tail); // depth, color, compression, filter, interlace
    v
}

/// (RGB, アルファ)。
fn pixels(saved: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    let d = open_lopdf(saved, "", &Limits::default()).unwrap();
    let im = image_of(&d, &last_annot(&d));
    let alpha = im.dict.get(b"SMask").ok().map(|r| {
        let s = d.get_object(r.as_reference().unwrap()).unwrap();
        s.as_stream().unwrap().get_plain_content().unwrap()
    });
    (im.get_plain_content().unwrap(), alpha)
}

fn ok(img: &[u8]) -> Vec<u8> {
    put(img, false, 0.0, &Limits::default()).unwrap()
}

fn err(img: &[u8]) -> SaveError {
    put(img, false, 0.0, &Limits::default()).unwrap_err()
}

#[test]
fn sign_image_wrong_kind_or_long_contents_is_invalid() {
    let img = png(2, 2, 2, red);
    let l = Limits::default();
    let mut note = stamp();
    note.kind = AnnotationKind::Note;
    let mut long = stamp();
    long.contents = "a".repeat(2_000_000);
    for a in [note, long] {
        assert_eq!(
            append_image_stamp(&fx::text_en(), &a, &img, false, 0.0, &l),
            Err(SaveError::Invalid)
        );
    }
}

#[test]
fn sign_image_input_bytes_limit_is_exact() {
    let pad = vec![0u8; fx::text_en().len()];
    let img = png_raw(
        &ihdr(1, 1, [8, 2, 0, 0, 0]),
        &[(b"teXt", &pad)],
        &[0, 1, 2, 3],
    );
    let limit = |max_input_bytes| Limits {
        max_input_bytes,
        ..Limits::default()
    };
    put(&img, false, 0.0, &limit(img.len())).unwrap();
    assert_eq!(
        put(&img, false, 0.0, &limit(img.len() - 1)),
        Err(SaveError::Invalid)
    );
}

#[test]
fn sign_image_png_zero_size_is_invalid() {
    assert_eq!(
        err(&png_raw(&ihdr(0, 4, [8, 2, 0, 0, 0]), &[], &[0; 4])),
        SaveError::Invalid
    );
    assert_eq!(
        err(&png_raw(&ihdr(4, 0, [8, 2, 0, 0, 0]), &[], &[])),
        SaveError::Invalid
    );
}

#[test]
fn sign_image_png_all_filters_decode_exactly() {
    let px = |x: u32, y: u32| {
        let v = |c: u32| (((x * 7 + y * 13) * 31) ^ (c * 57 + x * y * 11)) as u8;
        [v(0), v(1), v(2), v(3)]
    };
    let (rgb, alpha) = pixels(&ok(&png(4, 40, 6, px)));
    let all: Vec<[u8; 4]> = (0..40)
        .flat_map(|y| (0..4).map(move |x| px(x, y)))
        .collect();
    assert_eq!(
        rgb,
        all.iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect::<Vec<_>>()
    );
    assert_eq!(alpha.unwrap(), all.iter().map(|p| p[3]).collect::<Vec<_>>());
}

#[test]
fn sign_image_png_gray_and_palette() {
    let gray = png_raw(&ihdr(2, 1, [8, 0, 0, 0, 0]), &[], &[0, 7, 200]);
    assert_eq!(pixels(&ok(&gray)), (vec![7, 7, 7, 200, 200, 200], None));
    let ga = png_raw(&ihdr(2, 1, [8, 4, 0, 0, 0]), &[], &[0, 7, 100, 200, 255]);
    assert_eq!(
        pixels(&ok(&ga)),
        (vec![7, 7, 7, 200, 200, 200], Some(vec![100, 255]))
    );
    let head = ihdr(3, 1, [8, 3, 0, 0, 0]);
    let plte = [1, 2, 3, 4, 5, 6, 7, 8, 9];
    let pal = |p: &[u8], rows: &[u8]| png_raw(&head, &[(b"PLTE", p)], rows);
    assert_eq!(
        pixels(&ok(&pal(&plte, &[0, 2, 0, 1]))).0,
        [7, 8, 9, 1, 2, 3, 4, 5, 6]
    );
    ok(&pal(&[0; 768], &[0, 0, 0, 0]));
    for bad in [&[0u8; 771][..], &[0; 4], &[]] {
        assert_eq!(err(&pal(bad, &[0, 0, 0, 0])), SaveError::Invalid);
    }
}

#[test]
fn sign_image_png_header_errors_are_exact() {
    let row = [0, 1, 2, 3];
    let with = |tail| err(&png_raw(&ihdr(1, 1, tail), &[], &row));
    assert_eq!(with([16, 2, 0, 0, 0]), SaveError::Unsupported);
    assert_eq!(with([8, 2, 0, 0, 1]), SaveError::Unsupported);
    assert_eq!(with([8, 2, 1, 0, 0]), SaveError::Invalid);
    assert_eq!(with([8, 2, 0, 1, 0]), SaveError::Invalid);
    let head = ihdr(1, 1, [8, 2, 0, 0, 0]);
    assert_eq!(
        err(&png_raw(&head, &[(b"IHDR", &head)], &row)),
        SaveError::Invalid
    );
    let long = [&head[..], &[0]].concat();
    assert_eq!(err(&png_raw(&long, &[], &row)), SaveError::Invalid);
    // IEND より後ろは読まない。
    let mut tail = png_raw(&head, &[], &row);
    tail.extend([0xFF; 4]);
    tail.extend(b"IDAT");
    ok(&tail);
}

fn seg(m: u8, body: &[u8]) -> Vec<u8> {
    let mut v = vec![0xFF, m];
    v.extend((body.len() as u16 + 2).to_be_bytes());
    v.extend(body);
    v
}

fn sof(m: u8, precision: u8, w: u16, h: u16, comps: u8) -> Vec<u8> {
    let mut b = vec![precision];
    b.extend(h.to_be_bytes());
    b.extend(w.to_be_bytes());
    b.push(comps);
    for i in 0..comps {
        b.extend([i + 1, 0x11, 0]);
    }
    seg(m, &b)
}

fn jpg(parts: &[Vec<u8>]) -> Vec<u8> {
    [vec![0xFF, 0xD8], parts.concat(), vec![0xFF, 0xD9]].concat()
}

#[test]
fn sign_image_jpeg_header_is_read_exactly() {
    let info = |img: &[u8]| {
        let d = open_lopdf(&ok(img), "", &Limits::default()).unwrap();
        let im = image_of(&d, &last_annot(&d));
        let n = |k: &[u8]| im.dict.get(k).unwrap().as_i64().unwrap();
        let cs = im.dict.get(b"ColorSpace").unwrap().as_name().unwrap();
        (n(b"Width"), n(b"Height"), cs.to_vec())
    };
    assert_eq!(
        info(&jpg(&[sof(0xC0, 8, 0x0102, 0x0304, 1)])),
        (258, 772, b"DeviceGray".to_vec())
    );
    // 256 バイト以上の区画・埋め草の FF・中身の無い区画を飛び越す。
    let skipped = jpg(&[
        seg(0xE0, &[0; 300]),
        vec![0xFF],
        seg(0xE2, &[]),
        sof(0xC0, 8, 8, 9, 3),
    ]);
    assert_eq!(info(&skipped), (8, 9, b"DeviceRGB".to_vec()));
    let lossless = jpg(&[sof(0xC3, 8, 8, 8, 3), sof(0xC0, 8, 8, 8, 3)]);
    assert_eq!(err(&lossless), SaveError::Invalid);
    assert_eq!(err(&jpg(&[sof(0xC0, 12, 8, 8, 3)])), SaveError::Unsupported);
    assert_eq!(err(&jpg(&[sof(0xC0, 8, 8, 8, 4)])), SaveError::Unsupported);
}

#[test]
fn sign_image_jpeg_transparent_without_white_has_no_smask() {
    // 一様な灰色 128 の 8x8（量子化表は全部 1、ハフマンは記号 0 だけ）。
    let one_code = |class: u8| seg(0xC4, &[&[class, 1][..], &[0; 15], &[0]].concat());
    let gray = jpg(&[
        seg(0xDB, &[&[0][..], &[1; 64]].concat()),
        sof(0xC0, 8, 8, 8, 1),
        one_code(0x00),
        one_code(0x10),
        seg(0xDA, &[1, 1, 0, 0, 0x3F, 0]),
        vec![0x3F],
    ]);
    let l = Limits {
        max_stream_bytes: 8 * 8 * 4, // ちょうど
        ..Limits::default()
    };
    let (rgb, alpha) = pixels(&put(&gray, true, 0.0, &l).unwrap());
    assert_eq!(rgb, [128; 192]);
    assert_eq!(alpha, None);
}

#[test]
fn sign_image_oblique_rotation_bounding_rect() {
    let saved = put(&png(2, 2, 2, red), false, 30.0, &Limits::default()).unwrap();
    let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let a = last_annot(&d);
    let r = a.get(b"Rect").unwrap().as_array().unwrap();
    for (got, want) in r.iter().zip([91.699, 79.019, 208.301, 180.981]) {
        assert!((got.as_float().unwrap() - want).abs() < 0.01, "{r:?}");
    }
}

#[test]
fn sign_image_jpeg_strip_keeps_standalone_markers() {
    // 長さを持たない印（TEM・RST）はそのまま写し、次の区画から読み続ける。
    let head = sof(0xC0, 8, 8, 8, 3);
    let marks = vec![0xFF, 0x01, 0xFF, 0xD0, 0xFF, 0xD7];
    let img = jpg(&[head.clone(), marks.clone(), seg(0xFE, b"SECRET-COM")]);
    let d = open_lopdf(&ok(&img), "", &Limits::default()).unwrap();
    assert_eq!(image_of(&d, &last_annot(&d)).content, jpg(&[head, marks]));
}

#[test]
fn sign_image_jpeg_without_eoi_is_accepted() {
    let img = [vec![0xFF, 0xD8], sof(0xC0, 8, 8, 8, 3)].concat();
    let d = open_lopdf(&ok(&img), "", &Limits::default()).unwrap();
    assert_eq!(image_of(&d, &last_annot(&d)).content, img);
}

#[test]
fn sign_image_png_without_iend_is_accepted() {
    let img = png_raw(&ihdr(1, 1, [8, 2, 0, 0, 0]), &[], &[0, 1, 2, 3]);
    assert_eq!(pixels(&ok(&img[..img.len() - 12])), (vec![1, 2, 3], None));
}
