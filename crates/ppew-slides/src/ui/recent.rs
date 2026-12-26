//! 最近開いたファイル（SPEC 6章: アプリ独自のデータは設定と最近開いたファイルだけ）。
//!
//! 置き場所は設定と同じフォルダの `recent.txt`（1行に1つのパス、新しい順、最大10個）。

use std::io;
use std::path::{Path, PathBuf};

pub const MAX: usize = 10;
const FILE: &str = "recent.txt";

static OVERRIDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// 画面の操作テスト用: 本物の設定・控えのフォルダに書かないようにする（最初の1回だけ効く）。
pub fn set_app_dir(dir: PathBuf) {
    let _ = OVERRIDE.set(dir);
}

/// アプリのデータを置くフォルダ。macOS `~/Library/Application Support/PPEWSlides`、
/// Windows `%APPDATA%\PPEWSlides`、その他 `$XDG_CONFIG_HOME/PPEWSlides`（無ければ `~/.config/PPEWSlides`）。
pub fn app_dir() -> Option<PathBuf> {
    if let Some(d) = OVERRIDE.get() {
        return Some(d.clone());
    }
    let env = |k| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support"))
    } else if cfg!(windows) {
        env("APPDATA")
    } else {
        env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config")))
    };
    base.map(|b| b.join("PPEWSlides"))
}

/// `path` を先頭に足す（重複は消し、最大 `MAX` 個）。
pub fn push(list: &mut Vec<PathBuf>, path: PathBuf) {
    list.retain(|p| p != &path);
    list.insert(0, path);
    list.truncate(MAX);
}

pub fn parse(text: &str) -> Vec<PathBuf> {
    let mut list = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let p = PathBuf::from(line);
        if !list.contains(&p) && list.len() < MAX {
            list.push(p);
        }
    }
    list
}

/// 1行1パス。改行を含むパス・UTF-8 でないパスは書けないので飛ばす。
pub fn serialize(list: &[PathBuf]) -> String {
    list.iter()
        .filter_map(|p| p.to_str())
        .filter(|s| !s.contains(['\n', '\r']))
        .map(|s| format!("{s}\n"))
        .collect()
}

/// 読めなければ空（初回起動・壊れたファイル）。
pub fn load_from(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(dir.join(FILE))
        .map(|t| parse(&t))
        .unwrap_or_default()
}

/// 開けたファイルを記録する。一時ファイルに書いてから差し替える。
pub fn record_in(dir: &Path, path: &Path) -> io::Result<()> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut list = load_from(dir);
    push(&mut list, path);
    std::fs::create_dir_all(dir)?;
    ppew_ui::files::replace_file(&dir.join(FILE), serialize(&list).as_bytes())
}

pub fn load() -> Vec<PathBuf> {
    app_dir().map(|d| load_from(&d)).unwrap_or_default()
}

pub fn record(path: &Path) -> io::Result<()> {
    match app_dir() {
        Some(d) => record_in(&d, path),
        None => Err(io::Error::new(
            io::ErrorKind::NotFound,
            "設定の置き場所が分かりません",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_layout_recent_push_dedupes_and_caps() {
        let mut list = Vec::new();
        for i in 0..12 {
            push(&mut list, PathBuf::from(format!("/a/{i}.pptx")));
        }
        assert_eq!(list.len(), MAX);
        assert_eq!(list[0], PathBuf::from("/a/11.pptx"));
        push(&mut list, PathBuf::from("/a/5.pptx"));
        assert_eq!(list[0], PathBuf::from("/a/5.pptx"));
        assert_eq!(list.iter().filter(|p| p.ends_with("5.pptx")).count(), 1);
    }

    #[test]
    fn ui_layout_recent_roundtrip_and_broken_input() {
        let list = vec![PathBuf::from("/x/資料.pptx"), PathBuf::from("/y/b.ppt")];
        assert_eq!(parse(&serialize(&list)), list);
        assert_eq!(parse("\n\n/a\n/a\n"), vec![PathBuf::from("/a")]);
        assert!(parse("").is_empty());
    }

    /// ほかの窓の書きかけ（固定の名前）に邪魔されない。
    #[test]
    fn ui_layout_recent_does_not_share_a_fixed_temp_name() {
        let dir = std::env::temp_dir().join(format!("ppew-recent-tmp-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(format!("{FILE}.tmp"))).unwrap();
        record_in(&dir, Path::new("/nonexistent/a.pptx")).unwrap();
        assert_eq!(load_from(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_layout_recent_record_in_dir() {
        let dir = std::env::temp_dir().join(format!("ppew-recent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(load_from(&dir).is_empty());
        record_in(&dir, Path::new("/nonexistent/a.pptx")).unwrap();
        record_in(&dir, Path::new("/nonexistent/b.pptx")).unwrap();
        record_in(&dir, Path::new("/nonexistent/a.pptx")).unwrap();
        let list = load_from(&dir);
        assert_eq!(
            list,
            vec![
                PathBuf::from("/nonexistent/a.pptx"),
                PathBuf::from("/nonexistent/b.pptx")
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
