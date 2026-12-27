//! ファイルを書く・置き換える・消す・改名する処理はここだけ（D-206）。std だけを使う。
//! ほかの場所の直接の呼び出しは `clippy.toml` の `disallowed_methods` が CI で弾く。
//!
//! 使い分け:
//! - 利用者のファイルを保存で置き換える: `replace`
//! - 利用者が選んだ先へ書き出す: `export`
//! - アプリ自身のファイル（設定・控え・下書き・退避）: `write_own`・`copy_own`
//! - 新しいファイルだけ作る: `create_new`
#![allow(clippy::disallowed_methods)]

use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// 利用者のファイルを置き換える前の控え・確認をどうしたか。置き換える関数の必須の引数で、
/// 呼び手が決めずに上書きする経路を作れないようにする（中身は確かめない。呼び手の宣言）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Existing {
    /// 先にファイルがあれば控えを取った（取れなければ呼ばない）。
    BackedUp,
    /// 開いている本体。控えは開いた時に取り、外での変更は呼び手が確かめる。
    Opened,
    /// アプリ自身が作ったファイル（設定・下書き・退避・一時ファイル）。
    Own,
}

static ON_SAVED: std::sync::OnceLock<fn(&Path)> = std::sync::OnceLock::new();

/// [`replace`] が利用者のファイル（`Existing::Own` 以外）を書けた後に、その場所を受け取る口を1回だけ登録する
/// （控えの2か所目。D-210）。呼ばれるのは保存したスレッドなので、すぐ返すこと。
pub fn on_saved(f: fn(&Path)) {
    let _ = ON_SAVED.set(f);
}

/// 作る名前に入れる元の名前の長さ（バイト）。名前は255バイトまでで、時刻や一時ファイルの印が後ろに付く。
pub const STEM_MAX: usize = 150;

/// `s` の先頭 `max` バイトまで（文字の途中では切らない）。
pub fn cut(s: &str, max: usize) -> &str {
    &s[..s.floor_char_boundary(max)]
}

