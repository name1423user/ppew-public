//! フォームの記入の追記保存（PD-M3-3b）。見本は自作。

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

#[path = "fixtures.rs"]
mod fx;

use lopdf::{Document, Object};
use ppew_pdfcore::form::read_form;
use ppew_pdfcore::load::{Limits, open_lopdf};
use ppew_pdfcore::model::MAX_VALUE_LEN;
use ppew_pdfcore::save::{SaveError, save_form_values};

static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

const R: &str = "/Rect [10 10 150 30] /P 3 0 R /F 4";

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

fn sample() -> Vec<u8> {
    let o = |s: &str| s.to_string();
    build(&[
        o(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R 6 0 R 7 0 R 10 0 R 11 0 R 13 0 R 14 0 R 15 0 R 16 0 R] /DA (/Helv 0 Tf 0 g) /NeedAppearances false /CO [13 0 R] >> >>",
        ),
        o("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        o(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R 5 0 R 6 0 R 8 0 R 9 0 R 10 0 R 11 0 R 13 0 R 14 0 R 15 0 R 16 0 R] >>",
        ),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (t) /V (old) /DA (/Helv 10 Tf 1 0 0 rg) /Q 1 /MK << /BG [0.9] /BC [0] >> {R} >>"
        ),
        o(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (m) /Ff 4096 /Rect [10 40 60 100] /P 3 0 R >>",
        ),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Btn /T (c) /V /Off /AS /Off /AP << /N << /On 12 0 R /Off 12 0 R >> >> {R} >>"
        ),
        o("<< /FT /Btn /Ff 32768 /T (r) /V /Off /Kids [8 0 R 9 0 R] >>"),
        format!(
            "<< /Type /Annot /Subtype /Widget /Parent 7 0 R /AS /Off /AP << /N << /a 12 0 R /Off 12 0 R >> >> {R} >>"
        ),
        format!(
            "<< /Type /Annot /Subtype /Widget /Parent 7 0 R /AS /Off /AP << /N << /b 12 0 R /Off 12 0 R >> >> {R} >>"
        ),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Ch /Ff 131072 /T (p) /Opt [(x) [(e) (Eee)]] {R} >>"
        ),
        format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T (ro) /Ff 1 /V (fixed) {R} >>"),
        o("<< /Type /XObject /Subtype /Form /BBox [0 0 1 1] /Length 0 >>\nstream\n\nendstream"),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (calc) /V (7) /AA << /C << /S /JavaScript /JS (event.value=1+1) >> >> {R} >>"
        ),
        format!("<< /Type /Annot /Subtype /Widget /FT /Btn /Ff 65536 /T (btn) {R} >>"),
        format!("<< /Type /Annot /Subtype /Widget /FT /Sig /T (sig) {R} >>"),
        o(
            "<< /Type /Annot /Subtype /Widget /FT /Ch /Ff 0 /T (l) /Opt [(a) (b)] /V (a) /Rect [10 110 100 190] /P 3 0 R >>",
        ),
    ])
}

fn save(vals: &[(&str, &str)]) -> Result<Vec<u8>, SaveError> {
    save_form_values(&sample(), vals, FONT, &Limits::default())
}

fn value(data: &[u8], name: &str) -> String {
    let i = read_form(data, &Limits::default()).unwrap();
    i.fields
        .iter()
        .find(|f| f.name == name)
        .unwrap()
        .value
        .clone()
}

fn obj(d: &Document, n: u32) -> lopdf::Dictionary {
    d.get_dictionary((n, 0)).unwrap().clone()
}

#[test]
fn acroform_text_value_and_appearance() {
    let src = sample();
    let out = save(&[("t", "Hello (1)")]).unwrap();
    assert_eq!(&out[..src.len()], &src[..], "元のバイト列が先頭に残る");
    assert_eq!(value(&out, "t"), "Hello (1)");
    let d = open_lopdf(&out, "", &Limits::default()).unwrap();
    let w = obj(&d, 4);
    let ap = w.get(b"AP").unwrap().as_dict().unwrap();
    let n = ap.get(b"N").unwrap().as_reference().unwrap();
    let s = d.get_object(n).unwrap().as_stream().unwrap();
    let c = String::from_utf8(s.decompressed_content().unwrap_or(s.content.clone())).unwrap();
    assert!(c.contains("1 0 0 rg") && c.contains("10.000 Tf"), "{c}");
    assert!(c.contains("0.900 g"), "背景: {c}");
    // /NeedAppearances は false のまま、計算は触らない
    let acro = d
        .catalog()
        .unwrap()
        .get(b"AcroForm")
        .unwrap()
        .as_dict()
        .unwrap()
        .clone();
    assert_eq!(
        acro.get(b"NeedAppearances").unwrap(),
        &Object::Boolean(false)
    );
}

#[test]
fn acroform_japanese_is_utf16_and_embeds_font() {
    let out = save(&[("t", "日本語のテスト")]).unwrap();
    assert_eq!(value(&out, "t"), "日本語のテスト");
    let d = open_lopdf(&out, "", &Limits::default()).unwrap();
    let raw = obj(&d, 4);
    let Object::String(v, _) = raw.get(b"V").unwrap() else {
        panic!()
    };
    assert_eq!(&v[..2], &[0xFE, 0xFF]);
    assert!(
        String::from_utf8_lossy(&out).contains("/Type0"),
        "部分化フォントが入る"
    );
}

