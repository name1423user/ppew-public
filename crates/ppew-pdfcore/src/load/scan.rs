//! 開く前の下見。展開量・展開率・画素数・入れ子・個数を数える。

use std::collections::{HashMap, HashSet};

use hayro_syntax::object::{Array as HArray, Dict as HDict, Object as HObject, Stream as HStream};
use hayro_syntax::reader::{Reader, ReaderContext, ReaderExt};
use lopdf::{DecompressError, Dictionary, Document, Object, ObjectId, Stream, dictionary};

use super::{Limit, Limits, OpenError};

/// 1段のフィルタ。名前の対応は hayro-syntax の `Filter::from_name` に合わせる。
#[derive(Debug, Clone, Copy)]
enum Filter {
    Flate,
    Lzw { early_change: bool },
    Ascii85,
    AsciiHex,
    RunLength,
    Image,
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
        if filters.len() > Stream::MAX_FILTERS {
            return Err(OpenError::Invalid);
        }
        let mut data = raw.to_vec();
        if filters.is_empty() {
            self.add(data.len())?;
        }
        for (i, filter) in filters.iter().enumerate() {
            let last = i + 1 == filters.len();
            if matches!(filter, Filter::Image) {
                // 画像の後ろにまだ展開があるものは測れないので開かない。
                return if last {
                    Ok(data)
                } else {
                    Err(OpenError::Invalid)
                };
            }
            data = match decode(*filter, data, self.limits.max_stream_bytes) {
                Ok(out) => out,
                Err(lopdf::Error::Decompress(DecompressError::MemoryLimitExceeded { .. })) => {
                    return Err(OpenError::TooLarge(Limit::Stream));
                }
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

    fn image(&self, width: u64, height: u64) -> Result<(), OpenError> {
        if width.saturating_mul(height) > self.limits.max_image_pixels {
            return Err(OpenError::TooLarge(Limit::ImagePixels));
        }
        Ok(())
    }
}

/// 1段を上限つきで展開する。展開は lopdf に任せる。
fn decode(filter: Filter, data: Vec<u8>, limit: usize) -> Result<Vec<u8>, lopdf::Error> {
    let (name, content, extra) = match filter {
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
        Filter::Ascii85 => ("ASCII85Decode", data, 0),
        Filter::AsciiHex => ("ASCIIHexDecode", data, 0),
        Filter::RunLength => ("RunLengthDecode", data, 0),
        Filter::Image => return Ok(data),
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

fn filter_of(name: &[u8], early_change: bool) -> Option<Filter> {
    Some(match name {
        b"FlateDecode" | b"Fl" => Filter::Flate,
        b"LZWDecode" | b"LZW" => Filter::Lzw { early_change },
        b"ASCII85Decode" | b"A85" => Filter::Ascii85,
        b"ASCIIHexDecode" | b"AHx" => Filter::AsciiHex,
        b"RunLengthDecode" | b"RL" => Filter::RunLength,
        b"CCITTFaxDecode" | b"CCF" | b"DCTDecode" | b"DCT" | b"JBIG2Decode" | b"JPXDecode" => {
            Filter::Image
        }
        // hayro は知らない名前と Crypt を飛ばす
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

/// 値の配列版（単体なら1個の並び）。
fn list<'a>(doc: &'a Document, object: Option<&'a Object>) -> Vec<Option<&'a Object>> {
    match object {
        Some(Object::Array(a)) => a
            .iter()
            .map(|o| doc.dereference(o).ok().map(|(_, o)| o))
            .collect(),
        other => vec![other],
    }
}

/// lopdf の辞書からフィルタの並びと CCITT の列数を読む。
fn filters_of(doc: &Document, dict: &Dictionary) -> Result<(Vec<Filter>, u64), OpenError> {
    // hayro は /F・/DP を /Filter・/DecodeParms より先に読む
    let names = list(
        doc,
        value(doc, dict, b"F").or_else(|| value(doc, dict, b"Filter")),
    );
    let params = list(
        doc,
        value(doc, dict, b"DP").or_else(|| value(doc, dict, b"DecodeParms")),
    );
    let mut filters = Vec::new();
    let mut columns = 0;
    for (i, name) in names.iter().enumerate() {
        let Some(name) = name.and_then(|n| n.as_name().ok()) else {
            continue;
        };
        let param = params.get(i).copied().flatten();
        let param = param.and_then(|p| p.as_dict().ok());
        let get = |key: &[u8]| param.and_then(|p| number(doc, p, key));
        let Some(filter) = filter_of(name, get(b"EarlyChange") != Some(0)) else {
            continue;
        };
        if matches!(name, b"CCITTFaxDecode" | b"CCF") {
            columns = get(b"Columns").unwrap_or(1728);
        }
        // 途中の段の予測器は数える側で再現しないので開かない。
        if i + 1 < names.len() && get(b"Predictor").is_some_and(|p| p > 1) {
            return Err(OpenError::Invalid);
        }
        filters.push(filter);
    }
    Ok((filters, columns))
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
        let (filters, columns) = filters_of(doc, dict)?;
        if name_is(doc, dict, b"Subtype", b"Image") {
            let width = number(doc, dict, b"Width").or_else(|| number(doc, dict, b"W"));
            let height = number(doc, dict, b"Height").or_else(|| number(doc, dict, b"H"));
            meter.image(width.unwrap_or(0).max(columns), height.unwrap_or(0))?;
        }
        let data = meter.expand(&filters, &stream.content)?;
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
            continue;
        }
        count += 1;
        if count > limits.max_pages {
            return Err(OpenError::TooLarge(Limit::Pages));
        }
        // hayro はページの内容をつないで持つので、同じストリームの繰り返しも足す。
        let total = contents(doc, dict)
            .iter()
            .filter_map(|id| sizes.get(id))
            .fold(0usize, |a, &b| a.saturating_add(b));
        if total > limits.max_stream_bytes {
            return Err(OpenError::TooLarge(Limit::Stream));
        }
    }
    if count == 0 {
        return Err(OpenError::Invalid);
    }
    Ok(())
}

/// ページの内容のストリーム（繰り返しもそのまま）。
fn contents(doc: &Document, page: &Dictionary) -> Vec<ObjectId> {
    let found = page
        .get(b"Contents")
        .ok()
        .and_then(|c| doc.dereference(c).ok());
    match found {
        Some((Some(id), Object::Stream(_))) => vec![id],
        Some((_, Object::Array(a))) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
        _ => Vec::new(),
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
    for object in pdf.objects() {
        let HObject::Stream(stream) = object else {
            continue;
        };
        let dict = stream.dict();
        let width = dict.get::<u32>(b"Width").or_else(|| dict.get(b"W"));
        let height = dict.get::<u32>(b"Height").or_else(|| dict.get(b"H"));
        if let (Some(w), Some(h)) = (width, height) {
            meter.image(w.into(), h.into())?;
        }
        measure(&mut meter, &stream)?;
    }
    Ok(())
}

/// hayro の読んだストリーム1本を、上限つきで展開してみる。
fn measure(meter: &mut Meter<'_>, stream: &HStream<'_>) -> Result<(), OpenError> {
    let early_change = stream
        .dict()
        .get::<HDict<'_>>(b"DecodeParms")
        .and_then(|p| p.get::<u8>(b"EarlyChange"))
        != Some(0);
    let filters: Vec<Filter> = stream
        .filters()
        .iter()
        .filter_map(|f| {
            use hayro_syntax::Filter as H;
            Some(match f {
                H::FlateDecode => Filter::Flate,
                H::LzwDecode => Filter::Lzw { early_change },
                H::Ascii85Decode => Filter::Ascii85,
                H::AsciiHexDecode => Filter::AsciiHex,
                H::RunLengthDecode => Filter::RunLength,
                H::CcittFaxDecode | H::DctDecode | H::Jbig2Decode | H::JpxDecode => Filter::Image,
                H::Crypt => return None,
            })
        })
        .collect();
    meter.expand(&filters, &stream.raw_data())?;
    Ok(())
}

/// どちらのパーサーも xref の項目の表を、オブジェクト数を数える前に作る。その前に、書かれた件数を断る。
/// 見るのは `trailer` の `/Size`、xref ストリーム（直下に `/W` と `/Size`。`/Type` はどちらも見ない）の
/// `/Size`、全 xref ストリームの `/Index` の件数（無ければ `/Size`）の合計。
// shortcut: 従来の xref 表の行は数えない（1行 20 バイトで入力の上限まで）。要るなら小節の見出しも足す
pub(super) fn declared(data: &[u8], limits: &Limits) -> Result<(), OpenError> {
    // 件数には、オブジェクトでない 0 番の項目が入る。
    let max = limits.max_objects.saturating_add(1) as u64;
    let over = Err(OpenError::TooLarge(Limit::Objects));
    let ctx = ReaderContext::dummy();
    let mut entries = 0u64;
    let mut read = 0usize;
    for at in 0..data.len() {
        let rest = data.get(at..).unwrap_or_default();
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
pub(super) fn raw(data: &[u8], limits: &Limits) -> Result<(), OpenError> {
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
        // 展開の失敗は、使われていない古い定義や壊れた切れ端でも起きるので見逃す。
        match measure(&mut meter, &stream) {
            Err(e @ OpenError::TooLarge(_)) => return Err(e),
            Err(e) if stream.filters().len() > Stream::MAX_FILTERS => return Err(e),
            _ => {}
        }
    }
    Ok(())
}
