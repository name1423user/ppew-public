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

fn zip_of(parts: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in parts {
        w.start_file(*n, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[test]
fn docm_keeps_macro_part_unexecuted() {
    let ct = br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.ms-word.document.macroEnabled.main+xml"/></Types>"#;
    let rels = br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let doc = br#"<?xml version="1.0"?><w:document xmlns:w="w"><w:body><w:p><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"#;
    let macro_bytes = b"\xD0\xCF\x11\xE0 not run";
    let bytes = zip_of(&[
        ("[Content_Types].xml", ct),
        ("_rels/.rels", rels),
        ("word/document.xml", doc),
        ("word/vbaProject.bin", macro_bytes),
    ]);
    let d = ppew_wml::docx::load_docx_bytes(bytes.clone()).unwrap();
    assert!(d.has_macros);
    let out = ppew_wml::save::roundtrip_bytes(bytes).unwrap();
    let pkg = ppew_core::package::open_package_bytes(out, &Default::default()).unwrap();
    assert_eq!(pkg.read_part("/word/vbaProject.bin").unwrap(), macro_bytes);
}

#[test]
fn save_modes() {
    use ppew_wml::formats::{Format, SaveMode};
    let m = |e| Format::from_extension(e).unwrap().save_mode();
    assert_eq!(m("DOCX"), SaveMode::InPlace);
    assert_eq!(m("docm"), SaveMode::InPlace);
    assert_eq!(m("doc"), SaveMode::DocxSaveAsOnly);
    assert_eq!(m("rtf"), SaveMode::DocxSaveAsOnly);
    assert_eq!(m("txt"), SaveMode::InPlaceOrDocxSaveAs);
    assert_eq!(m("md"), SaveMode::InPlaceOrDocxSaveAs);
    assert!(Format::from_extension("pdf").is_none());
}

mod doc {
    use ppew_wml::legacy::*;

    #[test]
    fn not_ole_is_refused() {
        assert!(!is_ole(b"PK\x03\x04"));
        assert!(load_doc_bytes(b"PK\x03\x04abcd").is_err());
        assert!(load_doc_bytes(b"").is_err());
    }

    #[test]
    fn broken_ole_does_not_panic() {
        let magic = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        // 先頭だけ正しい・途中で切れた・ごみが続く .doc（AC-026）
        for tail in [
            vec![],
            vec![0u8; 16],
            vec![0xFF; 600],
            (0..=255u8).cycle().take(4096).collect(),
        ] {
            let mut b = magic.to_vec();
            b.extend(tail);
            assert!(load_doc_bytes(&b).is_err());
        }
    }

    /// 見本の .doc（環境変数 PPEW_FIXTURES の writer/ の下。無ければ飛ばす）が開けて文字がある。
    #[test]
    fn external_doc_fixtures_open() {
        let Ok(dir) = std::env::var("PPEW_FIXTURES") else {
            return;
        };
        let Ok(rd) = std::fs::read_dir(std::path::Path::new(&dir).join("writer")) else {
            return;
        };
        for p in rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "doc"))
        {
            let l = load_doc_bytes(&std::fs::read(&p).unwrap()).unwrap();
            assert!(!l.doc.body.is_empty(), "{p:?}");
        }
    }
}

mod rtf {
    use ppew_wml::model::*;
    use ppew_wml::rtf::*;

    fn text(b: &Block) -> String {
        match b {
            Block::Paragraph(p) => p.runs.iter().map(|r| r.text.as_str()).collect(),
            _ => String::from("<表>"),
        }
    }

    #[test]
    fn japanese_via_codepage_and_unicode() {
        // `\'82\'a0` = Shift_JIS の「あ」、`\u12356?` = 「い」（uc1 の代替文字 ? を読み飛ばす）、改行・タブ・記号
        let src = br"{\rtf1\ansi\ansicpg932\deff0{\fonttbl{\f0 MS Mincho;}}{\colortbl;\red0\green0\blue0;}
\pard \'82\'a0\u12356?x\tab y\par second {\b bold}{\i  it}\par}";
        let l = load_rtf_bytes(src).unwrap();
        assert!(!l.replaced);
        assert_eq!(text(&l.doc.body[0]), "あいx\ty");
        assert_eq!(text(&l.doc.body[1]), "second bold it");
        let Block::Paragraph(p) = &l.doc.body[1] else {
            panic!()
        };
        assert!(
            p.runs
                .iter()
                .any(|r| r.text == "bold" && r.bold && !r.italic)
        );
        assert!(
            p.runs
                .iter()
                .any(|r| r.text == " it" && r.italic && !r.bold)
        );
        // フォント表・色表は文字にならない
        assert!(!l.doc.body.iter().any(|b| text(b).contains("Mincho")));
    }

    #[test]
    fn uc2_skips_two_fallback_bytes_and_surrogates() {
        let src = br"{\rtf1\ansicpg932\uc2\u12354\'82\'a0z \u-10179\u-8704?}";
        let l = load_rtf_bytes(src).unwrap();
        assert_eq!(text(&l.doc.body[0]), "あz \u{1F600}");
    }

    #[test]
    fn table_rows_and_cells() {
        let src = br"{\rtf1\ansi\trowd\cellx1000\cellx2000\intbl a\cell b\cell\row\trowd\cellx1000\cellx2000\intbl c\cell d\cell\row\pard after\par}";
        let l = load_rtf_bytes(src).unwrap();
        let Block::Table(t) = &l.doc.body[0] else {
            panic!("{:?}", l.doc.body)
        };
        assert_eq!((t.rows.len(), t.rows[0].cells.len()), (2, 2));
        assert_eq!(text(&t.rows[1].cells[1][0]), "d");
        assert_eq!(text(&l.doc.body[1]), "after");
    }

    #[test]
    fn pictures_and_ignorable_groups_are_skipped() {
        let src = br"{\rtf1 a{\pict\pngblip 89504e47}b{\*\unknown secret}c\'zz}";
        let l = load_rtf_bytes(src).unwrap();
        assert_eq!(text(&l.doc.body[0]), "abczz");
        assert!(l.replaced); // `\'zz` は読めない
    }

    #[test]
    fn broken_files_are_refused_or_partial() {
        assert!(load_rtf_bytes(b"").is_err());
        assert!(load_rtf_bytes(b"plain text").is_err());
        assert!(load_rtf_bytes(br"{\rtf1 a}}").is_ok()); // 閉じた後のごみは読まない
        assert!(load_rtf_bytes(br"{\rtf1 a}}").unwrap().doc.body.len() == 1);
        // `\bin` が残りより長い
        assert!(load_rtf_bytes(br"{\rtf1 \bin999999999 ab}").is_err());
        // 途中で切れた: 読めた所まで、上書きは断る
        let l = load_rtf_bytes(br"{\rtf1 abc{\b de").unwrap();
        assert!(l.replaced);
        assert_eq!(text(&l.doc.body[0]), "abcde");
    }

    #[test]
    fn depth_limit_exact_and_over() {
        let mk = |n: usize| format!("{{\\rtf1{}a{}", "{".repeat(n - 1), "}".repeat(n));
        assert!(load_rtf_bytes(mk(MAX_DEPTH).as_bytes()).is_ok());
        assert!(load_rtf_bytes(mk(MAX_DEPTH + 1).as_bytes()).is_err());
    }

    #[test]
    fn size_limit_exact_and_over() {
        let b = br"{\rtf1 a}";
        assert!(load_rtf_limited(b, b.len()).is_ok());
        assert!(load_rtf_limited(b, b.len() - 1).is_err());
    }

    /// どこで切っても・どのバイトを壊しても落ちない（AC-026）。
    #[test]
    fn every_truncation_and_corruption_is_safe() {
        let src = br"{\rtf1\ansicpg932{\fonttbl{\f0 x;}}\uc2\u12354\'82\'a0 {\b a}\trowd\intbl b\cell\row\par{\pict 00ff}\bin3 abc}".to_vec();
        for n in 0..src.len() {
            let _ = load_rtf_bytes(&src[..n]);
            let mut c = src.clone();
            c[n] = 0xFF;
            let _ = load_rtf_bytes(&c);
            c[n] = b'\\';
            let _ = load_rtf_bytes(&c);
        }
    }
}

#[test]
fn block_limit_exact_txt_md_rtf() {
    assert!(load_text_with_blocks(b"a\nb\nc", 1 << 10, 3).is_ok());
    assert!(load_text_with_blocks(b"a\nb\nc\nd", 1 << 10, 3).is_err());
    assert!(load_markdown_with_blocks(b"a\n\nb\n\nc", 1 << 10, 3).is_ok());
    assert!(load_markdown_with_blocks(b"a\n\nb\n\nc\n\nd", 1 << 10, 3).is_err());
    let rtf = |n: usize| format!("{{\\rtf1 {}}}", "x\\par ".repeat(n)).into_bytes();
    let ok = ppew_wml::rtf::load_rtf_with_blocks(&rtf(3), 1 << 10, 3);
    let n = ok.as_ref().map(|l| l.doc.body.len()).unwrap_or(0);
    assert!(n > 0 && n <= 3, "n={n}");
    assert!(ppew_wml::rtf::load_rtf_with_blocks(&rtf(4), 1 << 10, n).is_err());
}

#[test]
fn docm_save_as_decision() {
    assert_eq!(
        docm_save_as_target(true, "docx"),
        DocmSaveAs::ConfirmMacroLoss
    );
    assert_eq!(docm_save_as_target(true, "DOCM"), DocmSaveAs::Plain);
    assert_eq!(docm_save_as_target(false, "docx"), DocmSaveAs::Plain);
}

/// 上限は読みながら数える（超えた所で打ち切り、後ろは読まない）。表の行・セル、文字の区切りも数える。
#[test]
fn rtf_limit_counts_while_reading_exact_and_over() {
    use ppew_wml::docx::LoadError;
    use ppew_wml::rtf::load_rtf_with_blocks as load;
    let too_complex = |src: &str, max| {
        matches!(
            load(src.as_bytes(), 1 << 10, max),
            Err(LoadError::TooComplex)
        )
    };
    // 後ろの壊れた \bin まで読むと BadFormat になる
    assert!(too_complex(r"{\rtf1 \par\par\par\par\bin999999999 }", 3));
    // 空の段落だけでなく、セル（3）+ 行（1）
    let row = r"{\rtf1\trowd\cell\cell\cell\row}";
    assert!(load(row.as_bytes(), 1 << 10, 4).is_ok());
    assert!(too_complex(row, 3));
    let rows = r"{\rtf1\row\row\row}";
    assert!(load(rows.as_bytes(), 1 << 10, 3).is_ok());
    assert!(too_complex(rows, 2));
    // 1つの段落の中の文字の区切り
    let runs = r"{\rtf1 a{}b{}c}";
    assert!(load(runs.as_bytes(), 1 << 10, 3).is_ok());
    assert!(too_complex(runs, 2));
}

/// WR-M5-1m: rtf の制御語と境目（mutants の漏れ直し）。
mod rtf_words {
    use ppew_wml::docx::LoadError;
    use ppew_wml::formats::Loaded;
    use ppew_wml::model::*;
    use ppew_wml::rtf::load_rtf_bytes;

    fn load(body: &[u8]) -> Result<Loaded, LoadError> {
        load_rtf_bytes(&[b"{\\rtf1 ", body].concat())
    }

    fn line(p: &Paragraph) -> String {
        p.runs.iter().map(|r| r.text.as_str()).collect()
    }

    fn lines(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|b| match b {
                Block::Paragraph(p) => line(p),
                _ => "table".into(),
            })
            .collect()
    }

    fn text(body: &[u8]) -> Vec<String> {
        lines(&load(body).unwrap().doc.body)
    }

    #[test]
    fn code_pages() {
        for (cp, hex, want) in [
            (936, r"\'d6\'d0", "中"),
            (949, r"\'b0\'a1", "가"),
            (950, r"\'a4\'a4", "中"),
            (65001, r"\'c3\'a9", "é"),
            (1251, r"\'e0", "а"),
        ] {
            let body = format!("\\ansicpg{cp} {hex}}}");
            assert_eq!(text(body.as_bytes()), [want], "{cp}");
        }
    }

    #[test]
    fn symbols_and_words() {
        assert_eq!(text(br"a\{b\}c\\}"), [r"a{b}c\"]);
        assert_eq!(text(br"\uc1\u12354\{x}"), ["あx"]);
        assert_eq!(text(br"a\~b\_c}"), ["a\u{a0}b\u{2011}c"]);
        assert_eq!(text(b"a\\\nb{\\*\\x \\\n}c}"), ["a", "bc"]);
        assert_eq!(text(br"a\;12 b}"), ["a12 b"]);
        assert_eq!(text(br"a\zz12345678901 b}"), ["a1 b"]);
        let words = br"\line \page \emdash \endash \bullet \lquote \rquote \ldblquote \rdblquote }";
        assert_eq!(
            text(words),
            ["\n\u{c}\u{2014}\u{2013}\u{2022}\u{2018}\u{2019}\u{201c}\u{201d}"]
        );
        let l = load(br"\u-8704?}").unwrap();
        assert!(l.replaced);
        let l = load(br"\b a\plain b}").unwrap();
        let Block::Paragraph(p) = &l.doc.body[0] else {
            panic!()
        };
        assert_eq!(
            p.runs.iter().map(|r| r.bold).collect::<Vec<_>>(),
            [true, false]
        );
    }

    #[test]
    fn bin_skips_exactly_its_bytes() {
        assert_eq!(text(br"a\bin2 xxb}"), ["ab"]);
        assert!(load(br"a\bin3 xxx").is_ok());
        assert!(load(br"a\bin4 xxx").is_err());
    }

    #[test]
    fn table_boundaries() {
        assert_eq!(text(br"before\trowd a\cell\row}"), ["before", "table"]);
        assert_eq!(text(b"abc"), ["abc"]);
        let cells = |body: &[u8]| {
            let l = load(body).unwrap();
            let Block::Table(t) = &l.doc.body[0] else {
                panic!()
            };
            t.rows[0].cells.iter().map(|c| lines(c)).collect::<Vec<_>>()
        };
        assert_eq!(cells(br"\trowd {a}\cell b\cell\row}"), [["a"], ["b"]]);
        assert_eq!(cells(br"\trowd a\par\row}"), [["a"]]);
    }
}

#[test]
fn markdown_image_without_alt_keeps_a_place_and_saves_back_empty() {
    let src = "![](http://example.com/i.png)\n";
    let d = ppew_wml::formats::load_markdown_bytes(src.as_bytes())
        .unwrap()
        .doc;
    let Block::Paragraph(p) = &d.body[0] else {
        panic!("paragraph")
    };
    assert_eq!(p.runs[0].text, "\u{3000}");
    assert!(p.runs[0].md_link.as_ref().is_some_and(|l| l.image));
    let saved = ppew_wml::save_text::save_md(&d, false).unwrap();
    assert_eq!(String::from_utf8(saved).unwrap(), src);
}
