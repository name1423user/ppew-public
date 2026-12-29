//! 全文検索（PD-M2-4a、AC-004）。文字の取り出しは [`page_text_blocks_with_invisible`] を使う（OCR の見えない文字も探す）。
//!
//! 座標は text_edit と同じ（左上原点・下向き・pt）。当たりの横幅は字ごとの位置（`TextLine::cells`）から出す。
//! 限界（shortcut）: 字の位置が無い行は行の幅を文字数で等分し、行をまたぐ語は探さない。大文字小文字は1文字ずつの
//! 小文字化で畳む（全角と半角の同一視はしない）。

use hayro::hayro_syntax::Pdf;

use crate::load::{Limit, Limits, OpenError};
use crate::text_edit::{TextLine, page_text_blocks_with_invisible};

/// 検索語の最大文字数。
pub const MAX_QUERY_CHARS: usize = 1000;
/// 同時に解釈するページ数の上限（解釈の作業メモリがこの数だけ重なる）。
const MAX_WORKERS: usize = 8;
const PAGES_PER_WORKER: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOptions {
    /// true なら大文字小文字を区別する。
    pub case_sensitive: bool,
    /// 当たりの数の上限（ちょうどは通し、超えたら `TooLarge(SearchHits)`）。
    pub max_hits: usize,
    /// 調べる文字の合計の上限（超えたら `TooLarge(SearchHits)`）。
    pub max_total_chars: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            max_hits: 10_000,
            max_total_chars: 20_000_000,
        }
    }
}

/// 当たり1つ。`page` は 0 始まり。矩形は当たった部分（左上原点・下向き、pt）。
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub page: usize,
    pub line: String,
    /// `line` の中の文字単位の位置 [start, end)。
    pub start: usize,
    pub end: usize,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

fn fold(c: char, cs: bool) -> char {
    if cs {
        c
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

/// 全ページを上から順に探す。当たりはページ順・ページ内は上から下・左から右。
pub fn search(
    pdf: &Pdf,
    query: &str,
    opts: &SearchOptions,
    limits: &Limits,
) -> Result<Vec<SearchHit>, OpenError> {
    let q: Vec<char> = query
        .chars()
        .map(|c| fold(c, opts.case_sensitive))
        .collect();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    if q.len() > MAX_QUERY_CHARS {
        return Err(OpenError::Invalid);
    }
    let pages: Vec<usize> = (0..pdf.pages().len()).collect();
    let workers = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(MAX_WORKERS);
    let mut hits = Vec::new();
    let mut total = 0usize;
    // ページの解釈が所要のほぼ全部なので並列にする。組ごとに待ってページ順に足すので、結果と
    // エラーは順に調べたときと同じで、上限を超えたあとに読み進むのは1組ぶんまで。
    for batch in pages.chunks(workers * PAGES_PER_WORKER) {
        let run = |part: &[usize]| -> Vec<_> {
            part.iter()
                .map(|&p| search_page(pdf, p, &q, opts, limits))
                .collect()
        };
        let found = std::thread::scope(|s| {
            let started: Vec<_> = batch
                .chunks(PAGES_PER_WORKER)
                .map(|part| {
                    let handle = std::thread::Builder::new().spawn_scoped(s, move || run(part));
                    (part, handle)
                })
                .collect();
            let mut found = Vec::with_capacity(batch.len());
            for (part, handle) in started {
                match handle {
                    Ok(h) => {
                        found.extend(h.join().unwrap_or_else(|_| vec![Err(OpenError::Invalid)]))
                    }
                    // スレッドを作れなければここで調べる。
                    Err(_) => found.extend(run(part)),
                }
            }
            found
        });
        for page in found {
            let (chars, mut page_hits) = page?;
            total += chars;
            if total > opts.max_total_chars || hits.len() + page_hits.len() > opts.max_hits {
                return Err(OpenError::TooLarge(Limit::SearchHits));
            }
            hits.append(&mut page_hits);
        }
    }
    Ok(hits)
}

/// 1ページぶんの（調べた文字数, 当たり）。1ページだけで上限を超えたらそこで打ち切る。
fn search_page(
    pdf: &Pdf,
    page: usize,
    q: &[char],
    opts: &SearchOptions,
    limits: &Limits,
) -> Result<(usize, Vec<SearchHit>), OpenError> {
    let mut hits = Vec::new();
    let mut total = 0usize;
    for block in page_text_blocks_with_invisible(pdf, page, limits)? {
        for line in &block.lines {
            let chars: Vec<char> = line.text.chars().collect();
            total += chars.len();
            if total > opts.max_total_chars {
                return Err(OpenError::TooLarge(Limit::SearchHits));
            }
            let folded: Vec<char> = chars
                .iter()
                .map(|c| fold(*c, opts.case_sensitive))
                .collect();
            let mut i = 0;
            while i + q.len() <= folded.len() {
                if folded[i..i + q.len()] == q[..] {
                    if hits.len() >= opts.max_hits {
                        return Err(OpenError::TooLarge(Limit::SearchHits));
                    }
                    hits.push(hit(page, line, &chars, i, q.len()));
                    i += q.len();
                } else {
                    i += 1;
                }
            }
        }
    }
    Ok((total, hits))
}

pub(crate) fn hit(
    page: usize,
    l: &TextLine,
    chars: &[char],
    start: usize,
    len: usize,
) -> SearchHit {
    let (x0, x1) = if l.cells.len() == chars.len() {
        (l.cells[start].0, l.cells[start + len - 1].1)
    } else {
        let w = (l.x1 - l.x0) / chars.len() as f64;
        (l.x0 + w * start as f64, l.x0 + w * (start + len) as f64)
    };
    let [x0, y0, x1, y1] = l.display_rect([
        x0,
        l.baseline - 0.8 * l.font_size,
        x1,
        l.baseline + 0.2 * l.font_size,
    ]);
    SearchHit {
        page,
        line: l.text.clone(),
        start,
        end: start + len,
        x0,
        y0,
        x1,
        y1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// 原点 10・幅 7（4文字で 1.75 ずつ）・基線 100・文字の大きさ 10 の行で、矩形を値で固定する。
    #[test]
    fn hit_rect_values() {
        let l = TextLine {
            turn: 0,
            text: "abcd".into(),
            x0: 10.0,
            x1: 17.0,
            baseline: 100.0,
            font_size: 10.0,
            cells: Vec::new(),
        };
        let chars: Vec<char> = l.text.chars().collect();
        let h = hit(2, &l, &chars, 1, 2);
        assert_eq!((h.page, h.start, h.end), (2, 1, 3));
        assert!(close(h.x0, 11.75) && close(h.x1, 15.25), "{h:?}");
        assert!(close(h.y0, 92.0) && close(h.y1, 102.0), "{h:?}");
        let first = hit(0, &l, &chars, 0, 1);
        assert!(close(first.x0, 10.0) && close(first.x1, 11.75));
        let last = hit(0, &l, &chars, 3, 1);
        assert!(close(last.x0, 15.25) && close(last.x1, 17.0));
    }

    #[test]
    fn hit_uses_char_positions() {
        let l = TextLine {
            turn: 0,
            text: "あab".into(),
            x0: 0.0,
            x1: 20.0,
            baseline: 100.0,
            font_size: 10.0,
            cells: vec![(0.0, 10.0), (10.0, 15.0), (15.0, 20.0)],
        };
        let chars: Vec<char> = l.text.chars().collect();
        let h = hit(0, &l, &chars, 1, 1);
        assert!(close(h.x0, 10.0) && close(h.x1, 15.0), "{h:?}");
    }
}
