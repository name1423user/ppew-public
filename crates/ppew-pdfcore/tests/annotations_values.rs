//! 外観ストリームの座標・色・線の値を数値で固定する（PD-M3-2g-b、ミュータント対策）。見本は自作。
//! 原点が 0 でない・幅と高さが違う・割り切れない入力で、期待する演算子と数値を文字列で比べる。

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

#[path = "fixtures.rs"]
mod fx;

use lopdf::{Dictionary, Document};
use ppew_pdfcore::font_embed::embed_subset;
use ppew_pdfcore::load::{Limits, open_hayro, open_lopdf};
use ppew_pdfcore::model::{
    Change, Entry, FieldKind, FormField, Model, Page, SignatureField, SignatureState,
};
use ppew_pdfcore::render::render_page;
use ppew_pdfcore::save::{
    Annotation, AnnotationKind, Geometry, LineEnding, STAMP_NAMES, SaveError, ShapeStyle,
    append_annotation, append_freetext, append_ink, append_line, append_shape, append_stamp,
    load_annotations, save_changes,
};

static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

fn ann(kind: AnnotationKind, rect: [f32; 4]) -> Annotation {
    Annotation {
        kind,
        rect,
        color: [0.0, 0.0, 1.0],
        ..Default::default()
    }
}

fn plain(width: f32) -> ShapeStyle {
    ShapeStyle {
        width,
        opacity: 0.5,
        fill: None,
        dash: None,
    }
}

/// 最後の注釈の辞書と、外観ストリームの辞書・中身。
fn last_ap(saved: &[u8]) -> (Dictionary, Dictionary, String) {
    let d = open_lopdf(saved, "", &Limits::default()).unwrap();
    let page = d.get_pages()[&1];
    let a = Dictionary::clone(d.get_page_annotations(page).unwrap().last().unwrap());
    ap_of(&d, &a)
}

fn ap_of(d: &Document, a: &Dictionary) -> (Dictionary, Dictionary, String) {
    let n = a.get(b"AP").unwrap().as_dict().unwrap().get(b"N").unwrap();
    let st = d
        .get_object(n.as_reference().unwrap())
        .unwrap()
        .as_stream()
        .unwrap();
    let c = String::from_utf8(st.decompressed_content().unwrap_or(st.content.clone())).unwrap();
    (a.clone(), st.dict.clone(), c)
}

fn square(rect: [f32; 4], width: f32) -> String {
    let saved = append_shape(
        &fx::text_en(),
        &ann(AnnotationKind::Square, rect),
        &plain(width),
        &Limits::default(),
    )
    .unwrap();
    last_ap(&saved).2
}

#[test]
fn values_square_inset_is_half_of_width_unless_the_rect_is_smaller() {
    // 線幅の半分が最小: h = 3。
    assert!(square([10.0, 20.0, 110.0, 60.0], 6.0).ends_with("13.000 23.000 94.000 34.000 re S\n"));
    // 幅の半分（2）が最小。
    assert!(square([10.0, 20.0, 14.0, 100.0], 6.0).ends_with("12.000 22.000 0.000 76.000 re S\n"));
    // 高さの半分（2）が最小。
    assert!(square([10.0, 20.0, 110.0, 24.0], 6.0).ends_with("12.000 22.000 96.000 0.000 re S\n"));
}

#[test]
fn values_square_header_fill_and_dash() {
    let st = ShapeStyle {
        width: 6.0,
        opacity: 0.37,
        fill: Some([0.25, 0.5, 0.75]),
        dash: Some(4.0),
    };
    let saved = append_shape(
        &fx::text_en(),
        &ann(AnnotationKind::Square, [10.0, 20.0, 110.0, 60.0]),
        &st,
        &Limits::default(),
    )
    .unwrap();
    let (_, dict, c) = last_ap(&saved);
    assert_eq!(
        c,
        "/GS gs 0.000 0.000 1.000 RG 6.000 w 1 j\n[4.000 4.000] 0 d\n0.250 0.500 0.750 rg\n13.000 23.000 94.000 34.000 re B\n"
    );
    // 透明度は /GS に入る（空の資源にならない）。
    let gs = dict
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
    for k in [&b"CA"[..], b"ca"] {
        let v = gs.get(k).unwrap().as_float().unwrap();
        assert!((v - 0.37).abs() < 1e-6, "{v}");
    }
}

