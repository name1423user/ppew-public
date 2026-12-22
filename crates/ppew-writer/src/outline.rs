//! 見出し一覧（見出しスタイルの段落、WR-M2-6c）。GPUI なし。

use ppew_wml::model::{Block, Document};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    /// 1〜9。
    pub level: u8,
    pub text: String,
    /// ページ割りのブロック番号（`Other` を除いた通し番号。`PageView::page_of_block` に渡す）。
    pub block: usize,
}

/// スタイルの名前（`heading 1`・`見出し 1`）か ID（`Heading1`）から見出しの段を読む。
fn level_of(name: &str, id: &str) -> Option<u8> {
    let digit = |s: &str, prefixes: &[&str]| {
        let l = s.trim().to_lowercase();
        prefixes.iter().find_map(|p| {
            let n = l.strip_prefix(p)?.trim();
            n.parse::<u8>().ok().filter(|n| (1..=9).contains(n))
        })
    };
    let p = ["heading", "見出し"];
    digit(name, &p).or_else(|| digit(id, &p))
}

pub fn headings(doc: &Document) -> Vec<Heading> {
    let mut out = vec![];
    let mut block = 0;
    for b in &doc.body {
        match b {
            Block::Other(_) => continue,
            Block::Paragraph(p) => {
                let st = p
                    .style_id
                    .as_deref()
                    .and_then(|id| doc.resolve_style(Some(id)));
                let level = st
                    .as_ref()
                    .and_then(|s| level_of(&s.name, &s.id))
                    .or_else(|| level_of("", p.style_id.as_deref().unwrap_or("")));
                if let Some(level) = level {
                    out.push(Heading {
                        level,
                        text: p.runs.iter().map(|r| r.text.as_str()).collect(),
                        block,
                    });
                }
            }
            Block::Table(_) => {}
        }
        block += 1;
    }
    out
}

/// キャレットのある（ページ割りの番号）段落か、それより前の最後の見出しの番号。
pub fn current(headings: &[Heading], caret_block: usize) -> Option<usize> {
    headings.iter().rposition(|h| h.block <= caret_block)
}

/// 本文の番号 → ページ割りのブロック番号（`Other` を除いた通し番号。`PageView::page_of_block` に渡す）。
pub fn page_block(doc: &Document, body: usize) -> usize {
    doc.body[..body.min(doc.body.len())]
        .iter()
        .filter(|b| !matches!(b, Block::Other(_)))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_wml::model::{Paragraph, Run};

    fn para(style: Option<&str>, text: &str) -> Block {
        Block::Paragraph(Paragraph {
            style_id: style.map(Into::into),
            runs: vec![Run {
                text: text.into(),
                ..Default::default()
            }],
            ..Default::default()
        })
    }

    #[test]
    fn picks_heading_styles_with_block_numbers() {
        let mut doc = Document::new_blank();
        doc.body = vec![
            para(None, "本文"),
            para(Some("Heading1"), "第1章"),
            Block::Other(Default::default()),
            para(Some("Heading2"), "節"),
        ];
        let h = headings(&doc);
        assert_eq!(h.len(), 2);
        assert_eq!(
            (h[0].level, h[0].text.as_str(), h[0].block),
            (1, "第1章", 1)
        );
        // Other は番号に数えない。
        assert_eq!((h[1].level, h[1].block), (2, 2));
        assert_eq!(page_block(&doc, 3), 2);
        // キャレットより前の最後の見出し（見出しの段落の中も含む）。
        let at = |b| current(&h, page_block(&doc, b));
        assert_eq!((at(0), at(1), at(3)), (None, Some(0), Some(1)));
        assert_eq!(level_of("見出し 3", ""), Some(3));
        assert_eq!(level_of("Normal", "Normal"), None);
    }
}
