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

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    pub placements: Vec<Placement>,
}

struct St {
    pages: Vec<Page>,
    cur: Vec<Placement>,
    y: f32,
    /// 自然な改ページの直後（段落前の間隔を消す）。
    soft_top: bool,
}

impl St {
    fn new_page(&mut self, forced: bool) {
        self.pages.push(Page {
            placements: std::mem::take(&mut self.cur),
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
/// shortcut: 段組み・脚注・図の回り込み・`keep_next` の連鎖（2段以上）は未対応。
pub fn paginate(blocks: &[Block], page_h: f32) -> Vec<Page> {
    let mut s = St {
        pages: vec![],
        cur: vec![],
        y: 0.0,
        soft_top: false,
    };
    for (i, b) in blocks.iter().enumerate() {
        match b {
            Block::Para(p) => place_para(&mut s, i, p, blocks.get(i + 1), page_h),
            Block::Table(rows) => place_table(&mut s, i, rows, page_h),
        }
    }
    if !s.cur.is_empty() {
        s.new_page(true);
    }
    s.pages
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
        let (mut k, mut used) = (0, 0.0);
        while start + k < seg_end && used + p.heights[start + k] <= avail + 1e-3 {
            used += p.heights[start + k];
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
    for r in 0..rows.len() {
        let h = rows[r].height;
        if s.y + h > page_h + 1e-3 && !(s.cur.is_empty() && r == seg_start) {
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
