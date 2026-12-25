//! ページに積む（WR-M1-5a・5b）。

use std::ops::Range;

use super::lines::ParaLines;

#[derive(Debug, Clone, PartialEq)]
pub struct RowItem {
    pub height: f32,
    /// 見出し行（表の先頭から続く行だけがページをまたいで繰り返される）。
    pub is_header: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Para(ParaLines),
    /// shortcut: 行の途中では分けない（1行が1ページより高ければはみ出して置く）。
    Table(Vec<RowItem>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Placement {
    /// 段落 `block` の行 `lines` を、ページ内の高さ `y`（間隔の前）から置く。
    Para {
        block: usize,
        lines: Range<usize>,
        y: f32,
    },
    /// 表 `block` の行 `rows` を `y` から置く。`repeated` は先頭に繰り返す見出し行。
    Rows {
        block: usize,
        rows: Range<usize>,
        repeated: Range<usize>,
        y: f32,
    },
}

/// 脚注。段落 `block` の行 `line`（表なら行 `line` のセル）に参照があり、本文は高さ `height`（pt）でそのページの下に置く。
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub block: usize,
    pub line: usize,
    pub height: f32,
    /// ページの最初の脚注の上に取る、区切り線の行の高さ。
    pub sep: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    pub placements: Vec<Placement>,
    /// このページの下に置く脚注（`notes` の番号。参照の順）。
    pub notes: Vec<usize>,
    /// 脚注の高さの合計（pt）。
    pub notes_h: f32,
}

struct St<'a> {
    pages: Vec<Page>,
    cur: Vec<Placement>,
    notes: &'a [Note],
    cur_notes: Vec<usize>,
    notes_h: f32,
    y: f32,
    /// 自然な改ページの直後（段落前の間隔を消す）。
    soft_top: bool,
}

impl St<'_> {
    fn new_page(&mut self, forced: bool) {
        self.pages.push(Page {
            placements: std::mem::take(&mut self.cur),
            notes: std::mem::take(&mut self.cur_notes),
            notes_h: std::mem::take(&mut self.notes_h),
        });
        self.y = 0.0;
        self.soft_top = !forced;
    }
}

fn first_height(b: Option<&Block>) -> f32 {
    match b {
        Some(Block::Para(p)) => p.fmt.space_before + p.heights.first().copied().unwrap_or(0.0),
        Some(Block::Table(r)) => r.first().map_or(0.0, |r| r.height),
        None => 0.0,
    }
}

/// `page_h` は本文の高さ（pt）。ページごとの置き場所を返す。
/// shortcut: `keep_next` の連鎖（2段以上）・脚注の次ページへの続きは未対応。
pub fn paginate(blocks: &[Block], page_h: f32) -> Vec<Page> {
    paginate_with_notes(blocks, &[], page_h)
}

/// 脚注つき。参照のある行が置かれるページの下に脚注を置き、その高さぶん本文を押し出す。
pub fn paginate_with_notes(blocks: &[Block], notes: &[Note], page_h: f32) -> Vec<Page> {
    run(blocks, notes, page_h, 0, false)
}

/// ブロック `from` から後ろだけを、`soft_top` の状態で積み直す（`paginate_from` の本体）。
fn run(blocks: &[Block], notes: &[Note], page_h: f32, from: usize, soft_top: bool) -> Vec<Page> {
    let mut s = St {
        pages: vec![],
        cur: vec![],
        notes,
        cur_notes: vec![],
        notes_h: 0.0,
        y: 0.0,
        soft_top,
    };
    for (i, b) in blocks.iter().enumerate().skip(from) {
        match b {
            Block::Para(p) => place_para(&mut s, i, p, blocks.get(i + 1), page_h),
            Block::Table(rows) => place_table(&mut s, i, rows, page_h),
        }
    }
    if !s.cur.is_empty() || !s.cur_notes.is_empty() {
        s.new_page(true);
    }
    s.pages
}

