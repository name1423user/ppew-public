//! 画像の画面の決まり（WR-M3-6b、SPEC:118）。GPUI なし。
//! 画像のバイト列から大きさを読む（デコードはしない）・本文の幅に収める・つまみの代わりの拡大縮小・折り返しの名前。
//! shortcut: 描画側から当たりを引けないので、画像は「キャレットのある段落の画像」を矢印で選び、
//! サイズ変更は右パネルのボタン（つまみのドラッグは WR-M5 以降）。

use ppew_wml::edit::{EditError, Editor, Pos};
use ppew_wml::model::{Block, Document, Wrap};

/// 96 dpi の1画素の EMU。
pub const EMU_PER_PX: u64 = 9525;
const MAX_PX: u32 = 65_535;
/// 挿入時に収める最大の幅（6 inch）。
pub const FIT_WIDTH_EMU: u64 = 914_400 * 6;
/// 拡大縮小の1歩（%）。
pub const SCALE_STEP_PCT: u64 = 10;
/// 読む画像のファイルの上限（`IMAGE_MAX_BYTES` と同じ）。
pub use ppew_wml::image_edit::IMAGE_MAX_BYTES;

pub const WRAPS: [(&str, Wrap); 5] = [
    ("行内", Wrap::Inline),
    ("四角", Wrap::Square),
    ("上下", Wrap::TopAndBottom),
    ("前面", Wrap::InFront),
    ("背面", Wrap::Behind),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageCmd {
    Bigger,
    Smaller,
    /// `WRAPS` の番号。
    Wrap(usize),
    /// 横と縦の向き（-1・0・1）。
    Move(i8, i8),
}

/// 右パネルとコマンド検索に並べる操作（名前・操作）。
pub const ITEMS: [(&str, ImageCmd); 11] = [
    ("画像: 拡大", ImageCmd::Bigger),
    ("画像: 縮小", ImageCmd::Smaller),
    ("画像: 行内", ImageCmd::Wrap(0)),
    ("画像: 四角に回り込む", ImageCmd::Wrap(1)),
    ("画像: 上下に回り込む", ImageCmd::Wrap(2)),
    ("画像: 文字の前面", ImageCmd::Wrap(3)),
    ("画像: 文字の背面", ImageCmd::Wrap(4)),
    ("画像: 左へ動かす", ImageCmd::Move(-1, 0)),
    ("画像: 右へ動かす", ImageCmd::Move(1, 0)),
    ("画像: 上へ動かす", ImageCmd::Move(0, -1)),
    ("画像: 下へ動かす", ImageCmd::Move(0, 1)),
];
/// 浮動の画像を1回で動かす量（5 mm）。
pub const NUDGE_EMU: i64 = 180_000;

/// 画像の操作を1つ行う。画像が別の所へ移ったら、その (位置, ランの番号)。
pub fn apply(
    ed: &mut Editor,
    block: usize,
    run: usize,
    cmd: ImageCmd,
) -> Result<Option<(Pos, usize)>, EditError> {
    match cmd {
        ImageCmd::Move(dx, dy) => return shift(ed, block, run, dx, dy),
        ImageCmd::Bigger => resize_step(ed, block, run, true),
        ImageCmd::Smaller => resize_step(ed, block, run, false),
        ImageCmd::Wrap(i) => {
            let w = WRAPS.get(i).ok_or(EditError::OutOfRange)?.1.clone();
            ed.set_image_wrap(block, run, w)
        }
    }
    .map(|()| None)
}

/// 浮動の画像は紙の上で少し動かす。行内の画像は左右が1文字、上下が前後の段落。
fn shift(
    ed: &mut Editor,
    block: usize,
    run: usize,
    dx: i8,
    dy: i8,
) -> Result<Option<(Pos, usize)>, EditError> {
    let (_, _, wrap) = info(ed.document(), block, run).ok_or(EditError::OutOfRange)?;
    if wrap != Wrap::Inline {
        let by = |d: i8| i64::from(d) * NUDGE_EMU;
        return ed.nudge_image(block, run, by(dx), by(dy)).map(|()| None);
    }
    let body = &ed.document().body;
    let len = |b: usize| match body.get(b) {
        Some(Block::Paragraph(p)) => Some(p.runs.iter().map(|r| r.text.chars().count()).sum()),
        _ => None,
    };
    let Some(Block::Paragraph(p)) = body.get(block) else {
        return Err(EditError::OutOfRange);
    };
    let at: usize = p
        .runs
        .iter()
        .take(run)
        .map(|r| r.text.chars().count())
        .sum();
    let end: usize = len(block).unwrap_or(0);
    let to = match (dx, dy) {
        (-1, _) => at.checked_sub(1).map(|offset| Pos { block, offset }),
        (1, _) => (at < end).then(|| Pos {
            block,
            offset: at + 1,
        }),
        (_, -1) => (0..block)
            .rev()
            .find_map(|b| len(b).map(|offset| Pos { block: b, offset })),
        _ => (block + 1..body.len())
            .find(|&b| len(b).is_some())
            .map(|b| Pos {
                block: b,
                offset: 0,
            }),
    }
    .ok_or(EditError::OutOfRange)?;
    let moved = ed.move_image(block, run, to)?;
    Ok(Some((to, moved)))
}

/// 拡張子から種類を決める（png・jpeg・gif・bmp。それ以外は `None`）。
pub fn ext_of(path: &std::path::Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("png"),
        "jpg" | "jpeg" => Some("jpeg"),
        "gif" => Some("gif"),
        "bmp" => Some("bmp"),
        _ => None,
    }
}

