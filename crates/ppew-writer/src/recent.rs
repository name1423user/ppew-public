//! 最近開いたファイル（`PPEWWriter/recent.txt`、1行1パス、新しい順、最大10個）。ppew-sheets の recent.rs と同じ形。

use std::path::{Path, PathBuf};

pub const MAX: usize = 10;
const FILE: &str = "recent.txt";

// mutants: untested — 本物の環境変数を読む入口だけ（中身は app_dir_with でテスト済み）
fn app_dir() -> Option<PathBuf> {
    app_dir_with(env)
}

/// 設定フォルダを決める環境変数。テストでは利用者の本物のフォルダに触らず、テストごとの一時フォルダにする。
#[cfg(not(test))]
pub(crate) fn env(key: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(key)
}

#[cfg(test)]
pub(crate) fn env(_: &str) -> Option<std::ffi::OsString> {
    /// テストのスレッドが終わると消える。
    struct Home(PathBuf);
    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    thread_local! {
        static HOME: Home = Home(std::env::temp_dir().join(format!(
            "ppew-writer-home-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        )));
    }
    HOME.with(|h| Some(h.0.clone().into()))
}

/// `var` は環境変数の引き方（テストで差し替える）。
pub(crate) fn app_dir_with(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let env = |k| var(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support"))
    } else if cfg!(windows) {
        env("APPDATA")
    } else {
        env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config")))
    };
    base.map(|b| b.join("PPEWWriter"))
}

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

/// 改行を含むパス・UTF-8 でないパスは書けないので飛ばす。
pub fn serialize(list: &[PathBuf]) -> String {
    list.iter()
        .filter_map(|p| p.to_str())
        .filter(|s| !s.contains(['\n', '\r']))
        .map(|s| format!("{s}\n"))
        .collect()
}

fn load_from(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(dir.join(FILE))
        .map(|t| parse(&t))
        .unwrap_or_default()
}

/// 一時ファイルに書いてから差し替える。
fn record_in(dir: &Path, path: &Path) -> std::io::Result<()> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut list = load_from(dir);
    push(&mut list, path);
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, serialize(&list))?;
    std::fs::rename(tmp, dir.join(FILE))
}

// mutants: untested — ユーザーの本物の設定フォルダを読む入口だけ（load_from・app_dir_with でテスト済み）
pub fn load() -> Vec<PathBuf> {
    app_dir().map(|d| load_from(&d)).unwrap_or_default()
}

// mutants: untested — ユーザーの本物の設定フォルダに書く入口だけ（record_in・app_dir_with でテスト済み）
pub fn record(path: &Path) {
    if let Some(d) = app_dir()
        && let Err(e) = record_in(&d, path)
    {
        eprintln!("最近開いたファイルを記録できませんでした: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_dedups_and_caps() {
        let mut l: Vec<PathBuf> = (0..MAX).map(|i| PathBuf::from(format!("/{i}"))).collect();
        push(&mut l, PathBuf::from("/3"));
        assert_eq!(l[0], PathBuf::from("/3"));
        assert_eq!(l.len(), MAX);
        push(&mut l, PathBuf::from("/new"));
        assert_eq!(l.len(), MAX);
        assert!(!l.contains(&PathBuf::from("/9")));
    }

    #[test]
    fn app_dir_from_env() {
        use std::ffi::OsString;
        let vars = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        let all: &'static [(&str, &str)] =
            &[("HOME", "/h"), ("APPDATA", "/a"), ("XDG_CONFIG_HOME", "/x")];
        let want = if cfg!(target_os = "macos") {
            "/h/Library/Application Support/PPEWWriter"
        } else if cfg!(windows) {
            "/a/PPEWWriter"
        } else {
            "/x/PPEWWriter"
        };
        assert_eq!(app_dir_with(vars(all)), Some(PathBuf::from(want)));
        // 空の値は無いものとして扱う。
        let empty: &'static [(&str, &str)] =
            &[("HOME", ""), ("APPDATA", ""), ("XDG_CONFIG_HOME", "")];
        assert_eq!(app_dir_with(vars(empty)), None);
        assert_eq!(app_dir_with(|_| None), None);
        if cfg!(not(any(target_os = "macos", windows))) {
            let xdg_empty: &'static [(&str, &str)] = &[("HOME", "/h"), ("XDG_CONFIG_HOME", "")];
            assert_eq!(
                app_dir_with(vars(xdg_empty)),
                Some(PathBuf::from("/h/.config/PPEWWriter"))
            );
        }
    }

    #[test]
    fn parse_dedups_and_caps() {
        assert_eq!(
            parse("/a\n\n/a\n/b\n"),
            vec![PathBuf::from("/a"), PathBuf::from("/b")]
        );
        let many: String = (0..MAX + 1).map(|i| format!("/{i}\n")).collect();
        let l = parse(&many);
        assert_eq!(l.len(), MAX); // ちょうど MAX で止まる
        assert_eq!(l[MAX - 1], PathBuf::from(format!("/{}", MAX - 1)));
    }

    #[test]
    fn roundtrip_in_dir() {
        let dir = std::env::temp_dir().join(format!("ppew-writer-recent-{}", std::process::id()));
        let f = dir.join("a.docx");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&f, b"x").unwrap();
        record_in(&dir, &f).unwrap();
        assert_eq!(load_from(&dir), vec![std::fs::canonicalize(&f).unwrap()]);
        assert_eq!(parse(&serialize(&load_from(&dir))), load_from(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
