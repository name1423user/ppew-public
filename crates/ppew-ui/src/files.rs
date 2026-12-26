//! ファイルの安全な扱い（自動保存の控え・外での変更の見張り・一時ファイルに書いて差し替え）。
//! Slides（PLAN M4-T02・M4-T03）から移し、Sheets（PLAN M5-T02）と共用する。GPUI に依存しない。
//!
//! - 開いた時点の元ファイルを控えフォルダへ写す。同じファイルの控えは最新 `KEEP` 個（直前と中身が同じなら増やさない）、
//!   `MAX_AGE`（30日）より古い控えは起動時に消す。
//! - 開いているファイルの更新時刻と大きさを `POLL`（1秒）ごとに見る（新しい依存を足さない）。
//!
//! shortcut: 更新時刻と大きさだけで比べる。時刻の刻みが粗い場所（FAT の2秒）で同じ大きさに
//! 同じ秒のうちに書き換えられると見逃す。困ったら内容のハッシュを足す。

use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::backup_store;
/// 控えを読む前に呼ぶ（古い控えは塊の一覧になっている。D-197）。
pub use crate::backup_store::unpack;

/// 手が止まってから保存するまで。
pub const DELAY: Duration = Duration::from_secs(2);
/// 同じファイルの控えの数。
pub const KEEP: usize = 10;
/// これより古い控えは起動時に消す。
pub const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// 同じファイルの控えを見分ける印（元のパスの FNV-1a。版をまたいで変わらない）。
pub fn file_key(original: &Path) -> String {
    let full = fs::canonicalize(original).unwrap_or_else(|_| original.to_path_buf());
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in full.as_os_str().as_encoded_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// 1970年からのミリ秒（控えの名前の時刻）。
pub fn millis(t: SystemTime) -> u128 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// 作る名前に入れる元の名前の長さ（バイト）。名前は255バイトまでで、時刻や一時ファイルの印が後ろに付く
/// （保存側の一時ファイルの分も残す）。
const STEM_MAX: usize = 150;

/// `s` の先頭 `max` バイトまで（文字の途中では切らない）。
fn cut(s: &str, max: usize) -> &str {
    &s[..s.floor_char_boundary(max)]
}

/// 控えの名前 `元の名前.印.時刻(ミリ秒).拡張子`。拡張子は元のまま（`.xls`・`.csv` も）。
/// 元に名前・拡張子が無いときだけ、呼び出し側のアプリ名 `app` と拡張子 `ext` を使う。
pub fn backup_name(original: &Path, key: &str, now: SystemTime, app: &str, ext: &str) -> String {
    let stem = original
        .file_stem()
        .map_or_else(|| app.to_string(), |s| s.to_string_lossy().into_owned());
    let ext = original
        .extension()
        .map_or_else(|| ext.to_string(), |s| s.to_string_lossy().into_owned());
    format!("{}.{key}.{}.{ext}", cut(&stem, STEM_MAX), millis(now))
}

/// 控えの名前から（印, 時刻）を読む。控えでない名前（書きかけの `.` 始まりなど）は `None`。
fn parse_name(name: &str) -> Option<(&str, u128)> {
    if name.starts_with('.') {
        return None;
    }
    let mut it = name.rsplitn(4, '.');
    let (_ext, time, key, _stem) = (it.next()?, it.next()?, it.next()?, it.next()?);
    let hex = key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit());
    Some((key, time.parse().ok().filter(|_| hex)?))
}

/// フォルダの中の控え（名前, 印, 時刻）。
pub fn list(dir: &Path) -> io::Result<Vec<(PathBuf, String, u128)>> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir)? {
        let path = e?.path();
        let parsed = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(parse_name)
            .map(|(k, t)| (k.to_string(), t));
        if let Some((key, time)) = parsed {
            out.push((path, key, time));
        }
    }
    Ok(out)
}

