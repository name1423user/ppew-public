//! 既存の PDF に部分化したフォントを足す土台（PD-M1-7a、D-120）。文字の編集・OCR の文字の層・フォームの見た目で共用する。
//!
//! フォントのバイト列は呼び出し側が渡す（ファイルもネットワークも読まない）。文字の配置は ppew-core の仕事で、
//! ここは文字 → グリフ ID の対応・部分化・追記する物の組み立てだけ。
//!
//! 輪郭は TrueType（glyf）と OpenType/CFF（OTTO。CIDFontType0・FontFile3）、コレクション（.ttc）は番号で1書体を選ぶ（D-141）。
//! 限界（上げるとき）: CFF2・可変の CFF は断る。
//! `/Resources`（間接参照・親から引き継ぐ物も）はページごとの写しを作って足すので、ほかのページの辞書は変えない。
//! 内容は元の内容の後ろに足す（元の `q`/`Q` が崩れていると効果が崩れる）。

use std::collections::BTreeMap;

use lopdf::{Dictionary, IncrementalDocument, Object, Stream, dictionary};
use subsetter::GlyphRemapper;

use crate::load::{Limits, guard, open_for_edit, open_lopdf};
use crate::save::SaveError;

/// 部分化したフォント。`ABCDEF+名前` の名前で、使う文字のグリフだけを持つ。
#[derive(Debug, Clone)]
pub struct EmbeddedFont {
    /// `ABCDEF+名前`。
    pub base_font: String,
    /// 部分化したフォント（TrueType または OpenType/CFF。PDF の埋め込み専用。他では使えない）。
    pub data: Vec<u8>,
    /// `data` が CFF の輪郭（OTTO）か。
    cff: bool,
    /// 文字 → CID（部分化後のグリフ ID）。
    chars: BTreeMap<char, u16>,
    /// (CID, 幅 1/1000 em)。
    widths: Vec<(u16, i64)>,
    bbox: [i64; 4],
    ascent: i64,
    descent: i64,
}

impl EmbeddedFont {
    /// ページの /Font に入れる名前（`/` なし）。接頭辞が文書内で重ならない限り重ならない。
    pub fn resource_name(&self) -> String {
        format!("F{}", self.base_font.get(..6).unwrap_or_default())
    }

    /// 1文字の送り幅（1/1000 em）。部分化に含めなかった文字は `None`。
    pub fn advance(&self, c: char) -> Option<i64> {
        let cid = self.chars.get(&c)?;
        let i = self.widths.binary_search_by_key(cid, |(c, _)| *c).ok()?;
        Some(self.widths[i].1)
    }

    /// 内容ストリームの文字列表示 `<CID の16進> Tj`。部分化に含めなかった文字は `NoGlyph`。
    pub fn show(&self, text: &str) -> Result<String, SaveError> {
        let mut hex = String::new();
        for c in text.chars() {
            let cid = self.chars.get(&c).ok_or(SaveError::NoGlyph(c))?;
            hex.push_str(&format!("{cid:04X}"));
        }
        Ok(format!("<{hex}> Tj"))
    }
}

fn be16(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(o..o + 2)?.try_into().ok()?))
}
fn be32(d: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_be_bytes(d.get(o..o + 4)?.try_into().ok()?) as usize)
}
fn be16s(d: &[u8], o: usize) -> Option<i64> {
    be16(d, o).map(|v| i64::from(v as i16))
}

fn table<'a>(font: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    table_at(font, 0, tag)
}

/// `dir` はフォントの表の一覧の位置（.ttc では `ttc_dir` で求める。表の位置はファイル先頭から）。
fn table_at<'a>(font: &'a [u8], dir: usize, tag: &[u8; 4]) -> Option<&'a [u8]> {
    for i in 0..usize::from(be16(font, dir + 4)?) {
        let r = dir + 12 + 16 * i;
        if font.get(r..r + 4)? == tag {
            let off = be32(font, r + 8)?;
            return font.get(off..off.checked_add(be32(font, r + 12)?)?);
        }
    }
    None
}

