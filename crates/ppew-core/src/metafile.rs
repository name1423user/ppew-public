//! EMF / WMF（と圧縮した .emz / .wmz）の表示用の代わり。線画は再現しない。
//! 中に貼られた画像が1枚だけならそれを取り出し、ほかは「表示できない図」の絵にする。

const UNSUPPORTED: &[u8] = include_bytes!("unsupported.png");

pub(crate) fn is_metafile(d: &[u8]) -> bool {
    matches!(d, [0x1F, 0x8B, ..] | [0xD7, 0xCD, 0xC6, 0x9A, ..]) || is_emf(d) || is_wmf(d)
}

fn is_emf(d: &[u8]) -> bool {
    d.starts_with(&[1, 0, 0, 0]) && d.get(40..44) == Some(b" EMF")
}

/// 置き場所の情報の無い WMF（種類 1 か 2、ヘッダーは 9 語）。
fn is_wmf(d: &[u8]) -> bool {
    matches!(d, [1 | 2, 0, 9, 0, ..])
}

/// 表示する画像（BMP・PNG・JPEG）。
pub(crate) fn picture(d: &[u8]) -> Vec<u8> {
    embedded(d).unwrap_or_else(|| UNSUPPORTED.to_vec())
}

/// 貼られた画像と、貼り先（左, 上, 幅, 高さ）。
type Blit = ([i64; 4], Vec<u8>);

/// 取り出せるのは、貼り先が1か所（同じ所へのマスクとの重ね貼りは後の方）で、図の半分以上を占める時。
/// 小さな画像や分割した画像を図の全体に引き伸ばすと、違う絵に見える。
fn embedded(d: &[u8]) -> Option<Vec<u8>> {
    let (frame, blits) = if is_emf(d) { emf(d)? } else { wmf(d)? };
    let (dest, image) = blits.into_iter().reduce(|a, b| {
        if a.0 == b.0 {
            b
        } else {
            // 貼り先が2か所以上。
            ([0; 4], Vec::new())
        }
    })?;
    let area = |r: [i64; 4]| r[2].unsigned_abs().saturating_mul(r[3].unsigned_abs());
    (!image.is_empty() && area(dest).saturating_mul(2) >= area(frame)).then_some(image)
}

