//! 値の数が上限を超える大きな文書（タグ付き・欄の多いフォーム）の、欄と注釈の読み書き。見本は自作。

use ppew_pdfcore::form::read_form;
use ppew_pdfcore::load::{Limit, Limits, OpenError, open_lopdf};
use ppew_pdfcore::save::{SaveError, load_annotations, save_changes, save_form_values};

static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

fn build(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes(),
    );
    out
}

/// 欄1つ（4）と四角の注釈1つ（5）と、構造の節 `elems` 個。
fn tagged(elems: usize) -> Vec<u8> {
    let mut v = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [4 0 R 5 0 R] >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (f) /Rect [0 0 100 20] >>".to_string(),
        "<< /Type /Annot /Subtype /Square /Rect [10 50 60 90] /C [1 0 0] >>".to_string(),
    ];
    v.extend(
        (0..elems).map(|i| format!("<< /Type /StructElem /S /P /P 1 0 R /K [{i} {i} {i} {i}] >>")),
    );
    build(&v)
}

/// 上限を超える文書でも欄と注釈を読み、記入し、注釈を消せる。全部を読む `open_lopdf` は今までどおり断る。
#[test]
fn a_tagged_document_over_the_value_limit_keeps_fields_and_annotations() {
    let data = tagged(5000);
    let limits = Limits {
        max_values: 20_000,
        ..Limits::default()
    };
    assert_eq!(
        open_lopdf(&data, "", &limits).map(drop),
        Err(OpenError::TooLarge(Limit::Values))
    );
    assert_eq!(read_form(&data, &limits).unwrap().fields.len(), 1);
    let mut list = load_annotations(&data, &limits).unwrap();
    assert_eq!(list.len(), 1);
    let out = save_form_values(&data, &[("f", "typed")], FONT, &limits).unwrap();
    assert_eq!(read_form(&out, &limits).unwrap().fields[0].value, "typed");
    let mut model = ppew_pdfcore::model::Model::default();
    list[0].change = ppew_pdfcore::model::Change::Deleted;
    model.annotations = list;
    let out = save_changes(&out, &model, &limits).unwrap();
    assert!(load_annotations(&out, &limits).unwrap().is_empty());
}

/// 残す物だけで上限を超える文書は、今までどおり断る（上限は外さない）。
#[test]
fn the_value_limit_still_applies_to_what_is_kept() {
    let data = tagged(0);
    let limits = Limits {
        max_values: 30,
        ..Limits::default()
    };
    assert_eq!(
        read_form(&data, &limits).map(drop),
        Err(OpenError::TooLarge(Limit::Values))
    );
    assert!(matches!(
        load_annotations(&data, &limits),
        Err(SaveError::Open(OpenError::TooLarge(Limit::Values)))
    ));
}

/// 1万欄（見た目のストリーム付き）の文書は、既定の上限で読める。
#[test]
fn ten_thousand_fields_are_read_with_the_default_limits() {
    const N: usize = 10_000;
    let refs: String = (0..N).map(|i| format!("{} 0 R ", 4 + 2 * i)).collect();
    let mut v = vec![
        format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{refs}] >> >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Annots [{refs}] >>"),
    ];
    for i in 0..N {
        v.push(format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (f{i}) /F 4 /P 3 0 R /Rect [0 0 100 20] \
             /DA (/Helv 10 Tf 0 g) /MK << /BC [0 0 0] /BG [1 1 1] >> /BS << /W 1 /S /S >> \
             /AP << /N {} 0 R >> >>",
            5 + 2 * i
        ));
        v.push(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 100 20] /Matrix [1 0 0 1 0 0] \
             /Resources << /ProcSet [/PDF /Text] /Font << /Helv 1 0 R >> >> /Length 8 >>\n\
             stream\n0 0 m S\n\nendstream"
                .to_string(),
        );
    }
    let data = build(&v);
    let limits = Limits::default();
    assert!(open_lopdf(&data, "", &limits).is_err(), "上限を超える見本");
    assert_eq!(read_form(&data, &limits).unwrap().fields.len(), N);
}
