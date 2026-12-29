//! 目次の挿入と更新の入口（WR-M4-4b、SPEC:124）。GPUI なし。
//! ページ番号は配置済みのページ割り（`PageView::page_of_block`）から引く表を、呼ぶ側が作って渡す。

use ppew_wml::edit::{EditError, Editor};
use std::ops::Range;

/// 目次に入れる見出しの深さ（見出し 1〜3）。
pub const MAX_LEVEL: u32 = 3;

/// 本文のブロックの位置 → ページ番号（1 始まり、不明は 1）。
pub fn page_lookup(pages: &[u32]) -> impl Fn(usize) -> u32 + '_ {
    move |b| pages.get(b).copied().unwrap_or(1)
}

/// `at`（本文のブロックの位置）の前に目次を入れる。作った段落数を返す。
pub fn insert(ed: &mut Editor, at: usize, pages: &[u32]) -> Result<usize, EditError> {
    ed.insert_toc(at, MAX_LEVEL, &page_lookup(pages))
}

/// 既にある目次を作り直す。返すのは `Editor::update_toc` と同じ。
pub fn update(ed: &mut Editor, pages: &[u32]) -> Result<Option<(Range<usize>, usize)>, EditError> {
    ed.update_toc(MAX_LEVEL, &page_lookup(pages))
}

#[cfg(test)]
#[allow(clippy::module_inception)]
mod toc_ui {
    use super::*;
    use ppew_wml::model::{Block, Document, Paragraph, Run, Style};

    fn doc() -> Document {
        let h = |t: &str| {
            Block::Paragraph(Paragraph {
                style_id: Some("Heading1".into()),
                runs: vec![Run {
                    text: t.into(),
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            })
        };
        Document {
            styles: vec![Style {
                id: "Heading1".into(),
                name: "heading 1".into(),
                is_paragraph: true,
                ..Default::default()
            }],
            body: vec![h("はじめに"), h("おわりに")],
            ..Default::default()
        }
    }

    fn texts(e: &Editor) -> Vec<String> {
        e.document()
            .body
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(p.runs.iter().map(|r| r.text.as_str()).collect()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn insert_then_update_uses_page_numbers() {
        let mut e = Editor::new(doc());
        assert_eq!(update(&mut e, &[]), Ok(None));
        assert_eq!(insert(&mut e, 0, &[1, 1, 2, 3]), Ok(2));
        assert_eq!(e.document().body.len(), 4);
        assert!(texts(&e)[0].contains("はじめに"));
        // 見出しは 2 つ後ろへずれたので、ページ表もそれに合わせる。
        assert_eq!(update(&mut e, &[1, 1, 2, 7]), Ok(Some((0..2, 2))));
        assert!(texts(&e)[1].ends_with('7'));
        assert!(e.undo());
    }

    #[test]
    fn out_of_range_is_error() {
        let mut e = Editor::new(doc());
        assert!(insert(&mut e, 99, &[]).is_err());
    }
}
