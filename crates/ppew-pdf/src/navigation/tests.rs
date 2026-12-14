use super::*;
use ppew_pdfcore::load::Limit;

fn item(title: &str, depth: usize, page: Option<usize>) -> OutlineItem {
    OutlineItem {
        title: title.into(),
        depth,
        page,
    }
}

#[test]
fn navigation_outline_rows_indent_title_and_page() {
    let rows = outline_rows(
        &[
            item("第1章", 0, Some(0)),
            item("  ", 1, Some(2)),
            item("深い", 20, Some(9)),
            item("外", 0, Some(10)),
            item("先なし", 0, None),
        ],
        10,
    );
    assert_eq!(rows[0].indent, 0.0);
    assert_eq!(rows[1].title, UNTITLED);
    assert_eq!(rows[1].indent, INDENT_PX);
    assert_eq!(rows[2].indent, MAX_INDENT_LEVELS as f32 * INDENT_PX);
    assert_eq!(rows[2].page, Some(9));
    assert_eq!(rows[3].page, None); // 最後のページ(9)の次は文書の外
    assert_eq!(rows[4].page, None);
}

#[test]
fn navigation_outline_state_messages() {
    assert_eq!(OutlineState::Loading.notice(), Some("読み込んでいます…"));
    let none = OutlineState::from_result(Ok(vec![]), 3);
    assert_eq!(none.notice(), Some(NO_OUTLINE_TEXT));
    let some = OutlineState::from_result(Ok(vec![item("a", 0, Some(0))]), 3);
    assert_eq!(some.notice(), None);
    let bad = OutlineState::from_result(Err(OpenError::Invalid), 3);
    assert_eq!(bad.notice(), Some(OUTLINE_INVALID_TEXT));
    let big = OutlineState::from_result(Err(OpenError::TooLarge(Limit::OutlineItems)), 3);
    assert_eq!(big.notice(), Some(OUTLINE_TOO_LARGE_TEXT));
}

#[test]
fn navigation_parse_page_input_rounds_and_rejects() {
    assert_eq!(parse_page_input("1", 10), Some(0));
    assert_eq!(parse_page_input("10", 10), Some(9));
    assert_eq!(parse_page_input("11", 10), Some(9));
    assert_eq!(parse_page_input("0", 10), Some(0));
    assert_eq!(parse_page_input(" ３ ", 10), Some(2));
    assert_eq!(parse_page_input("99999999999999999999999", 10), Some(9));
    assert_eq!(parse_page_input("", 10), None);
    assert_eq!(parse_page_input("-1", 10), None);
    assert_eq!(parse_page_input("2a", 10), None);
    assert_eq!(parse_page_input("1", 0), None);
}
