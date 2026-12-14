use super::*;

const A4: (f32, f32) = (600.0, 800.0);

#[test]
fn zoom_bounds_exact_and_one_outside() {
    assert_eq!(clamp_zoom(0.1), 0.1);
    assert_eq!(clamp_zoom(0.09), 0.1);
    assert_eq!(clamp_zoom(0.0), 0.1);
    assert_eq!(clamp_zoom(8.0), 8.0);
    assert_eq!(clamp_zoom(8.01), 8.0);
    assert_eq!(clamp_zoom(f32::NAN), 1.0);
    assert_eq!(clamp_zoom(1.234), 1.23);
}

#[test]
fn zoom_steps_move_and_stop_at_ends() {
    assert_eq!(zoom_in(1.0), 1.25);
    assert_eq!(zoom_out(1.0), 0.8);
    assert_eq!(zoom_in(8.0), 8.0);
    assert_eq!(zoom_in(7.0), 8.0);
    assert_eq!(zoom_out(0.1), 0.1);
    assert_eq!(zoom_out(0.11), 0.1);
    // 丸めで止まらない: 10% から必ず動く。
    assert!(zoom_in(0.1) > 0.1);
    let mut z = 0.1;
    for _ in 0..40 {
        z = zoom_in(z);
    }
    assert_eq!(z, 8.0);
}

#[test]
fn wheel_zoom_direction_and_limits() {
    assert!(wheel_zoom(1.0, 10.0) > 1.0);
    assert!(wheel_zoom(1.0, -10.0) < 1.0);
    assert_eq!(wheel_zoom(1.0, 0.0), 1.0);
    assert_eq!(wheel_zoom(7.9, 1000.0), 8.0);
    assert_eq!(wheel_zoom(0.11, -1000.0), 0.1);
}

#[test]
fn rows_per_mode() {
    assert_eq!(rows(ViewMode::Single, 5, 3), vec![vec![3]]);
    assert_eq!(rows(ViewMode::Single, 5, 9), vec![vec![4]]);
    assert!(rows(ViewMode::Single, 0, 0).is_empty());
    assert_eq!(
        rows(ViewMode::Continuous, 3, 0),
        vec![vec![0], vec![1], vec![2]]
    );
    assert_eq!(
        rows(ViewMode::Spread, 4, 0),
        vec![vec![0], vec![1, 2], vec![3]]
    );
    assert_eq!(
        rows(ViewMode::Spread, 5, 0),
        vec![vec![0], vec![1, 2], vec![3, 4]]
    );
    assert_eq!(rows(ViewMode::Spread, 1, 0), vec![vec![0]]);
    assert!(rows(ViewMode::Spread, 0, 0).is_empty());
}

#[test]
fn layout_continuous_stacks_and_centers() {
    let l = layout(ViewMode::Continuous, &[A4, (300.0, 400.0)], 1.0, 0);
    assert_eq!(l.width, 600.0 + 2.0 * GAP);
    assert_eq!(
        l.boxes[0],
        PageBox {
            page: 0,
            x: GAP,
            y: GAP,
            w: 600.0,
            h: 800.0
        }
    );
    assert_eq!(l.boxes[1].x, GAP + 150.0);
    assert_eq!(l.boxes[1].y, GAP + 800.0 + GAP);
    assert_eq!(l.height, GAP + 800.0 + GAP + 400.0 + GAP);
}

#[test]
fn layout_single_shows_only_current() {
    let l = layout(ViewMode::Single, &[A4, A4, A4], 2.0, 1);
    assert_eq!(l.boxes.len(), 1);
    assert_eq!(l.boxes[0].page, 1);
    assert_eq!(l.boxes[0].w, 1200.0);
}

#[test]
fn layout_spread_pairs_side_by_side() {
    let l = layout(ViewMode::Spread, &[A4, A4, (600.0, 600.0)], 1.0, 0);
    assert_eq!(l.boxes.len(), 3);
    assert_eq!(l.boxes[1].y, l.boxes[2].y - 100.0); // 低いほうは行の中央
    assert_eq!(l.boxes[2].x, l.boxes[1].x + 600.0 + GAP);
    assert_eq!(l.width, 1200.0 + GAP + 2.0 * GAP);
    assert_eq!(l.boxes[0].x, (l.width - 600.0) / 2.0);
}

