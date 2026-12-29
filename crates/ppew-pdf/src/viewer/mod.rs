//! 表示中の文書の状態（モード・ズーム・スクロール）と、描き直しの段取り（PD-M2-3、AC-003）。
//! GPUI の窓を使わないので試験できる。描くのは `Doc::render`（ppew-pdfcore）で、呼ぶのは画面側の裏のスレッド。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use gpui::Image;
use ppew_pdfcore::load::{Limits, OpenError};

use crate::page_view::Doc;
use crate::render_cache::{
    FAST_SCROLL_PX_PER_SEC, Key, MAX_CACHE_BYTES, RenderCache, Requests, SCROLL_SETTLE, Ticket,
    low_res_scale,
};
use crate::view_mode::{self as vm, Layout, ViewMode};

/// 裏で描く1回分の仕事。低解像度（あれば）→本解像度の順に描く。
#[derive(Debug, Clone, Copy)]
pub struct Job {
    pub page: usize,
    pub ticket: Ticket,
    pub full: (Key, f32),
    pub low: Option<(Key, f32)>,
    /// 先読み。キャッシュに入れるだけで画面の画像には足さない（出すのは `plan`）。
    pub ahead: bool,
}

pub struct Viewer {
    pub doc: Doc,
    pub mode: ViewMode,
    pub zoom: f32,
    pub scroll: (f32, f32),
    /// 横の位置を真ん中に保つ（自分で横に動かすまで。行はどれも中央に揃うので、ページが真ん中に来る）。
    centered: bool,
    /// 直前の `plan` の窓の幅。
    view_w: f32,
    pub current: usize,
    cache: RenderCache,
    reqs: HashMap<usize, Requests>,
    inflight: HashSet<Key>,
    /// 画面に出している画像（ページごと）。
    pub images: HashMap<usize, (Key, Arc<Image>)>,
    max_pixels: u64,
    /// 直前のホイールの時刻と、本解像度を待つ期限（速いスクロールの間だけ）。
    last_wheel: Option<Instant>,
    settle_at: Option<Instant>,
}

impl Viewer {
    pub fn new(doc: Doc) -> Self {
        Self {
            doc,
            mode: ViewMode::default(),
            zoom: 1.0,
            scroll: (0.0, 0.0),
            centered: true,
            view_w: 0.0,
            current: 0,
            cache: RenderCache::default(),
            reqs: HashMap::new(),
            inflight: HashSet::new(),
            images: HashMap::new(),
            max_pixels: Limits::default().max_image_pixels,
            last_wheel: None,
            settle_at: None,
        }
    }

    /// 保存の後、同じ並びのページの文書に替える。新しい画像が描けるまで古い画像を出しておく。
    pub fn replace_doc(&mut self, doc: Doc) {
        self.doc = doc;
        self.cache = RenderCache::default();
        self.reqs.clear();
        self.inflight.clear();
    }

    pub fn layout(&self) -> Layout {
        vm::layout(self.mode, &self.doc.sizes, self.zoom, self.current)
    }

    /// 持っている画像の画素バイト数（計測のテスト用）。
    #[cfg(test)]
    pub fn cached_bytes(&self) -> usize {
        self.cache.total_bytes()
    }

    pub fn page_count(&self) -> usize {
        self.doc.sizes.len()
    }

    fn clamp(&mut self, l: &Layout, vw: f32, vh: f32) {
        self.scroll = (
            vm::clamp_scroll(self.scroll.0, l.width, vw),
            vm::clamp_scroll(self.scroll.1, l.height, vh),
        );
    }

