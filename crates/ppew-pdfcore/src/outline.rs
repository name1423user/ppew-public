//! しおり（目次）の読み取り（PD-M2-4b、AC-005）。外部入力なので項目数・深さ・節の数に上限があり、
//! 循環（/First /Next /Parent が輪になる）は `Invalid` にする。
//!
//! 限界（shortcut）: 移動先は同じ文書の1ページへの指定（配列・名前・GoTo）だけ。リモート・URI・
//! Named などは `page: None`。名前つき移動先の木は /Limits を使わず全部の節を調べる。

use std::collections::{BTreeMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::load::{Limit, OpenError};

/// 項目の数の既定の上限。
pub const MAX_OUTLINE_ITEMS: usize = 10_000;
/// 入れ子の深さ（段数）の既定の上限。
pub const MAX_OUTLINE_DEPTH: usize = 32;
/// 名前つき移動先の木で調べる節の数の上限。
const MAX_NAME_NODES: usize = 100_000;
/// 見出し1件のバイト数と、全件の合計の既定の上限。
pub const MAX_TITLE_BYTES: usize = 8 * 1024;
pub const MAX_TITLES_TOTAL_BYTES: usize = 4 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutlineOptions {
    pub max_items: usize,
    pub max_depth: usize,
    pub max_title_bytes: usize,
    pub max_total_bytes: usize,
}

impl Default for OutlineOptions {
    fn default() -> Self {
        Self {
            max_items: MAX_OUTLINE_ITEMS,
            max_depth: MAX_OUTLINE_DEPTH,
            max_title_bytes: MAX_TITLE_BYTES,
            max_total_bytes: MAX_TITLES_TOTAL_BYTES,
        }
    }
}

/// しおりの項目1つ。並びは見える順（親の次に子）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineItem {
    pub title: String,
    /// 最上段が 0。
    pub depth: usize,
    /// 移動先のページ（0 始まり）。無い・読めないときは None。
    pub page: Option<usize>,
}

/// しおりを見える順に並べて返す。しおりが無ければ空。
pub fn outline(doc: &Document, opts: &OutlineOptions) -> Result<Vec<OutlineItem>, OpenError> {
    let Some(root) = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"Outlines").ok())
        .and_then(|o| as_dict(doc, o))
    else {
        return Ok(Vec::new());
    };
    let pages: BTreeMap<ObjectId, usize> = doc
        .get_pages()
        .into_iter()
        .map(|(n, id)| (id, n as usize - 1))
        .collect();
    let mut out = Vec::new();
    let mut total = 0usize;
    let mut seen: HashSet<ObjectId> = HashSet::new();
    // (次に読む項目, その段の深さ)
    let mut stack: Vec<(Option<ObjectId>, usize)> = vec![(first_ref(root, b"First"), 0)];
    while let Some(top) = stack.last_mut() {
        let depth = top.1;
        let Some(id) = top.0 else {
            stack.pop();
            continue;
        };
        if !seen.insert(id) {
            return Err(OpenError::Invalid);
        }
        let Some(item) = doc.get_dictionary(id).ok() else {
            top.0 = None;
            continue;
        };
        top.0 = first_ref(item, b"Next");
        if out.len() >= opts.max_items {
            return Err(OpenError::TooLarge(Limit::OutlineItems));
        }
        let title = item
            .get(b"Title")
            .ok()
            .and_then(|t| doc.dereference(t).ok())
            .and_then(|(_, t)| t.as_str().ok())
            .unwrap_or_default();
        total = total.saturating_add(title.len());
        if title.len() > opts.max_title_bytes || total > opts.max_total_bytes {
            return Err(OpenError::TooLarge(Limit::NameLength));
        }
        out.push(OutlineItem {
            title: decode_text(title),
            depth,
            page: destination(doc, item, &pages)?,
        });
        if let Some(child) = first_ref(item, b"First") {
            if depth + 1 >= opts.max_depth {
                return Err(OpenError::TooLarge(Limit::OutlineDepth));
            }
            stack.push((Some(child), depth + 1));
        }
    }
    Ok(out)
}

fn first_ref(d: &Dictionary, key: &[u8]) -> Option<ObjectId> {
    d.get(key).ok()?.as_reference().ok()
}

fn as_dict<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    doc.dereference(o).ok()?.1.as_dict().ok()
}