#[test]
fn visible_range_edges() {
    let l = layout(ViewMode::Continuous, &[A4; 5], 1.0, 0);
    // ページ0は y=12..812、ページ1は 824..1624。
    assert_eq!(visible(&l, 0.0, 800.0, 0.0), 0..1);
    assert_eq!(visible(&l, 0.0, 825.0, 0.0), 0..2); // 824 を1つ超えると次が入る
    assert_eq!(visible(&l, 0.0, 824.0, 0.0), 0..1); // ちょうど境目は入らない
    assert_eq!(visible(&l, 812.0, 12.0, 0.0), 0..0); // ページ間の隙間だけ
    assert_eq!(visible(&l, 0.0, 800.0, 100.0), 0..2); // 先読み
    assert_eq!(visible(&l, 1e6, 800.0, 0.0), 0..0);
}

#[test]
fn current_page_is_most_visible() {
    let l = layout(ViewMode::Continuous, &[A4; 3], 1.0, 0);
    assert_eq!(current_page(&l, 0.0, 600.0), Some(0));
    assert_eq!(current_page(&l, 600.0, 600.0), Some(1)); // 212 対 376
    assert_eq!(
        current_page(&layout(ViewMode::Continuous, &[], 1.0, 0), 0.0, 100.0),
        None
    );
}

#[test]
fn scroll_clamp_and_rescale() {
    assert_eq!(clamp_scroll(-5.0, 1000.0, 400.0), 0.0);
    assert_eq!(clamp_scroll(600.0, 1000.0, 400.0), 600.0);
    assert_eq!(clamp_scroll(601.0, 1000.0, 400.0), 600.0);
    assert_eq!(clamp_scroll(50.0, 300.0, 400.0), 0.0);
    assert_eq!(clamp_scroll(f32::NAN, 1000.0, 400.0), 0.0);
    assert_eq!(rescale_scroll(100.0, 1.0, 2.0), 200.0);
}

#[test]
fn fit_width_and_page() {
    // 幅 624 → (624-24)/600 = 1.0
    assert_eq!(fit_width(ViewMode::Continuous, 624.0, &[A4], 0), 1.0);
    assert_eq!(
        fit_width(ViewMode::Continuous, 1224.0, &[A4, (300.0, 100.0)], 1),
        2.0
    );
    // 見開きは2ページ分と間を引く: (1236-36)/1200 = 1.0
    assert_eq!(fit_width(ViewMode::Spread, 1236.0, &[A4, A4, A4], 1), 1.0);
    // 単ページは現在のページに合わせる。
    assert_eq!(
        fit_width(ViewMode::Single, 324.0, &[A4, (300.0, 400.0)], 1),
        1.0
    );
    // 高さのほうが厳しい: (424-24)/800 = 0.5
    assert_eq!(fit_page(ViewMode::Continuous, 2000.0, 424.0, &[A4], 0), 0.5);
    // 幅のほうが厳しい。
    assert_eq!(fit_page(ViewMode::Continuous, 324.0, 5000.0, &[A4], 0), 0.5);
    // 上限・下限と空。
    assert_eq!(fit_width(ViewMode::Continuous, 100000.0, &[A4], 0), 8.0);
    assert_eq!(fit_width(ViewMode::Continuous, 1.0, &[A4], 0), 0.1);
    assert_eq!(fit_width(ViewMode::Continuous, 600.0, &[], 0), 1.0);
    assert_eq!(fit_page(ViewMode::Continuous, 600.0, 600.0, &[], 0), 1.0);
}

#[test]
fn render_scale_caps_pixels() {
    assert_eq!(render_scale(1.0, 2.0, (600.0, 800.0), 24_000_000), 2.0);
    let s = render_scale(8.0, 2.0, (600.0, 800.0), 24_000_000);
    assert!(s < 16.0);
    assert!(f64::from(600.0 * s) * f64::from(800.0 * s) <= 24_000_000.0);
    // 画面の拡大率は 1〜4 に収める。
    assert_eq!(render_scale(1.0, 0.0, (10.0, 10.0), 24_000_000), 1.0);
}
