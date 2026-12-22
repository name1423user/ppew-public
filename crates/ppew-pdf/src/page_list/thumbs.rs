//! サムネイルの段取り。見えているページだけを裏で描き、画素は `RenderCache` に持つ。
//! GPUI の窓を使わないので試験できる（描くのは呼ぶ側の裏のスレッド）。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{Image, ImageFormat};
use ppew_pdfcore::load::OpenError;
use ppew_pdfcore::render::RenderedPage;

use crate::page_view::{RenderFn, to_bmp};
use crate::render_cache::{Key, RenderCache};

/// 整理画面の1枚の枠（pt ではなく画面の px）。左の一覧は同じ画像を縮めて使う。
pub const BOX_W: f32 = 166.0;
pub const BOX_H: f32 = 235.0;
/// 同時に描く数。速く送っても、通り過ぎたページの仕事が溜まらない。
pub const MAX_INFLIGHT: usize = 4;
const CACHE_BYTES: usize = 32 * 1024 * 1024;

/// 縦横比を保って `w`×`h` に収めた大きさ。
pub fn fit(size: (f32, f32), w: f32, h: f32) -> (f32, f32) {
    let k = (w / size.0.max(1.0)).min(h / size.1.max(1.0));
    (size.0 * k, size.1 * k)
}

/// 描く倍率。
pub fn scale(size: (f32, f32), dpr: f32) -> f32 {
    fit(size, BOX_W, BOX_H).0 / size.0.max(1.0) * dpr
}

pub struct Thumbs {
    cache: RenderCache,
    /// ページ → (いまの文書の画像か, 画像)。
    images: HashMap<usize, (bool, Arc<Image>)>,
    inflight: HashSet<Key>,
    failed: HashSet<usize>,
    /// この描画で使ったページ（使わなかった画像は次の描画で捨てる）。
    seen: HashSet<usize>,
    doc: Option<Arc<RenderFn>>,
    /// 使わなくなった画像。GPUI の側にも残るので、画面で手放す。
    gone: Vec<Arc<Image>>,
}

impl Default for Thumbs {
    fn default() -> Self {
        Self {
            cache: RenderCache::new(CACHE_BYTES),
            images: HashMap::new(),
            inflight: HashSet::new(),
            failed: HashSet::new(),
            seen: HashSet::new(),
            doc: None,
            gone: Vec::new(),
        }
    }
}

impl Thumbs {
    fn put(&mut self, page: usize, image: Arc<Image>) {
        if let Some((_, old)) = self.images.insert(page, (true, image)) {
            self.gone.push(old);
        }
    }

    /// 手放す画像（`all` なら持っている物すべて）。
    pub fn take_gone(&mut self, all: bool) -> Vec<Arc<Image>> {
        if all {
            self.gone.extend(self.images.drain().map(|(_, i)| i.1));
        }
        std::mem::take(&mut self.gone)
    }

    /// 描画の始めに呼ぶ。文書が替わったら（注釈の保存など）、古い画像は新しい画像が来るまで出しておく。
    pub fn frame(&mut self, doc: &Arc<RenderFn>) {
        if !self.doc.as_ref().is_some_and(|d| Arc::ptr_eq(d, doc)) {
            self.doc = Some(Arc::clone(doc));
            self.cache = RenderCache::new(CACHE_BYTES);
            self.inflight.clear();
            self.failed.clear();
            self.images.values_mut().for_each(|i| i.0 = false);
        }
        let seen = std::mem::take(&mut self.seen);
        if !seen.is_empty() {
            let gone = &mut self.gone;
            self.images.retain(|p, i| {
                let keep = seen.contains(p);
                if !keep {
                    gone.push(Arc::clone(&i.1));
                }
                keep
            });
        }
    }

    /// 画面に出すページの画像と、描く仕事があればそのキー。
    pub fn request(&mut self, page: usize, scale: f32) -> (Option<Arc<Image>>, Option<Key>) {
        self.seen.insert(page);
        let key = Key::new(page, scale);
        if !self.images.get(&page).is_some_and(|i| i.0)
            && let Some(p) = self.cache.get(key)
        {
            self.put(page, image_of(&p));
        }
        let held = self.images.get(&page);
        let fresh = held.is_some_and(|i| i.0);
        let image = held.map(|i| Arc::clone(&i.1));
        let job = !fresh
            && !self.failed.contains(&page)
            && self.inflight.len() < MAX_INFLIGHT
            && self.inflight.insert(key);
        (image, job.then_some(key))
    }

    /// 描けた結果。`doc` が今の文書でなければ捨てる。
    pub fn done(
        &mut self,
        doc: &Arc<RenderFn>,
        key: Key,
        result: Result<RenderedPage, OpenError>,
    ) -> bool {
        if !self.doc.as_ref().is_some_and(|d| Arc::ptr_eq(d, doc)) {
            return false;
        }
        self.inflight.remove(&key);
        match result {
            Ok(p) => {
                self.put(key.page, image_of(&p));
                self.cache.insert(key, p);
            }
            Err(_) => {
                self.failed.insert(key.page);
            }
        }
        true
    }
}

fn image_of(p: &RenderedPage) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Bmp, to_bmp(p)))
}
