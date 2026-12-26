//! WR-M2-16（AC-007・018・025）: 文書のフォント指定を字形に反映する。
//! 端末のフォントを使う指定はプロセス全体に効くので、ほかのテストと別のファイルにする。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::display_list::{DisplayItem, DisplayList};
use ppew_wml::docx::load_docx_bytes;
use ppew_wml::model::Face;
use ppew_wml::page_display::{layout_body, page_display, paginate_body};
use ppew_wml::pagination::use_system_fonts;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn first_page(body: &str) -> (ppew_wml::model::Document, DisplayList) {
    let theme = "<a:theme xmlns:a=\"a\"><a:themeElements><a:fontScheme name=\"x\">\
        <a:minorFont><a:latin typeface=\"Courier New\"/><a:ea typeface=\"\"/>\
        <a:font script=\"Jpan\" typeface=\"游明朝\"/></a:minorFont>\
        </a:fontScheme></a:themeElements></a:theme>";
    let styles = format!(
        "<w:styles xmlns:w=\"{W}\"><w:docDefaults><w:rPrDefault><w:rPr>\
         <w:rFonts w:asciiTheme=\"minorHAnsi\" w:eastAsiaTheme=\"minorEastAsia\"/>\
         </w:rPr></w:rPrDefault></w:docDefaults></w:styles>"
    );
    let bytes = mini_docx(
        body,
        &[
            ("word/theme/theme1.xml", theme),
            ("word/styles.xml", &styles),
        ],
        &format!(
            "<Relationship Id=\"rT\" Type=\"{R}/theme\" Target=\"theme/theme1.xml\"/>\
             <Relationship Id=\"rS\" Type=\"{R}/styles\" Target=\"styles.xml\"/>"
        ),
        "",
    );
    let d = load_docx_bytes(bytes).unwrap();
    let b = layout_body(&d);
    let page = page_display(&b, &paginate_body(&b)[0]);
    (d, page)
}

fn advances(page: &DisplayList) -> Vec<f32> {
    page.items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { glyphs, .. } => Some(glyphs.iter().map(|g| g.advance)),
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn theme_and_run_fonts_reach_the_glyphs() {
    use_system_fonts();
    // テーマの欧文は Courier New（端末に無ければ似た等幅）なので、i と M の送りが同じになる。
    let (d, page) = first_page("<w:p><w:r><w:t>iM</w:t></w:r></w:p>");
    assert_eq!(d.default_face.latin.as_deref(), Some("+minorHAnsi"));
    assert_eq!(d.theme_fonts["minorEastAsia"], "游明朝");
    let a = advances(&page);
    assert!((a[0] - a[1]).abs() < 0.01, "{a:?}");
    assert_eq!(page.fonts.len(), 2);
    // 端末のフォントが PDF にも埋め込める。
    let out = std::env::temp_dir().join(format!("ppew-fonts-{}.pdf", std::process::id()));
    ppew_core::pdf::export_pdf(
        std::slice::from_ref(&page),
        &out,
        ppew_core::fsio::Existing::Own,
    )
    .unwrap();
    assert!(std::fs::metadata(&out).unwrap().len() > 1000);
    std::fs::remove_file(&out).unwrap();

    // ランの指定はテーマより優先し、無いフォントは同梱フォントで出る。
    let (d, page) = first_page(
        "<w:p><w:r><w:rPr><w:rFonts w:ascii=\"No Such Font\" w:eastAsia=\"No Such Font\"/></w:rPr>\
         <w:t>iM</w:t></w:r></w:p>",
    );
    let ppew_wml::model::Block::Paragraph(p) = &d.body[0] else {
        panic!()
    };
    let no = Some("No Such Font".to_string());
    assert_eq!(
        p.runs[0].face,
        Face {
            latin: no.clone(),
            east_asia: no
        }
    );
    let a = advances(&page);
    assert!(a[1] > a[0] * 2.0, "{a:?}");
    assert_eq!(page.fonts.len(), 1);
}

/// 読み込んだランの指定（`face`）と、画面で選んだフォント（`font`）のどちらも字形に出る。
#[test]
fn either_face_or_font_picks_the_font() {
    use ppew_wml::model::{Block, Document, Paragraph, Run};
    use_system_fonts();
    let courier = Some("Courier New".to_string());
    let mono = |run: Run| {
        let d = Document {
            body: vec![Block::Paragraph(Paragraph {
                runs: vec![Run {
                    text: "iM".into(),
                    ..run
                }]
                .into(),
                ..Default::default()
            })],
            ..Default::default()
        };
        let b = layout_body(&d);
        let a = advances(&page_display(&b, &paginate_body(&b)[0]));
        assert!((a[0] - a[1]).abs() < 0.01, "{a:?}");
    };
    mono(Run {
        font: courier.clone(),
        ..Default::default()
    });
    mono(Run {
        face: Face {
            latin: courier,
            east_asia: None,
        },
        ..Default::default()
    });
}