/// 開いた時点の `original` を `dir` へ写し、同じファイルの控えを最新 `KEEP` 個に減らす。
/// 写し終えてから名前を付けるので、途中で落ちても書きかけの控えは数えない。
/// 控えは資料の写しなので、Unix では本人だけが読めるフォルダ（0700）に置く。
/// 古い控えの片付けに失敗しても、新しい控えができていれば成功とする（自動保存を止めない）。
/// `app`・`ext` は元に名前・拡張子が無いときの控えの名前（`backup_name`）。
pub fn backup_in(
    dir: &Path,
    original: &Path,
    now: SystemTime,
    app: &str,
    ext: &str,
) -> io::Result<PathBuf> {
    keep_backup(dir, original, now, app, ext, |partial| {
        fs::copy(original, partial).map(|_| ())
    })
}

/// `backup_in` と同じ決まりで、ファイルの代わりに手元の中身 `bytes` を控えにする
/// （版に戻す前の、まだ書いていない編集も含むいまの内容。UX-01）。
pub fn backup_bytes_in(
    dir: &Path,
    original: &Path,
    now: SystemTime,
    app: &str,
    ext: &str,
    bytes: &[u8],
) -> io::Result<PathBuf> {
    keep_backup(dir, original, now, app, ext, |partial| {
        fs::write(partial, bytes)
    })
}

/// 聞けない終了（Dock の「終了」・ログアウト）で書き先の無い編集の退避先: 控えのフォルダの隣の
/// `recovered/<元の名前>（回復 <時刻>）.<ext>`。時刻が名前に入るので前の退避は上書きしない。
/// 呼ぶ側は書いた後「最近使ったファイル」に足す（次の起動で見つけられるように）。
pub fn recovery_path(
    backup_dir: &Path,
    original: Option<&Path>,
    ext: &str,
    now: SystemTime,
) -> io::Result<PathBuf> {
    let dir = backup_dir.with_file_name("recovered");
    fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    let stem = original
        .and_then(Path::file_stem)
        .map_or("無題".into(), |s| s.to_string_lossy());
    let stem = cut(&stem, STEM_MAX);
    Ok(dir.join(format!("{stem}（回復 {}）.{ext}", millis(now))))
}

