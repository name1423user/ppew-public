//! form.rs の値の固定（PD-M3-3e-a、D-052）。上限・継承・/Ff のビット・ページの引き当て・追加の公開項目。見本は自作。

use lopdf::encryption::crypt_filters::{Aes128CryptFilter, CryptFilter};
use lopdf::{EncryptionState, EncryptionVersion, Permissions, dictionary};
use ppew_pdfcore::form::{FormInfo, FormOptions, form_info, read_form, read_form_with_password};
use ppew_pdfcore::load::{Limit, Limits, OpenError, PasswordError, open_lopdf};
use std::collections::BTreeMap;
use std::sync::Arc;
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

fn read(fields: &[(u32, &str)], roots: &str) -> FormInfo {
    read_form(&build(fields, roots, "", ""), &Limits::default()).expect("read")
}

#[test]
fn form_values_nesting_limit_comes_from_limits() {
    // 深さ 3 の木（節 10 → 11 → 12）。上限 3 はちょうど通り、2 は超える。
    let f = [
        (10, "<< /T (a) /Kids [11 0 R] >>"),
        (11, "<< /T (b) /Kids [12 0 R] >>"),
        (12, "<< /T (c) /FT /Tx >>"),
    ];
    let d = build(&f, "10 0 R", "", "");
    let lim = |n| Limits {
        max_nesting_depth: n,
        ..Limits::default()
    };
    assert_eq!(read_form(&d, &lim(3)).expect("ok").fields.len(), 1);
    assert!(matches!(
        read_form(&d, &lim(2)),
        Err(OpenError::TooLarge(Limit::Nesting))
    ));
}

#[test]
fn form_values_read_with_password_reads_the_fields() {
    let mut doc = lopdf::Document::with_version("1.7");
    let pages = doc.new_object_id();
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages,
        "MediaBox" => vec![0.into(), 0.into(), 9.into(), 9.into()],
    });
    doc.objects.insert(
        pages,
        dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into(),
    );
    let fld = doc.add_object(dictionary! {
        "FT" => "Tx", "T" => lopdf::Object::string_literal("name"),
        "V" => lopdf::Object::string_literal("secret"),
    });
    let root = doc.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => pages,
        "AcroForm" => dictionary! { "Fields" => vec![fld.into()] },
    });
    doc.trailer.set("Root", root);
    let id = lopdf::Object::string_literal("0123456789abcdef");
    doc.trailer.set("ID", vec![id.clone(), id]);
    let state = EncryptionState::try_from(EncryptionVersion::V4 {
        document: &doc,
        encrypt_metadata: true,
        crypt_filters: BTreeMap::from([(
            b"StdCF".to_vec(),
            Arc::new(Aes128CryptFilter) as Arc<dyn CryptFilter>,
        )]),
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: "owner",
        user_password: "user",
        permissions: Permissions::all(),
    })
    .expect("state");
    doc.encrypt(&state).expect("encrypt");
    let mut data = Vec::new();
    doc.save_to(&mut data).expect("save");

    let i = read_form_with_password(&data, Zeroizing::new("user".into()), &Limits::default())
        .expect("open");
    assert_eq!(i.fields.len(), 1);
    assert_eq!(i.fields[0].name, "name");
    assert_eq!(i.fields[0].value, "secret");
    assert!(matches!(
        read_form_with_password(&data, Zeroizing::new("bad".into()), &Limits::default()),
        Err(PasswordError::Wrong)
    ));
}

#[test]
fn form_values_reference_chain_nodes_are_tracked_by_the_referencing_id() {
    // 10 は「11 への参照」だけの物。根に 10 と 11 を並べても同じ欄の重複扱い（循環）にしない。
    let i = read(
        &[(10, "11 0 R"), (11, "<< /T (a) /FT /Tx >>")],
        "10 0 R 11 0 R",
    );
    // 同じ名前なので1つの欄にまとまる（ウィジェットは2つとも残る）。
    assert_eq!((i.fields.len(), i.warnings), (1, 0));
    assert_eq!(i.fields[0].widgets.len(), 2);
}

#[test]
fn form_values_unnamed_fields_count_one_warning_each() {
    let i = read(
        &[
            (10, "<< /FT /Tx >>"),
            (11, "<< /FT /Tx >>"),
            (12, "<< /FT /Tx /T (ok) >>"),
        ],
        "10 0 R 11 0 R 12 0 R",
    );
    assert_eq!((i.fields.len(), i.warnings), (1, 2));
}

#[test]
fn form_values_widget_page_comes_from_the_page_annots() {
    // 子のウィジェットは /P なし。ページ 2（番号 1）の /Annots から引く。
    let f = [
        (10, "<< /FT /Tx /T (a) /Kids [11 0 R 12 0 R] >>"),
        (11, "<< /Subtype /Widget /Rect [0 0 1 1] >>"),
        (12, "<< /Subtype /Widget /Rect [2 2 3 3] >>"),
    ];
    let i = read_form(&build(&f, "10 0 R", "11 0 R", "12 0 R"), &Limits::default()).expect("read");
    let p: Vec<_> = i.fields[0].widgets.iter().map(|w| w.page).collect();
    assert_eq!(p, [Some(0), Some(1)]);
}

