//! 紙面に置かれた文字と罫線から表（[`ClipTable`]）を組み立てる（D-216）。PDF が最初の使い手。
//!
//! 座標は左上が原点・下向きが正・単位は pt。列の境目は縦の罫線と、字の無い縦の隙間。
//! 行は字の段で決め、横の罫線がある所は必ず分ける。上下を横の罫線で区切られた中の数段は、
//! 折り返したマスらしければ1行にまとめる。迷った所は [`Grid::unsure`] に残す。
//! shortcut: 縦の結合は作らない（1段ずつの行になる）。要るときは行も罫線の有無で結合する。

use std::collections::BTreeSet;
use std::ops::Range;

use crate::clip_table::{ClipCell, ClipTable, fits};
use crate::model::Align;

/// 1文字。`y` は字の中ほどの高さ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub ch: char,
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub size: f32,
    /// 文字認識の別の行か、空白の次の字。少しでも離れていれば、前の字とは別のかたまりにする。
    pub starts: bool,
}

/// まっすぐな線。`horizontal` なら `at` が y で `from..to` が x の範囲、そうでなければ逆。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rule {
    pub horizontal: bool,
    pub at: f32,
    pub from: f32,
    pub to: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub table: ClipTable,
    /// 読み違えているかもしれないセル（行・列、0 始まり）。
    pub unsure: Vec<(usize, usize)>,
}

/// 迷ったマスの色（黄色）。
const UNSURE_FILL: u32 = 0xFFF2A8;

/// 同じ線とみなすずれ。
const SNAP: f32 = 2.0;

/// 近い値をまとめた昇順の位置。
fn cluster(mut v: Vec<f32>, snap: f32) -> Vec<f32> {
    v.sort_by(f32::total_cmp);
    let mut out: Vec<(f32, f32)> = Vec::new();
    for x in v {
        match out.last_mut() {
            Some((_, last)) if x - *last <= snap => *last = x,
            _ => out.push((x, x)),
        }
    }
    out.into_iter().map(|(a, b)| (a + b) / 2.0).collect()
}

/// `at` の位置の線が `point` を通っているか。
fn ruled(rules: &[Rule], horizontal: bool, at: f32, point: f32) -> bool {
    rules.iter().any(|r| {
        r.horizontal == horizontal
            && (r.at - at).abs() <= SNAP
            && r.from - SNAP <= point
            && point <= r.to + SNAP
    })
}

/// 同じ段の字を、大きな隙間と `cut`（前の字の中ほどと次の字の中ほど）で分けたかたまり（左から）。
fn chunks<'a>(line: &'a [Glyph], cut: &'a [f32]) -> impl Iterator<Item = &'a [Glyph]> {
    let mid = |g: &Glyph| (g.x0 + g.x1) / 2.0;
    line.chunk_by(move |a, b| {
        let limit = if b.starts { 0.1 } else { 0.8 };
        b.x0 - a.x1 <= limit * a.size.max(b.size) && !cut.iter().any(|&c| mid(a) < c && c < mid(b))
    })
}

