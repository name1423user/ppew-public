use ppew_wml::formats::*;
use ppew_wml::model::*;

fn para(d: &Document, i: usize) -> &Paragraph {
    match &d.body[i] {
        Block::Paragraph(p) => p,
        _ => panic!("not a paragraph"),
    }
}

#[test]
fn txt_encodings() {
    let l = load_text_bytes("あい\nう".as_bytes()).unwrap();
    assert!(!l.replaced);
    assert_eq!(l.doc.body.len(), 2);
    assert_eq!(para(&l.doc, 0).runs[0].text, "あい");
    // BOM 付き UTF-8 は BOM を本文に残さない
    let l = load_text_bytes(b"\xEF\xBB\xBFab").unwrap();
    assert_eq!(para(&l.doc, 0).runs[0].text, "ab");
    // Shift_JIS（「あ」= 82 A0）
    let l = load_text_bytes(b"\x82\xA0").unwrap();
    assert!(!l.replaced);
    assert_eq!(para(&l.doc, 0).runs[0].text, "あ");
    // どれでも読めない → 置き換えて、置き換えた印（D-065）
    let l = load_text_bytes(b"a\xFF\xFFb").unwrap();
    assert!(l.replaced);
}

#[test]
fn txt_size_limit_exact() {
    assert!(load_text_limited(b"abcd", 4).is_ok());
    assert!(load_text_limited(b"abcde", 4).is_err());
    assert!(load_markdown_limited(b"abcd", 4).is_ok());
    assert!(load_markdown_limited(b"abcde", 4).is_err());
}

#[test]
fn markdown_structure() {
    let md = "# 見出し\n\n本文 **太** *斜*\n\n- a\n  - b\n\n1. x\n\n```\ncode\n```\n\n| h1 | h2 |\n|---|---|\n| c1 | c2 |\n\n[リンク](http://example.com/x) ![alt](http://example.com/i.png)\n";
    let d = load_markdown_bytes(md.as_bytes()).unwrap().doc;
    assert_eq!(para(&d, 0).style_id.as_deref(), Some("Heading1"));
    let p = para(&d, 1);
    assert_eq!(p.runs.len(), 4);
    assert!(p.runs[1].bold && !p.runs[1].italic);
    assert!(p.runs[3].italic);
    let (a, b, x) = (para(&d, 2), para(&d, 3), para(&d, 4));
    assert_eq!(
        a.numbering,
        Some(NumRef {
            num_id: 1,
            level: 0
        })
    );
    assert_eq!(
        b.numbering,
        Some(NumRef {
            num_id: 1,
            level: 1
        })
    );
    assert_eq!(
        x.numbering,
        Some(NumRef {
            num_id: 2,
            level: 0
        })
    );
    assert!(d.numbering.level(2, 0).is_some());
    let code = para(&d, 5);
    assert_eq!(code.style_id.as_deref(), Some("Code"));
    assert_eq!(code.runs[0].text, "code\n");
    let Block::Table(t) = &d.body[6] else {
        panic!()
    };
    assert_eq!(t.rows.len(), 2);
    assert!(t.rows[0].is_header && !t.rows[1].is_header);
    assert_eq!(t.rows[1].cells.len(), 2);
    // リンク・画像は文字だけ。URL は本文に出ない
    let last = para(&d, 7);
    let all: String = last.runs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(all, "リンク alt");
    assert!(d.images.is_empty());
    assert!(d.styles.iter().any(|s| s.id == "Heading1"));
}
