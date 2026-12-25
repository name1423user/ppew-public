//! 画像の署名（PD-M4-2a）。PNG・JPEG をスタンプ注釈の外観（/XObject /Image）として追記保存で置く。
//! 画像は外部入力なので、バイト数・画素数・展開後の大きさを展開の前に計算して断る。
//! shortcut: PNG は 8 ビット・インターレースなし（グレー・RGB・パレット・各アルファ付き）だけ。
//! JPEG は透明化しないときはデコードせず埋め込む（グレー・RGB。位置情報などの入る区画は落とす）。透明化するときだけ zune-jpeg でデコードする。

use lopdf::{Document, Object, Stream, dictionary};

use super::{Annotation, SaveError, Spec, append, reals};
use crate::load::{Limits, guard};

/// 埋め込む画像（検証済み）。
pub(super) struct Prepared {
    w: u32,
    h: u32,
    pixels: Pixels,
}

enum Pixels {
    /// 付帯情報を落とした JPEG のバイト列（/DCTDecode）。
    Jpeg { data: Vec<u8>, gray: bool },
    /// RGB 8 ビットと、あれば 8 ビットのアルファ（/SMask）。
    Rgb {
        rgb: Vec<u8>,
        alpha: Option<Vec<u8>>,
    },
}

/// 画像（PNG か JPEG）を署名として `annotation.rect`（`kind` は `Stamp`）に置く。`rotation` は度（反時計回り、中心まわり。
/// 注釈の枠は回した後の外接）。`transparent_white` は白に近い色を透明にする（JPEG は一度デコードして /SMask にする）。
pub fn append_image_stamp(
    data: &[u8],
    annotation: &Annotation,
    image: &[u8],
    transparent_white: bool,
    rotation: f32,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    let turn = (transparent_white, rotation);
    image_stamp(data, annotation, image, turn, None, limits)
}

/// [`append_image_stamp`] の暗号化した PDF 版。
pub fn append_image_stamp_with_password(
    data: &[u8],
    annotation: &Annotation,
    image: &[u8],
    transparent_white: bool,
    rotation: f32,
    password: &str,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    let turn = (transparent_white, rotation);
    image_stamp(data, annotation, image, turn, Some(password), limits)
}

fn image_stamp(
    data: &[u8],
    annotation: &Annotation,
    image: &[u8],
    (transparent_white, rotation): (bool, f32),
    password: Option<&str>,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    if annotation.kind != super::AnnotationKind::Stamp
        || crate::model::check_len(&annotation.contents).is_err()
        || !rotation.is_finite()
    {
        return Err(SaveError::Invalid);
    }
    guard(|| {
        Ok(prepare(image, transparent_white, limits).and_then(|img| {
            let spec = Spec::Image {
                img: &img,
                angle: rotation,
            };
            append(data, annotation, &spec, super::Act::Add, password, limits)
        }))
    })
    .map_err(SaveError::from)?
}

/// 画像の大きさ（画素）。置けない形式・壊れた物・大きすぎる物は `None`。
pub fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let limits = Limits::default();
    guard(|| Ok(prepare(bytes, false, &limits).ok().map(|p| (p.w, p.h)))).ok()?
}

fn prepare(bytes: &[u8], transparent: bool, limits: &Limits) -> Result<Prepared, SaveError> {
    if bytes.len() > limits.max_input_bytes {
        return Err(SaveError::Invalid);
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let p = jpeg(bytes, limits)?;
        if transparent {
            jpeg_transparent(bytes, p, limits)
        } else {
            Ok(p)
        }
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(bytes, transparent, limits)
    } else {
        Err(SaveError::Invalid)
    }
}