fn destination(
    doc: &Document,
    item: &Dictionary,
    pages: &BTreeMap<ObjectId, usize>,
) -> Result<Option<usize>, OpenError> {
    let dest = match item.get(b"Dest") {
        Ok(d) => d,
        Err(_) => {
            let Some(a) = item.get(b"A").ok().and_then(|a| as_dict(doc, a)) else {
                return Ok(None);
            };
            if !matches!(a.get(b"S").and_then(Object::as_name), Ok(b"GoTo")) {
                return Ok(None);
            }
            match a.get(b"D") {
                Ok(d) => d,
                Err(_) => return Ok(None),
            }
        }
    };
    let Ok((_, mut d)) = doc.dereference(dest) else {
        return Ok(None);
    };
    if let Ok(name) = d.as_name().or_else(|_| d.as_str()) {
        match named(doc, name)? {
            Some(o) => d = o,
            None => return Ok(None),
        }
    }
    // 名前の先は配列か、/D に配列を持つ辞書。
    let arr = match d {
        Object::Dictionary(dict) => dict
            .get(b"D")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .map(|(_, o)| o),
        o => Some(o),
    };
    Ok(arr
        .and_then(|o| o.as_array().ok())
        .and_then(|a| a.first())
        .and_then(|p| p.as_reference().ok())
        .and_then(|id| pages.get(&id).copied()))
}

/// 名前つき移動先を探す（/Dests の辞書、/Names /Dests の名前の木）。
pub(crate) fn named<'a>(doc: &'a Document, name: &[u8]) -> Result<Option<&'a Object>, OpenError> {
    let Ok(cat) = doc.catalog() else {
        return Ok(None);
    };
    if let Some(v) = cat
        .get(b"Dests")
        .ok()
        .and_then(|d| as_dict(doc, d))
        .and_then(|d| d.get(name).ok())
    {
        return Ok(doc.dereference(v).ok().map(|(_, o)| o));
    }
    let Some(tree) = cat
        .get(b"Names")
        .ok()
        .and_then(|n| as_dict(doc, n))
        .and_then(|n| n.get(b"Dests").ok())
    else {
        return Ok(None);
    };
    let mut todo = vec![tree];
    let mut seen: HashSet<ObjectId> = HashSet::new();
    let mut nodes = 0usize;
    while let Some(t) = todo.pop() {
        if let Ok(id) = t.as_reference()
            && !seen.insert(id)
        {
            return Err(OpenError::Invalid);
        }
        nodes += 1;
        if nodes > MAX_NAME_NODES {
            return Err(OpenError::TooLarge(Limit::OutlineItems));
        }
        let Some(node) = as_dict(doc, t) else {
            continue;
        };
        if let Some(Ok(names)) = node.get(b"Names").ok().map(Object::as_array) {
            for kv in names.chunks(2) {
                if let [k, v] = kv
                    && doc.dereference(k).ok().and_then(|(_, k)| k.as_str().ok()) == Some(name)
                {
                    return Ok(doc.dereference(v).ok().map(|(_, o)| o));
                }
            }
        }
        if let Some(Ok(kids)) = node.get(b"Kids").ok().map(Object::as_array) {
            todo.extend(kids.iter());
        }
    }
    Ok(None)
}

/// PDF の文字列（BOM つき UTF-16・UTF-8、なければ PDFDocEncoding）を文字列にする。
pub(crate) fn decode_text(b: &[u8]) -> String {
    if let Some(r) = b.strip_prefix(&[0xFE, 0xFF]) {
        utf16(r, u16::from_be_bytes)
    } else if let Some(r) = b.strip_prefix(&[0xFF, 0xFE]) {
        utf16(r, u16::from_le_bytes)
    } else if let Some(r) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(r).into_owned()
    } else {
        b.iter().map(|&c| pdf_doc_char(c)).collect()
    }
}

