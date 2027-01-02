//! 画像をヘッダだけ見て、復号させてよいかを決める（画面・PDF・挿入で共用）。

use std::borrow::Cow;
use std::sync::Arc;

/// 貼れる画像ファイルの大きさの上限（バイト）。
pub const MAX_IMAGE_BYTES: u64 = 50 << 20;
pub const MSG_IMAGE_TOO_LARGE: &str = "画像が大きすぎます（50MB まで）";
pub const MSG_IMAGE_FORMAT: &str = "この画像の形式には対応していません（PNG・JPEG・GIF のみ）";
pub const MSG_IMAGE_BROKEN: &str = "画像の大きさを読み取れません（壊れている可能性があります）";

/// 確かめ済みの画像（中身・拡張子・画素の大きさ）。
#[derive(Clone, Debug, PartialEq)]
pub struct CheckedImage {
    pub data: Arc<[u8]>,
    pub ext: &'static str,
    pub pixels: (u32, u32),
}

/// 中身から形式を見て、PNG / JPEG / GIF なら拡張子を返す。
pub fn image_ext(data: &[u8]) -> Option<&'static str> {
    match data {
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        _ => None,
    }
}

/// 貼る画像の中身を確かめる（大きさ・形式・画素数）。向きを EXIF で持つ JPEG は立てて返す。
pub fn check_image(data: Vec<u8>) -> Result<CheckedImage, &'static str> {
    if data.len() as u64 > MAX_IMAGE_BYTES {
        return Err(MSG_IMAGE_TOO_LARGE);
    }
    let ext = image_ext(&data).ok_or(MSG_IMAGE_FORMAT)?;
    let pixels = image_pixels(&data).ok_or(MSG_IMAGE_BROKEN)?;
    if u64::from(pixels.0) * u64::from(pixels.1) > MAX_IMAGE_PIXELS {
        return Err(MSG_IMAGE_TOO_LARGE);
    }
    let (data, pixels) = match upright_jpeg(&data) {
        Some(turned) => {
            let pixels = image_pixels(&turned).ok_or(MSG_IMAGE_BROKEN)?;
            (turned, pixels)
        }
        None => (data, pixels),
    };
    Ok(CheckedImage {
        data: data.into(),
        ext,
        pixels,
    })
}

/// 画像の効果（`a:blip` の子。値は 1/1000 %）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlipEffect {
    /// `a:alphaModFix`: 不透明度を掛ける。
    Alpha(i32),
    /// `a:lum`: 明るさとコントラスト（どちらも -100000〜100000）。
    Lum { bright: i32, contrast: i32 },
    /// `a:grayscl`
    Gray,
    /// `a:biLevel`: しきい値より明るければ白、ほかは黒。
    BiLevel(i32),
}

/// 効果を順に掛けた画像。透けないものは JPEG のまま、ほかは PNG で返す。復号できなければ `None`。
pub fn apply_effects(data: &[u8], effects: &[BlipEffect]) -> Option<Vec<u8>> {
    use ::image::ImageFormat;
    let mut img = ::image::load_from_memory(&drawable(data)?)
        .ok()?
        .into_rgba8();
    let unit = |v: i32| v as f32 / 100_000.0;
    for px in img.pixels_mut() {
        let [r, g, b, a] = px.0;
        let mut c = [r, g, b].map(|v| f32::from(v) / 255.0);
        let mut a = f32::from(a) / 255.0;
        let luma = |c: [f32; 3]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
        for e in effects {
            match *e {
                BlipEffect::Alpha(k) => a *= unit(k).clamp(0.0, 1.0),
                BlipEffect::Lum { bright, contrast } => {
                    let k = unit(contrast).clamp(-1.0, 0.99);
                    let k = if k > 0.0 { 1.0 / (1.0 - k) } else { 1.0 + k };
                    c = c.map(|v| ((v - 0.5) * k + 0.5 + unit(bright)).clamp(0.0, 1.0));
                }
                BlipEffect::Gray => c = [luma(c); 3],
                BlipEffect::BiLevel(t) => {
                    c = [if luma(c) >= unit(t) { 1.0 } else { 0.0 }; 3];
                }
            }
        }
        let byte = |v: f32| (v * 255.0).round() as u8;
        px.0 = [byte(c[0]), byte(c[1]), byte(c[2]), byte(a)];
    }
    let mut out = std::io::Cursor::new(Vec::new());
    let opaque = !effects.iter().any(|e| matches!(e, BlipEffect::Alpha(_)));
    if opaque && data.starts_with(&[0xFF, 0xD8]) {
        let rgb = ::image::DynamicImage::ImageRgba8(img).into_rgb8();
        rgb.write_to(&mut out, ImageFormat::Jpeg).ok()?;
    } else {
        img.write_to(&mut out, ImageFormat::Png).ok()?;
    }
    Some(out.into_inner())
}

