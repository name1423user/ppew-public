//! WR-M4-6a: Markdown の書き出し（記号の逃がし・書けない書式の一覧・.md → 保存 → 開き直し）。
use ppew_wml::formats::load_markdown_bytes;
use ppew_wml::model::*;
use ppew_wml::save_text::{markdown_losses, save_md};

fn plain(t: &str) -> Block {
    Block::Paragraph(Paragraph {
        runs: vec![Run {
            text: t.into(),
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

fn text_of(b: &Block) -> String {
    match b {
        Block::Paragraph(p) => p.runs.iter().map(|r| r.text.as_str()).collect(),
        _ => String::new(),
    }
}

#[test]
fn markdown_roundtrip_special_characters_stay_literal() {
    let texts = [
        "a*b_c",
        "[x](y)",
        "# 見出しではない",
        "- 箇条書きではない",
        "1. 番号ではない",
        "`code`",
        "<b>tag</b>",
        "a & b &amp; c",
        "back\\slash",
        "> 引用ではない",
        "+ plus",
        "---",
        "===",
        "2) 括弧",
        "日本語の**文**",
    ];
    let mut d = Document::new_blank();
    d.body = texts.iter().map(|t| plain(t)).collect();
    let md = save_md(&d, false).unwrap();
    let back = load_markdown_bytes(&md).unwrap();
    let got: Vec<String> = back.doc.body.iter().map(text_of).collect();
    assert_eq!(got, texts);
    for b in &back.doc.body {
        let Block::Paragraph(p) = b else { panic!() };
        assert!(p.style_id.is_none() && p.numbering.is_none());
    }
}

#[test]
fn markdown_roundtrip_code_paragraph_is_not_escaped() {
    let src = "    a*b_c\n";
    let l = load_markdown_bytes(src.as_bytes()).unwrap();
    let out = String::from_utf8(save_md(&l.doc, false).unwrap()).unwrap();
    assert!(out.contains("a*b_c") && !out.contains("\\*"));
    let again = load_markdown_bytes(out.as_bytes()).unwrap();
    assert_eq!(again.doc.body, l.doc.body);
}

#[test]
fn markdown_roundtrip_losses_list() {
    let l = load_markdown_bytes(
        "# 見出し\n\n本文 **太**\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n".as_bytes(),
    )
    .unwrap();
    assert!(markdown_losses(&l.doc).is_empty());

    let mut d = l.doc.clone();
    d.comments.push(Comment::default());
    d.headers_footers.push(HeaderFooter {
        kind: HeaderFooterKind::Header,
        scope: HeaderFooterScope::Default,
        blocks: vec![],
        wrapped: vec![],
        source: Source::default(),
    });
    if let Block::Paragraph(p) = &mut d.body[1] {
        p.props.before = Some(120);
        p.revisions.push(RevisionMark {
            id: 1,
            kind: RevisionKind::Insert,
            author: "A".into(),
            date: "d".into(),
            start: 0,
            end: 1,
            text: "本".into(),
            old_format: None,
            old_style: None,
        });
        p.style_id = Some("Title".into());
    }
    if let Block::Table(t) = &mut d.body[2] {
        t.layout.col_widths = vec![Some(100)];
    }
    d.sections.push(Section {
        landscape: true,
        ..Default::default()
    });
    let v = markdown_losses(&d);
    for want in [
        "コメント",
        "ヘッダー・フッター",
        "変更履歴",
        "段落のスタイル",
        "段落の間隔・インデント・改ページ",
        "表の幅・結合・罫線・塗り",
        "ページ設定（段・向き・セクション）",
    ] {
        assert!(v.iter().any(|x| x == want), "{want} がありません: {v:?}");
    }
    // 保存はできる（書けない書式は一覧で知らせ、本文は書く）
    assert!(save_md(&d, false).is_ok());
}

#[test]
fn markdown_links_and_images_keep_their_paths_without_loading_them() {
    let src = "see [**site**](https://example.com/a_b) and ![pic](<img/a b.png>) end\n";
    let l = load_markdown_bytes(src.as_bytes()).unwrap();
    let Block::Paragraph(p) = &l.doc.body[0] else {
        panic!()
    };
    let links: Vec<_> = p.runs.iter().filter_map(|r| r.md_link.clone()).collect();
    assert_eq!(links.len(), 2);
    assert!(!links[0].image && links[0].url == "https://example.com/a_b");
    assert!(links[1].image && links[1].url == "img/a b.png");
    // 画像は読まない（AC-028）: 画像のモデルには何も足されない
    assert!(l.doc.images.is_empty() && p.images.is_empty());
    assert!(markdown_losses(&l.doc).is_empty());
    let out = String::from_utf8(save_md(&l.doc, false).unwrap()).unwrap();
    assert!(out.contains("[**site**](https://example.com/a_b)"), "{out}");
    assert!(out.contains("![pic](<img/a b.png>)"), "{out}");
    // 開き直しても同じ
    let again = load_markdown_bytes(out.as_bytes()).unwrap();
    let Block::Paragraph(q) = &again.doc.body[0] else {
        panic!()
    };
    let urls: Vec<_> = q
        .runs
        .iter()
        .filter_map(|r| r.md_link.as_ref().map(|l| l.url.clone()))
        .collect();
    assert_eq!(urls, ["https://example.com/a_b", "img/a b.png"]);
}

/// 書き戻すと失われる要素がある .md は `replaced`（上書き禁止）になる。
#[test]
fn markdown_lossy_source_is_not_overwritten() {
    for src in [
        "a <span>x</span> b\n",
        "<div>\nx\n</div>\n",
        "a\n\n<!-- memo -->\n",
        "> quote\n",
        "a\n\n---\n\nb\n",
        "---\ntitle: x\n---\n\na\n",
        "~~gone~~\n",
        "a `code` b\n",
        "```rust\nlet a;\n```\n",
        "```\na\nb\n```\n",
        "3. c\n",
        "[a](u \"t\")\n",
        "a\n\n[unused]: http://example.com\n",
    ] {
        let l = load_markdown_bytes(src.as_bytes()).unwrap();
        assert!(l.replaced, "{src:?}");
        assert!(save_md(&l.doc, l.replaced).is_err(), "{src:?}");
    }
    for src in [
        "# h\n\ntext **b** *i* [a](u) ![x](y.png)\n",
        "Setext\n===\n\n* a\n* b\n\n1. c\n2. d\n",
        "a\r\nb\r\n\r\n| a |\r\n| - |\r\n| 1 |\r\n",
        "<http://example.com>\n",
    ] {
        assert!(
            !load_markdown_bytes(src.as_bytes()).unwrap().replaced,
            "{src:?}"
        );
    }
}

#[test]
fn run_formatting_that_md_cannot_write_is_listed() {
    let base = Run {
        text: "a".into(),
        ..Default::default()
    };
    for r in [
        Run {
            underline: true,
            ..base.clone()
        },
        Run {
            strike: true,
            ..base.clone()
        },
        Run {
            vert_align: Some(VertAlign::Superscript),
            ..base.clone()
        },
        Run {
            font: Some("x".into()),
            ..base.clone()
        },
        Run {
            size: Some(20),
            ..base.clone()
        },
        Run {
            color: Some("FF0000".into()),
            ..base.clone()
        },
    ] {
        let mut d = Document::new_blank();
        d.body = vec![Block::Paragraph(Paragraph {
            runs: vec![r.clone()].into(),
            ..Default::default()
        })];
        assert_eq!(markdown_losses(&d), ["文字の書式"], "{r:?}");
    }
}
