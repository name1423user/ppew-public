//! 開く前の下見。展開量・展開率・画素数・入れ子・個数を数える。

use std::collections::{HashMap, HashSet};

use hayro_syntax::content::TypedIter;
use hayro_syntax::content::ops::TypedInstruction;
use hayro_syntax::object::{
    Array as HArray, Dict as HDict, MaybeRef, Name as HName, ObjRef, Object as HObject,
    ObjectIdentifier, Stream as HStream,
};
use hayro_syntax::reader::{Reader, ReaderContext, ReaderExt};
use lopdf::{DecompressError, Dictionary, Document, Object, ObjectId, Stream, dictionary};

use super::{Limit, Limits, OpenError};

/// 1段のフィルタ。名前の対応は hayro-syntax の `Filter::from_name` に合わせる。
#[derive(Debug, Clone, Copy)]
enum Filter {
    Flate,
    Lzw {
        early_change: bool,
    },
    Ascii85,
    AsciiHex,
    RunLength,
    Ccitt,
    /// DCT。展開しないで手前で止める。
    Image,
    /// 展開しないが、中のページ・領域の画素数を見る。
    Jbig2,
    /// 展開しないが、中の見出しの画素数を見る。
    Jpx,
    Crypt,
}

/// 1段ぶんの `/DecodeParms` のうち、数えるのに使う値。
struct Parms {
    early_change: bool,
    predictor: u64,
    columns: u64,
    rows: u64,
}

impl Parms {
    fn new(get: impl Fn(&[u8]) -> Option<u64>) -> Self {
        Self {
            early_change: get(b"EarlyChange") != Some(0),
            predictor: get(b"Predictor").unwrap_or(1),
            columns: get(b"Columns").unwrap_or(1728),
            rows: get(b"Rows").unwrap_or(0),
        }
    }
}

/// 展開する段の並びと、CCITT の（列数, 行数）。
#[derive(Default)]
struct Chain {
    filters: Vec<Filter>,
    ccitt: Option<(u64, u64)>,
}

/// 数え方を再現できない並び（途中の画像・途中の予測器）は開かない。
fn chain(stages: Vec<(Filter, Parms)>) -> Result<Chain, OpenError> {
    if stages.len() > Stream::MAX_FILTERS {
        return Err(OpenError::Invalid);
    }
    let mut out = Chain::default();
    let count = stages.len();
    for (i, (mut filter, parms)) in stages.into_iter().enumerate() {
        let image = matches!(
            filter,
            Filter::Image | Filter::Jbig2 | Filter::Ccitt | Filter::Jpx
        );
        if i + 1 < count && (image || parms.predictor > 1) {
            return Err(OpenError::Invalid);
        }
        match &mut filter {
            Filter::Crypt => continue,
            Filter::Lzw { early_change } => *early_change = parms.early_change,
            Filter::Ccitt => out.ccitt = Some((parms.columns, parms.rows)),
            _ => {}
        }
        out.filters.push(filter);
    }
    Ok(out)
}

/// 展開の累計を持って、ストリームを1つずつ上限つきで展開する。
struct Meter<'a> {
    limits: &'a Limits,
    total: usize,
    /// いま測っているストリーム1つの上限。
    max: usize,
}

/// ストリーム1つの上限。添付ファイルは取り出すまで展開しないので、4倍まで本文と一緒に開く。
/// 展開の累計の上限は同じ。`/First` のある物はオブジェクトストリームとして読まれるので広げない。
fn stream_max(limits: &Limits, attachment: bool) -> usize {
    limits
        .max_stream_bytes
        .saturating_mul(if attachment { 4 } else { 1 })
}

const WINDOW: usize = 32 * 1024;

impl Meter<'_> {
    fn add(&mut self, len: usize) -> Result<(), OpenError> {
        if len > self.max {
            return Err(OpenError::TooLarge(Limit::Stream));
        }
        self.total = self.total.saturating_add(len);
        if self.total > self.limits.max_total_bytes {
            return Err(OpenError::TooLarge(Limit::Total));
        }
        Ok(())
    }

    /// 画像のフィルタの手前まで展開して返す。
    fn expand(&mut self, filters: &[Filter], raw: &[u8]) -> Result<Vec<u8>, OpenError> {
        let mut data = raw.to_vec();
        if filters.is_empty() {
            self.add(data.len())?;
        }
        for (i, filter) in filters.iter().enumerate() {
            let last = i + 1 == filters.len();
            // `chain` が、画像は最後の段だけにしている。
            if matches!(
                filter,
                Filter::Image | Filter::Jbig2 | Filter::Ccitt | Filter::Jpx
            ) {
                if matches!(filter, Filter::Jpx) {
                    self.jpx(&data)?;
                }
                if matches!(filter, Filter::Jbig2) {
                    self.jbig2(&data)?;
                }
                return Ok(data);
            }
            data = match decode(*filter, data, self.max) {
                Ok(out) => out,
                Err(lopdf::Error::Decompress(DecompressError::MemoryLimitExceeded { .. })) => {
                    return Err(OpenError::TooLarge(Limit::Stream));
                }
                // 失敗するのは ASCII85・Hex だけで、同じ入力は hayro も受け付けない。
                Err(_) if last => return Ok(Vec::new()),
                Err(_) => return Err(OpenError::Invalid),
            };
            self.add(data.len())?;
        }
        if data.len() >= self.limits.ratio_floor_bytes
            && data.len() > raw.len().saturating_mul(self.limits.max_ratio)
        {
            return Err(OpenError::TooLarge(Limit::Ratio));
        }
        Ok(data)
    }

    /// JPX は辞書でなく中の大きさで確保する。hayro-jpeg2000 と同じくたどる（素のコードストリームか、
    /// `jp2c` の箱の SIZ）。`jp2h` の `ihdr` も当てる。圧縮した中身に同じ並びが出るので、検索はしない。
    fn jpx(&self, data: &[u8]) -> Result<(), OpenError> {
        let mut sizes = vec![siz(data)];
        if !data.starts_with(&[0xFF, 0x4F]) {
            for (kind, payload) in boxes(data) {
                if kind == b"jp2c" {
                    sizes.push(siz(payload));
                } else if kind == b"jp2h" {
                    let headers = boxes(payload).filter(|(kind, _)| *kind == b"ihdr");
                    // 高さが先
                    sizes.extend(headers.map(|(_, h)| be32(h, 4).zip(be32(h, 0))));
                }
            }
        }
        for (width, height) in sizes.into_iter().flatten() {
            self.image(width, height, None)?;
        }
        Ok(())
    }

    /// JBIG2 は辞書でなく中のページ情報（と領域）の大きさで確保する（hayro-jbig2 の `PageSize::new`）。
    /// JBIG2Globals は見ない: hayro は辞書のセグメントしか読まず（`Globals::from_segments`）、ページの
    /// 大きさは画像の側だけから決まる。
    fn jbig2(&self, mut data: &[u8]) -> Result<(), OpenError> {
        let mut pages = Vec::new();
        let mut stripes = 0;
        while let Some((kind, body, rest, unknown)) = jbig2_segment(data) {
            let mut size = be32(body, 0).zip(be32(body, 4));
            if unknown {
                // 長さ未定の領域の高さは、末尾の行数が正しい（見出しは未定の値でもよい）。
                size = size
                    .zip(be32(body, body.len() - 4))
                    .map(|((w, _), h)| (w, h));
            }
            match kind {
                48 => pages.extend(size),
                4 | 6 | 7 | 20 | 22 | 23 | 36 | 38..=40 | 42 | 43 => {
                    if let Some((width, height)) = size {
                        self.image(width, height, None)?;
                    }
                }
                50 if body.len() == 4 => {
                    stripes = stripes.max(be32(body, 0).map_or(0, |y| y + 1));
                }
                51 => break,
                _ => {}
            }
            data = rest;
        }
        for (width, height) in pages {
            // 高さ未定は、帯の終わりの位置で決まる。
            let unknown = height == u64::from(u32::MAX);
            self.image(width, if unknown { stripes } else { height }, None)?;
        }
        Ok(())
    }

    /// 画像の辞書の幅と高さ。CCITT は列数 ×（高さ、無ければ `/Rows`）を確保する。
    fn image(&self, width: u64, height: u64, ccitt: Option<(u64, u64)>) -> Result<(), OpenError> {
        let (columns, rows) = ccitt.unwrap_or_default();
        let width = width.max(columns);
        let height = if height > 0 { height } else { rows };
        if width.saturating_mul(height) > self.limits.max_image_pixels {
            return Err(OpenError::TooLarge(Limit::ImagePixels));
        }
        Ok(())
    }
}

fn be32(data: &[u8], at: usize) -> Option<u64> {
    let bytes = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes).into())
}

/// コードストリームの先頭の SOC・SIZ から、画像の幅と高さ（参照格子 − 原点）。
fn siz(data: &[u8]) -> Option<(u64, u64)> {
    if !data.starts_with(&[0xFF, 0x4F, 0xFF, 0x51]) {
        return None;
    }
    let side = |full, offset| Some(be32(data, full)?.saturating_sub(be32(data, offset)?));
    side(8, 16).zip(side(12, 20))
}

/// JP2 の箱の（種類, 中身）。長さの読み方は hayro-jpeg2000 の `jp2/box.rs` と同じ
/// （0 は残り全部、1 は 64 bit の長さ、はみ出すものは残り全部）。
fn boxes(mut data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let (length, kind) = (be32(data, 0)?, data.get(4..8)?);
        let (start, length) = match length {
            0 => (8, u64::MAX),
            1 => {
                let long = data.get(8..16)?.try_into().ok()?;
                (16, u64::from_be_bytes(long).checked_sub(16)?)
            }
            n => (8, n.checked_sub(8)?),
        };
        let rest = data.get(start..)?;
        let length = usize::try_from(length).map_or(rest.len(), |n| n.min(rest.len()));
        let (payload, next) = rest.split_at_checked(length)?;
        data = next;
        Some((kind, payload))
    })
}

