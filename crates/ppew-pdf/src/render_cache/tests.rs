use super::*;

fn img(bytes: usize) -> RenderedPage {
    RenderedPage {
        width: 1,
        height: 1,
        rgba: vec![0; bytes],
    }
}

fn k(page: usize, s: f32) -> Key {
    Key::new(page, s)
}

#[test]
fn render_cache_exact_limit_fits_one_over_evicts() {
    let mut c = RenderCache::new(100);
    assert!(c.insert(k(0, 1.0), img(60)));
    assert!(c.insert(k(1, 1.0), img(40)));
    assert_eq!(c.total_bytes(), 100);
    assert_eq!(c.len(), 2);
    // 1バイト超えると最も古い(page 0)が出る。
    assert!(c.insert(k(2, 1.0), img(1)));
    assert!(c.get(k(0, 1.0)).is_none());
    assert!(c.get(k(1, 1.0)).is_some());
    assert_eq!(c.total_bytes(), 41);
}

#[test]
fn render_cache_single_over_limit_rejected() {
    let mut c = RenderCache::new(100);
    assert!(c.insert(k(0, 1.0), img(100)));
    assert!(!c.insert(k(1, 1.0), img(101)));
    assert_eq!(c.total_bytes(), 100);
    assert!(c.get(k(0, 1.0)).is_some());
}

#[test]
fn render_cache_evicts_least_recently_used() {
    let mut c = RenderCache::new(90);
    c.insert(k(0, 1.0), img(30));
    c.insert(k(1, 1.0), img(30));
    c.insert(k(2, 1.0), img(30));
    c.get(k(0, 1.0)); // 0 を使うと 1 が最古になる
    c.insert(k(3, 1.0), img(30));
    assert!(c.get(k(1, 1.0)).is_none());
    assert!(c.get(k(0, 1.0)).is_some());
    assert!(c.get(k(2, 1.0)).is_some());
}

#[test]
fn render_cache_same_key_replaced_not_double_counted() {
    let mut c = RenderCache::new(100);
    c.insert(k(0, 1.0), img(50));
    c.insert(k(0, 1.0), img(70));
    assert_eq!(c.total_bytes(), 70);
    assert_eq!(c.len(), 1);
}

#[test]
fn render_cache_low_res_placeholder_then_replaced() {
    let mut c = RenderCache::new(1000);
    let full = k(0, 2.0);
    let low = k(0, low_res_scale(2.0));
    assert_eq!(low.scale_milli, 500);
    assert!(c.placeholder(full).is_none());
    c.insert(low, img(10));
    c.insert(k(1, 2.0), img(10)); // 別ページは仮にならない
    assert_eq!(c.placeholder(full).map(|p| p.rgba.len()), Some(10));
    assert!(c.get(full).is_none());
    c.insert(full, img(160));
    c.drop_lower(full);
    assert!(c.get(low).is_none());
    assert_eq!(c.total_bytes(), 170);
    assert_eq!(c.placeholder(full).map(|p| p.rgba.len()), Some(160));
}

#[test]
fn render_cache_stale_requests_discarded() {
    let mut r = Requests::default();
    let low = r.show(k(0, 0.5));
    assert!(r.accept(low));
    let same = r.show(k(0, 0.5));
    assert!(r.accept(low) && r.accept(same)); // 同じ表示なら有効のまま
    let zoomed = r.show(k(0, 2.0));
    assert!(!r.accept(low)); // ズームが変わった
    assert!(r.accept(zoomed));
    let next = r.show(k(1, 2.0));
    assert!(!r.accept(zoomed)); // ページが変わった
    assert!(r.accept(next));
}

#[test]
fn render_cache_fit_keeps_all_visible_pages_over_the_cap() {
    let mut c = RenderCache::default();
    c.fit(MAX_CACHE_BYTES * 2);
    assert!(c.insert(k(0, 1.0), img(MAX_CACHE_BYTES)));
    assert!(c.insert(k(1, 1.0), img(MAX_CACHE_BYTES)));
    assert_eq!(c.len(), 2, "見えている2ページは追い出し合わない");
    // 見えている分が小さくなれば、次に入れるときに元の上限まで戻る。
    c.fit(0);
    assert!(c.insert(k(2, 1.0), img(4)));
    assert!(c.total_bytes() <= MAX_CACHE_BYTES);
}