fn be16(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?])))
}

fn le32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(i)?,
        *b.get(i + 1)?,
        *b.get(i + 2)?,
        *b.get(i + 3)?,
    ]))
}

/// 画像の画素の大きさ（幅, 高さ）。ヘッダーだけを読み、読めなければ `None`。
pub fn pixel_size(ext: &str, b: &[u8]) -> Option<(u32, u32)> {
    let wh = match ext {
        "png" if b.starts_with(&[0x89, b'P', b'N', b'G']) => {
            let (w, h) = (
                be16(b, 16)? << 16 | be16(b, 18)?,
                be16(b, 20)? << 16 | be16(b, 22)?,
            );
            (w, h)
        }
        "gif" if b.starts_with(b"GIF") => (
            u32::from(u16::from_le_bytes([*b.get(6)?, *b.get(7)?])),
            u32::from(u16::from_le_bytes([*b.get(8)?, *b.get(9)?])),
        ),
        "bmp" if b.starts_with(b"BM") => (le32(b, 18)?, (le32(b, 22)? as i32).unsigned_abs()),
        "jpeg" if b.starts_with(&[0xFF, 0xD8]) => {
            let mut i = 2;
            loop {
                while *b.get(i)? != 0xFF {
                    i += 1;
                }
                let m = *b.get(i + 1)?;
                if m == 0xFF {
                    i += 1;
                    continue;
                }
                // SOF0〜SOF15（DHT・JPG・DAC を除く）に大きさがある。
                if (0xC0..=0xCF).contains(&m) && ![0xC4, 0xC8, 0xCC].contains(&m) {
                    break (be16(b, i + 7)?, be16(b, i + 5)?);
                }
                if (0xD0..=0xD9).contains(&m) || m == 0x01 {
                    i += 2;
                } else {
                    i += 2 + be16(b, i + 2)? as usize;
                }
            }
        }
        _ => return None,
    };
    (wh.0 > 0 && wh.1 > 0).then_some(wh)
}

pub const MSG_CUT_OFF: &str = "画像が途中で切れています";

/// 終わりまであるか（途中で切れた画像は、空白や灰色になって入る）。形だけを見て、復号はしない。
pub fn complete(ext: &str, b: &[u8]) -> bool {
    match ext {
        // `IEND` の塊まで、長さのとおりに続く。
        "png" => {
            let mut at = 8;
            while let Some(head) = b.get(at..at + 8) {
                let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
                at = at.saturating_add(len).saturating_add(12);
                if &head[4..] == b"IEND" {
                    return at <= b.len();
                }
            }
            false
        }
        // 最後の走査（`SOS`）の後に終わりの印がある。走査の中身に `FF D9` は現れない。
        "jpeg" => b
            .windows(2)
            .rposition(|w| w == [0xFF, 0xDA])
            .is_some_and(|i| b[i..].windows(2).any(|w| w == [0xFF, 0xD9])),
        "gif" => b.iter().rev().find(|&&c| c != 0) == Some(&0x3B),
        "bmp" => le32(b, 2).is_some_and(|size| size as usize <= b.len()),
        _ => true,
    }
}

/// 画素の大きさ → 挿入するときの EMU（1画素 = 96 dpi、本文の幅 `FIT_WIDTH_EMU` を超えるなら縦横比を保って収める）。
pub fn fit_emu(w: u32, h: u32) -> (u64, u64) {
    // 宣言された寸法は信用しない（あふれ防止に 65535 画素まで）。
    let (cx, cy) = (
        u64::from(w.min(MAX_PX)) * EMU_PER_PX,
        u64::from(h.min(MAX_PX)) * EMU_PER_PX,
    );
    if cx <= FIT_WIDTH_EMU {
        (cx, cy)
    } else {
        (FIT_WIDTH_EMU, (cy * FIT_WIDTH_EMU / cx).max(1))
    }
}

