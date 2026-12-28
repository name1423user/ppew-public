//! 段落を1つだけ直して保存すると、ほかは何も変わらない（DC-2）。
//! document.xml 以外の部品は同じバイト列、本文のブロックは直した1つだけが違う。
//! 手元の文書でも回す: `PPEW_UNCHANGED_DIR=<フォルダ> cargo test -p ppew-wml --test unchanged`
//! （番号とファイル名だけを出し、中身は出さない）。
#![allow(clippy::disallowed_methods)]

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use ppew_core::package::{Limits, open_package_bytes};
use ppew_wml::docx::load_package;
use ppew_wml::edit::{Edit, Editor, Pos};
use ppew_wml::model::Block;
use ppew_wml::save::save_edited;
use quick_xml::Reader;
use quick_xml::events::Event;

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).expect("entry");
            let mut data = Vec::new();
            f.read_to_end(&mut data).expect("read");
            // 部品の先頭の BOM は落ちてよい
            if data.starts_with(b"\xef\xbb\xbf") {
                data.drain(..3);
            }
            (f.name().expect("name").into_owned(), data)
        })
        .collect()
}

/// `<w:body>` の直下の要素を、書かれた字のまま切り出す。
fn blocks(xml: &[u8]) -> Vec<String> {
    let text = std::str::from_utf8(xml)
        .expect("utf8")
        .trim_start_matches('\u{feff}');
    let mut r = Reader::from_str(text);
    let (mut depth, mut body, mut start) = (0usize, None, 0usize);
    let mut out = Vec::new();
    loop {
        let before = r.buffer_position() as usize;
        match r.read_event().expect("xml") {
            Event::Start(e) => {
                depth += 1;
                if body.is_none() && e.local_name().as_ref() == b"body" {
                    body = Some(depth);
                } else if body.is_some_and(|d| depth == d + 1) {
                    start = before;
                }
            }
            Event::End(_) => {
                if body.is_some_and(|d| depth == d + 1) {
                    out.push(text[start..r.buffer_position() as usize].to_string());
                }
                depth -= 1;
            }
            Event::Empty(_) if body == Some(depth) => {
                out.push(text[before..r.buffer_position() as usize].to_string());
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if p
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("docx"))
        {
            out.push(p);
        }
    }
}

/// 失敗の一覧（ファイル名と理由）。開けない・直せないファイルは数えない。
fn check(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let bytes = std::fs::read(path).ok()?;
    let pkg = open_package_bytes(bytes.clone(), &Limits::default()).ok()?;
    let doc = load_package(&pkg).ok()?;
    let main = doc.main_part.trim_start_matches('/').to_string();
    // 文章のある最初の段落と最後の段落
    let targets: Vec<usize> = doc
        .body
        .iter()
        .enumerate()
        .filter(
            |(_, b)| matches!(b, Block::Paragraph(p) if p.runs.iter().any(|r| !r.text.is_empty())),
        )
        .map(|(i, _)| i)
        .collect();
    let before = parts(&bytes);
    for &block in targets.first().into_iter().chain(targets.last()) {
        let mut ed = Editor::new(doc.clone());
        let pos = Pos { block, offset: 0 };
        if ed
            .apply(Edit::InsertText {
                pos,
                text: "Q".into(),
            })
            .is_err()
        {
            continue;
        }
        let saved = match save_edited(&pkg, &ed) {
            Ok(s) => s,
            // 断るのは壊すより良い
            Err(_) => continue,
        };
        let after = parts(&saved);
        let changed: Vec<&String> = before
            .keys()
            .chain(after.keys())
            .filter(|k| **k != main && before.get(*k) != after.get(*k))
            .collect();
        if !changed.is_empty() {
            return Some(format!(
                "{name}: 段落 {block}: ほかの部品が変わる {changed:?}"
            ));
        }
        let (a, b) = (blocks(&before[&main]), blocks(&after[&main]));
        if a.len() != b.len() {
            return Some(format!(
                "{name}: 段落 {block}: ブロックの数 {} → {}",
                a.len(),
                b.len()
            ));
        }
        let diff: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        if diff.len() != 1 {
            return Some(format!("{name}: 段落 {block}: 変わったブロック {diff:?}"));
        }
    }
    None
}

#[test]
fn editing_one_paragraph_leaves_everything_else() {
    let dir = std::env::var_os("PPEW_UNCHANGED_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures"),
        PathBuf::from,
    );
    let mut list = Vec::new();
    files(&dir, &mut list);
    assert!(!list.is_empty());
    let failed: Vec<String> = list.iter().filter_map(|p| check(p)).collect();
    assert!(
        failed.is_empty(),
        "{}/{} 件\n{}",
        failed.len(),
        list.len(),
        failed.join("\n")
    );
}
