//! 画面の操作（注釈・署名の画像・ページの整理・本文の直し）を無作為に混ぜて当て、保存して開き直しても
//! 中身が合うかを確かめる。`PPEW_FUZZ_SEEDS=500` で回数を増やせる（`PPEW_FROM` で始める種）。
//! 失敗したら種と操作の並びを出す。

#![allow(dead_code)]
#![allow(clippy::disallowed_methods)]

#[path = "fixtures.rs"]
mod fx;

use ppew_pdfcore::edit::{History, Op};
use ppew_pdfcore::load::{Limits, open_hayro};
use ppew_pdfcore::model::{Change, Model, Page};
use ppew_pdfcore::pages::PageDoc;
use ppew_pdfcore::save::{
    Annotation, AnnotationKind, append_image_stamp, load_annotations, save_changes,
};
use ppew_pdfcore::text_edit::{EditResult, block_text, edit_block_checked, page_text_blocks};

const FONT: &str = "/Type /Font /Subtype /Type1 /BaseFont /Helvetica";
/// 3×2 の RGB の PNG。
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 3, 0, 0, 0, 2, 8, 2, 0,
    0, 0, 18, 22, 241, 77, 0, 0, 0, 20, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 192, 240, 159,
    225, 255, 127, 32, 134, 177, 0, 89, 186, 9, 247, 116, 194, 122, 176, 0, 0, 0, 0, 73, 69, 78,
    68, 174, 66, 96, 130,
];

struct Rng(u64);

impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn base(r: &mut Rng) -> Vec<u8> {
    let text = fx::lines_at(
        50,
        500,
        12,
        16,
        &["the quick brown fox", "jumps over the dog"],
    );
    match r.next(5) {
        0 => fx::pages(3),
        1 => fx::annotations(),
        2 => fx::text_ja(),
        3 => {
            // 横向きのページに、画面で正しい向きの本文。
            fx::page_with(
                &format!("q 0 1 -1 0 600 0 cm\n{text}\nQ\n"),
                FONT,
                "/Rotate 90",
            )
        }
        _ => fx::page_with(&text, FONT, "/CropBox [20 30 500 700]"),
    }
}

fn page_count(d: &[u8]) -> usize {
    PageDoc::open(d, &Limits::default()).unwrap().page_count()
}

fn texts(d: &[u8]) -> Vec<Vec<String>> {
    let l = Limits::default();
    let pdf = open_hayro(d.to_vec(), "", &l).unwrap();
    (0..page_count(d))
        .map(|p| {
            let blocks = page_text_blocks(&pdf, p, &l).unwrap();
            blocks.iter().map(block_text).collect()
        })
        .collect()
}

fn anns(d: &[u8]) -> Vec<String> {
    let mut v: Vec<String> = load_annotations(d, &Limits::default())
        .unwrap()
        .iter()
        .map(|e| format!("{:?} p{}", e.value.kind, e.value.page))
        .collect();
    v.sort();
    v
}

/// 文字の並びを空白抜きで比べる（折り返しの位置は変わってよい）。
fn letters(v: &[String]) -> Vec<char> {
    let mut s: Vec<char> = v.concat().chars().filter(|c| !c.is_whitespace()).collect();
    s.sort_unstable();
    s
}

fn annotate(data: &[u8], r: &mut Rng, log: &mut Vec<String>) -> Option<Vec<u8>> {
    let l = Limits::default();
    let pages = page_count(data);
    let mut m = Model::empty();
    for p in 0..pages {
        m.pages.push(Page::new(p, 0, 595.0, 842.0).unwrap());
    }
    m.annotations = load_annotations(data, &l).unwrap();
    let mut h = History::new();
    for _ in 0..1 + r.next(6) {
        let i = r.next(m.annotations.len());
        let (x, y) = (20.0 + r.next(400) as f32, 20.0 + r.next(700) as f32);
        let op = match r.next(7) {
            0 | 1 => Op::AddAnnotation(Annotation {
                kind: [
                    AnnotationKind::Note,
                    AnnotationKind::Highlight,
                    AnnotationKind::Square,
                    AnnotationKind::FreeText,
                ][r.next(4)],
                page: r.next(pages),
                rect: [x, y, x + 100.0, y + 20.0],
                contents: ["", "メモ (a) \\b", "二\n行"][r.next(3)].into(),
                color: [1.0, 0.0, 0.0],
                ..Default::default()
            }),
            2 => Op::DeleteAnnotation(i),
            3 => Op::MoveAnnotation {
                index: i,
                rect: [x, y, x + 60.0, y + 30.0],
            },
            4 => Op::SetAnnotationContents {
                index: i,
                contents: "直した".into(),
            },
            5 => {
                let _ = h.undo(&mut m);
                log.push("undo".into());
                continue;
            }
            _ => {
                let _ = h.redo(&mut m);
                log.push("redo".into());
                continue;
            }
        };
        let shown = format!("{op:?}");
        if h.apply(&mut m, op).is_ok() {
            log.push(shown);
        }
    }
    if m.changes().is_empty() {
        return None;
    }
    let mut want: Vec<String> = m
        .annotations
        .iter()
        .filter(|e| e.change != Change::Deleted)
        .map(|e| format!("{:?} p{}", e.value.kind, e.value.page))
        .collect();
    want.sort();
    let out = save_changes(data, &m, &l).unwrap_or_else(|e| panic!("save {e:?} {log:?}"));
    assert!(out.starts_with(data), "追記でない {log:?}");
    assert_eq!(anns(&out), want, "{log:?}");
    Some(out)
}

