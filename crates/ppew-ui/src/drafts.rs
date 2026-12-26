//! 一度も保存していない新しい書類の控え（Writer の `.docx`、Slides の `.pptx`）。
//! 落ちても次の起動の画面から戻せる。保存するか「捨てる」を選んだら消す。自動では消さない。
//!
//! 書いている間は隣の .lock を握る。握れる控えだけが持ち主のいない（＝戻せる）控え。

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use crate::files::millis;

pub struct Draft {
    path: PathBuf,
    _lock: File,
}

impl Draft {
    /// `dir` に、まだ無い控え（拡張子 `ext`）の場所を取る。
    pub fn new(dir: &Path, ext: &str) -> io::Result<Self> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(dir)?;
        let name = format!(
            "{}-{}-{}.{ext}",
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

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 一時ファイルに書いて差し替える（途中で落ちても前の控えが残る）。
    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let tmp = self.path.with_extension("tmp");
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        // Windows の sync_all は書き込みで開いたハンドルでないと失敗する。
        file.sync_all()?;
        drop(file);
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
pub fn list(dir: &Path, ext: &str) -> Vec<(PathBuf, u128)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return vec![];
    };
    let mut out: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == ext))
        .filter(|p| Draft::claim(p.clone()).is_ok())
        .filter_map(|p| {
            let at = millis(fs::metadata(&p).and_then(|m| m.modified()).ok()?);
            Some((p, at))
        })
        .collect();
    out.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    out
}
