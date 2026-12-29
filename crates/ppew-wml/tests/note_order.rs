use ppew_wml::docx::load_docx_bytes;
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::save::save_new;

/// 文の順と違う順に足した脚注は、保存で参照の順の id になる（LibreOffice は id の順で出す）。
#[test]
fn notes_added_out_of_order_get_ids_in_text_order() {
    let mut e = Editor::new(Document::new_blank());
    let at = |offset| Pos { block: 0, offset };
    e.apply(Edit::InsertText {
        pos: at(0),
        text: "abcd".into(),
    })
    .unwrap();
    e.add_note(at(3), false, "late").unwrap();
    e.add_note(at(1), false, "early").unwrap();
    let back = load_docx_bytes(save_new(e.document()).unwrap()).unwrap();
    let Block::Paragraph(p) = &back.body[0] else {
        panic!()
    };
    let text = |id: i32| {
        let n = back.footnotes.iter().find(|n| n.id == id).unwrap();
        match &n.blocks[..] {
            [Block::Paragraph(p)] => p.runs.iter().map(|r| r.text.as_str()).collect::<String>(),
            _ => String::new(),
        }
    };
    let refs: Vec<i32> = p.runs.iter().filter_map(|r| Some(r.note_ref?.id)).collect();
    assert!(refs.is_sorted(), "{refs:?}");
    let texts: Vec<String> = refs.iter().map(|&id| text(id).trim().to_string()).collect();
    assert_eq!(texts, ["early", "late"]);
}