#[test]
fn acroform_multiline_wraps() {
    let out = save(&[("m", "a\nb\ncccccccccccccccccccccccccccccccccccc")]).unwrap();
    assert_eq!(
        value(&out, "m"),
        "a\nb\ncccccccccccccccccccccccccccccccccccc"
    );
}

#[test]
fn acroform_check_and_radio() {
    let out = save(&[("c", "Yes"), ("r", "b")]).unwrap();
    let d = open_lopdf(&out, "", &Limits::default()).unwrap();
    assert_eq!(obj(&d, 6).get(b"AS").unwrap().as_name().unwrap(), b"On");
    assert_eq!(obj(&d, 6).get(b"V").unwrap().as_name().unwrap(), b"On");
    assert_eq!(obj(&d, 7).get(b"V").unwrap().as_name().unwrap(), b"b");
    assert_eq!(obj(&d, 8).get(b"AS").unwrap().as_name().unwrap(), b"Off");
    assert_eq!(obj(&d, 9).get(b"AS").unwrap().as_name().unwrap(), b"b");
    assert_eq!(value(&out, "r"), "b");
    let off = save(&[("c", "Off")]).unwrap();
    assert_eq!(value(&off, "c"), "Off");
    assert_eq!(save(&[("r", "zzz")]).map(drop), Err(SaveError::Invalid));
    assert_eq!(save(&[("c", "maybe")]).map(drop), Err(SaveError::Invalid));
}

#[test]
fn acroform_choice_checks_options() {
    let out = save(&[("p", "e"), ("l", "b")]).unwrap();
    assert_eq!(value(&out, "p"), "e");
    assert_eq!(value(&out, "l"), "b");
    assert_eq!(save(&[("p", "Eee")]).map(drop), Err(SaveError::Invalid));
    assert_eq!(save(&[("l", "zz")]).map(drop), Err(SaveError::Invalid));
}

#[test]
fn acroform_rejects_bad_targets() {
    assert_eq!(save(&[("ro", "x")]).map(drop), Err(SaveError::ReadOnly));
    assert_eq!(save(&[("none", "x")]).map(drop), Err(SaveError::NoField));
    assert_eq!(save(&[("sig", "x")]).map(drop), Err(SaveError::NoField));
    assert_eq!(save(&[("btn", "x")]).map(drop), Err(SaveError::Invalid));
}

#[test]
fn acroform_value_length_limit_is_exact() {
    let ok = "a".repeat(MAX_VALUE_LEN);
    assert!(save(&[("t", &ok)]).is_ok());
    let over = "a".repeat(MAX_VALUE_LEN + 1);
    assert_eq!(save(&[("t", &over)]).map(drop), Err(SaveError::Invalid));
}

#[test]
fn acroform_does_not_run_or_touch_calculation() {
    let out = save(&[("t", "x")]).unwrap();
    assert_eq!(value(&out, "calc"), "7", "計算つきの欄は再計算しない");
    let out2 = save(&[("calc", "99")]).unwrap();
    assert_eq!(value(&out2, "calc"), "99", "書いた通りに保存する");
    let d = open_lopdf(&out2, "", &Limits::default()).unwrap();
    assert!(obj(&d, 13).has(b"AA"));
    let acro = d
        .catalog()
        .unwrap()
        .get(b"AcroForm")
        .unwrap()
        .as_dict()
        .unwrap()
        .clone();
    assert!(acro.has(b"CO"));
}

#[test]
fn acroform_pdftotext_and_pdftoppm() {
    let dir = std::env::temp_dir().join(format!("ppew-acroform-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = save(&[("t", "Hello"), ("m", "日本語")]).unwrap();
    let pdf = dir.join("a.pdf");
    std::fs::write(&pdf, &out).unwrap();
    if let Some(t) = fx::pdftotext(&pdf) {
        assert!(t.contains("Hello") && t.contains("日本語"), "{t}");
    }
    let img = dir.join("img");
    if let Ok(r) = std::process::Command::new("pdftoppm")
        .args(["-r", "72", "-f", "1", "-l", "1", "-singlefile"])
        .arg(&pdf)
        .arg(&img)
        .output()
    {
        assert!(r.status.success());
        assert!(dir.join("img.ppm").exists());
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn acroform_widget_reports_rotation_and_appearance() {
    let data = String::from_utf8(sample())
        .unwrap()
        .replace("/BG [0.9]", "/R -90 /BG [0.9]")
        .into_bytes();
    let info = read_form(&data, &Limits::default()).unwrap();
    let widget = |n: &str| {
        let f = info.fields.iter().find(|f| f.name == n).unwrap();
        (f.widgets[0].rotation, f.widgets[0].has_appearance)
    };
    assert_eq!(widget("t"), (270, false));
    assert_eq!(widget("c"), (0, true));
}