#[test]
fn form_values_ff_bits_are_read_one_by_one() {
    let one = |ff: i64| {
        read(&[(10, &format!("<< /FT /Tx /T (a) /Ff {ff} >>"))], "10 0 R")
            .fields
            .remove(0)
    };
    let f0 = one(0);
    assert!(!f0.read_only && !f0.required && !f0.multiline);
    let f1 = one(1);
    assert!(f1.read_only && !f1.required && !f1.multiline);
    let f2 = one(2);
    assert!(!f2.read_only && f2.required && !f2.multiline);
    let f13 = one(1 << 12);
    assert!(!f13.read_only && !f13.required && f13.multiline);
    let f_other = one(1 << 11);
    assert!(!f_other.multiline);
}

#[test]
fn form_values_max_len_is_inherited() {
    let i = read(
        &[
            (10, "<< /T (p) /FT /Tx /MaxLen 5 /Kids [11 0 R 12 0 R] >>"),
            (11, "<< /T (a) >>"),
            (12, "<< /T (b) /MaxLen 9 >>"),
            (13, "<< /T (c) /FT /Tx >>"),
        ],
        "10 0 R 13 0 R",
    );
    let m: Vec<_> = i
        .fields
        .iter()
        .map(|f| (f.name.as_str(), f.max_len))
        .collect();
    assert_eq!(m, [("p.a", Some(5)), ("p.b", Some(9)), ("c", None)]);
}

#[test]
fn form_values_on_name_skips_off() {
    let i = read(
        &[
            (
                10,
                "<< /FT /Btn /T (c) /AP << /N << /Off 20 0 R /Yes 20 0 R >> >> >>",
            ),
            (11, "<< /FT /Btn /T (n) /AP << /N << /Off 20 0 R >> >> >>"),
            (12, "<< /FT /Btn /T (x) >>"),
        ],
        "10 0 R 11 0 R 12 0 R",
    );
    let on: Vec<_> = i.fields.iter().map(|f| f.widgets[0].on.clone()).collect();
    assert_eq!(on, [Some("Yes".to_string()), None, None]);
}

fn options(max_value_bytes: usize) -> FormOptions {
    FormOptions {
        max_value_bytes,
        ..FormOptions::default()
    }
}

fn value_err(max: usize) -> Result<FormInfo, OpenError> {
    let d = build(
        &[(10, "<< /FT /Ch /T (a) /V [(ab) (cde)] >>")],
        "10 0 R",
        "",
        "",
    );
    let doc = open_lopdf(&d, "", &Limits::default()).expect("open");
    form_info(&doc, &options(max))
}

#[test]
fn form_values_array_value_total_limit_exact_and_over() {
    assert_eq!(value_err(5).expect("exact").fields[0].value, "ab\ncde");
    // 4 は合計 5 を 1 つ超える。
    assert!(matches!(value_err(4), Err(OpenError::TooLarge(_))));
    // 2 は 1 つ目（長さ 2）はちょうど、2 つ目で大きく超える（== では見逃す）。
    assert!(matches!(value_err(2), Err(OpenError::TooLarge(_))));
}

fn chain(n: u32) -> Vec<u8> {
    let names = ["a", "b", "c", "d", "e"];
    let mut f: Vec<(u32, String)> = Vec::new();
    for i in 0..n {
        let kids = if i + 1 < n {
            format!("/Kids [{} 0 R]", 11 + i)
        } else {
            "/FT /Tx /Rect [1 1 5 5] /P 3 0 R".to_string()
        };
        f.push((10 + i, format!("<< /T ({}) {kids} >>", names[i as usize])));
    }
    let refs: Vec<(u32, &str)> = f.iter().map(|(n, s)| (*n, s.as_str())).collect();
    build(&refs, "10 0 R", &format!("{} 0 R", 9 + n), "")
}

fn nest(n: usize) -> Limits {
    Limits {
        max_nesting_depth: n,
        ..Limits::default()
    }
}

#[test]
fn form_values_nesting_limit_is_not_the_default() {
    // 既定（64）より大きい上限・小さい上限の両方が form に効く。
    let d = chain(4);
    assert!(read_form(&d, &nest(4)).is_ok());
    assert!(matches!(
        read_form(&d, &nest(3)),
        Err(OpenError::TooLarge(Limit::Nesting))
    ));
}

#[test]
fn form_values_fill_depth_limit_exact_and_over() {
    use ppew_pdfcore::save::{SaveError, save_form_values};
    static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");
    let ok = save_form_values(&chain(3), &[("a.b.c", "x")], FONT, &nest(3));
    assert!(ok.is_ok(), "{:?}", ok.err());
    let over = save_form_values(&chain(4), &[("a.b.c.d", "x")], FONT, &nest(3));
    assert!(matches!(
        over,
        Err(SaveError::Open(OpenError::TooLarge(Limit::Nesting)))
    ));
}
