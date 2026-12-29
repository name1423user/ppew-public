//! M2-T02: PDF 書き出し（AC-014）。`cargo test -p ppew-core pdf`
//! 端末のフォントに左右されないよう同梱フォントだけで配置する。
#![allow(clippy::disallowed_methods)]

use std::path::{Path, PathBuf};
use std::process::Command;

use ppew_core::display_list::{DisplayList, FontData, FontId, Glyph, Size};
use ppew_core::layout::FontSystem;
use ppew_core::model::{Color, Presentation};
use ppew_core::package::{Limits, open_package};
use ppew_core::pdf::{PdfError, export_pdf, export_presentation, render_pdf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn load(name: &str) -> Presentation {
    let pkg = open_package(fixture(name), &Limits::default()).unwrap();
    ppew_ooxml::load_presentation(&pkg).unwrap()
}

fn out_dir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ppew-pdf-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// ページ数。pdfinfo があれば使い、無ければページの辞書を数える（krilla はページを圧縮しない）。
fn page_count(path: &Path) -> usize {
    if let Ok(out) = Command::new("pdfinfo").arg(path).output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        let line = s.lines().find(|l| l.starts_with("Pages:")).unwrap();
        return line[6..].trim().parse().unwrap();
    }
    let bytes = std::fs::read(path).unwrap();
    // krilla は `/Type/Page`（空白なし）と書く。`/Pages` は数えない。
    let s = String::from_utf8_lossy(&bytes);
    ["/Type/Page", "/Type /Page"]
        .iter()
        .map(|p| s.matches(p).count() - s.matches(&format!("{p}s")).count())
        .sum()
}

