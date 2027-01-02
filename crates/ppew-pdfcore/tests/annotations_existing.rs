//! ファイルにある注釈の読み込みと変更の追記保存（PD-M5-4e5、AC-007）。見本は自作。

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

#[path = "fixtures.rs"]
mod fx;

use lopdf::{Dictionary, Document, Object, dictionary};
use ppew_pdfcore::edit::{History, Op};
use ppew_pdfcore::load::{Limits, open_hayro, open_lopdf};
use ppew_pdfcore::model::{Model, Page};
use ppew_pdfcore::render::render_page;
use ppew_pdfcore::save::{
    AnnotationKind, load_annotations, load_annotations_for_view, save_changes,
};

/// 1ページ目: 0 蛍光ペン（/NM・/T・/Popup・/AP の /D）、1 その窓、2 他のアプリのスタンプ、3 多角形、
/// 4 直接辞書の付箋、5 ロックした四角、6 手書き。2ページ目: 文字。
fn sample() -> Vec<u8> {
    let mut doc = Document::load_mem(&fx::text_en()).unwrap();
    let pages = doc.get_pages();
    let first = pages[&1];
    let n = |v: &[i64]| Object::Array(v.iter().map(|&v| v.into()).collect());
    let form = |doc: &mut Document, c: &str| {
        doc.add_object(lopdf::Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 100.into(), 40.into()] },
            c.as_bytes().to_vec(),
        ))
    };
    let ap = form(&mut doc, "0 0 100 40 re f");
    let stamp_ap = form(&mut doc, "1 0 0 rg 0 0 100 40 re f");
    let hl = doc.new_object_id();
    let popup = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Popup", "Parent" => hl, "Rect" => n(&[0, 0, 10, 10]) });
    doc.objects.insert(hl, dictionary! {
        "Type" => "Annot", "Subtype" => "Highlight", "Rect" => n(&[50, 700, 150, 720]),
        "QuadPoints" => n(&[50, 720, 150, 720, 50, 700, 150, 700]), "C" => n(&[1, 1, 0]),
        "NM" => Object::string_literal("id-1"), "T" => Object::string_literal("someone"), "Popup" => popup,
        "AP" => dictionary! { "N" => ap, "D" => ap },
    }.into());
    let stamp = doc.add_object(
        dictionary! { "Type" => "Annot", "Subtype" => "Stamp", "Name" => "Custom",
        "Rect" => n(&[200, 700, 300, 740]), "AP" => dictionary! { "N" => stamp_ap } },
    );
    let polygon = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Polygon", "Rect" => n(&[0, 0, 9, 9]), "Vertices" => n(&[0, 0, 9, 9, 9, 0]) });
    let inline = dictionary! { "Type" => "Annot", "Subtype" => "Text", "Rect" => n(&[0, 0, 9, 9]) };
    let locked = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Square", "F" => 128, "Rect" => n(&[0, 0, 9, 9]) });
    let ink = doc.add_object(
        dictionary! { "Type" => "Annot", "Subtype" => "Ink", "Rect" => n(&[10, 10, 30, 30]),
        "InkList" => vec![n(&[10, 10, 30, 30])], "C" => n(&[0, 0, 1]) },
    );
    let list: Vec<Object> = vec![
        hl.into(),
        popup.into(),
        stamp.into(),
        polygon.into(),
        inline.into(),
        locked.into(),
        ink.into(),
    ];
    doc.get_dictionary_mut(first).unwrap().set("Annots", list);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn model(data: &[u8]) -> Model {
    let mut m = Model::empty();
    m.pages.push(Page::new(0, 0, 595.0, 842.0).unwrap());
    m.annotations = load_annotations(data, &Limits::default()).unwrap();
    m
}

fn apply(m: &mut Model, ops: impl IntoIterator<Item = Op>) {
    let mut h = History::new();
    for op in ops {
        h.apply(m, op).unwrap();
    }
}

