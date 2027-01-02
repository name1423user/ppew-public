use super::*;
use crate::render_cache::image_of;
use ppew_pdfcore::render::RenderedPage;

fn page(w: u32, h: u32) -> RenderedPage {
    RenderedPage {
        width: w,
        height: h,
        rgba: vec![255; (w * h * 4) as usize],
    }
}

fn viewer(n: usize) -> Viewer {
    let render: Arc<crate::page_view::RenderFn> =
        Arc::new(|_, s| Ok(page((40.0 * s) as u32, (20.0 * s) as u32)));
    Viewer::new(Doc {
        bytes: Default::default(),
        sizes: vec![(40.0, 20.0); n],
        geoms: vec![
            ppew_pdfcore::render::PageGeometry {
                origin: [0.0, 0.0],
                width: 40.0,
                height: 20.0,
                rotation: 0,
            };
            n
        ],
        render,
        search: Arc::new(|_, _| Ok(vec![])),
        outline: Arc::new(|| Ok(vec![])),
        actions: Arc::new(|| Ok(vec![])),
        attachments: Arc::new(|| Ok(vec![])),
        extract: Arc::new(|_| Ok(vec![])),
        table: Arc::new(|_, _| Ok(None)),
        text_lines: Arc::new(|_| Ok(vec![])),
        annotations: Vec::new(),
        annots_too_large: false,
        annots_cut: false,
    })
}

#[test]
fn viewer_first_plan_asks_low_then_full_once() {
    let mut v = viewer(3);
    let (_, jobs) = v.plan(200.0, 100.0, 1.0);
    assert!(!jobs.is_empty());
    assert!(jobs.iter().all(|j| j.low.is_some()));
    // 描いている間は同じ仕事を出し直さない。
    let (_, again) = v.plan(200.0, 100.0, 1.0);
    assert!(again.is_empty());
}

#[test]
fn viewer_low_then_full_replaces_and_frees_low() {
    let mut v = viewer(1);
    let (_, jobs) = v.plan(200.0, 100.0, 1.0);
    let j = jobs[0];
    let (lk, ls) = j.low.unwrap();
    assert!(v.apply(&j, lk, (v.doc.render)(0, ls).map(|p| image_of(&p))));
    assert_eq!(v.images[&0].0, lk);
    let before = v.cache.total_bytes();
    assert!(v.apply(
        &j,
        j.full.0,
        (v.doc.render)(0, j.full.1).map(|p| image_of(&p))
    ));
    assert_eq!(v.images[&0].0, j.full.0);
    assert!(v.cache.get(lk).is_none());
    assert!(v.cache.total_bytes() > before);
    // 本解像度が揃えば、次の計画は何も頼まない。
    assert!(v.plan(200.0, 100.0, 1.0).1.is_empty());
}

#[test]
fn viewer_stale_result_is_dropped_after_zoom() {
    let mut v = viewer(1);
    let j = v.plan(200.0, 100.0, 1.0).1[0];
    v.set_zoom(2.0);
    let (_, jobs) = v.plan(200.0, 100.0, 1.0);
    assert_eq!(jobs.len(), 1);
    assert!(!v.apply(
        &j,
        j.full.0,
        (v.doc.render)(0, j.full.1).map(|p| image_of(&p))
    ));
    assert!(v.images.is_empty());
    // 古い仕事の「描いている」印は消え、新しい仕事は有効。
    let n = jobs[0];
    assert!(v.apply(
        &n,
        n.full.0,
        (v.doc.render)(0, n.full.1).map(|p| image_of(&p))
    ));
}

#[test]
fn viewer_failed_render_is_not_retried() {
    let mut v = viewer(1);
    let j = v.plan(200.0, 100.0, 1.0).1[0];
    assert!(!v.apply(&j, j.full.0, Err(OpenError::Invalid)));
    assert!(v.plan(200.0, 100.0, 1.0).1.is_empty());
}

#[test]
fn viewer_modes_and_navigation() {
    let mut v = viewer(5);
    v.set_mode(ViewMode::Single);
    v.step_page(true);
    assert_eq!(v.current, 1);
    v.step_page(false);
    v.step_page(false);
    assert_eq!(v.current, 0);
    v.goto_page(99);
    assert_eq!(v.current, 4);
    v.set_mode(ViewMode::Continuous);
    assert_eq!(v.scroll.1, v.layout().boxes[4].y - vm::GAP);
    v.set_mode(ViewMode::Spread);
    v.goto_page(1);
    v.step_page(true);
    assert_eq!(v.current, 3);
}