fn utf16(b: &[u8], f: fn([u8; 2]) -> u16) -> String {
    let units = b.as_chunks::<2>().0.iter().map(|&c| f(c));
    char::decode_utf16(units)
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

/// PDFDocEncoding（0x80〜0xA0 だけ Latin-1 と違う）。
fn pdf_doc_char(c: u8) -> char {
    const HI: [u16; 33] = [
        0x2022, 0x2020, 0x2021, 0x2026, 0x2014, 0x2013, 0x0192, 0x2044, 0x2039, 0x203A, 0x2212,
        0x2030, 0x201E, 0x201C, 0x201D, 0x2018, 0x2019, 0x201A, 0x2122, 0xFB01, 0xFB02, 0x0141,
        0x0152, 0x0160, 0x0178, 0x017D, 0x0131, 0x0142, 0x0153, 0x0161, 0x017E, 0xFFFD, 0x20AC,
    ];
    match c {
        0x80..=0xA0 => char::from_u32(HI[usize::from(c - 0x80)].into()).unwrap_or('\u{FFFD}'),
        _ => char::from(c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::{Limits, open_lopdf};

    fn utf16be(s: &str) -> String {
        let mut h = String::from("<FEFF");
        for u in s.encode_utf16() {
            h.push_str(&format!("{u:04X}"));
        }
        h + ">"
    }

    /// 本体の文字列から PDF を組む。xref は壊して再構築に任せる（lopdf は再構築できる）。
    fn pdf(objs: &[(u32, String)]) -> Vec<u8> {
        let mut s = String::from("%PDF-1.7\n");
        for (n, b) in objs {
            s += &format!("{n} 0 obj\n{b}\nendobj\n");
        }
        s += "trailer\n<< /Root 1 0 R /Size 99 >>\n";
        s.into_bytes()
    }

    /// 1: catalog、2: pages、3,4: ページ、5: outlines。追加の物は extra。
    fn base(cat_extra: &str, outlines: &str, extra: &[(u32, String)]) -> Document {
        let mut o = vec![
            (
                1,
                format!("<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R {cat_extra} >>"),
            ),
            (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into()),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>".into(),
            ),
            (
                4,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>".into(),
            ),
            (5, outlines.into()),
        ];
        o.extend_from_slice(extra);
        open_lopdf(&pdf(&o), "", &Limits::default()).expect("open")
    }

    /// 深さ `levels` の1本道（各段1項目）。項目は 10.. 番。
    fn chain(levels: u32) -> Document {
        let mut e = Vec::new();
        for i in 0..levels {
            let kid = if i + 1 < levels {
                format!("/First {} 0 R /Last {} 0 R", 11 + i, 11 + i)
            } else {
                String::new()
            };
            e.push((
                10 + i,
                format!("<< /Title (L{i}) /Dest [3 0 R /Fit] {kid} >>"),
            ));
        }
        base("", "<< /First 10 0 R /Last 10 0 R >>", &e)
    }

    #[test]
    fn outline_nested_three_levels() {
        let e = vec![
            (
                10,
                "<< /Title (A) /Dest [3 0 R /Fit] /First 12 0 R /Last 13 0 R /Next 11 0 R >>"
                    .into(),
            ),
            (
                11,
                "<< /Title (B) /A << /S /GoTo /D [4 0 R /XYZ 0 0 0] >> >>".into(),
            ),
            (
                12,
                "<< /Title (A1) /Dest [4 0 R /Fit] /First 14 0 R /Last 14 0 R /Next 13 0 R >>"
                    .into(),
            ),
            (13, "<< /Title (A2) /Dest [3 0 R /Fit] >>".into()),
            (14, "<< /Title (A1a) /Dest [4 0 R /Fit] >>".into()),
        ];
        let d = base("", "<< /First 10 0 R /Last 11 0 R >>", &e);
        let got: Vec<_> = outline(&d, &OutlineOptions::default())
            .expect("ok")
            .into_iter()
            .map(|i| (i.title, i.depth, i.page))
            .collect();
        let want = [
            ("A", 0, 0),
            ("A1", 1, 1),
            ("A1a", 2, 1),
            ("A2", 1, 0),
            ("B", 0, 1),
        ];
        assert_eq!(
            got,
            want.map(|(t, d, p)| (t.to_string(), d, Some(p))).to_vec()
        );
    }

    #[test]
    fn outline_none_is_empty() {
        let d = open_lopdf(
            &pdf(&[
                (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
                (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
                (
                    3,
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>".into(),
                ),
            ]),
            "",
            &Limits::default(),
        )
        .expect("open");
        assert!(
            outline(&d, &OutlineOptions::default())
                .expect("ok")
                .is_empty()
        );
    }

    #[test]
    fn outline_cycle_is_invalid() {
        let e = vec![
            (10, "<< /Title (A) /Next 11 0 R >>".into()),
            (11, "<< /Title (B) /Next 10 0 R >>".into()),
        ];
        let d = base("", "<< /First 10 0 R >>", &e);
        assert_eq!(
            outline(&d, &OutlineOptions::default()),
            Err(OpenError::Invalid)
        );
        // 子が親を指す輪
        let e = vec![(10, "<< /Title (A) /First 10 0 R >>".into())];
        let d = base("", "<< /First 10 0 R >>", &e);
        assert_eq!(
            outline(&d, &OutlineOptions::default()),
            Err(OpenError::Invalid)
        );
    }

    #[test]
    fn outline_without_destination() {
        let e = vec![
            (10, "<< /Title (X) /Next 11 0 R >>".into()),
            (
                11,
                "<< /Title (Y) /A << /S /URI /URI (http://example.com) >> >>".into(),
            ),
        ];
        let d = base("", "<< /First 10 0 R >>", &e);
        let v = outline(&d, &OutlineOptions::default()).expect("ok");
        assert_eq!(v.len(), 2);
        assert!(v.iter().all(|i| i.page.is_none()));
    }

    #[test]
    fn outline_named_destination() {
        let e = vec![
            (10, "<< /Title (N) /Dest /chap1 /Next 11 0 R >>".into()),
            (
                11,
                "<< /Title (T) /A << /S /GoTo /D (chap2) >> /Next 12 0 R >>".into(),
            ),
            (12, "<< /Title (M) /Dest /nope >>".into()),
            (20, "<< /Kids [21 0 R] >>".into()),
            (
                21,
                "<< /Names [(chap2) << /D [4 0 R /Fit] >> (zzz) [3 0 R /Fit]] >>".into(),
            ),
        ];
        let d = base(
            "/Dests << /chap1 [4 0 R /Fit] >> /Names << /Dests 20 0 R >>",
            "<< /First 10 0 R >>",
            &e,
        );
        let v = outline(&d, &OutlineOptions::default()).expect("ok");
        let pages: Vec<_> = v.iter().map(|i| i.page).collect();
        assert_eq!(pages, vec![Some(1), Some(1), None]);
    }

    /// 名前の木の節の数: ちょうど上限は通り、1つ超えると Err（直接の辞書の子で数を稼ぐ）。
    #[test]
    fn outline_named_tree_node_limit_exact_and_over() {
        let run = |kids: usize| {
            let e = vec![
                (10, "<< /Title (N) /Dest /nope >>".to_string()),
                (20, format!("<< /Kids [{}] >>", "<<>> ".repeat(kids))),
            ];
            let d = base("/Names << /Dests 20 0 R >>", "<< /First 10 0 R >>", &e);
            outline(&d, &OutlineOptions::default())
        };
        // 節 = 根 + 子。根を入れて MAX_NAME_NODES 個ちょうど
        let v = run(MAX_NAME_NODES - 1).expect("exact");
        assert_eq!(v.len(), 1);
        assert_eq!(
            run(MAX_NAME_NODES),
            Err(OpenError::TooLarge(Limit::OutlineItems))
        );
    }

    #[test]
    fn outline_item_limit_exact_and_over() {
        let e: Vec<_> = (0..3)
            .map(|i| (10 + i, format!("<< /Title (t) /Next {} 0 R >>", 11 + i)))
            .collect();
        let d = base("", "<< /First 10 0 R >>", &e);
        let o = |n| OutlineOptions {
            max_items: n,
            ..Default::default()
        };
        // 13 番は無い参照なので、3項目で終わる
        assert_eq!(outline(&d, &o(3)).expect("ok").len(), 3);
        assert_eq!(
            outline(&d, &o(2)),
            Err(OpenError::TooLarge(Limit::OutlineItems))
        );
    }

    #[test]
    fn outline_depth_limit_exact_and_over() {
        let o = |n| OutlineOptions {
            max_depth: n,
            ..Default::default()
        };
        let d = chain(4);
        assert_eq!(outline(&d, &o(4)).expect("ok").len(), 4);
        assert_eq!(
            outline(&d, &o(3)),
            Err(OpenError::TooLarge(Limit::OutlineDepth))
        );
    }

    #[test]
    fn outline_titles_utf16_and_pdfdoc() {
        let e = vec![
            (
                10,
                format!("<< /Title {} /Next 11 0 R >>", utf16be("第1章 はじめに😀")),
            ),
            (11, "<< /Title (caf\\351 \\200) >>".into()),
        ];
        let d = base("", "<< /First 10 0 R >>", &e);
        let v = outline(&d, &OutlineOptions::default()).expect("ok");
        assert_eq!(v[0].title, "第1章 はじめに😀");
        assert_eq!(v[1].title, "café •");
    }

    #[test]
    fn outline_title_bytes_exact_and_over() {
        let e = vec![
            (10, "<< /Title (ab) /Next 11 0 R >>".to_string()),
            (11, "<< /Title (cd) >>".to_string()),
        ];
        let d = base("", "<< /First 10 0 R >>", &e);
        let o = |max_title_bytes, max_total_bytes| OutlineOptions {
            max_title_bytes,
            max_total_bytes,
            ..Default::default()
        };
        assert_eq!(outline(&d, &o(2, 4)).expect("ok").len(), 2);
        let over = Err(OpenError::TooLarge(Limit::NameLength));
        assert_eq!(outline(&d, &o(1, 4)), over);
        assert_eq!(outline(&d, &o(2, 3)), over);
    }
}
