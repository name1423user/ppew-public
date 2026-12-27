//! Sheets でコピーした表を、見た目ごと Slides・Writer に渡す控え（D-211）。
//! OS のクリップボードには今まで通りタブ区切りの文字を書き、これは添え書き（metadata）にする。
//! 添え書きは他のアプリも作れるので、読むときは大きさと数値を確かめる。

use crate::model::Align;

/// これより大きい範囲は添え書きを付けない（文字だけのコピーになる）。
pub const MAX_ROWS: usize = 200;
pub const MAX_COLS: usize = 63;
pub const MAX_CELLS: usize = 2000;

const TAG: &str = "ppew-table1";
const RECORD: char = '\u{1e}';
const FIELD: char = '\u{1f}';

/// 長さはすべてポイント、色は 0xRRGGBB。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClipTable {
    pub widths: Vec<f32>,
    pub heights: Vec<f32>,
    /// `heights.len()` 行 × `widths.len()` 列。
    pub rows: Vec<Vec<ClipCell>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClipCell {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub size: f32,
    pub color: Option<u32>,
    pub fill: Option<u32>,
    pub align: Align,
    /// 罫線（左・上・右・下）の色と太さ。
    pub borders: [Option<(u32, f32)>; 4],
    /// 結合の大きさ。結合に隠れるセルは (0, 0)。
    pub span: (u32, u32),
}

impl Default for ClipCell {
    fn default() -> Self {
        Self {
            text: String::new(),
            bold: false,
            italic: false,
            underline: false,
            size: 11.0,
            color: None,
            fill: None,
            align: Align::Left,
            borders: [None; 4],
            span: (1, 1),
        }
    }
}

fn hex(c: Option<u32>) -> String {
    c.map_or_else(String::new, |c| format!("{c:06X}"))
}

fn color(s: &str) -> Option<Option<u32>> {
    if s.is_empty() {
        return Some(None);
    }
    u32::from_str_radix(s, 16)
        .ok()
        .filter(|c| *c <= 0xFF_FFFF)
        .map(Some)
}

fn length(s: &str) -> Option<f32> {
    s.parse().ok().filter(|v| (0.0..=4000.0).contains(v))
}

pub fn fits(rows: usize, cols: usize) -> bool {
    (1..=MAX_ROWS).contains(&rows) && (1..=MAX_COLS).contains(&cols) && rows * cols <= MAX_CELLS
}

impl ClipTable {
    pub fn encode(&self) -> String {
        let list = |v: &[f32]| v.iter().map(f32::to_string).collect::<Vec<_>>().join(",");
        let mut out = [TAG, &list(&self.widths), &list(&self.heights)].join("\u{1f}");
        for c in self.rows.iter().flatten() {
            let flags: String = [c.bold, c.italic, c.underline]
                .iter()
                .map(|&b| if b { '1' } else { '0' })
                .collect();
            let align = match c.align {
                Align::Center => "c",
                Align::Right => "r",
                _ => "l",
            };
            let borders = c
                .borders
                .map(|b| b.map_or_else(String::new, |(rgb, w)| format!("{rgb:06X}:{w}")));
            let text = c.text.replace([RECORD, FIELD], " ");
            out.push(RECORD);
            out.push_str(
                &[
                    &flags,
                    &c.size.to_string(),
                    &hex(c.color),
                    &hex(c.fill),
                    align,
                    &borders.join(","),
                    &format!("{},{}", c.span.0, c.span.1),
                    &text,
                ]
                .join("\u{1f}"),
            );
        }
        out
    }

    pub fn decode(s: &str) -> Option<Self> {
        let mut records = s.split(RECORD);
        let mut head = records.next()?.split(FIELD);
        if head.next()? != TAG {
            return None;
        }
        let list = |s: &str| s.split(',').map(length).collect::<Option<Vec<_>>>();
        let widths = list(head.next()?)?;
        let heights = list(head.next()?)?;
        let (rows, cols) = (heights.len(), widths.len());
        if !fits(rows, cols) {
            return None;
        }
        let mut cells = Vec::new();
        for r in records.by_ref().take(rows * cols + 1) {
            cells.push(cell(r)?);
        }
        if cells.len() != rows * cols {
            return None;
        }
        // 結合は表からはみ出さない
        for (i, c) in cells.iter().enumerate() {
            let (w, h) = (c.span.0 as usize, c.span.1 as usize);
            if w > cols - i % cols || h > rows - i / cols {
                return None;
            }
        }
        let mut cells = cells.into_iter();
        Some(Self {
            widths,
            heights,
            rows: (0..rows)
                .map(|_| cells.by_ref().take(cols).collect())
                .collect(),
        })
    }
}

fn cell(record: &str) -> Option<ClipCell> {
    let f: Vec<&str> = record.split(FIELD).collect();
    let [flags, size, fg, bg, align, borders, span, text] = f[..] else {
        return None;
    };
    let flag = |i: usize| flags.as_bytes().get(i) == Some(&b'1');
    let mut sides = [None; 4];
    let mut parts = borders.split(',');
    for side in &mut sides {
        let p = parts.next()?;
        if let Some((rgb, width)) = p.split_once(':') {
            *side = Some((color(rgb)??, length(width)?));
        }
    }
    let (w, h) = span.split_once(',')?;
    Some(ClipCell {
        text: text.to_owned(),
        bold: flag(0),
        italic: flag(1),
        underline: flag(2),
        size: length(size).filter(|s| *s >= 1.0)?,
        color: color(fg)?,
        fill: color(bg)?,
        align: match align {
            "c" => Align::Center,
            "r" => Align::Right,
            _ => Align::Left,
        },
        borders: sides,
        span: (w.parse().ok()?, h.parse().ok()?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ClipTable {
        let styled = ClipCell {
            text: "1,200\n円".into(),
            bold: true,
            underline: true,
            color: Some(0xFF0000),
            fill: Some(0xFFFF00),
            align: Align::Right,
            borders: [None, Some((0, 0.75)), None, Some((0x00FF00, 2.25))],
            span: (2, 1),
            ..ClipCell::default()
        };
        let hidden = ClipCell {
            span: (0, 0),
            ..ClipCell::default()
        };
        ClipTable {
            widths: vec![48.0, 60.5],
            heights: vec![15.0],
            rows: vec![vec![styled, hidden]],
        }
    }

    #[test]
    fn round_trips() {
        assert_eq!(ClipTable::decode(&sample().encode()), Some(sample()));
    }

    #[test]
    fn rejects_broken_or_oversized() {
        let good = sample().encode();
        assert_eq!(ClipTable::decode("ppew-link1\u{1f}a"), None);
        assert_eq!(ClipTable::decode(&good.replace("48,", "NaN,")), None);
        assert_eq!(ClipTable::decode(&good.replace("2,1", "3,1")), None);
        assert_eq!(
            ClipTable::decode(good.rsplit_once(RECORD).map_or("", |p| p.0)),
            None
        );
        assert!(fits(MAX_ROWS, 10) && !fits(MAX_ROWS + 1, 1) && !fits(1, MAX_COLS + 1));
        assert!(!fits(MAX_ROWS, 11));
    }
}
