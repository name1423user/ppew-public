//! ページ割りの一致テスト（AC-003・POC-001）。見本ごとの「各ページの先頭の段落番号と行」を JSON と比べる。
//! `tests/pagination/*.json` は自作の見本の仮の期待値（`"provisional": true`）で、Word の結果ではなく
//! AC-003・POC-001 の合否には数えない。実物は `$PPEW_FIXTURES/writer/pagination/*.json`（`fixture` は
//! `$PPEW_FIXTURES/writer/` からの名前）に置く。形: `{"fixture": "x.docx", "provisional": true, "pages": [[段落番号, 行], ...]}`。
//! shortcut: JSON は数字を順に拾うだけの手書きの読み取り（serde_json を足さない）。
use std::path::{Path, PathBuf};

use ppew_wml::docx::load_docx;
use ppew_wml::page_display::{layout_body, paginate_body};
use ppew_wml::pagination::Placement;

fn manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

/// 各ページの最初の置き場所（段落番号、行または表の行）。
fn actual(docx: &Path) -> Vec<(usize, usize)> {
    let body = layout_body(&load_docx(docx).unwrap());
    paginate_body(&body)
        .iter()
        .map(|pg| match pg.columns[0].placements.first() {
            Some(Placement::Para { block, lines, .. }) => (*block, lines.start),
            Some(Placement::Rows { block, rows, .. }) => (*block, rows.start),
            None => (usize::MAX, 0),
        })
        .collect()
}

fn expected(json: &str) -> (String, Vec<(usize, usize)>) {
    let name = json
        .split("\"fixture\"")
        .nth(1)
        .and_then(|s| s.split('"').nth(1))
        .expect("fixture")
        .to_string();
    let pages = json.split("\"pages\"").nth(1).expect("pages");
    let nums: Vec<usize> = pages
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap())
        .collect();
    (name, nums.chunks(2).map(|c| (c[0], c[1])).collect())
}

fn check_dir(dir: &Path, fixtures: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut n = 0;
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let (name, want) = expected(&std::fs::read_to_string(&p).unwrap());
        assert_eq!(actual(&fixtures.join(&name)), want, "{}", p.display());
        n += 1;
    }
    n
}

#[test]
fn pagination_match_provisional_fixtures() {
    let n = check_dir(
        &manifest().join("tests/pagination"),
        &manifest().join("../../tests/fixtures"),
    );
    assert!(n >= 2, "仮の期待値が足りない: {n}");
}

#[test]
fn pagination_match_real_fixtures_if_present() {
    let Ok(root) = std::env::var("PPEW_FIXTURES") else {
        return; // 見本が無ければ飛ばす
    };
    let root = Path::new(&root).join("writer");
    check_dir(&root.join("pagination"), &root);
}

#[test]
fn pagination_match_parses_json_shape() {
    let (n, p) = expected(r#"{"fixture":"a.docx","provisional":true,"pages":[[0,0],[3,12]]}"#);
    assert_eq!((n.as_str(), p), ("a.docx", vec![(0, 0), (3, 12)]));
}
