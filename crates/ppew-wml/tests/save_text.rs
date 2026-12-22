use ppew_wml::formats::{load_markdown_bytes, load_text_bytes};
use ppew_wml::model::*;
use ppew_wml::save_text::*;

fn txt(bytes: &[u8]) -> Result<Vec<u8>, SaveTextError> {
    let l = load_text_bytes(bytes).unwrap();
    save_txt(&l.doc, &detect_format(bytes), l.replaced)
}

#[test]
fn save_text_txt_keeps_encoding_and_newlines() {
    let utf8 = "あ\r\nい\r\n".as_bytes().to_vec();
    assert_eq!(txt(&utf8).unwrap(), utf8);
    let lf = b"a\nb".to_vec();
    assert_eq!(txt(&lf).unwrap(), lf);
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend("x\n".as_bytes());
    assert_eq!(txt(&bom).unwrap(), bom);
    let (sj, _, _) = encoding_rs::SHIFT_JIS.encode("日本語\r\nテスト");
    assert_eq!(txt(&sj).unwrap(), sj.to_vec());
    let u16le: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain("あa\n".encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    assert_eq!(txt(&u16le).unwrap(), u16le);
    let u16be: Vec<u8> = [0xFE, 0xFF]
        .into_iter()
        .chain("あa".encode_utf16().flat_map(u16::to_be_bytes))
        .collect();
    assert_eq!(txt(&u16be).unwrap(), u16be);
}

#[test]
fn save_text_refuses_replaced_and_unencodable() {
    assert_eq!(
        txt(&[b'a', 0xFF, 0xFE, 0xFF, 0x80]),
        Err(SaveTextError::Replaced)
    );
    let (sj, _, _) = encoding_rs::SHIFT_JIS.encode("日本");
    let mut l = load_text_bytes(&sj).unwrap();
    if let Block::Paragraph(p) = &mut l.doc.body[0] {
        p.runs[0].text.push('😀');
    }
    assert_eq!(
        save_txt(&l.doc, &detect_format(&sj), false),
        Err(SaveTextError::Unencodable)
    );
}

#[test]
fn save_text_md_roundtrips_structure() {
    let src = "# 見出し\n\n本文 **太** と *斜*\n\n- あ\n- い\n  - ネスト\n\n1. 一\n2. 二\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n";
    let l = load_markdown_bytes(src.as_bytes()).unwrap();
    let out = String::from_utf8(save_md(&l.doc, l.replaced).unwrap()).unwrap();
    let again = load_markdown_bytes(out.as_bytes()).unwrap();
    assert_eq!(again.doc.body, l.doc.body);
    assert_eq!(save_md(&l.doc, true), Err(SaveTextError::Replaced));
}

fn run(t: &str, bold: bool, italic: bool) -> Run {
    Run {
        text: t.into(),
        bold,
        italic,
        ..Default::default()
    }
}

fn para(runs: Vec<Run>) -> Paragraph {
    Paragraph {
        runs,
        ..Default::default()
    }
}

fn doc(body: Vec<Block>) -> Document {
    let mut d = Document::new_blank();
    d.body = body;
    d
}

fn md(body: Vec<Block>) -> String {
    String::from_utf8(save_md(&doc(body), false).unwrap()).unwrap()
}

fn line(t: &str) -> String {
    md(vec![Block::Paragraph(para(vec![run(t, false, false)]))])
}

fn table(cells: Vec<Vec<Block>>) -> Block {
    Block::Table(Table {
        rows: vec![TableRow {
            is_header: false,
            cant_split: false,
            cells,
            source: Source::default(),
        }],
        layout: TableLayout::default(),
        loaded_merges: Default::default(),
        source: Source::default(),
    })
}

#[test]
fn save_text_error_messages() {
    assert!(SaveTextError::Replaced.to_string().contains(".docx"));
    assert!(
        SaveTextError::Unencodable
            .to_string()
            .contains("文字コード")
    );
}

#[test]
fn save_text_txt_writes_table_cells() {
    let cell = |t| vec![Block::Paragraph(para(vec![run(t, false, false)]))];
    let d = doc(vec![table(vec![cell("x"), cell("y")])]);
    assert_eq!(
        save_txt(&d, &detect_format(b"a\nb"), false).unwrap(),
        b"x\ny"
    );
}

#[test]
fn save_text_md_line_start_and_emphasis() {
    // 番号に読まれる形だけ逃がす
    assert_eq!(line(".net"), ".net\n");
    assert_eq!(line(")x"), ")x\n");
    assert_eq!(line("12 個"), "12 個\n");
    assert_eq!(line("12. 個"), "12\\. 個\n");
    let runs = vec![
        run("両", true, true),
        run(" ", true, false),
        run("x", false, false),
    ];
    assert_eq!(md(vec![Block::Paragraph(para(runs))]), "***両*** x\n");
}

#[test]
fn save_text_md_number_without_period_is_a_bullet() {
    let mut p = para(vec![run("x", false, false)]);
    p.numbering = Some(NumRef {
        num_id: 1,
        level: 0,
    });
    let mut d = doc(vec![Block::Paragraph(p)]);
    d.numbering.abstracts.push(AbstractNum {
        id: 0,
        levels: vec![NumLevel {
            level: 0,
            start: 1,
            fmt: "decimal".into(),
            text: "%1)".into(),
        }],
    });
    d.numbering.nums.push(Num {
        id: 1,
        abstract_id: 0,
    });
    assert_eq!(save_md(&d, false).unwrap(), b"- x\n");
}

#[test]
fn save_text_md_losses_boundaries() {
    let lost = |d: &Document, w: &str| markdown_losses(d).iter().any(|x| x == w);

    let mut p = para(vec![]);
    p.images = vec![0];
    assert!(lost(&doc(vec![Block::Paragraph(p)]), "画像"));

    let q = || Block::Paragraph(para(vec![]));
    let many = "セルの中の段落（1行にまとまります）";
    assert!(!lost(&doc(vec![table(vec![vec![q()]])]), many));
    assert!(lost(&doc(vec![table(vec![vec![q(), q()]])]), many));

    let page = "ページ設定（段・向き・セクション）";
    let with = |s: Vec<Section>| {
        let mut d = doc(vec![]);
        d.sections = s;
        d
    };
    let one = || Section {
        columns: 1,
        ..Default::default()
    };
    assert!(!lost(&with(vec![one()]), page));
    assert!(lost(&with(vec![one(), one()]), page));
    for s in [
        Section {
            columns: 2,
            ..one()
        },
        Section {
            landscape: true,
            ..one()
        },
        Section {
            title_pg: true,
            ..one()
        },
        Section {
            vertical: true,
            ..one()
        },
    ] {
        assert!(lost(&with(vec![s]), page));
    }
}
