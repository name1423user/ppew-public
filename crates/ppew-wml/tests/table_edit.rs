use ppew_wml::edit::{EditError, Editor};
use ppew_wml::model::*;

fn ed() -> Editor {
    let mut e = Editor::new(Document::new_blank());
    e.insert_table(1, 2, 3).unwrap();
    e
}

fn tbl(e: &Editor) -> &Table {
    match &e.document().body[1] {
        Block::Table(t) => t,
        _ => panic!(),
    }
}

#[test]
fn table_edit_insert_and_undo() {
    let mut e = ed();
    assert_eq!(tbl(&e).rows.len(), 2);
    assert_eq!(tbl(&e).rows[0].cells.len(), 3);
    assert!(e.undo());
    assert_eq!(e.document().body.len(), 1);
    assert!(e.redo());
    assert_eq!(e.insert_table(1, 0, 2), Err(EditError::OutOfRange));
    assert_eq!(e.insert_table(9, 1, 1), Err(EditError::NoSuchBlock));
    assert_eq!(e.set_cell_text(0, 0, 0, "x"), Err(EditError::NotTable));
}

#[test]
fn table_edit_text_rows_cols() {
    let mut e = ed();
    e.set_cell_text(1, 1, 2, "終").unwrap();
    e.insert_row(1, 1).unwrap();
    e.insert_col(1, 0).unwrap();
    let t = tbl(&e);
    assert_eq!((t.rows.len(), t.rows[0].cells.len()), (3, 4));
    let Block::Paragraph(p) = &t.rows[2].cells[3][0] else {
        panic!()
    };
    assert_eq!(p.runs[0].text, "終");
    e.delete_row(1, 0).unwrap();
    e.delete_col(1, 0).unwrap();
    assert_eq!((tbl(&e).rows.len(), tbl(&e).rows[0].cells.len()), (2, 3));
    for _ in 0..4 {
        assert!(e.undo());
    }
    assert_eq!((tbl(&e).rows.len(), tbl(&e).rows[0].cells.len()), (2, 3));
    assert_eq!(e.delete_row(1, 5), Err(EditError::OutOfRange));
    e.delete_row(1, 0).unwrap();
    assert_eq!(e.delete_row(1, 0), Err(EditError::OutOfRange));
}

#[test]
fn table_edit_merge_width_border_fill() {
    let mut e = ed();
    e.merge_cells(1, 0, 0, 1, 2).unwrap();
    assert_eq!(e.merge_cells(1, 0, 1, 2, 1), Err(EditError::OutOfRange));
    assert_eq!(e.merge_cells(1, 0, 2, 1, 2), Err(EditError::OutOfRange));
    e.insert_col(1, 1).unwrap(); // 結合の内側に列が入ると幅が伸びる
    assert_eq!(tbl(&e).layout.merges[0].col_span, 3);
    e.delete_col(1, 1).unwrap();
    e.set_col_width(1, 2, 2000).unwrap();
    e.set_cell_fill(1, 1, 1, Some("ff0000")).unwrap();
    assert_eq!(
        e.set_cell_fill(1, 1, 1, Some("red")),
        Err(EditError::OutOfRange)
    );
    e.set_table_border(
        1,
        Some(Border {
            width: 8,
            color: "000000".into(),
        }),
    )
    .unwrap();
    let l = tbl(&e).layout.clone();
    assert_eq!(l.col_widths, vec![None, None, Some(2000)]);
    assert_eq!(l.fills, vec![(1, 1, "FF0000".to_string())]);
    e.unmerge_cells(1, 0, 0).unwrap();
    assert!(tbl(&e).layout.merges.is_empty());
    assert!(e.undo());
    assert_eq!(tbl(&e).layout.merges.len(), 1);
    // 結合に含まれる行を消すと結合が1セルに縮んで外れる
    e.delete_col(1, 0).unwrap();
    assert!(tbl(&e).layout.merges.is_empty());
}