#[test]
fn values_circle_curve_points_are_exact() {
    let saved = append_shape(
        &fx::text_en(),
        &ann(AnnotationKind::Circle, [10.0, 20.0, 110.0, 60.0]),
        &plain(6.0),
        &Limits::default(),
    )
    .unwrap();
    let c = last_ap(&saved).2;
    // 中心 (60, 40)、半径 (47, 17)、制御点のずれは半径の 0.5523 倍。
    assert!(
        c.ends_with(
            "107.000 40.000 m 107.000 49.389 85.958 57.000 60.000 57.000 c \
             34.042 57.000 13.000 49.389 13.000 40.000 c \
             13.000 30.611 34.042 23.000 60.000 23.000 c \
             85.958 23.000 107.000 30.611 107.000 40.000 c S\n"
        ),
        "{c}"
    );
}

#[test]
fn values_line_arrow_wings_are_30_degrees_back_from_the_tip() {
    let l = Limits::default();
    let a = ann(AnnotationKind::Line, [0.0; 4]);
    // 方向 (0.6, 0.8)、矢じりの長さ 12。
    let (p, q) = ([100.0, 200.0], [160.0, 280.0]);
    let saved = append_line(
        &fx::text_en(),
        &a,
        p,
        q,
        LineEnding::ClosedArrow,
        &plain(2.0),
        &l,
    )
    .unwrap();
    let c = last_ap(&saved).2;
    assert_eq!(
        c,
        "/GS gs 0.000 0.000 1.000 RG 2.000 w 1 j\n\
         100.000 200.000 m 160.000 280.000 l S\n[] 0 d\n\
         0.000 0.000 1.000 rg\n\
         158.565 268.086 m 160.000 280.000 l 148.965 275.286 l h B\n"
    );
    let saved = append_line(
        &fx::text_en(),
        &a,
        p,
        q,
        LineEnding::OpenArrow,
        &plain(2.0),
        &l,
    )
    .unwrap();
    let c = last_ap(&saved).2;
    assert!(
        c.ends_with("158.565 268.086 m 160.000 280.000 l 148.965 275.286 l S\n"),
        "{c}"
    );
    let saved = append_line(&fx::text_en(), &a, p, q, LineEnding::None, &plain(2.0), &l).unwrap();
    assert!(last_ap(&saved).2.ends_with("l S\n[] 0 d\n"));
}

#[test]
fn values_note_icon_is_at_the_top_left_of_the_rect() {
    // 幅 15・高さ 40: 正方形の一辺は 15、左上に置く（y = 60 - 15）。
    let mut n = ann(AnnotationKind::Note, [10.0, 20.0, 25.0, 60.0]);
    n.color = [1.0, 0.9, 0.2];
    let saved = append_annotation(&fx::text_en(), &n, &Limits::default()).unwrap();
    let c = last_ap(&saved).2;
    assert_eq!(
        c,
        "1.000 0.900 0.200 rg 0 G 0.5 w 10.000 45.000 15.000 15.000 re B\n\
         13.000 51.000 m 22.000 51.000 l S\n\
         13.000 54.000 m 22.000 54.000 l S\n\
         13.000 57.000 m 22.000 57.000 l S\n"
    );
}

