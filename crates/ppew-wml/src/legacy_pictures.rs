//! .doc の行内画像を、元の位置に置く。office_oxide は画像の位置を渡さないので、本文の文字と
//! 文字・段落の書式（[MS-DOC] の piece table と FKP）から、画像の字がある段落を自分で引く。
//! 画像は「新しく入れた画像」にするので、.docx に保存しても残る。
//!
//! shortcut: Word 97 以降の行内画像だけ。浮かせた図形（描画）と Word 6/95 は読まない。
//! 置き場所が決められない画像は文書の末尾に出す。

use crate::model::{Block, Document, NewImage, Paragraph, Run};
use office_oxide::cfb::CfbReader;
use office_oxide::doc::images::{ImageFormat, extract_images};

const EMU_PER_TWIP: u64 = 635;
/// 画像のバイト数の合計の上限（同じ画像を何度も指すファイルに備える）。
const MAX_TOTAL: usize = 256 << 20;

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// `grpprl` の中の `sprm` の引数。
fn sprm(mut g: &[u8], want: u16) -> Option<&[u8]> {
    while let Some(op) = u16_at(g, 0) {
        let (skip, len) = match op >> 13 {
            0 | 1 => (2, 1),
            2 | 4 | 5 => (2, 2),
            3 => (2, 4),
            7 => (2, 3),
            _ if op == 0xD608 => (4, usize::from(u16_at(g, 2)?).saturating_sub(1)),
            _ => (3, usize::from(*g.get(2)?)),
        };
        let arg = g.get(skip..skip + len)?;
        if op == want {
            return Some(arg);
        }
        g = &g[skip + len..];
    }
    None
}

/// 書式の索引（`PlcfBteChpx`・`PlcfBtePapx`）。`papx` なら段落、ほかは文字の `grpprl` を返す。
struct Formats<'a> {
    word: &'a [u8],
    plc: &'a [u8],
    papx: bool,
}

impl<'a> Formats<'a> {
    fn at(&self, fc: u32) -> Option<&'a [u8]> {
        let n = self.plc.len().checked_sub(4)? / 8;
        let first = |i: usize| u32_at(self.plc, i * 4);
        let i = (0..n).find(|&i| first(i + 1).is_some_and(|end| fc < end))?;
        let pn = u32_at(self.plc, (n + 1) * 4 + i * 4)? & 0x3F_FFFF;
        let page = self.word.get(pn as usize * 512..pn as usize * 512 + 512)?;
        let runs = usize::from(page[511]);
        let run = (0..runs).find(|&r| u32_at(page, (r + 1) * 4).is_some_and(|end| fc < end))?;
        let entry = (runs + 1) * 4 + run * if self.papx { 13 } else { 1 };
        let off = usize::from(*page.get(entry)?) * 2;
        if off == 0 {
            return None;
        }
        let cb = usize::from(*page.get(off)?);
        if !self.papx {
            return page.get(off + 1..off + 1 + cb);
        }
        let g = match cb {
            0 => {
                let cb = usize::from(*page.get(off + 1)?);
                page.get(off + 2..off + 2 + cb * 2)?
            }
            _ => page.get(off + 1..off + cb * 2)?,
        };
        g.get(2..) // 先頭は段落スタイルの番号
    }
}

/// 本文の1段落（またはセルの終わりまで）。
#[derive(Default)]
struct Segment {
    /// 照らし合わせる文字（空白と制御文字を除く）。
    key: String,
    /// 画像と、その前にある `key` の文字数。
    images: Vec<(usize, NewImage)>,
    /// 表の中なら、何番目のセルか。
    cell: Option<usize>,
}

fn key_char(c: char) -> bool {
    !c.is_control() && !c.is_whitespace()
}

fn picture(data: &[u8], at: usize, id: u32) -> Option<NewImage> {
    let lcb = u32_at(data, at)? as usize;
    let picf = data.get(at..at.checked_add(lcb)?)?;
    let image = extract_images(picf).into_iter().next()?;
    let ext = match image.format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpeg",
        ImageFormat::Emf => "emf",
        ImageFormat::Wmf => "wmf",
        _ => return None,
    };
    // PICF の目標の大きさ（twip）と倍率（千分率）。
    let side = |goal: usize, scale: usize| {
        let twips = u64::from(u16_at(picf, goal)?) * u64::from(u16_at(picf, scale)?) / 1000;
        (twips > 0).then_some(twips * EMU_PER_TWIP)
    };
    Some(NewImage {
        id,
        ext: ext.into(),
        cx: side(28, 32)?,
        cy: side(30, 34)?,
        bytes: image.data,
        wrap: None,
    })
}