fn u16_at(d: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        d.get(i..i.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        d.get(i..i.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn i16_at(d: &[u8], i: usize) -> Option<i64> {
    u16_at(d, i).map(|v| i64::from(v as i16))
}

fn i32_at(d: &[u8], i: usize) -> Option<i64> {
    u32_at(d, i).map(|v| i64::from(v as i32))
}

/// `off` から `len` バイト。
fn part(d: &[u8], off: u32, len: u32) -> Option<&[u8]> {
    let start = usize::try_from(off).ok()?;
    d.get(start..start.checked_add(usize::try_from(len).ok()?)?)
}

/// DIB のヘッダー（色の表まで）の長さ。
fn header_len(dib: &[u8]) -> Option<usize> {
    let size = u32_at(dib, 0)?;
    let (bits, compression, used, entry) = if size == 12 {
        (u16_at(dib, 10)?, 0, 0, 3)
    } else {
        (u16_at(dib, 14)?, u32_at(dib, 16)?, u32_at(dib, 32)?, 4)
    };
    let colors = match used {
        0 if bits <= 8 => 1usize << bits,
        n => usize::try_from(n).ok().filter(|n| *n <= 65536)?,
    };
    let masks = if size == 40 && compression == 3 {
        12
    } else {
        0
    };
    usize::try_from(size)
        .ok()?
        .checked_add(masks + colors * entry)
}

/// DIB（ヘッダーと画素）を画像のファイルにする。白黒1ビット（多くはマスク）は `None`。
fn bitmap(header: &[u8], bits: &[u8]) -> Option<Vec<u8>> {
    let size = u32_at(header, 0)?;
    let (depth, compression) = if size == 12 {
        (u16_at(header, 10)?, 0)
    } else {
        (u16_at(header, 14)?, u32_at(header, 16)?)
    };
    match compression {
        // BI_JPEG・BI_PNG は画素の所がそのままファイル。
        4 | 5 => return Some(bits.to_vec()),
        _ if depth <= 1 || bits.is_empty() => return None,
        _ => {}
    }
    let offset = u32::try_from(14 + header.len()).ok()?;
    let total = offset.checked_add(u32::try_from(bits.len()).ok()?)?;
    let mut out = b"BM".to_vec();
    out.extend(total.to_le_bytes());
    out.extend([0; 4]);
    out.extend(offset.to_le_bytes());
    out.extend(header);
    out.extend(bits);
    Some(out)
}

fn emf(d: &[u8]) -> Option<([i64; 4], Vec<Blit>)> {
    let bounds = |r: &[u8]| -> Option<[i64; 4]> {
        let (l, t) = (i32_at(r, 8)?, i32_at(r, 12)?);
        Some([l, t, i32_at(r, 16)? - l + 1, i32_at(r, 20)? - t + 1])
    };
    let frame = bounds(d)?;
    let mut blits = vec![];
    let mut at = 0usize;
    while let (Some(kind), Some(size)) = (u32_at(d, at), u32_at(d, at + 4)) {
        let Some(record) = part(d, u32::try_from(at).ok()?, size).filter(|r| r.len() >= 8) else {
            break;
        };
        // BMI の場所と大きさ、画素の場所と大きさが並ぶ位置。
        let table = match kind {
            // SETDIBITSTODEVICE・STRETCHDIBITS
            80 | 81 => Some(48),
            // BITBLT・STRETCHBLT・ALPHABLEND・TRANSPARENTBLT
            76 | 77 | 114 | 116 => Some(84),
            _ => None,
        };
        if let Some(t) = table {
            let field = |k: usize| u32_at(record, t + 4 * k);
            let found = field(0).zip(field(1)).zip(field(2).zip(field(3)));
            if let Some(image) = found
                .and_then(|((bmi, n), (px, m))| bitmap(part(record, bmi, n)?, part(record, px, m)?))
            {
                blits.push((bounds(record)?, image));
            }
        }
        // EMF+ の注釈に入った PNG。
        if kind == 70
            && let Some(start) = record.windows(8).position(|w| w == b"\x89PNG\r\n\x1a\n")
            && let Some(end) = record.windows(4).rposition(|w| w == b"IEND")
            && let Some(png) = record.get(start..end + 8)
        {
            // 貼り先は分からないので図の全体とみなす。
            blits.push((frame, png.to_vec()));
        }
        if kind == 14 {
            break;
        }
        at = at.checked_add(record.len())?;
    }
    Some((frame, blits))
}

fn wmf(d: &[u8]) -> Option<([i64; 4], Vec<Blit>)> {
    let placeable = d.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]);
    let mut frame = [0i64; 4];
    if placeable {
        let (l, t) = (i16_at(d, 6)?, i16_at(d, 8)?);
        frame = [l, t, i16_at(d, 10)? - l, i16_at(d, 12)? - t];
    }
    let body = if placeable { d.get(22..)? } else { d };
    if !is_wmf(body) {
        return None;
    }
    let mut blits = vec![];
    let mut at = 18usize;
    while let (Some(words), Some(kind)) = (u32_at(body, at), u16_at(body, at + 4)) {
        let len = usize::try_from(words).ok()?.checked_mul(2)?;
        let Some(r) = body.get(at..at.checked_add(len)?).filter(|r| r.len() >= 6) else {
            break;
        };
        // (DIB の位置, 貼り先の左・上・幅・高さの位置)
        let layout = match kind {
            // STRETCHDIB
            0x0F43 => Some((28, [26, 24, 22, 20])),
            // DIBSTRETCHBLT
            0x0B41 => Some((26, [24, 22, 20, 18])),
            // DIBBITBLT
            0x0940 => Some((22, [20, 18, 16, 14])),
            // SETDIBTODEV
            0x0D33 => Some((24, [22, 20, 18, 16])),
            // SETWINDOWORG・SETWINDOWEXT（置き場所の情報が無い時の図の大きさ）
            0x020B | 0x020C if !placeable => {
                let k = if kind == 0x020B { 0 } else { 2 };
                (frame[k + 1], frame[k]) = (i16_at(r, 6)?, i16_at(r, 8)?);
                None
            }
            _ => None,
        };
        if let Some((dib, [x, y, w, h])) = layout
            && let Some(dib) = r.get(dib..)
            && let Some(header) = header_len(dib).and_then(|n| dib.get(..n))
            && let Some(image) = bitmap(header, &dib[header.len()..])
        {
            let dest = [i16_at(r, x)?, i16_at(r, y)?, i16_at(r, w)?, i16_at(r, h)?];
            blits.push((dest, image));
        }
        if words < 3 || kind == 0 {
            break;
        }
        at = at.checked_add(len)?;
    }
    Some((frame, blits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::drawable;

    /// 2×2 の 24 ビットの DIB（ヘッダー, 画素）。
    fn dib() -> (Vec<u8>, Vec<u8>) {
        let mut h = vec![];
        for v in [40u32, 2, 2] {
            h.extend(v.to_le_bytes());
        }
        h.extend([1, 0, 24, 0]);
        h.extend([0; 24]);
        (h, vec![200; 16])
    }

    /// 100×100 の図に、`dest`（右下の角）まで画像を貼った EMF。
    fn emf_with(dests: &[i32]) -> Vec<u8> {
        let mut d = vec![0u8; 88];
        d[..8].copy_from_slice(&[1, 0, 0, 0, 88, 0, 0, 0]);
        d[16..20].copy_from_slice(&99i32.to_le_bytes());
        d[20..24].copy_from_slice(&99i32.to_le_bytes());
        d[40..44].copy_from_slice(b" EMF");
        let (h, px) = dib();
        for &dest in dests {
            let mut r = vec![0u8; 80];
            r[0] = 81;
            let fields = [
                (4, 136),
                (16, dest),
                (20, dest),
                (48, 80),
                (52, 40),
                (56, 120),
                (60, 16),
            ];
            for (at, v) in fields {
                r[at..at + 4].copy_from_slice(&i32::to_le_bytes(v));
            }
            r.extend(&h);
            r.extend(&px);
            d.extend(r);
        }
        d
    }

    #[test]
    fn a_single_large_bitmap_is_taken_out() {
        let out = picture(&emf_with(&[99]));
        assert!(out.starts_with(b"BM"));
        assert_eq!(crate::image::image_pixels(&out), Some((2, 2)));
        ::image::load_from_memory(&out).unwrap();
        // 同じ所への重ね貼りは1枚とみなす。
        assert!(picture(&emf_with(&[99, 99])).starts_with(b"BM"));
        assert!(drawable(&emf_with(&[99])).unwrap().starts_with(b"BM"));
    }

    #[test]
    fn a_wmf_bitmap_is_taken_out() {
        let (h, px) = dib();
        let mut d = vec![1, 0, 9, 0];
        d.resize(18, 0);
        let mut r = vec![0u8; 28];
        r[4..6].copy_from_slice(&0x0F43u16.to_le_bytes());
        r[20..22].copy_from_slice(&10u16.to_le_bytes());
        r[22..24].copy_from_slice(&10u16.to_le_bytes());
        r.extend(&h);
        r.extend(&px);
        let words = (r.len() / 2) as u32;
        r[..4].copy_from_slice(&words.to_le_bytes());
        d.extend(r);
        assert!(picture(&d).starts_with(b"BM"));
    }

    #[test]
    fn line_art_small_or_split_pictures_show_the_notice() {
        for d in [emf_with(&[]), emf_with(&[20]), emf_with(&[99, 80])] {
            assert_eq!(picture(&d), UNSUPPORTED);
        }
        // 途中で切れた・壊れた中身でも落ちない。
        let whole = emf_with(&[99]);
        for n in 0..whole.len() {
            picture(&whole[..n]);
        }
        assert_eq!(picture(&[0x1F, 0x8B, 0]), UNSUPPORTED);
        assert!(drawable(&[0xD7, 0xCD, 0xC6, 0x9A]).is_some());
    }
}
