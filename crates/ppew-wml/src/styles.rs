//! スタイルを当てる・スタイルの定義を変える（WR-M3-4a、SPEC:116）。
//!
//! 段落は `style_id` で参照するだけなので、定義を変えれば `Document::resolve_style` を通して
//! 参照する段落すべてに反映される（段落ごとの書き換えは要らない）。

use crate::edit::{Edit, EditError, Editor};
use crate::model::{Block, Style};

impl Editor {
    /// `from`〜`to` のブロック（含む）の段落にスタイルを当てる。`None` は既定に戻す。
    /// 表など段落でないブロックは飛ばす。一度の元に戻すで全部戻る。
    pub fn apply_style(
        &mut self,
        from: usize,
        to: usize,
        style_id: Option<&str>,
    ) -> Result<(), EditError> {
        if let Some(id) = style_id {
            if !self
                .document()
                .styles
                .iter()
                .any(|s| s.id == id && s.is_paragraph)
            {
                return Err(EditError::NoSuchStyle);
            }
        }
        let body = &self.document().body;
        if from > to || to >= body.len() {
            return Err(EditError::OutOfRange);
        }
        let with = body[from..=to]
            .iter()
            .map(|b| match b {
                Block::Paragraph(p) => {
                    let mut p = p.clone();
                    p.style_id = style_id.map(str::to_string);
                    Block::Paragraph(p)
                }
                other => other.clone(),
            })
            .collect();
        self.apply(Edit::Replace {
            at: from,
            remove: to - from + 1,
            with,
        })
    }

    /// スタイルの定義を `style` で置き換える（`style.id` が同じもの。履歴の対象外）。
    pub fn update_style(&mut self, style: Style) -> Result<(), EditError> {
        let mut styles = self.document().styles.clone();
        let s = styles
            .iter_mut()
            .find(|s| s.id == style.id)
            .ok_or(EditError::NoSuchStyle)?;
        *s = Style {
            source: s.source.clone(),
            ..style
        };
        self.set_styles(styles);
        Ok(())
    }
}
