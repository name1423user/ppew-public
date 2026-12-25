//! 脚注・文末脚注の追加・削除と番号（WR-M4-5a）。表示の番号は「本文での参照の順」で決まり、
//! 追加・削除・参照の移動のたびに自動で振り直される（Word と同じ。`id` は変えない）。
//! 表のセルの中の参照も文書の順に数える。shortcut: ヘッダーの中の参照は数えない。

use crate::edit::{EditError, Editor, Pos, Step, char_len, mark_moved, split_runs};
use crate::model::{Block, Document, Footnote, NoteRef, Paragraph, Run};

/// 本文の参照の順に `(参照, 表示の番号 1 始まり)`。脚注と文末脚注は別々に数える。
pub fn display_numbers(doc: &Document) -> Vec<(NoteRef, usize)> {
    let (mut f, mut e) = (0, 0);
    let mut out = vec![];
    for_each_para(&doc.body, &mut |p| {
        for nr in p.runs.iter().filter_map(|r| r.note_ref) {
            let n = if nr.endnote { &mut e } else { &mut f };
            *n += 1;
            out.push((nr, *n));
        }
    });
    out
}

/// 本文の段落を、表のセルの中も含めて文書の順に。
fn for_each_para(blocks: &[Block], f: &mut impl FnMut(&Paragraph)) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => f(p),
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    for_each_para(cell, f);
                }
            }
            Block::Other(_) => {}
        }
    }
}

/// 参照 `of` のある本文のブロック（段落か、セルに参照のある表）。
fn block_of(doc: &Document, of: NoteRef) -> Option<usize> {
    doc.body.iter().position(|b| {
        let mut found = false;
        for_each_para(std::slice::from_ref(b), &mut |p| {
            found |= p.runs.iter().any(|r| r.note_ref == Some(of));
        });
        found
    })
}

fn remove_ref(block: &mut Block, of: NoteRef) {
    match block {
        Block::Paragraph(p) => p.runs.retain(|r| r.note_ref != Some(of)),
        Block::Table(t) => {
            for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                cell.iter_mut().for_each(|b| remove_ref(b, of));
            }
        }
        Block::Other(_) => {}
    }
}

pub fn number_of(doc: &Document, id: i32, endnote: bool) -> Option<usize> {
    display_numbers(doc)
        .into_iter()
        .find(|(r, _)| r.id == id && r.endnote == endnote)
        .map(|(_, n)| n)
}

