//! 自作の PDF 見本（PD-M1-2e、G-14）。人の資料は使わず、手で組み立てる。
//!
//! 書き出し: `PPEW_WRITE_PDF_FIXTURES=<dir> cargo test -p ppew-pdfcore --test fixtures`
//! （pdfinfo・pdftotext での確認や pdf-bench-open 用。生成物はコミットしない）。
#![allow(clippy::disallowed_methods)]

use ppew_pdfcore::load::{Limits, open_hayro, open_lopdf};

/// 番号 1 から並べたオブジェクトで PDF を組む（1 番が Catalog）。
fn build(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.extend(body);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes(),
    );
    out
}

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend(data);
    out.extend(b"\nendstream");
    out
}

/// 1 ページ目から `n` ページ。各ページに `texts[i]`（内容ストリームの断片）を置く。
/// 3 番から Page を n 個、続けて内容 n 個、その後ろに `extra`。
/// `page_extra(i)` は Page 辞書に足す文字列。Pages は 2 番、フォントは Resources に直書きする。
fn doc(
    contents: &[Vec<u8>],
    resources: &str,
    page_extra: impl Fn(usize) -> String,
    catalog_extra: &str,
    extra: Vec<Vec<u8>>,
) -> Vec<u8> {
    let n = contents.len();
    let kids: String = (0..n).map(|i| format!("{} 0 R ", 3 + i)).collect();
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog_extra} >>").into_bytes(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {n} >>").into_bytes(),
    ];
    for i in 0..n {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R \
                 /Resources << {resources} >> {} >>",
                3 + n + i,
                page_extra(i)
            )
            .into_bytes(),
        );
    }
    objects.extend(contents.iter().map(|c| stream("", c)));
    objects.extend(extra);
    build(&objects)
}

const HELV: &str = "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>";

fn text_at(font: &str, y: i32, s: &str) -> String {
    format!("BT /{font} 14 Tf 50 {y} Td ({s}) Tj ET\n")
}

/// 100 ページ（開く時間の計測用）。n ページ目に "Page n of <total>"。
pub fn pages(n: usize) -> Vec<u8> {
    let c: Vec<_> = (1..=n)
        .map(|i| text_at("F1", 780, &format!("Page {i} of {n}")).into_bytes())
        .collect();
    doc(&c, HELV, |_| String::new(), "", vec![])
}

/// 英語の文字（標準フォント。複数行）。
pub fn text_en() -> Vec<u8> {
    let body: String = [
        "The quick brown fox",
        "jumps over the lazy dog.",
        "PPEW PDF 0123456789",
    ]
    .iter()
    .enumerate()
    .map(|(i, s)| text_at("F1", 780 - 20 * i as i32, s))
    .collect();
    doc(&[body.into_bytes()], HELV, |_| String::new(), "", vec![])
}

/// 部分化フォントの名前（`ABCDEF+` の接頭辞）の Type1。
/// 限界: フォント本体は埋め込まない（subsetter の依存が要るため）。名前の扱いだけを確かめる。
pub fn text_subset_name() -> Vec<u8> {
    let font = "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /ABCDEF+Helvetica >> >>";
    doc(
        &[text_at("F1", 780, "Subset tag").into_bytes()],
        font,
        |_| String::new(),
        "",
        vec![],
    )
}