/// `original` の控え（場所, 時刻のミリ秒）を古い順に。控えのフォルダが無ければ空。
pub fn versions_of(dir: &Path, original: &Path) -> io::Result<Vec<(PathBuf, u128)>> {
    let key = file_key(original);
    let all = match list(dir) {
        Ok(l) => l,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    let mut same: Vec<_> = all
        .into_iter()
        .filter(|(_, k, _)| *k == key)
        .map(|(p, _, t)| (p, t))
        .collect();
    same.sort_by_key(|(_, t)| *t);
    Ok(same)
}

fn keep_backup(
    dir: &Path,
    original: &Path,
    now: SystemTime,
    app: &str,
    ext: &str,
    fill: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    let key = file_key(original);
    let name = backup_name(original, &key, now, app, ext);
    let dest = dir.join(&name);
    // 2つの窓・プロセスが同じ時刻に控えを作っても、書きかけを取り合わない名前にする。
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let partial = dir.join(format!(
        ".{name}.{}.{}.partial",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let copied = fill(&partial).and_then(|_| fs::rename(&partial, &dest));
    if let Err(e) = copied {
        let _ = fs::remove_file(&partial);
        return Err(e);
    }
    let mut same: Vec<_> = match list(dir) {
        Ok(l) => l.into_iter().filter(|(_, k, _)| *k == key).collect(),
        Err(e) => {
            eprintln!("古い控えを数えられませんでした: {e}");
            return Ok(dest);
        }
    };
    same.sort_by_key(|(_, _, t)| std::cmp::Reverse(*t));
    // 中身が同じ直前の控えは新しい方に置き換える（開き直すだけで10個が同じ中身で埋まり、場所も10倍使うため）。
    if let Some(i) = same.iter().position(|(p, _, _)| *p != dest)
        && same_content(&same[i].0, &dest).unwrap_or(false)
        && fs::remove_file(&same[i].0).is_ok()
    {
        same.remove(i);
    }
    for (path, _, _) in same.iter().skip(KEEP) {
        if let Err(e) = fs::remove_file(path) {
            eprintln!("古い控えを消せませんでした: {e}");
        }
    }
    // 一番新しい控え（`dest`）は写しのまま、古いものは塊に分ける（D-197）。失敗してもそのまま残る。
    for (path, _, _) in same.iter().take(KEEP).filter(|(p, _, _)| *p != dest) {
        if let Err(e) = backup_store::pack(path) {
            eprintln!("古い控えを小さくできませんでした: {e}");
        }
    }
    sweep_chunks(dir, SystemTime::now());
    Ok(dest)
}

fn sweep_chunks(dir: &Path, now: SystemTime) {
    let done = list(dir).and_then(|l| {
        let paths: Vec<_> = l.into_iter().map(|(p, _, _)| p).collect();
        backup_store::sweep(&paths, dir, now)
    });
    if let Err(e) = done {
        eprintln!("使わなくなった控えの塊を消せませんでした: {e}");
    }
}

/// 2つのファイルの中身が同じか（大きいファイルを丸ごと持たないように少しずつ比べる）。
fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let mut left = a.metadata()?.len();
    if left != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (vec![0; 64 << 10], vec![0; 64 << 10]);
    while left > 0 {
        let n = left.min(x.len() as u64) as usize;
        a.read_exact(&mut x[..n])?;
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
        left -= n as u64;
    }
    Ok(true)
}

/// `MAX_AGE` より古い控えを消す（起動時）。消した数を返す。消せないものは飛ばして続ける。
pub fn prune_expired(dir: &Path, now: SystemTime) -> io::Result<usize> {
    let limit = millis(now).saturating_sub(MAX_AGE.as_millis());
    let mut n = 0;
    for (path, _, time) in list(dir)? {
        if time < limit {
            match fs::remove_file(path) {
                Ok(()) => n += 1,
                Err(e) => eprintln!("古い控えを消せませんでした: {e}"),
            }
        }
    }
    sweep_chunks(dir, now);
    Ok(n)
}

/// `path` に上書き保存できそうか（開いた時点で調べる。SPEC 5章「読み取り専用の場所」）。
/// 保存は同じフォルダに一時ファイルを書いて差し替えるので、ファイルの読み取り専用の印と、
/// フォルダに書けるか（保存と同じ一意な名前の隠しの試しファイルを作ってすぐ消す）の両方を見る。
pub fn writable(path: &Path) -> bool {
    if fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        return false;
    }
    if path.parent().is_none() {
        return false;
    }
    match create_temp(path) {
        Ok((probe, file)) => {
            drop(file); // Windows は開いたままのファイルを消せない。
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// 保存の表示（SPEC 9章: タイトルバー横）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Saved,
    Dirty,
    Saving,
    Failed,
    /// 元の形式では上書きしない（.xls・読めない文字を置き換えた CSV など。Sheets）。別名で保存する。
    NoOverwrite,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Saved => "保存済み",
            Status::Dirty => "未保存の変更あり",
            Status::Saving => "保存中…",
            // 色だけに頼らず、次にできることも書く。
            // mutants: equivalent — 「→true」は macOS で回すと同じ（「→false」は status_failed_label が捕まえる）
            Status::Failed if cfg!(target_os = "macos") => "保存失敗（再試行は ⌘S）",
            Status::Failed => "保存失敗（再試行は Ctrl+S）",
            Status::NoOverwrite => "上書きしません（別名で保存）",
        }
    }
}

/// ファイルを見る間隔（3秒以内に知らせるため）。
pub const POLL: Duration = Duration::from_secs(1);

/// SPEC 5章「エッジケース」の文言。
pub const MSG_CHANGED: &str = "このファイルが別のアプリで変更されました";
/// SPEC に無い（消えた・名前が変わった）ので案。
pub const MSG_MISSING: &str =
    "このファイルが見つかりません（移動または削除されました）。自分の編集を別名で保存してください";

/// ファイルの形（更新時刻と大きさ）。読めなければ `None`（消えた・名前が変わった）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl Stamp {
    pub fn read(path: &Path) -> Option<Stamp> {
        let m = fs::metadata(path).ok()?;
        Some(Stamp {
            modified: m.modified().ok(),
            len: m.len(),
        })
    }
}

/// 外での変更の状態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum External {
    None,
    Changed,
    Missing,
}

impl External {
    /// 通知バーの文言（無ければ `None`）。
    pub fn message(self) -> Option<&'static str> {
        match self {
            External::None => None,
            External::Changed => Some(MSG_CHANGED),
            External::Missing => Some(MSG_MISSING),
        }
    }

    /// 「読み直す」を出すか（消えたファイルは読み直せない）。
    pub fn can_reload(self) -> bool {
        self == External::Changed
    }
}

