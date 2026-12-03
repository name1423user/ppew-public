//! テスト共通: 見本の場所。

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// リポジトリの自作見本（`tests/fixtures/`）。
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

pub fn own_fixtures() -> Vec<PathBuf> {
    [
        "basic.pptx",
        "charts.pptx",
        "50slides.pptx",
        "fidelity.pptx",
        "animation.pptx",
        "animation_effects.pptx",
        "animation_triggers.pptx",
        "transitions_cover.pptx",
        "transitions_min.pptx",
        "notes.pptx",
        "comments.pptx",
        "comments_legacy.pptx",
        "comments_mixed.pptx",
    ]
    .iter()
    .map(|n| fixture(n))
    .collect()
}

/// `PPEW_FIXTURES` の下の .pptx / .pptm。設定が無ければ skip したと出力して空を返す。
pub fn external_fixtures(test: &str) -> Vec<PathBuf> {
    let Some(dir) = std::env::var_os("PPEW_FIXTURES") else {
        println!("skip {test}: PPEW_FIXTURES が設定されていません");
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("PPEW_FIXTURES を読めません")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "pptx" | "pptm"))
        })
        .collect();
    files.sort();
    if files.is_empty() {
        println!("skip {test}: PPEW_FIXTURES に .pptx がありません");
    }
    files
}

/// テストごとの空の一時フォルダ。
pub fn temp_dir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ppew-ooxml-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
