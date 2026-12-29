//! 結合と分割（PD-M4-3b、AC-015）。[`PageDoc`] の上に作る。書き直し保存で、署名は無効になる。
//!
//! 結合（[`merge_with`]）:
//! - ページは入力の順にそのまま続く。リンク・しおりの名前つき移動先は、入力の中で明示の移動先
//!   （ページ参照の配列）に直してから持ち込むので、新しいページに張り直される。
//! - しおりは `MergeOptions::bookmarks` が真なら、入力ごとの親項目（題名は渡された名前）の下に入れ子で持ち込む。
//!   偽ならしおりは全部捨てる。
//! - 添付（/Names /EmbeddedFiles）は全部持ち込み、名前の表の鍵が重なれば `_2`… を付ける。
//! - フォームの欄は、最上位の欄名が先にあるものと同じなら `_2`・`_3` を付けて持ち込む。`keep_fields` が偽なら
//!   全入力の欄（と欄のウィジェット）を落とし、`MergeReport::dropped_fields` に最上位の欄の数を入れる。
//! - 入力のどれかに署名があれば、結果の `invalidates_signatures()` は真。
//!
//! 分割（[`split_ranges`]・[`split_every`]・[`split_by_bookmarks`]）: 出力は (提案ファイル名, 文書)。
//! 範囲は 0 始まりの半開区間。順序は指定のとおり、重なりは許す（同じページが複数の出力に入る）。
//! 空の範囲・範囲外は `OutOfRange`、範囲が0個は `NoPages`。
//!
//! 限界（shortcut）: 結合で持ち込まないもの — 入力のしおり以外の名前（/Names）・/Dests・/OpenAction・後の入力のページ番号の付け方・
//! 構造木。欄の /DA・/DR は最初の入力のものを使い、足りなければ後の入力のものを足すだけ（欄ごとの合成はしない）。
//! リンクの名前の張り直しは、間接参照の注釈と、直接または間接参照の /A だけ。しおりの合計の項目数は
//! 持ち込むときには数えない（開き直すときの上限は `outline` が見る）。

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};

use crate::attachments::safe_file_name;
use crate::load::{Limit, OpenError};
use crate::outline::{MAX_OUTLINE_ITEMS, decode_text};
use crate::pages::{PageDoc, PageError, name_tree, named_dests, shift};

/// 結合できる入力の数の上限。
pub const MAX_MERGE_INPUTS: usize = 256;
/// 分割の出力の数の上限。
pub const MAX_SPLIT_OUTPUTS: usize = 1_000;
/// 提案ファイル名に入れるしおりの題名の長さ（文字）。
const MAX_TITLE_CHARS: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergeOptions {
    /// 入力ごとの親項目の下にしおりを持ち込む。
    pub bookmarks: bool,
    /// 欄を持ち込む（偽なら欄を落とす）。
    pub keep_fields: bool,
}

