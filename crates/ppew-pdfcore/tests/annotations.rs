//! マーカー・下線・取り消し線の追記保存（PD-M3-2a）。見本は自作。

#![allow(dead_code)]

#[path = "fixtures.rs"]
mod fx;

use lopdf::{Dictionary, Document, Object};
use ppew_pdfcore::load::{Limits, open_hayro, open_lopdf};
use ppew_pdfcore::save::{Annotation, AnnotationKind, MAX_MARKUP_LINES, SaveError, append_markup};

fn ann(kind: AnnotationKind) -> Annotation {
    Annotation {
        kind,
        page: 0,
        rect: [0.0; 4],
        contents: String::new(),
        color: [1.0, 0.0, 0.0],
    }
}

const LINES: [[f32; 4]; 2] = [[72.0, 700.0, 300.0, 712.0], [72.0, 686.0, 200.0, 698.0]];

fn last_annot(d: &Document) -> Dictionary {
    let id = d.get_pages()[&1];
    Dictionary::clone(d.get_page_annotations(id).unwrap().last().unwrap())
}

fn nums(o: &Object) -> Vec<f64> {
    o.as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_float().unwrap() as f64)
        .collect()
}

fn save(kind: AnnotationKind, opacity: f32) -> (Vec<u8>, Vec<u8>) {
    let original = fx::text_en();
    let saved = append_markup(&original, &ann(kind), &LINES, opacity, &Limits::default()).unwrap();
    (original, saved)
}

#[test]
fn annotations_markup_kinds_have_quadpoints_ap_and_keep_original_bytes() {
    for (kind, name) in [
        (AnnotationKind::Highlight, "Highlight"),
        (AnnotationKind::Underline, "Underline"),
        (AnnotationKind::StrikeOut, "StrikeOut"),
    ] {
        let (original, saved) = save(kind, 0.5);
        assert_eq!(&saved[..original.len()], &original[..], "追記保存");
        open_hayro(saved.clone(), "", &Limits::default()).unwrap();
        let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
        let a = last_annot(&d);
        assert_eq!(
            a.get(b"Subtype").unwrap().as_name().unwrap(),
            name.as_bytes()
        );
        assert_eq!(a.get(b"F").unwrap().as_i64().unwrap(), 4);
        assert_eq!(nums(a.get(b"C").unwrap()), vec![1.0, 0.0, 0.0]);
        assert_eq!(a.get(b"CA").unwrap().as_float().unwrap(), 0.5);
        // 左上・右上・左下・右下の順、2行
        let q = nums(a.get(b"QuadPoints").unwrap());
        assert_eq!(q.len(), 16);
        assert_eq!(
            &q[..8],
            &[72.0, 712.0, 300.0, 712.0, 72.0, 700.0, 300.0, 700.0]
        );
        assert_eq!(&q[8..12], &[72.0, 698.0, 200.0, 698.0]);
        let rect = nums(a.get(b"Rect").unwrap());
        assert_eq!(rect, vec![72.0, 686.0, 300.0, 712.0]);
        // 外観
        let ap = a.get(b"AP").unwrap().as_dict().unwrap();
        let n = ap.get(b"N").unwrap().as_reference().unwrap();
        let st = d.get_object(n).unwrap().as_stream().unwrap();
        assert_eq!(st.dict.get(b"Subtype").unwrap().as_name().unwrap(), b"Form");
        let content = String::from_utf8(st.content.clone()).unwrap();
        let gs = st
            .dict
            .get(b"Resources")
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"ExtGState")
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"GS")
            .unwrap()
            .as_dict()
            .unwrap();
        if kind == AnnotationKind::Highlight {
            assert_eq!(gs.get(b"BM").unwrap().as_name().unwrap(), b"Multiply");
            assert_eq!(content.matches(" re f").count(), 2);
            assert!(content.contains("1.000 0.000 0.000 rg"));
        } else {
            assert_eq!(content.matches(" l S").count(), 2);
            assert!(content.contains("1.000 0.000 0.000 RG"));
        }
        assert_eq!(gs.get(b"ca").unwrap().as_float().unwrap(), 0.5);
    }
}