/// 復号してよい画素数の上限（アニメーションは全コマの合計）。
pub const MAX_IMAGE_PIXELS: u64 = 100_000_000;

/// 画素の大きさ（幅, 高さ）をヘッダから読む。PNG・JPEG・GIF・BMP・TIFF・WebP。
pub fn image_pixels(d: &[u8]) -> Option<(u32, u32)> {
    let size = match d {
        [0x89, b'P', b'N', b'G', ..] => {
            if d.get(12..16)? != b"IHDR" {
                return None;
            }
            (be32(d, 16)?, be32(d, 20)?)
        }
        [b'G', b'I', b'F', b'8', ..] => (le(d, 6, 2)?, le(d, 8, 2)?),
        [0xFF, 0xD8, ..] => jpeg_pixels(d)?,
        [b'B', b'M', ..] if le(d, 14, 4)? == 12 => (le(d, 18, 2)?, le(d, 20, 2)?),
        [b'B', b'M', ..] => (
            (le(d, 18, 4)? as i32).unsigned_abs(),
            (le(d, 22, 4)? as i32).unsigned_abs(),
        ),
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => tiff_pixels(d)?,
        [b'R', b'I', b'F', b'F', ..] if d.get(8..12)? == b"WEBP" => webp(d)?.0,
        _ => return None,
    };
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// 横向きで撮って向き（EXIF）で立てている JPEG を、向きのとおりに並べ直して書き直す。
/// 大きさや PDF は向きを見ないので、そのまま入れると写真がつぶれる。直さなくてよいものは `None`。
/// 呼ぶ前に画素数の上限を確かめること。
pub fn upright_jpeg(d: &[u8]) -> Option<Vec<u8>> {
    use ::image::{DynamicImage, ImageDecoder, ImageEncoder, metadata::Orientation};
    let mut decoder = ::image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(d)).ok()?;
    let orientation = decoder.orientation().ok()?;
    if orientation == Orientation::NoTransforms {
        return None;
    }
    let icc = decoder.icc_profile().ok().flatten();
    let mut full = DynamicImage::from_decoder(decoder).ok()?;
    full.apply_orientation(orientation);
    let mut out = Vec::new();
    let mut encoder = ::image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
    if let Some(icc) = icc {
        // 色の定義を持てなければ、そのまま（色がわずかに変わるだけ）
        let _ = encoder.set_icc_profile(icc);
    }
    full.write_with_encoder(encoder).ok()?;
    Some(out)
}

/// 復号器に渡してよい中身。大きさが読めない・上限を超えるものは `None`。
/// GIF は最初のコマだけにする（画面も PDF も最初のコマしか描かないのに、復号は全コマを持つ）。
pub fn drawable(d: &[u8]) -> Option<Cow<'_, [u8]>> {
    if crate::metafile::is_metafile(d) {
        // 返る中身は BMP・PNG・JPEG なので、下の確かめを1回だけ通る。
        let picture = crate::metafile::picture(d);
        if crate::metafile::is_metafile(&picture) {
            return None;
        }
        return drawable(&picture).map(|p| Cow::Owned(p.into_owned()));
    }
    let (mut w, mut h) = image_pixels(d)?;
    let mut frames = 1;
    let mut out = Cow::Borrowed(d);
    if d.starts_with(b"GIF8") {
        let (end, fw, fh) = gif_first_frame(d)?;
        // コマが画面より大きいと、復号器はコマの大きさで確保する。
        (w, h) = (w.max(fw), h.max(fh));
        if d.get(end..) != Some(&[0x3B]) {
            let mut first = d.get(..end)?.to_vec();
            first.push(0x3B);
            out = Cow::Owned(first);
        }
    } else if d.starts_with(b"RIFF") {
        frames = webp(d)?.1.max(1);
    }
    let total = u64::from(w)
        .saturating_mul(u64::from(h))
        .saturating_mul(frames);
    (total <= MAX_IMAGE_PIXELS).then_some(out)
}

