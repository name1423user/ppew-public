//! フォーム記入の元に戻す・やり直しと、保存済みの値との往復（PD-AC023-form-undo、AC-023）。

use ppew_pdfcore::edit::{History, Op};
use ppew_pdfcore::form::read_form;
use ppew_pdfcore::load::Limits;
use ppew_pdfcore::model::{Entry, Model, Page};
use ppew_pdfcore::save::save_form_values;

static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

fn pdf() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [4 0 R] >>",
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (f) /V (old) /Rect [10 10 200 40] /P 3 0 R >>",
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, b) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{b}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(b"xref\n0 5\n0000000000 65535 f \n".iter().copied());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}

fn model(data: &[u8]) -> Model {
    let mut m = Model::empty();
    m.pages.push(Page::new(0, 0, 300.0, 300.0).unwrap());
    for f in read_form(data, &Limits::default())
        .unwrap()
        .to_model_fields()
    {
        m.fields.push(Entry::existing((4, 0), f));
    }
    m
}

fn set(v: &str) -> Op {
    Op::SetFieldValue {
        index: 0,
        value: v.into(),
    }
}

#[test]
fn form_undo_edit_save_reload_then_undo_back_to_saved_value() {
    let data = pdf();
    let mut m = model(&data);
    let mut h = History::new();
    h.apply(&mut m, set("new")).unwrap();
    let saved =
        save_form_values(&data, &m.field_values_to_save(), FONT, &Limits::default()).unwrap();
    assert_eq!(model(&saved).fields[0].value.value, "new");

    // 保存後に読み直したモデルでもう一度記入し、戻すと保存済みの値に戻る。
    let mut m2 = model(&saved);
    let mut h2 = History::new();
    h2.apply(&mut m2, set("newer")).unwrap();
    assert_eq!(m2.field_values_to_save(), vec![("f", "newer")]);
    h2.undo(&mut m2).unwrap();
    assert_eq!(m2.fields[0].value.value, "new");
    assert!(m2.field_values_to_save().is_empty());
    h2.redo(&mut m2).unwrap();
    assert_eq!(m2.fields[0].value.value, "newer");
}
