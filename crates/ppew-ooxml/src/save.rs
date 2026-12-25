//! 保存（M1-T05 何も変えない往復保存 / M1-T06 変えた部品だけ書き直す保存。D-008）。
//!
//! 変えた部品だけ新しい中身で書き、他の zip 項目は元の圧縮データのまま写す
//! （`ZipWriter::raw_copy_file`）。何も変えなければ全部品がバイト単位で同じになる。
//! `[Content_Types].xml` と `*.rels` も、変えない限り元のまま。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, BufWriter, Cursor, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use ppew_core::package::{Package, normalize_part_name, part_key};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::SaveError;
use crate::raw::{Doc, El, Kid};
use crate::save_pml::unescape;

/// 書き直す部品（正規化した部品名 → 新しい中身）。部品名は `/ppt/slides/slide1.xml` の形。
pub type PartChanges = BTreeMap<String, Vec<u8>>;

/// 新しく足す部品のうち、資料モデルと中身を共有するもの（画像。写さずに書く。L-3）。
pub(crate) type SharedParts = BTreeMap<String, Arc<[u8]>>;

/// 検査済みのパッケージを何も変えずに `path` へ保存する。
///
/// 一時ファイルに書き切ってから差し替える。失敗したら `path` の元の中身は残る。
pub fn save_unchanged(pkg: &Package, path: impl AsRef<Path>) -> Result<(), SaveError> {
    save_with_changes(pkg, &PartChanges::new(), path)
}

/// 何も変えずに保存した結果をバイト列で返す（テストと、保存前の検査用）。
pub fn save_unchanged_to_vec(pkg: &Package) -> Result<Vec<u8>, SaveError> {
    save_with_changes_to_vec(pkg, &PartChanges::new())
}

/// `changes` の部品だけ書き直して `path` へ保存する。一時ファイルに書いてから差し替える。
pub fn save_with_changes(
    pkg: &Package,
    changes: &PartChanges,
    path: impl AsRef<Path>,
) -> Result<(), SaveError> {
    write_atomically(
        path.as_ref(),
        |f| write_zip(pkg, changes, &SharedParts::new(), &HashSet::new(), false, f).map(drop),
        |_| Ok(()),
    )
}

/// `changes` の部品だけ書き直した zip をバイト列で返す。
///
/// パッケージに無い部品を `changes` に入れると `SaveError::UnknownPart`（部品の追加は M4 で扱う）。
pub fn save_with_changes_to_vec(
    pkg: &Package,
    changes: &PartChanges,
) -> Result<Vec<u8>, SaveError> {
    Ok(write_zip(
        pkg,
        changes,
        &SharedParts::new(),
        &HashSet::new(),
        false,
        out_buf(pkg),
    )?
    .into_inner())
}