fn le(d: &[u8], i: usize, n: usize) -> Option<u32> {
    let b = d.get(i..i.checked_add(n)?)?;
    Some(b.iter().rev().fold(0, |v, &x| v << 8 | u32::from(x)))
}

fn be16(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes([*d.get(i)?, *d.get(i + 1)?])))
}

fn be32(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(i..i + 4)?.try_into().ok()?))
}

/// JPEG の SOF の印から大きさを読む。
fn jpeg_pixels(d: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    loop {
        if *d.get(i)? != 0xFF {
            return None;
        }
        let m = *d.get(i + 1)?;
        match m {
            0xFF => i += 1, // 詰め物
            0x01 | 0xD0..=0xD7 => i += 2,
            0xC0..=0xCF if !matches!(m, 0xC4 | 0xC8 | 0xCC) => {
                return Some((be16(d, i + 7)?, be16(d, i + 5)?));
            }
            _ => i += 2 + usize::try_from(be16(d, i + 2)?).ok()?,
        }
    }
}

/// 最初の IFD の幅（256）と高さ（257）。同じ印が重なるときは大きい方。
fn tiff_pixels(d: &[u8]) -> Option<(u32, u32)> {
    let big = d.starts_with(b"MM");
    let num = |i: usize, n: usize| -> Option<u32> {
        let v = le(d, i, n)?;
        Some(if big {
            v.swap_bytes() >> (32 - 8 * n)
        } else {
            v
        })
    };
    let ifd = usize::try_from(num(4, 4)?).ok()?;
    let (mut w, mut h) = (0, 0);
    for k in 0..num(ifd, 2)? as usize {
        let e = ifd.checked_add(2 + 12 * k)?;
        let tag = num(e, 2)?;
        if tag == 256 || tag == 257 {
            let v = num(e + 8, if num(e + 2, 2)? == 3 { 2 } else { 4 })?;
            let side = if tag == 256 { &mut w } else { &mut h };
            *side = v.max(*side);
        }
    }
    Some((w, h))
}

/// WebP の（大きさ, アニメーションのコマ数）。大きさは出てくる中の最大。
fn webp(d: &[u8]) -> Option<((u32, u32), u64)> {
    let (mut w, mut h, mut frames) = (0, 0, 0);
    let mut i = 12usize;
    while let (Some(kind), Some(len)) = (d.get(i..i + 4), le(d, i + 4, 4)) {
        let p = i + 8;
        let size = match kind {
            b"VP8X" => Some((le(d, p + 4, 3)? + 1, le(d, p + 7, 3)? + 1)),
            b"VP8 " => Some((le(d, p + 6, 2)? & 0x3FFF, le(d, p + 8, 2)? & 0x3FFF)),
            b"VP8L" => {
                let v = le(d, p + 1, 4)?;
                Some(((v & 0x3FFF) + 1, (v >> 14 & 0x3FFF) + 1))
            }
            _ => None,
        };
        if let Some((a, b)) = size {
            (w, h) = (w.max(a), h.max(b));
        }
        frames += u64::from(kind == b"ANMF");
        // 中身は偶数の長さに詰める。
        i = p.checked_add(usize::try_from(len).ok()?.checked_add(len as usize & 1)?)?;
    }
    Some(((w, h), frames))
}