fn save(data: &[u8], m: &Model) -> (Vec<u8>, Document) {
    let out = save_changes(data, m, &Limits::default()).unwrap();
    assert!(out.starts_with(data), "追記保存");
    let d = open_lopdf(&out, "", &Limits::default()).unwrap();
    (out, d)
}

fn nums(o: &Object) -> Vec<f32> {
    o.as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_float().unwrap())
        .collect()
}

fn dict<'a>(d: &'a Document, m: &Model, i: usize) -> &'a Dictionary {
    d.get_dictionary(m.annotations[i].id.unwrap()).unwrap()
}

fn normal(a: &Dictionary) -> lopdf::ObjectId {
    a.get(b"AP")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"N")
        .unwrap()
        .as_reference()
        .unwrap()
}

#[test]
fn loads_only_what_it_understands() {
    let m = model(&sample());
    let kinds: Vec<_> = m.annotations.iter().map(|e| e.value.kind).collect();
    assert_eq!(
        kinds,
        [
            AnnotationKind::Highlight,
            AnnotationKind::Stamp,
            AnnotationKind::Ink
        ]
    );
    assert!(m.changes().is_empty());
}

#[test]
fn move_keeps_appearance_and_unknown_keys() {
    let data = sample();
    let mut m = model(&data);
    let before = dict(&open_lopdf(&data, "", &Limits::default()).unwrap(), &m, 0).clone();
    apply(
        &mut m,
        [
            Op::MoveAnnotation {
                index: 0,
                rect: [60.0, 600.0, 160.0, 620.0],
            },
            Op::MoveAnnotation {
                index: 2,
                rect: [15.0, 20.0, 35.0, 40.0],
            },
        ],
    );
    let (_, d) = save(&data, &m);
    let a = dict(&d, &m, 0);
    for key in [&b"AP"[..], b"NM", b"T", b"Popup", b"C"] {
        assert_eq!(a.get(key).unwrap(), before.get(key).unwrap());
    }
    assert_eq!(nums(a.get(b"Rect").unwrap()), [60.0, 600.0, 160.0, 620.0]);
    assert_eq!(
        nums(a.get(b"QuadPoints").unwrap()),
        [60.0, 620.0, 160.0, 620.0, 60.0, 600.0, 160.0, 600.0]
    );
    let ink = dict(&d, &m, 2).get(b"InkList").unwrap().as_array().unwrap();
    assert_eq!(nums(&ink[0]), [15.0, 20.0, 35.0, 40.0]);
}

#[test]
fn color_change_rebuilds_the_normal_appearance_only() {
    let data = sample();
    let mut m = model(&data);
    let old = normal(dict(
        &open_lopdf(&data, "", &Limits::default()).unwrap(),
        &m,
        0,
    ));
    apply(
        &mut m,
        [Op::SetAnnotationColor {
            index: 0,
            color: [0.0, 1.0, 0.0],
        }],
    );
    let (out, d) = save(&data, &m);
    let a = dict(&d, &m, 0);
    assert_ne!(normal(a), old);
    assert!(a.get(b"AP").unwrap().as_dict().unwrap().get(b"D").is_err());
    assert!(a.get(b"NM").is_ok());
    assert_eq!(model(&out).annotations[0].value.color, [0.0, 1.0, 0.0]);
}

#[test]
fn opacity_of_a_foreign_stamp_wraps_its_appearance_once() {
    let data = sample();
    let mut m = model(&data);
    let old = normal(dict(
        &open_lopdf(&data, "", &Limits::default()).unwrap(),
        &m,
        1,
    ));
    apply(
        &mut m,
        [Op::SetAnnotationOpacity {
            index: 1,
            opacity: 0.5,
        }],
    );
    let (out, d) = save(&data, &m);
    let wrapped = |d: &Document, a: &Dictionary| {
        let top = d
            .get_object(normal(a))
            .unwrap()
            .as_stream()
            .unwrap()
            .clone();
        let group = top.dict.get(b"PPEWInner").unwrap().as_reference().unwrap();
        let g = d.get_object(group).unwrap().as_stream().unwrap().clone();
        let inner = g
            .dict
            .get(b"Resources")
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"XObject")
            .unwrap()
            .as_dict()
            .unwrap();
        assert_eq!(inner.get(b"C").unwrap().as_reference().unwrap(), old);
        group
    };
    let first = wrapped(&d, dict(&d, &m, 1));
    // もう一度変えても、重ねるのは元の外観へ1回だけ。
    let mut m = model(&out);
    apply(
        &mut m,
        [Op::SetAnnotationOpacity {
            index: 1,
            opacity: 0.8,
        }],
    );
    let (_, d) = save(&out, &m);
    assert_eq!(wrapped(&d, dict(&d, &m, 1)), first);
}

