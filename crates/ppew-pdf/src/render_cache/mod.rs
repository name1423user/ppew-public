//! ページ画像のキャッシュと描き直しの要求の管理（PD-M2-2、AC-003・AC-028）。
//! ウィンドウなしでテストできる純粋な形。描画そのものは ppew-pdfcore の render が行う。
//! 持つのは画面に渡す形（BMP の `Image`）。変換は [`image_of`] を裏のスレッドで呼ぶ。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{Image, ImageFormat};
use ppew_pdfcore::render::RenderedPage;

use crate::page_view::to_bmp;

/// 描けた画素を画面の画像にする。重いので、UI スレッドで呼ばない。
pub fn image_of(p: &RenderedPage) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Bmp, to_bmp(p)))
}

/// キャッシュ全体の画像バイト数の上限（64MB）。AC-028（全体 500MB 以下）のため。128MB だと M1 の
/// 実際の窓で 100ページを順に表示したとき最大 527〜591MB だった。見えているページが上限を超える
/// 倍率では、見えている分まで広げる（`fit`。追い出すと描き直しが止まらなくなる）。
pub const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;
// ---- 速いスクロールの調整値（るりあが触って決めた値。2026-12-25） ----
/// 先に出す低解像度の倍率の割合（本解像度の 1/4）。
pub const LOW_RES_DIVISOR: f32 = 4.0;
/// これより速いスクロール（画面の px/秒）の間は、低解像度だけを描く。
pub const FAST_SCROLL_PX_PER_SEC: f32 = 5000.0;
/// 速いスクロールが止まってから、本解像度を描き始めるまでの時間（合図の間隔のほうが長ければ、その 1.5 倍）。
pub const SCROLL_SETTLE: Duration = Duration::from_millis(10);

/// キー。倍率は 1/1000 単位に丸めて比べる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub page: usize,
    pub scale_milli: u32,
}

impl Key {
    pub fn new(page: usize, scale: f32) -> Self {
        Self {
            page,
            scale_milli: (scale.max(0.0) * 1000.0).round() as u32,
        }
    }
}

/// 先に出す低解像度の倍率。
pub fn low_res_scale(scale: f32) -> f32 {
    (scale / LOW_RES_DIVISOR).max(0.01)
}

struct Entry {
    key: Key,
    page: Arc<Image>,
    bytes: usize,
    tick: u64,
}

/// 合計サイズに上限のある LRU キャッシュ。
pub struct RenderCache {
    entries: Vec<Entry>,
    total: usize,
    limit: usize,
    tick: u64,
}

impl Default for RenderCache {
    fn default() -> Self {
        Self::new(MAX_CACHE_BYTES)
    }
}

impl RenderCache {
    pub fn new(limit: usize) -> Self {
        Self {
            entries: Vec::new(),
            total: 0,
            limit,
            tick: 0,
        }
    }

    #[cfg(test)]
    pub fn total_bytes(&self) -> usize {
        self.total
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)] // len と対
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 上限を、ふだんの値と `visible`（見えているページの本解像度の合計）の大きいほうにする。
    pub fn fit(&mut self, visible: usize) {
        // 仮の低解像度（1/16）も同時に持てる余り。
        self.limit = MAX_CACHE_BYTES.max(visible + visible / 8);
    }

    fn touch(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    /// 完全に一致する画像。使ったものは新しい扱いになる。
    pub fn get(&mut self, key: Key) -> Option<Arc<Image>> {
        let t = self.touch();
        let e = self.entries.iter_mut().find(|e| e.key == key)?;
        e.tick = t;
        Some(Arc::clone(&e.page))
    }

    /// 本解像度が無いときの仮の画像: 同じページで倍率が最も近い（小さいほうを優先）もの。
    pub fn placeholder(&mut self, key: Key) -> Option<Arc<Image>> {
        if let Some(p) = self.get(key) {
            return Some(p);
        }
        let best = self
            .entries
            .iter()
            .filter(|e| e.key.page == key.page)
            .min_by_key(|e| {
                (
                    e.key.scale_milli.abs_diff(key.scale_milli),
                    e.key.scale_milli,
                )
            })?
            .key;
        self.get(best)
    }

    /// 入れる。上限を超えるなら古い順に追い出す。1枚で上限を超えるものは入れない（false）。
    /// 同じキーは置き換える（低解像度→本解像度は別キーなので共存し、古い順で消える）。
    pub fn insert(&mut self, key: Key, page: Arc<Image>) -> bool {
        let bytes = page.bytes.len();
        if let Some(i) = self.entries.iter().position(|e| e.key == key) {
            self.total -= self.entries.swap_remove(i).bytes;
        }
        if bytes > self.limit {
            return false;
        }
        while self.total + bytes > self.limit {
            let Some(i) = self
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| e.tick)
                .map(|(i, _)| i)
            else {
                break;
            };
            self.total -= self.entries.swap_remove(i).bytes;
        }
        let tick = self.touch();
        self.total += bytes;
        self.entries.push(Entry {
            key,
            page,
            bytes,
            tick,
        });
        true
    }

    /// 本解像度が入ったので、同じページの低い倍率の画像を捨てる。
    pub fn drop_lower(&mut self, key: Key) {
        let mut freed = 0;
        self.entries.retain(|e| {
            let drop = e.key.page == key.page && e.key.scale_milli < key.scale_milli;
            if drop {
                freed += e.bytes;
            }
            !drop
        });
        self.total -= freed;
    }
}

/// 描き直しの要求の世代。ページ・倍率が変わったら古い要求の結果を捨てる。
#[derive(Debug, Default)]
pub struct Requests {
    current: Option<Key>,
    generation: u64,
    /// いまの要求がまだ要るか。裏の描画は、始める前にこれを見て、通り過ぎたページを描かない。
    live: Arc<AtomicBool>,
}

impl Drop for Requests {
    fn drop(&mut self) {
        self.live.store(false, Ordering::Relaxed);
    }
}

/// 要求の札。結果を受け取るとき `Requests::accept` に渡す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    pub key: Key,
    generation: u64,
}

impl Requests {
    /// 表示するページ・倍率を決める。変わったときだけ世代が進み、古い札は無効になる。
    pub fn show(&mut self, key: Key) -> Ticket {
        if self.current != Some(key) {
            self.current = Some(key);
            self.generation += 1;
            self.live.store(false, Ordering::Relaxed);
            self.live = Arc::new(AtomicBool::new(true));
        }
        Ticket {
            key,
            generation: self.generation,
        }
    }

    /// いまの要求の旗。表示が変わるか、要求ごと捨てると false になる。
    pub fn live(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.live)
    }

    /// 札がいまの表示のものか（低解像度の札も、同じ表示の間は有効）。
    pub fn accept(&self, t: Ticket) -> bool {
        t.generation == self.generation
    }
}

#[cfg(test)]
mod tests;
