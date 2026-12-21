use ppew_wml::docx::load_docx;
use ppew_wml::model::*;

fn fixtures() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

#[test]
fn load_layout_fixture() {
    let d = load_docx(fixtures().join("writer_layout.docx")).unwrap();
    assert!(d.even_odd_headers);
    let s = &d.sections;
    assert_eq!(s.len(), 3);
    assert!(s[0].title_pg && s[0].break_kind == SectionBreak::NextPage);
    assert_eq!(s[1].break_kind, SectionBreak::Continuous);
    assert_eq!((s[1].columns, s[1].column_space), (2, 720));
    assert!(s[2].landscape && s[2].page_size == Some((16838, 11906)));
    // 先頭ページ別・奇数偶数別の参照が部品までたどれる
    let refs = &s[0].header_footer_refs;
    assert_eq!(refs.len(), 5);
    assert_eq!(refs[1].scope, HeaderFooterScope::First);
    assert_eq!(refs[1].part.as_deref(), Some("/word/header2.xml"));
    assert_eq!(d.headers_footers.len(), 5);
    let Block::Paragraph(p) = &d.headers_footers[0].blocks[0] else {
        panic!()
    };
    assert_eq!(p.runs[0].text, "標準ヘッダー");
    // 脚注と文末脚注（区切り線は除く）
    assert_eq!(d.footnotes.len(), 2);
    assert!(!d.footnotes[0].endnote && d.footnotes[0].id == 2);
    assert!(d.footnotes[1].endnote);
    // 画像: 行内・四角・背面・外部（部品なし）
    let wraps: Vec<_> = d.images.iter().map(|i| i.wrap.clone()).collect();
    assert_eq!(
        wraps,
        [Wrap::Inline, Wrap::Square, Wrap::Behind, Wrap::Inline]
    );
    assert_eq!(d.images[0].part.as_deref(), Some("/word/media/image1.png"));
    assert_eq!(d.images[0].size, Some((952500, 714375)));
    assert_eq!(d.images[1].placement, ImagePlacement::Floating);
    assert_eq!(d.images[1].offset, Some((914400, 457200)));
    assert_eq!(d.images[3].part, None);
}

#[test]
fn load_fixtures() {
    let d = load_docx(fixtures().join("writer_basic.docx")).unwrap();
    assert_eq!(d.main_part, "/word/document.xml");
    // 見出し・本文・太字・通常+斜体・番号3つ・表・sectPr
    assert_eq!(d.body.len(), 9);
    let Block::Paragraph(h) = &d.body[0] else {
        panic!()
    };
    assert_eq!(h.style_id.as_deref(), Some("Heading1"));
    assert_eq!(h.runs[0].text, "見出しの例");
    let Block::Paragraph(b) = &d.body[2] else {
        panic!()
    };
    assert!(b.runs[0].bold);
    let Block::Paragraph(m) = &d.body[3] else {
        panic!()
    };
    assert_eq!(m.runs.len(), 2);
    assert!(m.runs[1].italic);
    assert_eq!(m.runs[1].text, "斜体&記号");
    let Block::Paragraph(n) = &d.body[5] else {
        panic!()
    };
    assert_eq!(
        (
            n.numbering.as_ref().unwrap().num_id,
            n.numbering.as_ref().unwrap().level
        ),
        (1, 1)
    );
    let Block::Table(t) = &d.body[7] else {
        panic!()
    };
    assert_eq!(t.rows.len(), 81);
    assert!(t.rows[0].is_header && !t.rows[1].is_header);
    assert_eq!(t.rows[1].cells.len(), 2);
    assert!(matches!(d.body[8], Block::Other(_)));

    // スタイル: 継承と既定
    let h = d.resolve_style(Some("Heading1")).unwrap();
    assert_eq!(
        (h.bold, h.size, h.name.as_str()),
        (Some(true), Some(32), "heading 1")
    );
    assert_eq!(d.resolve_style(None).unwrap().id, "Normal");
    assert_eq!(d.default_size, Some(22));
    assert!(d.resolve_style(Some("nothing")).is_none());
    let l = d.numbering.level(1, 1).unwrap();
    assert_eq!(
        (l.fmt.as_str(), l.text.as_str(), l.start),
        ("decimal", "%1.%2", 1)
    );
    assert!(d.numbering.level(1, 5).is_none() && d.numbering.level(9, 0).is_none());

    // セクション
    assert_eq!(d.sections.len(), 1);
    assert_eq!(d.sections[0].page_size, Some((11906, 16838)));
    assert_eq!(d.sections[0].margins, Some([1440; 4]));
    assert_eq!(d.sections[0].columns, 1);

    // PPEW_FIXTURES の実物は開けることだけ確かめる（無ければ飛ばす）
    if let Some(dir) = std::env::var_os("PPEW_FIXTURES") {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().extension().is_some_and(|x| x == "docx") {
                assert!(load_docx(e.path()).is_ok());
            }
        }
    }
}