/// GIF の最初のコマの終わりの位置と、そのコマの大きさ。
fn gif_first_frame(d: &[u8]) -> Option<(usize, u32, u32)> {
    let table = |packed: u8| {
        if packed & 0x80 != 0 {
            3usize << ((packed & 7) + 1)
        } else {
            0
        }
    };
    let skip = |mut i: usize| loop {
        let n = usize::from(*d.get(i)?);
        i += 1 + n;
        if n == 0 {
            return Some(i);
        }
    };
    let mut i = 13 + table(*d.get(10)?);
    loop {
        match *d.get(i)? {
            0x21 => i = skip(i + 2)?,
            0x2C => {
                let (w, h) = (le(d, i + 5, 2)?, le(d, i + 7, 2)?);
                let data = i + 10 + table(*d.get(i + 9)?);
                return Some((skip(data + 1)?, w, h));
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut d = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        d.extend(w.to_be_bytes());
        d.extend(h.to_be_bytes());
        d
    }

    /// `w`×`h` の画面に、同じ大きさのコマが `n` 個の GIF。
    fn gif(w: u16, h: u16, n: usize) -> Vec<u8> {
        let size = [w.to_le_bytes(), h.to_le_bytes()].concat();
        let mut d = [&b"GIF89a"[..], &size, &[0, 0, 0]].concat();
        for _ in 0..n {
            d.extend([0x2C, 0, 0, 0, 0]);
            d.extend(&size);
            d.extend([0, 2, 1, 0, 0]);
        }
        d.push(0x3B);
        d
    }

    #[test]
    fn drawable_stops_at_the_pixel_limit() {
        assert!(drawable(&png(10_000, 10_000)).is_some());
        assert!(drawable(&png(10_000, 10_001)).is_none());
        assert!(drawable(&png(u32::MAX, u32::MAX)).is_none());
        assert!(drawable(&gif(20_000, 20_000, 1)).is_none());
        assert!(drawable(b"\x89PNG").is_none());
        let mut bmp = b"BM".to_vec();
        bmp.resize(14, 0);
        for v in [40i32, 640, -480] {
            bmp.extend(v.to_le_bytes());
        }
        assert_eq!(image_pixels(&bmp), Some((640, 480)));
        let tiff = [
            &b"MM\0\x2a\0\0\0\x08\0\x02"[..],
            &[1, 0, 0, 3, 0, 0, 0, 1, 2, 0x80, 0, 0],
            &[1, 1, 0, 4, 0, 0, 0, 1, 0, 0, 1, 0xE0],
        ]
        .concat();
        assert_eq!(image_pixels(&tiff), Some((640, 480)));
    }

    #[test]
    fn effects_change_the_pixels_to_draw() {
        let mut png = std::io::Cursor::new(Vec::new());
        ::image::RgbaImage::from_pixel(1, 1, ::image::Rgba([200, 40, 40, 255]))
            .write_to(&mut png, ::image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let px = |e: &[BlipEffect]| {
            let out = apply_effects(&png, e).unwrap();
            ::image::load_from_memory(&out)
                .unwrap()
                .into_rgba8()
                .get_pixel(0, 0)
                .0
        };
        assert_eq!(px(&[BlipEffect::Alpha(50_000)]), [200, 40, 40, 128]);
        assert_eq!(px(&[BlipEffect::Gray]), [88, 88, 88, 255]);
        assert_eq!(px(&[BlipEffect::BiLevel(50_000)]), [0, 0, 0, 255]);
        let bright = BlipEffect::Lum {
            bright: 100_000,
            contrast: 0,
        };
        assert_eq!(px(&[bright]), [255, 255, 255, 255]);
    }

    #[test]
    fn animated_images_do_not_multiply() {
        let one = gif(9, 9, 1);
        assert_eq!(drawable(&gif(9, 9, 500)).as_deref(), Some(&one[..]));
        assert!(matches!(drawable(&one), Some(Cow::Borrowed(_))));
        // WebP: 10000x10000 のコマが2つ。
        let mut w = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0".to_vec();
        w.extend([0x0F, 0x27, 0, 0x0F, 0x27, 0]);
        w.extend(b"ANMF\0\0\0\0");
        assert!(drawable(&w).is_some());
        w.extend(b"ANMF\0\0\0\0");
        assert!(drawable(&w).is_none());
    }

    #[test]
    fn jpeg_with_exif_orientation_is_turned_upright() {
        // 4x2 の JPEG に「時計回りに 90 度」の向きを付ける
        let mut jpeg = Vec::new();
        ::image::RgbImage::new(4, 2)
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                ::image::ImageFormat::Jpeg,
            )
            .unwrap();
        assert_eq!(upright_jpeg(&jpeg), None);
        let exif: &[u8] = &[
            0xFF, 0xE1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, b'M', b'M', 0, 42, 0, 0, 0, 8, 0,
            1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0,
        ];
        jpeg.splice(2..2, exif.iter().copied());
        let turned = upright_jpeg(&jpeg).unwrap();
        assert_eq!(image_pixels(&turned), Some((2, 4)));
        assert_eq!(upright_jpeg(&turned), None);
    }
}
