//! 見出し一覧のドラッグで節を動かす決まり（WR-M3-9d、SPEC:132）。GPUI なし。
//! 動かす操作は `ppew_wml` の `Editor::move_section`（1歩で元に戻る）。ここは一覧の見出し → 本文のブロック番号の対応と、落とす先。

use ppew_wml::edit::{EditError, Editor};
use ppew_wml::model::{Block, Document};

use crate::outline::Heading;

/// 見出し一覧の `Heading::block`（`Other` を除く通し番号）→ 本文の番号。
pub fn body_index(doc: &Document, page_block: usize) -> Option<usize> {
    doc.body
        .iter()
        .enumerate()
        .filter(|(_, b)| !matches!(b, Block::Other(_)))
        .nth(page_block)
        .map(|(i, _)| i)
}

/// 見出し `from` を、一覧の見出し `onto` に落としたとき、本文のどこの手前へ動かすか。
/// 前に落とせばその見出しの手前、後ろに落とせばその見出しの節の後ろ。同じ見出し・自分の節の中は `None`。
pub fn drop_target(
    ed: &Editor,
    heads: &[Heading],
    from: usize,
    onto: usize,
) -> Option<(usize, usize)> {
    if from == onto {
        return None;
    }
    let doc = ed.document();
    let src = body_index(doc, heads.get(from)?.block)?;
    let dst = body_index(doc, heads.get(onto)?.block)?;
    let to = if onto < from {
        dst
    } else {
        ed.section_range(dst).ok()?.1
    };
    let (s, e) = ed.section_range(src).ok()?;
    (!(s..=e).contains(&to)).then_some((src, to))
}

/// ドロップを操作にする。動かしたら `true`（動かせない落とし先は何もせず `false`）。
pub fn drop_on(
    ed: &mut Editor,
    heads: &[Heading],
    from: usize,
    onto: usize,
) -> Result<bool, EditError> {
    let Some((src, to)) = drop_target(ed, heads, from, onto) else {
        return Ok(false);
    };
    ed.move_section(src, to)?;
    Ok(true)
}

#[cfg(test)]
#[allow(clippy::module_inception)]
mod outline_drag {
    use super::*;
    use crate::outline::headings;
    use ppew_wml::model::{Paragraph, Run};

    fn para(style: Option<&str>, text: &str) -> Block {
        Block::Paragraph(Paragraph {
            style_id: style.map(Into::into),
            runs: vec![Run {
                text: text.into(),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        })
    }

    /// 本文 / 見出し A / 本文 / Other / 見出し B / 見出し B1(2段) / 本文 / 見出し C
    fn ed() -> Editor {
        let mut d = Document::new_blank();
        d.body = vec![
            para(None, "前"),
            para(Some("Heading1"), "A"),
            para(None, "a"),
            Block::Other(Default::default()),
            para(Some("Heading1"), "B"),
            para(Some("Heading2"), "B1"),
            para(None, "b"),
            para(Some("Heading1"), "C"),
        ];
        Editor::new(d)
    }

    fn order(e: &Editor) -> Vec<String> {
        headings(e.document()).into_iter().map(|h| h.text).collect()
    }

    #[test]
    fn maps_heading_numbers_past_other_blocks() {
        let e = ed();
        let h = headings(e.document());
        assert_eq!(h[1].block, 3); // Other を数えない
        assert_eq!(body_index(e.document(), 3), Some(4));
        assert_eq!(body_index(e.document(), 99), None);
    }

    #[test]
    fn dropping_later_goes_after_the_section_and_earlier_before() {
        let mut e = ed();
        let h = headings(e.document());
        // A を C に落とす → C の節の後ろ（末尾）。
        assert!(drop_on(&mut e, &h, 0, 3).unwrap());
        assert_eq!(order(&e), ["B", "B1", "C", "A"]);
        // 元に戻すと1歩で戻る。
        assert!(e.undo());
        assert_eq!(order(&e), ["A", "B", "B1", "C"]);
        // C を A に落とす → A の手前。
        let h = headings(e.document());
        assert!(drop_on(&mut e, &h, 3, 0).unwrap());
        assert_eq!(order(&e), ["C", "A", "B", "B1"]);
    }

    #[test]
    fn section_travels_with_its_sub_headings() {
        let mut e = ed();
        let h = headings(e.document());
        // B（B1 と本文を含む）を A の手前へ。
        assert!(drop_on(&mut e, &h, 1, 0).unwrap());
        assert_eq!(order(&e), ["B", "B1", "A", "C"]);
    }

    #[test]
    fn useless_drops_do_nothing() {
        let mut e = ed();
        let h = headings(e.document());
        assert!(!drop_on(&mut e, &h, 1, 1).unwrap());
        // B を、すぐ後ろの見出し（B1。自分の節の中）に落とす。
        assert!(!drop_on(&mut e, &h, 1, 2).unwrap());
        // A を B に落とすと、B の節の後ろ（C の手前）になる。
        assert_eq!(drop_target(&e, &h, 0, 1), Some((1, 7)));
        assert!(!drop_on(&mut e, &h, 0, 99).unwrap());
        assert_eq!(order(&e), ["A", "B", "B1", "C"]);
    }
}
