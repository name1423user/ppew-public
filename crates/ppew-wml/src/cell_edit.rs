//! 表のセルの中の編集（UI-2i）。セルの中身を小さな本文とみなして本文と同じ編集を当て、結果を1歩で書き戻す。
//! ここでの `Pos::block` は `TableRow::cells` のセルの中の位置（`tcPr` などの `Block::Other` も数える）。
//!
//! shortcut: セルの中の表は読むだけ（選択が表をまたぐ編集は `NotParagraph` で断る）。入れ子の表を
//! 編集するときは `CellAt` を段の並びにする。

use crate::clipboard::Clip;
use crate::edit::{Edit, EditError, Editor, Pos, RunEffects, Step, char_len};
use crate::model::{Align, Block, Document, Paragraph, Table};
use crate::revisions::next_revision_id;

/// 表のセルの場所。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellAt {
    /// `Document::body` の表の位置。
    pub block: usize,
    pub row: usize,
    /// `TableRow::cells` の添字。
    pub cell: usize,
}

impl CellAt {
    pub fn blocks(self, doc: &Document) -> Option<&Vec<Block>> {
        table(doc, self.block)
            .ok()?
            .rows
            .get(self.row)?
            .cells
            .get(self.cell)
    }
}

pub(crate) fn table(doc: &Document, block: usize) -> Result<&Table, EditError> {
    match doc.body.get(block) {
        Some(Block::Table(t)) => Ok(t),
        Some(_) => Err(EditError::NotTable),
        None => Err(EditError::NoSuchBlock),
    }
}

/// セルの中の最初と最後の位置。段落の無いセル（壊れたファイル）は、編集で末尾に足す段落を指す。
pub fn cell_range(cell: &[Block]) -> (Pos, Pos) {
    let mut paras = cell.iter().enumerate().filter_map(|(i, b)| match b {
        Block::Paragraph(p) => Some((i, char_len(&p.runs))),
        _ => None,
    });
    let first = paras.next().unwrap_or((cell.len(), 0));
    let last = paras.next_back().unwrap_or(first);
    let pos = |block, offset| Pos { block, offset };
    (pos(first.0, 0), pos(last.0, last.1))
}

fn paras_with_images(blocks: &[Block], out: &mut Vec<Block>) {
    for b in blocks {
        match b {
            Block::Paragraph(p) if !p.images.is_empty() => out.push(b.clone()),
            Block::Table(t) => t
                .rows
                .iter()
                .flat_map(|r| &r.cells)
                .for_each(|c| paras_with_images(c, out)),
            _ => {}
        }
    }
}

impl Editor {
    /// セルの中身を本文にした編集器。結合で隠れたセルは断る。
    fn cell_editor(&self, at: CellAt) -> Result<Editor, EditError> {
        let doc = self.document();
        let t = table(doc, at.block)?;
        let cell = at.blocks(doc).ok_or(EditError::OutOfRange)?;
        if t.merge_head(at.row, at.cell) != (at.row, at.cell) {
            return Err(EditError::OutOfRange);
        }
        let mut body = cell.clone();
        if !body.iter().any(|b| matches!(b, Block::Paragraph(_))) {
            body.push(Block::Paragraph(Paragraph::default()));
        }
        let has_images = |b: &Block| matches!(b, Block::Paragraph(p) if !p.images.is_empty());
        let mut origins = vec![];
        if body.iter().any(has_images) {
            paras_with_images(self.original_body(), &mut origins);
        }
        // 節は渡さない（節の元の位置は本文の番号なので、セルの中の番号と取り違える）
        let mut e = Editor::new(Document {
            body,
            styles: doc.styles.clone(),
            images: doc.images.clone(),
            media: doc.media.clone(),
            ..Default::default()
        });
        e.original = origins;
        e.tracking = self.tracking.clone();
        Ok(e)
    }