    /// 窓の大きさに合わせて、見えるページと描く仕事を決める。
    pub fn plan(&mut self, vw: f32, vh: f32, dpr: f32) -> (Layout, Vec<Job>) {
        let l = self.layout();
        self.view_w = vw;
        if self.centered {
            self.scroll.0 = (l.width - vw) / 2.0;
        }
        self.clamp(&l, vw, vh);
        if let (false, Some(p)) = (
            self.mode == ViewMode::Single,
            vm::current_page(&l, self.scroll.1, vh),
        ) {
            self.current = p;
        }
        let range = vm::visible(&l, self.scroll.1, vh, vh / 2.0);
        let pages: HashSet<usize> = l.boxes[range].iter().map(|b| b.page).collect();
        let near = self.neighbors(&pages);
        let keep = |p: &usize| pages.contains(p) || near.contains(p);
        self.reqs.retain(|p, _| keep(p));
        self.images.retain(|p, _| pages.contains(p));
        let visible = pages.iter().map(|&p| self.image_bytes(p, dpr)).sum();
        self.cache.fit(visible);
        let mut jobs = Vec::new();
        for b in &l.boxes {
            if !pages.contains(&b.page) {
                continue;
            }
            let rs = vm::render_scale(self.zoom, dpr, self.doc.sizes[b.page], self.max_pixels);
            let full = Key::new(b.page, rs);
            if let Some(p) = self.cache.get(full) {
                if self.images.get(&b.page).is_none_or(|(k, _)| *k != full) {
                    self.images.insert(b.page, (full, p));
                }
                continue;
            }
            let ticket = self.reqs.entry(b.page).or_default().show(full);
            if self.inflight.contains(&full) {
                continue;
            }
            let held = self.cache.placeholder(full);
            if let (Some(p), std::collections::hash_map::Entry::Vacant(e)) =
                (&held, self.images.entry(b.page))
            {
                e.insert((full, Arc::clone(p)));
            }
            let low = held.is_none().then(|| {
                let s = low_res_scale(rs);
                (Key::new(b.page, s), s)
            });
            self.inflight.insert(full);
            jobs.push(Job {
                page: b.page,
                ticket,
                full: (full, rs),
                low,
                ahead: false,
            });
        }
        (l, jobs)
    }

    /// 倍率 `dpr` の画面で出すときの画像のおおよそのバイト数。
    fn image_bytes(&self, page: usize, dpr: f32) -> usize {
        let (w, h) = self.doc.sizes[page];
        let rs = vm::render_scale(self.zoom, dpr, (w, h), self.max_pixels);
        ((w * rs).ceil() as usize + 1) * ((h * rs).ceil() as usize + 1) * 4
    }

    /// 出しているページの次と前（先読みするページ。次が先）。
    fn neighbors(&self, pages: &HashSet<usize>) -> Vec<usize> {
        let (Some(&first), Some(&last)) = (pages.iter().min(), pages.iter().max()) else {
            return Vec::new();
        };
        let next = Some(last + 1).filter(|p| *p < self.page_count());
        next.into_iter().chain(first.checked_sub(1)).collect()
    }

    /// 出しているページが描き終わっていれば、次と前のページを先に描いておく（ページ送りで待たせない）。
    /// [`Self::plan`] が仕事を返さなかったときに呼ぶ。
    pub fn prefetch(&mut self, vh: f32, dpr: f32) -> Vec<Job> {
        let l = self.layout();
        let range = vm::visible(&l, self.scroll.1, vh, vh / 2.0);
        let pages: HashSet<usize> = l.boxes[range].iter().map(|b| b.page).collect();
        let full_key = |v: &Self, p: usize| {
            let rs = vm::render_scale(v.zoom, dpr, v.doc.sizes[p], v.max_pixels);
            (Key::new(p, rs), rs)
        };
        let mut bytes = 0;
        for &p in &pages {
            if self.cache.get(full_key(self, p).0).is_none() {
                return Vec::new();
            }
            bytes += self.image_bytes(p, dpr);
        }
        let mut jobs = Vec::new();
        for p in self.neighbors(&pages) {
            // 出しているページを追い出さない大きさのときだけ（追い出すと描き直しが止まらない）。
            bytes += self.image_bytes(p, dpr);
            if bytes > MAX_CACHE_BYTES {
                break;
            }
            let full = full_key(self, p);
            if self.cache.get(full.0).is_some() || self.inflight.contains(&full.0) {
                continue;
            }
            let ticket = self.reqs.entry(p).or_default().show(full.0);
            self.inflight.insert(full.0);
            jobs.push(Job {
                page: p,
                ticket,
                full,
                low: None,
                ahead: true,
            });
        }
        jobs
    }

    /// ホイールの1回ぶんから速さを測る（`dy` は画面の px）。
    pub fn note_wheel(&mut self, dy: f32, now: Instant) {
        if let Some(prev) = self.last_wheel.replace(now) {
            let dt = now.saturating_duration_since(prev).as_secs_f32();
            // 0.1 秒より空いたら、指を置き直したとみなして速さに数えない。
            if dt < 0.1 && dy.abs() > FAST_SCROLL_PX_PER_SEC * dt {
                // 次の合図が来る前に「止まった」と判定しないように、間隔の 1.5 倍は待つ。
                self.settle_at = Some(now + SCROLL_SETTLE.max(Duration::from_secs_f32(dt * 1.5)));
            }
        }
    }

    /// 速いスクロール中なら、本解像度を描き始めるまでの残り。
    pub fn settle_left(&self, now: Instant) -> Option<Duration> {
        self.settle_at?
            .checked_duration_since(now)
            .filter(|d| !d.is_zero())
    }