/// `index` 番目の書体の表の一覧の位置。.ttc でなければ 0 番だけ。
fn ttc_dir(font: &[u8], index: u32) -> Option<usize> {
    if font.starts_with(b"ttcf") {
        let n = be32(font, 8)?;
        let i = usize::try_from(index).ok().filter(|&i| i < n)?;
        be32(font, 12 + 4 * i)
    } else {
        (index == 0).then_some(0)
    }
}

/// Unicode の cmap の部分表（形式 12 を優先、無ければ 4）。
fn unicode_subtable(cmap: &[u8]) -> Option<&[u8]> {
    let mut best: Option<(u8, usize)> = None;
    for i in 0..usize::from(be16(cmap, 2)?) {
        let r = 4 + 8 * i;
        let (pid, eid) = (be16(cmap, r)?, be16(cmap, r + 2)?);
        let off = be32(cmap, r + 4)?;
        if !(pid == 0 || (pid == 3 && (eid == 1 || eid == 10))) {
            continue;
        }
        let rank = match be16(cmap, off)? {
            12 => 2,
            4 => 1,
            _ => continue,
        };
        if best.is_none_or(|(b, _)| rank > b) {
            best = Some((rank, off));
        }
    }
    cmap.get(best?.1..)
}

fn glyph_of(sub: &[u8], c: char) -> Option<u16> {
    let c = c as u32;
    let gid = match be16(sub, 0)? {
        12 => {
            let mut found = None;
            for g in 0..be32(sub, 12)? {
                let o = 16 + 12 * g;
                let (s, e) = (be32(sub, o)? as u32, be32(sub, o + 4)? as u32);
                if (s..=e).contains(&c) {
                    found = Some((be32(sub, o + 8)? as u32).checked_add(c - s)?);
                    break;
                }
            }
            u16::try_from(found?).ok()?
        }
        4 => {
            let c = u16::try_from(c).ok()?;
            let seg2 = usize::from(be16(sub, 6)?);
            let (end, start) = (14, 16 + seg2);
            let (delta, range) = (16 + 2 * seg2, 16 + 3 * seg2);
            let mut gid = None;
            for i in (0..seg2).step_by(2) {
                if c > be16(sub, end + i)? {
                    continue;
                }
                let s = be16(sub, start + i)?;
                if c >= s {
                    let d = be16(sub, delta + i)?;
                    let ro = usize::from(be16(sub, range + i)?);
                    gid = if ro == 0 {
                        Some(c.wrapping_add(d))
                    } else {
                        let g = be16(sub, range + i + ro + 2 * usize::from(c - s))?;
                        (g != 0).then_some(g.wrapping_add(d))
                    };
                }
                break;
            }
            gid?
        }
        _ => return None,
    };
    (gid != 0).then_some(gid)
}

/// 異体字の指定と絵文字の連結（単独では描かない字）。
pub(crate) fn is_selector(c: char) -> bool {
    matches!(c, '\u{200D}' | '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
}

/// `text` のうち `font` に無い字を見た目用に置き換える: 異体字の指定（と絵文字の連結）は落として
/// もとの字を描き、ほかは「〓」。フォントが読めなければそのまま（部分化が断る）。
pub(crate) fn drawable(font: &[u8], text: &str) -> String {
    let Some(sub) = ttc_dir(font, 0)
        .and_then(|dir| table_at(font, dir, b"cmap"))
        .and_then(unicode_subtable)
    else {
        return text.to_string();
    };
    text.chars()
        .filter(|&c| !is_selector(c))
        .map(|c| if glyph_of(sub, c).is_some() { c } else { '〓' })
        .collect()
}

/// 文字から作る6文字の大文字の接頭辞（同じ文字の集まりなら同じ）。
fn tag(chars: &BTreeMap<char, u16>) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for c in chars.keys() {
        h = (h ^ u64::from(*c as u32)).wrapping_mul(0x100000001b3);
    }
    (0..6)
        .map(|_| {
            let l = char::from(b'A' + (h % 26) as u8);
            h /= 26;
            l
        })
        .collect()
}

/// `font`（TrueType の .ttf。可変フォントは標準の太さ）から `text` の文字だけのグリフを持つ部分化フォントを作る。
/// `name` は PostScript 名（英数字と `-` だけ）。フォントに無い文字は `NoGlyph`、部分化できなければ `Font`。
pub fn embed_subset(font: &[u8], name: &str, text: &str) -> Result<EmbeddedFont, SaveError> {
    embed_weight(font, name, text, 400.0)
}

