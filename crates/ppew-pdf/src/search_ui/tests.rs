use super::*;

fn hit(page: usize) -> SearchHit {
    SearchHit {
        page,
        line: "abc".into(),
        start: 0,
        end: 1,
        x0: 10.0,
        y0: 20.0,
        x1: 30.0,
        y1: 32.0,
    }
}

#[test]
fn search_ui_next_index_wraps_and_handles_empty() {
    assert_eq!(next_index(None, 0, true), None);
    assert_eq!(next_index(Some(0), 0, false), None);
    assert_eq!(next_index(None, 3, true), Some(0));
    assert_eq!(next_index(None, 3, false), Some(2));
    assert_eq!(next_index(Some(2), 3, true), Some(0));
    assert_eq!(next_index(Some(0), 3, false), Some(2));
    assert_eq!(next_index(Some(0), 1, true), Some(0));
    assert_eq!(next_index(Some(0), 1, false), Some(0));
    assert_eq!(next_index(Some(9), 3, true), Some(0)); // 範囲外は末尾に寄せる
}

#[test]
fn search_ui_first_from_page_picks_next_then_wraps() {
    assert_eq!(first_from_page(&[], 0), None);
    let h = [hit(1), hit(1), hit(4)];
    assert_eq!(first_from_page(&h, 0), Some(0));
    assert_eq!(first_from_page(&h, 2), Some(2));
    assert_eq!(first_from_page(&h, 4), Some(2));
    assert_eq!(first_from_page(&h, 5), Some(0));
}

#[test]
fn search_ui_page_range_edges() {
    let h = [hit(1), hit(1), hit(4)];
    assert_eq!(page_range(&h, 0), 0..0);
    assert_eq!(page_range(&h, 1), 0..2);
    assert_eq!(page_range(&h, 4), 2..3);
    assert_eq!(page_range(&h, 5), 3..3);
}

#[test]
fn search_ui_highlight_rect_scales_and_never_vanishes() {
    assert_eq!(highlight_rect(&hit(0), 2.0), (20.0, 40.0, 40.0, 24.0));
    let mut z = hit(0);
    z.x1 = z.x0;
    assert_eq!(highlight_rect(&z, 1.0).2, 1.0);
}

#[test]
fn search_ui_hit_scroll_offset_has_margin_and_floor() {
    assert_eq!(hit_scroll_offset(&hit(0), 1.0), 0.0); // 20 - 80 < 0
    let mut h = hit(0);
    h.y0 = 500.0;
    assert_eq!(hit_scroll_offset(&h, 2.0), 920.0);
}

#[test]
fn search_ui_list_window_contains_current() {
    assert_eq!(list_window(0, None, 60), 0..0);
    assert_eq!(list_window(10, Some(3), 60), 0..10);
    assert_eq!(list_window(100, None, 60), 0..60);
    assert_eq!(list_window(100, Some(59), 60), 0..60);
    assert_eq!(list_window(100, Some(60), 60), 1..61);
    assert_eq!(list_window(100, Some(99), 60), 40..100);
}

fn state(q: &str) -> SearchState {
    SearchState {
        input: LineInput::new(q),
        ..Default::default()
    }
}

#[test]
fn search_ui_begin_rejects_empty_and_long() {
    let mut s = state("");
    assert!(s.begin().is_none());
    assert_eq!(s.status, Status::Idle);
    let mut s = state(&"a".repeat(MAX_QUERY_CHARS + 1));
    assert!(s.begin().is_none());
    assert_eq!(s.message(), TOO_LONG_TEXT);
    let mut s = state(&"a".repeat(MAX_QUERY_CHARS));
    assert!(s.begin().is_some());
}

#[test]
fn search_ui_stale_result_is_dropped() {
    let mut s = state("a");
    let (g1, ..) = s.begin().unwrap();
    let (g2, ..) = s.begin().unwrap();
    assert!(!s.finish(g1, Ok(vec![hit(0)]), 0));
    assert_eq!(s.status, Status::Searching);
    assert!(s.finish(g2, Ok(vec![hit(2), hit(5)]), 3));
    assert_eq!(s.current, Some(1));
    assert_eq!(s.message(), "2 / 2 件");
}

#[test]
fn search_ui_zero_hits_and_too_many_messages() {
    let mut s = state("a");
    let (g, ..) = s.begin().unwrap();
    s.finish(g, Ok(vec![]), 0);
    assert_eq!(s.message(), NO_HIT_TEXT);
    assert!(!s.step(true));
    let (g, ..) = s.begin().unwrap();
    s.finish(g, Err(OpenError::TooLarge(Limit::SearchHits)), 0);
    assert_eq!(s.message(), "当たりが多すぎます。語を絞ってください");
    let (g, ..) = s.begin().unwrap();
    s.finish(g, Err(OpenError::Invalid), 0);
    assert_eq!(s.message(), FAILED_TEXT);
}

#[test]
fn search_ui_needs_search_after_change() {
    let mut s = state("a");
    assert!(s.needs_search());
    let (g, ..) = s.begin().unwrap();
    s.finish(g, Ok(vec![hit(0)]), 0);
    assert!(!s.needs_search());
    s.case_sensitive = true;
    assert!(s.needs_search());
}

#[test]
fn search_ui_single_hit_step_stays() {
    let mut s = state("a");
    let (g, ..) = s.begin().unwrap();
    s.finish(g, Ok(vec![hit(0)]), 0);
    assert!(s.step(true));
    assert_eq!(s.current, Some(0));
    assert!(s.step(false));
    assert_eq!(s.current, Some(0));
}

#[test]
fn search_ui_snippet_cuts_around_hit() {
    let line = "あいうえおかきくけこ料金表さしすせそたちつてとなにぬねの";
    let (a, q, b) = snippet(line, 10, 12);
    assert_eq!((a.as_str(), q.as_str()), ("…うえおかきくけこ", "料金"));
    assert_eq!(b.chars().count(), 14);
    assert_eq!(
        snippet("料金", 0, 2),
        (String::new(), "料金".into(), String::new())
    );
    // 範囲が壊れていても落ちない。
    assert_eq!(
        snippet("ab", 9, 1),
        ("ab".into(), String::new(), String::new())
    );
}
