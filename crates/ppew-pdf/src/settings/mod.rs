//! 次に開いたときも覚えておくこと: 左右の欄の開閉（D-157）と、最近使ったファイル（起動画面）。
//! 置き場所は呼ぶ側が渡す。テストは利用者のフォルダに書かない。

use std::path::{Path, PathBuf};

const PANELS: &str = "panels.txt";
const RECENT: &str = "recent.txt";
pub const RECENT_MAX: usize = 8;

/// アプリの設定フォルダ（控えのフォルダの隣）。
// mutants: untested — 本物の設定フォルダを指すだけ
pub fn app_dir() -> Option<PathBuf> {
    Some(crate::signature_ui::default_dir()?.parent()?.to_path_buf())
}

fn write(dir: &Path, file: &str, text: &str) {
    if let Err(e) = replace(&dir.join(file), text) {
        eprintln!("設定を記録できませんでした: {e}");
    }
}

/// 一時ファイルに書いて差し替える（書いている途中で落ちても前の内容が残る）。
pub(crate) fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    ppew_ui::files::write_unless_changed(
        path,
        ppew_ui::files::Stamp::read(path),
        ppew_ui::files::Existing::Own,
        |f| f.write_all(text.as_bytes()),
    )?;
    Ok(())
}

/// （左の欄, 右の欄）。記録が無ければ両方閉じる。
pub fn panels(dir: &Path) -> (bool, bool) {
    let t = std::fs::read_to_string(dir.join(PANELS)).unwrap_or_default();
    let open = |key| t.lines().any(|l| l == key);
    (open("left"), open("right"))
}

pub fn save_panels(dir: &Path, left: bool, right: bool) {
    let mut t = String::new();
    for (open, key) in [(left, "left\n"), (right, "right\n")] {
        if open {
            t.push_str(key);
        }
    }
    write(dir, PANELS, &t);
}

/// 新しい順。無くなったファイルは出さない。
pub fn recent(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(dir.join(RECENT))
        .unwrap_or_default()
        .lines()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .take(RECENT_MAX)
        .collect()
}

pub fn add_recent(dir: &Path, path: &Path) {
    let mut list = recent(dir);
    list.retain(|p| p != path);
    list.insert(0, path.to_path_buf());
    list.truncate(RECENT_MAX);
    let text: Vec<_> = list.iter().filter_map(|p| p.to_str()).collect();
    write(dir, RECENT, &text.join("\n"));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 上書きでなく差し替え（前のファイルを指す別名は前の内容のまま）。
    #[test]
    fn settings_are_replaced_not_rewritten_in_place() {
        let dir = std::env::temp_dir().join(format!("ppew-pdf-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        replace(&dir.join("t.txt"), "old").unwrap();
        std::fs::hard_link(dir.join("t.txt"), dir.join("link")).unwrap();
        replace(&dir.join("t.txt"), "new").unwrap();
        assert_eq!(std::fs::read(dir.join("link")).unwrap(), b"old");
        assert_eq!(std::fs::read(dir.join("t.txt")).unwrap(), b"new");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn settings_panels_and_recent_are_remembered() {
        let dir = std::env::temp_dir().join(format!("ppew-pdf-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(panels(&dir), (false, false));
        save_panels(&dir, true, false);
        assert_eq!(panels(&dir), (true, false));
        save_panels(&dir, false, true);
        assert_eq!(panels(&dir), (false, true));
        assert!(recent(&dir).is_empty());
        let files: Vec<PathBuf> = (0..10).map(|i| dir.join(format!("{i}.pdf"))).collect();
        for f in &files {
            std::fs::write(f, b"x").unwrap();
            add_recent(&dir, f);
        }
        add_recent(&dir, &files[5]);
        let r = recent(&dir);
        assert_eq!(r.len(), RECENT_MAX);
        assert_eq!((&r[0], &r[1]), (&files[5], &files[9]));
        std::fs::remove_file(&files[9]).unwrap();
        assert!(!recent(&dir).contains(&files[9]));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