/// [`embed_subset`] の、OpenType/CFF・.ttc（`index` 番目の書体）も受ける版。
pub fn embed_subset_at(
    font: &[u8],
    index: u32,
    name: &str,
    text: &str,
) -> Result<EmbeddedFont, SaveError> {
    embed_face(font, index, name, text, 400.0)
}

/// `hmtx` の幅。長い項目（`metrics` 個）より後のグリフは最後の項目の幅。
fn long_advance(hmtx: &[u8], metrics: usize, gid: u16) -> Option<u16> {
    be16(hmtx, 4 * usize::from(gid).min(metrics.saturating_sub(1)))
}

/// [`embed_subset`] の太さ指定版。可変フォントは `wght` の位置に固定する（同梱の Noto Sans JP の既定は 100 の極細）。
pub(crate) fn embed_weight(
    font: &[u8],
    name: &str,
    text: &str,
    wght: f32,
) -> Result<EmbeddedFont, SaveError> {
    embed_face(font, 0, name, text, wght)
}

fn embed_face(
    font: &[u8],
    index: u32,
    name: &str,
    text: &str,
    wght: f32,
) -> Result<EmbeddedFont, SaveError> {
    let ok = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !ok
        || text.is_empty()
        || !(font.starts_with(&[0, 1, 0, 0])
            || font.starts_with(b"OTTO")
            || font.starts_with(b"ttcf"))
    {
        return Err(if text.is_empty() {
            SaveError::Invalid
        } else {
            SaveError::Font
        });
    }
    let dir = ttc_dir(font, index).ok_or(SaveError::Font)?;
    let sub = table_at(font, dir, b"cmap")
        .and_then(unicode_subtable)
        .ok_or(SaveError::Font)?;
    let mut remapper = GlyphRemapper::new();
    let mut chars = BTreeMap::new();
    let mut cids = Vec::new();
    for c in text.chars() {
        if chars.contains_key(&c) {
            continue;
        }
        let old = glyph_of(sub, c).ok_or(SaveError::NoGlyph(c))?;
        let cid = remapper.remap(old);
        chars.insert(c, cid);
        cids.push(cid);
    }
    // 壊れた元の表は、部分化で作り直される前に断る。
    let zero = |t: &[u8; 4], at| table_at(font, dir, t).and_then(|t| be16(t, at)) == Some(0);
    if zero(b"head", 18) || zero(b"hhea", 34) {
        return Err(SaveError::Font);
    }
    let coords = [(subsetter::Tag::new(b"wght"), wght)];
    let data = guard(|| {
        Ok(subsetter::subset_with_variations(
            font, index, &coords, &remapper,
        ))
    })
    .map_err(|_| SaveError::Font)?
    .map_err(|_| SaveError::Font)?;
    // 幅などは太さを固定した後の表から読む。

    let (head, hhea, hmtx) = (
        table(&data, b"head"),
        table(&data, b"hhea"),
        table(&data, b"hmtx"),
    );
    let (head, hhea, hmtx) = head
        .zip(hhea)
        .zip(hmtx)
        .map(|((a, b), c)| (a, b, c))
        .ok_or(SaveError::Font)?;
    let upm = i64::from(be16(head, 18).filter(|&u| u > 0).ok_or(SaveError::Font)?);
    let em = |v: i64| v * 1000 / upm;
    let metrics = usize::from(be16(hhea, 34).filter(|&n| n > 0).ok_or(SaveError::Font)?);
    let mut widths = Vec::new();
    for cid in cids {
        let adv = long_advance(hmtx, metrics, cid).ok_or(SaveError::Font)?;
        widths.push((cid, em(i64::from(adv))));
    }
    widths.sort_unstable();
    let g = |o| be16s(head, o).map(em).ok_or(SaveError::Font);
    let bbox = [g(36)?, g(38)?, g(40)?, g(42)?];
    let ascent = be16s(hhea, 4).map(em).ok_or(SaveError::Font)?;
    let descent = be16s(hhea, 6).map(em).ok_or(SaveError::Font)?;
    let cff = data.starts_with(b"OTTO");
    Ok(EmbeddedFont {
        base_font: format!("{}+{name}", tag(&chars)),
        data,
        cff,
        chars,
        widths,
        bbox,
        ascent,
        descent,
    })
}

