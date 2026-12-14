//! マーカー・下線・取り消し線の追記保存（PD-M3-2a）。見本は自作。

#![allow(dead_code)]

#[path = "fixtures.rs"]
mod fx;

use lopdf::{Dictionary, Document, Object};
use ppew_pdfcore::load::{Limits, open_hayro, open_lopdf};
use ppew_pdfcore::save::{
    Annotation, AnnotationKind, MAX_INK_POINTS, MAX_INK_STROKES, MAX_MARKUP_LINES, SaveError,
    append_annotation, append_freetext, append_ink, append_markup,
};

static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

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

fn ink_strokes() -> Vec<Vec<[f32; 2]>> {
    vec![
        vec![[100.0, 100.0], [150.0, 160.0], [200.0, 100.0]],
        vec![[100.0, 200.0]],
    ]
}

fn ap_content(d: &Document, a: &Dictionary) -> (lopdf::Stream, String) {
    let n = a.get(b"AP").unwrap().as_dict().unwrap().get(b"N").unwrap();
    let st = d
        .get_object(n.as_reference().unwrap())
        .unwrap()
        .as_stream()
        .unwrap()
        .clone();
    let c = String::from_utf8(st.decompressed_content().unwrap_or(st.content.clone())).unwrap();
    (st, c)
}

#[test]
fn annotations_ink_has_inklist_width_opacity_and_ap() {
    let original = fx::text_en();
    let l = Limits::default();
    let saved = append_ink(
        &original,
        &ann(AnnotationKind::Ink),
        &ink_strokes(),
        4.0,
        0.5,
        &l,
    )
    .unwrap();
    assert_eq!(&saved[..original.len()], &original[..]);
    open_hayro(saved.clone(), "", &l).unwrap();
    let d = open_lopdf(&saved, "", &l).unwrap();
    let a = last_annot(&d);
    assert_eq!(a.get(b"Subtype").unwrap().as_name().unwrap(), b"Ink");
    assert_eq!(a.get(b"F").unwrap().as_i64().unwrap(), 4);
    assert_eq!(a.get(b"CA").unwrap().as_float().unwrap(), 0.5);
    let list = a.get(b"InkList").unwrap().as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(
        nums(&list[0]),
        vec![100.0, 100.0, 150.0, 160.0, 200.0, 100.0]
    );
    assert_eq!(nums(&list[1]), vec![100.0, 200.0]);
    assert_eq!(
        nums(a.get(b"Rect").unwrap()),
        vec![98.0, 98.0, 202.0, 202.0]
    );
    assert_eq!(
        a.get(b"BS")
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"W")
            .unwrap()
            .as_float()
            .unwrap(),
        4.0
    );
    let (st, c) = ap_content(&d, &a);
    assert_eq!(
        nums(st.dict.get(b"BBox").unwrap()),
        vec![98.0, 98.0, 202.0, 202.0]
    );
    assert!(c.contains("4.000 w 1 J 1 j"));
    assert!(c.contains("100.000 100.000 m\n150.000 160.000 l\n200.000 100.000 l\nS"));
    // 1点だけの線は点（同じ位置への線）
    assert!(c.contains("100.000 200.000 m\n100.000 200.000 l\nS"));
}