/// 読み込んだファイルを挿入できる形にする。(拡張子, EMU の幅, 高さ)。だめなら人に見せる理由。
pub fn prepare(path: &std::path::Path, bytes: &[u8]) -> Result<(&'static str, u64, u64), String> {
    let ext = ext_of(path).ok_or("png・jpeg・gif・bmp の画像だけ入れられます")?;
    if bytes.len() > IMAGE_MAX_BYTES {
        return Err("画像が大きすぎます".to_string());
    }
    let (w, h) = pixel_size(ext, bytes).ok_or("画像の大きさを読めませんでした")?;
    if !complete(ext, bytes) {
        return Err(MSG_CUT_OFF.to_string());
    }
    let (cx, cy) = fit_emu(w, h);
    Ok((ext, cx, cy))
}

/// 段落 `block` にある、これから保存する画像のラン番号。
pub fn images_in(doc: &Document, block: usize) -> Vec<usize> {
    match doc.body.get(block) {
        Some(Block::Paragraph(p)) => p
            .runs
            .iter()
            .enumerate()
            .filter(|(_, r)| r.new_image.is_some() || (r.image.is_some() && r.text.is_empty()))
            .map(|(i, _)| i)
            .collect(),
        _ => vec![],
    }
}

/// 画像の (幅, 高さ, 折り返し)。
pub fn info(doc: &Document, block: usize, run: usize) -> Option<(u64, u64, Wrap)> {
    let Some(Block::Paragraph(p)) = doc.body.get(block) else {
        return None;
    };
    let r = p.runs.get(run)?;
    if let Some(i) = &r.new_image {
        return Some((i.cx, i.cy, i.wrap.clone().unwrap_or(Wrap::Inline)));
    }
    let nth = p.images.iter().position(|&i| Some(i) == r.image)?;
    let img = doc.pictures_of(p).nth(nth)?;
    let (w, h) = img.size?;
    Some((w, h, img.wrap))
}

/// 縦横比を保って `pct` % にする（`pct` は 100 が等倍）。
pub fn scaled(cx: u64, cy: u64, pct: u64) -> (u64, u64) {
    ((cx * pct / 100).max(1), (cy * pct / 100).max(1))
}

/// 片方の辺を `new` にする。`keep` なら縦横の比を保って、もう片方も変える。
pub fn with_side(cx: u64, cy: u64, new: u64, wide: bool, keep: bool) -> (u64, u64) {
    let other = |from: u64, to: u64| (to.saturating_mul(new) / from.max(1)).max(1);
    match (wide, keep) {
        (true, true) => (new, other(cx, cy)),
        (true, false) => (new, cy),
        (false, true) => (other(cy, cx), new),
        (false, false) => (cx, new),
    }
}

/// 拡大（`true`）・縮小して `Editor` に1歩で入れる。
pub fn resize_step(
    ed: &mut Editor,
    block: usize,
    run: usize,
    bigger: bool,
) -> Result<(), EditError> {
    let (cx, cy, _) = info(ed.document(), block, run).ok_or(EditError::OutOfRange)?;
    let pct = if bigger {
        100 + SCALE_STEP_PCT
    } else {
        100 - SCALE_STEP_PCT
    };
    let (cx, cy) = scaled(cx, cy, pct);
    ed.resize_image(block, run, cx, cy)
}

/// 文書の画像の次の（前の）ラン番号。無ければそのまま。
pub fn cycle(runs: &[usize], cur: Option<usize>, forward: bool) -> Option<usize> {
    let i = cur.and_then(|c| runs.iter().position(|&r| r == c));
    match (i, forward) {
        (None, _) => runs.first().copied(),
        (Some(i), true) => runs.get((i + 1) % runs.len()).copied(),
        (Some(i), false) => runs.get((i + runs.len() - 1) % runs.len()).copied(),
    }
}

