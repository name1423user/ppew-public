//! 脚注・文末脚注の挿入と一覧（WR-M4-5b、SPEC:125）。GPUI なし。
//! shortcut: 既存の脚注の本文を書き換える操作が ppew-wml に無いので、いまは挿入と削除だけ（書き換えは WR-M4-5c で ppew-wml の操作を待つ）。

use ppew_wml::edit::{EditError, Editor, Pos};
use ppew_wml::model::{Block, Document};
use ppew_wml::notes;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: i32,
    pub endnote: bool,
    /// 本文の参照の順の番号（1 始まり）。
    pub number: usize,
    pub text: String,
}

/// 参照の順に並べた脚注・文末脚注の一覧。
pub fn items(doc: &Document) -> Vec<Item> {
    notes::display_numbers(doc)
        .into_iter()
        .map(|(r, number)| {
            let text = doc
                .footnotes
                .iter()
                .find(|n| n.id == r.id && n.endnote == r.endnote)
                .map(|n| {
                    n.blocks
                        .iter()
                        .filter_map(|b| match b {
                            Block::Paragraph(p) => {
                                Some(p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
                            }
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                        .trim()
                        .to_string()
                })
                .unwrap_or_default();
            Item {
                id: r.id,
                endnote: r.endnote,
                number,
                text,
            }
        })
        .collect()
}

/// `pos` に脚注（`endnote` なら文末脚注）を入れる。空の本文は断る。
pub fn insert(ed: &mut Editor, pos: Pos, endnote: bool, text: &str) -> Result<i32, EditError> {
    let t: String = text.chars().filter(|c| !c.is_control()).collect();
    if t.trim().is_empty() {
        return Err(EditError::OutOfRange);
    }
    ed.add_note(pos, endnote, &t)
}

/// 参照を `to`（キャレット）へ移して順番を入れ替える。
/// shortcut: `move_note_ref` は同じ段落の中だけ。段落をまたぐ移動は ppew-wml の対応を待つ。
pub fn move_to(ed: &mut Editor, id: i32, endnote: bool, to: Pos) -> Result<(), String> {
    ed.move_note_ref(id, endnote, to).map_err(|e| match e {
        EditError::OutOfRange => "脚注は、参照と同じ段落の中でだけ移動できます".to_string(),
        e => e.to_string(),
    })
}

#[cfg(test)]
#[allow(clippy::module_inception)]
mod footnotes_ui {
    use super::*;
    use ppew_wml::model::{Paragraph, Run};

    fn ed() -> Editor {
        Editor::new(Document {
            body: vec![Block::Paragraph(Paragraph {
                runs: vec![Run {
                    text: "abcdef".into(),
                    ..Default::default()
                }],
                ..Default::default()
            })],
            ..Default::default()
        })
    }

    #[test]
    fn move_swaps_the_numbers_within_a_paragraph() {
        let mut e = ed();
        let at = |offset| Pos { block: 0, offset };
        insert(&mut e, at(1), false, "a").unwrap();
        let b = insert(&mut e, at(4), false, "b").unwrap();
        move_to(&mut e, b, false, at(0)).unwrap();
        let t: Vec<_> = items(e.document()).into_iter().map(|i| i.text).collect();
        assert_eq!(t, ["b", "a"]);
        let other = Pos {
            block: 9,
            offset: 0,
        };
        assert!(move_to(&mut e, b, false, other).is_err());
    }

    #[test]
    fn insert_numbers_by_reference_order() {
        let mut e = ed();
        insert(
            &mut e,
            Pos {
                block: 0,
                offset: 4,
            },
            false,
            "後",
        )
        .unwrap();
        insert(
            &mut e,
            Pos {
                block: 0,
                offset: 1,
            },
            false,
            "前",
        )
        .unwrap();
        let v = items(e.document());
        let t: Vec<_> = v.iter().map(|i| (i.number, i.text.as_str())).collect();
        assert_eq!(t, [(1, "前"), (2, "後")]);
        assert!(
            insert(
                &mut e,
                Pos {
                    block: 0,
                    offset: 0
                },
                true,
                "  "
            )
            .is_err()
        );
    }
}
