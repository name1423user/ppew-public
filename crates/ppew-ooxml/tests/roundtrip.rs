//! M1-T05: 何も変えない往復保存（POC-002 / AC-011(a)）。
//! `PPEW_FIXTURES=~/ppew-fixtures cargo test -p ppew-ooxml --test roundtrip`
//!
//! 見本ごとに 開く → 保存 → もう一度 package で開き、部品一覧が同じで、全部品のバイト列が同じことを
//! 確かめる（D-008）。`same_xml` は部品を書き直すテスト（グラフの編集など）で、要素・属性・文字・順序と
//! 名前空間宣言が保たれているかを見るのに使う。
#![allow(clippy::disallowed_methods)]

mod common;
#[path = "roundtrip/edits.rs"]
mod edits;

use std::path::Path;

use ppew_core::package::{Limits, Package, open_package, open_package_bytes};
use ppew_ooxml::{load_presentation, save_unchanged, save_unchanged_to_vec};
use quick_xml::Reader;
use quick_xml::events::Event;

/// XML を比較用の列にする。各項目は（要素名と並べ替えた属性・文字など, その要素の名前空間宣言）。
fn xml_events(bytes: &[u8]) -> Vec<(String, Vec<String>)> {
    let mut reader = Reader::from_reader(bytes);
    let mut out = Vec::new();
    let mut after_start = false;
    loop {
        let ev = reader.read_event().expect("XML として読めません");
        let start = matches!(ev, Event::Start(_));
        let mut ns = Vec::new();
        let s = match ev {
            Event::Start(e) | Event::Empty(e) => {
                let mut attrs = Vec::new();
                for a in e.attributes() {
                    let a = a.unwrap();
                    let kv = format!(
                        "{}={}",
                        String::from_utf8_lossy(a.key.0),
                        String::from_utf8_lossy(&a.value)
                    );
                    if a.key.as_namespace_binding().is_some() {
                        ns.push(kv);
                    } else {
                        attrs.push(kv);
                    }
                }
                attrs.sort();
                ns.sort();
                format!(
                    "<{} {}",
                    String::from_utf8_lossy(e.name().0),
                    attrs.join(" ")
                )
            }
            Event::End(e) => format!("</{}", String::from_utf8_lossy(e.name().0)),
            Event::Text(t) => format!("T{}", String::from_utf8_lossy(&t)),
            Event::GeneralRef(r) => format!("&{}", String::from_utf8_lossy(&r)),
            Event::CData(t) => format!("C{}", String::from_utf8_lossy(&t)),
            Event::PI(t) => format!("?{}", String::from_utf8_lossy(&t)),
            Event::Eof => break,
            // XML 宣言（引用符の種類）とコメントは比べない
            Event::Decl(_) | Event::Comment(_) | Event::DocType(_) => continue,
        };
        // <a></a> と <a/> を同じとみなす（開始の直後の終了は数えない。<a/> は終了を出さない）
        let skip = after_start && s.starts_with("</");
        after_start = start;
        if !skip {
            out.push((s, ns));
        }
    }
    out
}

/// 要素・属性・文字・順序が同じで、元の名前空間宣言がすべて残っていること。
fn same_xml(before: &[u8], after: &[u8]) -> Result<(), String> {
    let (a, b) = (xml_events(before), xml_events(after));
    if a.len() != b.len() {
        return Err("XML の要素の数が変わりました".into());
    }
    for ((ea, na), (eb, nb)) in a.iter().zip(&b) {
        if ea != eb {
            return Err(format!("XML の要素・属性が変わりました: {ea} → {eb}"));
        }
        if let Some(n) = na.iter().find(|n| !nb.contains(n)) {
            return Err(format!("名前空間宣言 {n} が失われました"));
        }
    }
    Ok(())
}