#[test]
fn values_freetext_lines_clip_and_color() {
    let mut a = ann(AnnotationKind::FreeText, [72.0, 500.0, 400.0, 560.0]);
    a.color = [0.2, 0.5, 1.0];
    a.contents = "A\nB\nC".into();
    let saved = append_freetext(
        &fx::text_en(),
        &a,
        FONT,
        "NotoSansJP-Regular",
        14.0,
        &Limits::default(),
    )
    .unwrap();
    let (annot, _, c) = last_ap(&saved);
    assert!(
        c.starts_with("72.000 500.000 328.000 60.000 re W n BT /"),
        "{c}"
    );
    assert!(c.contains(" 14.000 Tf 0.200 0.500 1.000 rg\n"), "{c}");
    for y in ["546.000", "529.200", "512.400"] {
        assert!(c.contains(&format!("1 0 0 1 72.000 {y} Tm ")), "{y}: {c}");
    }
    assert_eq!(c.matches(" Tm ").count(), 3);
    // 色は 0〜255 に丸めて #RRGGBB（0.2→33、0.5→80、1→FF）。
    let ds = String::from_utf8(annot.get(b"DS").unwrap().as_str().unwrap().to_vec()).unwrap();
    assert_eq!(ds, "font: 14.000pt; color: #3380FF");
    // 空行は飛ばすが行の数には数える。
    a.contents = "A\n\nB\r\n".into();
    let saved = append_freetext(
        &fx::text_en(),
        &a,
        FONT,
        "NotoSansJP-Regular",
        10.0,
        &Limits::default(),
    )
    .unwrap();
    let c = last_ap(&saved).2;
    assert_eq!(c.matches(" Tm ").count(), 2);
    assert!(c.contains("1 0 0 1 72.000 550.000 Tm "), "{c}");
    assert!(c.contains("1 0 0 1 72.000 526.000 Tm "), "{c}");
}

fn stamp_expectation(rect: [f32; 4]) -> (String, String) {
    let (name, label) = STAMP_NAMES[0];
    let _ = name;
    let font = embed_subset(FONT, "NotoSansJP", label).unwrap();
    let em: i64 = label.chars().map(|c| font.advance(c).unwrap()).sum();
    // 本体と同じ f32 で計算する（丸めの境目がある）。
    let (w, h) = (rect[2] - rect[0], rect[3] - rect[1]);
    let size = (h * 0.5)
        .min(w * 0.85 * 1000.0 / em as f32)
        .clamp(0.1, 1000.0);
    let tw = em as f32 * size / 1000.0;
    let bw = (h * 0.06).clamp(0.5, 3.0);
    let (l, b) = (rect[0], rect[1]);
    (
        format!(
            "{bw:.3} w {:.3} {:.3} {:.3} {:.3} re S\n",
            l + bw / 2.0,
            b + bw / 2.0,
            w - bw,
            h - bw
        ),
        format!(
            " {size:.3} Tf 1 0 0 1 {:.3} {:.3} Tm ",
            l + (w - tw) / 2.0,
            b + (h - size * 0.7) / 2.0
        ),
    )
}

#[test]
fn values_stamp_size_border_and_centering() {
    let (name, _) = STAMP_NAMES[0];
    // 高さで決まる（広い）・幅で決まる（狭い）・枠が細い（低い）。
    for rect in [
        [100.0, 500.0, 500.0, 560.0],
        [100.0, 500.0, 110.0, 560.0],
        [100.0, 500.0, 300.0, 510.0],
    ] {
        let a = ann(AnnotationKind::Stamp, rect);
        let saved = append_stamp(
            &fx::text_en(),
            &a,
            name,
            FONT,
            "NotoSansJP",
            &Limits::default(),
        )
        .unwrap();
        let c = last_ap(&saved).2;
        let (border, tf) = stamp_expectation(rect);
        assert!(c.contains(&border), "{border} / {c}");
        assert!(c.contains(&tf), "{tf} / {c}");
        assert!(
            c.starts_with("0.000 0.000 1.000 RG 0.000 0.000 1.000 rg "),
            "{c}"
        );
    }
}

