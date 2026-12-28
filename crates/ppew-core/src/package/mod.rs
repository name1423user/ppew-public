//! 上限つきのパッケージ（zip）読み込み（AC-023〜025, 028）。
//!
//! 人からもらったファイルは敵対的な入力として扱う。開くときに中央ディレクトリを検査し
//! （部品数・宣言された展開後の大きさ・展開率・部品名・重複・ヘッダの食い違いと重なり）、
//! 部品の中身は [`Package::read_part`] で読むときに宣言の大きさを超えないよう展開する。
//! 元の zip のバイト列は [`Package::raw_bytes`] で取り出せる（ooxmlsdk に `Cursor` で渡し、
//! 往復保存で元の圧縮データを再利用させるため）。

mod error;
mod path;
mod xml;

pub use error::OpenError;
pub use path::{normalize_part_name, part_key, resolve_target};
pub use xml::check_xml;

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::Arc;

use zip::ZipArchive;

/// 展開の上限。既定値は SPEC 7章・AC-023 のとおり。テストでは小さくして使う。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// 展開後の合計の上限（バイト）。ファイル自体の大きさの上限も兼ねる。既定 2 GiB。
    pub max_total_size: u64,
    /// 1部品の展開後の上限（バイト）。既定 512 MiB。
    pub max_part_size: u64,
    /// 展開率（展開後 / 圧縮後）の上限。部品ごとと全体の両方に使う。既定 100。
    pub max_ratio: u64,
    /// これより小さい部品・全体には展開率を当てはめない（小さな XML は100倍を超えうるため）。既定 1 MiB。
    pub ratio_min_size: u64,
    /// 部品数（zip の項目数）の上限。既定 10000。
    pub max_parts: usize,
    /// XML として読む部品（[`Package::read_xml_part`]）1つの上限（バイト）。既定 64 MiB。
    /// 木にするとメモリが元の何倍にもなるため、画像などの部品より低くする。
    pub max_xml_part_size: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_total_size: 2 << 30,
            max_part_size: 512 << 20,
            max_ratio: 100,
            ratio_min_size: 1 << 20,
            max_parts: 10_000,
            max_xml_part_size: 64 << 20,
        }
    }
}

/// 元のバイト列を共有して持つ（`Arc<[u8]>` への変換で2GBを写さないため）。
#[derive(Clone)]
struct SharedBytes(Arc<Vec<u8>>);

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// 検査済みの部品1つの情報。
#[derive(Debug, Clone)]
struct PartEntry {
    name: String,
    index: usize,
    size: u64,
}

/// 検査に合格したパッケージ。部品の中身は読むときに上限つきで展開する。
#[derive(Clone)]
pub struct Package {
    archive: ZipArchive<Cursor<SharedBytes>>,
    bytes: SharedBytes,
    parts: Vec<PartEntry>,
    by_key: HashMap<String, usize>,
    limits: Limits,
    /// 部品の展開後の大きさの合計（検査済みの宣言値）。
    total: u64,
}

// mutants: equivalent — Debug の出力は動作に効かない
impl std::fmt::Debug for Package {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Package")
            .field("bytes", &self.bytes.0.len())
            .field("parts", &self.parts.len())
            .finish()
    }
}

/// ファイルを開いて検査する。ファイル自体が `max_total_size` を超えるものは読まない。
pub fn open_package(path: impl AsRef<Path>, limits: &Limits) -> Result<Package, OpenError> {
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    // ファイルの大きさだけ先に取り、読みながら伸ばして写し直さない。取れなければ読みながら伸ばす
    if let Ok(meta) = file.metadata() {
        let len = meta.len().min(limits.max_total_size.saturating_add(1));
        let _ = bytes.try_reserve_exact(usize::try_from(len).unwrap_or(0));
    }
    file.take(limits.max_total_size.saturating_add(1))
        .read_to_end(&mut bytes)?;
    open_package_bytes(bytes, limits)
}

/// バイト列から開いて検査する。
pub fn open_package_bytes(bytes: Vec<u8>, limits: &Limits) -> Result<Package, OpenError> {
    open_package_shared(Arc::new(bytes), limits)
}