#[test]
fn viewer_zoom_keeps_place_and_clamps() {
    let mut v = viewer(5);
    v.scroll = (0.0, 100.0);
    v.set_zoom(2.0);
    assert_eq!(v.scroll.1, 200.0);
    v.set_zoom(100.0);
    assert_eq!(v.zoom, 8.0);
    v.set_zoom(0.0);
    assert_eq!(v.zoom, 0.1);
    let _ = v.plan(200.0, 100.0, 1.0);
    assert!(v.scroll.1 <= v.layout().height);
}

/// 描き終わったら次と前のページを先に描き、ページ送りでは何も頼まない。
#[test]
fn viewer_prefetches_next_and_previous_page() {
    let mut v = viewer(4);
    v.set_mode(ViewMode::Single);
    v.goto_page(1);
    let run = |v: &mut Viewer, jobs: Vec<Job>| {
        for j in jobs {
            let image = (v.doc.render)(j.page, j.full.1).map(|p| image_of(&p));
            v.apply(&j, j.full.0, image);
        }
    };
    let (_, jobs) = v.plan(200.0, 100.0, 1.0);
    // 出しているページがまだ描けていないうちは先読みしない。
    assert!(v.prefetch(100.0, 1.0).is_empty());
    run(&mut v, jobs);
    let ahead = v.prefetch(100.0, 1.0);
    assert_eq!(ahead.iter().map(|j| j.page).collect::<Vec<_>>(), [2, 0]);
    assert!(v.prefetch(100.0, 1.0).is_empty());
    // 描いている間に計画し直しても、結果は捨てない。
    assert!(v.plan(200.0, 100.0, 1.0).1.is_empty());
    run(&mut v, ahead);
    // 先読みした分は画面の画像にはまだ足さない。
    assert!(!v.images.contains_key(&2));
    v.step_page(true);
    assert!(v.plan(200.0, 100.0, 1.0).1.is_empty());
    assert!(v.images.contains_key(&2));
}

/// 通り過ぎたページの旗は降りる。速いホイールの間だけ、本解像度を待つ。
#[test]
fn viewer_fast_scroll_cancels_and_waits() {
    let mut v = viewer(20);
    let (_, jobs) = v.plan(200.0, 100.0, 1.0);
    let first = v.live(&jobs[0]);
    assert!(first.load(std::sync::atomic::Ordering::Relaxed));
    v.goto_page(10);
    v.plan(200.0, 100.0, 1.0);
    assert!(!first.load(std::sync::atomic::Ordering::Relaxed));
    let t = std::time::Instant::now();
    v.note_wheel(500.0, t);
    assert_eq!(v.settle_left(t), None);
    // ゆっくり（16ms で 10px）は待たない。
    let t1 = t + Duration::from_millis(16);
    v.note_wheel(10.0, t1);
    assert_eq!(v.settle_left(t1), None);
    // 8ms 間隔: 合図の 1.5 倍（12ms）待つ。
    let t2 = t1 + Duration::from_millis(8);
    v.note_wheel(-500.0, t2);
    assert!(v.settle_left(t2 + Duration::from_millis(11)).is_some());
    assert_eq!(v.settle_left(t2 + Duration::from_millis(13)), None);
    // 4ms 間隔なら 10ms。
    let t3 = t2 + Duration::from_millis(4);
    v.note_wheel(-500.0, t3);
    assert_eq!(v.settle_left(t3), Some(SCROLL_SETTLE));
}

/// 大きさの違うページ・見開きの1ページ目は、開いた時も拡大した時も窓の真ん中に出る。
#[test]
fn viewer_keeps_pages_centered() {
    let middle = |v: &Viewer, page: usize, vw: f32| {
        let l = v.layout();
        let b = l.boxes.iter().find(|b| b.page == page).unwrap();
        let off = ((vw - l.width) / 2.0).max(0.0) - v.scroll.0;
        off + b.x + b.w / 2.0 - vw / 2.0
    };
    let mut v = viewer(2);
    v.doc.sizes[1] = (400.0, 200.0);
    v.plan(100.0, 100.0, 1.0);
    assert!(middle(&v, 0, 100.0).abs() < 1.0);
    let mut v = viewer(3);
    v.set_mode(ViewMode::Spread);
    v.plan(100.0, 100.0, 1.0);
    for _ in 0..5 {
        v.set_zoom(vm::zoom_in(v.zoom));
        v.plan(100.0, 100.0, 1.0);
        assert!(middle(&v, 0, 100.0).abs() < 1.0);
    }
    v.fit_width(100.0);
    v.plan(100.0, 100.0, 1.0);
    assert!(middle(&v, 0, 100.0).abs() < 1.0);
    // 自分で横に動かした後は、そこを保つ。
    v.set_zoom(8.0);
    v.plan(100.0, 100.0, 1.0);
    let x = v.scroll.0;
    v.scroll_by(30.0, 0.0);
    v.plan(100.0, 100.0, 1.0);
    assert_eq!(v.scroll.0, x + 30.0);
}