fn note_body(text: &str) -> Vec<Block> {
    vec![Block::Paragraph(Paragraph {
        runs: vec![Run {
            text: format!(" {text}"),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })]
}

impl Editor {
    /// `pos` に脚注（`endnote` なら文末脚注）の参照と本文を足す。新しい `id` を返す。
    pub fn add_note(&mut self, pos: Pos, endnote: bool, text: &str) -> Result<i32, EditError> {
        let mut p = self.para(pos.block)?.clone();
        if pos.offset > char_len(&p.runs) {
            return Err(EditError::OutOfRange);
        }
        let id = self
            .document()
            .footnotes
            .iter()
            .map(|n| n.id)
            .max()
            .map_or(1, |m| m.max(0).saturating_add(1));
        let at = split_runs(&mut p.runs, pos.offset);
        p.runs.insert(
            at,
            Run {
                note_ref: Some(NoteRef { id, endnote }),
                ..Default::default()
            },
        );
        let mut notes = self.document().footnotes.clone();
        notes.push(Footnote {
            id,
            endnote,
            blocks: note_body(text),
            source: Default::default(),
        });
        self.run(Step::Note(pos.block, 1, vec![Block::Paragraph(p)], notes))?;
        Ok(id)
    }

    /// 参照と本文を消す。保存では、参照の無くなった注を部品からも消す。
    pub fn remove_note(&mut self, id: i32, endnote: bool) -> Result<(), EditError> {
        let of = NoteRef { id, endnote };
        let b = block_of(self.document(), of).ok_or(EditError::OutOfRange)?;
        let mut block = self.document().body[b].clone();
        remove_ref(&mut block, of);
        let notes = self
            .document()
            .footnotes
            .iter()
            .filter(|n| !(n.id == id && n.endnote == endnote))
            .cloned()
            .collect();
        self.run(Step::Note(b, 1, vec![block], notes))
    }

    /// 脚注の本文を `text` 1段落に書き換える（1歩で元に戻る）。先頭の段落の段落書式は残し、2段落目以降は無くなる。
    /// 開いた時からある脚注も保存できる（書き換えた本文だけを書き直す）。
    pub fn set_note_text(&mut self, id: i32, endnote: bool, text: &str) -> Result<(), EditError> {
        let of = NoteRef { id, endnote };
        let b = block_of(self.document(), of).ok_or(EditError::OutOfRange)?;
        let mut notes = self.document().footnotes.clone();
        let n = notes
            .iter_mut()
            .find(|n| n.id == id && n.endnote == endnote)
            .ok_or(EditError::OutOfRange)?;
        let mut p = match n.blocks.first() {
            Some(Block::Paragraph(p)) => p.clone(),
            _ => Paragraph::default(),
        };
        // 最初の文字のランに入れて書式を残す。文字の無いラン（番号の印）はそのまま
        let mut text = Some(text.to_string());
        p.runs.retain_mut(|r| {
            if r.text.is_empty() {
                return true;
            }
            text.take().map(|t| r.text = t).is_some()
        });
        if let Some(text) = text {
            p.runs.push(Run {
                text,
                ..Default::default()
            });
        }
        n.blocks = vec![Block::Paragraph(p)];
        let block = self.document().body[b].clone();
        self.run(Step::Note(b, 1, vec![block], notes))
    }

    /// 参照を `to` へ動かす（番号は参照の順で振り直される）。本文の別の段落へも動かせる（1歩で戻る）。
    /// 参照は文字を持たないので、`to` の文字の位置はそのまま使える。
    /// shortcut: 表のセルの中の参照は動かせない（`Pos` が本文の段落しか指せない）。
    pub fn move_note_ref(&mut self, id: i32, endnote: bool, to: Pos) -> Result<(), EditError> {
        let hit = |r: &Run| r.note_ref == Some(NoteRef { id, endnote });
        self.checked(to)?;
        let from = self
            .document()
            .body
            .iter()
            .position(|b| matches!(b, Block::Paragraph(p) if p.runs.iter().any(hit)))
            .ok_or(EditError::OutOfRange)?;
        let lo = from.min(to.block);
        let mut blocks = self
            .document()
            .body
            .get(lo..=from.max(to.block))
            .ok_or(EditError::OutOfRange)?
            .to_vec();
        let Some(Block::Paragraph(p)) = blocks.get_mut(from - lo) else {
            return Err(EditError::NotParagraph);
        };
        let i = p.runs.iter().position(hit).ok_or(EditError::OutOfRange)?;
        let mut run = p.runs.remove(i);
        if from != to.block {
            // 保存が元のランの XML を引けるように、元の段落を書き添える
            mark_moved(std::slice::from_mut(&mut run), &p.source);
        }
        let Some(Block::Paragraph(p)) = blocks.get_mut(to.block - lo) else {
            return Err(EditError::NotParagraph);
        };
        let at = split_runs(&mut p.runs, to.offset);
        p.runs.insert(at, run);
        self.run(Step::Body(lo, blocks.len(), blocks))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> Editor {
        Editor::new(Document {
            body: vec![Block::Paragraph(Paragraph {
                runs: vec![Run {
                    text: "abcdef".into(),
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            })],
            ..Default::default()
        })
    }

    #[test]
    fn numbers_follow_reference_order() {
        let mut e = editor();
        let a = e
            .add_note(
                Pos {
                    block: 0,
                    offset: 5,
                },
                false,
                "late",
            )
            .unwrap();
        let b = e
            .add_note(
                Pos {
                    block: 0,
                    offset: 1,
                },
                false,
                "early",
            )
            .unwrap();
        let c = e
            .add_note(
                Pos {
                    block: 0,
                    offset: 3,
                },
                true,
                "end",
            )
            .unwrap();
        assert_eq!((a, b, c), (1, 2, 3));
        let d = e.document();
        assert_eq!(number_of(d, b, false), Some(1));
        assert_eq!(number_of(d, a, false), Some(2));
        assert_eq!(number_of(d, c, true), Some(1));
        // 参照を前へ動かすと番号が入れ替わる
        e.move_note_ref(
            a,
            false,
            Pos {
                block: 0,
                offset: 0,
            },
        )
        .unwrap();
        assert_eq!(number_of(e.document(), a, false), Some(1));
        assert_eq!(number_of(e.document(), b, false), Some(2));
        e.remove_note(a, false).unwrap();
        assert_eq!(number_of(e.document(), b, false), Some(1));
        assert_eq!(e.document().footnotes.len(), 2);
        assert!(e.undo());
        assert_eq!(e.document().footnotes.len(), 3);
        // 文字は変わらない
        let Block::Paragraph(p) = &e.document().body[0] else {
            panic!()
        };
        assert_eq!(
            p.runs.iter().map(|r| r.text.as_str()).collect::<String>(),
            "abcdef"
        );
        assert_eq!(
            e.add_note(
                Pos {
                    block: 0,
                    offset: 99
                },
                false,
                "x"
            ),
            Err(EditError::OutOfRange)
        );
    }

    #[test]
    fn set_note_text_replaces_and_undoes() {
        let mut e = editor();
        let at = Pos {
            block: 0,
            offset: 2,
        };
        let id = e.add_note(at, false, "old").unwrap();
        e.set_note_text(id, false, "new text").unwrap();
        let text = |e: &Editor| match &e.document().footnotes[0].blocks[..] {
            [Block::Paragraph(p)] => p.runs.iter().map(|r| r.text.clone()).collect::<String>(),
            _ => String::new(),
        };
        assert_eq!(text(&e), "new text");
        assert!(e.undo());
        assert_eq!(text(&e), " old");
        assert_eq!(e.set_note_text(99, false, "x"), Err(EditError::OutOfRange));
        assert_eq!(e.set_note_text(id, true, "x"), Err(EditError::OutOfRange));
    }
}
