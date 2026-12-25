//! 追加の同梱フォント（D-194）。zip で埋め込み、初めて使う時だけキャッシュへ展開して、
//! 以後はファイルをメモリマップで読む（使う分だけメモリに載る）。展開した分は4アプリで共有する。

use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use zip::ZipArchive;

static ARCHIVE: &[u8] = include_bytes!("../../../../assets/fonts/extra.zip");

/// (ファミリー名, zip の中のファイル名の先頭)。
const FAMILIES: [(&str, &str); 4] = [
    ("BIZ UDPGothic", "BIZUDPGothic-"),
    ("Zen Maru Gothic", "ZenMaruGothic-"),
    ("Carlito", "Carlito-"),
    ("Caladea", "Caladea-"),
];

/// 追加の同梱フォントなら、正しい書き方のファミリー名。
pub fn canonical(name: &str) -> Option<&'static str> {
    FAMILIES
        .iter()
        .find(|(f, _)| f.eq_ignore_ascii_case(name))
        .map(|(f, _)| *f)
}

fn cache_dir() -> Option<PathBuf> {
    let var = |n| std::env::var_os(n).map(PathBuf::from);
    let base = if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Caches")
    } else if cfg!(windows) {
        var("LOCALAPPDATA")?
    } else {
        var("XDG_CACHE_HOME").or_else(|| Some(var("HOME")?.join(".cache")))?
    };
    Some(base.join("ppew/fonts-v1"))
}

/// `prefix` で始まるファイルを `dir` へ展開して場所を返す。大きさが同じ物があればそのまま使う。
/// 書けないときは `None`（呼んだ側は代わりのフォントを使う）。
fn extract(dir: &Path, prefix: &str) -> Option<Vec<PathBuf>> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _one_at_a_time = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    fs::create_dir_all(dir).ok()?;
    let mut zip = ZipArchive::new(Cursor::new(ARCHIVE)).ok()?;
    let names: Vec<String> = zip
        .file_names()
        .filter_map(Result::ok)
        .filter(|n| n.starts_with(prefix))
        .map(|n| n.to_string())
        .collect();
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        let mut entry = zip.by_name(&name).ok()?;
        let path = dir.join(&name);
        if fs::metadata(&path).map(|m| m.len()).ok() != Some(entry.size()) {
            let mut data = Vec::new();
            entry.read_to_end(&mut data).ok()?;
            // 別のアプリが同時に展開しても、読む側は完成したファイルしか見ない。
            let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
            fs::write(&tmp, &data).ok()?;
            fs::rename(&tmp, &path).ok()?;
        }
        out.push(path);
    }
    out.sort();
    (!out.is_empty()).then_some(out)
}

/// `name` のフォントを `collection` で使えるようにする。既にある（端末にある）ときは何もしない。
pub fn register(collection: &mut Collection, name: &str) -> bool {
    if collection.family_id(name).is_some() {
        return true;
    }
    let Some((_, prefix)) = FAMILIES.iter().find(|(f, _)| f.eq_ignore_ascii_case(name)) else {
        return false;
    };
    let Some(paths) = cache_dir().and_then(|d| extract(&d, prefix)) else {
        return false;
    };
    collection.load_fonts_from_paths(paths);
    collection.family_id(name).is_some()
}

/// `name` の全部の書体の中身（メモリマップ）。GPUI へ直接足すとき用。追加の同梱でなければ空。
pub fn blobs(name: &str) -> Vec<Blob<u8>> {
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: false,
    });
    if !register(&mut collection, name) {
        return Vec::new();
    }
    let mut cache = SourceCache::default();
    let Some(family) = collection
        .family_id(name)
        .and_then(|id| collection.family(id))
    else {
        return Vec::new();
    };
    family
        .fonts()
        .iter()
        .filter_map(|f| f.load(Some(&mut cache)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_family_extracts_and_registers() {
        for (name, _) in FAMILIES {
            let faces = blobs(name).len();
            assert!(faces >= 2, "{name}: {faces}");
        }
        assert!(blobs("Arial").is_empty());
    }

    #[test]
    fn broken_cache_file_is_written_again() {
        let dir = std::env::temp_dir().join(format!("ppew-fonts-test-{}", std::process::id()));
        let first = extract(&dir, "Caladea-").unwrap();
        let size = fs::metadata(&first[0]).unwrap().len();
        fs::write(&first[0], b"broken").unwrap();
        extract(&dir, "Caladea-").unwrap();
        assert_eq!(fs::metadata(&first[0]).unwrap().len(), size);
        fs::remove_dir_all(dir).unwrap();
    }
}
