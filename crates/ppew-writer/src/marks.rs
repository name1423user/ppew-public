//! 紙の余白の印（コメント・変更履歴・脚注）の決まり。GPUI なし。
//! 印の位置・重なる印のまとめ方・次／前の順番。中身は `comments_ui`・`revisions_ui`・`footnotes_ui`。

use ppew_wml::edit::Pos;
use ppew_wml::model::{Block, Document};
use ppew_wml::revisions::RevisionView;

use crate::{comments_ui, footnotes_ui, revisions_ui};

/// 印が指す物。番号は文書の中の id（作り直しても変わらない）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Comment(i32),
    Revision(i32),
    /// (id, 文末脚注か)
    Note(i32, bool),
}

/// 1件の本文での場所。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub item: Item,
    /// 解決済みのコメント（隠せる）。
    pub resolved: bool,
    /// 本文のブロックの番号（場所が無いコメントは `None`）。
    pub block: Option<usize>,
    pub offset: usize,
}

/// 1件の紙の上の場所（y は pt）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub item: Item,
    pub resolved: bool,
    pub page: usize,
    pub y: f32,
}

/// 1つの印（近い物をまとめる）。
#[derive(Debug, PartialEq)]
pub struct Mark {
    pub page: usize,
    pub y: f32,
    pub items: Vec<Item>,
}

/// 印を付ける物の全件。同じ id が何か所かにある変更は、最初の場所の1件にする。
pub fn targets(doc: &Document, view: RevisionView) -> Vec<Target> {
    let mut out: Vec<Target> = vec![];
    let mut push = |item, resolved, block, offset| {
        if !out.iter().any(|t| t.item == item) {
            out.push(Target {
                item,
                resolved,
                block,
                offset,
            });
        }
    };
    for c in comments_ui::cards(doc, true) {
        let at = c.at.unwrap_or(Pos {
            block: 0,
            offset: 0,
        });
        push(
            Item::Comment(c.id),
            c.resolved,
            c.at.map(|p| p.block),
            at.offset,
        );
    }
    for b in revisions_ui::balloons(doc, view) {
        push(Item::Revision(b.id), false, Some(b.block), b.offset);
    }
    for n in footnotes_ui::items(doc) {
        let at = note_pos(doc, n.id, n.endnote);
        push(
            Item::Note(n.id, n.endnote),
            false,
            at.map(|p| p.block),
            at.map_or(0, |p| p.offset),
        );
    }
    out
}

/// 脚注の参照の位置。
fn note_pos(doc: &Document, id: i32, endnote: bool) -> Option<Pos> {
    doc.body.iter().enumerate().find_map(|(block, b)| {
        let Block::Paragraph(p) = b else { return None };
        let mut offset = 0;
        for r in &p.runs {
            if r.note_ref
                .is_some_and(|n| n.id == id && n.endnote == endnote)
            {
                return Some(Pos { block, offset });
            }
            offset += r.text.chars().count();
        }
        None
    })
}

/// 紙の順に並べる（次／前はこの順で移る）。
pub fn sort(anchors: &mut [Anchor]) {
    anchors.sort_by(|a, b| a.page.cmp(&b.page).then(a.y.total_cmp(&b.y)));
}

/// 組の先頭から `height`（pt）より近い物は同じ印にする。`anchors` は `sort` 済み。
pub fn group(anchors: &[Anchor], height: f32) -> Vec<Mark> {
    let mut out: Vec<Mark> = vec![];
    for a in anchors {
        match out.last_mut() {
            Some(m) if m.page == a.page && a.y - m.y < height => m.items.push(a.item),
            _ => out.push(Mark {
                page: a.page,
                y: a.y,
                items: vec![a.item],
            }),
        }
    }
    out
}

/// 次（前）の1件。開いていなければ端から。端では回る。
pub fn step(anchors: &[Anchor], now: Option<Item>, forward: bool) -> Option<Item> {
    let n = anchors.len();
    if n == 0 {
        return None;
    }
    let i = match now.and_then(|x| anchors.iter().position(|a| a.item == x)) {
        Some(i) if forward => (i + 1) % n,
        Some(i) => (i + n - 1) % n,
        None if forward => 0,
        None => n - 1,
    };
    anchors.get(i).map(|a| a.item)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_wml::model::{Comment, Paragraph, RevisionKind, RevisionMark, Run};

    fn at(item: i32, page: usize, y: f32) -> Anchor {
        Anchor {
            item: Item::Comment(item),
            resolved: false,
            page,
            y,
        }
    }

    #[test]
    fn near_marks_merge_from_the_first_of_the_group() {
        let mut a = vec![at(4, 1, 0.0), at(1, 0, 0.0), at(2, 0, 9.0), at(3, 0, 10.0)];
        sort(&mut a);
        let g = group(&a, 10.0);
        let ids: Vec<_> = g.iter().map(|m| (m.page, m.items.len())).collect();
        // 9 は先頭から近いので同じ組。10 はちょうど印の高さだけ離れているので別。
        assert_eq!(ids, [(0, 2), (0, 1), (1, 1)]);
    }

    #[test]
    fn step_wraps_at_both_ends() {
        let a = [at(1, 0, 0.0), at(2, 0, 20.0)];
        let c = |i| Some(Item::Comment(i));
        assert_eq!(step(&a, None, true), c(1));
        assert_eq!(step(&a, None, false), c(2));
        assert_eq!(step(&a, c(2), true), c(1));
        assert_eq!(step(&a, c(1), false), c(2));
        assert_eq!(step(&[], None, true), None);
    }

    #[test]
    fn every_comment_change_and_note_gets_one_target() {
        let mark = |id, start| RevisionMark {
            id,
            kind: RevisionKind::Format,
            author: "A".into(),
            date: "d".into(),
            start,
            end: start + 1,
            text: String::new(),
            old_format: None,
            old_style: None,
        };
        let mut doc = Document::new_blank();
        doc.body = vec![Block::Paragraph(Paragraph {
            runs: vec![Run {
                text: "abcdef".into(),
                ..Default::default()
            }]
            .into(),
            revisions: vec![mark(7, 1), mark(7, 3)],
            ..Default::default()
        })];
        // 範囲の無いコメントも落とさない。
        doc.comments.push(Comment {
            id: 3,
            ..Default::default()
        });
        let mut ed = ppew_wml::edit::Editor::new(doc);
        let n = ed
            .add_note(
                Pos {
                    block: 0,
                    offset: 2,
                },
                false,
                "注",
            )
            .unwrap();
        let t = targets(ed.document(), RevisionView::AllMarkup);
        let got: Vec<_> = t.iter().map(|t| (t.item, t.block, t.offset)).collect();
        assert_eq!(
            got,
            [
                (Item::Comment(3), None, 0),
                (Item::Revision(7), Some(0), 1),
                (Item::Note(n, false), Some(0), 2),
            ]
        );
    }
}