/// 図の折り返し（WR-M2-7b）を高さを持つブロックにする。行内・上下は本文の流れの中で `height`（pt）を取り、
/// 前面・背面は流れに影響しない（`None`）。1 行の表と同じ扱い（行の途中では分けない）。
/// 四角・外周・内側も高さは取らず、行を狭めて避ける（`Float`）。
pub fn figure_block(wrap: &crate::model::Wrap, height: f32) -> Option<Block> {
    use crate::model::Wrap;
    matches!(wrap, Wrap::Inline | Wrap::TopAndBottom).then(|| {
        Block::Table(vec![RowItem {
            height,
            is_header: false,
        }])
    })
}

/// 編集した段落から後ろだけをやり直す（WR-M3-2）。`prev` は編集前のページ割り、`first_changed` は
/// 変わった最初のブロック番号（それより前のブロックの数と中身は変わっていないこと）。
/// 変わったブロックの1つ前（`keep_next` で影響を受ける）が載るページから、段落の先頭で始まる所まで戻って積み直し、それより前のページは `prev` のまま使う。
/// shortcut: 積み直した結果が元と合う所で打ち切る最適化はしない（最後まで積み直す）。
pub fn paginate_from(
    blocks: &[Block],
    notes: &[Note],
    page_h: f32,
    prev: &[Page],
    first_changed: usize,
) -> Vec<Page> {
    let starts_block = |pg: &Page| match pg.placements.first() {
        Some(Placement::Para { block, lines, .. }) => (lines.start == 0).then_some(*block),
        Some(Placement::Rows { block, rows, .. }) => (rows.start == 0).then_some(*block),
        None => None,
    };
    let touches = |pg: &Page| {
        pg.placements.iter().any(|pl| match pl {
            Placement::Para { block, .. } | Placement::Rows { block, .. } => {
                *block + 1 >= first_changed
            }
        })
    };
    let Some(hit) = prev.iter().position(touches) else {
        return paginate_with_notes(blocks, notes, page_h);
    };
    // 戻り先: 先頭ページか、ブロックの先頭から始まるページ（1つ前のページが変更より前で終わっている）。
    let Some(k) = (1..=hit)
        .rev()
        .find(|&k| starts_block(&prev[k]).is_some())
        .filter(|_| first_changed > 0)
    else {
        return paginate_with_notes(blocks, notes, page_h);
    };
    let Some(first) = starts_block(&prev[k]) else {
        return paginate_with_notes(blocks, notes, page_h);
    };
    // 戻り先の前のページが強制の改ページで終わったか（段落前の間隔を消すかどうか）。
    let forced = |b: usize| match (prev[k - 1].placements.last(), blocks.get(b)) {
        (_, Some(Block::Para(p))) if p.fmt.page_break_before => true,
        (Some(Placement::Para { block, lines, .. }), _) => matches!(
            blocks.get(*block),
            Some(Block::Para(p)) if lines.end > 0 && p.break_after.contains(&(lines.end - 1))
        ),
        _ => false,
    };
    let mut out = prev[..k].to_vec();
    out.extend(run(blocks, notes, page_h, first, !forced(first)));
    out
}

/// 段落 `i` の行 `line` の脚注を置くと本文がさらに狭くなる分。`first` はページにまだ脚注が無い。
fn notes_cost(s: &St, i: usize, line: usize, first: bool) -> f32 {
    let mut cost = 0.0;
    for (k, n) in notes_at(s.notes, i, line).enumerate() {
        cost += s.notes[n].height;
        if first && k == 0 {
            cost += s.notes[n].sep;
        }
    }
    cost
}

impl St<'_> {
    fn put_note(&mut self, n: usize) {
        if self.cur_notes.is_empty() {
            self.notes_h += self.notes[n].sep;
        }
        self.cur_notes.push(n);
        self.notes_h += self.notes[n].height;
    }
}

/// 段落 `i` の行 `line` に付く脚注（`notes` の番号）。
fn notes_at<'a>(notes: &'a [Note], i: usize, line: usize) -> impl Iterator<Item = usize> + 'a {
    notes
        .iter()
        .enumerate()
        .filter(move |(_, n)| n.block == i && n.line == line)
        .map(|(k, _)| k)
}

