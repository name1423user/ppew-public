//! 入力欄（`w:sdt`）の記入と保存。
#![allow(clippy::disallowed_methods)]

mod common;

use common::mini_docx;
use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, Editor};
use ppew_wml::model::Document;
use ppew_wml::page_display::{layout_body, page_display, paginate_body};
use ppew_wml::save::save_edited;

const BODY: &str = concat!(
    // 0: 表の中の欄
    "<w:tbl><w:tr><w:tc><w:p><w:r><w:t>氏名</w:t></w:r></w:p></w:tc>",
    "<w:tc><w:sdt><w:sdtPr><w:alias w:val=\"名前\"/><w:showingPlcHdr/></w:sdtPr><w:sdtContent>",
    "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:rStyle w:val=\"PlaceholderText\"/><w:b/></w:rPr><w:t>ここに入力</w:t></w:r></w:p>",
    "</w:sdtContent></w:sdt></w:tc></w:tr>",
    // 行を包む欄は本文でそのまま打てるので出さない。チェックボックスは見せるだけ。
    "<w:sdt><w:sdtContent><w:tr><w:tc><w:p><w:r><w:t>行</w:t></w:r></w:p></w:tc>",
    "<w:tc><w:sdt><w:sdtPr><w:alias w:val=\"同意\"/><w14:checkbox/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>☐</w:t></w:r></w:p></w:sdtContent></w:sdt></w:tc></w:tr></w:sdtContent></w:sdt></w:tbl>",
    // 1: ふつうの段落
    "<w:p><w:r><w:t>本文</w:t></w:r></w:p>",
    // 2: 本文の直下の欄
    "<w:sdt><w:sdtPr><w:tag w:val=\"memo\"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>備考&amp;メモ</w:t></w:r></w:p></w:sdtContent></w:sdt>",
    // 3: 出さない欄（目次と、ロックされた欄）
    "<w:sdt><w:sdtPr><w:docPartObj/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>目次</w:t></w:r></w:p></w:sdtContent></w:sdt>",
    "<w:sdt><w:sdtPr><w:lock w:val=\"contentLocked\"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>固定</w:t></w:r></w:p></w:sdtContent></w:sdt>",
);

fn xml_of(bytes: Vec<u8>) -> String {
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    String::from_utf8(pkg.read_xml_part("/word/document.xml").unwrap()).unwrap()
}

fn shown_page(doc: &Document) -> String {
    let body = layout_body(doc);
    format!("{:?}", page_display(&body, &paginate_body(&body)[0]))
}

#[test]
fn filling_a_field_changes_only_that_field() {
    let original = mini_docx(BODY, &[], "", "");
    let pkg = open_package_bytes(original.clone(), &Limits::default()).unwrap();
    let mut e = Editor::new(load_package(&pkg).unwrap());
    let shown: Vec<(&str, &str)> = e
        .form_fields()
        .iter()
        .map(|f| (f.label.as_str(), f.text.as_str()))
        .collect();
    assert_eq!(
        shown,
        [("名前", "ここに入力"), ("同意", "☐"), ("memo", "備考&メモ")]
    );

    let checkbox = Edit::FillField {
        index: 1,
        text: "☒".into(),
    };
    assert!(e.apply(checkbox).is_err());
    let empty_page = shown_page(e.document());
    e.apply(Edit::FillField {
        index: 0,
        text: "山田 <花子>".into(),
    })
    .unwrap();
    assert!(e.is_modified());
    let out = xml_of(save_edited(&pkg, &e).unwrap());
    let before = xml_of(original);
    // 変わったのは、欄の段落と「入力前の表示」の印だけ。
    let want = before
        .replace("<w:showingPlcHdr/>", "")
        .replace("<w:rStyle w:val=\"PlaceholderText\"/>", "")
        .replace(
            "<w:t>ここに入力</w:t>",
            "<w:t xml:space=\"preserve\">山田 &lt;花子&gt;</w:t>",
        );
    assert_eq!(out, want);
    let back = load_docx_bytes(save_edited(&pkg, &e).unwrap()).unwrap();
    assert_eq!(back.form_fields[0].text, "山田 <花子>");
    // 表の中の欄の文章もページに出て、書き換えた内容は開き直した表示と同じ。
    assert_ne!(shown_page(e.document()), empty_page);
    assert_eq!(shown_page(e.document()), shown_page(&back));

    // 直下の欄は表示も変わる。本文の編集と一緒でも保存できる。元に戻すと元のまま。
    e.apply(Edit::FillField {
        index: 2,
        text: "済".into(),
    })
    .unwrap();
    assert_eq!(
        e.document().body_wrapped[0]
            .1
            .runs
            .iter()
            .next()
            .unwrap()
            .text,
        "済"
    );
    let back = load_docx_bytes(save_edited(&pkg, &e).unwrap()).unwrap();
    assert_eq!(back.form_fields[2].text, "済");
    assert!(e.undo() && e.undo());
    assert!(!e.is_modified());
}
