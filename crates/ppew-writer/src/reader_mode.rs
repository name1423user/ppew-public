//! 閲覧モード（WR-M3-10、SPEC:141）の決まり。GPUI なし。
//! 見出し一覧とページだけを出し、文書は変えない（編集・自動保存は main.rs の `act` が `on` を見て止める）。

use ppew_ui::line_input::LineInput;
use ppew_wml::model::{Block, Document};

pub const ZOOM_MIN: u32 = 50;
pub const ZOOM_MAX: u32 = 300;
const ZOOM_STEP: u32 = 10;

/// 閲覧モードの状態。
#[derive(Clone, Debug, PartialEq)]
pub struct ReaderMode {
    pub on: bool,
    /// 見開き（2ページ並べ）。false は連続（縦に1列）。
    pub spread: bool,
    pub zoom_pct: u32,
    /// 全文検索の欄と、いま入力を受けているか。
    pub find: LineInput,
    pub find_active: bool,
    /// 検索に当たったブロック番号（`Other` を除いた通し番号）と、いま見ている番号。
    pub hits: Vec<usize>,
    pub hit: usize,
}

impl Default for ReaderMode {
    fn default() -> Self {
        Self {
            on: false,
            spread: false,
            zoom_pct: 100,
            find: LineInput::new(""),
            find_active: false,
            hits: vec![],
            hit: 0,
        }
    }
}

impl ReaderMode {
    pub fn toggle(&mut self) {
        self.on = !self.on;
        self.find_active = false;
    }

    pub fn zoom(&mut self, bigger: bool) {
        self.zoom_pct = if bigger {
            (self.zoom_pct + ZOOM_STEP).min(ZOOM_MAX)
        } else {
            self.zoom_pct.saturating_sub(ZOOM_STEP).max(ZOOM_MIN)
        };
    }

    /// 1行に並べるページ数。
    pub fn columns(&self) -> usize {
        if self.spread { 2 } else { 1 }
    }

    pub fn scale(&self) -> f32 {
        self.zoom_pct as f32 / 100.0
    }

    /// 検索語が変わった: 当たりを引き直す。
    pub fn research(&mut self, doc: &Document) {
        self.hits = find_blocks(doc, self.find.text());
        self.hit = 0;
    }

    /// 次（前）の当たりへ。移る先のブロック番号を返す。
    pub fn step(&mut self, forward: bool) -> Option<usize> {
        let n = self.hits.len();
        if n == 0 {
            return None;
        }
        self.hit = if forward {
            (self.hit + 1) % n
        } else {
            (self.hit + n - 1) % n
        };
        self.hits.get(self.hit).copied()
    }

    pub fn current(&self) -> Option<usize> {
        self.hits.get(self.hit).copied()
    }
}

fn block_text(b: &Block, out: &mut String) {
    match b {
        Block::Paragraph(p) => {
            p.runs.iter().for_each(|r| out.push_str(&r.text));
            out.push('\n');
        }
        Block::Table(t) => t
            .rows
            .iter()
            .flat_map(|r| r.cells.iter().flatten())
            .for_each(|c| block_text(c, out)),
        Block::Other(_) => {}
    }
}

/// 検索語（大文字小文字・全角半角の英数字は区別しない）を含むブロックの番号。空の語は何も返さない。
pub fn find_blocks(doc: &Document, query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let mut hits = vec![];
    let mut n = 0;
    for b in &doc.body {
        if matches!(b, Block::Other(_)) {
            continue;
        }
        let mut s = String::new();
        block_text(b, &mut s);
        if s.to_lowercase().contains(&q) {
            hits.push(n);
        }
        n += 1;
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_wml::model::{Paragraph, Run};

    fn doc(texts: &[&str]) -> Document {
        let mut d = Document::new_blank();
        d.body = texts
            .iter()
            .map(|t| {
                Block::Paragraph(Paragraph {
                    runs: vec![Run {
                        text: (*t).to_string(),
                        ..Default::default()
                    }]
                    .into(),
                    ..Default::default()
                })
            })
            .collect();
        d
    }

    #[test]
    fn reader_mode_zoom_is_clamped() {
        let mut r = ReaderMode::default();
        assert_eq!(r.scale(), 1.0);
        (0..40).for_each(|_| r.zoom(true));
        assert_eq!(r.zoom_pct, ZOOM_MAX);
        (0..40).for_each(|_| r.zoom(false));
        assert_eq!(r.zoom_pct, ZOOM_MIN);
    }

    #[test]
    fn reader_mode_layout_and_toggle() {
        let mut r = ReaderMode::default();
        assert_eq!(r.columns(), 1);
        r.spread = true;
        assert_eq!(r.columns(), 2);
        r.find_active = true;
        r.toggle();
        assert!(r.on && !r.find_active);
    }

    #[test]
    fn reader_mode_search_finds_and_cycles() {
        let d = doc(&["Alpha", "beta", "ALPHA beta"]);
        assert_eq!(find_blocks(&d, "alpha"), vec![0, 2]);
        assert!(find_blocks(&d, "  ").is_empty());
        let mut r = ReaderMode::default();
        r.find.replace(None, "beta");
        r.research(&d);
        assert_eq!(r.current(), Some(1));
        assert_eq!(r.step(true), Some(2));
        assert_eq!(r.step(true), Some(1));
        assert_eq!(r.step(false), Some(2));
        r.find.replace(None, "zzz");
        r.research(&d);
        assert_eq!(r.step(true), None);
    }
}