fn place_para(s: &mut St, i: usize, p: &ParaLines, next: Option<&Block>, page_h: f32) {
    let n = p.heights.len();
    if p.fmt.page_break_before && !s.cur.is_empty() {
        s.new_page(true);
    }
    let mut start = 0;
    while start < n {
        // 改ページ文字までを 1 区間とする（区間の中でウィドウ・オーファンを見る）。
        let seg_end = p
            .break_after
            .iter()
            .find(|&&b| b >= start)
            .map_or(n, |b| b + 1);
        let before = if start == 0 && !s.soft_top {
            p.fmt.space_before
        } else {
            0.0
        };
        let avail = page_h - s.y - before;
        let (mut k, mut used, mut added) = (0, 0.0, 0.0);
        while start + k < seg_end {
            let extra = notes_cost(s, i, start + k, s.cur_notes.is_empty() && added == 0.0);
            if used + p.heights[start + k] + added + extra + s.notes_h > avail + 1e-3 {
                break;
            }
            used += p.heights[start + k];
            added += extra;
            k += 1;
        }
        let rest = seg_end - start;
        if k < rest {
            let mut take = if p.fmt.keep_lines {
                0
            } else if !p.fmt.widow_control {
                k
            } else if rest - k < 2 {
                // ウィドウ: 次のページに 1 行だけ残さない。
                rest.saturating_sub(2).min(k)
            } else {
                k
            };
            // オーファン: ページの末尾に段落の最初の 1 行だけを置かない。
            if p.fmt.widow_control && start == 0 && take < 2 {
                take = 0;
            }
            if take == 0 {
                if !s.cur.is_empty() {
                    s.new_page(false);
                    continue;
                }
                take = k.max(1); // 空のページでも入らない: はみ出して置く
            }
            k = take;
        } else if p.fmt.keep_next
            && seg_end == n
            && !s.cur.is_empty()
            && s.y
                + before
                + (0..k).map(|j| p.heights[start + j]).sum::<f32>()
                + p.fmt.space_after
                + first_height(next)
                + s.notes_h
                > page_h
        {
            s.new_page(false);
            continue;
        }
        let h: f32 = (0..k).map(|j| p.heights[start + j]).sum();
        s.cur.push(Placement::Para {
            block: i,
            lines: start..start + k,
            y: s.y,
        });
        s.soft_top = false;
        for line in start..start + k {
            for n in notes_at(s.notes, i, line) {
                s.put_note(n);
            }
        }
        s.y += before + h;
        start += k;
        if start == n {
            s.y += p.fmt.space_after;
        }
        if start < seg_end {
            s.new_page(false);
        } else if start < n || p.break_after.contains(&(n - 1)) {
            s.new_page(true);
        }
    }
    if n == 0 && p.fmt.page_break_before {
        s.soft_top = false;
    }
}

fn place_table(s: &mut St, i: usize, rows: &[RowItem], page_h: f32) {
    let hn = rows.iter().take_while(|r| r.is_header).count();
    let hdr_h: f32 = rows[..hn].iter().map(|r| r.height).sum();
    let (mut seg_start, mut seg_y, mut repeated) = (0, s.y, 0..0);
    for (r, row) in rows.iter().enumerate() {
        let h = row.height;
        let extra = notes_cost(s, i, r, s.cur_notes.is_empty());
        if s.y + h + extra + s.notes_h > page_h + 1e-3 && !(s.cur.is_empty() && r == seg_start) {
            if r > seg_start {
                s.cur.push(Placement::Rows {
                    block: i,
                    rows: seg_start..r,
                    repeated: repeated.clone(),
                    y: seg_y,
                });
            }
            s.new_page(false);
            seg_start = r;
            seg_y = 0.0;
            repeated = if r >= hn { 0..hn } else { 0..0 };
            s.y = if r >= hn { hdr_h } else { 0.0 };
        }
        s.y += h;
        for n in notes_at(s.notes, i, r) {
            s.put_note(n);
        }
    }
    if !rows.is_empty() {
        s.cur.push(Placement::Rows {
            block: i,
            rows: seg_start..rows.len(),
            repeated,
            y: seg_y,
        });
        s.soft_top = false;
    }
}