/// 部品の書き直しに加えて、部品の追加・削除もできる保存（D-058）。結果の zip をバイト列で返す。
///
/// - `changes`: 書き直す部品と、新しく足す部品（パッケージに無い名前）。部品名は `/xl/charts/chart1.xml` の形。
/// - `removed`: 消す部品の名前（同じ形）。
///
/// `[Content_Types].xml` の扱い:
/// - **足す部品の内容の種類は呼ぶ側が書く。** 足した部品の `Override`（か拡張子の `Default`）を入れた
///   `/[Content_Types].xml` を `changes` に入れる。足した部品のどれかに `Override` も `Default` も無ければ
///   `SaveError::Unsupported` で断る（Excel・PowerPoint が修復を出すため）。
/// - **消す部品の `Override` はこの関数が外す。** `changes` の `/[Content_Types].xml`（無ければ元のもの）
///   から外す。外すものが無ければ `[Content_Types].xml` は元のバイト列のまま。
///
/// 部品名は正規化して書く（`\` は区切りとして扱う）。断るもの（`SaveError::Unsupported`）: 正規化できない
/// 部品名（`..`・`/` で始まらない・`%2F` など）、大文字小文字だけ違う
/// 名前の重複、`/[Content_Types].xml`・`/_rels/.rels` の削除、`changes` にもある部品の削除。
/// パッケージに無い部品の削除は `SaveError::UnknownPart`（呼ぶ側の取り違えを黙って通さない）。
///
/// 関係（`*.rels`）の掃除は呼ぶ側の仕事: 消す部品を指す関係（drawing → chart など）は書き直した rels を
/// `changes` に入れ、消す部品自身の rels（`_rels/<名前>.rels`）も消すなら `removed` に入れる。
pub fn save_with_parts_to_vec(
    pkg: &Package,
    changes: &PartChanges,
    removed: &[String],
) -> Result<Vec<u8>, SaveError> {
    const CT: &str = "/[content_types].xml";
    let mut changes_by_key = BTreeMap::new();
    for (name, data) in changes {
        let name = checked_name(name)?;
        if changes_by_key
            .insert(part_key(&name), (name, data))
            .is_some()
        {
            return Err(SaveError::Unsupported("同じ部品が二度書かれています"));
        }
    }
    let mut gone = HashSet::new();
    for name in removed {
        let key = part_key(&checked_name(name)?);
        if key == CT || key == "/_rels/.rels" {
            return Err(SaveError::Unsupported(
                "パッケージの目次と関係の部品は消せません",
            ));
        }
        if changes_by_key.contains_key(&key) {
            return Err(SaveError::Unsupported("書き直す部品は消せません"));
        }
        if !pkg.contains(&key) {
            return Err(SaveError::UnknownPart);
        }
        gone.insert(key);
    }

    let ct_bytes = match changes_by_key.get(CT) {
        Some((_, data)) => (*data).clone(),
        None => pkg
            .read_xml_part("/[Content_Types].xml")
            .map_err(|_| SaveError::Broken)?,
    };
    let mut ct = Doc::parse(&ct_bytes)?;
    let override_key = |e: &El| {
        (e.local() == "Override")
            .then(|| e.attr("PartName").map(|n| part_key(&unescape(n))))
            .flatten()
    };
    let before = ct.root.kids.len();
    ct.root
        .kids
        .retain(|k| !matches!(k, Kid::El(e) if override_key(e).is_some_and(|n| gone.contains(&n))));
    let ct_changed = ct.root.kids.len() != before;

    for (key, (name, _)) in &changes_by_key {
        if pkg.contains(key) {
            continue;
        }
        let ext = name
            .rsplit_once('.')
            .map(|(_, e)| e)
            .filter(|e| !e.contains('/'));
        let typed = ct.root.els().any(|e| {
            override_key(e).as_ref() == Some(key)
                || (e.local() == "Default"
                    && e.attr("Extension")
                        .zip(ext)
                        .is_some_and(|(x, ext)| unescape(x).eq_ignore_ascii_case(ext)))
        });
        if !typed {
            return Err(SaveError::Unsupported(
                "足した部品の内容の種類が [Content_Types].xml にありません",
            ));
        }
    }

    let mut out: PartChanges = changes_by_key
        .into_values()
        .map(|(n, d)| (n, d.clone()))
        .collect();
    if ct_changed {
        out.insert("/[Content_Types].xml".to_owned(), ct.to_bytes());
    }
    Ok(write_zip(pkg, &out, &SharedParts::new(), &gone, true, out_buf(pkg))?.into_inner())
}

/// 保存結果をためる先。元の大きさに少し余りを足して先に取る（倍々に伸ばすと出力の約2倍を持つため）。
pub(crate) fn out_buf(pkg: &Package) -> Cursor<Vec<u8>> {
    let len = pkg.raw_bytes().len();
    Cursor::new(Vec::with_capacity(len + len / 16 + (64 << 10)))
}

/// 書く項目の圧縮の指定。圧縮済みの形式（写真・動画・音）は無圧縮で入れる（縮まないのに時間がかかる。
/// 46MB の PNG で約1.2秒 → 0.04秒）。中身は変わらない。
/// ほかは強さ 4（既定の 6 に比べて時間が半分以下、シートの XML で大きさ +1%）。
pub(crate) fn entry_options(name: &str, len: usize) -> SimpleFileOptions {
    const PACKED: [&str; 10] = [
        "png", "jpg", "jpeg", "gif", "webp", "mp4", "m4v", "mov", "m4a", "mp3",
    ];
    let packed = name
        .rsplit_once('.')
        .is_some_and(|(_, e)| PACKED.iter().any(|p| e.eq_ignore_ascii_case(p)));
    SimpleFileOptions::default()
        .compression_method(if packed {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        })
        .compression_level((!packed).then_some(4))
        .large_file(len as u64 >= u32::MAX as u64)
}

