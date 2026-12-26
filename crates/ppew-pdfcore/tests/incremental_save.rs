//! 追記保存（PD-M1-3a、AC-019(b)）。見本は自作（`fixtures.rs`）で、人の資料は使わない。
//!
//! メモリ: `PPEW_RSS_PAGES=<ページ数> /usr/bin/time -l <テストの実行ファイル> --ignored --exact incremental_save_rss_of_a_large_document --nocapture`

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

#[path = "fixtures.rs"]
mod fx;

use lopdf::{Document, Object, Stream, dictionary};
use ppew_pdfcore::load::{Limit, Limits, OpenError, open_hayro, open_lopdf};
use ppew_pdfcore::save::{Annotation, AnnotationKind, SaveError, append_annotation};

fn note(page: usize) -> Annotation {
    Annotation {
        kind: AnnotationKind::Note,
        page,
        rect: [100.0, 200.0, 120.0, 220.0],
        contents: "メモ memo".into(),
        color: [1.0, 0.8, 0.0],
        ..Default::default()
    }
}

/// 保存後の検査: 先頭が元と同じ・hayro と lopdf で開ける・`page` の注釈が1つ増えて最後が足した物。
fn check(original: &[u8], saved: &[u8], page: usize, kind: &[u8]) -> Document {
    assert!(saved.len() > original.len());
    assert_eq!(&saved[..original.len()], original, "先頭が元と同じ");
    let l = Limits::default();
    open_hayro(saved.to_vec(), "", &l).expect("hayro");
    let before = open_lopdf(original, "", &l).expect("lopdf 元");
    let after = open_lopdf(saved, "", &l).expect("lopdf 保存後");
    let count = |d: &Document| {
        let id = d.get_pages()[&(page as u32 + 1)];
        d.get_page_annotations(id).map(|a| a.len()).unwrap_or(0)
    };
    assert_eq!(count(&after), count(&before) + 1);
    let id = after.get_pages()[&(page as u32 + 1)];
    let annots = after.get_page_annotations(id).unwrap();
    assert_eq!(
        annots
            .last()
            .unwrap()
            .get(b"Subtype")
            .unwrap()
            .as_name()
            .unwrap(),
        kind
    );
    after
}

#[test]
fn incremental_save_keeps_the_original_bytes_of_every_fixture() {
    let l = Limits::default();
    for (name, data) in [
        ("text", fx::text_en()),
        ("ja", fx::text_ja()),
        ("annots", fx::annotations()),
        ("form", fx::form_with_sig_field()),
        ("100", fx::pages(100)),
    ] {
        for (kind, sub) in [
            (AnnotationKind::Note, &b"Text"[..]),
            (AnnotationKind::Highlight, b"Highlight"),
            (AnnotationKind::Square, b"Square"),
        ] {
            let page = if name == "100" { 57 } else { 0 };
            let a = Annotation { kind, ..note(page) };
            let saved =
                append_annotation(&data, &a, &l).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            check(&data, &saved, page, sub);
        }
    }
}

#[test]
fn incremental_save_twice_chains_updates() {
    let l = Limits::default();
    let first = append_annotation(&fx::annotations(), &note(0), &l).unwrap();
    let second = append_annotation(&first, &note(0), &l).unwrap();
    assert_eq!(&second[..first.len()], &first[..]);
    let doc = open_lopdf(&second, "", &l).unwrap();
    assert_eq!(
        doc.get_page_annotations(doc.get_pages()[&1]).unwrap().len(),
        6
    );
}