fn check_pixels(w: u32, h: u32, limits: &Limits) -> Result<(), SaveError> {
    let n = u64::from(w) * u64::from(h);
    if w == 0 || h == 0 || n > limits.max_image_pixels {
        return Err(SaveError::Invalid);
    }
    Ok(())
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn jpeg(b: &[u8], limits: &Limits) -> Result<Prepared, SaveError> {
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            return Err(SaveError::Invalid);
        }
        let m = b[i + 1];
        if m == 0xFF {
            i += 1;
            continue;
        }
        // mutants: equivalent — 上位は 8 ビット左シフトで下位と重ならないので `|` と `^` は同じ
        let len = usize::from(b[i + 2]) << 8 | usize::from(b[i + 3]);
        if matches!(m, 0xC0..=0xC2) {
            let s = b.get(i + 4..i + 4 + 6).ok_or(SaveError::Invalid)?;
            let (h, w) = (
                // mutants: equivalent — 上位は 8 ビット左シフトで下位と重ならないので `|` と `^` は同じ
                u32::from(s[1]) << 8 | u32::from(s[2]),
                // mutants: equivalent — 上位は 8 ビット左シフトで下位と重ならないので `|` と `^` は同じ
                u32::from(s[3]) << 8 | u32::from(s[4]),
            );
            if s[0] != 8 || !matches!(s[5], 1 | 3) {
                return Err(SaveError::Unsupported);
            }
            check_pixels(w, h, limits)?;
            return Ok(Prepared {
                w,
                h,
                pixels: Pixels::Jpeg {
                    data: strip_metadata(b)?,
                    gray: s[5] == 1,
                },
            });
        }
        // SOS・EOI・他の SOF（算術符号・ロスレス）に先に当たったら、サイズが分からないので断る。
        if matches!(m, 0xC3 | 0xC5..=0xCF | 0xD8 | 0xD9 | 0xDA) || len < 2 {
            return Err(SaveError::Invalid);
        }
        i += 2 + len;
    }
    Err(SaveError::Invalid)
}

/// 撮影場所などが入る APP1（EXIF・XMP）・APP13（IPTC）・コメントの区画と、EOI より後ろ（別の画像）を落とす。
/// 画素と色に要る区画（APP0・APP2 の ICC・APP14）は残す。
fn strip_metadata(b: &[u8]) -> Result<Vec<u8>, SaveError> {
    let mut out = b.get(..2).ok_or(SaveError::Invalid)?.to_vec();
    let mut i = 2;
    while i + 2 <= b.len() {
        if b[i] != 0xFF {
            return Err(SaveError::Invalid);
        }
        let m = b[i + 1];
        match m {
            0xFF => i += 1,
            0xD9 => {
                out.extend_from_slice(&b[i..i + 2]);
                break;
            }
            0x01 | 0xD0..=0xD7 => {
                out.extend_from_slice(&b[i..i + 2]);
                i += 2;
            }
            _ => {
                let len = b.get(i + 2..i + 4).ok_or(SaveError::Invalid)?;
                let len = usize::from(u16::from_be_bytes([len[0], len[1]]));
                let seg = b.get(i..i + 2 + len).filter(|_| len >= 2);
                let seg = seg.ok_or(SaveError::Invalid)?;
                if !matches!(m, 0xE1 | 0xED | 0xFE) {
                    out.extend_from_slice(seg);
                }
                i += seg.len();
                if m == 0xDA {
                    // 圧縮データ。FF 00 と再開の印（D0〜D7）はデータの一部。
                    let end = b[i..]
                        .windows(2)
                        .position(|w| w[0] == 0xFF && !matches!(w[1], 0x00 | 0xD0..=0xD7))
                        .map_or(b.len(), |n| i + n);
                    out.extend_from_slice(&b[i..end]);
                    i = end;
                }
            }
        }
    }
    Ok(out)
}

/// JPEG をデコードして白を透明にする。大きさは `jpeg` で検査済みの画素数の上限内、デコーダにも幅・高さの上限を渡す。
fn jpeg_transparent(b: &[u8], p: Prepared, limits: &Limits) -> Result<Prepared, SaveError> {
    use zune_jpeg::zune_core::{
        bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions,
    };
    let (w, h) = (p.w as usize, p.h as usize);
    // RGB（3バイト）で出す分と、アルファ（1バイト）を足した大きさを展開の前に断る。
    let need = w.checked_mul(h).and_then(|n| n.checked_mul(4));
    if need.is_none_or(|n| n > limits.max_stream_bytes) {
        return Err(SaveError::Invalid);
    }
    let opts = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(w)
        .set_max_height(h)
        .set_strict_mode(false);
    let mut dec = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(b), opts);
    let rgb = guard_decode(|| dec.decode())?;
    if rgb.len() != w * h * 3 {
        return Err(SaveError::Invalid);
    }
    let alpha = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| white_ramp(c[0].min(c[1]).min(c[2])))
        .collect::<Vec<_>>();
    let alpha = alpha.iter().any(|&a| a != 255).then_some(alpha);
    Ok(Prepared {
        w: p.w,
        h: p.h,
        pixels: Pixels::Rgb { rgb, alpha },
    })
}