fn compare(name: &str, before: &Package, after: &Package) -> Vec<String> {
    let mut a: Vec<&str> = before.part_names().collect();
    let mut b: Vec<&str> = after.part_names().collect();
    a.sort_unstable();
    b.sort_unstable();
    assert_eq!(a, b, "{name}: 部品一覧が違います");
    let mut rewritten = Vec::new();
    for part in a {
        let x = before.read_part(part).unwrap();
        let y = after.read_part(part).unwrap();
        if x == y {
            continue;
        }
        rewritten.push(part.to_owned());
        let is_xml = part.ends_with(".xml") || part.ends_with(".rels");
        assert!(is_xml, "{name}: {part} のバイト列が変わりました");
        if let Err(e) = same_xml(&x, &y) {
            panic!("{name}: {part}: {e}");
        }
    }
    rewritten
}

fn roundtrip(path: &Path, dir: &Path) {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let limits = Limits::default();
    let before = open_package(path, &limits).unwrap();
    let out = dir.join(&name);
    save_unchanged(&before, &out, ppew_core::fsio::Existing::Own).unwrap();
    let after = open_package(&out, &limits).unwrap();
    let rewritten = compare(&name, &before, &after);
    // 自前の保存層（D-008）は変えていない部品を元の圧縮データのまま写すので、全部品がバイト単位で同じ
    assert!(
        rewritten.is_empty(),
        "{name}: 何も変えていないのに書き直された部品があります: {rewritten:?}"
    );
    // 保存したものも資料モデルにできる
    load_presentation(&after).unwrap();
    // バイト列で保存しても同じ
    let bytes = save_unchanged_to_vec(&before).unwrap();
    let again = open_package_bytes(bytes, &limits).unwrap();
    compare(&name, &before, &again);
}

#[test]
fn roundtrip_own_fixtures() {
    let dir = common::temp_dir("roundtrip_own");
    for path in common::own_fixtures() {
        roundtrip(&path, &dir);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn roundtrip_external_fixtures() {
    let dir = common::temp_dir("roundtrip_ext");
    for path in common::external_fixtures("roundtrip_external_fixtures") {
        roundtrip(&path, &dir);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 元のファイルに上書き保存しても壊れず、一時ファイルが残らない。
#[test]
fn roundtrip_overwrite_in_place() {
    let dir = common::temp_dir("roundtrip_inplace");
    let file = dir.join("basic.pptx");
    std::fs::copy(common::fixture("basic.pptx"), &file).unwrap();
    let pkg = open_package(&file, &Limits::default()).unwrap();
    save_unchanged(&pkg, &file, ppew_core::fsio::Existing::Own).unwrap();
    let after = open_package(&file, &Limits::default()).unwrap();
    compare("basic.pptx", &pkg, &after);
    let names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("basic.pptx")]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 保存先に書けないときは失敗を返し、元のファイルは変わらない。
#[test]
fn roundtrip_save_failure_keeps_original() {
    let pkg = open_package(common::fixture("basic.pptx"), &Limits::default()).unwrap();
    let missing = common::temp_dir("roundtrip_fail")
        .join("no-such-dir")
        .join("x.pptx");
    assert!(save_unchanged(&pkg, &missing, ppew_core::fsio::Existing::Own).is_err());
    assert!(!missing.exists());
}

#[test]
fn xml_compare_ignores_only_formatting() {
    let same = |a: &[u8], b: &[u8]| same_xml(a, b).is_ok();
    assert!(same(b"<a x='1' y='2'/>", b"<a y=\"2\" x=\"1\"></a>"));
    assert!(same(b"<a xmlns='u'/>", b"<a xmlns:q='u' xmlns='u'/>"));
    assert!(!same(b"<a x='1'/>", b"<a x='2'/>"));
    assert!(!same(b"<a xmlns:p='u'/>", b"<a/>"));
    assert!(!same(b"<a><b/><c/></a>", b"<a><c/><b/></a>"));
    assert!(!same(b"<a><b/></a>", b"<a/>"));
}