#[test]
fn delete_removes_popup_and_keeps_the_rest() {
    let data = sample();
    let mut m = model(&data);
    apply(&mut m, [Op::DeleteAnnotation(0)]);
    let (_, d) = save(&data, &m);
    let list = d
        .get_dictionary(d.get_pages()[&1])
        .unwrap()
        .get(b"Annots")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(list.len(), 5);
    assert_eq!(
        load_annotations(&save(&data, &m).0, &Limits::default())
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn text_and_stamp_width_and_opacity_apply_to_new_and_saved_ones() {
    let data = fx::text_en();
    let mut m = model(&data);
    apply(
        &mut m,
        [
            Op::AddAnnotation(ppew_pdfcore::save::Annotation {
                kind: AnnotationKind::FreeText,
                rect: [50.0, 600.0, 250.0, 640.0],
                contents: "abc".into(),
                ..Default::default()
            }),
            Op::SetAnnotationWidth {
                index: 0,
                width: 4.0,
            },
        ],
    );
    let (out, _) = save(&data, &m);
    let mut m = model(&out);
    assert_eq!(m.annotations[0].value.style.unwrap().width, 4.0);
    apply(
        &mut m,
        [
            Op::SetAnnotationOpacity {
                index: 0,
                opacity: 0.5,
            },
            Op::SetAnnotationColor {
                index: 0,
                color: [1.0, 0.0, 0.0],
            },
        ],
    );
    let (_, d) = save(&out, &m);
    let a = dict(&d, &m, 0);
    assert_eq!(a.get(b"CA").unwrap().as_float().unwrap(), 0.5);
    let ap = d.get_object(normal(a)).unwrap().as_stream().unwrap();
    let c = String::from_utf8_lossy(
        &ap.decompressed_content()
            .unwrap_or_else(|_| ap.content.clone()),
    )
    .into_owned();
    assert!(c.starts_with("/GS gs") && c.contains("4.000 w"), "{c}");
}

#[test]
fn annotations_without_appearance_are_drawn_on_a_display_copy_only() {
    let mut doc = Document::load_mem(&fx::text_en()).unwrap();
    let first = doc.get_pages()[&1];
    let n = |v: &[i64]| Object::Array(v.iter().map(|&v| v.into()).collect());
    let hl = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Highlight",
    "Rect" => n(&[50, 100, 150, 130]), "QuadPoints" => n(&[50, 130, 150, 130, 50, 100, 150, 100]),
    "C" => n(&[1, 1, 0]) });
    let note = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Text",
    "Rect" => n(&[200, 100, 224, 124]), "C" => n(&[1, 0, 0]), "Name" => "Comment" });
    doc.get_dictionary_mut(first)
        .unwrap()
        .set("Annots", vec![Object::from(hl), note.into()]);
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();

    let limits = Limits::default();
    let (list, copy, _) = load_annotations_for_view(&data, None, &limits).unwrap();
    assert_eq!(list, load_annotations(&data, &limits).unwrap());
    let copy = copy.unwrap();
    let ink = |d: &[u8]| {
        let pdf = open_hayro(d.to_vec(), "", &limits).unwrap();
        let p = render_page(&pdf, 0, 1.0, &limits).unwrap();
        // 注釈の2つの枠の中の、白でない画素。
        let h = p.height as usize;
        [(50..150, 100..130), (200..224, 100..124)].map(|(xs, ys)| {
            ys.flat_map(|y| xs.clone().map(move |x| (x, y)))
                .filter(|&(x, y): &(usize, usize)| {
                    let at = ((h - 1 - y) * p.width as usize + x) * 4;
                    p.rgba[at..at + 3] != [255, 255, 255]
                })
                .count()
        })
    };
    assert_eq!(ink(&data), [0, 0]);
    assert!(ink(&copy).iter().all(|&c| c > 100), "{:?}", ink(&copy));
    // 写しに見た目を足した後は、足すものが無い。
    assert!(
        load_annotations_for_view(&copy, None, &limits)
            .unwrap()
            .1
            .is_none()
    );
}