fn guard_decode<T, E>(f: impl FnOnce() -> Result<T, E>) -> Result<T, SaveError> {
    f().map_err(|_| SaveError::Invalid)
}

fn png(b: &[u8], transparent: bool, limits: &Limits) -> Result<Prepared, SaveError> {
    let (mut hdr, mut plte, mut idat) = (None, Vec::new(), Vec::new());
    let mut i = 8;
    while i + 8 <= b.len() {
        let len = be32(&b[i..]) as usize;
        let ty = &b[i + 4..i + 8];
        let body = b
            .get(i + 8..i + 8 + len)
            .filter(|_| i + 12 + len <= b.len())
            .ok_or(SaveError::Invalid)?;
        match ty {
            b"IHDR" if hdr.is_none() && len == 13 => hdr = Some(body),
            b"IHDR" => return Err(SaveError::Invalid),
            b"PLTE" => plte = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        i += 12 + len;
    }
    let h = hdr.ok_or(SaveError::Invalid)?;
    let (w, ht, depth, color, comp, filt, interlace) =
        (be32(h), be32(&h[4..]), h[8], h[9], h[10], h[11], h[12]);
    check_pixels(w, ht, limits)?;
    if comp != 0 || filt != 0 {
        return Err(SaveError::Invalid);
    }
    let ch = match color {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return Err(SaveError::Invalid),
    };
    if depth != 8 || interlace != 0 {
        return Err(SaveError::Unsupported);
    }
    if color == 3 && (plte.is_empty() || plte.len() % 3 != 0 || plte.len() > 768) {
        return Err(SaveError::Invalid);
    }
    // 展開の前に、展開後（画素＋フィルタ1バイト）と RGBA 相当の大きさを計算して断る。
    let (wu, hu) = (w as usize, ht as usize);
    let stride = wu.checked_mul(ch).ok_or(SaveError::Invalid)?;
    let raw_len = hu.checked_mul(stride + 1).ok_or(SaveError::Invalid)?;
    let out_len = wu
        .checked_mul(hu)
        .and_then(|n| n.checked_mul(4))
        .ok_or(SaveError::Invalid)?;
    if raw_len.max(out_len) > limits.max_stream_bytes {
        return Err(SaveError::Invalid);
    }
    let mut raw = Stream::new(dictionary! { "Filter" => "FlateDecode" }, idat)
        .get_plain_content_with_limit(raw_len)
        .map_err(|_| SaveError::Invalid)?;
    if raw.len() != raw_len {
        return Err(SaveError::Invalid);
    }
    unfilter(&mut raw, stride, ch)?;
    let mut rgb = Vec::with_capacity(wu * hu * 3);
    let mut alpha = Vec::with_capacity(wu * hu);
    for row in raw.chunks_exact(stride + 1) {
        for px in row[1..].chunks_exact(ch) {
            let (c, a) = match (color, px) {
                (0, [g]) => ([*g; 3], 255),
                (2, [r, g, b]) => ([*r, *g, *b], 255),
                (3, [n]) => {
                    let p = plte.get(usize::from(*n) * 3..usize::from(*n) * 3 + 3);
                    let p = p.ok_or(SaveError::Invalid)?;
                    ([p[0], p[1], p[2]], 255)
                }
                (4, [g, a]) => ([*g; 3], *a),
                (6, [r, g, b, a]) => ([*r, *g, *b], *a),
                _ => return Err(SaveError::Invalid),
            };
            let a = if transparent {
                (u16::from(a) * u16::from(white_ramp(c[0].min(c[1]).min(c[2]))) / 255) as u8
            } else {
                a
            };
            rgb.extend_from_slice(&c);
            alpha.push(a);
        }
    }
    let alpha = alpha.iter().any(|&a| a != 255).then_some(alpha);
    Ok(Prepared {
        w,
        h: ht,
        pixels: Pixels::Rgb { rgb, alpha },
    })
}

/// 255（不透明）〜0（透明）。明るさ（最小のチャンネル）が 240 以上は透明、160 以下は不透明、間は線形。
fn white_ramp(min: u8) -> u8 {
    match min {
        ..=160 => 255,
        240.. => 0,
        m => ((240 - u16::from(m)) * 255 / 80) as u8,
    }
}

fn unfilter(raw: &mut [u8], stride: usize, bpp: usize) -> Result<(), SaveError> {
    let rows = raw.len() / (stride + 1);
    for y in 0..rows {
        let (done, cur) = raw.split_at_mut(y * (stride + 1));
        let prev = (y > 0).then(|| &done[(y - 1) * (stride + 1) + 1..]);
        let (ft, line) = cur[..stride + 1]
            .split_first_mut()
            .ok_or(SaveError::Invalid)?;
        for x in 0..stride {
            let a = if x >= bpp { line[x - bpp] } else { 0 };
            let b = prev.map_or(0, |p| p[x]);
            let c = if x >= bpp {
                prev.map_or(0, |p| p[x - bpp])
            } else {
                0
            };
            let add = match *ft {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => paeth(a, b, c),
                _ => return Err(SaveError::Invalid),
            };
            line[x] = line[x].wrapping_add(add);
        }
    }
    Ok(())
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (i16::from(a), i16::from(b), i16::from(c));
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// 外観（回した後の外接を注釈の枠にする）。`rect` は回す前の枠。戻りは（注釈の枠, 外観）。
pub(super) fn appearance(rect: [f32; 4], angle: f32) -> Result<([f32; 4], Stream), SaveError> {
    let [l, b, r, t] = rect;
    let (w, h) = (r - l, t - b);
    let (s, c) = angle.to_radians().sin_cos();
    let (hx, hy) = (
        c.abs() * w / 2.0 + s.abs() * h / 2.0,
        s.abs() * w / 2.0 + c.abs() * h / 2.0,
    );
    let (cx, cy) = ((l + r) / 2.0, (b + t) / 2.0);
    let out = [cx - hx, cy - hy, cx + hx, cy + hy];
    if !out.iter().all(|v| v.is_finite()) {
        return Err(SaveError::Invalid);
    }
    let st = Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => reals(&[0.0, 0.0, w, h]),
            "Matrix" => reals(&[c, s, -s, c, 0.0, 0.0]),
            "Resources" => dictionary! {},
        },
        format!("q {w:.3} 0 0 {h:.3} 0 0 cm /Im0 Do Q\n").into_bytes(),
    );
    Ok((out, st))
}

