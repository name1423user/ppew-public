//! 画像の挿入・サイズ変更・折り返し（WR-M3-6a）。新しく入れる画像（`Run::new_image`）が対象。
//! 開いた文書の画像は `Document::images` に読み取り専用で入っているだけで、位置と結びつけていない。
//! shortcut: 行内以外の折り返しは保存できない（`Unsupported`）。位置指定つきの保存は WR-M5 で。

use crate::edit::{Edit, EditError, Editor, Pos, Step, char_len, divide_runs};
use crate::model::*;

/// 画像のバイト列の上限（保存の上限と同じ桁）。
pub const IMAGE_MAX_BYTES: usize = 50 * 1024 * 1024;
/// 1辺の上限（EMU。約 100 inch）。
pub const IMAGE_MAX_EMU: u64 = 914_400 * 100;

fn next_id(doc: &Document) -> u32 {
    fn walk(blocks: &[Block], m: &mut u32) {
        for b in blocks {
            match b {
                Block::Paragraph(p) => {
                    for r in &p.runs {
                        if let Some(i) = &r.new_image {
                            *m = (*m).max(i.id);
                        }
                    }
                }
                Block::Table(t) => t
                    .rows
                    .iter()
                    .flat_map(|r| &r.cells)
                    .for_each(|c| walk(c, m)),
                Block::Other(_) => {}
            }
        }
    }
    let mut m = 0;
    walk(&doc.body, &mut m);
    m.saturating_add(1)
}

/// 消せる画像のランか（`Editor::delete_image`）。
pub fn is_image(r: &Run) -> bool {
    r.new_image.is_some() || r.image.is_some() || r.md_link.as_ref().is_some_and(|l| l.image)
}

fn check_size(cx: u64, cy: u64) -> Result<(), EditError> {
    if (1..=IMAGE_MAX_EMU).contains(&cx) && (1..=IMAGE_MAX_EMU).contains(&cy) {
        Ok(())
    } else {
        Err(EditError::OutOfRange)
    }
}

impl Editor {
    /// `pos` に行内画像を入れる。`ext` は png・jpeg・jpg・gif・bmp、大きさは EMU。
    pub fn insert_image(
        &mut self,
        pos: Pos,
        ext: &str,
        bytes: Vec<u8>,
        cx: u64,
        cy: u64,
    ) -> Result<(), EditError> {
        self.insert_images(pos, vec![(ext.to_string(), bytes, cx, cy)])
    }

    /// (拡張子, 中身, 幅, 高さ) の画像を並んだ順に入れる。元に戻すのは1回。
    pub fn insert_images(
        &mut self,
        pos: Pos,
        images: Vec<(String, Vec<u8>, u64, u64)>,
    ) -> Result<(), EditError> {
        let first = next_id(self.document());
        let mut new = Vec::with_capacity(images.len());
        for (id, (ext, bytes, cx, cy)) in (first..).zip(images) {
            let ext = ext.to_ascii_lowercase();
            if !["png", "jpeg", "jpg", "gif", "bmp"].contains(&ext.as_str()) {
                return Err(EditError::OutOfRange);
            }
            if bytes.is_empty() || bytes.len() > IMAGE_MAX_BYTES {
                return Err(EditError::TooLarge);
            }
            check_size(cx, cy)?;
            new.push(Run {
                new_image: Some(NewImage {
                    id,
                    ext,
                    bytes,
                    cx,
                    cy,
                    wrap: None,
                }),
                ..Default::default()
            });
        }
        let mut p = self.para(pos.block)?.clone();
        if pos.offset > char_len(&p.runs) {
            return Err(EditError::OutOfRange);
        }
        let (mut runs, tail) = divide_runs(&p.runs, pos.offset);
        runs.extend(new);
        runs.extend(tail);
        p.runs = runs.into();
        self.run(Step::Body(pos.block, 1, vec![Block::Paragraph(p)]))
    }

    fn edit_image(
        &mut self,
        block: usize,
        run: usize,
        f: impl FnOnce(&mut NewImage) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let mut p = self.para(block)?.clone();
        let img = p
            .runs
            .get_mut(run)
            .and_then(|r| r.new_image.as_mut())
            .ok_or(EditError::OutOfRange)?;
        f(img)?;
        self.run(Step::Body(block, 1, vec![Block::Paragraph(p)]))
    }

    /// 画像のサイズ（EMU）。`block` の `run` 番目のランが画像のとき。
    pub fn resize_image(
        &mut self,
        block: usize,
        run: usize,
        cx: u64,
        cy: u64,
    ) -> Result<(), EditError> {
        check_size(cx, cy)?;
        self.edit_image(block, run, |i| {
            i.cx = cx;
            i.cy = cy;
            Ok(())
        })
    }

    /// `block` の `run` 番目の画像（挿入した物・読み込んだ物・Markdown の画像）を消す。
    /// 読み込んだ画像の部品と関係は残す（ほかから参照されていても壊れない）。
    pub fn delete_image(&mut self, block: usize, run: usize) -> Result<(), EditError> {
        let mut p = self.para(block)?.clone();
        let r = p.runs.get(run).ok_or(EditError::OutOfRange)?;
        if !is_image(r) {
            return Err(EditError::OutOfRange);
        }
        if !r.text.is_empty() {
            // Markdown の画像の代わりの文字
            let offset = char_len(&p.runs[..run]);
            let len = r.text.chars().count();
            return self.apply(Edit::DeleteRange {
                from: Pos { block, offset },
                to: Pos {
                    block,
                    offset: offset + len,
                },
            });
        }
        let gone = p.runs.remove(run).image;
        p.images.retain(|&i| Some(i) != gone);
        self.run(Step::Body(block, 1, vec![Block::Paragraph(p)]))
    }

    /// 折り返し（行内・四角・前面・背面など）。
    pub fn set_image_wrap(
        &mut self,
        block: usize,
        run: usize,
        wrap: Wrap,
    ) -> Result<(), EditError> {
        self.edit_image(block, run, |i| {
            i.wrap = (wrap != Wrap::Inline).then_some(wrap);
            Ok(())
        })
    }
}
