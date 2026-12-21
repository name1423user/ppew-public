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