#[cfg(test)]
#[allow(clippy::module_inception)]
mod image_ui {
    use super::*;
    use ppew_wml::edit::Pos;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut v = vec![
            0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
        ];
        v.extend(w.to_be_bytes());
        v.extend(h.to_be_bytes());
        // IHDR の残りと CRC、空の IEND。
        v.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
        v.extend([0, 0, 0, 0, b'I', b'E', b'N', b'D', 0, 0, 0, 0]);
        v
    }

    #[test]
    fn reads_sizes_of_each_format() {
        assert_eq!(pixel_size("png", &png(30, 20)), Some((30, 20)));
        assert_eq!(pixel_size("png", &png(0, 20)), None);
        let mut gif = b"GIF89a".to_vec();
        gif.extend([5, 0, 7, 0]);
        assert_eq!(pixel_size("gif", &gif), Some((5, 7)));
        let mut bmp = vec![0u8; 26];
        bmp[0] = b'B';
        bmp[1] = b'M';
        bmp[18] = 9;
        bmp[22..26].copy_from_slice(&(-4i32).to_le_bytes());
        assert_eq!(pixel_size("bmp", &bmp), Some((9, 4)));
        // JPEG: APP0（長さ 4）の後に SOF0。
        let jpg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC0, 0, 17, 8, 0, 6, 0, 10, 3,
        ];
        assert_eq!(pixel_size("jpeg", &jpg), Some((10, 6)));
        // 壊れた・途中で切れたものは None（panic しない）。
        assert_eq!(pixel_size("jpeg", &jpg[..12]), None);
        assert_eq!(pixel_size("png", &[1, 2, 3]), None);
        assert_eq!(pixel_size("webp", &png(1, 1)), None);
    }

    #[test]
    fn huge_declared_size_does_not_overflow() {
        let (cx, cy) = fit_emu(u32::MAX, u32::MAX);
        assert_eq!(cx, FIT_WIDTH_EMU);
        assert!((1..=FIT_WIDTH_EMU).contains(&cy));
    }

    #[test]
    fn fits_wide_images_keeping_aspect() {
        assert_eq!(fit_emu(100, 50), (100 * EMU_PER_PX, 50 * EMU_PER_PX));
        let (cx, cy) = fit_emu(2000, 1000);
        assert_eq!((cx, cy), (FIT_WIDTH_EMU, FIT_WIDTH_EMU / 2));
        // ちょうどの幅は縮めない。
        let exact = (FIT_WIDTH_EMU / EMU_PER_PX) as u32;
        assert_eq!(fit_emu(exact, 1).0, u64::from(exact) * EMU_PER_PX);
    }

    #[test]
    fn prepare_rejects_bad_input() {
        let p = std::path::Path::new("a.PNG");
        assert_eq!(prepare(p, &png(10, 10)).map(|x| x.0), Ok("png"));
        assert!(prepare(std::path::Path::new("a.txt"), &png(1, 1)).is_err());
        assert!(prepare(p, b"nope").is_err());
        let cut = png(10, 10);
        assert_eq!(
            prepare(p, &cut[..cut.len() - 6]),
            Err(MSG_CUT_OFF.to_string())
        );
        assert!(!complete("jpeg", &[0xFF, 0xD8, 0xFF, 0xDA, 0, 2, 1, 2]));
    }

    #[test]
    fn one_side_keeps_or_breaks_the_ratio() {
        assert_eq!(with_side(1000, 500, 2000, true, true), (2000, 1000));
        assert_eq!(with_side(1000, 500, 2000, true, false), (2000, 500));
        assert_eq!(with_side(1000, 500, 1000, false, true), (2000, 1000));
        assert_eq!(with_side(1000, 500, 1000, false, false), (1000, 1000));
    }

    #[test]
    fn insert_resize_wrap_and_cycle() {
        let mut e = Editor::new(Document::new_blank());
        let at = Pos {
            block: 0,
            offset: 0,
        };
        e.insert_image(at, "png", png(10, 10), 1000, 500).unwrap();
        let runs = images_in(e.document(), 0);
        assert_eq!(runs.len(), 1);
        resize_step(&mut e, 0, runs[0], true).unwrap();
        assert_eq!(
            info(e.document(), 0, runs[0]),
            Some((1100, 550, Wrap::Inline))
        );
        resize_step(&mut e, 0, runs[0], false).unwrap();
        apply(&mut e, 0, runs[0], ImageCmd::Wrap(4)).unwrap();
        assert_eq!(
            info(e.document(), 0, runs[0]).map(|i| i.2),
            Some(Wrap::Behind)
        );
        assert!(resize_step(&mut e, 0, 99, true).is_err());
        assert_eq!(cycle(&[2, 5], None, true), Some(2));
        assert_eq!(cycle(&[2, 5], Some(5), true), Some(2));
        assert_eq!(cycle(&[2, 5], Some(2), false), Some(5));
        assert_eq!(cycle(&[], None, true), None);
    }
}
