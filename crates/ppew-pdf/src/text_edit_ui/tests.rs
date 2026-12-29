use ppew_pdfcore::text_edit::{EditUnit, FontChoice};

use super::*;
use crate::sign_ui::tests::{job, make_p12, tmp_dir};

/// Helvetica の 12pt で内容 `content` を置いた1ページ。
pub(crate) fn text_pdf(content: &str) -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let x = out.len();
    out.extend(b"xref\n0 6\n0000000000 65535 f \n");
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n").bytes());
    out
}

const PARA: &str =
    "BT /F1 12 Tf 50 780 Td (the quick brown fox) Tj 0 -16 Td (jumps over the dog) Tj ET";

fn opened(dir: &Path, pdf: &[u8]) -> (Arc<Vec<u8>>, Vec<TextBlock>) {
    let path = dir.join("a.pdf");
    std::fs::write(&path, pdf).unwrap();
    load(&path, 0).unwrap()
}

fn style() -> TextStyle {
    TextStyle::default()
}

#[test]
fn text_edit_ui_hit_finds_the_block_under_the_point() {
    let dir = tmp_dir("text_edit_hit");
    let (_, b) = opened(&dir, &text_pdf(PARA));
    // ページの上から 842 - 780 = 62pt が1行目。
    assert_eq!(hit(&b, [60.0, 58.0]), Some(0));
    assert_eq!(hit(&b, [60.0, 76.0]), Some(0));
    assert_eq!(hit(&b, [60.0, 300.0]), None);
    assert_eq!(hit(&b, [20.0, 58.0]), None);
    assert_eq!(step_size(1.5, -1.0), 1.0);
    assert_eq!(step_size(12.0, 1.0), 13.0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn text_edit_ui_apply_rewrites_or_reports() {
    let dir = tmp_dir("text_edit_apply");
    let (data, b) = opened(&dir, &text_pdf(PARA));
    let same = apply(
        &data,
        0,
        &b[0],
        &block_text(&b[0]),
        style(),
        FontChoice::Auto,
    );
    assert!(matches!(same, Ok(Applied::Same)));
    let long = "word ".repeat(80);
    let over = apply(&data, 0, &b[0], &long, style(), FontChoice::Auto);
    assert!(matches!(over, Ok(Applied::Overflow)));
    assert_eq!(
        apply(&data, 0, &b[0], "a\u{FFFD}", style(), FontChoice::Auto).unwrap_err(),
        UNREADABLE_TEXT
    );
    let Ok(Applied::Built { bytes, signed, .. }) =
        apply(&data, 0, &b[0], "short", style(), FontChoice::Auto)
    else {
        panic!("適用できない");
    };
    assert!(!signed);
    // 文字が同じでも、フォントを選べば書き直す。
    let same_text = block_text(&b[0]);
    let bold = apply(&data, 0, &b[0], &same_text, style(), FontChoice::Bold);
    assert!(matches!(
        bold,
        Ok(Applied::Built { .. } | Applied::Overflow)
    ));
    // 書き直し保存なので、古い文字は残らない。
    let (_, after) = opened(&dir, &bytes);
    assert_eq!(after.len(), 1);
    assert_eq!(block_text(&after[0]), "short");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn text_edit_ui_separate_columns_are_single_line() {
    let dir = tmp_dir("text_edit_single");
    let pdf = text_pdf("BT /F1 12 Tf 50 780 Td (left) Tj ET BT /F1 12 Tf 400 780 Td (right) Tj ET");
    let (_, b) = opened(&dir, &pdf);
    assert!(b.iter().all(|b| b.unit == EditUnit::SingleLine));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn text_edit_ui_signature_warning_on_signed_pdf() {
    let dir = tmp_dir("text_edit_signed");
    let made = make_p12(3600);
    std::fs::write(dir.join("a.pdf"), text_pdf(PARA)).unwrap();
    let j = job(&dir, &made, &made.password);
    let path = j.path.clone();
    crate::sign_ui::sign_and_write(j).unwrap();
    let (data, b) = load(&path, 0).unwrap();
    let i = hit(&b, [60.0, 58.0]).unwrap();
    let built = apply(&data, 0, &b[i], "short", style(), FontChoice::Auto).unwrap();
    assert!(matches!(built, Applied::Built { signed: true, .. }));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn done_text_names_the_font_used() {
    assert!(done_text("Times New Roman").contains("元のフォントではなく Times New Roman で"));
}

#[test]
fn text_edit_ui_slanted_text_says_why() {
    let dir = tmp_dir("text_edit_sideways");
    let path = dir.join("a.pdf");
    let pdf = text_pdf("BT /F1 12 Tf 0.866 0.5 -0.5 0.866 300 300 Tm (Hello) Tj ET");
    std::fs::write(&path, pdf).unwrap();
    let (_, b) = load(&path, 0).unwrap();
    let l = &b[0].lines[0];
    let at = [l.x0 as f32 + 0.5, l.baseline as f32 - 1.0];
    assert_eq!(open_block(&path, 0, at).unwrap_err(), SIDEWAYS_TEXT);
    let _ = std::fs::remove_dir_all(dir);
}
