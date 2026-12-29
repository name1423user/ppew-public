use super::*;

fn geom(_: usize) -> PageGeom {
    PageGeom {
        origin: [0.0, 0.0],
        width: 100.0,
        height: 100.0,
        rotation: 0,
    }
}

fn line(text: &str, baseline: f64) -> TextLine {
    TextLine {
        turn: 0,
        text: text.into(),
        x0: 0.0,
        x1: 10.0 * text.chars().count() as f64,
        baseline,
        font_size: 10.0,
        cells: Vec::new(),
    }
}

#[test]
fn summary_items_quote_order_and_docx() {
    let mark = |page, y: f32, color, contents: &str| {
        Entry::new(Annotation {
            kind: AnnotationKind::Highlight,
            page,
            rect: [10.0, y, 30.0, y + 10.0],
            geometry: Geometry::Lines(vec![[10.0, y, 30.0, y + 10.0]]),
            color,
            contents: contents.into(),
            ..Default::default()
        })
    };
    let mut anns = vec![
        mark(1, 80.0, PALETTE[2].1, ""),
        mark(0, 20.0, PALETTE[0].1, "下の\n2行目"),
        mark(0, 80.0, [0.99, 0.91, 0.02], "<上>"),
        mark(0, 50.0, PALETTE[0].1, "消した"),
    ];
    anns[3].change = Change::Deleted;
    let mut v = items(&anns, geom);
    assert_eq!(v.iter().map(|i| i.index).collect::<Vec<_>>(), [2, 1, 0]);
    assert_eq!(v[0].color, 2);
    // 表示の y は 10〜20。行の中ほどが入る行の、中心が 10〜30 にある字。
    let lines = [line("abcd", 18.0), line("zzzz", 60.0)];
    assert_eq!(quote(&v[0].rows, &lines), "bc");
    assert_eq!(quote(&[v[0].rows[0], v[0].rows[0]], &lines), "bc bc");
    assert_eq!(visible(&v, true, None), [1, 0, 2]);
    assert_eq!(visible(&v, false, Some(0)), [1]);

    v[0].quote = "bc".into();
    let mut m = Meanings::default();
    m[2] = 1;
    let picked: Vec<&Item> = v.iter().collect();
    let bytes = docx("題", &picked, true, &m).unwrap();
    let doc = ppew_wml::docx::load_docx_bytes(bytes).unwrap();
    let text: Vec<String> = doc
        .body
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some(p.runs.iter().map(|r| r.text.as_str()).collect()),
            _ => None,
        })
        .collect();
    for want in [
        "題",
        "大事（黄）",
        "1ページ　大事（黄）・マーカー",
        "「bc」",
        "メモ: <上>",
        "メモ: 下の",
        "2行目",
    ] {
        assert!(text.iter().any(|t| t == want), "{want} {text:?}");
    }
}

#[test]
fn summary_meanings_are_remembered() {
    let dir = std::env::temp_dir().join(format!("ppew-pdf-colors-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(load_meanings(&dir), Meanings::default());
    let mut m = Meanings::default();
    (m[2], m[0]) = (3, 1);
    save_meanings(&dir, &m).unwrap();
    assert_eq!(load_meanings(&dir), m);
    std::fs::remove_dir_all(&dir).unwrap();
}