/// 本文を段落に分け、画像のある位置を拾う。読めない作りなら `None`。
fn segments(bytes: &[u8]) -> Option<Vec<Segment>> {
    let mut cfb = CfbReader::new(std::io::Cursor::new(bytes)).ok()?;
    let word = cfb.open_stream("WordDocument").ok()?;
    let data = cfb.open_stream("Data").ok()?;
    if u16_at(&word, 0)? != 0xA5EC || u16_at(&word, 2)? < 0xC1 {
        return None;
    }
    let table = if u16_at(&word, 10)? & 0x200 != 0 {
        "1Table"
    } else {
        "0Table"
    };
    let table = cfb.open_stream(table).ok()?;
    let part = |at: usize| {
        let (fc, len) = (u32_at(&word, at)? as usize, u32_at(&word, at + 4)? as usize);
        table.get(fc..fc.checked_add(len)?)
    };
    let chpx = Formats {
        word: &word,
        plc: part(0xFA)?,
        papx: false,
    };
    let papx = Formats {
        word: &word,
        plc: part(0x102)?,
        papx: true,
    };
    let mut clx = part(0x1A2)?;
    while *clx.first()? == 1 {
        clx = clx.get(3 + usize::from(u16_at(clx, 1)?)..)?;
    }
    let plc = clx.get(5..5 + u32_at(clx, 1)? as usize)?;
    let n = plc.len().checked_sub(4)? / 12;
    let body = u32_at(&word, 0x4C)?;

    let mut out = vec![];
    let mut seg = Segment::default();
    let (mut cells, mut count, mut total, mut id) = (0, 0, 0, 0);
    // フィールドは、結果（0x14 の後ろ）だけが見える。
    let mut fields: Vec<bool> = vec![];
    for i in 0..n {
        let (from, to) = (u32_at(plc, i * 4)?, u32_at(plc, i * 4 + 4)?);
        let raw = u32_at(plc, (n + 1) * 4 + i * 8 + 2)?;
        let narrow = raw & 0x4000_0000 != 0;
        let (start, step) = match narrow {
            true => ((raw & 0x3FFF_FFFF) / 2, 1),
            false => (raw, 2),
        };
        for cp in from..to.min(body) {
            let fc = start.checked_add((cp - from).checked_mul(step)?)?;
            let c = match narrow {
                // 8 bit の字は照らし合わせに使うだけなので、ASCII の外は捨てる。
                true => Some(*word.get(fc as usize)?)
                    .filter(u8::is_ascii)
                    .map_or('\u{80}', char::from),
                false => char::from_u32(u32::from(u16_at(&word, fc as usize)?)).unwrap_or('\u{80}'),
            };
            match c {
                '\u{13}' => fields.push(false),
                '\u{14}' => {
                    if let Some(f) = fields.last_mut() {
                        *f = true;
                    }
                }
                '\u{15}' => {
                    fields.pop();
                }
                '\u{1}' => {
                    let at = chpx.at(fc).and_then(|g| sprm(g, 0x6A03));
                    if let Some(at) = at.and_then(|a| u32_at(a, 0))
                        && let Some(image) = picture(&data, at as usize, id + 1)
                    {
                        total += image.bytes.len();
                        if total > MAX_TOTAL {
                            return None;
                        }
                        id += 1;
                        seg.images.push((count, image));
                    }
                }
                '\r' | '\u{7}' | '\u{c}' => {
                    let para = papx.at(fc).unwrap_or_default();
                    let flag = |op| sprm(para, op).is_some_and(|a| a.first() == Some(&1));
                    // 行の終わりの印はセルではない。
                    if !flag(0x2417) {
                        seg.cell = flag(0x2416).then_some(cells);
                        cells += usize::from(c == '\u{7}');
                        out.push(std::mem::take(&mut seg));
                    }
                    count = 0;
                }
                // ASCII の外の 8 bit の字は、読み込んだ側の字と比べられないので数えない。
                '\u{80}' => {}
                c if fields.iter().all(|&r| r) && key_char(c) => {
                    seg.key.push(c);
                    count += 1;
                }
                _ => {}
            }
        }
    }
    Some(out)
}

fn key_of(p: &Paragraph) -> String {
    p.runs
        .iter()
        .flat_map(|r| r.text.chars())
        .filter(|&c| key_char(c))
        .collect()
}

fn image_run(image: NewImage) -> Run {
    Run {
        new_image: Some(image),
        ..Default::default()
    }
}