#[test]
fn values_shape_line_and_stamp_check_kind_and_contents_independently() {
    let l = Limits::default();
    let long = "a".repeat(ppew_pdfcore::model::MAX_VALUE_LEN + 1);
    let orig = fx::text_en();
    // 種類が違う（中身は正しい）。
    let note = ann(AnnotationKind::Note, [0.0, 0.0, 10.0, 10.0]);
    assert_eq!(
        append_shape(&orig, &note, &plain(1.0), &l),
        Err(SaveError::Invalid)
    );
    assert_eq!(
        append_line(
            &orig,
            &note,
            [0.0; 2],
            [5.0; 2],
            LineEnding::None,
            &plain(1.0),
            &l
        ),
        Err(SaveError::Invalid)
    );
    let (name, _) = STAMP_NAMES[0];
    assert_eq!(
        append_stamp(&orig, &note, name, FONT, "NotoSansJP", &l),
        Err(SaveError::Invalid)
    );
    // 種類は正しいが中身が長すぎる。
    let mut s = ann(AnnotationKind::Square, [0.0, 0.0, 10.0, 10.0]);
    s.contents = long.clone();
    assert_eq!(
        append_shape(&orig, &s, &plain(1.0), &l),
        Err(SaveError::Invalid)
    );
    let mut li = ann(AnnotationKind::Line, [0.0; 4]);
    li.contents = long.clone();
    assert_eq!(
        append_line(
            &orig,
            &li,
            [0.0; 2],
            [5.0; 2],
            LineEnding::None,
            &plain(1.0),
            &l
        ),
        Err(SaveError::Invalid)
    );
    let mut st = ann(AnnotationKind::Stamp, [0.0, 0.0, 100.0, 50.0]);
    st.contents = long;
    assert_eq!(
        append_stamp(&orig, &st, name, FONT, "NotoSansJP", &l),
        Err(SaveError::Invalid)
    );
}

#[test]
fn values_append_annotation_refuses_the_dedicated_kinds_before_reading() {
    // 専用の関数で足す種類は、ファイルを読む前に Invalid（壊れた入力でも Open ではない）。
    for k in [
        AnnotationKind::Ink,
        AnnotationKind::FreeText,
        AnnotationKind::Circle,
        AnnotationKind::Line,
        AnnotationKind::Stamp,
    ] {
        assert_eq!(
            append_annotation(
                b"not a pdf",
                &ann(k, [0.0, 0.0, 9.0, 9.0]),
                &Limits::default()
            ),
            Err(SaveError::Invalid),
            "{k:?}"
        );
    }
    assert_eq!(
        append_ink(
            b"not a pdf",
            &ann(AnnotationKind::Note, [0.0; 4]),
            &[],
            1.0,
            1.0,
            &Limits::default()
        ),
        Err(SaveError::Invalid)
    );
}

fn model() -> Model {
    let mut m = Model::empty();
    m.pages.push(Page::new(0, 0, 595.0, 842.0).unwrap());
    m
}

fn saved_last(m: &Model) -> Vec<u8> {
    save_changes(&fx::annotations(), m, &Limits::default()).unwrap()
}

fn last_dict(saved: &[u8]) -> Dictionary {
    let d = open_lopdf(saved, "", &Limits::default()).unwrap();
    Dictionary::clone(
        d.get_page_annotations(d.get_pages()[&1])
            .unwrap()
            .last()
            .unwrap(),
    )
}

#[test]
fn values_save_changes_refuses_fields_or_signatures_alone() {
    let mut m = model();
    m.add_field(FormField {
        kind: FieldKind::Text,
        name: "a".into(),
        value: "v".into(),
        page: 0,
        rect: [0.0, 0.0, 10.0, 10.0],
    })
    .unwrap();
    assert_eq!(
        save_changes(&fx::annotations(), &m, &Limits::default()),
        Err(SaveError::Unsupported)
    );
    let mut m = model();
    m.add_signature(SignatureField {
        name: "s".into(),
        page: 0,
        rect: [0.0, 0.0, 10.0, 10.0],
        state: SignatureState::Unsigned,
    })
    .unwrap();
    assert_eq!(
        save_changes(&fx::annotations(), &m, &Limits::default()),
        Err(SaveError::Unsupported)
    );
}

