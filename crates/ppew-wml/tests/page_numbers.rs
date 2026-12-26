//! WR-M2-15（AC-011・016）: ヘッダー・フッターと本文の PAGE・NUMPAGES・DATE をページごとに計算して描く。
#![allow(clippy::disallowed_methods)]
mod common;
use common::*;
use ppew_core::display_list::DisplayItem;
use ppew_wml::docx::load_docx_bytes;
use ppew_wml::model::Document;
use ppew_wml::page_display::{layout_body, page_displays, paginate_body};
use ppew_wml::pagination::CaretMap;
use ppew_wml::revisions::RevisionView;

const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn simple(instr: &str, cached: &str) -> String {
    format!("<w:fldSimple w:instr=\"{instr}\"><w:r><w:t>{cached}</w:t></w:r></w:fldSimple>")
}

fn complex(instr: &str, cached: &str) -> String {
    format!(
        "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> {instr} </w:instrText></w:r>\
         <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>{cached}</w:t></w:r>\
         <w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"
    )
}

fn t(s: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{s}</w:t></w:r>")
}

/// 3ページの文書。フッターは `footer`、ページ番号の開始と形式は `pg`。
fn load(body_first: &str, footer: &str, pg: &str) -> Document {
    let next = "<w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>次</w:t></w:r></w:p>";
    let body = format!(
        "<w:p>{body_first}</w:p>{next}{next}<w:p><w:pPr><w:sectPr>\
         <w:footerReference w:type=\"default\" r:id=\"rF\"/>{pg}</w:sectPr></w:pPr></w:p>"
    );
    let footer = format!("<w:ftr xmlns:w=\"{W}\">{footer}</w:ftr>");
    let bytes = mini_docx(
        &body,
        &[("word/footer1.xml", &footer)],
        &format!("<Relationship Id=\"rF\" Type=\"{R}/footer\" Target=\"footer1.xml\"/>"),
        &format!("<Override PartName=\"/word/footer1.xml\" ContentType=\"{CT}.footer+xml\"/>"),
    );
    load_docx_bytes(bytes).unwrap()
}

/// ページごとの描いた文字。
fn pages(d: &Document) -> Vec<String> {
    let b = layout_body(d);
    let laid = paginate_body(&b);
    page_displays(&b, &laid)
        .map(|p| {
            p.items
                .iter()
                .filter_map(|i| match i {
                    DisplayItem::Glyphs { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

#[test]
fn footer_page_and_total_are_computed_per_page() {
    let footer = format!(
        "<w:p>{}{}{}</w:p>",
        complex("PAGE", "9"),
        t("/"),
        simple("NUMPAGES", "9")
    );
    let d = load(&t("あ"), &footer, "");
    assert_eq!(pages(&d), ["あ1/3", "次2/3", "次3/3"]);
}

#[test]
fn start_number_format_and_sdt_footer() {
    let footer = format!(
        "<w:sdt><w:sdtContent><w:p>{}</w:p></w:sdtContent></w:sdt>",
        simple("PAGE", "1")
    );
    let pg = "<w:pgNumType w:start=\"4\" w:fmt=\"lowerRoman\"/>";
    let d = load(&t("あ"), &footer, pg);
    assert_eq!(pages(&d), ["あiv", "次v", "次vi"]);
}

#[test]
fn body_fields_are_computed_and_caret_stays_on_the_text() {
    let body = format!("{}{}{}", t("全"), simple("NUMPAGES", "99"), t("頁"));
    let d = load(&body, "<w:p/>", "");
    assert_eq!(pages(&d)[0], "全3頁");
    let b = layout_body(&d);
    let laid = paginate_body(&b);
    let map = CaretMap::new(&d, &b, &laid, RevisionView::Final);
    // 「頁」の後ろ（元の文字で 4 文字目）は、表示の 3 文字の右端。
    let x = |offset| {
        map.caret(ppew_wml::edit::Pos { block: 0, offset })
            .unwrap()
            .1
            .x
    };
    assert!(x(3) > x(1) && x(4) > x(3));
    // 全角2字（10.5pt）と半角の数字1字ぶん。99 のままなら 30pt を超える。
    assert!((x(4) - x(0) - 26.8).abs() < 0.5, "{}", x(4) - x(0));
}

#[test]
fn date_is_todays_date() {
    let footer = format!("<w:p>{}</w:p>", simple("DATE \\@ &quot;yyyy&quot;", "1999"));
    let d = load(&t("あ"), &footer, "");
    let year = pages(&d)[0].trim_start_matches('あ').to_string();
    assert!(year.len() == 4 && year != "1999", "{year}");
}