#[test]
fn incremental_save_contents_and_geometry() {
    let l = Limits::default();
    let data = fx::text_en();
    let a = Annotation {
        kind: AnnotationKind::Highlight,
        rect: [50.0, 790.0, 10.0, 770.0],
        ..note(0)
    };
    let doc = check(
        &data,
        &append_annotation(&data, &a, &l).unwrap(),
        0,
        b"Highlight",
    );
    let page = doc.get_pages()[&1];
    let annot = doc.get_page_annotations(page).unwrap().pop().unwrap();
    let nums = |k: &[u8]| -> Vec<f32> {
        annot
            .get(k)
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o.as_float().unwrap())
            .collect()
    };
    assert_eq!(nums(b"Rect"), [10.0, 770.0, 50.0, 790.0]);
    assert_eq!(
        nums(b"QuadPoints"),
        [10.0, 790.0, 50.0, 790.0, 10.0, 770.0, 50.0, 770.0]
    );
    let text = annot.get(b"Contents").unwrap().as_str().unwrap();
    assert_eq!(&text[..2], &[0xFE, 0xFF]);
    assert_eq!(annot.get(b"P").unwrap().as_reference().unwrap(), page);
}

/// lopdf の新しい形（xref ストリーム・オブジェクトストリーム）。`/Annots` が間接参照の配列。
fn modern(with_annots: bool) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let mut page = dictionary! {
        "Type" => "Page", "Parent" => pages, "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
    };
    if with_annots {
        let link = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![0.into(), 0.into(), 9.into(), 9.into()] });
        let list = doc.add_object(vec![Object::Reference(link)]);
        page.set("Annots", list);
    }
    let page = doc.add_object(page);
    doc.objects.insert(
        pages,
        dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into(),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    doc.save_modern(&mut out).unwrap();
    out
}

#[test]
fn incremental_save_xref_stream_and_indirect_annots() {
    let l = Limits::default();
    for with_annots in [false, true] {
        let data = modern(with_annots);
        assert!(data.windows(7).any(|w| w == b"/ObjStm"), "目次に詰めてある");
        let saved = append_annotation(&data, &note(0), &l).unwrap();
        check(&data, &saved, 0, b"Text");
    }
}

#[test]
fn incremental_save_refuses_what_it_cannot_append() {
    let l = Limits::default();
    let data = fx::text_en();
    let r = |d: &[u8], a: &Annotation| append_annotation(d, a, &l);
    assert_eq!(r(&data, &note(1)), Err(SaveError::NoPage));
    assert_eq!(
        r(
            &data,
            &Annotation {
                color: [2.0, 0.0, 0.0],
                ..note(0)
            }
        ),
        Err(SaveError::Invalid)
    );
    assert_eq!(
        r(
            &data,
            &Annotation {
                rect: [f32::NAN, 0.0, 1.0, 1.0],
                ..note(0)
            }
        ),
        Err(SaveError::Invalid)
    );
    let junk = [b"junk\n".to_vec(), data.clone()].concat();
    assert_eq!(r(&junk, &note(0)), Err(SaveError::Unsupported));
    assert!(matches!(
        r(b"%PDF-1.7 broken", &note(0)),
        Err(SaveError::Open(_))
    ));
    let small = Limits {
        max_input_bytes: data.len() - 1,
        ..Limits::default()
    };
    assert_eq!(
        append_annotation(&data, &note(0), &small),
        Err(SaveError::Open(OpenError::TooLarge(Limit::Input)))
    );
}

/// 利用者に見せる文言: 空でなく、種類ごとに違う（Display の変異を殺す）。
#[test]
fn save_error_messages_are_distinct_and_nonempty() {
    let all = [
        SaveError::NoPage,
        SaveError::Invalid,
        SaveError::Unsupported,
        SaveError::Open(OpenError::TooLarge(Limit::Input)),
    ];
    let texts: Vec<String> = all.iter().map(ToString::to_string).collect();
    assert!(texts.iter().all(|t| !t.is_empty()));
    for (i, a) in texts.iter().enumerate() {
        assert!(texts[i + 1..].iter().all(|b| a != b), "{texts:?}");
    }
    assert!(texts[0].contains("ページ"));
    assert!(texts[1].contains("注釈"));
    assert!(texts[2].contains("追記保存"));
    assert_eq!(texts[3], OpenError::TooLarge(Limit::Input).to_string());
}