/// 画像（と /SMask）をオブジェクトとして足し、外観の資源に結ぶ。
pub(super) fn add_objects(doc: &mut Document, img: &Prepared, ap: &mut Stream) {
    let mut d = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => i64::from(img.w),
        "Height" => i64::from(img.h),
        "BitsPerComponent" => 8,
    };
    let mut st = match &img.pixels {
        Pixels::Jpeg { data, gray } => {
            d.set("ColorSpace", if *gray { "DeviceGray" } else { "DeviceRGB" });
            d.set("Filter", "DCTDecode");
            Stream::new(d, data.clone())
        }
        Pixels::Rgb { rgb, alpha } => {
            d.set("ColorSpace", "DeviceRGB");
            if let Some(a) = alpha {
                let mut m = Stream::new(
                    dictionary! {
                        "Type" => "XObject", "Subtype" => "Image",
                        "Width" => i64::from(img.w), "Height" => i64::from(img.h),
                        "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
                    },
                    a.clone(),
                );
                let _ = m.compress();
                d.set("SMask", doc.add_object(m));
            }
            Stream::new(d, rgb.clone())
        }
    };
    let _ = st.compress();
    let id = doc.add_object(st);
    ap.dict.set(
        "Resources",
        dictionary! { "XObject" => dictionary! { "Im0" => Object::Reference(id) } },
    );
}
