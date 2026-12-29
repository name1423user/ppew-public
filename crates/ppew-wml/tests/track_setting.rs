use ppew_wml::docx::load_docx_bytes;
use ppew_wml::edit::Editor;
use ppew_wml::model::Document;
use ppew_wml::save::{save_edited, save_new};

/// 「変更を記録」のオンとオフは保存され、開き直しても残る。
#[test]
fn track_revisions_round_trips() {
    let mut doc = Document::new_blank();
    doc.track_revisions = true;
    let bytes = save_new(&doc).unwrap();
    let pkg = ppew_core::package::open_package_bytes(bytes, &Default::default()).unwrap();
    let mut e = Editor::new(ppew_wml::docx::load_package(&pkg).unwrap());
    assert!(e.document().track_revisions && !e.is_modified());
    e.set_track_revisions(false);
    e.set_mirror_margins(true).unwrap();
    assert!(e.is_modified());
    let off = load_docx_bytes(save_edited(&pkg, &e).unwrap()).unwrap();
    assert!(!off.track_revisions && off.mirror_margins);
    e.set_track_revisions(true);
    let on = load_docx_bytes(save_edited(&pkg, &e).unwrap()).unwrap();
    assert!(on.track_revisions && on.mirror_margins);
}