/// JBIG2 のセグメント1つの（種類, 中身, 残り, 長さ未定か）。読み方は hayro-jbig2 の `segment.rs` と同じ。
fn jbig2_segment(data: &[u8]) -> Option<(u8, &[u8], &[u8], bool)> {
    let number = be32(data, 0)?;
    let flags = *data.get(4)?;
    let (count, mut at) = match data.get(5)? >> 5 {
        5 | 6 => return None,
        7 => {
            let count = be32(data, 5)? & 0x1FFF_FFFF;
            let retain = usize::try_from((count + 1).div_ceil(8)).ok()?;
            (count, retain.checked_add(9)?)
        }
        n => (n.into(), 6),
    };
    let width = match number {
        ..=256 => 1,
        257..=65536 => 2,
        _ => 4,
    };
    let page = if flags & 0x40 != 0 { 4 } else { 1 };
    let referred = usize::try_from(count).ok()?.checked_mul(width)?;
    at = at.checked_add(referred)?.checked_add(page)?;
    let length = be32(data, at)?;
    let body = data.get(at.checked_add(4)?..)?;
    let unknown = length == u64::from(u32::MAX);
    let length = if unknown {
        unknown_region_length(body)?
    } else {
        usize::try_from(length).ok()?
    };
    let (body, rest) = body.split_at_checked(length)?;
    Some((flags & 0x3F, body, rest, unknown))
}

/// 長さ未定のセグメントは、終わりの印と行数（4 バイト）まで。
fn unknown_region_length(body: &[u8]) -> Option<usize> {
    let flags = *body.get(17)?;
    let mmr = flags & 1 != 0;
    let adaptive = match (mmr, (flags >> 1) & 3, flags & 0x10 != 0) {
        (true, _, _) => 0,
        (false, 0, false) => 8,
        (false, 0, true) => 24,
        (false, _, _) => 2,
    };
    let marker: &[u8] = if mmr { &[0, 0] } else { &[0xFF, 0xAC] };
    let from = 18 + adaptive;
    let at = body
        .get(from..)?
        .windows(6)
        .position(|w| w.starts_with(marker))?;
    Some(from + at + 6)
}

/// 1段を上限つきで展開する。展開は lopdf に任せる。
fn decode(filter: Filter, data: Vec<u8>, limit: usize) -> Result<Vec<u8>, lopdf::Error> {
    let (name, content, extra) = match filter {
        Filter::Ascii85 => return ascii85(&data, limit),
        Filter::Flate => {
            // hayro は zlib の見出しが無くても、窓より前を指していても（0 とみなして）展開する。
            // 同じ量を数えるため、見出しを外し、0 を 32 KiB 置いた生の deflate にする。
            // 先頭の 0xFF 0xFF は lopdf を zlib から生の deflate に切り替えさせる。
            let body = match data.as_slice() {
                [cmf, flg, body @ ..]
                    if cmf & 0x0f == 8
                        // mutants: equivalent — `cmf` は u8 を広げた u16 で `cmf << 8` の下位 8 ビットは 0、`flg` は u8 を広げた値で上位 8 ビットが 0。重ならないので `|` と `^` は同じ
                        && (u16::from(*cmf) << 8 | u16::from(*flg)).is_multiple_of(31)
                        && flg & 0x20 == 0 =>
                {
                    body
                }
                other => other,
            };
            let mut input = vec![0xFF, 0xFF, 0x00, 0x00, 0x80, 0xFF, 0x7F];
            input.resize(input.len() + WINDOW, 0);
            input.extend_from_slice(body);
            ("FlateDecode", input, WINDOW)
        }
        Filter::Lzw { .. } => ("LZWDecode", data, 0),
        // hayro は NUL も空白とみなす。
        Filter::AsciiHex => {
            let data = data.into_iter().filter(|&b| b != 0).collect();
            ("ASCIIHexDecode", data, 0)
        }
        Filter::RunLength => ("RunLengthDecode", data, 0),
        Filter::Ccitt | Filter::Image | Filter::Jbig2 | Filter::Jpx | Filter::Crypt => {
            return Ok(data);
        }
    };
    let mut dict = dictionary! { "Filter" => name };
    if let Filter::Lzw { early_change } = filter {
        dict.set(
            "DecodeParms",
            dictionary! { "EarlyChange" => i64::from(early_change) },
        );
    }
    let mut out =
        Stream::new(dict, content).decompressed_content_with_limit(limit.saturating_add(extra))?;
    out.drain(..extra.min(out.len()));
    Ok(out)
}

/// hayro-syntax 0.10.0 の `filter/ascii_85.rs` と同じ読み方。lopdf は群の途中の `z` と NUL で
/// 受け付ける範囲が違い、数え漏らす。
fn ascii85(data: &[u8], limit: usize) -> Result<Vec<u8>, lopdf::Error> {
    let bad = || lopdf::Error::Decompress(DecompressError::Ascii85("invalid group"));
    let flush = |out: &mut Vec<u8>, value: &mut u64, digits: &mut usize| {
        if *digits == 1 {
            return Err(bad());
        }
        // mutants: equivalent — `digits == 1` は 1 つ上の `if` で `Err` を返しているので、ここに届く値は 0 か 2 以上。`> 1` と `>= 1` は 0 と 2 以上で同じ答え
        if *digits > 1 {
            for _ in *digits..5 {
                *value = *value * 85 + 84;
            }
            let bytes = u32::try_from(*value).map_err(|_| bad())?.to_be_bytes();
            out.extend(bytes.iter().take(*digits - 1));
        }
        (*value, *digits) = (0, 0);
        Ok(())
    };
    let (mut out, mut value, mut digits) = (Vec::new(), 0u64, 0);
    let space = |b: u8| matches!(b, 0 | b'\t' | b'\n' | 0x0c | b'\r' | b' ');
    // 末尾に `~` を足して、終わりの印が無いときも最後の群を出す。
    for &byte in data.iter().filter(|&&b| !space(b)).chain(b"~") {
        match byte {
            b'!'..=b'u' => {
                value = value * 85 + u64::from(byte - b'!');
                digits += 1;
                if digits == 5 {
                    flush(&mut out, &mut value, &mut digits)?;
                }
            }
            b'z' => {
                flush(&mut out, &mut value, &mut digits)?;
                out.extend([0; 4]);
            }
            b'~' => {
                flush(&mut out, &mut value, &mut digits)?;
                break;
            }
            _ => return Err(bad()),
        }
        if out.len() > limit {
            break;
        }
    }
    if out.len() > limit {
        return Err(lopdf::Error::Decompress(
            DecompressError::MemoryLimitExceeded { limit },
        ));
    }
    Ok(out)
}

fn filter_of(name: &[u8]) -> Option<Filter> {
    Some(match name {
        b"FlateDecode" | b"Fl" => Filter::Flate,
        b"LZWDecode" | b"LZW" => Filter::Lzw { early_change: true },
        b"ASCII85Decode" | b"A85" => Filter::Ascii85,
        b"ASCIIHexDecode" | b"AHx" => Filter::AsciiHex,
        b"RunLengthDecode" | b"RL" => Filter::RunLength,
        b"CCITTFaxDecode" | b"CCF" => Filter::Ccitt,
        b"DCTDecode" | b"DCT" => Filter::Image,
        b"JBIG2Decode" => Filter::Jbig2,
        b"JPXDecode" => Filter::Jpx,
        b"Crypt" => Filter::Crypt,
        // hayro は知らない名前を飛ばす
        _ => return None,
    })
}

/// 辞書の値を、参照をたどって取る。
fn value<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    doc.dereference(dict.get(key).ok()?).ok().map(|(_, o)| o)
}