fn arrange(data: &[u8], r: &mut Rng, log: &mut Vec<String>) -> Vec<u8> {
    let pages = page_count(data);
    let mut want = texts(data);
    let mut d = PageDoc::open(data, &Limits::default()).unwrap();
    let p = r.next(pages);
    match r.next(4) {
        0 => {
            d.rotate(&[p], [90, 180, 270][r.next(3)]).unwrap();
            log.push(format!("rotate {p}"));
            let out = d.into_bytes().unwrap();
            assert_eq!(page_count(&out), pages, "{log:?}");
            return out;
        }
        1 if pages > 1 => {
            d.delete(&[p]).unwrap();
            log.push(format!("delete {p}"));
            want.remove(p);
        }
        2 => {
            let mut order: Vec<usize> = (0..pages).collect();
            for i in (1..pages).rev() {
                order.swap(i, r.next(i + 1));
            }
            d.reorder(&order).unwrap();
            log.push(format!("reorder {order:?}"));
            want = order.iter().map(|&i| want[i].clone()).collect();
        }
        _ => {
            d.insert_blank(p, 595.0, 842.0).unwrap();
            log.push(format!("blank {p}"));
            want.insert(p, Vec::new());
        }
    }
    let out = d.into_bytes().unwrap();
    assert_eq!(texts(&out), want, "{log:?}");
    out
}

fn retype(data: &[u8], r: &mut Rng, log: &mut Vec<String>) -> Option<Vec<u8>> {
    let l = Limits::default();
    let p = r.next(page_count(data));
    let pdf = open_hayro(data.to_vec(), "", &l).unwrap();
    let blocks = page_text_blocks(&pdf, p, &l).unwrap();
    let i = r.next(blocks.len());
    // 画面で横向きの文字（字の位置が無い行）は、画面側が断る。
    let block = blocks
        .get(i)
        .filter(|b| !b.lines.iter().any(|l| l.cells.is_empty()))?;
    let old = block_text(block);
    let new = match r.next(3) {
        0 => format!("{old} x"),
        1 => old.chars().take(old.chars().count() / 2 + 1).collect(),
        _ => "abc 123".to_string(),
    };
    let mut want = texts(data)[p].clone();
    want[i] = new.clone();
    let before = anns(data);
    match edit_block_checked(data, p, block, &new, Default::default(), &l) {
        Ok(EditResult::Applied(o)) => {
            log.push(format!("text p{p} {old:?} -> {new:?}"));
            assert_eq!(letters(&texts(&o.bytes)[p]), letters(&want), "本文 {log:?}");
            assert_eq!(anns(&o.bytes), before, "{log:?}");
            Some(o.bytes)
        }
        Ok(_) => None,
        // 注釈の見た目の文字（本文の外）は直せない。
        Err(e) => {
            log.push(format!("text error {e:?} p{p} {old:?}"));
            None
        }
    }
}

fn stamp(data: &[u8], r: &mut Rng, log: &mut Vec<String>) -> Vec<u8> {
    let (x, y) = (r.next(400) as f32, r.next(600) as f32);
    let a = Annotation {
        kind: AnnotationKind::Stamp,
        page: r.next(page_count(data)),
        rect: [x, y, x + 150.0, y + 60.0],
        ..Default::default()
    };
    let mut want = anns(data);
    want.push(format!("{:?} p{}", a.kind, a.page));
    want.sort();
    log.push(format!("stamp p{}", a.page));
    let out = append_image_stamp(data, &a, PNG, r.next(2) == 0, 0.0, &Limits::default())
        .unwrap_or_else(|e| panic!("stamp {e:?} {log:?}"));
    assert!(out.starts_with(data), "追記でない {log:?}");
    assert_eq!(anns(&out), want, "{log:?}");
    out
}

#[test]
fn random_operations_keep_the_contents() {
    let env = |k: &str, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(d)
    };
    let from = env("PPEW_FROM", 1);
    for seed in from..from + env("PPEW_FUZZ_SEEDS", 30) {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut data = base(&mut r);
        let mut log = vec![format!("seed {seed}")];
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for _ in 0..8 {
                match r.next(5) {
                    0 | 1 => data = annotate(&data, &mut r, &mut log).unwrap_or(data.clone()),
                    2 => data = arrange(&data, &mut r, &mut log),
                    3 => data = retype(&data, &mut r, &mut log).unwrap_or(data.clone()),
                    _ => data = stamp(&data, &mut r, &mut log),
                }
            }
        }));
        assert!(run.is_ok(), "seed {seed}: {log:#?}");
    }
}
