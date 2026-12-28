//! 文字を1か所だけ直して保存すると、ほかは何も変わらない（DC-2）。
//! 直したスライド以外の部品は同じバイト列、そのスライドでは直した図形だけが違う。
//! 手元の資料でも回す: `PPEW_UNCHANGED_DIR=<フォルダ> cargo test -p ppew-ooxml --test unchanged`
//! （番号とファイル名だけを出し、中身は出さない）。
#![allow(clippy::disallowed_methods)]

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use ppew_core::edit::{History, Op, ShapeAddr, TextTarget};
use ppew_core::package::{Limits, open_package_bytes};
use ppew_ooxml::{load_presentation, save_presentation_to_vec};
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

/// XML の書き方の違い（`" />` と `"/>`、`<a></a>` と `<a/>`）を除いた形。
fn canonical(xml: &str) -> String {
    let mut r = Reader::from_str(xml);
    r.config_mut().expand_empty_elements = true;
    let mut out = String::new();
    loop {
        match r.read_event().expect("xml") {
            Event::Start(e) => {
                out.push('<');
                out.push_str(&String::from_utf8_lossy(e.name().as_ref()));
                for a in e.attributes() {
                    let a = a.expect("attr");
                    out.push(' ');
                    out.push_str(&String::from_utf8_lossy(a.key.as_ref()));
                    out.push('=');
                    out.push_str(&String::from_utf8_lossy(&a.value));
                }
                out.push('>');
            }
            Event::End(_) => out.push_str("</>"),
            Event::Eof => return out,
            e => out.push_str(&String::from_utf8_lossy(&e)),
        }
    }
}

/// `<p:spTree>` の直下の要素を、書かれた字のまま切り出す。
fn shapes(xml: &[u8]) -> Vec<String> {
    let text = std::str::from_utf8(xml)
        .expect("utf8")
        .trim_start_matches('\u{feff}');
    let mut r = Reader::from_str(text);
    let (mut depth, mut tree, mut start) = (0usize, None, 0usize);
    let mut out = Vec::new();
    loop {
        let before = r.buffer_position() as usize;
        match r.read_event().expect("xml") {
            Event::Start(e) => {
                depth += 1;
                if tree.is_none() && e.local_name().as_ref() == b"spTree" {
                    tree = Some(depth);
                } else if tree.is_some_and(|d| depth == d + 1) {
                    start = before;
                }
            }
            Event::End(_) => {
                if tree.is_some_and(|d| depth == d + 1) {
                    out.push(text[start..r.buffer_position() as usize].to_string());
                }
                depth -= 1;
            }
            Event::Empty(_) if tree == Some(depth) => {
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
            .is_some_and(|x| x.eq_ignore_ascii_case("pptx"))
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
    let base = load_presentation(&pkg).ok()?;
    let before = parts(&bytes);
    // 文字を足せる最初の図形と最後の図形
    let targets: Vec<(usize, usize)> = (0..base.slides.len())
        .flat_map(|s| (0..base.slides[s].shapes.len()).map(move |i| (s, i)))
        .filter(|&(s, i)| insert(&mut base.clone(), s, i))
        .collect();
    for &(s, i) in targets.first().into_iter().chain(targets.last()) {
        let mut pres = base.clone();
        insert(&mut pres, s, i);
        // 断るのは壊すより良い
        let Ok(saved) = save_presentation_to_vec(&pkg, &base, &pres) else {
            continue;
        };
        let after = parts(&saved);
        let mut changed: Vec<&String> = before
            .keys()
            .chain(after.keys())
            .filter(|k| before.get(*k) != after.get(*k))
            .collect();
        changed.sort();
        changed.dedup();
        let at = format!("{name}: スライド {s} の図形 {i}");
        let [part] = changed[..] else {
            return Some(format!("{at}: 変わった部品 {changed:?}"));
        };
        let (Some(a), Some(b)) = (before.get(part), after.get(part)) else {
            return Some(format!("{at}: 部品の増減 {part}"));
        };
        let (a, b) = (shapes(a), shapes(b));
        let diff = (0..a.len().min(b.len()))
            .filter(|&i| canonical(&a[i]) != canonical(&b[i]))
            .count();
        if a.len() != b.len() || diff != 1 {
            return Some(format!(
                "{at}: 図形 {} → {}、変わった数 {diff}（{part}）",
                a.len(),
                b.len()
            ));
        }
    }
    None
}

fn insert(pres: &mut ppew_core::model::Presentation, slide: usize, shape: usize) -> bool {
    let op = Op::InsertText {
        target: TextTarget {
            shape: ShapeAddr::top(slide, shape),
            cell: None,
        },
        paragraph: 0,
        offset: 0,
        text: "Q".into(),
    };
    History::new().apply(pres, op).is_ok()
}

#[test]
fn editing_one_text_leaves_everything_else() {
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
