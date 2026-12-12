//! 自作の PDF 見本（PD-M1-2e、G-14）。人の資料は使わず、手で組み立てる。
//!
//! 書き出し: `PPEW_WRITE_PDF_FIXTURES=<dir> cargo test -p ppew-pdfcore --test fixtures`
//! （pdfinfo・pdftotext での確認や pdf-bench-open 用。生成物はコミットしない）。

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