/// 開いているファイルの見張り。
#[derive(Debug)]
pub struct Watcher {
    known: Option<Stamp>,
    state: External,
}

impl Watcher {
    /// 開いた時点の形を覚える。
    pub fn new(known: Option<Stamp>) -> Self {
        Self {
            known,
            state: External::None,
        }
    }

    pub fn state(&self) -> External {
        self.state
    }

    pub fn known(&self) -> Option<Stamp> {
        self.known
    }

    /// 今の形を見る。状態が変わったら真（通知を出し直す）。
    /// 一度「変更あり」になったら、選ぶまでそのまま（書き戻されても勝手に消さない）。
    pub fn check(&mut self, now: Option<Stamp>) -> bool {
        let next = match (self.state, now) {
            (External::Changed, _) => External::Changed,
            (_, None) => External::Missing,
            (_, Some(s)) if Some(s) == self.known => External::None,
            (_, Some(_)) => External::Changed,
        };
        let changed = next != self.state;
        self.state = next;
        changed
    }

    /// 自分で保存した（別名保存で先が変わったときも）。その形を覚え直し、知らせを消す。
    pub fn saved(&mut self, now: Option<Stamp>) {
        self.known = now;
        self.state = External::None;
    }
}

/// 自分の保存の結果。
#[derive(Debug)]
pub enum Saved {
    /// 書いた。書いた後の形（`Watcher::saved` に渡す）。
    Done(Option<Stamp>),
    /// 書く直前に見たら外で変わっていたので書かなかった。そのときの形（`Watcher::check` に渡す）。
    External(Option<Stamp>),
}

