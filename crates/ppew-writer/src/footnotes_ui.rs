//! 脚注・文末脚注の挿入と一覧（WR-M4-5b、SPEC:125）。GPUI なし。
//! 本文の書き換えは1段落・書式なしの脚注だけ（`Editor::set_note_text` は書式と2段落目以降を消すため）。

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

/// この脚注の文字を書き換えられるか（書き換えで書式や段落が無くならないか）。
pub fn editable(doc: &Document, id: i32, endnote: bool) -> bool {
    let Some(n) = doc
        .footnotes
        .iter()
        .find(|n| n.id == id && n.endnote == endnote)
    else {
        return false;
    };
    // 開いた時からある脚注は、書き換えると保存できない（番号の印 `w:footnoteRef` が落ちる。ppew-wml 側の残り）。
    if !n.source.part.is_empty() {
        return false;
    }
    let mut paras = n.blocks.iter().filter_map(|b| match b {
        Block::Paragraph(p) => Some(p),
        _ => None,
    });
    let (Some(p), None) = (paras.next(), paras.next()) else {
        return false;
    };
    let plain = |r: &ppew_wml::model::Run| {
        !(r.bold || r.italic || r.underline || r.strike)
            && r.vert_align.is_none()
            && r.font.is_none()
            && r.size.is_none()
            && r.color.is_none()
    };
    n.blocks.len() == 1 && p.fields.is_empty() && p.images.is_empty() && p.runs.iter().all(plain)
}

/// 本文を書き換える。欄の文字が今と同じなら何もしない。空は断る。
pub fn set_text(ed: &mut Editor, id: i32, endnote: bool, text: &str) -> Result<(), EditError> {
    let t: String = text.chars().filter(|c| !c.is_control()).collect();
    let now = items(ed.document())
        .into_iter()
        .find(|i| i.id == id && i.endnote == endnote)
        .ok_or(EditError::OutOfRange)?
        .text;
    if t.trim() == now {
        return Ok(());
    }
    if t.trim().is_empty() || !editable(ed.document(), id, endnote) {
        return Err(EditError::OutOfRange);
    }
    // 参照の番号の後ろの空白（Word の脚注の形）。
    ed.set_note_text(id, endnote, &format!(" {}", t.trim()))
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
    fn set_text_changes_only_when_different() {
        let mut e = ed();
        let at = Pos {
            block: 0,
            offset: 1,
        };
        let id = insert(&mut e, at, false, "元").unwrap();
        let before = e.document().clone();
        set_text(&mut e, id, false, "元").unwrap();
        assert!(e.document() == &before);
        assert!(set_text(&mut e, id, false, "  ").is_err());
        set_text(&mut e, id, false, "直し").unwrap();
        assert_eq!(items(e.document())[0].text, "直し");
        assert!(editable(e.document(), id, false));
        assert!(e.undo());
        assert_eq!(items(e.document())[0].text, "元");
    }

    #[test]
    fn rewritten_note_survives_save_and_reopen() {
        use crate::autosave::Autosave;
        let dir = std::env::temp_dir().join(format!("ppew-writer-note-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("note.docx");
        // 新規の文書は脚注を持ったまま保存できないので、保存した文書を開いてから足す。
        let e = Editor::new(Document::new_blank());
        let mut save = Autosave::new_document();
        save.save_as(path.clone(), &e, 1).unwrap();
        let (doc, mut save) = Autosave::open(path.clone()).unwrap();
        let mut e = Editor::new(doc);
        let start = Pos {
            block: 0,
            offset: 0,
        };
        let id = insert(&mut e, start, false, "元").unwrap();
        set_text(&mut e, id, false, "直し").unwrap();
        save.save(&e, 2).unwrap();
        let (doc, _) = Autosave::open(path).unwrap();
        assert_eq!(items(&doc)[0].text, "直し");
        assert!(!editable(&doc, id, false));
        let _ = std::fs::remove_dir_all(&dir);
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