fn to_unicode(font: &EmbeddedFont) -> String {
    let mut entries: Vec<_> = font.chars.iter().map(|(c, cid)| (*cid, *c)).collect();
    entries.sort_unstable();
    let mut out = String::from(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
         /CMapName /Adobe-Identity-UCS def /CMapType 2 def\n\
         1 begincodespacerange <0000> <FFFF> endcodespacerange\n",
    );
    for block in entries.chunks(100) {
        out.push_str(&format!("{} beginbfchar\n", block.len()));
        for (cid, c) in block {
            let u: String = c
                .encode_utf16(&mut [0; 2])
                .iter()
                .map(|w| format!("{w:04X}"))
                .collect();
            out.push_str(&format!("<{cid:04X}> <{u}>\n"));
        }
        out.push_str("endbfchar\n");
    }
    out.push_str("endcmap end end");
    out
}

fn flate(dict: Dictionary, data: Vec<u8>) -> Stream {
    let mut s = Stream::new(dict, data);
    let _ = s.compress(); // 失敗しても圧縮しないまま足せる
    s
}

/// `id` が配列でなく直接ファイルに書かれたストリームか（編集用の文書は他の物を持たないので、元のバイト列で見る）。
fn is_plain_stream(data: &[u8], id: lopdf::ObjectId) -> bool {
    let key = format!("{} {} obj", id.0, id.1).into_bytes();
    let mut at = data
        .windows(key.len())
        .enumerate()
        .filter(|(i, w)| *w == key && (*i == 0 || data[i - 1].is_ascii_whitespace()));
    let Some((i, _)) = at.next_back() else {
        return false;
    };
    data[i + key.len()..]
        .iter()
        .find(|b| !b.is_ascii_whitespace())
        == Some(&b'<')
}

/// 部分化フォントの一式（Type0・CIDFont・FontDescriptor・埋め込み・ToUnicode）を足し、Type0 の ID を返す。
pub(crate) fn add_objects(new: &mut lopdf::Document, font: &EmbeddedFont) -> lopdf::ObjectId {
    let file_dict = if font.cff {
        dictionary! { "Subtype" => "OpenType" }
    } else {
        dictionary! { "Length1" => font.data.len() as i64 }
    };
    let file = new.add_object(flate(file_dict, font.data.clone()));
    let [x1, y1, x2, y2] = font.bbox;
    let descriptor = new.add_object(dictionary! {
        "Type" => "FontDescriptor",
        "FontName" => Object::Name(font.base_font.clone().into_bytes()),
        "Flags" => 4,
        "FontBBox" => vec![x1.into(), y1.into(), x2.into(), y2.into()],
        "ItalicAngle" => 0,
        "Ascent" => font.ascent,
        "Descent" => font.descent,
        "CapHeight" => font.ascent,
        "StemV" => 80,
    });
    if let Ok(d) = new.get_dictionary_mut(descriptor) {
        d.set(if font.cff { "FontFile3" } else { "FontFile2" }, file);
    }
    let w: Vec<Object> = font
        .widths
        .iter()
        .flat_map(|(cid, w)| [Object::from(i64::from(*cid)), vec![Object::from(*w)].into()])
        .collect();
    let base = Object::Name(font.base_font.clone().into_bytes());
    let cid_font = new.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => if font.cff { "CIDFontType0" } else { "CIDFontType2" },
        "BaseFont" => base.clone(),
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::string_literal("Adobe"),
            "Ordering" => Object::string_literal("Identity"),
            "Supplement" => 0,
        },
        "FontDescriptor" => descriptor,
        "DW" => 1000,
        "W" => w,
    });
    if !font.cff
        && let Ok(d) = new.get_dictionary_mut(cid_font)
    {
        d.set("CIDToGIDMap", "Identity");
    }
    let unicode = new.add_object(flate(Dictionary::new(), to_unicode(font).into_bytes()));
    new.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type0",
        "BaseFont" => base,
        "Encoding" => "Identity-H",
        "DescendantFonts" => vec![cid_font.into()],
        "ToUnicode" => unicode,
    })
}

