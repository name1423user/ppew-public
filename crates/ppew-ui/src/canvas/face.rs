//! フォントのデータから、GPUI でそのフォントを引くための名前・太さ・斜体を読む。
//!
//! GPUI はフォントをファミリー名と太さ・斜体で引く（バイト列や番号では引けない）ため、
//! `DisplayList` のフォントデータの `name` 表と `OS/2` 表だけを読む。壊れていれば `None`。

/// GPUI でフォントを引くための情報。
#[derive(Clone, Debug, PartialEq)]
pub struct FaceInfo {
    pub family: String,
    /// 100〜900。
    pub weight: u16,
    pub italic: bool,
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// フォント（コレクションなら `index` 番目）の表 `tag` の中身。
fn table<'a>(data: &'a [u8], index: u32, tag: &[u8; 4]) -> Option<&'a [u8]> {
    let base = if data.get(0..4)? == b"ttcf" {
        u32_at(data, 12 + 4 * index as usize)? as usize
    } else {
        0
    };
    let count = u16_at(data, base + 4)? as usize;
    (0..count).find_map(|i| {
        let rec = base + 12 + 16 * i;
        if data.get(rec..rec + 4)? != tag {
            return None;
        }
        let off = u32_at(data, rec + 8)? as usize;
        let len = u32_at(data, rec + 12)? as usize;
        data.get(off..off.checked_add(len)?)
    })
}

/// `name` 表から名前 `id` を読む。Windows（英語を優先）・Unicode・Mac（ASCII のみ）の順に探す。
fn name(t: &[u8], id: u16) -> Option<String> {
    let count = u16_at(t, 2)? as usize;
    let strings = u16_at(t, 4)? as usize;
    let mut best: Option<(u8, String)> = None;
    for i in 0..count {
        let r = 6 + 12 * i;
        let (platform, lang, nid) = (u16_at(t, r)?, u16_at(t, r + 4)?, u16_at(t, r + 6)?);
        if nid != id {
            continue;
        }
        let (len, off) = (u16_at(t, r + 8)? as usize, u16_at(t, r + 10)? as usize);
        let Some(raw) = t.get(strings + off..strings + off + len) else {
            continue;
        };
        let (rank, text) = match platform {
            0 | 3 => {
                let units: Vec<u16> = raw
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes(*c))
                    .collect();
                let rank = if platform == 3 && lang == 0x409 { 0 } else { 1 };
                (rank, String::from_utf16_lossy(&units))
            }
            1 if raw.is_ascii() => (2, String::from_utf8_lossy(raw).into_owned()),
            _ => continue,
        };
        if best.as_ref().is_none_or(|(b, _)| rank < *b) {
            best = Some((rank, text));
        }
    }
    best.map(|(_, s)| s).filter(|s| !s.is_empty())
}

/// フォントのデータを読む。ファミリー名は「文字体裁上のファミリー名」（16）を優先し、無ければ 1。
pub fn face_info(data: &[u8], index: u32) -> Option<FaceInfo> {
    let names = table(data, index, b"name")?;
    let family = name(names, 16).or_else(|| name(names, 1))?;
    let os2 = table(data, index, b"OS/2");
    let weight = os2
        .and_then(|t| u16_at(t, 4))
        .filter(|w| (1..=1000).contains(w))
        .unwrap_or(400);
    // fsSelection: bit 0 = ITALIC, bit 9 = OBLIQUE。
    let italic = os2
        .and_then(|t| u16_at(t, 62))
        .is_some_and(|f| f & 0x201 != 0);
    Some(FaceInfo {
        family,
        weight,
        italic,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    static BUNDLED: &[u8] = include_bytes!("../../../../assets/fonts/NotoSansJP-wght.ttf");

    #[test]
    fn reads_bundled_font() {
        let info = face_info(BUNDLED, 0).unwrap();
        assert_eq!(info.family, ppew_core::layout::BUNDLED_FAMILY);
        assert!(!info.italic);
        assert!((100..=900).contains(&info.weight));
    }

    #[test]
    fn broken_data_is_none() {
        assert_eq!(face_info(&[], 0), None);
        assert_eq!(face_info(b"ttcf\0\0\0\0", 3), None);
        assert_eq!(face_info(&BUNDLED[..64], 0), None);
    }
}