    /// 仕事の旗。false になった仕事は描かない。
    pub fn live(&self, job: &Job) -> Arc<AtomicBool> {
        self.reqs
            .get(&job.page)
            .map(Requests::live)
            .unwrap_or_default()
    }

    /// 描かずにやめた仕事の「描いている」印を外す（また見えたら頼み直せるように）。
    pub fn cancelled(&mut self, job: &Job) {
        self.inflight.remove(&job.full.0);
    }

    /// 描けた結果を受け取る。画面を更新するなら true。古い要求の結果は捨てる。
    pub fn apply(&mut self, job: &Job, key: Key, result: Result<Arc<Image>, OpenError>) -> bool {
        let full = key == job.full.0;
        let stale = !self
            .reqs
            .get(&job.page)
            .is_some_and(|r| r.accept(job.ticket));
        if stale {
            // 描き直せるよう、本解像度の「描いている」印を外す（失敗のときは残して繰り返さない）。
            if full {
                self.inflight.remove(&key);
            }
            return false;
        }
        let Ok(image) = result else {
            return false;
        };
        self.cache.insert(key, Arc::clone(&image));
        if full {
            self.cache.drop_lower(key);
            self.inflight.remove(&key);
        }
        if job.ahead {
            // 描いている間に見えるページになっていれば、次の `plan` が画面に出す。
            return true;
        }
        let newer = self
            .images
            .get(&job.page)
            .is_none_or(|(k, _)| k.scale_milli <= key.scale_milli);
        if newer {
            self.images.insert(job.page, (key, image));
        }
        newer
    }

    // ---- 操作 ----

    pub fn set_zoom(&mut self, z: f32) {
        let z = vm::clamp_zoom(z);
        // 横は、窓の真ん中に見えている所を保つ。
        let (old, vw) = (self.layout().width, self.view_w);
        let off = if old > vw {
            self.scroll.0 + (vw - old) / 2.0
        } else {
            0.0
        };
        let ratio = vm::rescale_scroll(1.0, self.zoom, z);
        self.scroll.1 = vm::rescale_scroll(self.scroll.1, self.zoom, z);
        self.zoom = z;
        self.scroll.0 = (self.layout().width - vw) / 2.0 + off * ratio;
    }

    pub fn scroll_by(&mut self, dx: f32, dy: f32) {
        if dx != 0.0 && self.layout().width > self.view_w {
            self.centered = false;
        }
        self.scroll = (self.scroll.0 + dx, self.scroll.1 + dy);
    }

    pub fn set_mode(&mut self, mode: ViewMode) {
        self.mode = mode;
        self.goto_page(self.current);
    }

    pub fn goto_page(&mut self, page: usize) {
        self.current = page.min(self.page_count().saturating_sub(1));
        self.centered = true;
        self.scroll.0 = 0.0;
        self.scroll.1 = match self.mode {
            ViewMode::Single => 0.0,
            _ => self
                .layout()
                .boxes
                .iter()
                .find(|b| b.page == self.current)
                .map_or(0.0, |b| b.y - vm::GAP),
        };
    }

    /// 検索の当たりの位置へ（ページの先頭から、行の少し上まで）。
    pub fn goto_hit(&mut self, hit: &ppew_pdfcore::search::SearchHit) {
        self.goto_page(hit.page);
        self.scroll.1 += crate::search_ui::hit_scroll_offset(hit, self.zoom);
        // 窓より広いページは、行の書き出し（左端）を見せる。
        if self.layout().width > self.view_w {
            self.centered = false;
        }
    }

    /// 前後のページへ（単ページは1ページ、見開きは1行ぶん）。
    pub fn step_page(&mut self, forward: bool) {
        let n = self.page_count();
        let by = if self.mode == ViewMode::Spread && self.current > 0 {
            2
        } else {
            1
        };
        let to = if forward {
            (self.current + by).min(n.saturating_sub(1))
        } else {
            self.current.saturating_sub(by)
        };
        self.goto_page(to);
    }

    pub fn fit_width(&mut self, vw: f32) {
        self.centered = true;
        self.set_zoom(vm::fit_width(self.mode, vw, &self.doc.sizes, self.current));
    }

    pub fn fit_page(&mut self, vw: f32, vh: f32) {
        self.centered = true;
        self.set_zoom(vm::fit_page(
            self.mode,
            vw,
            vh,
            &self.doc.sizes,
            self.current,
        ));
    }
}

#[cfg(test)]
mod tests;