/// 外での変更を上書きしないように、同じフォルダの一時ファイルに書いてから `path` と差し替える。
///
/// - 書く前に一度、書き切った後・差し替える直前にもう一度 `path` の形を見て、`known` と違えば
///   差し替えずにやめる（一時ファイルは消す。D-018）。
/// - 書いた後の形は一時ファイルから取る（rename で更新時刻と大きさは変わらない）。
/// - 一時ファイルは新しく作る（既存のファイル・リンクを開かない。Unix は 0600）。元の権限を写してから差し替える。
/// - `path` がシンボリックリンクなら指す先に書く。フォルダ・特殊ファイルは断る。
/// - 途中で失敗・強制終了しても、`path` は元のまま（差し替えは rename の1回だけ）。
///
/// shortcut: ppew-ooxml の `write_atomically`（crate 内だけ）と同じ方式の写し。公開されたらそちらを使う。
/// shortcut: 確かめてから rename するまでの間（マイクロ秒）の変更は防げない。
pub fn write_unless_changed(
    path: &Path,
    known: Option<Stamp>,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<Saved> {
    let now = Stamp::read(path);
    if now != known {
        return Ok(Saved::External(now));
    }
    let (target, perms) = match fs::canonicalize(path) {
        Ok(target) => {
            let meta = fs::metadata(&target)?;
            if !meta.is_file() {
                return Err(not_a_file());
            }
            (target, Some(meta.permissions()))
        }
        // 指す先の無いシンボリックリンクは、リンクを普通のファイルで置き換えないよう断る。
        Err(e) if e.kind() == io::ErrorKind::NotFound && fs::symlink_metadata(path).is_err() => {
            (path.to_path_buf(), None)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(not_a_file()),
        Err(e) => return Err(e),
    };
    let (tmp, mut file) = create_temp(&target)?;
    let result = (|| {
        write(&mut file)?;
        if let Some(perms) = perms {
            file.set_permissions(perms)?;
        }
        file.sync_all()?;
        drop(file);
        let now = Stamp::read(path);
        if now != known {
            return Ok(Saved::External(now));
        }
        let written = Stamp::read(&tmp);
        fs::rename(&tmp, &target)?;
        Ok(Saved::Done(written))
    })();
    if matches!(result, Ok(Saved::Done(_))) {
        sync_parent(&target);
    } else {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// 設定などの小さいファイルを、一意な名前の一時ファイルに書いて差し替える
/// （同時に書いても混ざらない。後から書いた方が残る）。
pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (tmp, mut file) = create_temp(path)?;
    let done = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file); // Windows は開いたままのファイルを改名できない。
    let done = done.and_then(|()| fs::rename(&tmp, path));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

fn not_a_file() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "保存先が普通のファイルではありません",
    )
}

// mutants: untested — フォルダの fsync。結果を外から確かめられない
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

/// `target` と同じフォルダに、まだ無い名前の一時ファイルを新しく作る（`.` 始まりで控えにも数えない）。
fn create_temp(target: &Path) -> io::Result<(PathBuf, File)> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut last = io::Error::from(io::ErrorKind::AlreadyExists);
    for _ in 0..16 {
        // 新しい依存を足さずに推測しにくい値を作る（RandomState は起動ごとに乱数の鍵を持つ）。
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u32(std::process::id());
        h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
        h.write_u128(millis(SystemTime::now()));
        let short = cut(&name, STEM_MAX);
        let tmp = target.with_file_name(format!(".{short}.ppew-{:016x}.tmp", h.finish()));
        let mut opts = OpenOptions::new();
        // 書いた中身を呼び出し側が読み直せるようにする
        opts.read(true).write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        match opts.open(&tmp) {
            Ok(f) => return Ok((tmp, f)),
            // mutants: untested — 乱数の名前なので衝突（AlreadyExists）をテストで起こせない。「→true」は等価（他の誤りも16回試した後に同じ誤りを返す）
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

pub const MSG_NO_TARGET_BACKUP: &str =
    "同じ名前のファイルの控えを取れないため、保存しませんでした。別の名前にしてください";

/// 別名で保存・写し・書き出しの先に、もうファイルがあれば控えを取る（控えなしで上書きしない）。
/// 先が無ければ何もしない。控えを取れなければ `Err` で、呼び手は書かない。
/// `ext` は先に拡張子が無いときの控えの拡張子。
pub fn keep_before_overwrite(
    backups: Option<&Path>,
    target: &Path,
    app: &str,
    ext: &str,
) -> Result<(), String> {
    if fs::metadata(target).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
        return Ok(());
    }
    let kept = backups.map(|d| backup_in(d, target, SystemTime::now(), app, ext));
    match kept {
        Some(Ok(_)) => Ok(()),
        other => {
            if let Some(Err(e)) = other {
                eprintln!("控えを作れませんでした: {e}");
            }
            Err(MSG_NO_TARGET_BACKUP.into())
        }
    }
}

/// PDF の書き出し先。拡張子が .pdf でなければ後ろに足す（資料のファイルを選んでも PDF で潰さない）。
/// 足した先に何かあるかは、呼び手が `renamed_onto_existing` で見る。
pub fn pdf_path(typed: &Path) -> PathBuf {
    if typed
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
    {
        return typed.to_path_buf();
    }
    let mut name = typed.as_os_str().to_os_string();
    name.push(".pdf");
    PathBuf::from(name)
}

/// 選択画面の後で拡張子を足すなどして名前が変わった先に、もうファイルがある。
/// その上書きは選択画面で確かめられていないので、呼び手は書かない。
pub fn renamed_onto_existing(typed: &Path, target: &Path) -> bool {
    typed != target && target.exists()
}

/// `renamed_onto_existing` で書かなかったときの文言。
pub fn msg_renamed_exists(target: &Path) -> String {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    format!("「{name}」がすでにあるため書いていません。別の名前を選んでください")
}

/// 別名保存で選んだ先が、開いているファイルそのものか（あれば「このまま上書き」と同じ流れに回す）。
/// 選んだ先がまだ無い（消えた元の場所を選んだ）なら、控えに取る版が無いので違うとみなす。
/// 書き方の違うパス（`a/../a.pptx`・大文字小文字・別名のリンク）も同じとみる。
pub fn same_file(open: &Path, chosen: &Path) -> bool {
    let (Ok(a), Ok(b)) = (fs::metadata(open), fs::metadata(chosen)) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        a.dev() == b.dev() && a.ino() == b.ino()
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        // Windows の canonicalize は実際の大文字小文字に揃える。
        matches!((fs::canonicalize(open), fs::canonicalize(chosen)), (Ok(a), Ok(b)) if a == b)
    }
}

/// OS から渡された URL（`file:///a%20b.pptx`）をパスにする。ファイル以外は `None`。
pub fn path_from_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(h), Some(l)) = (
                bytes.get(i + 1).and_then(|b| hex(*b)),
                bytes.get(i + 2).and_then(|b| hex(*b)),
            )
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok().map(Into::into)
}

