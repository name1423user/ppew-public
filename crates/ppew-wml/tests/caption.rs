//! 図表番号（SEQ フィールド）の挿入・振り直し・保存と開き直し。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::load_package;
use ppew_wml::edit::Editor;
use ppew_wml::model::*;
use ppew_wml::save::{save_edited, save_new};

fn text(e: &Editor, b: usize) -> String {
    match &e.document().body[b] {
        Block::Paragraph(p) => p.runs.iter().map(|r| r.text.as_str()).collect(),
        _ => String::new(),
    }
}

fn open(bytes: Vec<u8>) -> (ppew_core::package::Package, Editor) {
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let e = Editor::new(load_package(&pkg).unwrap());
    (pkg, e)
}

#[test]
fn insert_renumbers_saved_fields_and_reopens() {
    // 既にある番号は fldSimple と fldChar の組の両方。2つ目は数字が2つのランに割れている
    let body = r#"<w:p><w:r><w:t>first</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">図 </w:t></w:r><w:fldSimple w:instr=" SEQ 図 \* ARABIC "><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p>
<w:p><w:r><w:t xml:space="preserve">図 </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> SEQ 図 </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>2</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t xml:space="preserve"> 題 2</w:t></w:r></w:p>"#
        .replace('\n', "");
    let (pkg, mut e) = open(mini_docx(&body, &[], "", ""));
    let pos = e.insert_caption(0, PageField::SeqFigure).unwrap();
    assert_eq!((pos.block, pos.offset), (1, 4));
    assert_eq!(
        (text(&e, 1), text(&e, 2), text(&e, 3)),
        ("図 1 ".into(), "図 2".into(), "図 3 題 2".into())
    );
    let out = save_edited(&pkg, &e).unwrap();
    assert_wellformed_docx(&out);
    let xml = part_text(&out, "word/document.xml");
    assert!(xml.contains("w:instr=\" SEQ 図 \\* ARABIC \""), "{xml}");
    let (_, again) = open(out);
    assert_eq!(text(&again, 3), "図 3 題 2");
    let Block::Paragraph(p) = &again.document().body[1] else {
        panic!()
    };
    assert_eq!(p.style_id.as_deref(), Some("Caption"));
    assert_eq!(p.fields[0].instr, "SEQ 図 \\* ARABIC");
    // 1回で戻る
    assert!(e.undo());
    assert_eq!((e.document().body.len(), text(&e, 1)), (4, "図 1".into()));
}

#[test]
fn update_after_delete_and_tables_count_apart() {
    let mut d = Document::new_blank();
    d.body = vec![
        Block::Paragraph(Paragraph::default()),
        Block::Table(Table::default()),
    ];
    let mut e = Editor::new(d);
    e.insert_caption(0, PageField::SeqFigure).unwrap();
    // 表の番号は表の上に入り、図とは別に数える
    let at = e.insert_caption(2, PageField::SeqTable).unwrap();
    assert_eq!((at.block, text(&e, 2)), (2, "表 1 ".into()));
    e.insert_caption(0, PageField::SeqFigure).unwrap();
    assert_eq!((text(&e, 1), text(&e, 2)), ("図 1 ".into(), "図 2 ".into()));
    assert_eq!(e.renumber_captions(), Ok(0));
    e.apply(ppew_wml::edit::Edit::Replace {
        at: 1,
        remove: 1,
        with: vec![],
    })
    .unwrap();
    assert_eq!(e.renumber_captions(), Ok(1));
    assert_eq!(text(&e, 1), "図 1 ");
    assert!(e.insert_caption(99, PageField::SeqFigure).is_err());
    // 新規文書の保存でもフィールドになる
    let out = save_new(e.document()).unwrap();
    assert!(part_text(&out, "word/document.xml").contains("SEQ 表"));
}