#[test]
fn annotations_ink_rejects_bad_values_and_checks_limits() {
    let data = fx::text_en();
    let l = Limits::default();
    let a = ann(AnnotationKind::Ink);
    let run = |s: &[Vec<[f32; 2]>], w: f32, o: f32| append_ink(&data, &a, s, w, o, &l);
    let one = ink_strokes();
    assert_eq!(run(&[], 1.0, 1.0), Err(SaveError::Invalid));
    assert_eq!(run(&[vec![]], 1.0, 1.0), Err(SaveError::Invalid));
    assert_eq!(
        run(&[vec![[f32::NAN, 0.0]]], 1.0, 1.0),
        Err(SaveError::Invalid)
    );
    assert_eq!(
        run(&[vec![[0.0, f32::INFINITY]]], 1.0, 1.0),
        Err(SaveError::Invalid)
    );
    for w in [0.0, -1.0, f32::NAN, f32::INFINITY, 1000.1] {
        assert_eq!(run(&one, w, 1.0), Err(SaveError::Invalid), "{w}");
    }
    assert!(run(&one, 1000.0, 1.0).is_ok());
    for o in [-0.1, 1.1, f32::NAN] {
        assert_eq!(run(&one, 1.0, o), Err(SaveError::Invalid));
    }
    assert!(run(&one, 1.0, 0.0).is_ok());
    assert_eq!(
        append_ink(&data, &ann(AnnotationKind::Note), &one, 1.0, 1.0, &l),
        Err(SaveError::Invalid)
    );
    // 線数: ちょうど（256 本 x 256 点 = 点数もちょうど）は通り、線が1つ超え・点が1つ超えは断る
    let line = vec![[1.0, 1.0]; MAX_INK_POINTS / MAX_INK_STROKES];
    let mut full = vec![line; MAX_INK_STROKES];
    assert!(run(&full, 1.0, 1.0).is_ok());
    full[0].push([1.0, 1.0]);
    assert_eq!(run(&full, 1.0, 1.0), Err(SaveError::Invalid), "点数");
    let many = vec![vec![[1.0, 1.0]]; MAX_INK_STROKES + 1];
    assert_eq!(run(&many, 1.0, 1.0), Err(SaveError::Invalid), "線数");
    // 文字の長さ
    let mut long = a.clone();
    long.contents = "a".repeat(ppew_pdfcore::model::MAX_VALUE_LEN + 1);
    assert_eq!(
        append_ink(&data, &long, &one, 1.0, 1.0, &l),
        Err(SaveError::Invalid)
    );
}

#[test]
fn annotations_note_is_text_icon_with_ap() {
    let original = fx::text_en();
    let l = Limits::default();
    let mut n = ann(AnnotationKind::Note);
    n.rect = [50.0, 600.0, 70.0, 620.0];
    n.contents = "確認 memo".into();
    n.color = [1.0, 0.9, 0.2];
    let saved = append_annotation(&original, &n, &l).unwrap();
    assert_eq!(&saved[..original.len()], &original[..]);
    open_hayro(saved.clone(), "", &l).unwrap();
    let d = open_lopdf(&saved, "", &l).unwrap();
    let a = last_annot(&d);
    assert_eq!(a.get(b"Subtype").unwrap().as_name().unwrap(), b"Text");
    assert_eq!(a.get(b"Name").unwrap().as_name().unwrap(), b"Note");
    assert!(!a.get(b"Open").unwrap().as_bool().unwrap());
    assert_eq!(a.get(b"F").unwrap().as_i64().unwrap(), 4);
    let c = a.get(b"Contents").unwrap().as_str().unwrap();
    assert_eq!(&c[..2], &[0xFE, 0xFF]);
    let (st, content) = ap_content(&d, &a);
    assert_eq!(
        nums(st.dict.get(b"BBox").unwrap()),
        vec![50.0, 600.0, 70.0, 620.0]
    );
    assert!(content.contains("1.000 0.900 0.200 rg"));
    assert!(content.contains("50.000 600.000 20.000 20.000 re B"));
    assert_eq!(content.matches(" l S").count(), 3);
}

fn freetext(text: &str) -> Annotation {
    let mut a = ann(AnnotationKind::FreeText);
    a.rect = [72.0, 500.0, 400.0, 560.0];
    a.contents = text.into();
    a.color = [0.0, 0.0, 1.0];
    a
}