/// 保存で `path` を置き換える。同じフォルダの一時ファイルに `write` で書き、ディスクに書き切ってから
/// 差し替える。途中で失敗・強制終了しても `path` は元のまま。
///
/// - `path` がシンボリックリンクなら指す先に書く（リンクは残す）。フォルダ・特殊ファイル・指す先の無い
///   リンクは断る。
/// - 一時ファイルは新しく作る（Unix は 0600）。元の権限を写してから差し替える。
/// - `before_replace` は書き切った一時ファイルを受け取り、差し替えの直前に呼ばれる。`Err` なら差し替えない。
pub fn replace<E: From<io::Error>>(
    path: &Path,
    existing: Existing,
    write: impl FnOnce(&mut File) -> Result<(), E>,
    before_replace: impl FnOnce(&Path) -> Result<(), E>,
) -> Result<(), E> {
    let (target, perms) = match fs::canonicalize(path) {
        Ok(target) => {
            let meta = fs::metadata(&target)?;
            if !meta.is_file() {
                return Err(not_a_file().into());
            }
            (target, Some(meta.permissions()))
        }
        // 指す先の無いシンボリックリンクは、リンクを普通のファイルで置き換えないよう断る。
        Err(e) if e.kind() == io::ErrorKind::NotFound && fs::symlink_metadata(path).is_err() => {
            (path.to_path_buf(), None)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(not_a_file().into()),
        Err(e) => return Err(e.into()),
    };
    let (tmp, mut file) = create_temp(&target)?;
    let result = (|| {
        write(&mut file)?;
        if let Some(perms) = perms {
            file.set_permissions(perms)?;
        }
        file.sync_all()?;
        drop(file); // Windows は開いたままのファイルを改名できない。
        before_replace(&tmp)?;
        fs::rename(&tmp, &target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    } else {
        sync_parent(&target);
        if existing != Existing::Own
            && let Some(f) = ON_SAVED.get()
        {
            f(&target);
        }
    }
    result
}

/// 利用者が選んだ先へ書き出す（PDF など）。一時ファイルに書き切ってから `path` の名前を差し替える。
/// 権限は新しいファイルの既定。
pub fn export(path: &Path, _existing: Existing, bytes: &[u8]) -> io::Result<()> {
    swap(path, false, |f| f.write_all(bytes))
}

/// アプリ自身のファイル（設定・控え・下書き・退避）を差し替える。本人だけが読める（Unix は 0600）。
/// 利用者が選んだ先には使わない。
pub fn write_own(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    swap(path, true, write)
}

/// `from` の写しをアプリ自身のファイル `to` にする（書きかけは `to` の名前にならない）。
pub fn copy_own(from: &Path, to: &Path) -> io::Result<()> {
    // 先に作らない: fs::copy は無い名前へなら macOS で中身を複製せずに写せる（APFS）。
    let tmp = temp_path(to);
    let done = fs::copy(from, &tmp).and_then(|_| fs::rename(&tmp, to));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// まだ無いファイルを作って書く。先にあれば `AlreadyExists`。書けなければ作った分を消す。
pub fn create_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let done = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if done.is_err() {
        let _ = fs::remove_file(path);
    }
    done
}

/// 落ちたら捨てる一時ファイル・印だけ（差し替えも同期もしない）。残したい中身には使わない。
pub fn write_scratch(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::write(path, bytes)
}

/// アプリ自身のファイルを、中身を消さずに開く（無ければ作る）。ロック・時刻の更新用。
pub fn open_own(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

/// アプリ自身の記録に足す（無ければ作る）。
pub fn append_own(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    fs::remove_file(path)
}

/// フォルダを中身ごと消す。アプリが作った一時フォルダだけに使う。
pub fn remove_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    fs::remove_dir_all(path)
}

/// `target` と同じフォルダに、まだ無い名前の一時ファイルを新しく作る（`.` 始まりで控えにも数えない。
/// Unix は 0600。書いた中身を読み直せる）。
pub fn create_temp(target: &Path) -> io::Result<(PathBuf, File)> {
    create_temp_with(target, true, temp_path)
}

fn swap(
    path: &Path,
    private: bool,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let (tmp, mut file) = create_temp_with(path, private, temp_path)?;
    let done = write(&mut file).and_then(|()| file.sync_all());
    drop(file); // Windows は開いたままのファイルを改名できない。
    let done = done.and_then(|()| fs::rename(&tmp, path));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// `name` が返す名前でファイルを新しく作る。名前が使われていれば16回まで別の名前で試す
/// （名前を差し替えられるのはテストで重なりを起こすため）。
fn create_temp_with(
    target: &Path,
    private: bool,
    mut name: impl FnMut(&Path) -> PathBuf,
) -> io::Result<(PathBuf, File)> {
    let mut last = io::Error::from(io::ErrorKind::AlreadyExists);
    for _ in 0..16 {
        let tmp = name(target);
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create_new(true);
        #[cfg(unix)]
        if private {
            std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        match opts.open(&tmp) {
            Ok(f) => return Ok((tmp, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// 元の名前を短く切った、推測しにくい一時ファイル名（固定にしない）。
fn temp_path(path: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // 新しい依存を足さずに推測しにくい値を作る（RandomState は起動ごとに乱数の鍵を持つ）。
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    if let Ok(t) = SystemTime::now().duration_since(UNIX_EPOCH) {
        h.write_u128(t.as_nanos());
    }
    let short = cut(&name, STEM_MAX);
    path.with_file_name(format!(".{short}.ppew-{:016x}.tmp", h.finish()))
}

fn not_a_file() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "保存先が普通のファイルではありません",
    )
}

/// 差し替え（rename）をディスクに残すため親フォルダを fsync する。
/// 差し替えは済んでいるので失敗は無視する（fsync できないファイルシステムがある）。
// mutants: untested — 親フォルダの fsync は電源断のあとにしか効かず、テストで観測できない
#[cfg(unix)]
fn sync_parent(target: &Path) {
    let dir = target
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let _ = File::open(dir).and_then(|d| d.sync_all());
}

#[cfg(not(unix))]
fn sync_parent(_target: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ppew-fsio-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap(); // allow-compliance
        dir
    }

    /// 名前が使われているときだけ別の名前で試し、他の失敗はすぐ返す（16回で諦める）。
    #[test]
    fn create_temp_retries_only_taken_names() {
        let dir = temp_dir("create_temp");
        let taken = dir.join("taken");
        fs::write(&taken, b"x").unwrap(); // allow-compliance
        let target = dir.join("a.pptx");
        let mut calls = 0;
        let (tmp, _f) = create_temp_with(&target, true, |_| {
            calls += 1;
            if calls == 1 {
                taken.clone()
            } else {
                dir.join("fresh")
            }
        })
        .unwrap(); // allow-compliance
        assert_eq!((tmp, calls), (dir.join("fresh"), 2));
        assert_eq!(fs::read(&taken).unwrap(), b"x"); // allow-compliance
        for (to, kind, tries) in [
            (
                dir.join("missing").join("x"),
                io::ErrorKind::NotFound,
                1usize,
            ),
            (taken.clone(), io::ErrorKind::AlreadyExists, 16),
        ] {
            let mut calls = 0;
            let r = create_temp_with(&target, true, |_| {
                calls += 1;
                to.clone()
            });
            assert_eq!((r.err().map(|e| e.kind()), calls), (Some(kind), tries));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    /// 長い名前でも書け、失敗したら元が残り、一時ファイルも残らない。新規作成は上書きしない。
    #[test]
    fn writes_keep_the_old_file_on_failure() {
        let dir = temp_dir("keep");
        let long = dir.join(format!("{}.pdf", "あ".repeat(80)));
        create_new(&long, b"old").unwrap(); // allow-compliance
        let again = create_new(&long, b"new").map_err(|e| e.kind());
        assert_eq!(again, Err(io::ErrorKind::AlreadyExists));
        let fail = |_: &mut File| Err(io::Error::other("x"));
        assert!(write_own(&long, fail).is_err());
        assert!(replace(&long, Existing::Own, fail, |_| Ok(())).is_err());
        let refuse = |_: &Path| Err(io::Error::other("x"));
        assert!(replace(&long, Existing::Own, |f| f.write_all(b"new"), refuse).is_err());
        assert_eq!(fs::read(&long).unwrap(), b"old"); // allow-compliance
        export(&long, Existing::BackedUp, b"new").unwrap(); // allow-compliance
        assert_eq!(fs::read(&long).unwrap(), b"new"); // allow-compliance
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1); // allow-compliance
        let _ = fs::remove_dir_all(&dir);
    }

    /// 指す先の無いリンクは「普通のファイルではない」、他の開けない理由はそのまま返す。
    #[cfg(unix)]
    #[test]
    fn replace_reports_why_it_cannot_open() {
        let dir = temp_dir("kinds");
        let link = dir.join("link");
        std::os::unix::fs::symlink(dir.join("missing"), &link).unwrap(); // allow-compliance
        let save = |p: &Path| {
            replace::<io::Error>(p, Existing::Own, |_| Ok(()), |_| Ok(()))
                .err()
                .map(|e| e.kind())
        };
        assert_eq!(save(&link), Some(io::ErrorKind::InvalidInput));
        let plain = dir.join("plain");
        fs::write(&plain, b"x").unwrap(); // allow-compliance
        let kind = save(&plain.join("a"));
        assert!(
            kind.is_some_and(|k| k != io::ErrorKind::InvalidInput && k != io::ErrorKind::NotFound),
            "{kind:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