#[test]
fn values_save_changes_picks_the_right_spec_per_kind_and_geometry() {
    // 付箋の更新は付箋のまま書ける。
    let mut m = model();
    let mut e = Entry::existing(
        (6, 0),
        ann(AnnotationKind::Note, [300.0, 770.0, 320.0, 790.0]),
    );
    e.mark_modified();
    m.annotations.push(e);
    let d = open_lopdf(&saved_last(&m), "", &Limits::default()).unwrap();
    assert_eq!(
        d.get_dictionary((6, 0))
            .unwrap()
            .get(b"Subtype")
            .unwrap()
            .as_name()
            .unwrap(),
        b"Text"
    );

    // style なしの四角も外観を作る（作らないと画面に出ない）。
    let mut m = model();
    m.add_annotation(ann(AnnotationKind::Square, [10.0, 10.0, 50.0, 40.0]))
        .unwrap();
    let a = last_dict(&saved_last(&m));
    assert_eq!(a.get(b"Subtype").unwrap().as_name().unwrap(), b"Square");
    assert!(a.get(b"AP").is_ok() && a.get(b"BS").is_ok());
    let mut m = model();
    let mut sq = ann(AnnotationKind::Square, [10.0, 10.0, 50.0, 40.0]);
    sq.style = Some(plain(2.0));
    m.add_annotation(sq).unwrap();
    let a = last_dict(&saved_last(&m));
    assert!(a.get(b"AP").is_ok() && a.get(b"BS").is_ok());

    // 複数行のマーカー。
    let mut m = model();
    let mut hl = ann(AnnotationKind::Highlight, [10.0, 10.0, 90.0, 40.0]);
    hl.geometry = Geometry::Lines(vec![[10.0, 10.0, 90.0, 20.0], [10.0, 30.0, 70.0, 40.0]]);
    m.add_annotation(hl).unwrap();
    let a = last_dict(&saved_last(&m));
    assert_eq!(a.get(b"QuadPoints").unwrap().as_array().unwrap().len(), 16);
    // マーカーでない種類に行を持たせても、マーカーとしては書かない。
    let mut m = model();
    let mut ink = ann(AnnotationKind::Ink, [10.0, 10.0, 90.0, 40.0]);
    ink.geometry = Geometry::Lines(vec![[10.0, 10.0, 90.0, 20.0]]);
    m.add_annotation(ink).unwrap();
    assert_eq!(
        save_changes(&fx::annotations(), &m, &Limits::default()),
        Err(SaveError::Unsupported)
    );

    // 線は端点つきの形から書く。
    let mut m = model();
    let mut li = ann(AnnotationKind::Line, [0.0; 4]);
    li.geometry = Geometry::Line {
        from: [10.0, 10.0],
        to: [80.0, 60.0],
        end: LineEnding::OpenArrow,
    };
    m.add_annotation(li).unwrap();
    let a = last_dict(&saved_last(&m));
    assert_eq!(a.get(b"Subtype").unwrap().as_name().unwrap(), b"Line");
}

#[test]
fn values_save_changes_deletes_kinds_it_cannot_create() {
    // 文字・スタンプの削除は、種類や形に関わらず /Annots から外す。
    for kind in [AnnotationKind::FreeText, AnnotationKind::Stamp] {
        let mut m = model();
        let mut e = Entry::existing((7, 0), ann(kind, [50.0, 770.0, 200.0, 790.0]));
        e.mark_deleted();
        m.annotations.push(e);
        let saved = saved_last(&m);
        let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
        assert_eq!(d.get_page_annotations(d.get_pages()[&1]).unwrap().len(), 3);
    }
}

#[test]
fn values_note_icon_side_is_the_shorter_of_width_and_height() {
    // 幅 50・高さ 15: 一辺は 15、左上（y = 35 - 15）。
    let n = ann(AnnotationKind::Note, [10.0, 20.0, 60.0, 35.0]);
    let saved = append_annotation(&fx::text_en(), &n, &Limits::default()).unwrap();
    let c = last_ap(&saved).2;
    assert!(c.contains("10.000 20.000 15.000 15.000 re B\n"), "{c}");
    assert!(c.contains("13.000 26.000 m 22.000 26.000 l S\n"), "{c}");
}