/// 日本語（Type0・Identity-H・フォント非埋め込み。文字は ToUnicode で復元する）。
/// 限界: 画面には出ない（埋め込まない）。文字の取り出し・検索の確認用。
pub fn text_ja() -> Vec<u8> {
    let chars: Vec<char> = "日本語のテキスト、PDF。".chars().collect();
    let hex: String = (1..=chars.len()).map(|i| format!("{i:04X}")).collect();
    let map: String = chars
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let u: String = c
                .encode_utf16(&mut [0; 2])
                .iter()
                .map(|w| format!("{w:04X}"))
                .collect();
            format!("<{:04X}> <{u}>\n", i + 1)
        })
        .collect();
    let cmap = format!(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
         /CMapName /Adobe-Identity-UCS def /CMapType 2 def\n\
         1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
         {} beginbfchar\n{map}endbfchar\nendcmap end end",
        chars.len()
    );
    let font = "/Font << /F1 5 0 R >>";
    let content = format!("BT /F1 18 Tf 50 780 Td <{hex}> Tj ET\n");
    doc(
        &[content.into_bytes()],
        font,
        |_| String::new(),
        "",
        // 4: 内容は 3+1+0 の次。ここでは Page=3・内容=4 なので extra は 5 番から。
        vec![
            b"<< /Type /Font /Subtype /Type0 /BaseFont /HeiseiKakuGo-W5 /Encoding /Identity-H \
              /DescendantFonts [6 0 R] /ToUnicode 7 0 R >>"
                .to_vec(),
            b"<< /Type /Font /Subtype /CIDFontType0 /BaseFont /HeiseiKakuGo-W5 \
              /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 2 >> /DW 1000 >>"
                .to_vec(),
            stream("", cmap.as_bytes()),
        ],
    )
}

/// 日本語（UniJIS-UCS2-H・ToUnicode なし・フォント非埋め込み。reportlab の CID フォントと同じ形）。
#[allow(dead_code)]
pub fn text_ja_unijis(text: &str) -> Vec<u8> {
    let hex: String = text.encode_utf16().map(|u| format!("{u:04X}")).collect();
    doc(
        &[format!("BT /F1 24 Tf 50 780 Td <{hex}> Tj ET\n").into_bytes()],
        "/Font << /F1 5 0 R >>",
        |_| String::new(),
        "",
        vec![
            b"<< /Type /Font /Subtype /Type0 /BaseFont /HeiseiMin-W3 /Encoding /UniJIS-UCS2-H \
              /DescendantFonts [6 0 R] >>"
                .to_vec(),
            b"<< /Type /Font /Subtype /CIDFontType0 /BaseFont /HeiseiMin-W3 \
              /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 2 >> /DW 1000 >>"
                .to_vec(),
        ],
    )
}

/// 注釈（リンク・付箋・蛍光ペン・テキストボックス）。外部 URI のリンクを含む。
pub fn annotations() -> Vec<u8> {
    let annots = [
        "<< /Type /Annot /Subtype /Link /Rect [50 770 200 790] /Border [0 0 0] \
         /A << /S /URI /URI (https://example.com/) >> >>",
        "<< /Type /Annot /Subtype /Text /Rect [300 770 320 790] /Contents (note) /Name /Note >>",
        "<< /Type /Annot /Subtype /Highlight /Rect [50 770 200 790] \
         /QuadPoints [50 790 200 790 50 770 200 770] /C [1 1 0] >>",
        "<< /Type /Annot /Subtype /FreeText /Rect [50 700 250 740] /Contents (box) \
         /DA (/Helv 12 Tf 0 g) >>",
    ];
    let refs: String = (0..annots.len())
        .map(|i| format!("{} 0 R ", 5 + i))
        .collect();
    doc(
        &[text_at("F1", 774, "Link text").into_bytes()],
        HELV,
        |_| format!("/Annots [{refs}]"),
        "",
        annots.iter().map(|a| a.as_bytes().to_vec()).collect(),
    )
}

/// フォーム（テキスト欄・チェックボックス）と、署名前の署名欄。署名そのものは 5a。
pub fn form_with_sig_field() -> Vec<u8> {
    let fields = [
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (PPEW) /Rect [50 700 250 720] \
         /DA (/Helv 12 Tf 0 g) /P 3 0 R >>",
        "<< /Type /Annot /Subtype /Widget /FT /Btn /T (agree) /V /Off /AS /Off \
         /Rect [50 660 66 676] /P 3 0 R >>",
        "<< /Type /Annot /Subtype /Widget /FT /Sig /T (sign) /Rect [50 560 250 620] /P 3 0 R >>",
    ];
    let refs: String = (0..fields.len())
        .map(|i| format!("{} 0 R ", 5 + i))
        .collect();
    doc(
        &[text_at("F1", 774, "Form").into_bytes()],
        HELV,
        |_| format!("/Annots [{refs}]"),
        &format!(
            "/AcroForm << /Fields [{refs}] /DA (/Helv 0 Tf 0 g) /SigFlags 0 \
             /DR << /Font << /Helv << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>"
        ),
        fields.iter().map(|a| a.as_bytes().to_vec()).collect(),
    )
}