/// `p` の `key` の `at` 文字目の後ろに画像を入れる。
fn insert(p: &mut Paragraph, at: usize, image: NewImage) {
    let mut runs: Vec<Run> = p.runs.iter().cloned().collect();
    let mut left = at;
    let mut i = 0;
    while i < runs.len() && left > 0 {
        let text = &runs[i].text;
        let keys = text.chars().filter(|&c| key_char(c)).count();
        if keys > left {
            // ランの途中なら分ける。
            let cut = text
                .char_indices()
                .filter(|c| key_char(c.1))
                .nth(left)
                .map_or(text.len(), |c| c.0);
            let mut tail = runs[i].clone();
            tail.text = runs[i].text.split_off(cut);
            runs.insert(i + 1, tail);
        }
        left = left.saturating_sub(keys);
        i += 1;
    }
    // 同じ位置の画像は、ファイルの順に並べる。
    while runs.get(i).is_some_and(|r| r.new_image.is_some()) {
        i += 1;
    }
    runs.insert(i, image_run(image));
    p.runs = runs.into();
}

fn picture_paragraph(images: Vec<(usize, NewImage)>) -> Block {
    let runs: Vec<Run> = images.into_iter().map(|i| image_run(i.1)).collect();
    Block::Paragraph(Paragraph {
        runs: runs.into(),
        ..Default::default()
    })
}

/// `doc`（画像の無い状態で読んだ .doc）に画像を置く。
pub(crate) fn place(bytes: &[u8], doc: &mut Document) {
    let Some(segments) = segments(bytes).filter(|s| s.iter().any(|s| !s.images.is_empty())) else {
        return;
    };
    // セルの並び順の（表の位置, 行, 列）。
    let mut cells = vec![];
    for (b, block) in doc.body.iter().enumerate() {
        if let Block::Table(t) = block {
            for (r, row) in t.rows.iter().enumerate() {
                cells.extend((0..row.cells.len()).map(|c| (b, r, c)));
            }
        }
    }
    // 数が合わなければ、セルの位置は信用しない。
    let in_cells = segments.iter().filter_map(|s| s.cell).max();
    let cells_known = in_cells.is_none_or(|last| last < cells.len());
    // `next` より前の本文の段落は、照らし合わせが済んだもの。`added` は足した段落の数。
    let (mut next, mut added) = (0, 0);
    let mut lost = vec![];
    let mut in_cell = (usize::MAX, 0);
    for s in segments {
        match s.cell {
            Some(n) => {
                let Some(&(b, r, c)) = cells.get(n).filter(|_| cells_known) else {
                    lost.extend(s.images);
                    continue;
                };
                next = b + added + 1;
                if in_cell.0 != n {
                    in_cell = (n, 0);
                }
                let Some(Block::Table(t)) = doc.body.get_mut(b + added) else {
                    lost.extend(s.images);
                    continue;
                };
                let Some(cell) = t.rows.get_mut(r).and_then(|row| row.cells.get_mut(c)) else {
                    lost.extend(s.images);
                    continue;
                };
                let found = (in_cell.1..cell.len()).find(|&i| {
                    matches!(&cell[i], Block::Paragraph(p) if !s.key.is_empty() && key_of(p) == s.key)
                });
                if let Some(i) = found {
                    in_cell.1 = i + 1;
                    if let Block::Paragraph(p) = &mut cell[i] {
                        s.images.into_iter().for_each(|(at, i)| insert(p, at, i));
                    }
                } else if !s.images.is_empty() {
                    let at = in_cell.1.min(cell.len());
                    cell.insert(at, picture_paragraph(s.images));
                    in_cell.1 = at + 1;
                }
            }
            None => {
                let found = (!s.key.is_empty())
                    .then(|| {
                        (next..doc.body.len()).find(
                            |&i| matches!(&doc.body[i], Block::Paragraph(p) if key_of(p) == s.key),
                        )
                    })
                    .flatten();
                if let Some(i) = found {
                    next = i + 1;
                    if let Block::Paragraph(p) = &mut doc.body[i] {
                        s.images.into_iter().for_each(|(at, i)| insert(p, at, i));
                    }
                } else if !s.images.is_empty() {
                    let at = next.min(doc.body.len());
                    doc.body.insert(at, picture_paragraph(s.images));
                    (next, added) = (at + 1, added + 1);
                }
            }
        }
    }
    if !lost.is_empty() {
        doc.body.push(picture_paragraph(lost));
    }
}
