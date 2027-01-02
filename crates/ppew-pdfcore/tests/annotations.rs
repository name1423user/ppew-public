//! マーカー・下線・取り消し線の追記保存（PD-M3-2a）。見本は自作。

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

#[path = "fixtures.rs"]
mod fx;

use lopdf::{Dictionary, Document, Object};
use ppew_pdfcore::load::{Limits, open_hayro, open_lopdf};
use ppew_pdfcore::save::{
    Annotation, AnnotationKind, LineEnding, MAX_INK_POINTS, MAX_INK_STROKES, MAX_MARKUP_LINES,
    STAMP_NAMES, SaveError, ShapeStyle, append_annotation, append_freetext, append_ink,
    append_line, append_markup, append_shape, append_stamp,
};

static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

fn ann(kind: AnnotationKind) -> Annotation {
    Annotation {
        kind,
        page: 0,
        rect: [0.0; 4],
        contents: String::new(),
        color: [1.0, 0.0, 0.0],
        ..Default::default()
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
    // 見た目の指定が混じっても、文字・スタンプ以外の透明度は足さない。
    n.style = Some(style());
    let saved = append_annotation(&original, &n, &l).unwrap();
    assert_eq!(&saved[..original.len()], &original[..]);
    open_hayro(saved.clone(), "", &l).unwrap();
    let d = open_lopdf(&saved, "", &l).unwrap();
    let a = last_annot(&d);
    assert!(a.get(b"CA").is_err());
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

fn style() -> ShapeStyle {
    ShapeStyle {
        width: 3.0,
        opacity: 0.5,
        fill: Some([0.0, 0.0, 1.0]),
        dash: Some(4.0),
    }
}

fn shape_ann(kind: AnnotationKind) -> Annotation {
    Annotation {
        rect: [300.0, 600.0, 100.0, 500.0],
        ..ann(kind)
    }
}

fn ap_text(d: &Document, a: &Dictionary) -> String {
    let n = a.get(b"AP").unwrap().as_dict().unwrap().get(b"N").unwrap();
    let st = d
        .get_object(n.as_reference().unwrap())
        .unwrap()
        .as_stream()
        .unwrap();
    String::from_utf8(st.content.clone()).unwrap()
}

fn render_has_red(pdf_bytes: &[u8]) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("ppew-shape-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("a.pdf");
    std::fs::write(&pdf, pdf_bytes).unwrap();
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
    assert!(img, "注釈の赤が画像に出ていない");
}

#[test]
fn annotations_square_and_circle_have_style_and_ap() {
    let original = fx::text_en();
    for (kind, name, curves) in [
        (AnnotationKind::Square, "Square", 0),
        (AnnotationKind::Circle, "Circle", 4),
    ] {
        let saved =
            append_shape(&original, &shape_ann(kind), &style(), &Limits::default()).unwrap();
        assert_eq!(&saved[..original.len()], &original[..]);
        open_hayro(saved.clone(), "", &Limits::default()).unwrap();
        let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
        let a = last_annot(&d);
        assert_eq!(
            a.get(b"Subtype").unwrap().as_name().unwrap(),
            name.as_bytes()
        );
        assert_eq!(a.get(b"F").unwrap().as_i64().unwrap(), 4);
        assert_eq!(
            nums(a.get(b"Rect").unwrap()),
            vec![100.0, 500.0, 300.0, 600.0]
        );
        assert_eq!(nums(a.get(b"IC").unwrap()), vec![0.0, 0.0, 1.0]);
        assert_eq!(a.get(b"CA").unwrap().as_float().unwrap(), 0.5);
        let bs = a.get(b"BS").unwrap().as_dict().unwrap();
        assert_eq!(bs.get(b"W").unwrap().as_float().unwrap(), 3.0);
        assert_eq!(bs.get(b"S").unwrap().as_name().unwrap(), b"D");
        assert_eq!(nums(bs.get(b"D").unwrap()), vec![4.0, 4.0]);
        let c = ap_text(&d, &a);
        assert_eq!(c.matches(" c ").count(), curves);
        assert!(c.contains("[4.000 4.000] 0 d") && c.trim_end().ends_with('B'));
    }
    // 塗りなし・実線は S だけ
    let plain = ShapeStyle {
        fill: None,
        dash: None,
        ..style()
    };
    let saved = append_shape(
        &original,
        &shape_ann(AnnotationKind::Square),
        &plain,
        &Limits::default(),
    )
    .unwrap();
    let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let a = last_annot(&d);
    assert!(a.get(b"IC").is_err() && a.get(b"BS").unwrap().as_dict().unwrap().get(b"S").is_err());
    assert!(ap_text(&d, &a).trim_end().ends_with("re S"));
}

#[test]
fn annotations_line_and_arrows_have_l_le_and_ap() {
    let original = fx::text_en();
    for (end, name, tail) in [
        (LineEnding::None, "None", None),
        (LineEnding::OpenArrow, "OpenArrow", Some("l S")),
        (LineEnding::ClosedArrow, "ClosedArrow", Some("h B")),
    ] {
        let saved = append_line(
            &original,
            &ann(AnnotationKind::Line),
            [100.0, 500.0],
            [300.0, 600.0],
            end,
            &style(),
            &Limits::default(),
        )
        .unwrap();
        assert_eq!(&saved[..original.len()], &original[..]);
        open_hayro(saved.clone(), "", &Limits::default()).unwrap();
        let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
        let a = last_annot(&d);
        assert_eq!(a.get(b"Subtype").unwrap().as_name().unwrap(), b"Line");
        assert_eq!(nums(a.get(b"L").unwrap()), vec![100.0, 500.0, 300.0, 600.0]);
        let le = a.get(b"LE").unwrap().as_array().unwrap();
        assert_eq!(le[0].as_name().unwrap(), b"None");
        assert_eq!(le[1].as_name().unwrap(), name.as_bytes());
        // Rect は端点＋線幅の半分＋矢じりの長さ（3*6=18）
        assert_eq!(
            nums(a.get(b"Rect").unwrap()),
            vec![80.5, 480.5, 319.5, 619.5]
        );
        let c = ap_text(&d, &a);
        assert!(c.contains("100.000 500.000 m 300.000 600.000 l S"));
        match tail {
            None => assert_eq!(c.matches(" l ").count(), 1),
            Some(t) => assert!(c.trim_end().ends_with(t), "{c}"),
        }
    }
}

#[test]
fn annotations_shape_and_line_reject_bad_values_and_check_limits() {
    let data = fx::text_en();
    let l = Limits::default();
    let sq = shape_ann(AnnotationKind::Square);
    let sh = |s: ShapeStyle| append_shape(&data, &sq, &s, &l);
    assert!(
        sh(ShapeStyle {
            width: 1000.0,
            ..style()
        })
        .is_ok()
    );
    assert!(
        sh(ShapeStyle {
            opacity: 0.0,
            ..style()
        })
        .is_ok()
    );
    assert!(
        sh(ShapeStyle {
            opacity: 1.0,
            ..style()
        })
        .is_ok()
    );
    for bad in [
        ShapeStyle {
            width: 1000.5,
            ..style()
        },
        ShapeStyle {
            width: 0.0,
            ..style()
        },
        ShapeStyle {
            width: f32::NAN,
            ..style()
        },
        ShapeStyle {
            opacity: 1.01,
            ..style()
        },
        ShapeStyle {
            opacity: -0.01,
            ..style()
        },
        ShapeStyle {
            fill: Some([0.0, 1.1, 0.0]),
            ..style()
        },
        ShapeStyle {
            fill: Some([f32::NAN, 0.0, 0.0]),
            ..style()
        },
        ShapeStyle {
            dash: Some(0.0),
            ..style()
        },
        ShapeStyle {
            dash: Some(1000.5),
            ..style()
        },
    ] {
        assert_eq!(sh(bad), Err(SaveError::Invalid), "{bad:?}");
    }
    let mut nan = sq.clone();
    nan.rect[2] = f32::NAN;
    assert_eq!(
        append_shape(&data, &nan, &style(), &l),
        Err(SaveError::Invalid)
    );
    let mut bad_color = sq.clone();
    bad_color.color = [2.0, 0.0, 0.0];
    assert_eq!(
        append_shape(&data, &bad_color, &style(), &l),
        Err(SaveError::Invalid)
    );
    // 種類違い
    assert_eq!(
        append_shape(&data, &ann(AnnotationKind::Line), &style(), &l),
        Err(SaveError::Invalid)
    );
    assert_eq!(
        append_annotation(&data, &ann(AnnotationKind::Circle), &l),
        Err(SaveError::Invalid)
    );
    // 線の端点
    let ln = ann(AnnotationKind::Line);
    let line = |p, q| append_line(&data, &ln, p, q, LineEnding::OpenArrow, &style(), &l);
    assert!(line([0.0, 0.0], [1.0, 0.0]).is_ok());
    assert_eq!(line([5.0, 5.0], [5.0, 5.0]), Err(SaveError::Invalid));
    assert_eq!(line([0.0, f32::NAN], [1.0, 0.0]), Err(SaveError::Invalid));
    assert_eq!(
        line([0.0, 0.0], [f32::INFINITY, 0.0]),
        Err(SaveError::Invalid)
    );
    assert_eq!(
        append_line(
            &data,
            &sq,
            [0.0; 2],
            [1.0; 2],
            LineEnding::None,
            &style(),
            &l
        ),
        Err(SaveError::Invalid)
    );
}

#[test]
fn annotations_shape_and_line_appear_in_pdftoppm_image() {
    let data = fx::text_en();
    let l = Limits::default();
    let s = ShapeStyle {
        width: 6.0,
        opacity: 1.0,
        fill: None,
        dash: None,
    };
    render_has_red(&append_shape(&data, &shape_ann(AnnotationKind::Circle), &s, &l).unwrap());
    render_has_red(
        &append_line(
            &data,
            &ann(AnnotationKind::Line),
            [50.0, 400.0],
            [250.0, 450.0],
            LineEnding::ClosedArrow,
            &s,
            &l,
        )
        .unwrap(),
    );
}

fn stamp_ann() -> Annotation {
    Annotation {
        rect: [100.0, 500.0, 300.0, 560.0],
        ..ann(AnnotationKind::Stamp)
    }
}

#[test]
fn annotations_stamp_names_ap_and_text() {
    let original = fx::text_en();
    let l = Limits::default();
    for (name, label) in STAMP_NAMES {
        let saved = append_stamp(&original, &stamp_ann(), name, FONT, "NotoSansJP", &l).unwrap();
        assert_eq!(&saved[..original.len()], &original[..]);
        open_hayro(saved.clone(), "", &l).unwrap();
        let d = open_lopdf(&saved, "", &l).unwrap();
        let a = last_annot(&d);
        assert_eq!(a.get(b"Subtype").unwrap().as_name().unwrap(), b"Stamp");
        assert_eq!(a.get(b"Name").unwrap().as_name().unwrap(), name.as_bytes());
        assert_eq!(a.get(b"F").unwrap().as_i64().unwrap(), 4);
        assert_eq!(
            nums(a.get(b"Rect").unwrap()),
            vec![100.0, 500.0, 300.0, 560.0]
        );
        let c = ap_text(&d, &a);
        assert!(c.contains(" re S") && c.contains(" Tj"), "{label}");
        let n = a.get(b"AP").unwrap().as_dict().unwrap().get(b"N").unwrap();
        let st = d
            .get_object(n.as_reference().unwrap())
            .unwrap()
            .as_stream()
            .unwrap();
        assert!(
            st.dict
                .get(b"Resources")
                .unwrap()
                .as_dict()
                .unwrap()
                .has(b"Font")
        );
    }
}

#[test]
fn annotations_stamp_rejects_bad_name_and_rect() {
    let data = fx::text_en();
    let l = Limits::default();
    let st = |a: &Annotation, n: &str| append_stamp(&data, a, n, FONT, "NotoSansJP", &l);
    for n in [
        "",
        "approved",
        "Approved ",
        "Foo",
        "/Approved",
        "Approved\0",
    ] {
        assert_eq!(st(&stamp_ann(), n), Err(SaveError::Invalid), "{n:?}");
    }
    let flat = Annotation {
        rect: [10.0, 10.0, 100.0, 10.0],
        ..stamp_ann()
    };
    assert_eq!(st(&flat, "Draft"), Err(SaveError::Invalid));
    let nan = Annotation {
        rect: [10.0, 10.0, f32::NAN, 50.0],
        ..stamp_ann()
    };
    assert_eq!(st(&nan, "Draft"), Err(SaveError::Invalid));
    assert_eq!(
        st(&ann(AnnotationKind::Highlight), "Draft"),
        Err(SaveError::Invalid)
    );
}

#[test]
fn annotations_stamp_appears_in_pdftoppm_image() {
    let saved = append_stamp(
        &fx::text_en(),
        &stamp_ann(),
        "Approved",
        FONT,
        "NotoSansJP",
        &Limits::default(),
    )
    .unwrap();
    render_has_red(&saved);
}

// ---- 編集の操作 → 追記保存（PD-M3-2d） ----

use ppew_pdfcore::edit::{History, Op};
use ppew_pdfcore::model::{Entry, Model, Page};
use ppew_pdfcore::save::save_changes;

/// `fx::annotations()` の 5〜8 番を読み込んだ形のモデル（7 番が蛍光ペン）。
fn model_of_fixture() -> Model {
    let mut m = Model::empty();
    m.pages.push(Page::new(0, 0, 595.0, 842.0).unwrap());
    let hl = Annotation {
        kind: AnnotationKind::Highlight,
        page: 0,
        rect: [50.0, 770.0, 200.0, 790.0],
        color: [1.0, 1.0, 0.0],
        ..Default::default()
    };
    m.annotations.push(Entry::existing((7, 0), hl));
    let link = Annotation {
        kind: AnnotationKind::Note,
        page: 0,
        rect: [300.0, 770.0, 320.0, 790.0],
        ..Default::default()
    };
    m.annotations.push(Entry::existing((6, 0), link));
    m
}

fn annots(d: &Document) -> Vec<Dictionary> {
    d.get_page_annotations(d.get_pages()[&1])
        .unwrap()
        .into_iter()
        .cloned()
        .collect()
}

fn subtypes(d: &Document) -> Vec<Vec<u8>> {
    annots(d)
        .iter()
        .map(|a| a.get(b"Subtype").unwrap().as_name().unwrap().to_vec())
        .collect()
}

#[test]
fn annotations_edit_undo_no_change_keeps_original_bytes() {
    let orig = fx::annotations();
    let mut m = model_of_fixture();
    assert_eq!(save_changes(&orig, &m, &Limits::default()).unwrap(), orig);
    let mut h = History::new();
    h.apply(&mut m, Op::DeleteAnnotation(0)).unwrap();
    h.apply(
        &mut m,
        Op::SetAnnotationOpacity {
            index: 1,
            opacity: 0.3,
        },
    )
    .unwrap();
    h.apply(&mut m, Op::AddAnnotation(ann(AnnotationKind::Note)))
        .unwrap();
    while h.undo(&mut m).unwrap() {}
    assert_eq!(save_changes(&orig, &m, &Limits::default()).unwrap(), orig);
}

#[test]
fn annotations_edit_undo_changes_are_saved_and_original_stays_first() {
    let orig = fx::annotations();
    let mut m = model_of_fixture();
    let mut h = History::new();
    for op in [
        Op::SetAnnotationColor {
            index: 0,
            color: [0.0, 0.5, 1.0],
        },
        Op::SetAnnotationOpacity {
            index: 0,
            opacity: 0.4,
        },
        Op::MoveAnnotation {
            index: 0,
            rect: [100.0, 600.0, 250.0, 620.0],
        },
        Op::SetAnnotationContents {
            index: 0,
            contents: "メモ".into(),
        },
    ] {
        h.apply(&mut m, op).unwrap();
    }
    let saved = save_changes(&orig, &m, &Limits::default()).unwrap();
    assert_eq!(&saved[..orig.len()], &orig[..]);
    open_hayro(saved.clone(), "", &Limits::default()).unwrap();
    let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
    // 同じ番号の版が差し替わり、数と順は変わらない。
    assert_eq!(annots(&d).len(), 4);
    let a = d.get_dictionary((7, 0)).unwrap();
    assert_eq!(nums(a.get(b"C").unwrap()), vec![0.0, 0.5, 1.0]);
    assert_eq!(a.get(b"CA").unwrap().as_float().unwrap(), 0.4);
    assert_eq!(
        nums(a.get(b"Rect").unwrap()),
        vec![100.0, 600.0, 250.0, 620.0]
    );
    assert_eq!(
        nums(a.get(b"QuadPoints").unwrap()),
        vec![100.0, 620.0, 250.0, 620.0, 100.0, 600.0, 250.0, 600.0]
    );
    let (ap, _) = ap_content(&d, a);
    assert_eq!(
        nums(ap.dict.get(b"BBox").unwrap()),
        vec![100.0, 600.0, 250.0, 620.0]
    );
    assert!(a.get(b"Contents").is_ok());
    // 変更後に全部戻して保存すると、また元のまま。
    while h.undo(&mut m).unwrap() {}
    assert_eq!(save_changes(&orig, &m, &Limits::default()).unwrap(), orig);
    while h.redo(&mut m).unwrap() {}
    assert_eq!(save_changes(&orig, &m, &Limits::default()).unwrap(), saved);
}

#[test]
fn annotations_edit_undo_width_and_opacity_of_new_shape() {
    let orig = fx::annotations();
    let mut m = model_of_fixture();
    let mut h = History::new();
    let sq = Annotation {
        kind: AnnotationKind::Circle,
        rect: [10.0, 10.0, 90.0, 60.0],
        color: [0.0, 0.0, 1.0],
        ..Default::default()
    };
    h.apply(&mut m, Op::AddAnnotation(sq)).unwrap();
    let i = m.annotations.len() - 1;
    h.apply(
        &mut m,
        Op::SetAnnotationWidth {
            index: i,
            width: 5.0,
        },
    )
    .unwrap();
    h.apply(
        &mut m,
        Op::SetAnnotationOpacity {
            index: i,
            opacity: 0.25,
        },
    )
    .unwrap();
    let saved = save_changes(&orig, &m, &Limits::default()).unwrap();
    let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let a = annots(&d).pop().unwrap();
    assert_eq!(a.get(b"Subtype").unwrap().as_name().unwrap(), b"Circle");
    assert_eq!(
        a.get(b"BS")
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"W")
            .unwrap()
            .as_float()
            .unwrap(),
        5.0
    );
    assert_eq!(a.get(b"CA").unwrap().as_float().unwrap(), 0.25);
}

#[test]
fn annotations_edit_undo_delete_removes_from_annots() {
    let orig = fx::annotations();
    let mut m = model_of_fixture();
    let mut h = History::new();
    h.apply(&mut m, Op::DeleteAnnotation(0)).unwrap();
    let saved = save_changes(&orig, &m, &Limits::default()).unwrap();
    assert_eq!(&saved[..orig.len()], &orig[..]);
    let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
    assert_eq!(subtypes(&d), [&b"Link"[..], b"Text", b"FreeText"]);
    // 元に戻せば何も書かない。
    h.undo(&mut m).unwrap();
    assert_eq!(save_changes(&orig, &m, &Limits::default()).unwrap(), orig);
}

#[test]
fn annotations_edit_undo_rejects_what_it_cannot_write() {
    let orig = fx::annotations();
    // 配列に無い番号の削除は書かない。
    let mut m = model_of_fixture();
    m.annotations[0].id = Some((99, 0));
    let mut h = History::new();
    h.apply(&mut m, Op::DeleteAnnotation(0)).unwrap();
    assert_eq!(
        save_changes(&orig, &m, &Limits::default()),
        Err(SaveError::Unsupported)
    );
    // ファイルと違う種類にはできない。
    let mut m = model_of_fixture();
    m.annotations[0].value.kind = AnnotationKind::FreeText;
    m.annotations[0].mark_modified();
    assert_eq!(
        save_changes(&orig, &m, &Limits::default()),
        Err(SaveError::Unsupported)
    );
}

#[test]
fn annotations_edit_undo_moved_appears_in_pdftoppm_image() {
    let orig = fx::annotations();
    let mut m = model_of_fixture();
    m.annotations[0].value.color = [1.0, 0.0, 0.0];
    let mut h = History::new();
    h.apply(
        &mut m,
        Op::MoveAnnotation {
            index: 0,
            rect: [100.0, 300.0, 300.0, 330.0],
        },
    )
    .unwrap();
    h.apply(
        &mut m,
        Op::SetAnnotationColor {
            index: 0,
            color: [1.0, 0.0, 0.0],
        },
    )
    .unwrap();
    let saved = save_changes(&orig, &m, &Limits::default()).unwrap();
    let dir = std::env::temp_dir().join(format!("ppew-annots-2d-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("a.pdf");
    std::fs::write(&pdf, &saved).unwrap();
    let Ok(r) = std::process::Command::new("pdftoppm")
        .args(["-r", "72", "-f", "1", "-l", "1", "-singlefile"])
        .arg(&pdf)
        .arg(dir.join("img"))
        .output()
    else {
        return;
    };
    assert!(r.status.success());
    let ppm = std::fs::read(dir.join("img.ppm")).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert!(has_red(&ppm), "動かした注釈の赤が画像に出ていない");
}

#[test]
fn annotations_author_date_and_stamp_memo_roundtrip() {
    let limits = Limits::default();
    let data = fx::text_en();
    let mut m = ppew_pdfcore::model::Model::default();
    m.pages
        .push(ppew_pdfcore::model::Page::new(0, 0, 200.0, 200.0).unwrap());
    let a = Annotation {
        kind: AnnotationKind::Stamp,
        rect: [10.0, 10.0, 90.0, 40.0],
        color: [1.0, 0.0, 0.0],
        contents: "確認した".into(),
        author: "作者".into(),
        modified: "D:20261222120000+09'00'".into(),
        stamp: "Confidential".into(),
        ..Default::default()
    };
    m.add_annotation(a.clone()).unwrap();
    let out = ppew_pdfcore::save::save_changes(&data, &m, &limits).unwrap();
    let got = ppew_pdfcore::save::load_annotations(&out, &limits)
        .unwrap()
        .remove(0)
        .value;
    assert_eq!(
        (got.contents, got.author, got.modified, got.stamp),
        (a.contents, a.author, a.modified, a.stamp)
    );
}

#[test]
fn annotations_freetext_box_grows_to_hold_large_multiline_text() {
    let l = Limits::default();
    let mut a = freetext("Big line one\rBig line two\r\nBig line three");
    a.rect = [72.0, 500.0, 92.0, 520.0];
    let saved = append_freetext(&fx::text_en(), &a, FONT, "NotoSansJP-Regular", 36.0, &l).unwrap();
    let d = open_lopdf(&saved, "", &l).unwrap();
    let an = last_annot(&d);
    let (st, content) = ap_content(&d, &an);
    assert_eq!(content.matches(" Tm ").count(), 3);
    let r = nums(an.get(b"Rect").unwrap());
    assert_eq!(nums(st.dict.get(b"BBox").unwrap()), r);
    // 左上はそのまま、下は3行ぶん、右はいちばん長い行ぶん広がる。
    assert_eq!((r[0], r[3]), (72.0, 520.0));
    assert!((r[1] - (520.0 - 36.0 * 4.0)).abs() < 0.01, "{r:?}");
    assert!(r[2] > 72.0 + 36.0 * 5.0, "{r:?}");
    let dir = std::env::temp_dir().join(format!("ppew-ftg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("a.pdf");
    std::fs::write(&pdf, &saved).unwrap();
    let t = fx::pdftotext(&pdf);
    std::fs::remove_dir_all(&dir).ok();
    if let Some(t) = t {
        assert!(t.contains("Big line three"), "{t}");
    }
}

/// 紙の下の端に置いた行の多い文字の注釈は、枠を広げた後もページの中に収める。
#[test]
fn annotations_freetext_stays_on_the_page() {
    let l = Limits::default();
    let mut a = freetext(&"a\n".repeat(10));
    a.rect = [72.0, 10.0, 200.0, 30.0];
    let saved = append_freetext(&fx::text_en(), &a, FONT, "NotoSansJP-Regular", 14.0, &l).unwrap();
    let d = open_lopdf(&saved, "", &l).unwrap();
    let r = nums(last_annot(&d).get(b"Rect").unwrap());
    assert!(r[1].abs() < 0.01, "{r:?}");
    assert!(r[3] - r[1] > 14.0 * 10.0, "{r:?}");
}

/// 紙の幅より長い1行は折り返して、枠を紙の中に収める（`/Contents` は打ったまま）。
#[test]
fn annotations_freetext_long_line_wraps_at_the_page_width() {
    let l = Limits::default();
    let long = "word ".repeat(60);
    let mut a = freetext(&long);
    a.rect = [72.0, 700.0, 172.0, 720.0];
    let saved = append_freetext(&fx::text_en(), &a, FONT, "NotoSansJP-Regular", 14.0, &l).unwrap();
    let d = open_lopdf(&saved, "", &l).unwrap();
    let an = last_annot(&d);
    let (_, content) = ap_content(&d, &an);
    assert!(content.matches(" Tm ").count() > 1);
    let r = nums(an.get(b"Rect").unwrap());
    assert!(r[0] >= 0.0 && r[2] <= 612.0, "{r:?}");
    assert!(r[3] - r[1] > 14.0 * 2.0, "{r:?}");
    let read = ppew_pdfcore::save::load_annotations(&saved, &l).unwrap();
    assert_eq!(read.last().unwrap().value.contents, long);
}
