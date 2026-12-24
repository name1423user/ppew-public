//! 文書内リンク（GoTo・/Dest）の行き先（UX-13「その場でのぞく」）。読むだけで、何も実行しない。

use lopdf::{Dictionary, Document, Object};

use crate::actions::{MAX_ANNOTS, annotations, rect_of};
use crate::load::OpenError;

/// 行き先。`left`・`top` は用紙の座標で、指定が無ければ `None`（ページ全体など）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dest {
    pub page: usize,
    pub left: Option<f64>,
    pub top: Option<f64>,
}

/// `page` にある矩形 `rect` のリンクの行き先。重なって同じ矩形があれば後のもの（画面で上）。
/// この文書の中への指定でない（URL・ほかのファイルなど）・読めないときは `None`。
// shortcut: /Next の連鎖は先頭だけ（リンクの確認と同じ）。
pub fn link_dest(doc: &Document, page: usize, rect: [f64; 4]) -> Result<Option<Dest>, OpenError> {
    let found = annotations(doc, MAX_ANNOTS)?
        .into_iter()
        .rev()
        .find(|(p, d)| *p == page && rect_of(doc, d) == Some(rect));
    match found {
        Some((_, d)) => resolve(doc, d),
        None => Ok(None),
    }
}

fn deref<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Object> {
    doc.dereference(o).ok().map(|(_, o)| o)
}

fn resolve(doc: &Document, annot: &Dictionary) -> Result<Option<Dest>, OpenError> {
    let dest = match annot.get(b"A") {
        Ok(a) => {
            let Some(a) = deref(doc, a).and_then(|a| a.as_dict().ok()) else {
                return Ok(None);
            };
            if !matches!(a.get(b"S").and_then(Object::as_name), Ok(b"GoTo")) {
                return Ok(None);
            }
            a.get(b"D")
        }
        Err(_) => annot.get(b"Dest"),
    };
    let Some(mut d) = dest.ok().and_then(|d| deref(doc, d)) else {
        return Ok(None);
    };
    if let Ok(name) = d.as_name().or_else(|_| d.as_str()) {
        match crate::outline::named(doc, name)? {
            Some(o) => d = o,
            None => return Ok(None),
        }
    }
    // 名前の先は配列か、/D に配列を持つ辞書。
    if let Object::Dictionary(dict) = d {
        match dict.get(b"D").ok().and_then(|o| deref(doc, o)) {
            Some(o) => d = o,
            None => return Ok(None),
        }
    }
    let Ok(a) = d.as_array() else {
        return Ok(None);
    };
    let Some(id) = a.first().and_then(|p| p.as_reference().ok()) else {
        return Ok(None);
    };
    let Some(page) = doc
        .get_pages()
        .into_iter()
        .find(|(_, p)| *p == id)
        .map(|(n, _)| n as usize - 1)
    else {
        return Ok(None);
    };
    let num = |i: usize| {
        a.get(i)
            .and_then(|o| deref(doc, o))
            .and_then(|o| o.as_float_f64().ok())
            .filter(|v| v.is_finite())
    };
    let (left, top) = match a.get(1).and_then(|o| o.as_name().ok()) {
        Some(b"XYZ") => (num(2), num(3)),
        Some(b"FitH" | b"FitBH") => (None, num(2)),
        Some(b"FitV" | b"FitBV") => (num(2), None),
        Some(b"FitR") => (num(2), num(5)),
        _ => (None, None),
    };
    Ok(Some(Dest { page, left, top }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::{Limits, open_lopdf};

    #[test]
    fn link_dest_reads_array_named_and_dest_only() {
        let link = |i: u32, body: &str| {
            format!(
                "{i} 0 obj\n<< /Type /Annot /Subtype /Link /Rect [0 {i} 9 99] {body} >>\nendobj\n"
            )
        };
        let mut s = String::from(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Dests << /fig [4 0 R /FitH 70] >> >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [10 0 R 11 0 R 12 0 R 13 0 R] >>\nendobj\n\
             4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n",
        );
        s += &link(10, "/A << /S /GoTo /D [4 0 R /XYZ 5 80 0] >>");
        s += &link(11, "/Dest /fig");
        s += &link(12, "/A << /S /URI /URI (https://example.com) >>");
        s += &link(13, "/Dest [3 0 R /Fit]");
        s += "trailer\n<< /Root 1 0 R /Size 99 >>\n";
        let doc = open_lopdf(s.as_bytes(), "", &Limits::default()).expect("open");
        let get = |i: f64| link_dest(&doc, 0, [0.0, i, 9.0, 99.0]).expect("ok");
        let d = |page, left, top| Some(Dest { page, left, top });
        assert_eq!(get(10.0), d(1, Some(5.0), Some(80.0)));
        assert_eq!(get(11.0), d(1, None, Some(70.0)));
        assert_eq!(get(12.0), None);
        assert_eq!(get(13.0), d(0, None, None));
        assert_eq!(get(14.0), None);
    }
}