/// 1 ページ。内容ストリームを自由に書く（`/F1` は Helvetica）。段落の推定（text_edit）の見本用。
pub fn text_page(content: &str) -> Vec<u8> {
    doc(
        &[content.as_bytes().to_vec()],
        HELV,
        |_| String::new(),
        "",
        vec![],
    )
}

/// フォントの辞書・Page 辞書に足す文字列を指定する1ページ。
#[allow(dead_code)]
pub fn page_with(content: &str, font: &str, page_extra: &str) -> Vec<u8> {
    doc(
        &[content.as_bytes().to_vec()],
        &format!("/Font << /F1 << {font} >> >>"),
        |_| page_extra.to_string(),
        "",
        vec![],
    )
}

/// `size` pt で `lines` を `x` から `leading` 間隔で下へ並べる内容（Helvetica）。
pub fn lines_at(x: i32, top: i32, size: i32, leading: i32, lines: &[&str]) -> String {
    let mut s = String::new();
    for (i, l) in lines.iter().enumerate() {
        s += &format!(
            "BT /F1 {size} Tf {x} {} Td ({l}) Tj ET\n",
            top - leading * i as i32
        );
    }
    s
}

/// 日本語の横書き（text_ja と同じ非埋め込みの Type0）を `lines` 行、`size` pt・`leading` 間隔で。
pub fn text_ja_lines(lines: &[&str], size: i32, leading: i32) -> Vec<u8> {
    let mut chars: Vec<char> = lines.iter().flat_map(|l| l.chars()).collect();
    chars.sort();
    chars.dedup();
    let code = |c: char| chars.iter().position(|x| *x == c).map_or(0, |i| i + 1);
    let map: String = chars
        .iter()
        .map(|c| {
            let u: String = c
                .encode_utf16(&mut [0; 2])
                .iter()
                .map(|w| format!("{w:04X}"))
                .collect();
            format!("<{:04X}> <{u}>\n", code(*c))
        })
        .collect();
    let cmap = format!(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
         /CMapName /Adobe-Identity-UCS def /CMapType 2 def\n\
         1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
         {} beginbfchar\n{map}endbfchar\nendcmap end end",
        chars.len()
    );
    let mut content = String::new();
    for (i, l) in lines.iter().enumerate() {
        let hex: String = l.chars().map(|c| format!("{:04X}", code(c))).collect();
        content += &format!(
            "BT /F1 {size} Tf 50 {} Td <{hex}> Tj ET\n",
            780 - leading * i as i32
        );
    }
    doc(
        &[content.into_bytes()],
        "/Font << /F1 5 0 R >>",
        |_| String::new(),
        "",
        vec![
            b"<< /Type /Font /Subtype /Type0 /BaseFont /HeiseiKakuGo-W5 /Encoding /Identity-H \
              /DescendantFonts [6 0 R] /ToUnicode 7 0 R >>"
                .to_vec(),
            b"<< /Type /Font /Subtype /CIDFontType0 /BaseFont /HeiseiKakuGo-W5 \
              /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 2 >> /DW 1000 >>"
                .to_vec(),
            stream("", cmap.as_bytes()),
        ],
    )
}

fn all() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("100pages.pdf", pages(100)),
        ("text_en.pdf", text_en()),
        ("text_ja.pdf", text_ja()),
        ("subset_name.pdf", text_subset_name()),
        ("annotations.pdf", annotations()),
        ("form_sigfield.pdf", form_with_sig_field()),
    ]
}

