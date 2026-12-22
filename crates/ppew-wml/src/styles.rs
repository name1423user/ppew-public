//! スタイルを当てる・スタイルの定義を変える（WR-M3-4a、SPEC:116）。
//!
//! 段落は `style_id` で参照するだけなので、定義を変えれば `Document::resolve_style` を通して
//! 参照する段落すべてに反映される（段落ごとの書き換えは要らない）。

use crate::edit::{Edit, EditError, Editor, Step};
use crate::model::{Block, ParaProps, Paragraph, Style};

impl Editor {
    /// `from`〜`to` のブロック（含む）の段落にスタイルを当てる。`None` は既定に戻す。
    /// 表など段落でないブロックは飛ばす。一度の元に戻すで全部戻る。
    pub fn apply_style(
        &mut self,
        from: usize,
        to: usize,
        style_id: Option<&str>,
    ) -> Result<(), EditError> {
        if let Some(id) = style_id
            && !self
                .document()
                .styles
                .iter()
                .any(|s| s.id == id && s.is_paragraph)
        {
            return Err(EditError::NoSuchStyle);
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

    /// スタイルの定義を `style` で置き換える（`style.id` が同じもの。1歩で元に戻せる）。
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
        self.replace_styled(0, 0, vec![], styles)
    }

    /// 本文の `at` からの `remove` 個の差し替えと、スタイルの定義の置き換えを1歩で行う。
    pub fn replace_styled(
        &mut self,
        at: usize,
        remove: usize,
        with: Vec<Block>,
        styles: Vec<Style>,
    ) -> Result<(), EditError> {
        self.run(Step::Styled(at, remove, with, styles))
    }

    /// `block` の段落の書式から新しい段落スタイルを作り、その段落に当てる。
    /// 今のスタイルを継承元にする。作った ID を返す。
    pub fn create_style(&mut self, block: usize, name: &str) -> Result<String, EditError> {
        let p = self.paragraph(block)?;
        let doc = self.document();
        let name = name.trim();
        let lower = name.to_lowercase();
        if name.is_empty()
            || name.chars().count() > 253
            || name
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
            || doc.styles.iter().any(|s| s.name.to_lowercase() == lower)
        {
            return Err(EditError::StyleName);
        }
        let id = (1..)
            .map(|n| format!("PpewStyle{n}"))
            .find(|id| !doc.styles.iter().any(|s| s.id.eq_ignore_ascii_case(id)))
            .ok_or(EditError::StyleName)?;
        let style = from_paragraph(
            &p,
            Style {
                id: id.clone(),
                name: name.to_string(),
                based_on: doc.resolve_style(p.style_id.as_deref()).map(|s| s.id),
                is_paragraph: true,
                ..Default::default()
            },
        );
        let mut styles = doc.styles.clone();
        let p = adopt(p, &style);
        styles.push(style);
        self.replace_styled(block, 1, vec![Block::Paragraph(p)], styles)?;
        Ok(id)
    }

    /// `block` の段落の書式で、その段落のスタイルの定義を更新する（同じスタイルの段落すべてに効く）。
    pub fn update_style_from_paragraph(&mut self, block: usize) -> Result<(), EditError> {
        let p = self.paragraph(block)?;
        let doc = self.document();
        let id = doc
            .resolve_style(p.style_id.as_deref())
            .ok_or(EditError::NoSuchStyle)?
            .id;
        let mut styles = doc.styles.clone();
        let slot = styles
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or(EditError::NoSuchStyle)?;
        *slot = from_paragraph(&p, slot.clone());
        let p = adopt(p, slot);
        self.replace_styled(block, 1, vec![Block::Paragraph(p)], styles)
    }

    fn paragraph(&self, block: usize) -> Result<Paragraph, EditError> {
        match self.document().body.get(block) {
            Some(Block::Paragraph(p)) => Ok(p.clone()),
            Some(_) => Err(EditError::NotParagraph),
            None => Err(EditError::OutOfRange),
        }
    }
}

/// `style` に段落の書式と最初の文字の太字・斜体・大きさを写す（指定の無い項目は `style` のまま）。
/// shortcut: `Style` が持たないフォント・色・下線は写らない（段落の直接指定として残る）。
fn from_paragraph(p: &Paragraph, mut style: Style) -> Style {
    style.para = p.props.or(&style.para);
    if let Some(r) = p.runs.iter().find(|r| !r.text.is_empty()) {
        if r.bold {
            style.bold = Some(true);
        }
        if r.italic {
            style.italic = Some(true);
        }
        style.size = r.size.or(style.size);
    }
    style
}

/// 段落を `style` に合わせ、スタイルに移した直接指定を外す。
/// shortcut: 太字・斜体はランに残す（画面の配置がまだスタイルの太字・斜体を見ないため）。
fn adopt(mut p: Paragraph, style: &Style) -> Paragraph {
    p.style_id = Some(style.id.clone());
    p.props = ParaProps::default();
    for r in &mut p.runs {
        if r.size == style.size {
            r.size = None;
        }
    }
    p
}