/// 共有のバイト列から開いて検査する（[`open_package_bytes`] と同じ検査）。
///
/// 呼ぶ側は `Arc` の写しを持ったまま渡せるので、開けなくても元のバイト列を失わない
/// （`Package` を捨てれば `Arc::try_unwrap` で `Vec` に戻せる）。
pub fn open_package_shared(bytes: Arc<Vec<u8>>, limits: &Limits) -> Result<Package, OpenError> {
    let file_len = bytes.len() as u64;
    if file_len > limits.max_total_size {
        return Err(OpenError::TotalTooLarge);
    }
    // zip ライブラリが中央ディレクトリを読み込む前に、宣言された項目数で止める（メモリ対策）。
    if max_declared_entries(&bytes) > limits.max_parts as u64 {
        return Err(OpenError::TooManyParts);
    }
    let bytes = SharedBytes(bytes);
    let mut archive =
        ZipArchive::new(Cursor::new(bytes.clone())).map_err(|_| OpenError::InvalidZip)?;
    // mutants: equivalent — `==` にしても手前の宣言項目数の `>` が先に止める
    if archive.len() > limits.max_parts {
        return Err(OpenError::TooManyParts);
    }
    if archive.has_duplicate_names() {
        return Err(OpenError::DuplicatePartName);
    }
    // ローカルヘッダと中央ディレクトリの食い違い・項目の重なり（重なりを使う zip 爆弾）を拒否する。
    archive
        .validate_header_consistency()
        .map_err(|_| OpenError::InvalidZip)?;

    let mut parts = Vec::with_capacity(archive.len());
    let mut by_key = HashMap::with_capacity(archive.len());
    let mut total: u64 = 0;
    for index in 0..archive.len() {
        let entry = archive
            .by_index_data(index)
            .map_err(|_| OpenError::InvalidZip)?;
        // zip ライブラリの name() は不正な UTF-8 を置き換えて通すので、生の名前を厳密に読む。
        let raw_name =
            std::str::from_utf8(entry.name_raw()).map_err(|_| OpenError::InvalidPartName)?;
        let size = entry.size();
        if entry.is_dir() && size == 0 {
            continue; // フォルダの項目は部品ではない
        }
        if entry.encrypted() {
            return Err(OpenError::InvalidZip);
        }
        if size > limits.max_part_size {
            return Err(OpenError::PartTooLarge);
        }
        if exceeds_ratio(size, entry.compressed_size(), limits) {
            return Err(OpenError::RatioTooHigh);
        }
        total = total.saturating_add(size);
        if total > limits.max_total_size {
            return Err(OpenError::TotalTooLarge);
        }
        let name = normalize_part_name(raw_name)?;
        if by_key.insert(part_key(&name), parts.len()).is_some() {
            return Err(OpenError::DuplicatePartName);
        }
        parts.push(PartEntry { name, index, size });
    }
    if exceeds_ratio(total, file_len, limits) {
        return Err(OpenError::RatioTooHigh);
    }
    Ok(Package {
        archive,
        bytes,
        parts,
        by_key,
        limits: limits.clone(),
        total,
    })
}

fn exceeds_ratio(size: u64, compressed: u64, limits: &Limits) -> bool {
    size >= limits.ratio_min_size && size > compressed.saturating_mul(limits.max_ratio)
}

impl Package {
    /// 元の zip のバイト列（ooxmlsdk に `Cursor` で渡す用）。
    pub fn raw_bytes(&self) -> &[u8] {
        self.bytes.as_ref()
    }

    /// 正規化した部品名の一覧（zip の中の順）。
    pub fn part_names(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().map(|p| p.name.as_str())
    }

    /// 部品があるか（大文字小文字を区別しない）。
    pub fn contains(&self, name: &str) -> bool {
        self.by_key.contains_key(&part_key(name))
    }

    /// 部品の展開後の大きさ（検査済みの宣言値）。
    pub fn part_size(&self, name: &str) -> Option<u64> {
        self.entry(name).map(|p| p.size)
    }

    /// 部品の中身を展開して返す。宣言の大きさを超えたら・足りなければ・CRC が合わなければ失敗する。
    pub fn read_part(&self, name: &str) -> Result<Vec<u8>, OpenError> {
        let part = self.entry(name).ok_or(OpenError::PartNotFound)?;
        let mut archive = self.archive.clone();
        let file = archive
            .by_index(part.index)
            .map_err(|_| OpenError::CorruptPart)?;
        let mut out = Vec::new();
        // 検査済みの宣言の大きさ（+1）だけ先に取り、読みながら伸ばして写し直さない（L-3）。
        // 取れなければ読みながら伸ばす（失敗にしない）
        let _ = out.try_reserve_exact(usize::try_from(part.size.saturating_add(1)).unwrap_or(0));
        // 宣言より1バイト多く読もうとして、超過を検出する（読み切ると CRC も検査される）。
        file.take(part.size.saturating_add(1))
            .read_to_end(&mut out)
            .map_err(|_| OpenError::CorruptPart)?;
        if out.len() as u64 != part.size {
            return Err(OpenError::CorruptPart);
        }
        // XML の先頭の BOM は外す。残すと、位置で書き換える保存が3バイトずれて XML が壊れる。
        // 触らない部品は zip のまま写すので、ファイルには残る。
        let key = part_key(&part.name);
        if (key.ends_with(".xml") || key.ends_with(".rels")) && out.starts_with(b"\xEF\xBB\xBF") {
            out.drain(..3);
        }
        Ok(out)
    }

