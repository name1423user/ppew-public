//! 見開きの余白（`mirrorMargins`、AC-035）。保存して開き直しても同じで、元に戻せる。

use ppew_core::display_list::DisplayItem;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::load_docx_bytes;
use ppew_wml::edit::{Editor, Pos};
use ppew_wml::model::Block;
use ppew_wml::page_display::{layout_body, page_display, paginate_body};
use ppew_wml::pagination::CaretMap;
use ppew_wml::revisions::RevisionView;
use ppew_wml::save::{save_edited, save_new};

fn reopen(bytes: &[u8]) -> Editor {
    Editor::new(load_docx_bytes(bytes.to_vec()).expect("load"))
}

fn save(from: &[u8], ed: &Editor) -> Vec<u8> {
    let pkg = open_package_bytes(from.to_vec(), &Limits::default()).expect("package");
    save_edited(&pkg, ed).expect("save")
}

#[test]
fn mirror_margins_round_trip() {
    let fixture = include_bytes!("../../../tests/fixtures/writer_basic.docx").to_vec();
    let blank = save_new(&ppew_wml::model::Document::new_blank()).expect("new");
    for bytes in [fixture, blank] {
        let mut ed = reopen(&bytes);
        assert!(!ed.document().mirror_margins);
        ed.set_mirror_margins(true).expect("on");
        let on = save(&bytes, &ed);
        let mut again = reopen(&on);
        assert!(again.document().mirror_margins);
        again.set_mirror_margins(false).expect("off");
        assert!(!reopen(&save(&on, &again)).document().mirror_margins);
        assert!(again.undo());
        assert!(again.document().mirror_margins);
    }
}

/// 元のファイルが無い保存（`save_new`）にも書く。
#[test]
fn mirror_margins_in_a_new_file() {
    let mut doc = ppew_wml::model::Document::new_blank();
    doc.mirror_margins = true;
    assert!(
        reopen(&save_new(&doc).expect("new"))
            .document()
            .mirror_margins
    );
}

/// 偶数ページは左右の余白が入れ替わり、描いた文字とキャレットがそろう。
#[test]
fn even_pages_swap_the_side_margins() {
    let mut doc = ppew_wml::model::Document::new_blank();
    doc.mirror_margins = true;
    doc.sections = vec![ppew_wml::model::Section {
        margins: Some([1440, 720, 1440, 2880]),
        ..Default::default()
    }];
    let Some(Block::Paragraph(p)) = doc.body.first_mut() else {
        panic!("段落");
    };
    p.runs = vec![ppew_wml::model::Run {
        text: "a\u{c}b".into(),
        ..Default::default()
    }]
    .into();
    let body = layout_body(&doc);
    let laid = paginate_body(&body);
    let left: Vec<f32> = laid
        .iter()
        .map(|l| {
            let x = page_display(&body, l)
                .items
                .into_iter()
                .find_map(|i| match i {
                    DisplayItem::Glyphs { origin, .. } => Some(origin.x),
                    _ => None,
                });
            x.expect("文字")
        })
        .collect();
    assert_eq!(left, [144.0, 36.0]);
    let map = CaretMap::new(&doc, &body, &laid, RevisionView::AllMarkup);
    let (page, at) = map
        .caret(Pos {
            block: 0,
            offset: 2,
        })
        .expect("caret");
    assert_eq!((page, at.x), (1, 36.0));
}