/// 数の値。hayro は実数の幅や高さも受け付ける。
fn number(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<u64> {
    value(doc, dict, key)?
        .as_float_f64()
        .ok()
        .map(|f| f.abs() as u64)
}

fn name_is(doc: &Document, dict: &Dictionary, key: &[u8], name: &[u8]) -> bool {
    value(doc, dict, key).and_then(|o| o.as_name().ok()) == Some(name)
}

/// lopdf の辞書のフィルタの並び。鍵の選び方は hayro-syntax の `filters_and_params` と同じ
/// （`/F`・`/DP` は型が合うときだけで、合わなければ `/Filter`・`/DecodeParms`）。
fn hayro_attachment(dict: &HDict<'_>) -> bool {
    dict.get::<HName<'_>>(b"Type").as_deref() == Some(b"EmbeddedFile")
        && !dict.contains_key(b"First")
}

fn lopdf_chain(doc: &Document, dict: &Dictionary) -> Result<Chain, OpenError> {
    let name = |key: &[u8]| value(doc, dict, key).and_then(|o| o.as_name().ok());
    let array = |key: &[u8]| value(doc, dict, key).and_then(|o| o.as_array().ok());
    let param = |key: &[u8]| value(doc, dict, key).and_then(|o| o.as_dict().ok());
    let parms = |p: Option<&Dictionary>| Parms::new(|key| number(doc, p?, key));
    let single = name(b"F").or_else(|| name(b"Filter")).and_then(filter_of);
    let stages = if let Some(filter) = single {
        let p = param(b"DP").or_else(|| param(b"DecodeParms"));
        vec![(filter, parms(p))]
    } else if let Some(names) = array(b"F").or_else(|| array(b"Filter")) {
        let params = array(b"DP").or_else(|| array(b"DecodeParms"));
        names
            .iter()
            // hayro は名前でない要素で打ち切る
            .map_while(|o| doc.dereference(o).ok()?.1.as_name().ok())
            .enumerate()
            .filter_map(|(i, name)| {
                let p = params.and_then(|p| doc.dereference(p.get(i)?).ok()?.1.as_dict().ok());
                Some((filter_of(name)?, parms(p)))
            })
            .take(Stream::MAX_FILTERS + 1)
            .collect()
    } else {
        Vec::new()
    };
    chain(stages)
}

/// 同じ読み方の hayro の版。
fn hayro_chain(dict: &HDict<'_>) -> Result<Chain, OpenError> {
    let name = |key: &[u8]| dict.get::<HName<'_>>(key);
    let array = |key: &[u8]| dict.get::<HArray<'_>>(key);
    let param = |key: &[u8]| dict.get::<HDict<'_>>(key);
    let parms = |p: Option<HDict<'_>>| Parms::new(|key| p.as_ref()?.get::<u32>(key).map(u64::from));
    let single = name(b"F")
        .or_else(|| name(b"Filter"))
        .and_then(|n| filter_of(&n));
    let stages = if let Some(filter) = single {
        let p = param(b"DP").or_else(|| param(b"DecodeParms"));
        vec![(filter, parms(p))]
    } else if let Some(names) = array(b"F").or_else(|| array(b"Filter")) {
        let mut params = array(b"DP")
            .or_else(|| array(b"DecodeParms"))
            .map(|a| a.iter::<HObject<'_>>());
        names
            .iter::<HName<'_>>()
            .filter_map(|n| {
                // 知らない名前の段も、パラメータは1つ進む
                let p = params.as_mut().and_then(Iterator::next);
                Some((filter_of(&n)?, parms(p.and_then(HObject::into_dict))))
            })
            .take(Stream::MAX_FILTERS + 1)
            .collect()
    } else {
        Vec::new()
    };
    chain(stages)
}

/// lopdf が読んだ文書の下見。
pub(super) fn document(doc: &Document, limits: &Limits) -> Result<(), OpenError> {
    if doc.objects.len() > limits.max_objects {
        return Err(OpenError::TooLarge(Limit::Objects));
    }
    for object in doc.objects.values() {
        nesting(object, 0, limits)?;
        reference_chain(doc, object, limits)?;
    }

    let mut meter = Meter {
        limits,
        total: 0,
        max: limits.max_stream_bytes,
    };
    let mut sizes = HashMap::new();
    let mut forms = HashMap::new();
    for (&id, object) in &doc.objects {
        let Object::Stream(stream) = object else {
            continue;
        };
        let dict = &stream.dict;
        let chain = lopdf_chain(doc, dict)?;
        if name_is(doc, dict, b"Subtype", b"Image") {
            // hayro は /W・/H を先に読む。両方あれば大きい方で数える。
            let size = |a: &[u8], b: &[u8]| number(doc, dict, a).max(number(doc, dict, b));
            let width = size(b"W", b"Width").unwrap_or(0);
            let height = size(b"H", b"Height").unwrap_or(0);
            meter.image(width, height, chain.ccitt)?;
        }
        let attachment = name_is(doc, dict, b"Type", b"EmbeddedFile") && !dict.has(b"First");
        meter.max = stream_max(limits, attachment);
        let data = meter.expand(&chain.filters, &stream.content)?;
        sizes.insert(id, data.len());
        if name_is(doc, dict, b"Subtype", b"Form") {
            forms.insert(id, invoked_forms(doc, dict, &data)?);
        }
    }

    check_forms(&forms, &sizes, limits)?;

    pages(doc, &sizes, limits)
}

fn nesting(object: &Object, depth: usize, limits: &Limits) -> Result<(), OpenError> {
    let children: Vec<&Object> = match object {
        Object::Array(a) => a.iter().collect(),
        Object::Dictionary(d) => d.iter().map(|(_, v)| v).collect(),
        Object::Stream(s) => s.dict.iter().map(|(_, v)| v).collect(),
        _ => return Ok(()),
    };
    if depth >= limits.max_nesting_depth {
        return Err(OpenError::TooLarge(Limit::Nesting));
    }
    for child in children {
        nesting(child, depth + 1, limits)?;
    }
    Ok(())
}

/// 参照だけのオブジェクトが続く鎖（循環を含む）。
fn reference_chain<'a>(
    doc: &'a Document,
    mut object: &'a Object,
    limits: &Limits,
) -> Result<(), OpenError> {
    let mut hops = 0;
    while let Object::Reference(id) = object {
        let Some(next) = doc.objects.get(id) else {
            break;
        };
        hops += 1;
        if hops > limits.max_nesting_depth {
            return Err(OpenError::TooLarge(Limit::Nesting));
        }
        object = next;
    }
    Ok(())
}

/// フォーム1つの呼び先と、それぞれを呼ぶ回数。
type Calls<Id> = Vec<(Id, usize)>;

/// フォームの内容が `Do` で呼ぶ XObject。
// shortcut: /Resources の無いフォームは呼び出し元の辞書で名前を引くので追えない。`Do` があれば断る
fn invoked_forms(
    doc: &Document,
    dict: &Dictionary,
    content: &[u8],
) -> Result<Calls<ObjectId>, OpenError> {
    let names = done_names(content);
    let Some(resources) = value(doc, dict, b"Resources").and_then(|r| r.as_dict().ok()) else {
        return no_resources(&names);
    };
    let Some(xobjects) = value(doc, resources, b"XObject").and_then(|x| x.as_dict().ok()) else {
        return Ok(Vec::new());
    };
    Ok(names
        .into_iter()
        .filter_map(|(name, n)| Some((xobjects.get(&name).ok()?.as_reference().ok()?, n)))
        .collect())
}

fn no_resources<Id>(names: &HashMap<Vec<u8>, usize>) -> Result<Calls<Id>, OpenError> {
    if names.is_empty() {
        Ok(Vec::new())
    } else {
        Err(OpenError::TooLarge(Limit::FormDepth))
    }
}

/// 内容の `Do` の名前と回数。描くときと同じ hayro の読み方（`#xx`・コメントも同じに扱う）。
fn done_names(content: &[u8]) -> HashMap<Vec<u8>, usize> {
    let mut names = HashMap::new();
    let mut ops = TypedIter::new(content);
    while let Some(op) = ops.next() {
        if let TypedInstruction::XObject(x) = op {
            *names.entry(x.0.to_vec()).or_insert(0) += 1;
        }
    }
    names
}

/// フォームの入れ子の深さと、展開後の仕事量。
fn check_forms<Id: Copy + Eq + std::hash::Hash>(
    forms: &HashMap<Id, Calls<Id>>,
    sizes: &HashMap<Id, usize>,
    limits: &Limits,
) -> Result<(), OpenError> {
    let mut heights = HashMap::new();
    for &id in forms.keys() {
        form_height(id, 1, forms, &mut heights, limits)?;
    }
    // 深さを確かめた後なので、循環は無い。
    let mut works = HashMap::new();
    for &id in forms.keys() {
        form_work(id, forms, sizes, &mut works, limits)?;
    }
    Ok(())
}

/// 呼び出し1回の仕事量の下限（内容が短くても、解釈の手間はかかる）。
const FORM_CALL_BYTES: usize = 1024;

/// `id` を1回描くときに読む内容のバイト数（呼び先は呼ぶ回数ぶん）。1ページの内容の上限に当てる。
// shortcut: フォームごとの量だけ。ページ・注釈・パターンから呼ぶ回数は掛けない
fn form_work<Id: Copy + Eq + std::hash::Hash>(
    id: Id,
    forms: &HashMap<Id, Calls<Id>>,
    sizes: &HashMap<Id, usize>,
    works: &mut HashMap<Id, usize>,
    limits: &Limits,
) -> Result<usize, OpenError> {
    if let Some(&work) = works.get(&id) {
        return Ok(work);
    }
    let mut work = sizes.get(&id).copied().unwrap_or(0);
    for &(child, n) in forms.get(&id).into_iter().flatten() {
        if forms.contains_key(&child) {
            let below = form_work(child, forms, sizes, works, limits)?.max(FORM_CALL_BYTES);
            work = work.saturating_add(below.saturating_mul(n));
        }
    }
    if work > limits.max_stream_bytes {
        return Err(OpenError::TooLarge(Limit::Total));
    }
    works.insert(id, work);
    Ok(work)
}

/// `id` を `depth` 段目で呼んだときの、そこから下の段数。
fn form_height<Id: Copy + Eq + std::hash::Hash>(
    id: Id,
    depth: usize,
    forms: &HashMap<Id, Calls<Id>>,
    heights: &mut HashMap<Id, usize>,
    limits: &Limits,
) -> Result<usize, OpenError> {
    let too_deep = Err(OpenError::TooLarge(Limit::FormDepth));
    if depth > limits.max_form_depth {
        return too_deep;
    }
    let height = match heights.get(&id) {
        Some(&h) => h,
        None => {
            let mut height = 1;
            for &(child, _) in forms.get(&id).into_iter().flatten() {
                // フォームでない呼び先（画像）は数えない
                if forms.contains_key(&child) {
                    let below = form_height(child, depth + 1, forms, heights, limits)?;
                    height = height.max(1 + below);
                }
            }
            heights.insert(id, height);
            height
        }
    };
    if depth - 1 + height > limits.max_form_depth {
        return too_deep;
    }
    Ok(height)
}

/// ページの木をたどる（深さ・枚数・内容の合計）。
fn pages(
    doc: &Document,
    sizes: &HashMap<ObjectId, usize>,
    limits: &Limits,
) -> Result<(), OpenError> {
    let root = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"Pages").ok())
        .ok_or(OpenError::Invalid)?;
    let mut stack = vec![(root, 1)];
    let mut seen = HashSet::new();
    let mut count = 0;
    let mut all = 0;
    // 同じ葉と共有の /Contents 配列は1回だけ数える（何度もたどると終わらない）
    let mut leaves = HashSet::new();
    let mut arrays = HashMap::new();
    while let Some((node, depth)) = stack.pop() {
        let Ok((id, Object::Dictionary(dict))) = doc.dereference(node) else {
            continue;
        };
        if let Some(kids) = value(doc, dict, b"Kids").and_then(|k| k.as_array().ok()) {
            // 同じ中間の節が2回出る木は、循環か爆発
            // 中身の無い節（/Kids []）の繰り返しは実在の PDF にあり、循環にも爆発にもならない
            if !kids.is_empty() && id.is_some_and(|id| !seen.insert(id)) {
                return Err(OpenError::Invalid);
            }
            if depth > limits.max_nesting_depth {
                return Err(OpenError::TooLarge(Limit::Nesting));
            }
            stack.extend(kids.iter().map(|k| (k, depth + 1)));
            // hayro は根のほかは /Type で見て、/Pages でなければ /Kids があってもページにする
            if depth == 1 || name_is(doc, dict, b"Type", b"Pages") {
                continue;
            }
        }
        count += 1;
        if count > limits.max_pages {
            return Err(OpenError::TooLarge(Limit::Pages));
        }
        // hayro は同じ参照のページを1回だけ持つ
        if id.is_some_and(|id| !leaves.insert(id)) {
            continue;
        }
        // hayro はページの内容をつないで持つので、同じストリームの繰り返しも足す。
        // 配列のときは、ストリームごとに区切りの空白が1バイト増える。
        let sum = || {
            let (ids, separator) = contents(doc, dict);
            ids.iter()
                .filter_map(|id| sizes.get(id))
                .fold(0usize, |a, &b| a.saturating_add(b + separator))
        };
        let total = match dict.get(b"Contents").and_then(Object::as_reference) {
            Ok(key) => *arrays.entry(key).or_insert_with(sum),
            Err(_) => sum(),
        };
        add_page(&mut all, total, limits)?;
    }
    if count == 0 {
        return Err(OpenError::Invalid);
    }
    Ok(())
}

