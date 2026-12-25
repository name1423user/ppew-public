//! 一度も保存していない新しい書類の控え（`PPEWWriter/drafts`）。
//! 落ちても次の起動の画面から戻せる。保存するか「保存せずに閉じる」を選んだら消す。自動では消さない。
//!
//! 書いている間は隣の .lock を握る。握れる .docx だけが持ち主のいない（＝戻せる）控え。

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use ppew_ui::files::millis;

pub fn dir() -> Option<PathBuf> {
    crate::recent::app_dir_with(crate::recent::env).map(|d| d.join("drafts"))
}

/// 読み込みの裏のスレッドでも分かるよう、環境変数ではなくフォルダ名で見る。
pub fn is_draft(path: &Path) -> bool {
    path.parent()
        .is_some_and(|d| d.ends_with("PPEWWriter/drafts"))
}

pub struct Draft {
    path: PathBuf,
    _lock: File,
}

impl Draft {
    /// まだ無い控えの場所を取る。
    pub fn new() -> io::Result<Self> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = dir().ok_or_else(|| io::Error::other("控えの場所が分かりません"))?;
        fs::create_dir_all(&dir)?;
        let name = format!(
            "{}-{}-{}.docx",
            millis(SystemTime::now()),
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        );
        Self::claim(dir.join(name))
    }

    /// `path` の控えを自分の物にする。ほかの窓が持っていれば `Err`。
    pub fn claim(path: PathBuf) -> io::Result<Self> {
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.try_lock()
            .map_err(|_| io::Error::other("この書類はほかの窓で開いています"))?;
        Ok(Self { path, _lock: lock })
    }

    /// 一時ファイルに書いて差し替える（途中で落ちても前の控えが残る）。
    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, bytes)?;
        File::open(&tmp)?.sync_all()?;
        fs::rename(&tmp, &self.path)
    }

    pub fn remove(self) {
        for p in [&self.path, &self.path.with_extension("lock")] {
            if let Err(e) = fs::remove_file(p)
                && e.kind() != io::ErrorKind::NotFound
            {
                eprintln!("控えを消せませんでした: {e}");
            }
        }
    }
}

/// 戻せる控えと、書いた時刻。新しい順。
pub fn list() -> Vec<(PathBuf, u128)> {
    let Some(entries) = dir().and_then(|d| fs::read_dir(d).ok()) else {
        return vec![];
    };
    let mut out: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "docx"))
        .filter(|p| Draft::claim(p.clone()).is_ok())
        .filter_map(|p| {
            let at = millis(fs::metadata(&p).and_then(|m| m.modified()).ok()?);
            Some((p, at))
        })
        .collect();
    out.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    out
}