/// 注釈 `a` を1つだけ持つ1ページを、表示用の写しで描き、白でない画素の (x, y)（左下が原点）を返す。
fn ink_of_bare(a: lopdf::Dictionary) -> Vec<(usize, usize)> {
    let mut doc = Document::load_mem(&fx::text_en()).unwrap();
    let first = doc.get_pages()[&1];
    let id = doc.add_object(a);
    let blank = doc.add_object(lopdf::Stream::new(dictionary! {}, Vec::new()));
    let page = doc.get_dictionary_mut(first).unwrap();
    page.set("Annots", vec![Object::from(id)]);
    page.set("Contents", blank);
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();
    let limits = Limits::default();
    let copy = load_annotations_for_view(&data, None, &limits)
        .unwrap()
        .1
        .unwrap();
    let pdf = open_hayro(copy, "", &limits).unwrap();
    let p = render_page(&pdf, 0, 1.0, &limits).unwrap();
    let (w, h) = (p.width as usize, p.height as usize);
    (0..w * h)
        .filter(|&i| p.rgba[i * 4..i * 4 + 3] != [255, 255, 255])
        .map(|i| (i % w, h - 1 - i / w))
        .collect()
}

#[test]
fn bare_freetext_is_drawn_and_wraps_at_its_box() {
    let ink = ink_of_bare(dictionary! { "Type" => "Annot", "Subtype" => "FreeText",
    "Rect" => vec![100.into(), 400.into(), 160.into(), 500.into()],
    "DA" => Object::string_literal("/Helv 12 Tf 0 g"),
    "Contents" => Object::string_literal("abcdefghij abcdefghij abcdefghij") });
    assert!(ink.len() > 100, "{}", ink.len());
    assert!(
        ink.iter()
            .all(|&(x, y)| (99..=161).contains(&x) && (399..=501).contains(&y))
    );
    // 2行目より下にも字がある（折り返した）。
    assert!(ink.iter().any(|&(_, y)| y < 475));
}

#[test]
fn bare_ink_and_line_are_not_stretched_to_their_rect() {
    let n = |v: &[i64]| Object::Array(v.iter().map(|&v| v.into()).collect());
    for a in [
        dictionary! { "Type" => "Annot", "Subtype" => "Ink", "Rect" => n(&[0, 0, 500, 700]),
        "InkList" => vec![n(&[100, 100, 150, 150])] },
        dictionary! { "Type" => "Annot", "Subtype" => "Line", "Rect" => n(&[0, 0, 500, 700]),
        "L" => n(&[100, 100, 150, 150]) },
    ] {
        let ink = ink_of_bare(a);
        assert!(!ink.is_empty());
        assert!(
            ink.iter()
                .all(|&(x, y)| (98..=152).contains(&x) && (98..=152).contains(&y)),
            "{:?}",
            ink.first()
        );
    }
}