/// ページ1枚の内容の合計を、1枚の上限と全ページの合計に当てる。
fn add_page(all: &mut usize, page: usize, limits: &Limits) -> Result<(), OpenError> {
    if page > limits.max_stream_bytes {
        return Err(OpenError::TooLarge(Limit::Stream));
    }
    *all = all.saturating_add(page);
    if *all > limits.max_page_contents_bytes {
        return Err(OpenError::TooLarge(Limit::Total));
    }
    Ok(())
}

/// ページの内容のストリーム（繰り返しもそのまま）と、1本ごとに増えるバイト数。
fn contents(doc: &Document, page: &Dictionary) -> (Vec<ObjectId>, usize) {
    let found = page
        .get(b"Contents")
        .ok()
        .and_then(|c| doc.dereference(c).ok());
    match found {
        Some((Some(id), Object::Stream(_))) => (vec![id], 0),
        Some((_, Object::Array(a))) => {
            let ids = a.iter().filter_map(|o| o.as_reference().ok()).collect();
            (ids, 1)
        }
        _ => (Vec::new(), 0),
    }
}

/// hayro が読んだ文書の側で測る。
pub(super) fn hayro(pdf: &hayro_syntax::Pdf, limits: &Limits) -> Result<(), OpenError> {
    if pdf.len() > limits.max_objects {
        return Err(OpenError::TooLarge(Limit::Objects));
    }
    if pdf.pages().len() > limits.max_pages {
        return Err(OpenError::TooLarge(Limit::Pages));
    }
    let mut meter = Meter {
        limits,
        total: 0,
        max: limits.max_stream_bytes,
    };
    let mut sizes = HashMap::new();
    let mut forms = HashMap::new();
    for object in pdf.objects() {
        hayro_nesting(&object, 0, limits)?;
        let HObject::Stream(stream) = object else {
            continue;
        };
        let dict = stream.dict();
        let chain = hayro_chain(dict)?;
        let size = |a: &[u8], b: &[u8]| dict.get::<u32>(a).max(dict.get::<u32>(b));
        let width = size(b"W", b"Width").unwrap_or(0);
        let height = size(b"H", b"Height").unwrap_or(0);
        meter.image(width.into(), height.into(), chain.ccitt)?;
        meter.max = stream_max(limits, hayro_attachment(dict));
        let data = meter.expand(&chain.filters, &stream.raw_data())?;
        sizes.insert(stream.obj_id(), data.len());
        if dict.get::<HName<'_>>(b"Subtype").as_deref() == Some(b"Form") {
            forms.insert(stream.obj_id(), hayro_invoked_forms(dict, &data)?);
        }
    }
    check_forms(&forms, &sizes, limits)?;
    hayro_tree(pdf, limits)?;
    hayro_pages(pdf, &sizes, limits)
}

/// 配列・辞書の入れ子。`Dict::entries` は写しを作るので使わない。
fn hayro_nesting(object: &HObject<'_>, depth: usize, limits: &Limits) -> Result<(), OpenError> {
    let (array, dict) = match object {
        HObject::Array(a) => (Some(a), None),
        HObject::Dict(d) => (None, Some(d)),
        HObject::Stream(s) => (None, Some(s.dict())),
        _ => return Ok(()),
    };
    if depth >= limits.max_nesting_depth {
        return Err(OpenError::TooLarge(Limit::Nesting));
    }
    let child = |item| match item {
        MaybeRef::NotRef(object) => hayro_nesting(&object, depth + 1, limits),
        MaybeRef::Ref(_) => Ok(()),
    };
    if let Some(array) = array {
        array.raw_iter().try_for_each(child)?;
    }
    if let Some(dict) = dict {
        dict.keys()
            .filter_map(|key| dict.get_raw::<HObject<'_>>(&*key))
            .try_for_each(child)?;
    }
    Ok(())
}

/// [`invoked_forms`] の hayro の版。
fn hayro_invoked_forms(
    dict: &HDict<'_>,
    content: &[u8],
) -> Result<Calls<ObjectIdentifier>, OpenError> {
    let names = done_names(content);
    let Some(resources) = dict.get::<HDict<'_>>(b"Resources") else {
        return no_resources(&names);
    };
    let Some(xobjects) = resources.get::<HDict<'_>>(b"XObject") else {
        return Ok(Vec::new());
    };
    Ok(names
        .into_iter()
        .filter_map(|(name, n)| Some((xobjects.get_ref(&name[..])?.into(), n)))
        .collect())
}

/// ページの木の深さと枚数。hayro は同じ葉を1回だけ持つので、並びの数は自分でたどる
/// （数え方は [`pages`] と同じ）。
fn hayro_tree(pdf: &hayro_syntax::Pdf, limits: &Limits) -> Result<(), OpenError> {
    if pdf.pages().is_empty() {
        return Err(OpenError::Invalid);
    }
    let xref = pdf.xref();
    let Some(root) = xref
        .get::<HDict<'_>>(xref.root_id())
        .and_then(|catalog| catalog.get_ref(b"Pages"))
    else {
        return Ok(());
    };
    let mut stack = vec![(MaybeRef::<HObject<'_>>::Ref(root), 1)];
    let mut seen = HashSet::new();
    let mut count = 0;
    while let Some((node, depth)) = stack.pop() {
        let (id, dict) = match node {
            MaybeRef::Ref(r) => (
                Some(ObjectIdentifier::from(r)),
                xref.get::<HDict<'_>>(r.into()),
            ),
            MaybeRef::NotRef(object) => (None, object.into_dict()),
        };
        let Some(dict) = dict else {
            continue;
        };
        if let Some(kids) = dict.get::<HArray<'_>>(b"Kids") {
            if kids.iter::<HObject<'_>>().next().is_some() && id.is_some_and(|id| !seen.insert(id))
            {
                return Err(OpenError::Invalid);
            }
            if depth > limits.max_nesting_depth {
                return Err(OpenError::TooLarge(Limit::Nesting));
            }
            stack.extend(kids.raw_iter().map(|k| (k, depth + 1)));
            if depth == 1 || dict.get::<HName<'_>>(b"Type").as_deref() == Some(b"Pages") {
                continue;
            }
        }
        count += 1;
        if count > limits.max_pages {
            return Err(OpenError::TooLarge(Limit::Pages));
        }
    }
    Ok(())
}

/// hayro のページの読み方で内容の合計を測る。`page_stream` は上限なしに展開して持つので呼ばない。
fn hayro_pages(
    pdf: &hayro_syntax::Pdf,
    sizes: &HashMap<ObjectIdentifier, usize>,
    limits: &Limits,
) -> Result<(), OpenError> {
    // 共有の /Contents 配列は1回だけ数える
    let mut arrays = HashMap::new();
    let mut all = 0;
    for page in pdf.pages().iter() {
        let dict = page.raw();
        let key = dict.get_ref(b"Contents").map(ObjectIdentifier::from);
        let total = match key.and_then(|k| arrays.get(&k)) {
            Some(&total) => total,
            None => {
                let total = if let Some(stream) = dict.get::<HStream<'_>>(b"Contents") {
                    sizes.get(&stream.obj_id()).copied().unwrap_or(0)
                } else if let Some(array) = dict.get::<HArray<'_>>(b"Contents") {
                    // `page_stream` はストリームごとに空白を1つ足してつなぐ
                    array.raw_iter().fold(0usize, |sum, item| match item {
                        MaybeRef::Ref(r) => sizes
                            .get(&r.into())
                            .map_or(sum, |&n| sum.saturating_add(n + 1)),
                        MaybeRef::NotRef(_) => sum,
                    })
                } else {
                    0
                };
                if let Some(key) = key {
                    arrays.insert(key, total);
                }
                total
            }
        };
        add_page(&mut all, total, limits)?;
    }
    Ok(())
}