#[test]
fn annotations_freetext_embeds_font_and_text_is_extractable() {
    let original = fx::text_en();
    let l = Limits::default();
    let a = freetext("Hello FreeText\n日本語の注釈");
    let saved = append_freetext(&original, &a, FONT, "NotoSansJP-Regular", 14.0, &l).unwrap();
    assert_eq!(&saved[..original.len()], &original[..]);
    open_hayro(saved.clone(), "", &l).unwrap();
    let d = open_lopdf(&saved, "", &l).unwrap();
    let an = last_annot(&d);
    assert_eq!(an.get(b"Subtype").unwrap().as_name().unwrap(), b"FreeText");
    assert_eq!(an.get(b"F").unwrap().as_i64().unwrap(), 4);
    let da = String::from_utf8(an.get(b"DA").unwrap().as_str().unwrap().to_vec()).unwrap();
    assert!(da.contains(" 14.000 Tf 0.000 0.000 1.000 rg"), "{da}");
    assert!(an.get(b"DS").is_ok());
    assert!(an.get(b"Contents").is_ok());
    let (st, content) = ap_content(&d, &an);
    assert!(content.contains("re W n BT"));
    assert_eq!(content.matches(" Tm ").count(), 2);
    let font = st
        .dict
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"Font")
        .unwrap()
        .as_dict()
        .unwrap();
    let (_, f) = font.iter().next().unwrap();
    let f = d
        .get_object(f.as_reference().unwrap())
        .unwrap()
        .as_dict()
        .unwrap();
    assert_eq!(f.get(b"Subtype").unwrap().as_name().unwrap(), b"Type0");
    assert!(da.contains(&format!(
            "/{}",
            font.iter()
                .next()
                .unwrap()
                .0
                .iter()
                .map(|&b| b as char)
                .collect::<String>()
        )));
    // pdftotext（無ければ飛ばす）。注釈の外観の文字を取り出せる。
    let dir = std::env::temp_dir().join(format!("ppew-ft-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("a.pdf");
    std::fs::write(&pdf, &saved).unwrap();
    let t = fx::pdftotext(&pdf);
    std::fs::remove_dir_all(&dir).ok();
    if let Some(t) = t {
        assert!(t.contains("Hello FreeText"), "{t}");
        assert!(t.contains("日本語の注釈"), "{t}");
    }
}

#[test]
fn annotations_freetext_rejects_bad_values() {
    let data = fx::text_en();
    let l = Limits::default();
    let run =
        |a: &Annotation, size: f32| append_freetext(&data, a, FONT, "NotoSansJP-Regular", size, &l);
    let a = freetext("abc");
    assert!(run(&a, 12.0).is_ok());
    assert!(run(&a, 1000.0).is_ok());
    for s in [0.0, -1.0, f32::NAN, f32::INFINITY, 1000.1] {
        assert_eq!(run(&a, s), Err(SaveError::Invalid), "{s}");
    }
    assert_eq!(run(&freetext(""), 12.0), Err(SaveError::Invalid));
    assert_eq!(
        run(&freetext("a\u{E000}"), 12.0),
        Err(SaveError::NoGlyph('\u{E000}'))
    );
    let mut bad = freetext("abc");
    bad.rect[2] = f32::NAN;
    assert_eq!(run(&bad, 12.0), Err(SaveError::Invalid));
    bad = freetext("abc");
    bad.color = [2.0, 0.0, 0.0];
    assert_eq!(run(&bad, 12.0), Err(SaveError::Invalid));
    assert_eq!(
        run(&ann(AnnotationKind::Note), 12.0),
        Err(SaveError::Invalid)
    );
    // 長さ: ちょうど（MAX_VALUE_LEN）は通り、1つ超えは断る
    let max = ppew_pdfcore::model::MAX_VALUE_LEN;
    assert!(run(&freetext(&"a".repeat(max)), 12.0).is_ok());
    assert_eq!(
        run(&freetext(&"a".repeat(max + 1)), 12.0),
        Err(SaveError::Invalid)
    );
    // 種類に合わない関数
    assert_eq!(
        append_annotation(&data, &freetext("a"), &l),
        Err(SaveError::Invalid)
    );
    assert_eq!(
        append_annotation(&data, &ann(AnnotationKind::Ink), &l),
        Err(SaveError::Invalid)
    );
}

#[test]
fn annotations_ink_appears_in_pdftoppm_image() {
    let dir = std::env::temp_dir().join(format!("ppew-ink-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let saved = append_ink(
        &fx::text_en(),
        &ann(AnnotationKind::Ink),
        &ink_strokes(),
        6.0,
        1.0,
        &Limits::default(),
    )
    .unwrap();
    let pdf = dir.join("a.pdf");
    std::fs::write(&pdf, &saved).unwrap();
    let out = dir.join("img");
    let Ok(r) = std::process::Command::new("pdftoppm")
        .args(["-r", "72", "-f", "1", "-l", "1", "-singlefile"])
        .arg(&pdf)
        .arg(&out)
        .output()
    else {
        return;
    };
    assert!(r.status.success());
    let ppm = std::fs::read(dir.join("img.ppm")).unwrap();
    let img = has_red(&ppm);
    std::fs::remove_dir_all(&dir).ok();
    assert!(img, "手書きの赤が画像に出ていない");
}
