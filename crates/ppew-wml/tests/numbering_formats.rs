//! 番号の形式・`startOverride`・スタイルの番号（WR AC-008）。
#![allow(clippy::disallowed_methods)]
mod common;

use common::{mini_docx, part_text};
use ppew_core::package::{Limits, Package, open_package_bytes};
use ppew_wml::edit::Editor;
use ppew_wml::model::Block;
use ppew_wml::numbering::labels;
use ppew_wml::save::save_edited;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn docx(body: &str, styles: &str, numbering: &str) -> Vec<u8> {
    let part = |root: &str, x: &str| format!("<w:{root} xmlns:w=\"{W}\">{x}</w:{root}>");
    mini_docx(
        body,
        &[
            ("word/styles.xml", &part("styles", styles)),
            ("word/numbering.xml", &part("numbering", numbering)),
        ],
        &format!(
            "<Relationship Id=\"rId2\" Type=\"{R}/styles\" Target=\"styles.xml\"/><Relationship Id=\"rId3\" Type=\"{R}/numbering\" Target=\"numbering.xml\"/>"
        ),
        "",
    )
}

fn open(bytes: Vec<u8>) -> (Package, Editor) {
    let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
    let doc = ppew_wml::docx::load_package(&pkg).unwrap();
    (pkg, Editor::new(doc))
}

fn abs(id: u32, levels: &[(&str, &str, u32)]) -> String {
    let lv: String = levels
        .iter()
        .enumerate()
        .map(|(i, (fmt, text, start))| {
            format!("<w:lvl w:ilvl=\"{i}\"><w:start w:val=\"{start}\"/><w:numFmt w:val=\"{fmt}\"/><w:lvlText w:val=\"{text}\"/></w:lvl>")
        })
        .collect();
    format!("<w:abstractNum w:abstractNumId=\"{id}\">{lv}</w:abstractNum>")
}

fn num(id: u32, abs: u32, extra: &str) -> String {
    format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{abs}\"/>{extra}</w:num>")
}

fn para(ppr: &str) -> String {
    format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>x</w:t></w:r></w:p>")
}

fn np(num: u32, lvl: u32) -> String {
    format!("<w:numPr><w:ilvl w:val=\"{lvl}\"/><w:numId w:val=\"{num}\"/></w:numPr>")
}

fn texts(e: &Editor) -> Vec<String> {
    labels(e.document())
        .into_iter()
        .zip(&e.document().body)
        .filter(|(_, b)| matches!(b, Block::Paragraph(_)))
        .map(|(l, _)| l.unwrap_or_default())
        .collect()
}

/// `fmt` の `start` 番目の番号。
fn one(fmt: &str, start: u32) -> String {
    let n = abs(0, &[(fmt, "%1", start)]) + &num(1, 0, "");
    texts(&open(docx(&para(&np(1, 0)), "", &n)).1).remove(0)
}

#[test]
fn japanese_number_formats() {
    for (fmt, n, want) in [
        ("aiueo", 3, "ｳ"),
        ("aiueo", 47, "ｱ"),
        ("aiueoFullWidth", 1, "ア"),
        ("aiueoFullWidth", 46, "ン"),
        ("iroha", 2, "ﾛ"),
        ("irohaFullWidth", 47, "ス"),
        ("decimalFullWidth", 120, "１２０"),
        ("decimalFullWidth2", 7, "７"),
        ("decimalEnclosedCircle", 20, "⑳"),
        ("decimalEnclosedCircle", 21, "21"),
        ("decimalEnclosedParen", 2, "⑵"),
        ("decimalEnclosedFullstop", 3, "⒊"),
        ("japaneseCounting", 10, "十"),
        ("japaneseCounting", 21, "二十一"),
        ("japaneseCounting", 105, "百五"),
        ("japaneseCounting", 12000, "一万二千"),
        ("japaneseLegal", 12, "壱拾弐"),
        ("ideographDigital", 10, "一〇"),
        ("japaneseDigitalTenThousand", 305, "三〇五"),
        ("ideographTraditional", 2, "乙"),
        ("ideographZodiac", 12, "亥"),
        ("ideographZodiacTraditional", 11, "甲戌"),
        ("ideographEnclosedCircle", 10, "㊉"),
        ("ordinal", 11, "11th"),
        ("ordinal", 22, "22nd"),
        ("none", 1, ""),
        ("decimal", 5, "5"),
    ] {
        assert_eq!(one(fmt, n), want, "{fmt} {n}");
    }
}

#[test]
fn start_override_restarts_once_per_num() {
    let n = abs(0, &[("decimal", "%1.", 1), ("decimal", "%1-%2", 1)])
        + &num(1, 0, "")
        + &num(
            2,
            0,
            "<w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"5\"/></w:lvlOverride><w:lvlOverride w:ilvl=\"1\"><w:startOverride w:val=\"3\"/></w:lvlOverride>",
        );
    let body: String = [(1, 0), (1, 0), (2, 0), (2, 1), (2, 0), (2, 1), (1, 0)]
        .map(|(i, l)| para(&np(i, l)))
        .concat();
    let (pkg, mut e) = open(docx(&body, "", &n));
    let want = ["1.", "2.", "5.", "5-3", "6.", "6-3", "7."];
    assert_eq!(texts(&e), want);
    // 保存は `lvlOverride` を残す
    e.start_list(6, 6, true).unwrap();
    let out = save_edited(&pkg, &e).unwrap();
    let xml = part_text(&out, "word/numbering.xml");
    assert_eq!(xml.matches("startOverride").count(), 2, "{xml}");
    assert_eq!(texts(&open(out).1)[..6], want[..6]);
}

#[test]
fn numbering_from_paragraph_style() {
    let styles = "<w:style w:type=\"paragraph\" w:styleId=\"H1\"><w:name w:val=\"h1\"/><w:pPr><w:numPr><w:numId w:val=\"1\"/></w:numPr></w:pPr></w:style><w:style w:type=\"paragraph\" w:styleId=\"H2\"><w:name w:val=\"h2\"/><w:basedOn w:val=\"H1\"/><w:pPr><w:numPr><w:ilvl w:val=\"1\"/></w:numPr></w:pPr></w:style>";
    let n = abs(
        0,
        &[
            ("japaneseCounting", "第%1章", 1),
            ("decimal", "%1.%2", 1),
            ("decimal", "%3)", 1),
        ],
    ) + &num(1, 0, "");
    let h = |s: &str, extra: &str| para(&format!("<w:pStyle w:val=\"{s}\"/>{extra}"));
    let body = h("H1", "") + &h("H2", "") + &h("H1", &np(0, 0)) + &h("H1", "") + &para("");
    let (pkg, mut e) = open(docx(&body, styles, &n));
    assert_eq!(texts(&e), ["第一章", "一.1", "", "第二章", ""]);

    // 変えなければ段落に `numPr` を書き足さない
    let same = save_edited(&pkg, &e).unwrap();
    assert_eq!(
        part_text(&same, "word/document.xml")
            .matches("<w:numPr>")
            .count(),
        1
    );
    // スタイルの番号を段落で外す・段下げする
    e.remove_list(0, 0).unwrap();
    e.shift_list_level(3, 3, 2).unwrap();
    assert_eq!(texts(&e), ["", "一.1", "", "1)", ""]);
    let back = open(save_edited(&pkg, &e).unwrap()).1;
    assert_eq!(texts(&back), texts(&e));
}
