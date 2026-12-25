//! 控えの専用形式（D-197）。版どうしで同じ部分（写真など）を1つだけ持つ。
//!
//! 一番新しい控えは手を付けない写しのまま（最後の保険）。それより古い 1 MiB 以上の控えは、中身で区切った
//! 塊に分けて `chunks/<塊の SHA-256>` に置き、控えのファイルは塊の一覧に差し替える。読む前に [`unpack`]
//! で元のバイト列に戻す（前の形の控えはそのままなので何もしない）。

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

const MAGIC: &[u8] = b"PPEWBK1\n";
/// これより小さい控えは分けない（減る場所が小さい）。
const MIN_PACK: u64 = 1 << 20;
const MIN_CHUNK: usize = 64 << 10;
const MAX_CHUNK: usize = 1 << 20;
/// 区切りを見る上位ビット数（塊は平均でおよそ 64 + 256 KiB）。
const CUT_BITS: u32 = 18;
/// 使われていない塊でも、これより新しいものは消さない（別の控えが一覧を書いている途中かもしれない）。
const GRACE: Duration = Duration::from_secs(60 * 60);

/// 区切りの判定に使う乱数の表（splitmix64）。
const GEAR: [u64; 256] = {
    let mut t = [0u64; 256];
    let mut i = 0;
    while i < 256 {
        let mut z = (i as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        t[i] = z ^ (z >> 31);
        i += 1;
    }
    t
};

/// 次の塊の長さ。区切りは直前の中身だけで決まるので、途中に足し引きがあっても後ろの塊は変わらない。
fn cut(buf: &[u8]) -> usize {
    let end = buf.len().min(MAX_CHUNK);
    let mut h = 0u64;
    for (i, &b) in buf.iter().enumerate().take(end).skip(MIN_CHUNK) {
        h = (h << 1).wrapping_add(GEAR[b as usize]);
        if h >> (64 - CUT_BITS) == 0 {
            return i + 1;
        }
    }
    end
}

fn hex(h: Sha256) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex(h)
}

fn broken() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "控えが壊れています")
}

fn is_packed(path: &Path) -> io::Result<bool> {
    let mut head = Vec::new();
    File::open(path)?
        .take(MAGIC.len() as u64)
        .read_to_end(&mut head)?;
    Ok(head == MAGIC)
}