#[test]
fn view_says_when_annotations_are_left_unread() {
    let n = |v: &[i64]| Object::Array(v.iter().map(|&v| v.into()).collect());
    let cut = |count: usize| {
        let mut doc = Document::load_mem(&fx::text_en()).unwrap();
        let first = doc.get_pages()[&1];
        let list: Vec<Object> = (0..count)
            .map(|_| {
                doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Text",
                "Rect" => n(&[0, 0, 9, 9]) })
                    .into()
            })
            .collect();
        doc.get_dictionary_mut(first).unwrap().set("Annots", list);
        let mut data = Vec::new();
        doc.save_to(&mut data).unwrap();
        let (list, _, cut) = load_annotations_for_view(&data, None, &Limits::default()).unwrap();
        (list.len(), cut)
    };
    assert_eq!(cut(4096), (4096, false));
    assert_eq!(cut(4097), (4096, true));
}

#[test]
fn long_notes_and_many_strokes_are_read_and_over_the_limit_is_reported() {
    let n = |v: &[i64]| Object::Array(v.iter().map(|&v| v.into()).collect());
    let read = |a: lopdf::Dictionary| {
        let mut doc = Document::load_mem(&fx::text_en()).unwrap();
        let first = doc.get_pages()[&1];
        let id = doc.add_object(a);
        let page = doc.get_dictionary_mut(first).unwrap();
        page.set("Annots", vec![Object::from(id)]);
        let mut data = Vec::new();
        doc.save_to(&mut data).unwrap();
        let (list, _, cut) = load_annotations_for_view(&data, None, &Limits::default()).unwrap();
        (list.len(), cut)
    };
    let note = |len: usize| {
        dictionary! { "Type" => "Annot", "Subtype" => "Text", "Rect" => n(&[0, 0, 9, 9]),
        "Contents" => Object::string_literal("a".repeat(len)) }
    };
    assert_eq!(read(note(70_000)), (1, false));
    assert_eq!(read(note((1 << 20) + 1)), (0, true));
    let strokes: Vec<Object> = (0..300).map(|_| n(&[1, 1, 2, 2])).collect();
    assert_eq!(
        read(dictionary! { "Type" => "Annot", "Subtype" => "Ink",
        "Rect" => n(&[0, 0, 9, 9]), "InkList" => strokes }),
        (1, false)
    );
}

/// 編集が制限された PDF（追記できない）でも、見た目の無い注釈は画面用の写しに描く。
#[test]
fn restricted_documents_still_draw_bare_annotations() {
    let mut doc = Document::load_mem(&fx::text_en()).unwrap();
    let first = doc.get_pages()[&1];
    let n = |v: &[i64]| Object::Array(v.iter().map(|&v| v.into()).collect());
    let hl = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Highlight",
    "Rect" => n(&[50, 100, 150, 130]), "C" => n(&[1, 1, 0]) });
    doc.get_dictionary_mut(first)
        .unwrap()
        .set("Annots", vec![Object::from(hl)]);
    let id = Object::string_literal("0123456789abcdef");
    doc.trailer.set("ID", vec![id.clone(), id]);
    let state = lopdf::EncryptionState::try_from(lopdf::EncryptionVersion::V2 {
        document: &doc,
        owner_password: "owner",
        user_password: "",
        key_length: 128,
        permissions: lopdf::Permissions::PRINTABLE,
    })
    .unwrap();
    doc.encrypt(&state).unwrap();
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();

    let limits = Limits::default();
    let (list, copy, _) = load_annotations_for_view(&data, None, &limits).unwrap();
    assert_eq!(list.len(), 1);
    let copy = copy.unwrap();
    // パスワードで開いた文書は、写しも同じパスワードで開く。
    ppew_pdfcore::load::open_hayro_with_password(copy.clone(), "x".to_owned().into(), &limits)
        .unwrap();
    let pdf = open_hayro(copy, "", &limits).unwrap();
    let p = render_page(&pdf, 0, 1.0, &limits).unwrap();
    let h = p.height as usize;
    let drawn = (100..130).flat_map(|y| (50..150).map(move |x| (x, y)));
    assert!(
        drawn
            .filter(|&(x, y): &(usize, usize)| {
                let at = ((h - 1 - y) * p.width as usize + x) * 4;
                p.rgba[at..at + 3] != [255, 255, 255]
            })
            .count()
            > 0
    );
}