impl Default for MergeOptions {
    fn default() -> Self {
        Self {
            bookmarks: true,
            keep_fields: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MergeReport {
    /// 落とした最上位の欄の数（`keep_fields` が偽のとき）。
    pub dropped_fields: usize,
    /// 名前の衝突で `_2` などを付けた最上位の欄の数。
    pub renamed_fields: usize,
}

/// しおりなし・欄ありで結合する。
pub fn merge(docs: &[&PageDoc]) -> Result<PageDoc, PageError> {
    let inputs: Vec<(&str, &PageDoc)> = docs.iter().map(|d| ("", *d)).collect();
    let opts = MergeOptions {
        bookmarks: false,
        ..MergeOptions::default()
    };
    merge_with(&inputs, &opts).map(|(d, _)| d)
}

/// `inputs`（(しおりの親項目の題名, 文書)）を順に結合する。入力数・合計ページ数・合計バイト（最初の入力の
/// `max_input_bytes`。結果を同じ上限で開き直せるように）を超えると Err。入力は変えない。
pub fn merge_with(
    inputs: &[(&str, &PageDoc)],
    opts: &MergeOptions,
) -> Result<(PageDoc, MergeReport), PageError> {
    for (_, d) in inputs {
        d.refuse_encrypted()?;
    }
    let Some((_, first)) = inputs.first() else {
        return Err(PageError::NoPages);
    };
    if inputs.len() > MAX_MERGE_INPUTS {
        return Err(OpenError::TooLarge(Limit::Objects).into());
    }
    let (pages, bytes) = inputs.iter().fold((0usize, 0usize), |(p, b), (_, d)| {
        (
            p.saturating_add(d.page_count()),
            b.saturating_add(d.input_bytes),
        )
    });
    if pages > first.limits.max_pages {
        return Err(OpenError::TooLarge(Limit::Pages).into());
    }
    if bytes > first.limits.max_input_bytes {
        return Err(OpenError::TooLarge(Limit::Input).into());
    }
    let mut report = MergeReport::default();
    let mut out: Option<PageDoc> = None;
    let mut parts: Vec<Part> = Vec::new();
    for (i, (name, src)) in inputs.iter().enumerate() {
        let mut p = (*src).clone();
        resolve_names(&mut p);
        let top = outline_top(&p.doc);
        if !opts.keep_fields {
            report.dropped_fields += drop_fields(&mut p);
        }
        let title = if name.is_empty() {
            format!("{}", i + 1)
        } else {
            (*name).to_string()
        };
        match out.as_mut() {
            None => {
                parts.push(Part {
                    title,
                    first_page: p.pages[0],
                    top,
                });
                out = Some(p);
            }
            Some(o) => {
                let base = o.next_base();
                let start = o.page_count();
                let all: Vec<usize> = (0..p.page_count()).collect();
                report.renamed_fields += o.insert_counting(start, &p, &all)?;
                let up = |id: ObjectId| (id.0 + base, id.1);
                parts.push(Part {
                    title,
                    first_page: o.pages[start],
                    top: top.map(|(f, l)| (up(f), up(l))),
                });
            }
        }
    }
    let Some(mut out) = out else {
        return Err(PageError::NoPages);
    };
    out.signed = inputs.iter().any(|(_, d)| d.signed);
    if opts.bookmarks {
        build_outline(&mut out, &parts)?;
    } else if let Ok(cat) = out.doc.catalog_mut() {
        cat.remove(b"Outlines");
    }
    Ok((out, report))
}

struct Part {
    title: String,
    first_page: ObjectId,
    /// その入力のしおりの最上位の最初と最後（結果の番号）。
    top: Option<(ObjectId, ObjectId)>,
}

/// 名前 → 移動先の配列。
type Names = HashMap<Vec<u8>, Vec<Object>>;

fn names_of(doc: &Document) -> Names {
    named_dests(doc)
        .into_iter()
        .filter_map(|(k, v)| Some((k, dest_array(doc, &v)?)))
        .collect()
}

/// 移動先の配列（または /D に配列を持つ辞書）。
fn dest_array(doc: &Document, v: &Object) -> Option<Vec<Object>> {
    let (_, v) = doc.dereference(v).ok()?;
    let arr = match v {
        Object::Dictionary(d) => doc.dereference(d.get(b"D").ok()?).ok()?.1,
        o => o,
    };
    arr.as_array().ok().cloned()
}

fn lookup(v: &Object, names: &Names) -> Option<Object> {
    match v {
        Object::Name(n) | Object::String(n, _) => names.get(n).map(|a| Object::Array(a.clone())),
        _ => None,
    }
}

/// リンク・しおりの名前つき移動先を、明示の移動先に直す（持ち込んだ先に名前の表が無いので）。
fn resolve_names(p: &mut PageDoc) {
    let names = names_of(&p.doc);
    if names.is_empty() {
        return;
    }
    let mut ids: Vec<ObjectId> = Vec::new();
    for &pg in &p.pages {
        for a in p.annots(pg).unwrap_or_default() {
            if let Object::Reference(r) = a {
                ids.push(r);
            }
        }
    }
    ids.extend(p.outline_ids().unwrap_or_default());
    for id in ids {
        fix_item(&mut p.doc, id, &names);
    }
}

fn fix_item(doc: &mut Document, id: ObjectId, names: &Names) {
    let Ok(d) = doc.get_dictionary(id) else {
        return;
    };
    let dest = d.get(b"Dest").ok().and_then(|v| lookup(v, names));
    let action = match d.get(b"A") {
        Ok(Object::Reference(r)) => Some(*r),
        _ => None,
    };
    if let Ok(d) = doc.get_dictionary_mut(id) {
        if let Some(a) = dest {
            d.set("Dest", a);
        }
        if let Ok(Object::Dictionary(a)) = d.get_mut(b"A") {
            fix_action(a, names);
        }
    }
    if let Some(r) = action
        && let Ok(a) = doc.get_dictionary_mut(r)
    {
        fix_action(a, names);
    }
}

fn fix_action(a: &mut Dictionary, names: &Names) {
    if matches!(a.get(b"S").and_then(Object::as_name), Ok(b"GoTo"))
        && let Some(arr) = a.get(b"D").ok().and_then(|v| lookup(v, names))
    {
        a.set("D", arr);
    }
}

fn outline_top(doc: &Document) -> Option<(ObjectId, ObjectId)> {
    let root = doc
        .dereference(doc.catalog().ok()?.get(b"Outlines").ok()?)
        .ok()?
        .1
        .as_dict()
        .ok()?;
    Some((
        root.get(b"First").ok()?.as_reference().ok()?,
        root.get(b"Last").ok()?.as_reference().ok()?,
    ))
}

/// /AcroForm の辞書と、最上位の欄（/Fields の参照）。
fn form_info(doc: &Document) -> Option<(Dictionary, Vec<ObjectId>)> {
    let form = doc
        .dereference(doc.catalog().ok()?.get(b"AcroForm").ok()?)
        .ok()?
        .1
        .as_dict()
        .ok()?
        .clone();
    let fields = form
        .get(b"Fields")
        .ok()
        .and_then(|f| doc.dereference(f).ok())
        .and_then(|(_, f)| f.as_array().ok())
        .map(|a| a.iter().filter_map(|o| o.as_reference().ok()).collect())
        .unwrap_or_default();
    Some((form, fields))
}

/// 欄（/AcroForm とウィジェットの注釈）を落とし、最上位の欄の数を返す。
fn drop_fields(p: &mut PageDoc) -> usize {
    let n = form_info(&p.doc).map_or(0, |(_, f)| f.len());
    if let Ok(cat) = p.doc.catalog_mut() {
        cat.remove(b"AcroForm");
    }
    for pg in p.pages.clone() {
        let Some(arr) = p.annots(pg) else { continue };
        let keep: Vec<Object> = arr
            .iter()
            .filter(|a| {
                !p.doc
                    .dereference(a)
                    .ok()
                    .and_then(|(_, o)| o.as_dict().ok())
                    .is_some_and(|d| {
                        matches!(d.get(b"Subtype").and_then(Object::as_name), Ok(b"Widget"))
                    })
            })
            .cloned()
            .collect();
        if keep.len() != arr.len()
            && let Ok(d) = p.doc.get_dictionary_mut(pg)
        {
            d.set("Annots", Object::Array(keep));
        }
    }
    n
}

/// `other`（番号を `base` ずらして `out` に取り込み済み）の欄と添付を `out` の目録に足す。名前を変えた欄の数を返す。
pub(crate) fn carry_over(
    out: &mut PageDoc,
    other: &Document,
    base: u32,
) -> Result<usize, PageError> {
    let mut renamed = 0;
    if let Some((dict, fields)) = form_info(other) {
        let mut dict = Object::Dictionary(dict);
        shift(&mut dict, base);
        let fields = fields.into_iter().map(|id| (id.0 + base, id.1)).collect();
        if let Object::Dictionary(dict) = dict {
            renamed = merge_forms(out, &[fields], &[dict])?;
        }
    }
    let mut add = embedded_files(other);
    if add.is_empty() {
        return Ok(renamed);
    }
    add.iter_mut().for_each(|(_, v)| shift(v, base));
    let mut all = embedded_files(&out.doc);
    let mut taken: HashSet<Vec<u8>> = all.iter().map(|(k, _)| k.clone()).collect();
    for (key, v) in add {
        let mut new = key.clone();
        let mut n = 2;
        while !taken.insert(new.clone()) {
            new = suffixed(&key, n);
            n += 1;
        }
        all.push((new, v));
    }
    all.sort_by(|a, b| a.0.cmp(&b.0));
    let mut names = names_dict(&out.doc).cloned().unwrap_or_default();
    let mut tree = Dictionary::new();
    tree.set(
        "Names",
        all.into_iter()
            .flat_map(|(k, v)| [Object::String(k, StringFormat::Hexadecimal), v])
            .collect::<Vec<_>>(),
    );
    names.set("EmbeddedFiles", tree);
    out.doc
        .catalog_mut()
        .map_err(|_| OpenError::Invalid)?
        .set("Names", names);
    Ok(renamed)
}

fn names_dict(doc: &Document) -> Option<&Dictionary> {
    let v = doc.catalog().ok()?.get(b"Names").ok()?;
    doc.dereference(v).ok()?.1.as_dict().ok()
}

fn embedded_files(doc: &Document) -> Vec<(Vec<u8>, Object)> {
    names_dict(doc)
        .and_then(|n| n.get(b"EmbeddedFiles").ok())
        .map_or_else(Vec::new, |t| name_tree(doc, t))
}

/// 後の入力の欄を結果の /AcroForm へ足す。名前が衝突する最上位の欄は `_2`… を付ける。変えた数を返す。
fn merge_forms(
    out: &mut PageDoc,
    forms: &[Vec<ObjectId>],
    extras: &[Dictionary],
) -> Result<usize, PageError> {
    let (mut dict, mut fields) = form_info(&out.doc).unwrap_or_default();
    if forms.iter().all(Vec::is_empty) && extras.is_empty() {
        return Ok(0);
    }
    let name_of = |doc: &Document, id: ObjectId| -> Option<Vec<u8>> {
        match doc.get_dictionary(id).ok()?.get(b"T").ok()? {
            Object::String(b, _) => Some(b.clone()),
            _ => None,
        }
    };
    let mut taken: HashSet<String> = fields
        .iter()
        .filter_map(|&f| name_of(&out.doc, f))
        .map(|b| decode_text(&b))
        .collect();
    let mut renamed = 0;
    for list in forms {
        for &f in list {
            if let Some(name) = name_of(&out.doc, f) {
                let mut new = name.clone();
                if taken.contains(&decode_text(&name)) {
                    new = unique_field_name(&name, &taken);
                    if let Ok(d) = out.doc.get_dictionary_mut(f) {
                        d.set("T", Object::String(new.clone(), StringFormat::Hexadecimal));
                    }
                    renamed += 1;
                }
                taken.insert(decode_text(&new));
            }
            fields.push(f);
        }
    }
    for e in extras {
        for k in [&b"DA"[..], b"DR"] {
            if !dict.has(k)
                && let Ok(v) = e.get(k)
            {
                dict.set(k.to_vec(), v.clone());
            }
        }
        if matches!(e.get(b"NeedAppearances"), Ok(Object::Boolean(true))) {
            dict.set("NeedAppearances", true);
        }
    }
    dict.set(
        "Fields",
        Object::Array(fields.into_iter().map(Object::Reference).collect()),
    );
    out.doc
        .catalog_mut()
        .map_err(|_| OpenError::Invalid)?
        .set("AcroForm", Object::Dictionary(dict));
    Ok(renamed)
}

/// `name_2`、`name_3`…のうち、まだ使われていない最初のもの（UTF-16 の名前は UTF-16 で足す）。
fn unique_field_name(name: &[u8], taken: &HashSet<String>) -> Vec<u8> {
    for n in 2u32..=u32::MAX {
        let cand = suffixed(name, n);
        if !taken.contains(&decode_text(&cand)) {
            return cand;
        }
    }
    name.to_vec()
}

/// `name_n`（UTF-16 の名前は UTF-16 で足す）。
fn suffixed(name: &[u8], n: u32) -> Vec<u8> {
    let suffix = format!("_{n}");
    let mut out = name.to_vec();
    if name.starts_with(&[0xFE, 0xFF]) {
        out.extend(suffix.encode_utf16().flat_map(u16::to_be_bytes));
    } else {
        out.extend(suffix.bytes());
    }
    out
}

fn utf16_title(t: &str) -> Object {
    let mut b = vec![0xFE, 0xFF];
    b.extend(t.encode_utf16().flat_map(u16::to_be_bytes));
    Object::String(b, StringFormat::Hexadecimal)
}

/// 入力ごとの親項目を並べた新しいしおりを作る。親項目の子は、その入力のしおりの最上位。
fn build_outline(out: &mut PageDoc, parts: &[Part]) -> Result<(), PageError> {
    let root = out.doc.new_object_id();
    let ids: Vec<ObjectId> = parts.iter().map(|_| out.doc.new_object_id()).collect();
    for (i, part) in parts.iter().enumerate() {
        let mut d = Dictionary::new();
        d.set("Title", utf16_title(&part.title));
        d.set("Parent", root);
        d.set(
            "Dest",
            vec![
                Object::Reference(part.first_page),
                Object::Name(b"Fit".to_vec()),
            ],
        );
        if i > 0 {
            d.set("Prev", ids[i - 1]);
        }
        if let Some(&n) = ids.get(i + 1) {
            d.set("Next", n);
        }
        if let Some((first, last)) = part.top {
            d.set("First", first);
            d.set("Last", last);
            let mut cur = Some(first);
            let mut seen = HashSet::new();
            while let Some(c) = cur {
                if !seen.insert(c) {
                    return Err(OpenError::Invalid.into());
                }
                if seen.len() > MAX_OUTLINE_ITEMS {
                    return Err(OpenError::TooLarge(Limit::OutlineItems).into());
                }
                let Ok(item) = out.doc.get_dictionary_mut(c) else {
                    break;
                };
                item.set("Parent", ids[i]);
                cur = item.get(b"Next").ok().and_then(|n| n.as_reference().ok());
            }
        }
        out.doc.objects.insert(ids[i], d.into());
    }
    let mut r = Dictionary::new();
    r.set("Type", "Outlines");
    if let (Some(&f), Some(&l)) = (ids.first(), ids.last()) {
        r.set("First", f);
        r.set("Last", l);
    }
    r.set(
        "Count",
        i64::try_from(ids.len()).map_err(|_| OpenError::Invalid)?,
    );
    out.doc.objects.insert(root, r.into());
    out.doc
        .catalog_mut()
        .map_err(|_| OpenError::Invalid)?
        .set("Outlines", Object::Reference(root));
    Ok(())
}

/// 範囲ごとに分ける（0 始まりの半開区間。順序はそのまま・重なりは許す）。`stem` は提案ファイル名の元。
pub fn split_ranges(
    doc: &PageDoc,
    stem: &str,
    ranges: &[Range<usize>],
) -> Result<Vec<(String, PageDoc)>, PageError> {
    if ranges.is_empty() {
        return Err(PageError::NoPages);
    }
    if ranges
        .iter()
        .any(|r| r.start >= r.end || r.end > doc.page_count())
    {
        return Err(PageError::OutOfRange);
    }
    let parts = ranges
        .iter()
        .map(|r| {
            let label = if r.end - r.start == 1 {
                format!("{}", r.start + 1)
            } else {
                format!("{}-{}", r.start + 1, r.end)
            };
            (r.clone(), label)
        })
        .collect();
    finish(doc, stem, parts)
}

/// `n` ページごとに分ける。最後は端数。`n` が 0 なら `BadArgument`。
pub fn split_every(
    doc: &PageDoc,
    stem: &str,
    n: usize,
) -> Result<Vec<(String, PageDoc)>, PageError> {
    if n == 0 {
        return Err(PageError::BadArgument);
    }
    let total = doc.page_count();
    if total.div_ceil(n) > MAX_SPLIT_OUTPUTS {
        return Err(OpenError::TooLarge(Limit::Objects).into());
    }
    let ranges: Vec<Range<usize>> = (0..total.div_ceil(n))
        .map(|i| i * n..((i + 1) * n).min(total))
        .collect();
    split_ranges(doc, stem, &ranges)
}

/// しおり（入れ子の深さが `depth` 以下の項目。最上位が 0）のページごとに分ける。各項目のページから次の項目の
/// 手前まで。最初の項目より前のページ・しおりが無い文書は「前書き」として1つ目になる。同じページを指す項目は
/// 最初のものだけ。
pub fn split_by_bookmarks(
    doc: &PageDoc,
    stem: &str,
    depth: usize,
) -> Result<Vec<(String, PageDoc)>, PageError> {
    let mut starts = bookmark_starts(doc, depth)?;
    if starts.first().is_none_or(|(p, _)| *p > 0) {
        starts.insert(0, (0, "前書き".to_string()));
    }
    let total = doc.page_count();
    let parts = starts
        .iter()
        .enumerate()
        .map(|(i, (page, title))| {
            let end = starts.get(i + 1).map_or(total, |s| s.0);
            // 「/」は題名の字。そのままだと `safe_file_name` が手前をフォルダ名として落とす。
            let t: String = title.chars().take(MAX_TITLE_CHARS).collect();
            let t = t.replace(['/', '\\'], "_");
            (*page..end, format!("{:02}_{t}", i + 1))
        })
        .collect();
    finish(doc, stem, parts)
}

/// (開始ページ, 題名) をページ順に。同じページは最初の項目だけ。
fn bookmark_starts(doc: &PageDoc, depth: usize) -> Result<Vec<(usize, String)>, PageError> {
    let d = &doc.doc;
    let Some(root) = d
        .catalog()
        .ok()
        .and_then(|c| c.get(b"Outlines").ok())
        .and_then(|o| d.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
    else {
        return Ok(Vec::new());
    };
    let names = names_of(d);
    let first = |dict: &Dictionary, k: &[u8]| dict.get(k).ok().and_then(|o| o.as_reference().ok());
    let mut stack: Vec<(ObjectId, usize)> =
        first(root, b"First").map(|f| (f, 0)).into_iter().collect();
    let mut seen = HashSet::new();
    let mut found: Vec<(usize, String)> = Vec::new();
    while let Some((id, level)) = stack.pop() {
        if !seen.insert(id) {
            return Err(OpenError::Invalid.into());
        }
        if seen.len() > MAX_OUTLINE_ITEMS {
            return Err(OpenError::TooLarge(Limit::OutlineItems).into());
        }
        let Ok(item) = d.get_dictionary(id) else {
            continue;
        };
        stack.extend(first(item, b"Next").map(|n| (n, level)));
        if level < depth {
            stack.extend(first(item, b"First").map(|c| (c, level + 1)));
        }
        let page =
            item_target(d, item, &names).and_then(|t| doc.pages.iter().position(|&p| p == t));
        if let Some(page) = page {
            let title = match item.get(b"Title") {
                Ok(Object::String(b, _)) => decode_text(b),
                _ => String::new(),
            };
            found.push((page, title));
        }
    }
    found.sort_by_key(|(p, _)| *p); // 安定ソート。同じページは文書内の出現順（スタックは先に子を出す）
    found.dedup_by_key(|(p, _)| *p);
    Ok(found)
}

fn item_target(doc: &Document, item: &Dictionary, names: &Names) -> Option<ObjectId> {
    let v = if let Ok(v) = item.get(b"Dest") {
        v.clone()
    } else {
        let a = doc
            .dereference(item.get(b"A").ok()?)
            .ok()?
            .1
            .as_dict()
            .ok()?;
        if !matches!(a.get(b"S").and_then(Object::as_name), Ok(b"GoTo")) {
            return None;
        }
        a.get(b"D").ok()?.clone()
    };
    let arr =
        lookup(&v, names).map_or_else(|| dest_array(doc, &v), |o| o.as_array().ok().cloned())?;
    arr.first()?.as_reference().ok()
}

/// 出力を作る。個数の上限と、複製が使うメモリの見積もり（入力のバイト数 × 個数 ≦ `max_total_bytes`）を見る。
fn finish(
    doc: &PageDoc,
    stem: &str,
    parts: Vec<(Range<usize>, String)>,
) -> Result<Vec<(String, PageDoc)>, PageError> {
    doc.refuse_encrypted()?;
    if parts.len() > MAX_SPLIT_OUTPUTS {
        return Err(OpenError::TooLarge(Limit::Objects).into());
    }
    if parts.len().saturating_mul(doc.input_bytes) > doc.limits.max_total_bytes {
        return Err(OpenError::TooLarge(Limit::Total).into());
    }
    let mut used = HashSet::new();
    let mut out = Vec::with_capacity(parts.len());
    for (range, label) in parts {
        let pages: Vec<usize> = range.collect();
        let part = doc.extract(&pages)?;
        out.push((file_name(stem, &label, &mut used), part));
    }
    Ok(out)
}

/// `<stem>_<label>.pdf`。OS の予約名・パス区切り・長さは `safe_file_name` に任せ、重複は `_2`… を付ける
/// （大文字小文字を区別しない）。
fn file_name(stem: &str, label: &str, used: &mut HashSet<String>) -> String {
    let stem = stem.trim();
    let stem = match stem.len().checked_sub(4).and_then(|i| stem.get(i..)) {
        Some(ext) if ext.eq_ignore_ascii_case(".pdf") => &stem[..stem.len() - 4],
        _ => stem,
    };
    let stem = if stem.is_empty() { "document" } else { stem };
    let base = safe_file_name(&format!("{stem}_{label}"));
    let mut name = format!("{base}.pdf");
    let mut n = 2;
    while !used.insert(name.to_lowercase()) {
        name = format!("{base}_{n}.pdf");
        n += 1;
    }
    name
}