fn pdftotext(path: &Path) -> Option<String> {
    let out = Command::new("pdftotext")
        // Windows の pdftotext は指定しないと Latin-1 で出して日本語を落とす
        .args([
            "-enc".as_ref(),
            "UTF-8".as_ref(),
            path.as_os_str(),
            "-".as_ref(),
        ])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn export(name: &str, test: &str) -> (Presentation, PathBuf) {
    let pres = load(name);
    let path = out_dir(test).join("out.pdf");
    let mut fonts = FontSystem::bundled_only();
    export_presentation(&pres, &mut fonts, &path, ppew_core::fsio::Existing::Own).unwrap();
    (pres, path)
}

#[test]
fn pdf_all_fixtures_have_every_page() {
    for name in [
        "basic.pptx",
        "50slides.pptx",
        "charts.pptx",
        "fidelity.pptx",
    ] {
        let (pres, path) = export(name, &name.replace('.', "-"));
        assert!(!pres.slides.is_empty(), "{name}");
        assert_eq!(page_count(&path), pres.slides.len(), "{name}");
    }
}

#[test]
fn pdf_japanese_text_is_extractable() {
    let (_, path) = export("basic.pptx", "japanese");
    let bytes = std::fs::read(&path).unwrap();
    // 部分埋め込みのフォントと、文字の対応表（ToUnicode）が入っている。
    let raw = String::from_utf8_lossy(&bytes);
    assert!(raw.contains("/ToUnicode"));
    assert!(raw.contains("/FontFile2") || raw.contains("/FontFile3"));
    match pdftotext(&path) {
        Some(text) => {
            assert!(text.contains("Forma 見本"), "{text}");
            assert!(text.contains("自作の見本ファイル"), "{text}");
        }
        None => eprintln!("pdftotext が無いので文字の取り出しは確かめていません"),
    }
}

#[test]
fn pdf_no_slides_is_error() {
    assert!(matches!(render_pdf(&[]), Err(PdfError::NoPages)));
}

#[test]
fn pdf_bad_page_size_is_error() {
    let list = DisplayList {
        size: Size {
            width: 0.0,
            height: 540.0,
        },
        ..DisplayList::default()
    };
    assert!(matches!(
        render_pdf(&[list]),
        Err(PdfError::BadPageSize { page: 0 })
    ));
}

#[test]
fn pdf_broken_font_is_error() {
    let mut list = DisplayList {
        size: Size {
            width: 960.0,
            height: 540.0,
        },
        ..DisplayList::default()
    };
    list.fonts.push(FontData {
        data: vec![0u8; 16].into(),
        index: 0,
    });
    assert!(matches!(
        render_pdf(&[list.clone()]),
        Err(PdfError::BadFont { page: 0 })
    ));

    // 一覧に無いフォント番号を参照する文字
    list.fonts.clear();
    list.items
        .push(ppew_core::display_list::DisplayItem::Glyphs {
            font: FontId(3),
            size: 12.0,
            color: Color::BLACK,
            origin: Default::default(),
            text: "あ".into(),
            glyphs: vec![Glyph {
                id: 1,
                x: 0.0,
                y: 0.0,
                advance: 12.0,
                text_range: 0..3,
            }],
            variations: vec![],
            synthetic_bold: false,
            skew: None,
        });
    assert!(matches!(
        render_pdf(&[list]),
        Err(PdfError::BadFont { page: 0 })
    ));
}

#[test]
fn pdf_unwritable_path_is_error_and_keeps_original() {
    let list = DisplayList {
        size: Size {
            width: 960.0,
            height: 540.0,
        },
        ..DisplayList::default()
    };
    let dir = out_dir("unwritable");
    let missing = dir.join("無いフォルダ").join("out.pdf");
    assert!(matches!(
        export_pdf(
            std::slice::from_ref(&list),
            &missing,
            ppew_core::fsio::Existing::Own
        ),
        Err(PdfError::Io(_))
    ));

    // 書き出しに失敗したら、元のファイルはそのまま残る。
    let existing = dir.join("old.pdf");
    std::fs::write(&existing, b"old").unwrap();
    assert!(export_pdf(&[], &existing, ppew_core::fsio::Existing::Own).is_err());
    assert_eq!(std::fs::read(&existing).unwrap(), b"old");
    // 成功すれば差し替わり、一時ファイルは残らない。
    export_pdf(&[list], &existing, ppew_core::fsio::Existing::Own).unwrap();
    assert!(std::fs::read(&existing).unwrap().starts_with(b"%PDF"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn outline_is_added_only_when_given_and_out_of_range_is_dropped() {
    use ppew_core::pdf::{OutlineEntry, render_pdf_with_outline};
    let list = DisplayList {
        size: Size {
            width: 200.0,
            height: 100.0,
        },
        ..Default::default()
    };
    let lists = vec![list.clone(), list];
    let plain = render_pdf(&lists).unwrap();
    assert_eq!(render_pdf_with_outline(&lists, &[]).unwrap(), plain);
    let e = |level, page| OutlineEntry {
        level,
        title: "見出し".into(),
        page,
        y: 0.0,
    };
    // 範囲外だけなら付けない。段の飛び・戻りがあっても作れる。
    assert_eq!(render_pdf_with_outline(&lists, &[e(1, 2)]).unwrap(), plain);
    let with =
        render_pdf_with_outline(&lists, &[e(1, 0), e(3, 0), e(2, 1), e(1, 1), e(1, 9)]).unwrap();
    assert!(with.windows(9).any(|w| w == b"/Outlines"));
}

/// 210: 図形と文字のリンクが PDF に残る。開いてよくない種類は付けない。
#[test]
fn pdf_keeps_links() {
    use ppew_core::model::ShapeKind;
    let mut pres = load("basic.pptx");
    let mut runs = 0;
    for shape in &mut pres.slides[0].shapes {
        if let ShapeKind::Geometry(g) = &mut shape.kind
            && let Some(run) = g
                .text
                .iter_mut()
                .flat_map(|t| &mut t.paragraphs)
                .flat_map(|p| &mut p.runs)
                .next()
        {
            run.props.hyperlink = Some("https://example.com/text".into());
            runs += 1;
            break;
        }
    }
    assert_eq!(runs, 1);
    let first = pres.slides[1].shapes.first_mut().unwrap();
    first.hyperlink = Some("https://example.com/shape".into());
    pres.slides[2].shapes.first_mut().unwrap().hyperlink = Some("file:///etc/x".into());
    let path = out_dir("links").join("out.pdf");
    let mut fonts = FontSystem::bundled_only();
    export_presentation(&pres, &mut fonts, &path, ppew_core::fsio::Existing::Own).unwrap();
    let raw = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
    assert!(raw.contains("example.com/text"));
    assert!(raw.contains("example.com/shape"));
    assert!(!raw.contains("file:///etc/x"));
}
