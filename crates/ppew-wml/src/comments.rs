//! コメントの表示・追加・返信・解決・削除（WR-M4-3a）。
//! shortcut: 範囲（`Comment::range`）は本文を編集しても追従しない。保存は `save/comments.rs`
//! （新しいコメント・返信・解決・削除。元からあるコメントの本文の変更は Unsupported）。

use crate::edit::{EditError, Editor, Pos, Step};
use crate::model::{Block, Comment, Document, Paragraph, Run};

/// スレッド: 親のコメントと、その返信（読み込んだ順）。
pub fn threads(doc: &Document) -> Vec<(&Comment, Vec<&Comment>)> {
    doc.comments
        .iter()
        .filter(|c| c.parent.is_none())
        .map(|c| {
            (
                c,
                doc.comments
                    .iter()
                    .filter(|r| r.parent == Some(c.id))
                    .collect(),
            )
        })
        .collect()
}

/// コメントの対象範囲の本文（段落をまたぐときは改行でつなぐ）。閲覧モードの吹き出し用。
pub fn anchor_text(doc: &Document, id: i32) -> Option<String> {
    let (from, to) = doc.comments.iter().find(|c| c.id == id)?.range?;
    let mut out = vec![];
    for b in from.block..=to.block {
        let Some(Block::Paragraph(p)) = doc.body.get(b) else {
            continue;
        };
        let len = crate::edit::char_len(&p.runs);
        let s = if b == from.block { from.offset } else { 0 };
        let e = if b == to.block { to.offset } else { len };
        let runs = crate::edit::slice_runs(&p.runs, s.min(len), e.min(len));
        out.push(runs.iter().map(|r| r.text.as_str()).collect::<String>());
    }
    Some(out.join("\n"))
}

/// コメントの範囲と本文。
pub fn range_and_text(doc: &Document, id: i32) -> Option<((Pos, Pos), String)> {
    let c = doc.comments.iter().find(|c| c.id == id)?;
    Some((c.range?, c.text()))
}

