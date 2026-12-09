//! 開く前の下見。展開量・展開率・画素数・入れ子・個数を数える。

use std::collections::{HashMap, HashSet};

use hayro_syntax::object::{
    Array as HArray, Dict as HDict, MaybeRef, Name as HName, Object as HObject, ObjectIdentifier,
    Stream as HStream,
};
use hayro_syntax::reader::{Reader, ReaderContext, ReaderExt};
use lopdf::{DecompressError, Dictionary, Document, Object, ObjectId, Stream, dictionary};

use super::counted::members;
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
    /// DCT・JBIG2。展開しないで手前で止める。
    Image,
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
        let image = matches!(filter, Filter::Image | Filter::Ccitt | Filter::Jpx);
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
}

const WINDOW: usize = 32 * 1024;

impl Meter<'_> {
    fn add(&mut self, len: usize) -> Result<(), OpenError> {
        if len > self.limits.max_stream_bytes {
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
            if matches!(filter, Filter::Image | Filter::Ccitt | Filter::Jpx) {
                if matches!(filter, Filter::Jpx) {
                    self.jpx(&data)?;
                }
                return Ok(data);
            }
            data = match decode(*filter, data, self.limits.max_stream_bytes) {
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
        Filter::Ccitt | Filter::Image | Filter::Jpx | Filter::Crypt => return Ok(data),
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
        b"DCTDecode" | b"DCT" | b"JBIG2Decode" => Filter::Image,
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

    let mut meter = Meter { limits, total: 0 };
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
        let data = meter.expand(&chain.filters, &stream.content)?;
        sizes.insert(id, data.len());
        if name_is(doc, dict, b"Subtype", b"Form") {
            forms.insert(id, invoked_forms(doc, dict, &data));
        }
    }

    let mut heights = HashMap::new();
    for &id in forms.keys() {
        form_height(id, 1, &forms, &mut heights, limits)?;
    }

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

/// フォームの内容が `Do` で呼ぶ XObject。
// shortcut: 名前の #xx と、親から受け継ぐ Resources は追わない（hayro の上限 50 は残る）。
// 内容を構文解析する所（PD-M1-2b）ができたらそこで数える
fn invoked_forms(doc: &Document, dict: &Dictionary, content: &[u8]) -> Vec<ObjectId> {
    let Some(xobjects) = value(doc, dict, b"Resources")
        .and_then(|r| r.as_dict().ok())
        .and_then(|r| value(doc, r, b"XObject"))
        .and_then(|x| x.as_dict().ok())
    else {
        return Vec::new();
    };
    let mut names = HashSet::new();
    let mut previous: &[u8] = b"";
    for token in content
        .split(|b| b.is_ascii_whitespace() || *b == 0)
        .filter(|t| !t.is_empty())
    {
        if token == b"Do"
            && let Some(slash) = previous.iter().rposition(|&b| b == b'/')
        {
            names.insert(&previous[slash + 1..]);
        }
        previous = token;
    }
    names
        .into_iter()
        .filter_map(|name| xobjects.get(name).ok()?.as_reference().ok())
        .collect()
}

/// `id` を `depth` 段目で呼んだときの、そこから下の段数。
fn form_height(
    id: ObjectId,
    depth: usize,
    forms: &HashMap<ObjectId, Vec<ObjectId>>,
    heights: &mut HashMap<ObjectId, usize>,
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
            for &child in forms.get(&id).into_iter().flatten() {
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
            if id.is_some_and(|id| !seen.insert(id)) {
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

/// hayro が読んだ文書の側でも測る。
pub(super) fn hayro(pdf: &hayro_syntax::Pdf, limits: &Limits) -> Result<(), OpenError> {
    if pdf.len() > limits.max_objects {
        return Err(OpenError::TooLarge(Limit::Objects));
    }
    if pdf.pages().len() > limits.max_pages {
        return Err(OpenError::TooLarge(Limit::Pages));
    }
    let mut meter = Meter { limits, total: 0 };
    let mut sizes = HashMap::new();
    for object in pdf.objects() {
        let HObject::Stream(stream) = object else {
            continue;
        };
        let dict = stream.dict();
        let chain = hayro_chain(dict)?;
        let size = |a: &[u8], b: &[u8]| dict.get::<u32>(a).max(dict.get::<u32>(b));
        let width = size(b"W", b"Width").unwrap_or(0);
        let height = size(b"H", b"Height").unwrap_or(0);
        meter.image(width.into(), height.into(), chain.ccitt)?;
        let data = meter.expand(&chain.filters, &stream.raw_data())?;
        sizes.insert(stream.obj_id(), data.len());
    }
    hayro_pages(pdf, &sizes, limits)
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
    for at in 0..data.len() {
        let rest = data.get(at..).unwrap_or_default();
        if object_keyword(data, at) {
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
        if let [digit, b' ', b'n' | b'f', b' ' | b'\r' | b'\n', ..] = rest
            && digit.is_ascii_digit()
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
/// 上書きされた定義や他のストリームの中に隠した物も数える。
// shortcut: 暗号化した物の中身と、間接参照の /Filter は測れない。要るなら読み込みを別プロセスにする
/// `values` はここまでに数えた値の数。オブジェクトストリームの中の値を足して返す。
pub(super) fn raw(data: &[u8], limits: &Limits, mut values: usize) -> Result<usize, OpenError> {
    let mut meter = Meter { limits, total: 0 };
    let mut read = 0usize;
    let ctx = ReaderContext::dummy();
    // ストリームは後ろに endstream が要る。最後のものより先は読ませない（探し直しが二乗になる）。
    const END: &[u8] = b"endstream";
    let end = data.windows(END.len()).rposition(|w| w == END);
    let data = data
        .get(..end.map_or(0, |at| at + END.len()))
        .unwrap_or_default();
    for (at, pair) in data.windows(2).enumerate() {
        if pair != b"<<" {
            continue;
        }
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
        // 展開の失敗は、使われていない古い定義や壊れた切れ端でも起きるので見逃す。
        match meter.expand(&chain.filters, &stream.raw_data()) {
            Ok(plain) => {
                if let Some(first) = stream.dict().get::<i64>(b"First") {
                    let left = limits.max_values.saturating_sub(values);
                    values = values.saturating_add(members(&plain, first, left)?.0);
                }
            }
            Err(e @ OpenError::TooLarge(_)) => return Err(e),
            Err(_) => {}
        }
    }
    Ok(values)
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
            if at == start && last_end.is_some_and(|last| start <= last) {
                let rest = data.get(start..).unwrap_or_default();
                let end = rest.windows(END.len()).position(|w| w == END);
                let end = end.unwrap_or(0).min(length.unwrap_or(usize::MAX));
                let (stop, hidden) = hidden_object(data, start, start + end);
                count = count.saturating_add(hidden);
                (depth, comment, escaped, run) = (0, false, false, false);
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
        let Some(&b) = data.get(at) else { break };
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

/// ファイルに直接書かれた値の下見。
pub(super) fn file_values(data: &[u8], limits: &Limits) -> Result<usize, OpenError> {
    let count = tokens(data, true);
    if count > limits.max_values {
        return Err(OpenError::TooLarge(Limit::Values));
    }
    Ok(count)
}