#[test]
fn every_fixture_opens_in_hayro_and_lopdf() {
    let l = Limits::default();
    for (name, data) in all() {
        assert!(data.len() < 1 << 20, "{name}");
        open_hayro(data.clone(), "", &l).unwrap_or_else(|e| panic!("{name}: hayro {e:?}"));
        open_lopdf(&data, "", &l).unwrap_or_else(|e| panic!("{name}: lopdf {e:?}"));
    }
}

#[test]
fn page_counts_and_structure() {
    let l = Limits::default();
    let count = |d: Vec<u8>| open_hayro(d, "", &l).unwrap().pages().len();
    assert_eq!(count(pages(100)), 100);
    assert_eq!(count(text_en()), 1);
    let doc = open_lopdf(&annotations(), "", &l).unwrap();
    let page = doc.get_pages()[&1];
    assert_eq!(doc.get_page_annotations(page).unwrap().len(), 4);
    let doc = open_lopdf(&form_with_sig_field(), "", &l).unwrap();
    let af = doc.catalog().unwrap().get(b"AcroForm").unwrap();
    assert!(
        af.as_dict()
            .unwrap()
            .get(b"Fields")
            .unwrap()
            .as_array()
            .unwrap()
            .len()
            == 3
    );
}

#[test]
fn write_fixtures_when_asked() {
    let Ok(dir) = std::env::var("PPEW_WRITE_PDF_FIXTURES") else {
        return;
    };
    for (name, data) in all() {
        std::fs::write(std::path::Path::new(&dir).join(name), data).unwrap();
    }
}

// ---- 段落の推定（PD-M1-6、POC-003）。結果の形は text_edit のドキュメントのとおり ----

use ppew_pdfcore::load::{Limit, OpenError};
use ppew_pdfcore::text_edit::{EditUnit, TextBlock, page_text_blocks};

fn blocks(pdf: Vec<u8>) -> Vec<TextBlock> {
    let l = Limits::default();
    let pdf = open_hayro(pdf, "", &l).unwrap();
    page_text_blocks(&pdf, 0, &l).unwrap()
}

fn shape(b: &[TextBlock]) -> Vec<(EditUnit, Vec<&str>)> {
    b.iter()
        .map(|b| (b.unit, b.lines.iter().map(|l| l.text.as_str()).collect()))
        .collect()
}

const P1: [&str; 4] = [
    "the quick brown fox jumps over",
    "a lazy dog and then runs into",
    "the forest where owls are still",
    "awake",
];

#[test]
fn text_edit_poc_one_paragraph() {
    let b = blocks(text_page(&lines_at(50, 780, 12, 16, &P1)));
    assert_eq!(shape(&b), vec![(EditUnit::Paragraph, P1.to_vec())]);
    assert!((b[0].lines[0].font_size - 12.0).abs() < 0.01);
    // 左上原点・下向き: 最初の行の基線は 842 - 780。
    assert!((b[0].lines[0].baseline - 62.0).abs() < 0.01);
    assert!((b[0].lines[1].baseline - 78.0).abs() < 0.01);
    assert!((b[0].lines[0].x0 - 50.0).abs() < 0.5);
}

#[test]
fn text_edit_poc_two_paragraphs() {
    let a = [
        "the quick brown fox jumps over",
        "a lazy dog and then runs into",
        "the forest",
    ];
    let c = ["owls are still awake in the", "dark and watch"];
    // 段落の間は行の間隔より広い（16 → 28）。
    let content = lines_at(50, 780, 12, 16, &a) + &lines_at(50, 780 - 32 - 28, 12, 16, &c);
    let b = blocks(text_page(&content));
    assert_eq!(
        shape(&b),
        vec![
            (EditUnit::Paragraph, a.to_vec()),
            (EditUnit::Paragraph, c.to_vec())
        ]
    );
}

#[test]
fn text_edit_poc_heading_then_body() {
    let body = [
        "the quick brown fox jumps over",
        "a lazy dog and then runs into",
        "the forest",
    ];
    let content = lines_at(50, 780, 20, 24, &["Chapter One"]) + &lines_at(50, 744, 12, 16, &body);
    let b = blocks(text_page(&content));
    assert_eq!(
        shape(&b),
        vec![
            (EditUnit::Paragraph, vec!["Chapter One"]),
            (EditUnit::Paragraph, body.to_vec())
        ]
    );
}