    fn edit_cell<R>(
        &mut self,
        at: CellAt,
        f: impl FnOnce(&mut Editor) -> Result<R, EditError>,
    ) -> Result<R, EditError> {
        let mut e = self.cell_editor(at)?;
        // 新しい id が要るのは、記録中か分ける印があるときだけ（文書全体を舐めるので、それ以外は数えない）
        let marked = |b: &Block| matches!(b, Block::Paragraph(p) if !p.revisions.is_empty());
        if e.tracking.is_some() || e.document().body.iter().any(marked) {
            e.revision_floor = next_revision_id(self.document());
        }
        let out = f(&mut e)?;
        let now = e.into_document().body;
        if at.blocks(self.document()) != Some(&now) {
            self.run(Step::Cell(at, now))?;
        }
        Ok(out)
    }

    /// セルの中で `Edit` を行う（1歩で戻る）。`Replace` は `tcPr` を消せるので断る。
    pub fn apply_in_cell(&mut self, at: CellAt, edit: Edit) -> Result<(), EditError> {
        if matches!(edit, Edit::Replace { .. }) {
            return Err(EditError::OutOfRange);
        }
        // 入れ子の表は、間にあっても消さない（本文の `DeleteRange` と違う）。
        if let (Edit::DeleteRange { from, to }, Some(b)) = (&edit, at.blocks(self.document()))
            && b.get(from.block..=to.block)
                .is_some_and(|r| r.iter().any(|b| !matches!(b, Block::Paragraph(_))))
        {
            return Err(EditError::NotParagraph);
        }
        self.edit_cell(at, |e| e.apply(edit))
    }

    pub fn copy_in_cell(&self, at: CellAt, from: Pos, to: Pos) -> Result<Clip, EditError> {
        self.cell_editor(at)?.copy(from, to)
    }

    pub fn copy_formats_in_cell(&self, at: CellAt, from: Pos, to: Pos) -> Result<Clip, EditError> {
        self.cell_editor(at)?.copy_formats(from, to)
    }

    pub fn cut_in_cell(&mut self, at: CellAt, from: Pos, to: Pos) -> Result<Clip, EditError> {
        self.edit_cell(at, |e| e.cut(from, to))
    }

    pub fn paste_in_cell(&mut self, at: CellAt, pos: Pos, clip: &Clip) -> Result<(), EditError> {
        self.edit_cell(at, |e| e.paste(pos, clip))
    }

    pub fn paste_text_in_cell(
        &mut self,
        at: CellAt,
        pos: Pos,
        text: &str,
    ) -> Result<(), EditError> {
        self.edit_cell(at, |e| e.paste_text(pos, text))
    }

    pub fn run_effects_in_cell(
        &self,
        at: CellAt,
        from: Pos,
        to: Pos,
    ) -> Result<RunEffects, EditError> {
        self.cell_editor(at)?.run_effects(from, to)
    }

    pub fn align_in_cell(
        &self,
        at: CellAt,
        from: Pos,
        to: Pos,
    ) -> Result<Option<Align>, EditError> {
        self.cell_editor(at)?.align(from, to)
    }

    /// セルの中身を `text`（1段落）に置き換える。セルの設定と、先頭の段落・文字の書式は残る。
    pub fn set_cell_text(
        &mut self,
        block: usize,
        row: usize,
        col: usize,
        text: &str,
    ) -> Result<(), EditError> {
        let at = CellAt {
            block,
            row,
            cell: col,
        };
        self.edit_cell(at, |e| {
            let (from, mut to) = cell_range(&e.document().body);
            let n = text.chars().count();
            // 先に入れてから残りを消す（逆だと書式を引き継ぐランが無くなる）
            if n > 0 {
                e.apply(Edit::InsertText {
                    pos: from,
                    text: text.to_string(),
                })?;
            }
            if to.block == from.block {
                to.offset += n;
            }
            let from = Pos { offset: n, ..from };
            if from < to {
                e.apply(Edit::DeleteRange { from, to })?;
            }
            Ok(())
        })
    }
}