/// 呼ぶ側の部品名（`/` 始まり）を検査して正規化する。zip にパッケージの外を指す名前を書かないため。
fn checked_name(name: &str) -> Result<String, SaveError> {
    name.strip_prefix('/')
        .and_then(|n| normalize_part_name(n).ok())
        .ok_or(SaveError::Unsupported("部品名が正しくありません"))
}

/// zip を書く。`removed`（`part_key` の集合）の部品は写さない。`allow_new` なら、パッケージに無い
/// `changes`・`shared` の部品を新しい項目として末尾に足す（偽なら `SaveError::UnknownPart`）。
/// 全体をメモリに溜めず `out` へ直接書く。
pub(crate) fn write_zip<W: Write + Seek>(
    pkg: &Package,
    changes: &PartChanges,
    shared: &SharedParts,
    removed: &HashSet<String>,
    allow_new: bool,
    out: W,
) -> Result<W, SaveError> {
    let mut pending: HashMap<String, (&String, &[u8])> = changes
        .iter()
        .map(|(k, v)| (k, v.as_slice()))
        .chain(shared.iter().map(|(k, v)| (k, &v[..])))
        .map(|(k, v)| (part_key(k), (k, v)))
        .collect();
    let mut src = ZipArchive::new(Cursor::new(pkg.raw_bytes()))?;
    let mut out = ZipWriter::new(out);
    for index in 0..src.len() {
        let file = src.by_index_raw(index)?;
        // 名前は Package が検査済み。フォルダの項目などは正規化できなくてもそのまま写す。
        let key = std::str::from_utf8(file.name_raw())
            .ok()
            .and_then(|n| normalize_part_name(n).ok())
            .map(|n| part_key(&n));
        if key.as_ref().is_some_and(|k| removed.contains(k)) {
            continue;
        }
        match key.and_then(|k| pending.remove(&k)) {
            Some((_, data)) => {
                let name = String::from_utf8_lossy(file.name_raw()).into_owned();
                drop(file);
                let opts = entry_options(&name, data.len());
                out.start_file(name, opts)?;
                out.write_all(data)?;
            }
            None => out.raw_copy_file(file)?,
        }
    }
    if !pending.is_empty() && !allow_new {
        return Err(SaveError::UnknownPart);
    }
    let mut rest: Vec<_> = pending.into_values().collect();
    rest.sort();
    for (name, data) in rest {
        out.start_file(
            name.trim_start_matches('/'),
            entry_options(name, data.len()),
        )?;
        out.write_all(data)?;
    }
    Ok(out.finish()?)
}

/// 同じフォルダの一時ファイルに `write` で書き、ディスクに書き切ってから `path` と差し替える。
///
/// - `path` がシンボリックリンクなら指す先に保存する（リンクは残す）。フォルダ・特殊ファイルは断る。
/// - 一時ファイルは推測しにくい名前で新しく作る（既存のファイル・リンクを開かない。Unix は 0600）。
/// - 元のファイルの権限を一時ファイルに写してから差し替える。
/// - `before_replace` は書き切った一時ファイルのパスを受け取り、差し替えの直前に呼ばれる。
///   `Err` を返すと差し替えずに一時ファイルを消し、その `Err` を返す。
pub(crate) fn write_atomically(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<&mut File>) -> Result<(), SaveError>,
    before_replace: impl FnOnce(&Path) -> Result<(), SaveError>,
) -> Result<(), SaveError> {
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
        Err(e) => return Err(e.into()),
    };
    let (tmp, mut file) = create_temp(&target)?;
    let result = (|| {
        // zip は小さな書き込みが多いのでためて書く。flush の失敗は差し替えの前に必ず返す
        let mut buf = BufWriter::with_capacity(1 << 20, &mut file);
        write(&mut buf)?;
        buf.flush()?;
        drop(buf);
        if let Some(perms) = perms {
            file.set_permissions(perms)?;
        }
        file.sync_all()?;
        drop(file);
        before_replace(&tmp)?;
        fs::rename(&tmp, &target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
        return result;
    }
    sync_parent(&target);
    Ok(())
}

fn not_a_file() -> SaveError {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "保存先が普通のファイルではありません",
    )
    .into()
}

