//! 操作を無作為に混ぜて、保存して開き直しても中身が変わらず、全部戻すと元どおりになることを確かめる。
//! 種（seed）で再現できる。回数は `PPEW_FUZZ_N`（既定 100）、1つだけなら `PPEW_FUZZ_SEED`。
#![allow(clippy::disallowed_methods)]

mod common;

use common::*;
use ppew_core::package::{Limits, Package, open_package_bytes};
use ppew_ooxml::SaveError;
use ppew_wml::docx::{load_docx_bytes, load_package};
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::*;
use ppew_wml::save::save_edited;

struct Rng(u64);

impl Rng {
    fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn run_xml(t: &str) -> String {
    format!("<w:r><w:t>{t}</w:t></w:r>")
}

fn picture_doc() -> Vec<u8> {
    let pic = |tag: &str, pos: &str| {
        format!(
            "<w:r><w:drawing><wp:{tag} xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\">{pos}<wp:extent cx=\"1000\" cy=\"2000\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:blip xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:embed=\"rId9\"/><a:xfrm><a:ext cx=\"1000\" cy=\"2000\"/></a:xfrm></a:graphic></wp:{tag}></w:drawing></w:r>"
        )
    };
    let at = "<wp:positionH relativeFrom=\"column\"><wp:posOffset>10</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>20</wp:posOffset></wp:positionV>";
    let sect = "<w:pPr><w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr></w:pPr>";
    let body = format!(
        "<w:p>{}{}</w:p><w:p>{sect}{}</w:p><w:p>{}{}</w:p><w:p>{sect}</w:p><w:p>{}</w:p>",
        run_xml("abc"),
        pic("inline", ""),
        run_xml("def"),
        pic("anchor", at),
        run_xml("ghi"),
        run_xml("jkl"),
    );
    mini_docx(&body, &[], "", "")
}

fn text(p: &Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

/// 画面に出る中身。
fn shape(d: &Document) -> Vec<String> {
    let mut out: Vec<String> = d
        .body
        .iter()
        .map(|b| match b {
            Block::Paragraph(p) => format!(
                "{} {:?} {:?}",
                text(p),
                p.props.page_break_before,
                d.pictures_of(p)
                    .map(|i| (i.size, i.offset))
                    .collect::<Vec<_>>()
            ),
            Block::Table(t) => format!("表 {}", t.rows.len()),
            Block::Other(_) => "他".into(),
        })
        .collect();
    out.push(format!("節 {:?}", d.block_sections()));
    for i in 0..d.sections.len() {
        for kind in [HeaderFooterKind::Header, HeaderFooterKind::Footer] {
            let scope = HeaderFooterScope::Default;
            out.push(ppew_wml::header_text::header_footer_line(
                d, i, &kind, &scope,
            ));
        }
    }
    out
}

fn step(r: &mut Rng, e: &mut Editor) -> String {
    let d = e.document();
    let paras: Vec<(usize, usize)> = d
        .body
        .iter()
        .enumerate()
        .filter_map(|(i, b)| match b {
            Block::Paragraph(p) => Some((i, text(p).chars().count())),
            _ => None,
        })
        .collect();
    let pics: Vec<(usize, usize)> = d
        .body
        .iter()
        .enumerate()
        .filter_map(|(i, b)| match b {
            Block::Paragraph(p) => p
                .runs
                .iter()
                .position(|r| r.image.is_some())
                .map(|j| (i, j)),
            _ => None,
        })
        .collect();
    let sections = d.sections.len();
    let pos = |r: &mut Rng, paras: &[(usize, usize)]| {
        let (block, len) = paras[r.n(paras.len())];
        Pos {
            block,
            offset: r.n(len + 1),
        }
    };
    if paras.is_empty() {
        return String::new();
    }
    let (a, b) = (pos(r, &paras), pos(r, &paras));
    let (from, to) = if (a.block, a.offset) <= (b.block, b.offset) {
        (a, b)
    } else {
        (b, a)
    };
    let pic = (!pics.is_empty()).then(|| pics[r.n(pics.len())]);
    let what = r.n(10);
    let done = match (what, pic) {
        (0, _) => e.apply(Edit::InsertText {
            pos: a,
            text: ["x", "あい", " <&> "][r.n(3)].into(),
        }),
        (1, _) => e.apply(Edit::DeleteRange { from, to }),
        (2, _) => e.apply(Edit::SplitParagraph { pos: a }),
        (3, _) => {
            // 画面の改ページ（Ctrl+Enter）と同じ
            e.begin_group();
            let done = e.apply(Edit::SplitParagraph { pos: a }).and_then(|()| {
                let Block::Paragraph(p) = &e.document().body[a.block + 1] else {
                    return Ok(());
                };
                let mut props = p.props.clone();
                props.page_break_before = Some(true);
                e.apply(Edit::SetParaProps {
                    block: a.block + 1,
                    props,
                })
            });
            e.end_group();
            done
        }
        (4, Some((block, run))) => {
            e.resize_image(block, run, 500 + r.n(9000) as u64, 500 + r.n(9000) as u64)
        }
        (5, Some((block, run))) => e.nudge_image(block, run, r.n(100) as i64 - 50, 7),
        (6, Some((block, run))) => e.move_image(block, run, a).map(drop),
        (7, _) => {
            let kind = [HeaderFooterKind::Header, HeaderFooterKind::Footer][r.n(2)].clone();
            let text = ["見出し", "{ページ} / {総ページ}", "p.{ページ}", ""][r.n(4)];
            e.set_header_footer_text(r.n(sections), kind, HeaderFooterScope::Default, text)
        }
        (8, _) => e.apply(Edit::SetRunFormat {
            from,
            to,
            bold: Some(r.n(2) == 0),
            italic: None,
        }),
        _ => {
            if r.n(2) == 0 {
                e.undo();
            } else {
                e.redo();
            }
            Ok(())
        }
    };
    format!("{what} {a:?} {b:?} {}", done.is_ok())
}

fn run(name: &str, pkg: &Package, seed: u64) {
    let original = load_package(pkg).unwrap();
    let mut e = Editor::new(original.clone());
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut log = String::new();
    for _ in 0..12 {
        log += &step(&mut r, &mut e);
        log += "\n";
        match save_edited(pkg, &e) {
            Ok(bytes) => {
                let back = load_docx_bytes(bytes).unwrap();
                assert_eq!(
                    shape(&back),
                    shape(e.document()),
                    "{name} seed {seed}\n{log}"
                );
            }
            // 画面はこの形になる操作を取り消す
            Err(SaveError::Unsupported(why)) => {
                log += why;
                assert!(e.undo(), "{name} seed {seed}\n{log}");
            }
            Err(x) => panic!("{name} seed {seed}: {x}\n{log}"),
        }
    }
    while e.undo() {}
    let d = e.document();
    assert_eq!(d.body, original.body, "{name} seed {seed}\n{log}");
    assert_eq!(d.sections, original.sections, "{name} seed {seed}\n{log}");
}

#[test]
fn random_edits_survive_saving_and_undo() {
    let env = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<u64>().ok());
    let layout = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/writer_layout.docx"
    ))
    .unwrap();
    for (name, bytes) in [("pictures", picture_doc()), ("layout", layout)] {
        let pkg = open_package_bytes(bytes, &Limits::default()).unwrap();
        match env("PPEW_FUZZ_SEED") {
            Some(s) => run(name, &pkg, s),
            None => (0..env("PPEW_FUZZ_N").unwrap_or(100)).for_each(|s| run(name, &pkg, s)),
        }
    }
}