/// どちらのパーサーも xref の項目の表を、オブジェクト数を数える前に作る。その前に、書かれた件数を断る。
/// 見るのは `trailer` の `/Size`、xref ストリーム（直下に `/W` と `/Size`。`/Type` はどちらも見ない）の
/// `/Size`、全 xref ストリームの `/Index` の件数（無ければ `/Size`）の合計。
/// 従来の表は行を数える。lopdf は短い行も受け付け、小節の件数を見ない。
// shortcut: hayro は区切りを見ずに 20 バイトずつ読む行も受け付ける（入力の上限で約 670 万行まで）
pub(super) fn declared(data: &[u8], limits: &Limits) -> Result<(), OpenError> {
    // 件数には、オブジェクトでない 0 番の項目が入る。
    let max = limits.max_objects.saturating_add(1) as u64;
    let over = Err(OpenError::TooLarge(Limit::Objects));
    let ctx = ReaderContext::dummy();
    let mut entries = 0u64;
    let mut read = 0usize;
    let mut rows = 0u64;
    // 暗号化した文書では、lopdf は各見出しから最初の endobj までの写しを一度に持つ。
    let (mut open, mut starts, mut copied) = (0usize, 0usize, 0usize);
    // hayro は xref が壊れていると、どこにある見出しも表に入れる。
    let mut headers = 0usize;
    // 下の語はこの4つのバイトのどれかから始まる（改訂ごとの行は、数字の次の空白で見る）。
    let mut from = 0;
    while let Some(at) = next(data, from, |b| matches!(b, b'o' | b'e' | b't' | b' ')) {
        from = at + 1;
        let rest = data.get(at..).unwrap_or_default();
        if object_keyword(data, at) {
            headers += 1;
            if headers > limits.max_objects {
                return over;
            }
            open += 1;
            starts = starts.saturating_add(at);
        } else if rest.starts_with(b"endobj") {
            copied = copied.saturating_add(open.saturating_mul(at).saturating_sub(starts));
            (open, starts) = (0, 0);
            if copied > limits.max_input_bytes {
                return Err(OpenError::TooLarge(Limit::Total));
            }
        }
        // 行の終わり（`世代 n`・`世代 f` と改行）。改訂ごとの行は全部足す
        if let [b' ', b'n' | b'f', b' ' | b'\r' | b'\n', ..] = rest
            && at
                .checked_sub(1)
                .and_then(|i| data.get(i))
                .is_some_and(u8::is_ascii_digit)
        {
            rows += 1;
            if rows > max {
                return over;
            }
        }
        let (keyword, trailer) = if rest.starts_with(b"obj") {
            (3, false)
        } else if rest.starts_with(b"trailer") {
            (7, true)
        } else {
            continue;
        };
        let mut reader = Reader::new(rest.get(keyword..).unwrap_or_default());
        reader.skip_white_spaces_and_comments();
        let opens = reader.tail().is_some_and(|t| t.starts_with(b"<<"));
        let dict = reader.read_with_context::<HDict<'_>>(&ctx);
        // 長いコメントや閉じない辞書の中に鍵の語を並べると二乗になるので、読んだ量に累計の上限をかける。
        // 失敗した読みは位置が戻るので、残り全部を読んだとみなす。
        read = read.saturating_add(if opens && dict.is_none() {
            rest.len()
        } else {
            reader.offset()
        });
        if read > limits.max_total_bytes {
            return Err(OpenError::TooLarge(Limit::Total));
        }
        let Some(dict) = dict else {
            continue;
        };
        // 他の辞書の /Size（添付ファイルの大きさなど）は件数ではない。
        let stream = !trailer && dict.get::<HArray<'_>>(b"W").is_some();
        let Some(size) = dict.get::<i64>(b"Size").filter(|_| trailer || stream) else {
            continue;
        };
        let size = u64::try_from(size).unwrap_or(0);
        if size > max {
            return over;
        }
        if !stream {
            continue;
        }
        match dict.get::<HArray<'_>>(b"Index") {
            Some(index) => {
                let mut numbers = index.iter::<i64>();
                while let (Some(_), Some(count)) = (numbers.next(), numbers.next()) {
                    entries = entries.saturating_add(u64::try_from(count).unwrap_or(0));
                    if entries > max {
                        return over;
                    }
                }
            }
            None => entries = entries.saturating_add(size),
        }
        if entries > max {
            return over;
        }
    }
    Ok(())
}

/// 生のバイトの `<<` から始まるストリームを全部測る。hayro は xref が壊れると走査で見つけた
/// オブジェクトストリームを、壊れていなくても指された先を `/Type` を見ずに、上限なしで展開する
/// （xref.rs の `fallback_xref_map_inner`・`ObjectStream::new`）。hayro と同じ読み方を使うので、
/// 上書きされた定義や他のストリームの中に隠した物も数える。展開できた物は `each` に渡す。
// shortcut: 暗号化した物の中身と、間接参照の /Filter は測れない（`Hidden` が lopdf の下見に回す）
pub(super) fn raw(
    data: &[u8],
    limits: &Limits,
    mut each: impl FnMut(&HDict<'_>, &[u8]) -> Result<(), OpenError>,
) -> Result<(), OpenError> {
    let mut meter = Meter {
        limits,
        total: 0,
        max: limits.max_stream_bytes,
    };
    let mut read = 0usize;
    let ctx = ReaderContext::dummy();
    // ストリームは後ろに endstream が要る。最後のものより先は読ませない（探し直しが二乗になる）。
    const END: &[u8] = b"endstream";
    // mutants: equivalent — hayro-syntax の stream.rs は `endstream` を必ず要り（`forward_tag(b"endstream")?` 332・356 行）、/Length が合わないときも `find_needle(tail, b"endstream")?`（350 行）で最初の物を探す。最後の endstream より先から始まるストリームはどちらでも読めず、手前から始まる物は最初の endstream が必ず切り取りの内側にあるので、切っても結果は同じ（探し直しを減らすだけ）。`count_values` から呼ぶ lopdf の経路でも、lopdf は endstream の無いオブジェクトストリームを読まない（相互参照が正しくても作り直しでも。`lopdf_cannot_read_an_unterminated_object_stream` で固定）
    let end = data.windows(END.len()).rposition(|w| w == END);
    let data = data
        .get(..end.map_or(0, |at| at + END.len()))
        .unwrap_or_default();
    let mut from = 0;
    while let Some(at) = data.get(from..).and_then(|d| find(d, b"<<")) {
        let at = from + at;
        from = at + 1;
        let rest = data.get(at..).unwrap_or_default();
        let Some(stream) = Reader::new(rest).read_indirect::<HStream<'_>>(&ctx) else {
            continue;
        };
        // 読んだ量にも累計の上限をかける（遠い endstream を何度も探させる形を止める）。
        read = read.saturating_add(stream.raw_data().len());
        if read > limits.max_total_bytes {
            return Err(OpenError::TooLarge(Limit::Total));
        }
        let chain = hayro_chain(stream.dict())?;
        meter.max = stream_max(limits, hayro_attachment(stream.dict()));
        // 展開の失敗は、使われていない古い定義や壊れた切れ端でも起きるので見逃す。
        match meter.expand(&chain.filters, &stream.raw_data()) {
            Ok(plain) => each(stream.dict(), &plain)?,
            Err(e @ OpenError::TooLarge(_)) => return Err(e),
            Err(_) => {}
        }
    }
    Ok(())
}

/// hayro だけの下見では守れない形を探す。あれば lopdf の下見も通す。
#[derive(Default)]
struct Hidden {
    found: bool,
    kids: usize,
    contents: usize,
}

impl Hidden {
    /// `data` はファイルそのものか、展開したオブジェクトストリーム。
    ///
    /// - `/Encrypt`: 暗号化した中身は渡す前に測れない
    /// - 間接参照の `/Filter`: 渡す前に展開できない
    /// - 参照でない要素を持つ（かもしれない）`/Kids`: hayro は `Pdf::new` の中で、直に書いた辞書や
    ///   共有の配列から、ページ数を数える前にいくらでもページを作る
    /// - 多すぎる `/Kids`・`/Contents`: 同じく数える前にページができる
    /// - 参照だけのオブジェクト: 鎖の長さは lopdf の下見で数える
    fn look(&mut self, data: &[u8], limits: &Limits) {
        let many = limits.max_pages.saturating_mul(10);
        let mut from = 0;
        while let Some(at) = next(data, from, |b| matches!(b, b'o' | b'/')) {
            from = at + 1;
            if self.found {
                return;
            }
            let b = data.get(at).copied().unwrap_or_default();
            let rest = data.get(at..).unwrap_or_default();
            if b == b'o' && object_keyword(data, at) {
                let mut r = Reader::new(rest.get(3..).unwrap_or_default());
                r.skip_white_spaces_and_comments();
                self.found = r.read_without_context::<ObjRef>().is_some();
            }
            if b != b'/' {
                continue;
            }
            let mut r = Reader::new(rest);
            let Some(name) = r.read_without_context::<HName<'_>>() else {
                continue;
            };
            match &*name {
                b"Encrypt" => self.found = true,
                b"Filter" | b"F" => {
                    r.skip_white_spaces_and_comments();
                    if r.forward_tag(b"[").is_some() {
                        // hayro は名前でも参照でもない要素で打ち切る
                        loop {
                            r.skip_white_spaces_and_comments();
                            if r.read_without_context::<HName<'_>>().is_none() {
                                break;
                            }
                        }
                    }
                    self.found = r.read_without_context::<ObjRef>().is_some();
                }
                b"Kids" => {
                    r.skip_white_spaces_and_comments();
                    let mut refs = r.forward_tag(b"[").is_some();
                    while refs {
                        r.skip_white_spaces_and_comments();
                        if r.forward_tag(b"]").is_some() {
                            break;
                        }
                        refs = r.read_without_context::<ObjRef>().is_some();
                        self.kids += 1;
                    }
                    self.found = !refs || self.kids > many;
                }
                b"Contents" => {
                    self.contents += 1;
                    self.found = self.contents > many;
                }
                _ => {}
            }
        }
    }
}

/// `Pdf::new` の前の下見。全ストリームと、オブジェクトストリームの展開の累計・中の件数を測る。
/// lopdf の下見も要るなら `true`。
pub(super) fn before_hayro(data: &[u8], limits: &Limits) -> Result<bool, OpenError> {
    let mut hidden = Hidden::default();
    hidden.look(data, limits);
    let (mut total, mut members) = (0usize, 0usize);
    raw(data, limits, |dict, plain| {
        // 中身を持つ物。hayro は開いている間ずっと展開した物を持ち、件数ぶんの表を作る。
        if !dict.contains_key(b"First") {
            return Ok(());
        }
        total = total.saturating_add(plain.len());
        if total > limits.max_objstm_bytes {
            return Err(OpenError::TooLarge(Limit::Total));
        }
        // 1件は目次に4バイト以上要る
        let most = plain.len() / 4;
        let n = dict
            .get::<u32>(b"N")
            .map_or(most, |n| (n as usize).min(most));
        members = members.saturating_add(n);
        if members > limits.max_objects {
            return Err(OpenError::TooLarge(Limit::Objects));
        }
        hidden.look(plain, limits);
        Ok(())
    })?;
    Ok(hidden.found)
}