    /// [`Package::read_part`] と同じ検査で、部品の中身を `Arc<[u8]>` に直接読む
    /// （画像などを `Vec` から写し直さずに共有するため）。
    pub fn read_part_shared(&self, name: &str) -> Result<Arc<[u8]>, OpenError> {
        let part = self.entry(name).ok_or(OpenError::PartNotFound)?;
        let len = usize::try_from(part.size).map_err(|_| OpenError::PartTooLarge)?;
        let mut archive = self.archive.clone();
        let mut file = archive
            .by_index(part.index)
            .map_err(|_| OpenError::CorruptPart)?;
        // 宣言の大きさ（検査済み）だけ確保して、そこへ直接読む
        let mut out: Arc<[u8]> = std::iter::repeat_n(0u8, len).collect();
        let buf = Arc::get_mut(&mut out).ok_or(OpenError::CorruptPart)?;
        file.read_exact(buf).map_err(|_| OpenError::CorruptPart)?;
        // 宣言より長ければ失敗、ちょうど終わりなら読み切りで CRC が検査される
        let mut extra = [0u8; 1];
        match file.read(&mut extra) {
            Ok(0) => Ok(out),
            _ => Err(OpenError::CorruptPart),
        }
    }

    /// XML 部品を読み、DTD が無いことを確かめてから返す（AC-024）。
    pub fn read_xml_part(&self, name: &str) -> Result<Vec<u8>, OpenError> {
        let part = self.entry(name).ok_or(OpenError::PartNotFound)?;
        if part.size > self.limits.max_xml_part_size {
            return Err(OpenError::PartTooLarge);
        }
        let data = self.read_part(name)?;
        check_xml(&data)?;
        Ok(data)
    }

    /// このパッケージの中に埋め込まれたパッケージ（グラフの中の Excel など）を開くときの上限。
    /// 合計は外側の残り（外側の合計の上限 − 外側の展開後の合計）と1部品の上限の小さい方にする。
    pub fn nested_limits(&self) -> Limits {
        let rest = self.limits.max_total_size.saturating_sub(self.total);
        let max_total_size = rest.min(self.limits.max_part_size);
        Limits {
            max_total_size,
            max_part_size: self.limits.max_part_size.min(max_total_size),
            max_xml_part_size: self.limits.max_xml_part_size.min(max_total_size),
            ..self.limits.clone()
        }
    }

    fn entry(&self, name: &str) -> Option<&PartEntry> {
        self.by_key
            .get(&part_key(name))
            .and_then(|&i| self.parts.get(i))
    }
}

/// 末尾の終端レコード（EOCD）の候補がすべて宣言する項目数のうち最大のもの。
/// zip64 になりうる候補（zip ライブラリの `may_be_zip64` と同じ条件）があるときは、
/// 中央ディレクトリの見出しの署名の数を上限として数える。
fn max_declared_entries(bytes: &[u8]) -> u64 {
    const EOCD: &[u8] = b"PK\x05\x06";
    const CDFH: &[u8] = b"PK\x01\x02";
    // zip ライブラリと同じく、末尾 22 + 4 + 64KiB の範囲で終端レコードを探す。
    let start = bytes.len().saturating_sub(22 + 4 + (1 << 16));
    let tail = bytes.get(start..).unwrap_or_default();
    let u16_at = |i: usize| {
        tail.get(i..i + 2)
            .and_then(|b| <[u8; 2]>::try_from(b).ok())
            .map_or(0, u16::from_le_bytes)
    };
    let u32_at = |i: usize| {
        tail.get(i..i + 4)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map_or(0, u32::from_le_bytes)
    };
    let mut max = 0u64;
    for (i, w) in tail.windows(4).enumerate() {
        if w != EOCD {
            continue;
        }
        let (on_disk, total) = (u16_at(i + 8), u16_at(i + 10));
        if on_disk == u16::MAX
            || total == u16::MAX
            || u32_at(i + 12) == u32::MAX
            || u32_at(i + 16) == u32::MAX
        {
            return bytes.windows(4).filter(|w| *w == CDFH).count() as u64;
        }
        max = max.max(u64::from(on_disk.max(total)));
    }
    max
}

#[cfg(test)]
mod tests;
