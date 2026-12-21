//! ページ割りの結果から作る描画命令の数値固定テスト（WR-M1-8a）。
use ppew_core::display_list::DisplayItem;
use ppew_wml::docx::load_docx;
use ppew_wml::model::{Block, Document, Paragraph, Run};
use ppew_wml::page_display::{layout_body, page_display, page_displays, paginate_body};

fn doc(texts: &[&str]) -> Document {
    Document {
        // 10pt
        default_size: Some(20),
        body: texts
            .iter()
            .map(|t| {
                Block::Paragraph(Paragraph {
                    runs: vec![Run {
                        text: (*t).into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                })
            })
            .collect(),
        ..Default::default()
    }
}

#[test]
fn page_display_places_glyphs_at_margins() {
    let body = layout_body(&doc(&["あいう"]));
    let laid = paginate_body(&body);
    assert_eq!(laid.len(), 1);
    let dl = page_display(&body, &laid[0]);
    // A4 = 595.3 x 841.9pt（11906/20 x 16838/20）
    assert_eq!((dl.size.width, dl.size.height), (595.3, 841.9));
    assert_eq!(dl.items.len(), 2);
    assert!(matches!(dl.items[0], DisplayItem::Fill { .. }));
    let DisplayItem::Glyphs {
        origin,
        text,
        glyphs,
        size,
        ..
    } = &dl.items[1]
    else {
        panic!("glyphs expected")
    };
    assert_eq!((origin.x, text.as_str(), *size), (72.0, "あいう", 10.0));
    // ベースラインは上余白（72pt）より下で、1行の高さの中。
    assert!(origin.y > 72.0 && origin.y < 72.0 + 20.0, "{}", origin.y);
    let xs: Vec<f32> = glyphs.iter().map(|g| g.x).collect();
    assert_eq!(xs, [0.0, 10.0, 20.0]);
    assert!(glyphs.iter().all(|g| g.advance == 10.0));
    assert_eq!(glyphs[2].text_range, 6..9);
    assert_eq!(dl.fonts.len(), 1);
}

#[test]
fn page_display_second_line_is_one_line_height_below() {
    let body = layout_body(&doc(&["あ", "い"]));
    let dl = page_display(&body, &paginate_body(&body)[0]);
    let ys: Vec<f32> = dl
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::Glyphs { origin, .. } => Some(origin.y),
            _ => None,
        })
        .collect();
    assert_eq!(ys.len(), 2);
    let h = ppew_wml_line_height(&body);
    assert!((ys[1] - ys[0] - h).abs() < 1e-3);
}

fn ppew_wml_line_height(body: &ppew_wml::page_display::BodyLayout) -> f32 {
    body.glyphs[0].as_ref().unwrap().para.heights[0]
}

#[test]
fn page_display_30pages_first_page_first() {
    let d = load_docx(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/30pages.docx"),
    )
    .unwrap();
    let body = layout_body(&d);
    let laid = paginate_body(&body);
    assert!(laid.len() > 1);
    let mut it = page_displays(&body, &laid);
    let first = it.next().unwrap();
    assert!(first.items.len() > 1);
    assert_eq!(it.count(), laid.len() - 1);
}