#[test]
fn annotations_underline_is_below_and_strikeout_is_mid_line() {
    let y = |kind| {
        let (_, saved) = save(kind, 1.0);
        let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
        let a = last_annot(&d);
        let n = a.get(b"AP").unwrap().as_dict().unwrap().get(b"N").unwrap();
        let st = d
            .get_object(n.as_reference().unwrap())
            .unwrap()
            .as_stream()
            .unwrap();
        String::from_utf8(st.content.clone()).unwrap()
    };
    assert!(y(AnnotationKind::Underline).contains(" 700.360 m"));
    assert!(y(AnnotationKind::StrikeOut).contains(" 706.000 m"));
}

#[test]
fn annotations_markup_rejects_bad_values_and_checks_limits() {
    let data = fx::text_en();
    let l = Limits::default();
    let h = ann(AnnotationKind::Highlight);
    let bad = |lines: &[[f32; 4]], op: f32| append_markup(&data, &h, lines, op, &l);
    assert_eq!(bad(&[], 1.0), Err(SaveError::Invalid));
    assert_eq!(
        bad(&[[0.0, 0.0, f32::NAN, 1.0]], 1.0),
        Err(SaveError::Invalid)
    );
    assert_eq!(
        bad(&[[0.0, 0.0, f32::INFINITY, 1.0]], 1.0),
        Err(SaveError::Invalid)
    );
    assert_eq!(bad(&LINES, 1.1), Err(SaveError::Invalid));
    assert_eq!(bad(&LINES, -0.1), Err(SaveError::Invalid));
    assert_eq!(bad(&LINES, f32::NAN), Err(SaveError::Invalid));
    assert!(bad(&LINES, 0.0).is_ok());
    assert!(bad(&LINES, 1.0).is_ok());
    let mut c = h.clone();
    c.color = [1.5, 0.0, 0.0];
    assert_eq!(
        append_markup(&data, &c, &LINES, 1.0, &l),
        Err(SaveError::Invalid)
    );
    // 種類がマーカー系でない
    let note = ann(AnnotationKind::Note);
    assert_eq!(
        append_markup(&data, &note, &LINES, 1.0, &l),
        Err(SaveError::Invalid)
    );
    // 行数の上限: ちょうどは通り、1つ超えは断る
    let many = vec![[0.0, 0.0, 10.0, 10.0]; MAX_MARKUP_LINES];
    assert!(bad(&many, 1.0).is_ok());
    let over = vec![[0.0, 0.0, 10.0, 10.0]; MAX_MARKUP_LINES + 1];
    assert_eq!(bad(&over, 1.0), Err(SaveError::Invalid));
}

#[test]
fn annotations_markup_appears_in_pdftoppm_image() {
    let dir = std::env::temp_dir().join(format!("ppew-annots-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (_, saved) = save(AnnotationKind::Highlight, 1.0);
    let pdf = dir.join("a.pdf");
    std::fs::write(&pdf, &saved).unwrap();
    let out = dir.join("img");
    let Ok(r) = std::process::Command::new("pdftoppm")
        .args(["-r", "72", "-f", "1", "-l", "1", "-singlefile"])
        .arg(&pdf)
        .arg(&out)
        .output()
    else {
        return; // ツールが無いときは飛ばす
    };
    assert!(r.status.success());
    let ppm = std::fs::read(dir.join("img.ppm")).unwrap();
    let img = has_red(&ppm);
    std::fs::remove_dir_all(&dir).ok();
    assert!(img, "注釈の赤が画像に出ていない");
}

/// P6（ヘッダ3行）の画素に、赤い画素（マーカー）がある。
fn has_red(ppm: &[u8]) -> bool {
    let mut nl = 0;
    let start = ppm
        .iter()
        .position(|&b| {
            nl += usize::from(b == b'\n');
            nl == 3
        })
        .map_or(ppm.len(), |p| p + 1);
    ppm[start..]
        .as_chunks::<3>()
        .0
        .iter()
        .any(|p| p[0] > 200 && p[1] < 50 && p[2] < 50)
}