/// 外部ツール（3b の前取り）。入っていなければ飛ばす。
#[test]
fn incremental_save_is_readable_by_poppler_tools() {
    let tool = |name: &str, file: &std::path::Path| {
        std::process::Command::new(name).arg(file).output().ok()
    };
    if tool("pdfinfo", std::path::Path::new("/nonexistent")).is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("ppew-incr-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let data = fx::annotations();
    let saved = append_annotation(&data, &note(0), &Limits::default()).unwrap();
    let file = dir.join("saved.pdf");
    std::fs::write(&file, &saved).unwrap();
    for name in ["pdfinfo", "pdftotext"] {
        let out = tool(name, &file).unwrap();
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stderr.is_empty(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    std::fs::remove_dir_all(dir).ok();
}

/// 値が合計で 500,000 を超える普通の文書（1つ1つは小さい）でも断らない。
fn large(pages: usize, filler: usize) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let mut kids = Vec::new();
    for i in 0..pages {
        let content = doc.add_object(Stream::new(
            dictionary! {},
            format!("BT ({i}) Tj ET {}", " ".repeat(2000)).into_bytes(),
        ));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content,
            "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
        });
        kids.push(Object::Reference(page));
    }
    for _ in 0..filler {
        doc.add_object(Object::Array((0..300).map(Object::Integer).collect()));
    }
    doc.objects.insert(
        pages_id,
        dictionary! { "Type" => "Pages", "Count" => pages as i64, "Kids" => kids }.into(),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn incremental_save_large_value_count_is_accepted() {
    let l = Limits::default();
    let data = large(50, 3000); // 値 90 万超
    assert_eq!(
        open_lopdf(&data, "", &l).map(drop),
        Err(OpenError::TooLarge(Limit::Values)),
        "全部読む道は断る"
    );
    let saved = append_annotation(&data, &note(49), &l).unwrap();
    assert_eq!(&saved[..data.len()], &data[..]);
    open_hayro(saved, "", &l).unwrap();
}

#[test]
fn incremental_save_one_huge_object_is_refused() {
    // 配列1つが 301 個の値（見出しと endobj の分が少し足される）。1つずつ数える
    let big = large(1, 10);
    let ok = |max_values| {
        append_annotation(
            &big,
            &note(0),
            &Limits {
                max_values,
                ..Limits::default()
            },
        )
        .is_ok()
    };
    let min = (300..320).find(|&n| ok(n)).expect("通る上限がある");
    assert!(min > 300 && !ok(min - 1), "ちょうど {min}");
    assert_eq!(
        append_annotation(
            &big,
            &note(0),
            &Limits {
                max_values: min - 1,
                ..Limits::default()
            }
        ),
        Err(SaveError::Open(OpenError::TooLarge(Limit::Values)))
    );
}

/// 注釈を付けて保存するまでの RSS。文書を作る分が混ざらないよう、2回に分ける:
/// `PPEW_RSS_PDF=<場所> PPEW_RSS_PAGES=6000 <テストの実行ファイル> --ignored --exact incremental_save_rss_of_a_large_document`
/// で文書を書き（ファイルが無いとき）、同じ指定をもう1回 `/usr/bin/time -l` つきで回すと読んで測る（500 MiB 以下）。
#[test]
#[ignore = "メモリの測定"]
fn incremental_save_rss_of_a_large_document() {
    let Ok(path) = std::env::var("PPEW_RSS_PDF") else {
        return;
    };
    let pages: usize = std::env::var("PPEW_RSS_PAGES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    if !std::path::Path::new(&path).exists() {
        std::fs::write(&path, large(pages, pages * 4)).unwrap();
        return;
    }
    let data = std::fs::read(&path).unwrap();
    let started = std::time::Instant::now();
    let saved = append_annotation(&data, &note(pages - 1), &Limits::default()).unwrap();
    println!(
        "入力 {} バイト、保存後 {} バイト、{:?}",
        data.len(),
        saved.len(),
        started.elapsed()
    );
}