#[test]
fn values_save_changes_creates_freetext_and_stamp() {
    // 画面が作る形そのまま（文字の道具は中身が空、スタンプも中身なし）と、日本語の文字注釈。
    let mut m = model();
    m.add_annotation(ann(AnnotationKind::Note, [300.0, 700.0, 320.0, 720.0]))
        .unwrap();
    let mut ja = ann(AnnotationKind::FreeText, [50.0, 600.0, 250.0, 640.0]);
    ja.contents = "日本語のメモ\n二行目".into();
    m.add_annotation(ja).unwrap();
    m.add_annotation(ann(AnnotationKind::FreeText, [50.0, 500.0, 250.0, 540.0]))
        .unwrap();
    let mut st = ann(AnnotationKind::Stamp, [50.0, 400.0, 250.0, 440.0]);
    st.style = Some(plain(1.0));
    m.add_annotation(st).unwrap();
    let mut named = ann(AnnotationKind::Stamp, [50.0, 300.0, 250.0, 340.0]);
    named.contents = "APPROVED".into(); // 表示の文字でも選べる
    m.add_annotation(named).unwrap();

    let saved = saved_last(&m);
    assert!(saved.starts_with(&fx::annotations()));
    let d = open_lopdf(&saved, "", &Limits::default()).unwrap();
    let all = d.get_page_annotations(d.get_pages()[&1]).unwrap();
    let new: Vec<Dictionary> = all.into_iter().rev().take(5).rev().cloned().collect();
    let name = |a: &Dictionary, k: &[u8]| a.get(k).unwrap().as_name().unwrap().to_vec();
    assert_eq!(name(&new[0], b"Subtype"), b"Text");

    let (a, ap, c) = ap_of(&d, &new[1]);
    assert_eq!(name(&a, b"Subtype"), b"FreeText");
    assert!(a.get(b"DA").is_ok());
    assert!(
        ap.get(b"Resources")
            .unwrap()
            .as_dict()
            .unwrap()
            .has(b"Font")
    );
    assert_eq!(c.matches(" Tj").count(), 2, "{c}");

    // 中身の無い文字注釈は枠だけ（保存全体を失敗させない）。
    let (a, _, c) = ap_of(&d, &new[2]);
    assert_eq!(name(&a, b"Subtype"), b"FreeText");
    assert!(c.contains(" re S") && !c.contains(" Tj"), "{c}");

    let (a, ap, c) = ap_of(&d, &new[3]);
    assert_eq!(name(&a, b"Subtype"), b"Stamp");
    assert_eq!(name(&a, b"Name"), b"Draft");
    assert_eq!(a.get(b"CA").unwrap().as_float().unwrap(), 0.5);
    let res = ap.get(b"Resources").unwrap().as_dict().unwrap();
    assert!(res.has(b"Font") && res.has(b"ExtGState"));
    assert!(c.starts_with("/GS gs\n"), "{c}");

    assert_eq!(name(&new[4], b"Name"), b"Approved");
}

#[test]
fn values_text_and_stamp_stay_upright_on_rotated_pages() {
    for (deg, matrix) in [
        (90, [0.0, 1.0, -1.0, 0.0, 0.0, 0.0]),
        (180, [-1.0, 0.0, 0.0, -1.0, 0.0, 0.0]),
        (270, [0.0, -1.0, 1.0, 0.0, 0.0, 0.0]),
    ] {
        let mut d = Document::load_mem(&fx::text_en()).unwrap();
        let page = d.get_pages()[&1];
        d.get_dictionary_mut(page).unwrap().set("Rotate", deg);
        let mut data = Vec::new();
        d.save_to(&mut data).unwrap();
        let mut a = ann(AnnotationKind::FreeText, [50.0, 600.0, 250.0, 640.0]);
        a.contents = "a".into();
        let saved = append_freetext(&data, &a, FONT, "F", 12.0, &Limits::default()).unwrap();
        let (_, ap, _) = last_ap(&saved);
        let m: Vec<f32> = ap
            .get(b"Matrix")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_float().unwrap())
            .collect();
        assert_eq!(m, matrix, "{deg}");
        // BBox は見た目の向きの大きさ（90・270 は幅と高さが入れ替わる）。
        let bbox: Vec<f32> = ap
            .get(b"BBox")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_float().unwrap())
            .collect();
        let want = if deg == 180 {
            [0.0, 0.0, 200.0, 40.0]
        } else {
            [0.0, 0.0, 40.0, 200.0]
        };
        assert_eq!(bbox, want, "{deg}");
        let st = ann(AnnotationKind::Stamp, a.rect);
        let saved = append_stamp(&data, &st, "Draft", FONT, "F", &Limits::default()).unwrap();
        assert!(last_ap(&saved).1.has(b"Matrix"), "{deg}");
    }
}