/// `data`（PDF）の `page` に部分化フォントを足し、`content`（そのフォントを `/<resource_name> サイズ Tf` で使う内容ストリームの断片）を
/// ページの内容の後ろに足した新しいバイト列を返す。先頭の `data.len()` バイトは `data` と同じ。
pub fn append_font(
    data: &[u8],
    page: usize,
    font: &EmbeddedFont,
    content: &[u8],
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    append_replacing(data, page, font, content, None, limits)
}

/// [`append_font`] に加え、`original` があればページの元の内容をそのバイト列に差し替える（新しい版のストリームを足すだけで、元のバイト列は変えない）。
pub(crate) fn append_replacing(
    data: &[u8],
    page: usize,
    font: &EmbeddedFont,
    content: &[u8],
    original: Option<&[u8]>,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    guard(|| Ok(append(data, page, font, content, original, limits))).map_err(SaveError::from)?
}

/// ページの `/Resources` の写し。間接参照をたどり、無ければ親から引き継ぐ。
fn page_resources(doc: &lopdf::Document, page: lopdf::ObjectId) -> Option<Dictionary> {
    let mut id = page;
    // 親子の輪で回り続けないように、深さを限る。
    for _ in 0..64 {
        let node = doc.get_dictionary(id).ok()?;
        if let Ok(r) = node.get(b"Resources") {
            return doc.dereference(r).ok()?.1.as_dict().ok().cloned();
        }
        id = node.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

fn append(
    data: &[u8],
    page: usize,
    font: &EmbeddedFont,
    content: &[u8],
    original: Option<&[u8]>,
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    if !data.starts_with(b"%PDF-") {
        return Err(SaveError::Unsupported);
    }
    let doc = open_for_edit(data, limits)?;
    if doc.xref_recovery.is_some() {
        return Err(SaveError::Unsupported);
    }
    if page >= limits.max_pages {
        return Err(SaveError::NoPage);
    }
    let page_id = doc.page_iter().nth(page).ok_or(SaveError::NoPage)?;
    // `doc` はページの木だけなので、`/Resources` の行き先は全部を読んだ方で引く。
    let full = open_lopdf(data, "", limits)?;
    let mut res = page_resources(&full, page_id).ok_or(SaveError::Unsupported)?;
    let mut fonts = match res.get(b"Font") {
        Ok(f) => full
            .dereference(f)
            .and_then(|(_, f)| f.as_dict())
            .map_err(|_| SaveError::Unsupported)?
            .clone(),
        Err(_) => Dictionary::new(),
    };
    let mut inc = IncrementalDocument::create_from(data.to_vec(), doc);
    let new = &mut inc.new_document;
    let type0 = add_objects(new, font);
    let stream = new.add_object(flate(Dictionary::new(), content.to_vec()));
    let orig = original.map(|o| {
        inc.new_document
            .add_object(flate(Dictionary::new(), o.to_vec()))
    });
    inc.opt_clone_object_to_new_document(page_id)
        .map_err(|_| SaveError::Unsupported)?;
    let page = inc
        .new_document
        .get_dictionary_mut(page_id)
        .map_err(|_| SaveError::Unsupported)?;
    let contents = match page.get(b"Contents").ok().cloned() {
        _ if orig.is_some() => {
            let o = orig.unwrap_or(stream);
            vec![o.into(), stream.into()].into()
        }
        None => Object::Reference(stream),
        Some(Object::Reference(id)) if is_plain_stream(data, id) => {
            vec![id.into(), stream.into()].into()
        }
        Some(Object::Array(mut a)) => {
            a.push(stream.into());
            a.into()
        }
        Some(_) => return Err(SaveError::Unsupported),
    };
    // 共有している辞書は書き換えず、このページだけの写しに字形を足す。
    fonts.set(font.resource_name(), type0);
    res.set("Font", fonts);
    page.set("Resources", res);
    page.set("Contents", contents);
    let mut out = Vec::with_capacity(data.len() + font.data.len() + 4096);
    inc.save_to(&mut out).map_err(|_| SaveError::Unsupported)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 形式 4: 'A'..='C' は idDelta で GID 5..=7、'x'(0x78) は idRangeOffset 経由で GID 9。
    #[test]
    fn cmap_format4_lookup() {
        let mut t: Vec<u8> = Vec::new();
        let w = |t: &mut Vec<u8>, v: u16| t.extend(v.to_be_bytes());
        // format, length, language, segCountX2, searchRange, entrySelector, rangeShift
        for v in [4, 0, 0, 6, 0, 0, 0] {
            w(&mut t, v);
        }
        for v in [0x43, 0x78, 0xFFFF] {
            w(&mut t, v); // endCode
        }
        w(&mut t, 0); // reservedPad
        for v in [0x41, 0x78, 0xFFFF] {
            w(&mut t, v); // startCode
        }
        for v in [5u16.wrapping_sub(0x41), 0, 1] {
            w(&mut t, v); // idDelta
        }
        for v in [0, 4, 0] {
            w(&mut t, v); // idRangeOffset（2 つ目は glyphIdArray の先頭を指す）
        }
        w(&mut t, 9); // glyphIdArray
        assert_eq!(glyph_of(&t, 'A'), Some(5));
        assert_eq!(glyph_of(&t, 'C'), Some(7));
        assert_eq!(glyph_of(&t, 'x'), Some(9));
        assert_eq!(glyph_of(&t, 'D'), None);
        assert_eq!(glyph_of(&t, '日'), None);
    }

    /// 形式 12: GID の加算があふれる表でも panic せず None。
    #[test]
    fn cmap_format12_overflow_is_none() {
        let table = |gid: u32| {
            let mut t: Vec<u8> = vec![0, 12, 0, 0];
            for v in [0u32, 0, 1, 0x41, 0x50, gid] {
                t.extend(v.to_be_bytes());
            }
            t
        };
        assert_eq!(glyph_of(&table(5), 'C'), Some(7));
        assert_eq!(glyph_of(&table(u32::MAX), 'A'), None); // 加算は 0 でも u16 に入らない
        assert_eq!(glyph_of(&table(u32::MAX), 'C'), None); // 足すとあふれる
    }

    static NOTO: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

    fn off_of(font: &[u8], tag: &[u8; 4]) -> usize {
        table(font, tag).map_or(0, |t| t.as_ptr() as usize - font.as_ptr() as usize)
    }

    #[test]
    fn signed_reads_keep_sign_and_value() {
        assert_eq!(be16s(&[0xFF, 0xFE], 0), Some(-2));
        assert_eq!(be16s(&[0, 5], 0), Some(5));
        assert_eq!(be16s(&[0, 5], 1), None);
    }

    #[test]
    fn resource_name_is_f_plus_the_prefix() {
        let f = embed_subset(NOTO, "N", "a").unwrap();
        assert_eq!(f.resource_name(), format!("F{}", &f.base_font[..6]));
        assert_eq!(f.resource_name().len(), 7);
    }

    /// 部分表の見出しだけの cmap。`recs` は (platform, encoding, 形式)。表 k は先頭 u16 が形式、次が k。
    fn cmap_of(recs: &[(u16, u16, u16)]) -> Vec<u8> {
        let mut t: Vec<u8> = vec![0, 0];
        t.extend((recs.len() as u16).to_be_bytes());
        let base = 4 + 8 * recs.len();
        for (k, (p, e, _)) in recs.iter().enumerate() {
            t.extend(p.to_be_bytes());
            t.extend(e.to_be_bytes());
            t.extend(((base + 4 * k) as u32).to_be_bytes());
        }
        for (k, (_, _, f)) in recs.iter().enumerate() {
            t.extend(f.to_be_bytes());
            t.extend((k as u16).to_be_bytes());
        }
        t
    }

    /// 選ばれた部分表の (形式, 何番目か)。選ばれなければ None。
    fn chosen(recs: &[(u16, u16, u16)]) -> Option<(u16, u16)> {
        let t = cmap_of(recs);
        let s = unicode_subtable(&t)?;
        Some((be16(s, 0)?, be16(s, 2)?))
    }

    #[test]
    fn unicode_subtable_picks_by_platform_encoding_and_format() {
        // 受け入れる組み合わせ
        assert_eq!(chosen(&[(0, 3, 4)]), Some((4, 0)));
        assert_eq!(chosen(&[(3, 1, 4)]), Some((4, 0)));
        assert_eq!(chosen(&[(3, 10, 12)]), Some((12, 0)));
        assert_eq!(chosen(&[(0, 4, 12)]), Some((12, 0)));
        // 断る組み合わせ
        assert_eq!(chosen(&[(3, 0, 4)]), None);
        assert_eq!(chosen(&[(1, 1, 4)]), None);
        assert_eq!(chosen(&[(1, 10, 12)]), None);
        assert_eq!(chosen(&[(2, 1, 4)]), None);
        // 形式 4 と 12 以外は使わない
        assert_eq!(chosen(&[(3, 1, 6)]), None);
        // 形式 12 が先でも後でも 12 を選び、同じ形式なら先のもの
        assert_eq!(chosen(&[(3, 1, 4), (3, 10, 12)]), Some((12, 1)));
        assert_eq!(chosen(&[(3, 10, 12), (3, 1, 4)]), Some((12, 0)));
        assert_eq!(chosen(&[(3, 1, 4), (0, 3, 4)]), Some((4, 0)));
        assert_eq!(chosen(&[(3, 10, 12), (0, 4, 12)]), Some((12, 0)));
        // 受け入れない表の後ろの表を見落とさない
        assert_eq!(chosen(&[(1, 0, 4), (3, 1, 4)]), Some((4, 1)));
    }

    /// 形式 4 の idRangeOffset 経由で、区間の先頭より後ろの文字も順に引ける。
    #[test]
    fn cmap_format4_range_offset_steps_per_character() {
        let mut t: Vec<u8> = Vec::new();
        let w = |t: &mut Vec<u8>, v: u16| t.extend(v.to_be_bytes());
        for v in [4, 0, 0, 4, 0, 0, 0] {
            w(&mut t, v);
        }
        for v in [0x7A, 0xFFFF] {
            w(&mut t, v);
        }
        w(&mut t, 0);
        for v in [0x78, 0xFFFF] {
            w(&mut t, v);
        }
        for v in [0, 1] {
            w(&mut t, v);
        }
        for v in [4, 0] {
            w(&mut t, v);
        }
        for v in [9, 10, 11] {
            w(&mut t, v);
        }
        assert_eq!(glyph_of(&t, 'x'), Some(9));
        assert_eq!(glyph_of(&t, 'y'), Some(10));
        assert_eq!(glyph_of(&t, 'z'), Some(11));
    }

    #[test]
    fn tag_is_pinned_to_the_chars() {
        let m = |s: &str| s.chars().map(|c| (c, 0)).collect::<BTreeMap<char, u16>>();
        assert_eq!(tag(&m("a")), "YUBFQQ");
        assert_eq!(tag(&m("ab")), "ERTCFZ");
        assert_eq!(tag(&m("ba")), tag(&m("ab")));
    }

    #[test]
    fn metrics_of_the_real_font_are_pinned() {
        let f = embed_subset(NOTO, "N", "a").unwrap();
        assert_eq!(f.advance('a'), Some(563));
        assert_eq!(f.bbox, [-991, -1050, 2930, 1810]);
        assert_eq!((f.ascent, f.descent), (1160, -288));
    }

    fn patched(table_tag: &[u8; 4], at: usize, v: u16) -> Vec<u8> {
        let mut font = NOTO.to_vec();
        let o = off_of(&font, table_tag) + at;
        font[o..o + 2].copy_from_slice(&v.to_be_bytes());
        font
    }

    #[test]
    fn zero_units_per_em_or_zero_metrics_is_a_font_error() {
        assert_eq!(
            embed_subset(&patched(b"head", 18, 0), "N", "a").unwrap_err(),
            SaveError::Font
        );
        assert_eq!(
            embed_subset(&patched(b"hhea", 34, 0), "N", "a").unwrap_err(),
            SaveError::Font
        );
    }

    /// 長さの少ない hmtx（numberOfHMetrics が少ない）では、最後の長い項目の幅を使う。
    #[test]
    fn advance_past_the_long_metrics_uses_the_last_one() {
        let hmtx = [0, 10, 0, 0, 0, 20, 0, 0, 0, 7, 0, 8];
        assert_eq!(long_advance(&hmtx, 2, 0), Some(10));
        assert_eq!(long_advance(&hmtx, 2, 1), Some(20));
        assert_eq!(long_advance(&hmtx, 2, 2), Some(20));
    }
}