fn new_comment(id: i32, author: &str, date: &str, text: &str) -> Comment {
    Comment {
        id,
        author: author.into(),
        initials: author.chars().next().map(String::from).unwrap_or_default(),
        date: date.into(),
        blocks: vec![Block::Paragraph(Paragraph {
            runs: vec![Run {
                text: text.into(),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        })],
        // 新しいコメント同士で重ならない印
        para_id: format!("{:08X}", 0x1000_0000_i64 + i64::from(id)),
        ..Default::default()
    }
}

impl Editor {
    /// 消した読み込み済みのコメントとも重ねない（保存は元の部品を消して書き足すので）。
    fn next_comment_id(&self) -> i32 {
        self.document()
            .comments
            .iter()
            .chain(self.original_comments())
            .map(|c| c.id)
            .max()
            .map_or(0, |m| m.saturating_add(1))
    }

    /// 開いた文書の paraId（以前ここで書いた物を含む）と重ならない新しいコメント。
    fn fresh_comment(&self, id: i32, author: &str, date: &str, text: &str) -> Comment {
        let mut c = new_comment(id, author, date, text);
        let taken = |p: &str| {
            let all = self.document().comments.iter();
            all.chain(self.original_comments())
                .any(|o| o.para_id.eq_ignore_ascii_case(p))
        };
        let mut n = 0x1000_0000_i64 + i64::from(id);
        while taken(&c.para_id) {
            n += 1;
            c.para_id = format!("{n:08X}");
        }
        c
    }

    /// 写したコメント `c` を、`all` と重ならない新しいコメントにする（貼り付け）。
    pub(crate) fn copied_comment(&self, c: &Comment, all: &[Comment]) -> Comment {
        let taken = all.iter().chain(self.original_comments());
        let id = taken.map(|c| c.id).max().map_or(0, |m| m.saturating_add(1));
        let mut blocks = c.blocks.clone();
        for b in &mut blocks {
            if let Block::Paragraph(p) = b {
                p.source = Default::default();
                p.runs
                    .iter_mut()
                    .for_each(|r| r.source = Default::default());
            }
        }
        let mut n = 0x1000_0000_i64 + i64::from(id);
        let used = |p: &str| {
            all.iter()
                .chain(self.original_comments())
                .any(|o| o.para_id.eq_ignore_ascii_case(p))
        };
        while used(&format!("{n:08X}")) {
            n += 1;
        }
        Comment {
            id,
            blocks,
            para_id: format!("{n:08X}"),
            source: Default::default(),
            ..c.clone()
        }
    }

    /// `from`〜`to` にコメントを付ける。新しいコメントの id を返す。
    pub fn add_comment(
        &mut self,
        from: Pos,
        to: Pos,
        author: &str,
        date: &str,
        text: &str,
    ) -> Result<i32, EditError> {
        if text.is_empty() {
            return Err(EditError::OutOfRange);
        }
        self.spans(from, to)?;
        let id = self.next_comment_id();
        let mut v = self.document().comments.clone();
        let mut c = self.fresh_comment(id, author, date, text);
        c.range = Some((from, to));
        v.push(c);
        self.run(Step::Comments(v))?;
        Ok(id)
    }

    /// `parent` への返信（返信への返信は元のスレッドの親への返信にする）。
    pub fn reply_comment(
        &mut self,
        parent: i32,
        author: &str,
        date: &str,
        text: &str,
    ) -> Result<i32, EditError> {
        if text.is_empty() {
            return Err(EditError::OutOfRange);
        }
        let p = self
            .document()
            .comments
            .iter()
            .find(|c| c.id == parent)
            .ok_or(EditError::OutOfRange)?;
        let root = p.parent.unwrap_or(p.id);
        let range = p.range;
        let id = self.next_comment_id();
        let mut v = self.document().comments.clone();
        let mut c = self.fresh_comment(id, author, date, text);
        (c.parent, c.range) = (Some(root), range);
        v.push(c);
        self.run(Step::Comments(v))?;
        Ok(id)
    }

    /// スレッド（親と返信）をまとめて解決済み・未解決にする。
    pub fn set_comment_resolved(&mut self, id: i32, resolved: bool) -> Result<(), EditError> {
        let c = self
            .document()
            .comments
            .iter()
            .find(|c| c.id == id)
            .ok_or(EditError::OutOfRange)?;
        let root = c.parent.unwrap_or(c.id);
        let mut v = self.document().comments.clone();
        for c in v
            .iter_mut()
            .filter(|c| c.id == root || c.parent == Some(root))
        {
            c.resolved = resolved;
        }
        self.run(Step::Comments(v))
    }

    /// コメントを消す。親を消すと返信も消える。
    pub fn delete_comment(&mut self, id: i32) -> Result<(), EditError> {
        if !self.document().comments.iter().any(|c| c.id == id) {
            return Err(EditError::OutOfRange);
        }
        let v = self
            .document()
            .comments
            .iter()
            .filter(|c| c.id != id && c.parent != Some(id))
            .cloned()
            .collect();
        self.run(Step::Comments(v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> Editor {
        let p = |t: &str| {
            Block::Paragraph(Paragraph {
                runs: vec![Run {
                    text: t.into(),
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            })
        };
        Editor::new(Document {
            body: vec![p("hello world"), p("second")],
            ..Default::default()
        })
    }

    #[test]
    fn add_reply_resolve_delete_and_undo() {
        let mut e = editor();
        let a = e
            .add_comment(
                Pos {
                    block: 0,
                    offset: 6,
                },
                Pos {
                    block: 1,
                    offset: 3,
                },
                "A",
                "d",
                "check",
            )
            .unwrap();
        let r = e.reply_comment(a, "B", "d", "ok").unwrap();
        let r2 = e.reply_comment(r, "A", "d", "thx").unwrap();
        assert_eq!(anchor_text(e.document(), a).unwrap(), "world\nsec");
        let t = threads(e.document());
        assert_eq!((t.len(), t[0].1.len()), (1, 2));
        assert_eq!(e.document().comments[2].parent, Some(a));
        assert_eq!(r2, 2);
        e.set_comment_resolved(r, true).unwrap();
        assert!(e.document().comments.iter().all(|c| c.resolved));
        e.delete_comment(a).unwrap();
        assert!(e.document().comments.is_empty());
        assert!(e.undo() && e.undo());
        assert!(!e.document().comments[0].resolved);
        assert_eq!(e.document().comments.len(), 3);
        assert!(e.apply_none());
        assert_eq!(
            e.reply_comment(99, "A", "d", "x"),
            Err(EditError::OutOfRange)
        );
        assert_eq!(
            e.add_comment(
                Pos {
                    block: 0,
                    offset: 99
                },
                Pos {
                    block: 0,
                    offset: 99
                },
                "A",
                "d",
                "x"
            ),
            Err(EditError::OutOfRange)
        );
    }

    impl Editor {
        fn apply_none(&self) -> bool {
            !self.is_modified()
        }
    }
}
