//! 計測の土台（WR-M5-3a）。開く〜1ページ目の描画命令までの時間を測る。bin は writer-ui 側（`writer-bench-open`）。
use std::time::{Duration, Instant};

use crate::docx::{LoadError, load_docx_bytes};
use crate::page_display::{layout_body_view, page_display, paginate_body};
use crate::revisions::RevisionView;

/// 1回分の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenSample {
    /// 開く〜1ページ目の描画命令まで。
    pub elapsed: Duration,
    pub pages: usize,
}

/// .docx のバイト列を読み、本文を配置してページに割り、1ページ目の描画命令を作るまでを測る。
pub fn open_to_first_page(bytes: Vec<u8>) -> Result<OpenSample, LoadError> {
    let t = Instant::now();
    let doc = load_docx_bytes(bytes)?;
    let body = layout_body_view(&doc, false, RevisionView::Final);
    let laid = paginate_body(&body);
    if let Some(p) = laid.first() {
        std::hint::black_box(page_display(&body, p));
    }
    Ok(OpenSample {
        elapsed: t.elapsed(),
        pages: laid.len(),
    })
}

/// 中央値（偶数個なら上側）。空は `None`。
pub fn median(mut v: Vec<Duration>) -> Option<Duration> {
    v.sort();
    v.get(v.len() / 2).copied()
}

/// `n` 回開いて中央値を返す（毎回バイト列を読み直す）。
pub fn median_open(bytes: &[u8], n: usize) -> Result<Option<OpenSample>, LoadError> {
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        v.push(open_to_first_page(bytes.to_vec())?);
    }
    v.sort_by_key(|s| s.elapsed);
    Ok(v.get(v.len() / 2).copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_picks_middle() {
        let ms = |n| Duration::from_millis(n);
        assert_eq!(median(vec![ms(5), ms(1), ms(3)]), Some(ms(3)));
        assert_eq!(median(vec![]), None);
    }

    #[test]
    fn rejects_garbage() {
        assert!(open_to_first_page(b"nope".to_vec()).is_err());
    }
}