#[test]
fn values_save_changes_writes_one_revision_for_many_changes() {
    let eofs = |d: &[u8]| d.windows(5).filter(|w| w == b"%%EOF").count();
    let annots = |d: &[u8]| {
        let d = open_lopdf(d, "", &Limits::default()).unwrap();
        d.get_page_annotations(d.get_pages()[&1]).unwrap().len()
    };
    // 同じページに3件（2件目からは、1件目が書き換えた /Annots に足す）。
    let mut m = model();
    for y in [100.0, 200.0, 300.0] {
        m.add_annotation(ann(AnnotationKind::Note, [50.0, y, 70.0, y + 20.0]))
            .unwrap();
    }
    let saved = saved_last(&m);
    assert_eq!(eofs(&saved), eofs(&fx::annotations()) + 1);
    assert_eq!(annots(&saved), annots(&fx::annotations()) + 3);
}

#[test]
fn values_every_kind_the_screen_makes_is_visible_after_save() {
    // 画面が作る形（style なし）のまま保存して、ページの絵が変わることを種類ごとに確かめる。
    let pixels = |data: &[u8]| {
        let l = Limits::default();
        let pdf = open_hayro(data.to_vec(), "", &l).unwrap();
        render_page(&pdf, 0, 1.0, &l).unwrap().rgba
    };
    let before = pixels(&fx::annotations());
    let r = [50.0, 100.0, 250.0, 160.0];
    let cases = [
        (AnnotationKind::Note, Geometry::None),
        (AnnotationKind::Highlight, Geometry::Lines(vec![r])),
        (AnnotationKind::Underline, Geometry::Lines(vec![r])),
        (AnnotationKind::StrikeOut, Geometry::Lines(vec![r])),
        (AnnotationKind::Square, Geometry::None),
        (AnnotationKind::Circle, Geometry::None),
        (
            AnnotationKind::Line,
            Geometry::Line {
                from: [50.0, 100.0],
                to: [250.0, 160.0],
                end: LineEnding::OpenArrow,
            },
        ),
        (
            AnnotationKind::Ink,
            Geometry::Strokes(vec![vec![[50.0, 100.0], [250.0, 160.0]]]),
        ),
        (AnnotationKind::FreeText, Geometry::None),
        (AnnotationKind::Stamp, Geometry::None),
    ];
    for (kind, geometry) in cases {
        let mut m = model();
        let mut a = ann(kind, r);
        a.geometry = geometry;
        m.add_annotation(a).unwrap();
        assert!(pixels(&saved_last(&m)) != before, "{kind:?} が見えない");
    }
}

#[test]
fn values_square_saved_without_appearance_is_repaired_when_moved() {
    // 前の版が保存した形（/AP が無い四角）を作る。
    let mut m = model();
    m.add_annotation(ann(AnnotationKind::Square, [10.0, 10.0, 50.0, 40.0]))
        .unwrap();
    let mut doc = open_lopdf(&saved_last(&m), "", &Limits::default()).unwrap();
    let page = doc.get_pages()[&1];
    let id = doc
        .get_object(page)
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"Annots");
    let id = id.unwrap().as_array().unwrap().last().unwrap();
    let id = id.as_reference().unwrap();
    doc.get_object_mut(id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .remove(b"AP");
    let mut old = Vec::new();
    doc.save_to(&mut old).unwrap();

    let mut m = model();
    m.annotations = load_annotations(&old, &Limits::default()).unwrap();
    let e = m.annotations.last_mut().unwrap();
    e.value.rect = [20.0, 20.0, 60.0, 50.0];
    e.change = Change::Modified;
    let saved = save_changes(&old, &m, &Limits::default()).unwrap();
    assert!(last_dict(&saved).get(b"AP").is_ok());
}
