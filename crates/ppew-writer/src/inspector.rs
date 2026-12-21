//! 右パネルに出す項目（WR-M3-9a、SPEC:101・131）。GPUI なし。
//! 選んだ物に関係する設定だけを返す（何も無い所に全部並べない）。

use ppew_wml::model::{Block, Document};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Section {
    /// 文字（太字・斜体）。文字を選んでいるときだけ。
    Text,
    /// 段落の書式（行間・間隔・インデント・改ページ）。
    Paragraph,
    /// 当たっているスタイルの選択。
    Style,
    /// 箇条書き・番号（一覧の段落のときは入れ子の深さも）。
    List,
    /// 表（選んだ所に表を含むとき）。
    Table,
    /// 画像（選んだ段落に画像があるとき）。
    Image,
    /// ページ設定・セクション（段落でも表でも無い所＝文書の端など）。
    Page,
}

/// `from`〜`to` は選択にかかる本文のブロック。
pub fn sections(doc: &Document, from: usize, to: usize, has_selection: bool) -> Vec<Section> {
    let blocks = doc
        .body
        .get(from..=to.min(doc.body.len().saturating_sub(1)));
    let blocks = blocks.unwrap_or(&[]);
    let mut out = vec![];
    let has_para = blocks.iter().any(|b| matches!(b, Block::Paragraph(_)));
    if has_para {
        if has_selection {
            out.push(Section::Text);
        }
        out.extend([Section::Paragraph, Section::Style, Section::List]);
    }
    if crate::image_ui::has_image(doc, from, to.min(doc.body.len().saturating_sub(1))) {
        out.push(Section::Image);
    }
    if blocks.iter().any(|b| matches!(b, Block::Table(_))) {
        out.push(Section::Table);
    }
    if out.is_empty() {
        out.push(Section::Page);
    }
    out
}

#[cfg(test)]
#[allow(clippy::module_inception)]
mod inspector {
    use super::*;
    use ppew_wml::model::{Paragraph, Table};

    fn doc() -> Document {
        Document {
            body: vec![
                Block::Paragraph(Paragraph::default()),
                Block::Table(Table::default()),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn paragraph_shows_paragraph_settings_only() {
        let s = sections(&doc(), 0, 0, false);
        assert_eq!(s, [Section::Paragraph, Section::Style, Section::List]);
        assert!(sections(&doc(), 0, 0, true).contains(&Section::Text));
    }

    #[test]
    fn table_and_empty() {
        assert_eq!(sections(&doc(), 1, 1, false), [Section::Table]);
        assert!(sections(&doc(), 0, 1, false).contains(&Section::Table));
        assert_eq!(sections(&Document::default(), 0, 0, false), [Section::Page]);
    }
}