/// `from` 以降で最初に `hit` になる位置。下見は数十 MB を何度も走るので、64 バイトずつまとめて見る
/// （ベクトル化される）。
fn next(data: &[u8], from: usize, hit: impl Fn(u8) -> bool) -> Option<usize> {
    let rest = data.get(from..)?;
    let skipped = rest
        .as_chunks::<64>()
        .0
        .iter()
        .take_while(|c| !c.iter().fold(false, |any, &b| any | hit(b)))
        .count()
        * 64;
    let at = rest.get(skipped..)?.iter().position(|&b| hit(b))?;
    Some(from + skipped + at)
}

/// `word`（空でない）が最初に現れる位置。`windows().position()` より速い。
fn find(data: &[u8], word: &[u8]) -> Option<usize> {
    let first = *word.first()?;
    let mut from = 0;
    loop {
        let at = next(data, from, |b| b == first)?;
        if data.get(at..)?.starts_with(word) {
            return Some(at);
        }
        from = at + 1;
    }
}

fn is_space(b: u8) -> bool {
    matches!(b, 0 | b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

fn is_regular(b: u8) -> bool {
    !is_space(b) && !b"()<>[]{}/%".contains(&b)
}

/// `at` から始まるのが、見出し（`N G obj`）の終わりの語か。
fn object_keyword(data: &[u8], at: usize) -> bool {
    data.get(at..).is_some_and(|rest| rest.starts_with(b"obj"))
        && at
            .checked_sub(1)
            .and_then(|i| data.get(i))
            .is_some_and(|&b| is_space(b) || b.is_ascii_digit())
}

/// バイト列を lopdf がどこから解析しても、1回で作る値はこの数を超えない。
///
/// lopdf は値の間に空白を要らない（`1+1`・`.1.1`・`nullnull`）ので、切れ目になりうる所はすべて数える。
/// 文字列とコメントの中も数える（xref はどこでも指せる）。飛ばすのはストリームの本体だけ。
pub(super) fn tokens(data: &[u8], skip_bodies: bool) -> usize {
    const END: &[u8] = b"endstream";
    // mutants: equivalent — `last_end` が偽（本体の先に endstream が無い）のとき、元は本体を飛ばさず普通に数える。変異は `end` が 0 になり `hidden_object` は何も数えず飛ばさないので、やはり普通に数える（数え漏れは無い）。変わるのは深さ・コメント・`run` を戻すことだけで、`count` はこれらに依らない。値の数が境目になる入力は `unskipped_body_values_are_counted` で固定
    let last_end = data.windows(END.len()).rposition(|w| w == END);
    let mut count = 0usize;
    let mut at = 0;
    // 文字列の括弧の深さは、コメントの中でも数える（本当より浅く見ないため）。
    let (mut depth, mut comment, mut escaped) = (0usize, false, false);
    let (mut run, mut name) = (false, false);
    // 次に飛ばす本体の（始まり, 直接書かれた /Length）。
    let mut body: Option<(usize, Option<usize>)> = None;
    while let Some(&b) = data.get(at) {
        if let Some((start, length)) = body
            && at >= start
        {
            body = None;
            // mutants: equivalent — `at` は本体の始まりを飛び越えない（飛ぶのは `stop` の 1 回だけで、その直前に `body` を空にする）ので `at == start` は常に成り立つ。後ろは上の `last_end` の変異と同じ：本体の先に endstream が無ければ `end` は 0 で、元と同じく本体を普通に数える
            if at == start && last_end.is_some_and(|last| start <= last) {
                let rest = data.get(start..).unwrap_or_default();
                let end = find(rest, END);
                let end = end.unwrap_or(0).min(length.unwrap_or(usize::MAX));
                let (stop, hidden) = hidden_object(data, start, start + end);
                count = count.saturating_add(hidden);
                (depth, comment, escaped, run) = (0, false, false, false);
                // mutants: equivalent — `stop == at` で `continue` しても、この回で `body` は空にしてあるので、上の塊は飛ばされ、同じ位置から同じ処理に戻るだけ（無限ループにならない）。`stop > at` と `stop >= at` の差は、同じ処理を 1 回余分に回すだけ
                if stop > at {
                    at = stop;
                    continue;
                }
            }
        }
        if skip_bodies && depth == 0 && !comment && body.is_none() && object_keyword(data, at) {
            body = stream_body(data, at + 3);
        }
        if is_regular(b) {
            let rest = data.get(at..).unwrap_or_default();
            let after_letter = at
                .checked_sub(1)
                .and_then(|i| data.get(i))
                .is_some_and(u8::is_ascii_alphabetic);
            let splits = !name
                && (matches!(b, b'+' | b'-' | b'.')
                    || (b.is_ascii_digit() && after_letter)
                    || [&b"true"[..], b"false", b"null"]
                        .iter()
                        .any(|word| rest.starts_with(word)));
            if !run {
                (run, name) = (true, false);
                count = count.saturating_add(1);
            } else if splits {
                count = count.saturating_add(1);
            }
        } else {
            run = false;
        }
        match b {
            b'[' | b'<' => count = count.saturating_add(1),
            b'/' => {
                count = count.saturating_add(1);
                (run, name) = (true, true);
            }
            b'(' => {
                count = count.saturating_add(1);
                depth += usize::from(!escaped);
            }
            b')' => depth = depth.saturating_sub(usize::from(!escaped)),
            b'%' => comment |= depth == 0,
            b'\r' | b'\n' => comment = false,
            _ => {}
        }
        escaped = b == b'\\' && depth > 0 && !escaped;
        at += 1;
    }
    count
}

/// `obj` の直後が `<< … >> stream` なら、本体の始まりと直接書かれた `/Length`。
/// 条件は lopdf の `stream_keyword` と同じ。
fn stream_body(data: &[u8], from: usize) -> Option<(usize, Option<usize>)> {
    let mut reader = Reader::new(data.get(from..)?);
    reader.skip_white_spaces_and_comments();
    if !reader.tail()?.starts_with(b"<<") {
        return None;
    }
    let dict = reader.read_with_context::<HDict<'_>>(&ReaderContext::dummy())?;
    reader.skip_white_spaces_and_comments();
    let rest = reader.tail()?.strip_prefix(b"stream")?;
    let blanks = rest
        .iter()
        .take_while(|&&b| matches!(b, b' ' | b'\t'))
        .count();
    let eol = match rest.get(blanks..)? {
        [b'\r', b'\n', ..] => 2,
        [b'\r' | b'\n', ..] => 1,
        _ => return None,
    };
    let start = data.len() - rest.len() + blanks + eol;
    let length = dict.get::<i64>(b"Length");
    Some((start, length.and_then(|n| usize::try_from(n).ok())))
}

/// 飛ばす本体の中に、xref が指せば配列や辞書として読める物（`obj`・`trailer` の後の `[`・`<`）が
/// あれば、そこから数え直す。返すのは（続きの位置, 手前にあった見出しの数）。
fn hidden_object(data: &[u8], start: usize, end: usize) -> (usize, usize) {
    let (mut headers, mut marker, mut comment) = (0usize, None, false);
    let mut at = start;
    while at < end {
        // 見出しの後でも注釈の中でもなければ、語とコメントの始まりのほかは何も起きない。
        if marker.is_none() {
            let body = data.get(..end).unwrap_or(data);
            at = if comment {
                next(body, at, |b| matches!(b, b'o' | b't' | b'\r' | b'\n'))
            } else {
                next(body, at, |b| matches!(b, b'o' | b't' | b'%'))
            }
            .unwrap_or(end);
        }
        let Some(&b) = data.get(at).filter(|_| at < end) else {
            break;
        };
        let keyword = if object_keyword(data, at) {
            headers += 1;
            3
        } else if data.get(at..).is_some_and(|r| r.starts_with(b"trailer")) {
            7
        } else {
            0
        };
        if keyword > 0 {
            (marker, comment) = (Some(at), false);
            at += keyword;
            continue;
        }
        if comment {
            comment = !matches!(b, b'\r' | b'\n');
        } else if b == b'%' {
            comment = true;
        } else if !is_space(b)
            && let Some(marker) = marker.take()
            && matches!(b, b'[' | b'<')
        {
            return (marker, headers);
        }
        at += 1;
    }
    (end, headers)
}

/// 編集用の読み込みの下見: 見出しごとに区切り、1つの物が作る値の数を上限に当てる。
/// ファイル全体の数（`file_values`）は、大きな普通の文書で上限を超えるので使わない。
// shortcut: 区切りは見出しの位置で、xref が見出しのない所を指す形は測れない。最後の物は最後の endobj まで
pub(super) fn object_values(data: &[u8], limits: &Limits) -> Result<(), OpenError> {
    let end = data
        .windows(6)
        .rposition(|w| w == b"endobj")
        .map_or(data.len(), |at| at + 6);
    let body = data.get(..end).unwrap_or(data);
    let o = |from| next(body, from, |b| b == b'o');
    let starts: Vec<usize> = std::iter::successors(o(0), |&at| o(at + 1))
        .filter(|&at| object_keyword(data, at))
        .collect();
    for (i, &at) in starts.iter().enumerate() {
        let stop = starts.get(i + 1).copied().unwrap_or(end);
        // 1バイト手前から渡す。"obj" の前が見えないと見出しと分からず、画像の本体まで1バイトずつ数える。
        if tokens(
            data.get(at.saturating_sub(1)..stop).unwrap_or_default(),
            true,
        ) > limits.max_values
        {
            return Err(OpenError::TooLarge(Limit::Values));
        }
    }
    Ok(())
}

/// ファイルに直接書かれた値の下見。
pub(super) fn file_values(data: &[u8], limits: &Limits) -> Result<usize, OpenError> {
    let count = tokens(data, true);
    if count > limits.max_values {
        return Err(OpenError::TooLarge(Limit::Values));
    }
    Ok(count)
}

/// 下見の数え方そのものを、手で組んだ入力と正確な値で確かめる（変異検査用。D-052）。
#[cfg(test)]
mod load_security {
    use super::*;

    fn parms() -> Parms {
        Parms::new(|_| None)
    }

    fn stages(filter: Filter, n: usize) -> Vec<(Filter, Parms)> {
        (0..n).map(|_| (filter, parms())).collect()
    }

    fn meter(limits: &Limits) -> Meter<'_> {
        Meter {
            limits,
            total: 0,
            max: limits.max_stream_bytes,
        }
    }

    #[test]
    fn chain_stage_limit_is_exact() {
        let n = Stream::MAX_FILTERS;
        assert_eq!(
            chain(stages(Filter::Flate, n)).map(|c| c.filters.len()),
            Ok(n)
        );
        assert_eq!(
            chain(stages(Filter::Flate, n + 1)).map(|c| c.filters.len()),
            Err(OpenError::Invalid)
        );
        // Crypt は数えない段だが、段数には入る
        assert_eq!(
            chain(stages(Filter::Crypt, n)).map(|c| c.filters.len()),
            Ok(0)
        );
        let mixed = vec![(Filter::Crypt, parms()), (Filter::Flate, parms())];
        assert_eq!(chain(mixed).map(|c| c.filters.len()), Ok(1));
    }

    #[test]
    fn lopdf_chain_limit_is_exact() {
        let doc = Document::new();
        let dict = |n: usize| {
            dictionary! { "Filter" => vec![Object::Name(b"FlateDecode".to_vec()); n] }
        };
        let n = Stream::MAX_FILTERS;
        assert_eq!(lopdf_chain(&doc, &dict(n)).map(|c| c.filters.len()), Ok(n));
        assert_eq!(
            lopdf_chain(&doc, &dict(n + 1)).map(|c| c.filters.len()),
            Err(OpenError::Invalid)
        );
    }

    /// 塊の境目をまたいでも、素直な走査と同じ位置を返す。
    #[test]
    fn next_and_find_match_the_plain_scan() {
        for at in [0, 1, 63, 64, 65, 127, 128, 200] {
            let mut data = vec![b'.'; 201];
            data[at] = b'<';
            assert_eq!(next(&data, 0, |b| b == b'<'), Some(at));
            assert_eq!(next(&data, at, |b| b == b'<'), Some(at));
            assert_eq!(next(&data, at + 1, |b| b == b'<'), None);
            data.push(b'<');
            data.insert(at, b'<');
            assert_eq!(find(&data, b"<<"), Some(at));
        }
        assert_eq!(next(b"", 1, |_| true), None);
        assert_eq!(find(b"<", b"<<"), None);
    }

    #[test]
    fn filter_names() {
        assert!(matches!(filter_of(b"JBIG2Decode"), Some(Filter::Jbig2)));
        for name in ["DCTDecode", "DCT"] {
            assert!(matches!(filter_of(name.as_bytes()), Some(Filter::Image)));
        }
        assert!(matches!(filter_of(b"Crypt"), Some(Filter::Crypt)));
        assert!(filter_of(b"Nope").is_none());
    }

    #[test]
    fn broken_last_stage_is_empty_but_a_middle_one_is_refused() {
        let limits = Limits::default();
        assert_eq!(
            meter(&limits).expand(&[Filter::Ascii85], b"v"),
            Ok(Vec::new())
        );
        assert_eq!(
            meter(&limits).expand(&[Filter::Ascii85, Filter::Ascii85], b"v"),
            Err(OpenError::Invalid)
        );
    }

    #[test]
    fn ratio_is_exact() {
        // 2 バイトが 128 バイトに（倍率 64）
        let raw = [0x81, 0x00];
        let limits = |max_ratio| Limits {
            max_ratio,
            ratio_floor_bytes: 128,
            ..Limits::default()
        };
        let run = |l: &Limits| meter(l).expand(&[Filter::RunLength], &raw).map(|d| d.len());
        assert_eq!(run(&limits(64)), Ok(128));
        assert_eq!(run(&limits(63)), Err(OpenError::TooLarge(Limit::Ratio)));
    }

    #[test]
    fn ccitt_rows_stand_in_for_a_missing_height() {
        let limits = Limits {
            max_image_pixels: 100_000,
            ..Limits::default()
        };
        let m = meter(&limits);
        assert_eq!(m.image(1, 0, Some((100, 1000))), Ok(()));
        assert_eq!(
            m.image(1, 0, Some((100, 1001))),
            Err(OpenError::TooLarge(Limit::ImagePixels))
        );
        // 高さがあれば /Rows は見ない
        assert_eq!(m.image(1, 5, Some((100, 1_000_000))), Ok(()));
    }

    /// 生の deflate か zlib か。見出しの判定が3つとも効くこと。
    #[test]
    fn flate_header_detection() {
        let flate = |data: &[u8]| decode(Filter::Flate, data.to_vec(), 1000);
        // 下位4bitは 8 だが、検査和が合わない生の deflate（保存の塊 "abc" と空の最後の塊）
        let raw = [
            0x08, 0x03, 0x00, 0xFC, 0xFF, b'a', b'b', b'c', 0x01, 0x00, 0x00, 0xFF, 0xFF,
        ];
        assert_eq!(flate(&raw).ok(), Some(b"abc".to_vec()));
        // 検査和は合うが、下位4bitが 8 でない生の deflate（最後の保存の塊、23 バイト）
        let raw = [&[0x01, 0x17, 0x00, 0xE8, 0xFF][..], &[7; 23]].concat();
        assert_eq!(flate(&raw).ok(), Some(vec![7; 23]));
        // 本物の zlib は見出しを外す
        let plain = b"hello ".repeat(100);
        let mut s = Stream::new(Dictionary::new(), plain.clone());
        assert!(s.compress().is_ok() && s.dict.has(b"Filter"));
        assert_eq!(flate(&s.content).ok(), Some(plain));
    }

    fn encode85(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for chunk in data.chunks(4) {
            let mut value = 0u32;
            for (i, &b) in chunk.iter().enumerate() {
                value |= u32::from(b) << (24 - 8 * i);
            }
            let mut digits = [0u8; 5];
            for d in digits.iter_mut().rev() {
                *d = (value % 85) as u8 + b'!';
                value /= 85;
            }
            out.extend(&digits[..chunk.len() + 1]);
        }
        out
    }

    #[test]
    fn ascii85_matches_a_reference_encoder() {
        let data: Vec<u8> = (1..=9u8)
            .map(|i| i.wrapping_mul(37).wrapping_add(11))
            .collect();
        for n in 0..=data.len() {
            let encoded = encode85(&data[..n]);
            assert_eq!(
                ascii85(&encoded, 1000).ok(),
                Some(data[..n].to_vec()),
                "{n}"
            );
        }
    }

    #[test]
    fn form_height_is_exact() {
        let limits = Limits::default();
        let chain = |n: u32| -> HashMap<u32, Calls<u32>> {
            (0..n)
                .map(|i| {
                    (
                        i,
                        if i + 1 < n {
                            vec![(i + 1, 1)]
                        } else {
                            Vec::new()
                        },
                    )
                })
                .collect()
        };
        let height = |n| form_height(0u32, 1, &chain(n), &mut HashMap::new(), &limits);
        assert_eq!(height(16), Ok(16));
        assert_eq!(height(17), Err(OpenError::TooLarge(Limit::FormDepth)));
    }

    #[test]
    fn stream_dictionaries_count_toward_nesting() {
        let arrays = |n: usize| (0..n).fold(Object::Integer(1), |o, _| Object::Array(vec![o]));
        let stream = Object::Stream(Stream::new(dictionary! { "A" => arrays(3) }, Vec::new()));
        let limits = |max_nesting_depth| Limits {
            max_nesting_depth,
            ..Limits::default()
        };
        assert_eq!(nesting(&stream, 0, &limits(4)), Ok(()));
        assert_eq!(
            nesting(&stream, 0, &limits(3)),
            Err(OpenError::TooLarge(Limit::Nesting))
        );
    }

    fn looks(data: &[u8], limits: &Limits) -> bool {
        let mut hidden = Hidden::default();
        hidden.look(data, limits);
        hidden.found
    }

    #[test]
    fn hidden_shapes() {
        // 多すぎる = max_pages × 10
        let limits = Limits {
            max_pages: 1,
            ..Limits::default()
        };
        assert!(looks(b"/Filter 5 0 R", &limits));
        assert!(looks(b"/F 5 0 R", &limits));
        assert!(!looks(b"/Filter /FlateDecode", &limits));
        let kids = |n: usize| format!("/Kids [{}]", "1 0 R ".repeat(n)).into_bytes();
        assert!(!looks(&kids(10), &limits));
        assert!(looks(&kids(11), &limits));
        let contents = |n: usize| "/Contents 1 0 R ".repeat(n).into_bytes();
        assert!(!looks(&contents(10), &limits));
        assert!(looks(&contents(11), &limits));
    }

    fn stream_file(blanks: &str, eol: &str, length: usize, dict: &str) -> String {
        format!("1 0 obj\n<< /Length {length} {dict} >>\nstream{blanks}{eol}")
    }

    #[test]
    fn declared_copy_budget_is_exact() {
        let data = b"1 0 obj 2 0 obj 3 0 obj endobj";
        let end = data.windows(6).position(|w| w == b"endobj").unwrap();
        let starts: usize = (1..data.len())
            .filter(|&i| data[i - 1] == b' ' && data[i..].starts_with(b"obj"))
            .sum();
        // 見出し3つが開いたまま endobj に着く
        let copied = 3 * end - starts;
        assert_eq!(copied, 36);
        let limits = |max_input_bytes| Limits {
            max_input_bytes,
            ..Limits::default()
        };
        assert_eq!(declared(data, &limits(copied)), Ok(()));
        assert_eq!(
            declared(data, &limits(copied - 1)),
            Err(OpenError::TooLarge(Limit::Total))
        );
    }

    #[test]
    fn declared_read_budget_is_exact() {
        // "obj" の後の空白1つと辞書 5 バイトで 6
        let data = b"obj << >>";
        let limits = |max_total_bytes| Limits {
            max_total_bytes,
            ..Limits::default()
        };
        assert_eq!(declared(data, &limits(6)), Ok(()));
        assert_eq!(
            declared(data, &limits(5)),
            Err(OpenError::TooLarge(Limit::Total))
        );
    }

    #[test]
    fn raw_read_budget_is_exact() {
        // 16進の "4142" は 4 バイトで、展開すると 2 バイト
        let data =
            b"1 0 obj\n<< /Filter /ASCIIHexDecode /Length 4 >>\nstream\n4142\nendstream\nendobj\n";
        let limits = |max_total_bytes| Limits {
            max_total_bytes,
            ..Limits::default()
        };
        assert_eq!(raw(data, &limits(4), |_, _| Ok(())), Ok(()));
        assert_eq!(
            raw(data, &limits(3), |_, _| Ok(())),
            Err(OpenError::TooLarge(Limit::Total))
        );
    }

    #[test]
    fn raw_ignores_streams_after_the_last_endstream() {
        let first = "1 0 obj\n<< /Length 1 >>\nstream\nx\nendstream\nendobj\n";
        let open_ended = "2 0 obj\n<< /Length 1 >>\nstream\ny";
        let calls = |data: String| {
            let mut n = 0;
            let r = raw(data.as_bytes(), &Limits::default(), |_, _| {
                n += 1;
                Ok(())
            });
            (r, n)
        };
        assert_eq!(calls(first.to_string()), (Ok(()), 1));
        assert_eq!(calls(format!("{first}{open_ended}")), (Ok(()), 1));
        assert_eq!(calls(open_ended.to_string()), (Ok(()), 0));
    }

    fn objstm_like(body: &str) -> Vec<u8> {
        format!(
            "1 0 obj\n<< /First 0 /Length {} >>\nstream\n{body}\nendstream\nendobj\n",
            body.len()
        )
        .into_bytes()
    }

    #[test]
    fn object_stream_budgets_are_exact() {
        let data = objstm_like(&"x".repeat(100));
        let limits = |max_objstm_bytes, max_objects| Limits {
            max_objstm_bytes,
            max_objects,
            ..Limits::default()
        };
        assert_eq!(before_hayro(&data, &limits(100, 1000)), Ok(false));
        assert_eq!(
            before_hayro(&data, &limits(99, 1000)),
            Err(OpenError::TooLarge(Limit::Total))
        );
        // /N が無ければ、1件は目次に4バイト以上要るので 100 / 4 = 25 件まで
        assert_eq!(before_hayro(&data, &limits(100, 25)), Ok(false));
        assert_eq!(
            before_hayro(&data, &limits(100, 24)),
            Err(OpenError::TooLarge(Limit::Objects))
        );
    }

    #[test]
    fn token_runs() {
        for (data, count) in [
            (&b"abc"[..], 1),
            (b"12", 1),
            (b"a1", 2),
            (b"/A.B+C-D", 1),
            (b"/A/B", 2),
            (b"1.5", 2),
        ] {
            assert_eq!(
                tokens(data, false),
                count,
                "{}",
                String::from_utf8_lossy(data)
            );
        }
    }

    /// 本体を飛ばした数は、本体の前と後ろを別々に数えた和と同じ。
    fn skipped(prefix: &str, body: &str, suffix: &str) {
        let data = [prefix, body, suffix].concat();
        assert_eq!(
            tokens(data.as_bytes(), true),
            tokens(prefix.as_bytes(), true) + tokens(suffix.as_bytes(), true),
            "{prefix:?}"
        );
        // 本体の中身を変えても数は変わらない
        let other = [prefix, &"1".repeat(body.len()), suffix].concat();
        assert_eq!(
            tokens(other.as_bytes(), true),
            tokens(data.as_bytes(), true),
            "{prefix:?}"
        );
    }

    /// 本体を飛ばさない形では、`skip_bodies` の有無で数が変わらない。
    fn not_skipped(data: &str) {
        assert_eq!(
            tokens(data.as_bytes(), true),
            tokens(data.as_bytes(), false),
            "{data:?}"
        );
    }

    const BODY: &str = "0 0 0 0";
    const TAIL: &str = "\nendstream\nendobj\n";

    #[test]
    fn stream_bodies_are_skipped_from_the_right_place() {
        for (blanks, eol) in [
            ("", "\n"),
            ("", "\r\n"),
            ("", "\r"),
            ("  ", "\n"),
            (" \t", "\r\n"),
        ] {
            skipped(&stream_file(blanks, eol, BODY.len(), ""), BODY, TAIL);
        }
        // 後ろの見出しは本体の一部とみなさない
        let later = format!("{TAIL}2 0 obj\n[1 2]\nendobj\n");
        skipped(&stream_file("", "\n", BODY.len(), ""), BODY, &later);
    }

    #[test]
    fn strings_decide_whether_a_body_is_skipped() {
        let file = stream_file("", "\n", BODY.len(), "");
        // 閉じた文字列の後は飛ばす（括弧の中身の長さの偶奇も）
        skipped(&format!("(x) {file}"), BODY, TAIL);
        skipped(&format!("(xy) {file}"), BODY, TAIL);
        skipped(&format!("(a\\) b) {file}"), BODY, TAIL);
        skipped(&format!("(a(b)c) {file}"), BODY, TAIL);
        // 閉じていない文字列の中は飛ばさない（`\)` は閉じない。文字列の外の `\` は何もしない）
        not_skipped(&format!("(a\\) {file}{BODY}{TAIL}"));
        not_skipped(&format!("\\({file}{BODY}{TAIL}"));
        // 二重の `\\` の後の `)` は閉じる
        skipped(&format!("(a\\\\) {file}"), BODY, TAIL);
    }

    #[test]
    fn hidden_objects_in_bodies() {
        // 本体の中の見出しの後ろに `[` があれば、そこから数え直す
        let data = b"xx 1 0 obj [0 0]";
        assert_eq!(hidden_object(data, 0, data.len()), (7, 1));
        // 範囲の外の `[` は見ない
        let data = b"1 0 obj [";
        assert_eq!(hidden_object(data, 0, 8), (8, 1));
        // コメントの中の `[` は見ない
        let data = b"1 0 obj %x[0]\n";
        assert_eq!(hidden_object(data, 0, data.len()), (data.len(), 1));
        // 何も無ければ、そのまま終わりまで
        assert_eq!(hidden_object(b"abc", 0, 3), (3, 0));
    }

    #[test]
    fn hidden_object_tokens_are_counted_once() {
        // 本体の中に隠れた物が見つかったら、その見出しの前までを飛ばして数え直す
        let prefix = stream_file("", "\n", 15, "");
        let body = "xx 1 0 obj [0 0";
        let data = format!("{prefix}{body}{TAIL}");
        let from = prefix.len() + body.find("obj").unwrap();
        let expected = tokens(prefix.as_bytes(), true) + 1 + tokens(&data.as_bytes()[from..], true);
        assert_eq!(tokens(data.as_bytes(), true), expected);
    }

    /// 本体の先に endstream が無ければ、本体の値も数える。上限は数えた数でちょうど・1つ超え。
    #[test]
    fn unskipped_body_values_are_counted() {
        let head = stream_file("", "\n", 100, "");
        let data = format!("{head}{}", "0 ".repeat(50));
        assert!(tokens(data.as_bytes(), true) >= tokens(head.as_bytes(), true) + 50);
        assert_eq!(
            tokens(data.as_bytes(), true),
            tokens(data.as_bytes(), false)
        );
        let n = tokens(data.as_bytes(), true);
        let limits = |max_values| Limits {
            max_values,
            ..Limits::default()
        };
        assert_eq!(file_values(data.as_bytes(), &limits(n)), Ok(n));
        assert_eq!(
            file_values(data.as_bytes(), &limits(n - 1)),
            Err(OpenError::TooLarge(Limit::Values))
        );
        // 先に endstream がある本体は飛ばす（比べる対象）
        let closed = format!("{head}{}{TAIL}", "0 ".repeat(50));
        assert!(tokens(closed.as_bytes(), true) < n);
    }

    /// ストリームの本体は数えない（画像の大きいファイルで、下見が遅くなり上限にも当たる）。
    #[test]
    fn object_values_skips_stream_bodies() {
        let body = "0 ".repeat(200);
        let data = format!("1 0 obj\n<< /Length 400 >>\nstream\n{body}\nendstream\nendobj\n");
        let limits = Limits {
            max_values: 30,
            ..Limits::default()
        };
        assert_eq!(object_values(data.as_bytes(), &limits), Ok(()));
    }

    /// 編集用の下見: 1つの物の値の数が上限ちょうどなら通り、1つ超えたら断る。最後の物は最後の endobj まで
    /// （後ろのゴミは数えない）で、途中の物は次の見出しまで。
    #[test]
    fn object_values_limit_is_per_object_and_exact() {
        let big = "1 0 obj\n[0 0 0 0 0 0 0 0 0 0 0 0]\nendobj\n";
        let small = "2 0 obj\n[0 0]\nendobj\n";
        let junk = "0 ".repeat(200);
        let limits = |max_values| Limits {
            max_values,
            ..Limits::default()
        };
        // (全体, 一番大きい物の始まり, その終わり)。終わりは次の見出し・最後の endobj の後ろ
        let order = format!("{big}{small}");
        let last = format!("{small}{big}");
        for (data, from, to) in [
            (order.clone(), 4, order.find("obj\n[0 0]").unwrap()),
            (last.clone(), small.len() + 4, last.len()),
            (format!("{last}{junk}"), small.len() + 4, last.len()),
            (
                format!("{order}{junk}"),
                4,
                order.find("obj\n[0 0]").unwrap(),
            ),
        ] {
            let bytes = data.as_bytes();
            let n = tokens(&bytes[from..to], true);
            assert!(n > 12, "見出しと endobj の分も数える: {n}");
            assert_eq!(object_values(bytes, &limits(n)), Ok(()), "{data}");
            assert_eq!(
                object_values(bytes, &limits(n - 1)),
                Err(OpenError::TooLarge(Limit::Values)),
                "{data}"
            );
        }
    }
}