/// `dest` と同じフォルダの一時ファイルに `fill` で書き、ディスクに書き切ってから差し替える。
fn replace(dest: &Path, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = dest.file_name().unwrap_or_default().to_string_lossy();
    let partial = dest.with_file_name(format!(
        ".{name}.{}.{}.partial",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let done = File::create(&partial)
        .and_then(|mut f| {
            fill(&mut f)?;
            f.sync_all()
        })
        .and_then(|()| fs::rename(&partial, dest));
    if done.is_err() {
        let _ = fs::remove_file(&partial);
    }
    done
}

/// 塊を置いて名前（SHA-256）を返す。同じ中身が既にあれば、片付けの対象にならないよう時刻だけ新しくする。
fn store(chunks: &Path, data: &[u8]) -> io::Result<String> {
    let name = digest(data);
    let path = chunks.join(&name);
    if fs::read(&path).is_ok_and(|old| old == data) {
        File::options()
            .write(true)
            .open(&path)?
            .set_modified(SystemTime::now())?;
    } else {
        replace(&path, |f| f.write_all(data))?;
    }
    Ok(name)
}

/// 控え `path` を塊の一覧に差し替える。小さいもの・差し替え済みのものは何もしない。
/// 途中で失敗したら `path` は元のまま。
pub(crate) fn pack(path: &Path) -> io::Result<()> {
    if fs::metadata(path)?.len() < MIN_PACK || is_packed(path)? {
        return Ok(());
    }
    let chunks = path.with_file_name("chunks");
    fs::create_dir_all(&chunks)?;
    let mut src = File::open(path)?;
    let mut buf = Vec::with_capacity(MAX_CHUNK);
    let (mut whole, mut len, mut list) = (Sha256::new(), 0u64, String::new());
    loop {
        (&mut src)
            .take((MAX_CHUNK - buf.len()) as u64)
            .read_to_end(&mut buf)?;
        if buf.is_empty() {
            break;
        }
        let n = cut(&buf);
        whole.update(&buf[..n]);
        len += n as u64;
        list += &format!("{} {n}\n", store(&chunks, &buf[..n])?);
        buf.drain(..n);
    }
    let head = format!("{} {len}\n", hex(whole));
    replace(path, |f| {
        f.write_all(MAGIC)?;
        f.write_all(head.as_bytes())?;
        f.write_all(list.as_bytes())
    })
}

/// 一覧の（SHA-256, 長さ）。1行目は全体。名前は16進64文字だけ受ける（フォルダの外を指させない）。
fn entries(path: &Path) -> io::Result<Vec<(String, u64)>> {
    let text = fs::read(path)?;
    let text = text.strip_prefix(MAGIC).ok_or_else(broken)?;
    let text = std::str::from_utf8(text).map_err(|_| broken())?;
    let all = text
        .lines()
        .map(|l| {
            let (name, len) = l.split_once(' ')?;
            let ok = name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit());
            Some((name.to_string(), len.parse().ok().filter(|_| ok)?))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(broken)?;
    if all.is_empty() {
        return Err(broken());
    }
    Ok(all)
}

/// 控えを読む前に呼ぶ。塊の一覧なら元のバイト列に戻す（塊と全体の SHA-256 を確かめる）。
/// そのままの控えは何もしない。壊れていたら誤りを返し、一覧は残す。
pub fn unpack(path: &Path) -> io::Result<()> {
    if !is_packed(path)? {
        return Ok(());
    }
    let all = entries(path)?;
    let chunks: PathBuf = path.with_file_name("chunks");
    replace(path, |f| {
        let (mut whole, mut len) = (Sha256::new(), 0u64);
        for (name, n) in &all[1..] {
            let data = fs::read(chunks.join(name))?;
            if data.len() as u64 != *n || digest(&data) != *name {
                return Err(broken());
            }
            whole.update(&data);
            len += n;
            f.write_all(&data)?;
        }
        if (hex(whole), len) != all[0] {
            return Err(broken());
        }
        Ok(())
    })
}

/// どの控えも使っていない塊を消す。一覧が1つでも読めなければ何も消さない。
pub(crate) fn sweep(backups: &[PathBuf], dir: &Path, now: SystemTime) -> io::Result<()> {
    let chunks = dir.join("chunks");
    if !chunks.exists() {
        return Ok(());
    }
    let mut used = HashSet::new();
    for path in backups {
        if is_packed(path)? {
            used.extend(entries(path)?.into_iter().skip(1).map(|(name, _)| name));
        }
    }
    for e in fs::read_dir(chunks)? {
        let e = e?;
        let old = e
            .metadata()?
            .modified()?
            .checked_add(GRACE)
            .is_some_and(|t| t < now);
        if old && !e.file_name().to_str().is_some_and(|n| used.contains(n)) {
            fs::remove_file(e.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{backup_in, millis, prune_expired, versions_of};
    use std::time::UNIX_EPOCH;

    fn noise(len: usize) -> Vec<u8> {
        let mut x = 1u64;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }

    /// 3MB の控えを3版作る（途中に足す・先頭を変える）。(控えのフォルダ, 元のファイル, 各版の中身)。
    fn three(name: &str) -> (PathBuf, PathBuf, Vec<Vec<u8>>) {
        let dir = std::env::temp_dir().join(format!("ppew-ui-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.pptx");
        let a = noise(3 << 20);
        let mut b = a.clone();
        b.splice(1_000_000..1_000_000, *b"inserted text");
        let mut c = b.clone();
        c[10] ^= 1;
        let all = vec![a, b, c];
        let bdir = dir.join("b");
        for (i, v) in all.iter().enumerate() {
            fs::write(&file, v).unwrap();
            let t = UNIX_EPOCH + Duration::from_secs(1_800_000_000 + i as u64);
            backup_in(&bdir, &file, t, "slides", "pptx").unwrap();
        }
        (bdir, file, all)
    }

    fn stored(bdir: &Path) -> u64 {
        fs::read_dir(bdir.join("chunks"))
            .unwrap()
            .map(|e| e.unwrap().metadata().unwrap().len())
            .sum()
    }

    #[test]
    fn older_versions_share_chunks_and_come_back_exactly() {
        let (bdir, file, all) = three("share");
        let v = versions_of(&bdir, &file).unwrap();
        assert_eq!(
            fs::read(&v[2].0).unwrap(),
            all[2],
            "一番新しい控えは写しのまま"
        );
        assert!(is_packed(&v[0].0).unwrap() && is_packed(&v[1].0).unwrap());
        assert!(stored(&bdir) < 5 << 20, "2版で {} バイト", stored(&bdir));
        for (i, (path, _)) in v.iter().enumerate() {
            unpack(path).unwrap();
            assert_eq!(fs::read(path).unwrap(), all[i]);
        }
        let _ = fs::remove_dir_all(bdir.parent().unwrap());
    }

    #[test]
    fn pruning_keeps_chunks_other_versions_use() {
        let (bdir, file, all) = three("prune");
        let v = versions_of(&bdir, &file).unwrap();
        let before = stored(&bdir);
        // 一番古い版だけ期限切れにする。塊は作ったばかりなので、時計を2時間進めて片付ける。
        fs::remove_file(&v[0].0).unwrap();
        let t = UNIX_EPOCH + Duration::from_millis(millis(SystemTime::now()) as u64);
        let paths = [v[1].0.clone(), v[2].0.clone()];
        sweep(&paths, &bdir, t + GRACE * 2).unwrap();
        assert!(stored(&bdir) < before, "使わなくなった塊は消える");
        unpack(&v[1].0).unwrap();
        assert_eq!(fs::read(&v[1].0).unwrap(), all[1]);
        // 全部期限切れなら塊も残らない。
        assert_eq!(
            prune_expired(&bdir, t + Duration::from_secs(400 * 86400)).unwrap(),
            2
        );
        assert_eq!(stored(&bdir), 0);
        let _ = fs::remove_dir_all(bdir.parent().unwrap());
    }

    #[test]
    fn broken_chunk_is_an_error_and_the_list_stays() {
        let (bdir, file, _) = three("broken");
        let v = versions_of(&bdir, &file).unwrap();
        let list = fs::read(&v[0].0).unwrap();
        let (name, _) = &entries(&v[0].0).unwrap()[1];
        let chunk = bdir.join("chunks").join(name);
        let mut data = fs::read(&chunk).unwrap();
        data[0] ^= 1;
        fs::write(&chunk, data).unwrap();
        assert!(unpack(&v[0].0).is_err());
        assert_eq!(fs::read(&v[0].0).unwrap(), list);
        assert!(fs::read_dir(&bdir).unwrap().all(|e| {
            !e.unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".partial")
        }));
        let _ = fs::remove_dir_all(bdir.parent().unwrap());
    }
}
