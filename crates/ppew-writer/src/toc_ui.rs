//! 目次の挿入と更新の入口（WR-M4-4b、SPEC:124）。GPUI なし。
//! ページ番号は配置済みのページ割り（`PageView::page_of_block`）から引く表を、呼ぶ側が作って渡す。

use crate::outline;
use crate::page_view::PageView;
use ppew_wml::edit::{EditError, Editor};
use ppew_wml::model::Document;
use ppew_wml::revisions::RevisionView;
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

/// 本文のブロックの位置 → ページ番号（1 始まり）。
fn page_table(doc: &Document, view: RevisionView) -> Vec<u32> {
    let laid = PageView::new(doc, view);
    (0..doc.body.len())
        .map(|b| {
            laid.page_of_block(outline::page_block(doc, b))
                .map_or(1, |p| u32::try_from(p + 1).unwrap_or(u32::MAX))
        })
        .collect()
}

/// `insert` を、目次が入った後のページ番号で（目次の分だけ見出しが後ろへずれる）。
pub fn insert_settled(ed: &mut Editor, at: usize, view: RevisionView) -> Result<usize, EditError> {
    let mut trial = ed.snapshot();
    let n = insert(&mut trial, at, &[])?;
    let after = page_table(trial.document(), view);
    let pages: Vec<u32> = (0..ed.document().body.len())
        .map(|b| if b < at { b } else { b + n })
        .map(|b| page_lookup(&after)(b))
        .collect();
    insert(ed, at, &pages)
}

/// `update` を、作り直した後のページ番号で。
pub fn update_settled(
    ed: &mut Editor,
    view: RevisionView,
) -> Result<Option<(Range<usize>, usize)>, EditError> {
    let mut trial = ed.snapshot();
    let Some((old, n)) = update(&mut trial, &[])? else {
        return Ok(None);
    };
    let after = page_table(trial.document(), view);
    let pages: Vec<u32> = (0..ed.document().body.len())
        .map(|b| if b < old.end { b } else { b - old.len() + n })
        .map(|b| page_lookup(&after)(b))
        .collect();
    update(ed, &pages)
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

    #[test]
    fn page_numbers_match_the_real_pages_with_pictures() {
        use ppew_wml::model::NewImage;
        let picture = || {
            Block::Paragraph(Paragraph {
                runs: vec![Run {
                    new_image: Some(NewImage {
                        id: 1,
                        ext: "png".into(),
                        cx: 1_270_000,
                        cy: 3_810_000,
                        ..Default::default()
                    }),
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            })
        };
        let mut d = doc();
        let head = d.body[0].clone();
        d.body = (0..30).flat_map(|_| [head.clone(), picture()]).collect();
        let mut e = Editor::new(d);
        let view = RevisionView::AllMarkup;
        let check = |e: &Editor| {
            let pages = page_table(e.document(), view);
            let n = e.document().body.len() - 60;
            let got: Vec<String> = texts(e)[..n]
                .iter()
                .map(|t| t.rsplit('\t').next().unwrap_or_default().into())
                .collect();
            let want: Vec<String> = (n..n + 60)
                .step_by(2)
                .map(|b| pages[b].to_string())
                .collect();
            assert_eq!(got, want);
            assert!(pages[n + 58] > 5);
        };
        assert_eq!(insert_settled(&mut e, 0, view), Ok(30));
        check(&e);
        assert!(matches!(update_settled(&mut e, view), Ok(Some(_))));
        check(&e);
    }
}