/// `ranges` を重なり（`slack` 以内の隙間も）でまとめた区間。
fn union(mut ranges: Vec<(f32, f32)>, slack: f32) -> Vec<(f32, f32)> {
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f32, f32)> = Vec::new();
    for (a, b) in ranges {
        match out.last_mut() {
            Some(l) if a <= l.1 + slack => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// 段の高さ。
fn height(line: &[Glyph]) -> f32 {
    line.iter().map(|g| g.y).sum::<f32>() / line.len() as f32
}

/// 段を表の行にまとめる。`row_rules`（表の幅の半分以上ある横の罫線）の間にある数段は、
/// どの列にも字がある段が1つ以下なら、折り返したマスとみなして1行にする。
/// 返り値は（段の番号の範囲, 怪しいか）。
fn group_rows(columns: &[Vec<usize>], ys: &[f32], row_rules: &[f32]) -> Vec<(Range<usize>, bool)> {
    let band = |y: f32| row_rules.partition_point(|&h| h < y);
    let bands: Vec<(usize, Range<usize>)> = {
        let mut out: Vec<(usize, Range<usize>)> = Vec::new();
        for (i, &y) in ys.iter().enumerate() {
            match out.last_mut() {
                Some((b, r)) if *b == band(y) => r.end = i + 1,
                _ => out.push((band(y), i..i + 1)),
            }
        }
        out
    };
    // 行ごとに罫線のある表か。
    let per_row =
        bands.len() >= 3 && bands.iter().filter(|b| b.1.len() == 1).count() * 2 > bands.len();
    let mut rows = Vec::new();
    for (b, r) in bands {
        let used: BTreeSet<usize> = columns[r.clone()].iter().flatten().copied().collect();
        let full = columns[r.clone()]
            .iter()
            .filter(|c| used.iter().all(|u| c.contains(u)))
            .count();
        let closed = b > 0 && b < row_rules.len() && r.len() > 1;
        // まとめた行は、空きのある行が続いているだけかもしれないので必ず知らせる。
        if closed && full <= 1 && used.len() > 1 {
            rows.push((r, true));
        } else {
            rows.extend(r.clone().map(|i| (i..i + 1, closed && per_row)));
        }
    }
    rows
}

/// 読み違えていそうな行の番号。行が割れていそう・表が2つありそうな所。
fn odd_rows(rows: &[(Vec<usize>, f32, f32)], rules: &[Rule], size: f32) -> Vec<usize> {
    let crossed = |horizontal: bool, from: f32, to: f32| {
        rules
            .iter()
            .any(|r| r.horizontal == horizontal && from < r.at && r.at < to)
    };
    let mut pitches: Vec<f32> = rows.windows(2).map(|w| w[1].1 - w[0].2).collect();
    pitches.sort_by(f32::total_cmp);
    let median = pitches
        .get(pitches.len().saturating_sub(1) / 2)
        .copied()
        .unwrap_or_default();
    let mut out: Vec<usize> = rows
        .windows(2)
        .enumerate()
        .filter(|(_, w)| {
            let (upper, lower) = (&w[0], &w[1]);
            let pitch = lower.1 - upper.2;
            let apart = !lower.0.iter().any(|c| upper.0.contains(c));
            // 傾いた行・折り返したマスは、行の間が詰まるか、字のある列が重ならない。
            let split = !crossed(true, upper.2, lower.1)
                && (pitch < 0.9 * size || pitch < 0.75 * median || (apart && pitch < 2.0 * size));
            // 大きく空いて縦の線も通っていなければ、別の表かもしれない。
            let gap = pitch > (2.5 * size).max(2.0 * median)
                && !rules
                    .iter()
                    .any(|r| !r.horizontal && r.from <= upper.2 && r.to >= lower.1);
            split || gap
        })
        .map(|(i, _)| i + 1)
        .collect();
    // 罫線の枠が離れて2つある（縦に並んだ表・横に並んだ表）。
    let apart = |horizontal: bool, min: f32| {
        let ranges = rules
            .iter()
            .filter(|r| r.horizontal == horizontal && r.to - r.from >= min)
            .map(|r| (r.from, r.to))
            .collect();
        union(ranges, size).len() > 1
    };
    if apart(true, 3.0 * size) || apart(false, size) {
        out.push(0);
    }
    out
}

/// ほとんどの段で字の無い所を列の境目にする。両端は字の端。
fn gap_columns(lines: &[Vec<Glyph>]) -> Vec<f32> {
    let spans: Vec<(f32, f32, usize)> = lines
        .iter()
        .enumerate()
        .flat_map(|(i, l)| chunks(l, &[]).map(move |c| (c[0].x0, c[c.len() - 1].x1, i)))
        .collect();
    let mut edges: Vec<f32> = spans.iter().flat_map(|&(a, b, _)| [a, b]).collect();
    edges.sort_by(f32::total_cmp);
    edges.dedup();
    let (Some(&left), Some(&right)) = (edges.first(), edges.last()) else {
        return Vec::new();
    };
    // 表題などの長い1行が列をつぶさないよう、段の 1 割までは通ってよい。
    let allowed = lines.len() / 10;
    let mut cols = vec![left];
    let mut gap: Option<f32> = None;
    for w in edges.windows(2) {
        let mid = (w[0] + w[1]) / 2.0;
        let cover = spans.iter().filter(|s| s.0 < mid && mid < s.1).count();
        if cover <= allowed {
            gap.get_or_insert(w[0]);
        } else if let Some(start) = gap.take()
            && w[0] - start >= 2.0
        {
            cols.push((start + w[0]) / 2.0);
        }
    }
    cols.push(right);
    cols
}

/// 罫線でない境目のうち、両隣の列の両方に字がある段が1つも無いものを消す。
/// 左寄せの見出しと右寄せの数字が、別の列になるのを防ぐ。
fn join_split_columns(lines: &[Vec<Glyph>], ruled_cols: &[f32], cols: &mut Vec<f32>) {
    let mut i = 1;
    while i + 1 < cols.len() {
        let (lo, x, hi) = (cols[i - 1], cols[i], cols[i + 1]);
        let has = |l: &[Glyph], a: f32, b: f32| {
            l.iter().any(|g| {
                let mid = (g.x0 + g.x1) / 2.0;
                a <= mid && mid < b
            })
        };
        if ruled_cols.contains(&x) || lines.iter().any(|l| has(l, lo, x) && has(l, x, hi)) {
            i += 1;
        } else {
            cols.remove(i);
        }
    }
}

/// `glyphs` と `rules` は表の範囲の中の物だけを渡す。表にならない（1列だけ・大きすぎる）ときは `None`。
pub fn build(glyphs: &[Glyph], rules: &[Rule]) -> Option<Grid> {
    let mut sorted: Vec<Glyph> = glyphs
        .iter()
        .copied()
        .filter(|g| !g.ch.is_whitespace())
        .collect();
    sorted.sort_by(|a, b| a.y.total_cmp(&b.y));
    let sorted_size = sorted.iter().map(|g| g.size).fold(0.0, f32::max);
    let hs = cluster(
        rules
            .iter()
            .filter(|r| r.horizontal)
            .map(|r| r.at)
            .collect(),
        SNAP,
    );
    let mut lines: Vec<Vec<Glyph>> = Vec::new();
    for g in sorted {
        match lines.last_mut() {
            Some(l)
                if l.last().is_some_and(|p| {
                    g.y - p.y <= 0.5 * g.size.min(p.size) && !hs.iter().any(|&h| p.y < h && h < g.y)
                }) =>
            {
                l.push(g)
            }
            _ => lines.push(vec![g]),
        }
    }
    for l in &mut lines {
        l.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    }
    // 短い線（下線・文字の飾り）は列の境目にしない。
    let size = sorted_size;
    let ruled_cols = cluster(
        rules
            .iter()
            .filter(|r| !r.horizontal && r.to - r.from >= size)
            .map(|r| r.at)
            .collect(),
        SNAP,
    );
    let mut cols = ruled_cols.clone();
    let gaps = gap_columns(&lines);
    cols.extend(gaps.iter().enumerate().filter_map(|(i, &x)| {
        // 字の端は、その外に罫線が無いときだけ境目にする。
        let inside = (i == 0 && ruled_cols.first().is_some_and(|&c| c < x))
            || (i + 1 == gaps.len() && ruled_cols.last().is_some_and(|&c| c > x));
        (!inside && !ruled_cols.iter().any(|c| (c - x).abs() <= size)).then_some(x)
    }));
    cols.sort_by(f32::total_cmp);
    join_split_columns(&lines, &ruled_cols, &mut cols);
    let ncols = cols.len().saturating_sub(1);
    if ncols < 2 || !fits(lines.len(), ncols) {
        return None;
    }
    let col_of = |x: f32| cols[1..ncols].partition_point(|&c| c <= x);
    // 貼った先でも表に見えるよう、細い黒の罫線を付ける。
    let blank = ClipCell {
        borders: [Some((0, 0.75)); 4],
        ..ClipCell::default()
    };
    let columns: Vec<Vec<usize>> = lines
        .iter()
        .map(|l| l.iter().map(|g| col_of((g.x0 + g.x1) / 2.0)).collect())
        .collect();
    let ys: Vec<f32> = lines.iter().map(|l| height(l)).collect();
    let left = cols[0];
    let right = cols[ncols];
    let row_rules: Vec<f32> = hs
        .iter()
        .copied()
        .filter(|&h| {
            let on = rules
                .iter()
                .filter(|r| r.horizontal && (r.at - h).abs() <= SNAP)
                .map(|r| (r.from.max(left), r.to.min(right)))
                .filter(|r| r.0 < r.1)
                .collect();
            union(on, SNAP).iter().map(|r| r.1 - r.0).sum::<f32>() >= 0.5 * (right - left)
        })
        .collect();
    let mut rows = Vec::new();
    let mut heights = Vec::new();
    let mut unsure = Vec::new();
    // 行ごとの（字のある列, 最初の段の高さ, 最後の段の高さ）。
    let mut shapes = Vec::new();
    for (r, (group, odd)) in group_rows(&columns, &ys, &row_rules)
        .into_iter()
        .enumerate()
    {
        let mut cells = vec![blank.clone(); ncols];
        // 左のセルにつながる列。
        let mut joined = vec![false; ncols];
        for i in group.clone() {
            let line = &lines[i];
            // この段を通っている縦の罫線。字のかたまりはそこで必ず分ける。
            let walls: Vec<f32> = ruled_cols
                .iter()
                .copied()
                .filter(|&c| ruled(rules, false, c, ys[i]))
                .collect();
            let mut ends: Vec<Option<f32>> = vec![None; ncols];
            for c in chunks(line, &walls) {
                let (first, last) = (c[0], c[c.len() - 1]);
                let from = col_of(first.x0 + SNAP);
                let to = col_of(last.x1 - SNAP).max(from);
                joined[from + 1..=to].fill(true);
                let mut at = from;
                while joined[at] {
                    at -= 1;
                }
                // 同じマスに離れた2つがあれば、列が足りていないかもしれない。
                if ends[at].is_some_and(|end| first.x0 - end > 0.8 * first.size) {
                    unsure.push((r, at));
                }
                // 罫線の無い表でつないだマスは、隣の字かもしれない。
                if to > from && ruled_cols.is_empty() {
                    unsure.push((r, at));
                }
                // 折り返した続きの段。英数字どうしのときだけ空白を入れる。
                if ends[at].is_none()
                    && cells[at]
                        .text
                        .ends_with(|c: char| c.is_ascii_alphanumeric())
                    && first.ch.is_ascii_alphanumeric()
                {
                    cells[at].text.push(' ');
                }
                for g in c {
                    if ends[at].is_some_and(|end| g.x0 - end > 0.25 * g.size) {
                        cells[at].text.push(' ');
                    }
                    cells[at].text.push(g.ch);
                    cells[at].size = g.size.clamp(1.0, 400.0);
                    ends[at] = Some(g.x1);
                }
            }
        }
        let mut anchor = 0;
        for i in 1..ncols {
            if joined[i] {
                let text = std::mem::take(&mut cells[i].text);
                cells[anchor].text.push_str(&text);
                cells[anchor].span.0 += 1;
                cells[i].span = (0, 0);
            } else {
                anchor = i;
            }
        }
        for (i, c) in cells.iter_mut().enumerate() {
            if is_number(&c.text) {
                c.align = Align::Right;
                // 空白で分かれた数字は、列が1つにつながったのかもしれない。
                let mut parts = c
                    .text
                    .split(' ')
                    .filter(|p| p.bytes().any(|b| b.is_ascii_digit()));
                if parts.nth(1).is_some() {
                    unsure.push((r, i));
                }
            }
        }
        if odd {
            unsure.extend(filled(r, &cells));
        }
        shapes.push((
            (0..ncols).filter(|&i| !cells[i].text.is_empty()).collect(),
            ys[group.start],
            ys[group.end - 1],
        ));
        let size = lines[group.clone()]
            .iter()
            .flatten()
            .map(|g| g.size)
            .fold(0.0, f32::max);
        heights.push((size * 1.4 * group.len() as f32).clamp(1.0, 400.0));
        rows.push(cells);
    }
    for r in odd_rows(&shapes, rules, size) {
        unsure.extend(filled(r, &rows[r]));
    }
    unsure.sort_unstable();
    unsure.dedup();
    let mut widths: Vec<f32> = cols
        .windows(2)
        .map(|w| (w[1] - w[0]).clamp(1.0, 4000.0))
        .collect();
    drop_empty_columns(&mut widths, &mut rows, &mut unsure);
    if widths.len() < 2 {
        return None;
    }
    // 迷ったマスは黄色にして、貼った先でも分かるようにする。
    for &(r, c) in &unsure {
        rows[r][c].fill = Some(UNSURE_FILL);
    }
    Some(Grid {
        table: ClipTable {
            widths,
            heights,
            rows,
        },
        unsure,
    })
}

/// `r` 行目の字のあるマス。
fn filled(r: usize, cells: &[ClipCell]) -> impl Iterator<Item = (usize, usize)> {
    cells
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.text.is_empty())
        .map(move |(i, _)| (r, i))
}

/// どの段にも字が無い列を消し、幅は隣に足す。
fn drop_empty_columns(
    widths: &mut Vec<f32>,
    rows: &mut [Vec<ClipCell>],
    unsure: &mut [(usize, usize)],
) {
    for i in (0..widths.len()).rev() {
        if widths.len() == 1 || rows.iter().any(|r| !r[i].text.is_empty()) {
            continue;
        }
        for row in rows.iter_mut() {
            let span = row[i].span;
            if span.0 == 0 {
                if let Some(a) = row[..i].iter_mut().rfind(|c| c.span.0 > 0) {
                    a.span.0 -= 1;
                }
            } else if span.0 > 1 {
                row[i + 1].span = (span.0 - 1, span.1);
            }
            row.remove(i);
        }
        let w = widths.remove(i);
        let n = i.min(widths.len() - 1);
        widths[n] = (widths[n] + w).min(4000.0);
        for u in unsure.iter_mut().filter(|u| u.1 > i || u.1 == widths.len()) {
            u.1 -= 1;
        }
    }
}

fn is_number(s: &str) -> bool {
    s.chars().any(|c| c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_digit() || " ,.-+%△▲()¥$".contains(c))
}

/// 絵の中の線の太さの上限（画素）。shortcut: 144dpi の 4pt。これより太い罫線は拾えない。
const IMAGE_LINE_MAX: usize = 8;

/// 白黒の画像（1画素1バイト、左上から行ごと）の長い黒の線を [`Rule`] にする。座標は画素。
/// `min` より短い線は字の一部とみなす。大きさが合わなければ空。
pub fn image_rules(width: usize, height: usize, gray: &[u8], min: usize) -> Vec<Rule> {
    if width == 0 || Some(gray.len()) != width.checked_mul(height) || min == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for horizontal in [true, false] {
        let (lines, len) = if horizontal {
            (height, width)
        } else {
            (width, height)
        };
        // 重なって隣り合う走りをまとめた (from, to, 最初の行, 最後の行)。
        let mut groups: Vec<(usize, usize, usize, usize)> = Vec::new();
        // まだ伸びるかもしれないまとまりの番号。
        let mut open: Vec<usize> = Vec::new();
        for at in 0..lines {
            open.retain(|&g| groups[g].3 + 1 >= at);
            let mut run = 0;
            for i in 0..=len {
                let dark = i < len
                    && gray[if horizontal {
                        at * width + i
                    } else {
                        i * width + at
                    }] < 160;
                if dark {
                    run += 1;
                    continue;
                }
                if run >= min {
                    let from = i - run;
                    match open
                        .iter()
                        .find(|&&g| from < groups[g].1 && groups[g].0 < i)
                    {
                        Some(&g) => {
                            let g = &mut groups[g];
                            (g.0, g.1, g.3) = (g.0.min(from), g.1.max(i), at);
                        }
                        None => {
                            open.push(groups.len());
                            groups.push((from, i, at, at));
                        }
                    }
                }
                run = 0;
            }
        }
        out.extend(
            groups
                .into_iter()
                // 太いのは線でなく面（影・塗り）。
                .filter(|g| g.3 - g.2 < IMAGE_LINE_MAX)
                .map(|(from, to, first, last)| Rule {
                    horizontal,
                    at: (first + last) as f32 / 2.0,
                    from: from as f32,
                    to: to as f32,
                }),
        );
    }
    out
}

/// 文字認識の1行（枠と文字）を、字の幅を等分して [`Glyph`] にする。全角は半角の2倍の幅。
pub fn line_glyphs(text: &str, x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Glyph> {
    let weight = |c: char| if c.is_ascii() { 1.0 } else { 2.0 };
    let total: f32 = text.chars().map(weight).sum();
    let mut x = x0;
    let mut space = true;
    text.chars()
        .map(|ch| {
            let w = (x1 - x0) * weight(ch) / total;
            x += w;
            Glyph {
                ch,
                x0: x - w,
                x1: x,
                y: (y0 + y1) / 2.0,
                size: (y1 - y0).max(1.0),
                // 空白の次も区切れる所（認識が隣のマスとつなげて返すことがある）。
                starts: std::mem::replace(&mut space, ch.is_whitespace()),
            }
        })
        .collect()
}

/// 桁区切りが崩れた数字か。「11.264」は「11,264」の読み違いが多い。
fn odd_number(s: &str) -> bool {
    let s = s.trim_start_matches(['▲', '△', '-', '¥']);
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let parts: Vec<&str> = s.trim_end_matches(['円', '%']).split(',').collect();
    if parts.len() > 1 {
        // 区切りのある数字は3桁ごと。最後の組だけ小数が付いてよい。
        let last = parts.len() - 1;
        return digits(parts[0].get(..1).unwrap_or_default())
            && parts.iter().enumerate().skip(1).any(|(i, p)| {
                let p = if i == last {
                    p.split_once('.').map_or(*p, |x| x.0)
                } else {
                    p
                };
                p.len() != 3 || !digits(p)
            });
    }
    parts[0]
        .split_once('.')
        .is_some_and(|(a, b)| digits(a) && a != "0" && b.len() == 3 && digits(b))
}

impl Grid {
    /// 文字認識で読んだ表の、形のおかしい数字に印を付ける。
    pub fn mark_odd_numbers(&mut self) {
        for (r, row) in self.table.rows.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                if odd_number(&cell.text) {
                    cell.fill = Some(UNSURE_FILL);
                    self.unsure.push((r, c));
                }
            }
        }
        self.unsure.sort_unstable();
        self.unsure.dedup();
    }

    /// クリップボードに書く文字（タブ区切り）。Sheets はこれを貼る。
    pub fn tsv(&self) -> String {
        self.table
            .rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|c| c.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `x` から始まる1語（1字 5pt、大きさ 10）。
    fn word(x: f32, y: f32, s: &str) -> Vec<Glyph> {
        s.chars()
            .enumerate()
            .map(|(i, ch)| Glyph {
                ch,
                x0: x + 5.0 * i as f32,
                x1: x + 5.0 * (i + 1) as f32,
                y,
                size: 10.0,
                starts: false,
            })
            .collect()
    }

    fn rule(horizontal: bool, at: f32, from: f32, to: f32) -> Rule {
        Rule {
            horizontal,
            at,
            from,
            to,
        }
    }

    #[test]
    fn table_grid_splits_columns_by_gaps() {
        let g = [
            word(0.0, 10.0, "name"),
            word(100.0, 10.0, "price"),
            word(0.0, 24.0, "tea"),
            word(105.0, 24.0, "1,200"),
        ]
        .concat();
        let got = build(&g, &[]).unwrap();
        assert_eq!(got.tsv(), "name\tprice\ntea\t1,200");
        assert_eq!(got.table.rows[1][1].align, Align::Right);
        assert!(got.unsure.is_empty());
    }

    #[test]
    fn table_grid_follows_rules_and_merges_where_no_line() {
        // 2列。1段目は中の線が無い（表題）。
        let mut rules = vec![rule(false, 0.0, 0.0, 30.0), rule(false, 100.0, 0.0, 30.0)];
        rules.push(rule(false, 50.0, 15.0, 30.0));
        rules.push(rule(true, 15.0, 0.0, 100.0));
        let g = [
            word(40.0, 8.0, "title"),
            word(2.0, 22.0, "a"),
            word(52.0, 22.0, "b"),
        ]
        .concat();
        let got = build(&g, &rules).unwrap();
        assert_eq!(got.table.rows[0][0].text, "title");
        assert_eq!(got.table.rows[0][0].span, (2, 1));
        assert_eq!(got.table.rows[0][1].span, (0, 0));
        assert_eq!(got.tsv(), "title\t\na\tb");
    }

    #[test]
    fn table_grid_splits_at_a_line() {
        let rules = [rule(false, 25.0, 0.0, 30.0)];
        let g = [word(0.0, 10.0, "ab"), word(30.0, 10.0, "cd")].concat();
        let got = build(&g, &rules).unwrap();
        assert_eq!(got.tsv(), "ab\tcd");
        assert!(got.unsure.is_empty());
    }

    #[test]
    fn table_grid_marks_two_texts_in_one_cell() {
        let rules = [
            rule(false, 0.0, 0.0, 30.0),
            rule(false, 100.0, 0.0, 30.0),
            rule(false, 200.0, 0.0, 30.0),
        ];
        // 表題のような長い行が多く、隙間が境目にならない。
        let mut g = [word(10.0, 10.0, "a"), word(60.0, 10.0, "b")].concat();
        for i in 1..12 {
            g.extend(word(10.0, 10.0 + 14.0 * i as f32, &"x".repeat(12)));
        }
        g.extend(word(110.0, 10.0, "z"));
        let got = build(&g, &rules).unwrap();
        assert!(got.unsure.contains(&(0, 0)));
        assert!(got.table.rows[0][0].fill.is_some());
        assert_eq!(ClipTable::decode(&got.table.encode()), Some(got.table));
    }

    #[test]
    fn table_grid_reads_rules_and_lines_from_an_image() {
        let (w, h) = (100, 40);
        let mut gray = vec![255u8; w * h];
        for x in 0..w {
            gray[20 * w + x] = 0;
        }
        for y in 0..h {
            gray[y * w + 50] = 0;
        }
        let rules = image_rules(w, h, &gray, 30);
        assert_eq!(rules.len(), 2);
        assert!(image_rules(w, h + 1, &gray, 30).is_empty());
        let g = [
            line_glyphs("ab", 5.0, 5.0, 25.0, 15.0),
            line_glyphs("値段", 60.0, 5.0, 90.0, 15.0),
            line_glyphs("cd", 5.0, 25.0, 25.0, 35.0),
            line_glyphs("12", 60.0, 25.0, 90.0, 35.0),
        ]
        .concat();
        assert_eq!(build(&g, &rules).unwrap().tsv(), "ab\t値段\ncd\t12");
    }

    #[test]
    fn table_grid_flags_broken_thousands() {
        for odd in ["11.264", "1,08", "▲1,23,456円", "12,34.5"] {
            assert!(odd_number(odd), "{odd}");
        }
        for ok in ["11,264", "0.125", "3.14", "1,234.5%", "A4", "2019", "a,b"] {
            assert!(!odd_number(ok), "{ok}");
        }
    }

    /// 2列3行の全部に罫線がある表。2行目は1列目が折り返している。
    fn boxed() -> Vec<Rule> {
        let mut rules: Vec<Rule> = [0.0, 100.0, 200.0]
            .map(|x| rule(false, x, 0.0, 70.0))
            .to_vec();
        rules.extend([0.0, 20.0, 50.0, 70.0].map(|y| rule(true, y, 0.0, 200.0)));
        rules
    }

    #[test]
    fn table_grid_keeps_a_wrapped_cell_in_one_row_and_warns() {
        // 折り返さないマスは上ぞろえと中央ぞろえ。
        for y in [28.0, 34.0] {
            let g = [
                word(2.0, 10.0, "a"),
                word(102.0, 10.0, "1"),
                word(2.0, 28.0, "long"),
                word(2.0, 40.0, "name"),
                word(102.0, y, "2"),
                word(2.0, 60.0, "c"),
                word(102.0, 60.0, "3"),
            ]
            .concat();
            let got = build(&g, &boxed()).unwrap();
            assert_eq!(got.tsv(), "a\t1\nlong name\t2\nc\t3");
            assert_eq!(got.unsure, [(1, 0), (1, 1)]);
        }
    }

    #[test]
    fn table_grid_keeps_rows_without_inner_lines() {
        // 見出しの下だけに線がある表は、段がそのまま行。注意は出さない。
        let rules = [0.0, 20.0, 80.0].map(|y| rule(true, y, 0.0, 130.0));
        let mut g = [word(0.0, 10.0, "name"), word(100.0, 10.0, "price")].concat();
        for y in [30.0, 44.0, 58.0] {
            g.extend([word(0.0, y, "tea"), word(100.0, y, "100")].concat());
        }
        let got = build(&g, &rules).unwrap();
        assert_eq!(got.table.rows.len(), 4);
        assert!(got.unsure.is_empty());
    }

    #[test]
    fn table_grid_warns_about_split_rows_two_tables_and_joined_numbers() {
        let row = |y: f32| [word(0.0, y, "ab"), word(100.0, y, "cd")].concat();
        // 傾いた行は、行の間が詰まって出る。
        let g = [
            row(10.0),
            word(0.0, 24.0, "ef"),
            word(100.0, 30.0, "gh"),
            row(44.0),
        ]
        .concat();
        assert!(build(&g, &[]).unwrap().unsure.contains(&(2, 1)));
        // 大きく空いた下は別の表かもしれない。
        let g = [row(10.0), row(24.0), row(90.0), row(104.0)].concat();
        assert_eq!(build(&g, &[]).unwrap().unsure, [(2, 0), (2, 1)]);
        // 横に離れた2つの枠。
        let rules = [rule(true, 0.0, 0.0, 60.0), rule(true, 0.0, 90.0, 160.0)];
        assert!(!build(&row(10.0), &rules).unwrap().unsure.is_empty());
        // 隙間が狭くて列が分かれなかった数字。
        let g = [
            row(10.0),
            [
                word(0.0, 24.0, "12"),
                word(14.0, 24.0, "34"),
                word(100.0, 24.0, "5"),
            ]
            .concat(),
        ]
        .concat();
        assert_eq!(build(&g, &[]).unwrap().unsure, [(1, 0)]);
    }

    #[test]
    fn table_grid_ignores_dark_areas_in_an_image() {
        let (w, h) = (100, 60);
        let mut gray = vec![255u8; w * h];
        gray[..w * 20].fill(0);
        for y in [40, 41, 42] {
            gray[y * w..(y + 1) * w].fill(0);
        }
        let rules = image_rules(w, h, &gray, 80);
        assert_eq!(rules, [rule(true, 41.0, 0.0, 100.0)]);
    }

    #[test]
    fn table_grid_refuses_one_column() {
        assert!(build(&word(0.0, 10.0, "text"), &[]).is_none());
        assert!(build(&[], &[]).is_none());
    }
}