/// 差し替え（rename）をディスクに残すため親フォルダを fsync する。
/// 差し替えは済んでいるので失敗は無視する（fsync できないファイルシステムがある）。
#[cfg(unix)]
// mutants: untested — 親フォルダの fsync は電源断のあとにしか効かず、テストで観測できない
fn sync_parent(target: &Path) {
    if let Some(dir) = target.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = File::open(dir).and_then(|d| d.sync_all());
    } else {
        let _ = File::open(".").and_then(|d| d.sync_all());
    }
}

#[cfg(not(unix))]
fn sync_parent(_target: &Path) {}

/// `target` と同じフォルダに、まだ無い名前の一時ファイルを新しく作る。
fn create_temp(target: &Path) -> Result<(PathBuf, File), SaveError> {
    create_temp_with(target, temp_path)
}

/// `name` が返す名前でファイルを新しく作る。名前が使われていれば16回まで別の名前で試す
/// （名前を差し替えられるのはテストで重なりを起こすため）。
fn create_temp_with(
    target: &Path,
    mut name: impl FnMut(&Path) -> PathBuf,
) -> Result<(PathBuf, File), SaveError> {
    let mut last = None;
    for _ in 0..16 {
        let tmp = name(target);
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        match opts.open(&tmp) {
            Ok(f) => return Ok((tmp, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e.into()),
        }
    }
    Err(last
        .unwrap_or_else(|| io::Error::from(io::ErrorKind::AlreadyExists))
        .into())
}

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
    if let Ok(t) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        h.write_u128(t.as_nanos());
    }
    path.with_file_name(format!(".{name}.ppew-{:016x}.tmp", h.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ppew-save-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap(); // allow-compliance
        dir
    }

    fn io_kind<T>(r: Result<T, SaveError>) -> Option<io::ErrorKind> {
        match r {
            Err(SaveError::Io(e)) => Some(e.kind()),
            _ => None,
        }
    }

    /// 名前が使われているときだけ別の名前で試し、他の失敗はすぐ返す（16回で諦める）。
    #[test]
    fn create_temp_retries_only_taken_names() {
        let dir = temp_dir("create_temp");
        let taken = dir.join("taken");
        fs::write(&taken, b"x").unwrap(); // allow-compliance
        let target = dir.join("a.pptx");
        let mut calls = 0;
        let (tmp, _f) = create_temp_with(&target, |_| {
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
        let mut calls = 0;
        let r = create_temp_with(&target, |_| {
            calls += 1;
            dir.join("missing").join("x")
        });
        assert_eq!((io_kind(r), calls), (Some(io::ErrorKind::NotFound), 1));
        let mut calls = 0;
        let r = create_temp_with(&target, |_| {
            calls += 1;
            taken.clone()
        });
        assert_eq!(
            (io_kind(r), calls),
            (Some(io::ErrorKind::AlreadyExists), 16)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn entry_options_stores_only_packed_media() {
        let method = |name: &str| {
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            zip.start_file(name, entry_options(name, 4)).unwrap(); // allow-compliance
            zip.write_all(b"data").unwrap(); // allow-compliance
            let mut a = ZipArchive::new(zip.finish().unwrap()).unwrap(); // allow-compliance
            a.by_index_raw(0).unwrap().compression() // allow-compliance
        };
        for name in ["ppt/media/image1.PNG", "ppt/media/image2.jpeg", "a.mp4"] {
            assert_eq!(method(name), CompressionMethod::Stored, "{name}");
        }
        for name in ["ppt/slides/slide1.xml", "ppt/media/image3.emf", "png"] {
            assert_eq!(method(name), CompressionMethod::Deflated, "{name}");
        }
    }

    /// 指す先の無いリンクは「普通のファイルではない」、他の開けない理由はそのまま返す。
    #[cfg(unix)]
    #[test]
    fn write_atomically_reports_why_it_cannot_open() {
        let dir = temp_dir("atomic_kinds");
        let link = dir.join("link.pptx");
        std::os::unix::fs::symlink(dir.join("missing.pptx"), &link).unwrap(); // allow-compliance
        let save = |p: &Path| write_atomically(p, |_| Ok(()), |_| Ok(()));
        assert_eq!(io_kind(save(&link)), Some(io::ErrorKind::InvalidInput));
        let plain = dir.join("plain");
        fs::write(&plain, b"x").unwrap(); // allow-compliance
        let kind = io_kind(save(&plain.join("a.pptx")));
        assert!(
            kind.is_some_and(|k| k != io::ErrorKind::InvalidInput && k != io::ErrorKind::NotFound),
            "{kind:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