#[test]
fn text_edit_poc_first_line_indent() {
    let content = lines_at(70, 780, 12, 16, &P1[..1]) + &lines_at(50, 764, 12, 16, &P1[1..]);
    let b = blocks(text_page(&content));
    assert_eq!(shape(&b), vec![(EditUnit::Paragraph, P1.to_vec())]);
}

#[test]
fn text_edit_poc_japanese_horizontal() {
    let l = [
        "日本語の文章をここに書いて段落",
        "として流し込み直せるかを確かめ",
        "る。",
    ];
    let b = blocks(text_ja_lines(&l, 12, 18));
    assert_eq!(shape(&b), vec![(EditUnit::Paragraph, l.to_vec())]);
}

#[test]
fn text_edit_poc_table_is_single_lines() {
    let content = lines_at(50, 780, 12, 16, &["Name", "Apple"])
        + &lines_at(300, 780, 12, 16, &["Qty", "3"])
        + &lines_at(450, 780, 12, 16, &["Price", "120"]);
    let b = blocks(text_page(&content));
    assert_eq!(b.len(), 6);
    assert!(
        b.iter()
            .all(|b| b.unit == EditUnit::SingleLine && b.lines.len() == 1)
    );
    assert_eq!(b[0].lines[0].text, "Name");
}

#[test]
fn text_edit_poc_rotated_is_single_line() {
    let c = "BT /F1 14 Tf 0.7071 0.7071 -0.7071 0.7071 100 500 Tm (slanted text) Tj ET\n";
    let b = blocks(text_page(c));
    assert_eq!(
        shape(&b),
        vec![(EditUnit::SingleLine, vec!["slanted text"])]
    );
}

#[test]
fn text_edit_poc_overlap_is_single_line() {
    let c = "BT /F1 12 Tf 50 700 Td (OVERLAPPING WORDS) Tj ET\nBT /F1 12 Tf 60 700 Td (second layer) Tj ET\n";
    let b = blocks(text_page(c));
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].unit, EditUnit::SingleLine);
}

#[test]
fn text_edit_poc_invisible_text_is_skipped() {
    let c =
        "BT /F1 12 Tf 3 Tr 50 700 Td (hidden) Tj ET\nBT /F1 12 Tf 0 Tr 50 600 Td (shown) Tj ET\n";
    let b = blocks(text_page(c));
    assert_eq!(shape(&b), vec![(EditUnit::Paragraph, vec!["shown"])]);
}

#[test]
fn text_edit_poc_limits_are_exact() {
    let data = text_page(&lines_at(50, 780, 12, 16, &["abcde", "fghij"]));
    let ok = Limits {
        max_text_chars: 10,
        max_text_lines: 2,
        ..Limits::default()
    };
    let pdf = open_hayro(data, "", &ok).unwrap();
    assert!(page_text_blocks(&pdf, 0, &ok).is_ok());
    let chars = Limits {
        max_text_chars: 9,
        ..ok.clone()
    };
    assert_eq!(
        page_text_blocks(&pdf, 0, &chars),
        Err(OpenError::TooLarge(Limit::TextChars))
    );
    let lines = Limits {
        max_text_lines: 1,
        ..ok
    };
    assert_eq!(
        page_text_blocks(&pdf, 0, &lines),
        Err(OpenError::TooLarge(Limit::TextLines))
    );
    assert_eq!(
        page_text_blocks(&pdf, 5, &Limits::default()),
        Err(OpenError::Invalid)
    );
}

/// pdftotext で文字を取る。ツールが無い（起動できない）ときは None を返し、呼び元は飛ばす。
/// Windows の pdftotext は指定しないと Latin-1 で出して日本語を落とすので、UTF-8 を指定する。
pub fn pdftotext(path: &std::path::Path) -> Option<String> {
    let out = std::process::Command::new("pdftotext")
        .args(["-enc", "UTF-8"])
        .arg(path)
        .arg("-")
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}
