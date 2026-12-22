//! 見開きの余白（`mirrorMargins`、AC-035）。保存して開き直しても同じで、元に戻せる。

use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::load_docx_bytes;
use ppew_wml::edit::Editor;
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
