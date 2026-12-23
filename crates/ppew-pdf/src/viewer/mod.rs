//! 表示中の文書の状態（モード・ズーム・スクロール）と、描き直しの段取り（PD-M2-3、AC-003）。
//! GPUI の窓を使わないので試験できる。描くのは `Doc::render`（ppew-pdfcore）で、呼ぶのは画面側の裏のスレッド。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{Image, ImageFormat};
use ppew_pdfcore::load::{Limits, OpenError};
use ppew_pdfcore::render::RenderedPage;

use crate::page_view::{Doc, to_bmp};
use crate::render_cache::{Key, RenderCache, Requests, Ticket, low_res_scale};
use crate::view_mode::{self as vm, Layout, ViewMode};

/// 裏で描く1回分の仕事。低解像度（あれば）→本解像度の順に描く。
#[derive(Debug, Clone, Copy)]
pub struct Job {
    pub page: usize,
    pub ticket: Ticket,
    pub full: (Key, f32),
    pub low: Option<(Key, f32)>,
}

pub struct Viewer {
    pub doc: Doc,
    pub mode: ViewMode,
    pub zoom: f32,
    pub scroll: (f32, f32),
    pub current: usize,
    cache: RenderCache,
    reqs: HashMap<usize, Requests>,
    inflight: HashSet<Key>,
    /// 画面に出している画像（ページごと）。
    pub images: HashMap<usize, (Key, Arc<Image>)>,
    max_pixels: u64,
}

fn image_of(p: &RenderedPage) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Bmp, to_bmp(p)))
}

impl Viewer {
    pub fn new(doc: Doc) -> Self {
        Self {
            doc,
            mode: ViewMode::default(),
            zoom: 1.0,
            scroll: (0.0, 0.0),
            current: 0,
            cache: RenderCache::default(),
            reqs: HashMap::new(),
            inflight: HashSet::new(),
            images: HashMap::new(),
            max_pixels: Limits::default().max_image_pixels,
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
        self.clamp(&l, vw, vh);
        if let (false, Some(p)) = (
            self.mode == ViewMode::Single,
            vm::current_page(&l, self.scroll.1, vh),
        ) {
            self.current = p;
        }
        let range = vm::visible(&l, self.scroll.1, vh, vh / 2.0);
        let pages: HashSet<usize> = l.boxes[range].iter().map(|b| b.page).collect();
        self.reqs.retain(|p, _| pages.contains(p));
        self.images.retain(|p, _| pages.contains(p));
        let visible = pages
            .iter()
            .map(|&p| {
                let (w, h) = self.doc.sizes[p];
                let rs = vm::render_scale(self.zoom, dpr, (w, h), self.max_pixels);
                ((w * rs).ceil() as usize + 1) * ((h * rs).ceil() as usize + 1) * 4
            })
            .sum();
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
                    self.images.insert(b.page, (full, image_of(&p)));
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
                e.insert((full, image_of(p)));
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
            });
        }
        (l, jobs)
    }

    /// 描けた結果を受け取る。画面を更新するなら true。古い要求の結果は捨てる。
    pub fn apply(&mut self, job: &Job, key: Key, result: Result<RenderedPage, OpenError>) -> bool {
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
        let Ok(page) = result else {
            return false;
        };
        let image = image_of(&page);
        self.cache.insert(key, page);
        if full {
            self.cache.drop_lower(key);
            self.inflight.remove(&key);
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
        self.scroll = (
            vm::rescale_scroll(self.scroll.0, self.zoom, z),
            vm::rescale_scroll(self.scroll.1, self.zoom, z),
        );
        self.zoom = z;
    }

    pub fn scroll_by(&mut self, dx: f32, dy: f32) {
        self.scroll = (self.scroll.0 + dx, self.scroll.1 + dy);
    }

    pub fn set_mode(&mut self, mode: ViewMode) {
        self.mode = mode;
        self.goto_page(self.current);
    }

    pub fn goto_page(&mut self, page: usize) {
        self.current = page.min(self.page_count().saturating_sub(1));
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
        self.set_zoom(vm::fit_width(self.mode, vw, &self.doc.sizes, self.current));
    }

    pub fn fit_page(&mut self, vw: f32, vh: f32) {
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
