//! 署名欄の列挙（PD-M4-1b）。見本は自作。署名つきの欄は署名のテスト（signature.rs）でも確かめる。

use ppew_pdfcore::load::{Limit, Limits, OpenError};
use ppew_pdfcore::sign::{list_signature_fields, list_signature_fields_with_password};
use zeroize::Zeroizing;

/// 1 番 Catalog、2 番 Pages（ページは 3 番と 4 番）。欄は 10 番から。
fn build(fields: &[(u32, &str)], roots: &str, annots3: &str, annots4: &str) -> Vec<u8> {
    let mut o: Vec<(u32, String)> = vec![
        (
            1,
            format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{roots}] >> >>"),
        ),
        (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into()),
        (
            3,
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Annots [{annots3}] >>"),
        ),
        (
            4,
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Annots [{annots4}] >>"),
        ),
    ];
    o.extend(fields.iter().map(|(n, b)| (*n, (*b).to_string())));
    let mut out = b"%PDF-1.7\n".to_vec();
    let size = o.iter().map(|(n, _)| *n).max().unwrap_or(0) as usize + 1;
    let mut offs = vec![0usize; size];
    for (n, b) in &o {
        offs[*n as usize] = out.len();
        out.extend(format!("{n} 0 obj\n{b}\nendobj\n").bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
    for off in &offs[1..] {
        if *off == 0 {
            out.extend(b"0000000000 65535 f \n");
        } else {
            out.extend(format!("{off:010} 00000 n \n").bytes());
        }
    }
    out.extend(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes(),
    );
    out
}

const SIGDICT: &str = "<< /Type /Sig /Filter /Adobe.PPKLite /ByteRange [0 0 0 0] /Contents <00> >>";

fn fields() -> Vec<(u32, &'static str)> {
    vec![
        // a（親）→ a.b（未署名・ページ0・座標が逆）、a.c（署名済・ページ1・/V は間接）
        (10, "<< /T (a) /Kids [11 0 R 12 0 R] >>"),
        (
            11,
            "<< /T (b) /FT /Sig /Subtype /Widget /P 3 0 R /Rect [200 100 100 50] >>",
        ),
        (
            12,
            "<< /T (c) /FT /Sig /Subtype /Widget /P 4 0 R /Rect [10 20 30 40] /V 20 0 R >>",
        ),
        // 署名欄ではない欄は入らない
        (13, "<< /T (txt) /FT /Tx /V (x) >>"),
        // d: 欄に /FT があり、ウィジェット（/T なし）が子。ページは /Annots から引く。/V は直接の辞書
        (
            14,
            "<< /T (d) /FT /Sig /Kids [15 0 R] /V << /Type /Sig >> >>",
        ),
        (15, "<< /Subtype /Widget /Rect [1 2 3 4] >>"),
        // 壊れた参照
        (16, "<< /T (e) /FT /Sig /V 99 0 R >>"),
        (20, SIGDICT),
    ]
}

const ROOTS: &str = "10 0 R 13 0 R 14 0 R 99 0 R 16 0 R";

#[test]
fn signature_fields_are_listed_with_page_rect_and_state() {
    let d = build(&fields(), ROOTS, "", "15 0 R");
    let v = list_signature_fields(&d, &Limits::default()).unwrap();
    let got: Vec<_> = v
        .iter()
        .map(|f| (f.name.as_str(), f.page, f.rect, f.signed, f.value_ref))
        .collect();
    assert_eq!(
        got,
        [
            ("a.b", 0, [100.0, 50.0, 200.0, 100.0], false, None),
            ("a.c", 1, [10.0, 20.0, 30.0, 40.0], true, Some((20, 0))),
            ("d", 1, [1.0, 2.0, 3.0, 4.0], true, None),
            // 参照が切れた /V は未署名。widget は自分自身（ページ・座標は不明）
            ("e", 0, [0.0; 4], false, None),
        ]
    );
    let with_pw = list_signature_fields_with_password(
        &d,
        Zeroizing::new("x".to_string()),
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(with_pw, v);
}

#[test]
fn signature_fields_none_without_acroform_and_garbage_is_an_error() {
    let d = ppew_pdfcore_fixture_without_form();
    assert!(
        list_signature_fields(&d, &Limits::default())
            .unwrap()
            .is_empty()
    );
    assert!(list_signature_fields(b"junk", &Limits::default()).is_err());
}

fn ppew_pdfcore_fixture_without_form() -> Vec<u8> {
    build(&[], "", "", "")
}

#[test]
fn signature_fields_cycles_are_skipped() {
    let f = [(10, "<< /T (x) /FT /Sig /Kids [10 0 R] >>")];
    let d = build(&f, "10 0 R 10 0 R", "", "");
    assert!(
        list_signature_fields(&d, &Limits::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn signature_fields_count_limit_is_exact() {
    let f: Vec<(u32, &str)> = (10..13).map(|n| (n, "<< /T (s) /FT /Sig >>")).collect();
    let d = build(&f, "10 0 R 11 0 R 12 0 R", "", "");
    let lim = |n| Limits {
        max_signatures: n,
        ..Limits::default()
    };
    assert_eq!(list_signature_fields(&d, &lim(3)).unwrap().len(), 3);
    assert_eq!(
        list_signature_fields(&d, &lim(2)).unwrap_err(),
        OpenError::TooLarge(Limit::Objects)
    );
}

#[test]
fn signature_fields_depth_and_name_limits_are_exact() {
    let f = [
        (10, "<< /T (a) /Kids [11 0 R] >>"),
        (11, "<< /T (b) /Kids [12 0 R] >>"),
        (12, "<< /T (c) /FT /Sig >>"),
    ];
    let d = build(&f, "10 0 R", "", "");
    let lim = |n| Limits {
        max_nesting_depth: n,
        ..Limits::default()
    };
    assert_eq!(list_signature_fields(&d, &lim(3)).unwrap().len(), 1);
    assert_eq!(
        list_signature_fields(&d, &lim(2)).unwrap_err(),
        OpenError::TooLarge(Limit::Nesting)
    );
    // 名前は1024バイトちょうどまで。
    let name = |n: usize| format!("<< /T ({}) /FT /Sig >>", "n".repeat(n));
    let ok = name(1024);
    let ng = name(1025);
    let l = Limits::default();
    let d = build(&[(10, ok.as_str())], "10 0 R", "", "");
    assert_eq!(list_signature_fields(&d, &l).unwrap()[0].name.len(), 1024);
    let d = build(&[(10, ng.as_str())], "10 0 R", "", "");
    assert_eq!(
        list_signature_fields(&d, &l).unwrap_err(),
        OpenError::TooLarge(Limit::NameLength)
    );
}
