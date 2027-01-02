//! 検索の画面の決まり（PD-M2-4c、AC-004）。ウィンドウなしでテストできる純粋な部分。
//! 検索そのものは ppew-pdfcore の `search::search`（裏のスレッドで動かす）。ここは状態・移動・強調の計算だけ。

use std::ops::Range;

use ppew_pdfcore::load::{Limit, OpenError};
use ppew_pdfcore::search::{MAX_QUERY_CHARS, SearchHit};
use ppew_ui::line_input::LineInput;

mod view;

pub const TOO_MANY_TEXT: &str = "当たりが多すぎます。語を絞ってください";
pub const TOO_LONG_TEXT: &str = "検索語が長すぎます";
pub const FAILED_TEXT: &str = "検索できませんでした";
pub const NO_HIT_TEXT: &str = "見つかりません";
/// 当たりの一覧に一度に出す行数の上限。
pub const LIST_ROWS: usize = 60;
/// 当たりへ移動するとき、その行の上に残す余白（px）。
pub const HIT_MARGIN: f32 = 80.0;
/// 1ページに描く強調の数の上限。
pub const MAX_HIGHLIGHTS_PER_PAGE: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Idle,
    Searching,
    Done,
    TooMany,
    TooLong,
    Failed,
}

#[derive(Default)]
pub struct SearchState {
    /// 紙の上の検索の箱を出しているか。
    pub open: bool,
    pub input: LineInput,
    pub case_sensitive: bool,
    pub hits: Vec<SearchHit>,
    pub current: Option<usize>,
    pub status: Status,
    /// 検索の世代。古い結果は捨てる。
    generation: u64,
    /// 最後に検索した語と区別の設定。
    searched: Option<(String, bool)>,
    /// 当たりの一覧の送り位置と、最後に見せた当たり。
    pub list: gpui::ScrollHandle,
    pub listed: std::cell::Cell<Option<usize>>,
}

impl SearchState {
    /// 文書が変わったので結果を捨てる（入力欄は残す。走っている検索の結果も捨てる）。
    pub fn invalidate(&mut self) {
        self.generation += 1;
        self.hits.clear();
        self.current = None;
        self.listed.set(None);
        self.searched = None;
        self.status = Status::Idle;
    }

    /// いまの語・設定で、結果を出し直す必要があるか。
    pub fn needs_search(&self) -> bool {
        self.status != Status::Done
            || self.searched.as_ref() != Some(&(self.input.committed(), self.case_sensitive))
    }

    /// 検索を始める。裏へ渡す（世代・語・区別）を返す。空・長すぎる語は始めない。
    pub fn begin(&mut self) -> Option<(u64, String, bool)> {
        self.generation += 1;
        self.hits.clear();
        self.current = None;
        let q = self.input.committed();
        self.searched = Some((q.clone(), self.case_sensitive));
        if q.is_empty() {
            self.status = Status::Idle;
            return None;
        }
        if q.chars().count() > MAX_QUERY_CHARS {
            self.status = Status::TooLong;
            return None;
        }
        self.status = Status::Searching;
        Some((self.generation, q, self.case_sensitive))
    }

    /// 結果を受け取る。古い世代なら捨てて false。`from_page` は現在のページ（最初の当たりを選ぶ）。
    pub fn finish(
        &mut self,
        generation: u64,
        result: Result<Vec<SearchHit>, OpenError>,
        from_page: usize,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        match result {
            Ok(h) => {
                self.current = first_from_page(&h, from_page);
                self.hits = h;
                self.status = Status::Done;
            }
            Err(OpenError::TooLarge(Limit::SearchHits)) => self.status = Status::TooMany,
            Err(_) => self.status = Status::Failed,
        }
        true
    }

    /// 次／前の当たりへ。動いたら true。
    pub fn step(&mut self, forward: bool) -> bool {
        self.current = next_index(self.current, self.hits.len(), forward);
        self.current.is_some()
    }

    pub fn current_hit(&self) -> Option<&SearchHit> {
        self.hits.get(self.current?)
    }

    /// 一覧の上に出す1行（件数・状態）。
    pub fn message(&self) -> String {
        match self.status {
            Status::Idle => String::new(),
            Status::Searching => "検索しています…".into(),
            Status::TooMany => TOO_MANY_TEXT.into(),
            Status::TooLong => TOO_LONG_TEXT.into(),
            Status::Failed => FAILED_TEXT.into(),
            Status::Done if self.hits.is_empty() => NO_HIT_TEXT.into(),
            Status::Done => format!(
                "{} / {} 件",
                self.current.map_or(0, |c| c + 1),
                self.hits.len()
            ),
        }
    }
}

/// 一覧の1行に出す抜き出し（前・当たった語・後ろ）。`start`・`end` は文字単位。
pub fn snippet(line: &str, start: usize, end: usize) -> (String, String, String) {
    const BEFORE: usize = 8;
    const AFTER: usize = 14;
    let c: Vec<char> = line.chars().collect();
    let start = start.min(c.len());
    let end = end.clamp(start, c.len());
    let from = start.saturating_sub(BEFORE);
    let lead = if from > 0 { "…" } else { "" };
    (
        lead.chars().chain(c[from..start].iter().copied()).collect(),
        c[start..end].iter().collect(),
        c[end..(end + AFTER).min(c.len())].iter().collect(),
    )
}

/// 当たり番号の循環移動。当たりが無ければ None。選んでいなければ、次は最初・前は最後。
pub fn next_index(cur: Option<usize>, len: usize, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match (cur, forward) {
        (None, true) => 0,
        (None, false) => len - 1,
        (Some(c), true) => (c.min(len - 1) + 1) % len,
        (Some(c), false) => (c.min(len - 1) + len - 1) % len,
    })
}

/// `page`（0 始まり）以降で最初の当たり。無ければ（末尾を過ぎていたら）最初の当たり。
pub fn first_from_page(hits: &[SearchHit], page: usize) -> Option<usize> {
    if hits.is_empty() {
        return None;
    }
    Some(hits.iter().position(|h| h.page >= page).unwrap_or(0))
}

/// 当たり（ページ順）のうち `page` のものの範囲。
pub fn page_range(hits: &[SearchHit], page: usize) -> Range<usize> {
    let a = hits.partition_point(|h| h.page < page);
    let b = hits.partition_point(|h| h.page <= page);
    a..b
}

/// 強調の矩形（ページの左上からの px）。`scale` は 1pt あたりの px（ページの枠の幅 / ページの幅 pt）。
pub fn highlight_rect(hit: &SearchHit, scale: f32) -> (f32, f32, f32, f32) {
    let (x0, y0) = (hit.x0 as f32 * scale, hit.y0 as f32 * scale);
    let w = ((hit.x1 - hit.x0) as f32 * scale).max(1.0);
    let h = ((hit.y1 - hit.y0) as f32 * scale).max(1.0);
    (x0, y0, w, h)
}

/// 当たりのあるページの先頭から、当たりの行まで下げる量（px）。
pub fn hit_scroll_offset(hit: &SearchHit, zoom: f32) -> f32 {
    (hit.y0 as f32 * zoom - HIT_MARGIN).max(0.0)
}

/// 長い一覧から、選んでいる行を含む `max` 行の範囲を取る。
pub fn list_window(len: usize, cur: Option<usize>, max: usize) -> Range<usize> {
    let end = len.min(cur.map_or(0, |c| c + 1).max(max));
    end.saturating_sub(max)..end
}

#[cfg(test)]
mod tests;