#[cfg(test)]
mod tests {
    /// ファイル名の上限（255バイト）に近い名前でも、控え・退避・差し替えの名前が作れる。
    #[test]
    fn long_file_names_can_be_backed_up_recovered_and_replaced() {
        let root = std::env::temp_dir().join(format!("ppew-files-long-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let original = root.join(format!("{}.pptx", "長".repeat(83)));
        std::fs::write(&original, b"old").unwrap();
        assert!(super::writable(&original));
        let dir = root.join("backups");
        let kept = super::backup_in(
            &dir,
            &original,
            std::time::SystemTime::now(),
            "slides",
            "pptx",
        )
        .unwrap();
        assert_eq!(std::fs::read(&kept).unwrap(), b"old");
        assert_eq!(super::versions_of(&dir, &original).unwrap().len(), 1);
        let out = super::recovery_path(&dir, Some(&original), "pptx", std::time::SystemTime::now())
            .unwrap();
        super::replace_file(&out, b"new").unwrap();
        super::replace_file(&original, b"new").unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recovery_path_keeps_name_outside_backups() {
        let root = std::env::temp_dir().join(format!("ppew-recovery-{}", std::process::id()));
        let at = |ms| super::UNIX_EPOCH + std::time::Duration::from_millis(ms);
        let p = super::recovery_path(&root.join("backups"), None, "docx", at(5)).unwrap();
        assert_eq!(p, root.join("recovered").join("無題（回復 5）.docx"));
        assert!(p.parent().unwrap().is_dir());
        let q = super::recovery_path(
            &root.join("backups"),
            Some("/a/表.xlsm".as_ref()),
            "xlsm",
            at(6),
        );
        assert_eq!(q.unwrap(), root.join("recovered").join("表（回復 6）.xlsm"));
        std::fs::remove_dir_all(root).unwrap();
    }

    use super::*;
    use std::io::Write;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ppew-ui-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn entries(dir: &Path) -> usize {
        fs::read_dir(dir).unwrap().count()
    }

    #[test]
    fn write_replaces_and_returns_temp_stamp() {
        let dir = tmp("write");
        let f = dir.join("a.xlsx");
        fs::write(&f, b"old").unwrap();
        let r = write_unless_changed(&f, Stamp::read(&f), |w| w.write_all(b"new!")).unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"new!");
        let Saved::Done(stamp) = r else {
            panic!("書けるはず")
        };
        assert_eq!(stamp, Stamp::read(&f));
        assert_eq!(entries(&dir), 1, "一時ファイルが残らない");
    }

    #[test]
    fn write_failure_keeps_original() {
        let dir = tmp("fail");
        let f = dir.join("a.xlsx");
        fs::write(&f, b"original").unwrap();
        let r = write_unless_changed(&f, Stamp::read(&f), |w| {
            w.write_all(b"half")?;
            Err(io::Error::other("途中で失敗"))
        });
        assert!(r.is_err());
        assert_eq!(fs::read(&f).unwrap(), b"original");
        assert_eq!(entries(&dir), 1);
    }

    #[test]
    fn write_stops_when_changed_before_or_during() {
        let dir = tmp("changed");
        let f = dir.join("a.xlsx");
        fs::write(&f, b"original").unwrap();
        let known = Stamp::read(&f);
        // 書いている間に外で変わった: 差し替えない。
        let r = write_unless_changed(&f, known, |w| {
            fs::write(&f, b"theirs, longer").unwrap();
            w.write_all(b"mine")
        })
        .unwrap();
        assert!(matches!(r, Saved::External(s) if s == Stamp::read(&f)));
        assert_eq!(fs::read(&f).unwrap(), b"theirs, longer");
        assert_eq!(entries(&dir), 1);
        // 書く前から違う: 書き始めもしない。
        let r = write_unless_changed(&f, known, |_| panic!("書かない")).unwrap();
        assert!(matches!(r, Saved::External(_)));
    }

    #[test]
    fn write_new_file_and_refuses_directory() {
        let dir = tmp("new");
        let f = dir.join("new.xlsx");
        let r = write_unless_changed(&f, None, |w| w.write_all(b"x")).unwrap();
        assert!(matches!(r, Saved::Done(Some(_))));
        let r = write_unless_changed(&dir, Stamp::read(&dir), |w| w.write_all(b"x"));
        assert!(r.is_err());
    }

    #[cfg(unix)]
    #[test]
    fn write_keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp("perm");
        let f = dir.join("a.xlsx");
        fs::write(&f, b"x").unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o640)).unwrap();
        write_unless_changed(&f, Stamp::read(&f), |w| w.write_all(b"yy")).unwrap();
        let mode = fs::metadata(&f).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
    }

    #[test]
    fn url_to_path() {
        assert_eq!(
            path_from_url("file:///a%20b/c.xlsx"),
            Some(PathBuf::from("/a b/c.xlsx"))
        );
        assert_eq!(path_from_url("https://x"), None);
        assert_eq!(path_from_url("file:///%zz"), Some(PathBuf::from("/%zz")));
    }
    #[test]
    fn prune_expired_boundary_is_thirty_days() {
        let dir = tmp("prune");
        let now = SystemTime::now();
        let day = Duration::from_secs(24 * 60 * 60);
        let key = "0123456789abcdef";
        let young = dir.join(format!("a.{key}.{}.xlsx", millis(now - day * 29)));
        let old = dir.join(format!("a.{key}.{}.xlsx", millis(now - day * 31)));
        fs::write(&young, b"x").unwrap();
        fs::write(&old, b"x").unwrap();
        assert_eq!(prune_expired(&dir, now).unwrap(), 1);
        assert!(young.exists());
        assert!(!old.exists());
    }

    #[test]
    fn file_key_is_fnv1a_of_path() {
        // 存在しないパスは canonicalize できないのでそのまま。値は FNV-1a 64 の手計算。
        assert_eq!(
            file_key(Path::new("/ppew-no-such-dir/x.xlsx")),
            "8653f6376f89e91c"
        );
    }

    #[test]
    fn parse_name_needs_sixteen_hex_digits() {
        assert_eq!(
            parse_name("a.0123456789abcdef.5.xlsx"),
            Some(("0123456789abcdef", 5))
        );
        assert_eq!(parse_name("a.0123456789abcdeg.5.xlsx"), None);
        assert_eq!(parse_name("a.0123456789abcde.5.xlsx"), None);
    }

    #[test]
    fn writable_leaves_no_probe() {
        let dir = tmp("probe");
        let f = dir.join("a.xlsx");
        assert!(writable(&f));
        assert!(
            writable(&f),
            "続けて調べても書ける（決まった名前で衝突しない）"
        );
        assert_eq!(entries(&dir), 0, "試しファイルを残さない");
        assert!(!writable(&dir.join("no-such-dir").join("a.xlsx")));
    }

    #[test]
    fn backup_name_keeps_own_extension_and_uses_caller_fallback() {
        let t = UNIX_EPOCH + Duration::from_millis(7);
        let k = "0123456789abcdef";
        let n = |p: &str| backup_name(Path::new(p), k, t, "sheets", "xlsx");
        assert_eq!(n("/d/表.xls"), format!("表.{k}.7.xls"));
        assert_eq!(n("/d/a.csv"), format!("a.{k}.7.csv"));
        assert_eq!(
            n("/d/data"),
            format!("data.{k}.7.xlsx"),
            "拡張子が無いときだけ呼び出し側の値"
        );
        assert_eq!(n("/"), format!("sheets.{k}.7.xlsx"));
        assert_eq!(
            backup_name(Path::new("/d/x"), k, t, "slides", "pptx"),
            format!("x.{k}.7.pptx")
        );
    }

    #[test]
    fn backup_same_content_replaces_the_previous_one() {
        let dir = tmp("same");
        let f = dir.join("a.csv");
        let bdir = dir.join("b");
        let t0 = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        // 大きさが同じで中身が違うもの（最後の1バイトだけ）は残す。
        let mut body = vec![7u8; 200_000];
        for (i, last) in [1u8, 1, 2, 2, 1].into_iter().enumerate() {
            *body.last_mut().unwrap() = last;
            fs::write(&f, &body).unwrap();
            let t = t0 + Duration::from_secs(i as u64);
            backup_in(&bdir, &f, t, "sheets", "csv").unwrap();
        }
        let mut times: Vec<u128> = list(&bdir).unwrap().iter().map(|x| x.2).collect();
        times.sort();
        let at = |s| millis(t0 + Duration::from_secs(s));
        assert_eq!(times, [at(1), at(3), at(4)]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn backup_keeps_exactly_keep_and_drops_one_over() {
        let dir = tmp("keep");
        let f = dir.join("a.csv");
        fs::write(&f, b"x").unwrap();
        let bdir = dir.join("b");
        let t0 = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        for i in 0..KEEP as u64 {
            fs::write(&f, [i as u8]).unwrap();
            backup_in(&bdir, &f, t0 + Duration::from_secs(i), "sheets", "xlsx").unwrap();
        }
        assert_eq!(
            list(&bdir).unwrap().len(),
            KEEP,
            "ちょうど KEEP 個は消さない"
        );
        fs::write(&f, b"new").unwrap();
        let made = backup_in(
            &bdir,
            &f,
            t0 + Duration::from_secs(KEEP as u64),
            "sheets",
            "xlsx",
        )
        .unwrap();
        let left = list(&bdir).unwrap();
        assert_eq!(left.len(), KEEP, "1つ超えたら一番古いものだけ消す");
        assert!(left.iter().all(|(_, _, t)| *t > millis(t0)));
        assert!(made.to_string_lossy().ends_with(".csv"));
    }

    #[test]
    fn prune_expired_exact_limit_and_skips_stuck() {
        let dir = tmp("prune-edge");
        let now = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let limit = millis(now) - MAX_AGE.as_millis();
        let key = "0123456789abcdef";
        let at = |t: u128| dir.join(format!("a.{key}.{t}.xlsx"));
        fs::write(at(limit), b"x").unwrap();
        fs::write(at(limit - 1), b"x").unwrap();
        fs::write(at(limit - 3), b"x").unwrap();
        // 消せないもの（フォルダ）があっても止まらず、残りを消す。
        fs::create_dir(at(limit - 2)).unwrap();
        assert_eq!(prune_expired(&dir, now).unwrap(), 2);
        assert!(at(limit).exists(), "ちょうど30日は残す");
        assert!(!at(limit - 1).exists(), "1ミリ秒でも古ければ消す");
        assert!(!at(limit - 3).exists());
        assert!(at(limit - 2).exists());
    }

    #[test]
    fn status_failed_label() {
        let want = if cfg!(target_os = "macos") {
            "保存失敗（再試行は ⌘S）"
        } else {
            "保存失敗（再試行は Ctrl+S）"
        };
        assert_eq!(Status::Failed.label(), want);
        assert_eq!(Status::NoOverwrite.label(), "上書きしません（別名で保存）");
    }

    #[cfg(unix)]
    #[test]
    fn write_refuses_dangling_symlink() {
        let dir = tmp("dangling");
        let link = dir.join("a.xlsx");
        std::os::unix::fs::symlink(dir.join("gone.xlsx"), &link).unwrap();
        let e = write_unless_changed(&link, None, |w| w.write_all(b"x")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[cfg(unix)]
    #[test]
    fn write_keeps_other_error_kind() {
        let dir = tmp("notdir");
        let file = dir.join("plain");
        fs::write(&file, b"x").unwrap();
        let e =
            write_unless_changed(&file.join("a.xlsx"), None, |w| w.write_all(b"x")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotADirectory);
    }

    #[test]
    fn external_change_same_file() {
        let d = tmp("same");
        let a = d.join("a.pptx");
        fs::write(&a, b"x").unwrap();
        assert!(same_file(&a, &a));
        fs::create_dir_all(d.join("sub")).unwrap();
        assert!(same_file(&a, &d.join("sub").join("..").join("a.pptx")));
        let b = d.join("b.pptx");
        fs::write(&b, b"x").unwrap();
        assert!(!same_file(&a, &b), "中身が同じでも別のファイル");
        assert!(!same_file(&a, &d.join("none.pptx")), "まだ無い先");
        fs::remove_file(&a).unwrap();
        assert!(!same_file(&a, &a), "消えた元の場所には控えに取る版が無い");
    }
}
