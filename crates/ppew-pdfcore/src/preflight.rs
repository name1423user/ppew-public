//! 出す前の点検（UX-02 の PDF 分、D-190）。残っている注釈・添付・作成者の名前を知らせるだけで、何も変えない。

use std::collections::HashSet;

use lopdf::{Document, Object};

use crate::attachments::{AttachmentOptions, attachments};
use crate::load::OpenError;
use crate::model::{Change, Entry};
use crate::outline::decode_text;
use crate::save::Annotation;

const MAX_ANNOTS: usize = crate::actions::MAX_ANNOTS;
/// 説明に出すメモ・名前の文字数。
const SHORT: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 注釈・メモの残り。
    Note,
    Attachment,
    /// 文書情報の作成者名。
    Author,
}

/// 画面が移る先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// `annotations` の番号。
    Annotation(usize),
    /// この画面で直せない注釈のあるページ（0 始まり）。
    Page(usize),
    Attachments,
    Document,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub kind: Kind,
    pub place: Place,
    pub message: String,
}

fn short(s: &str) -> String {
    let mut out: String = s.chars().take(SHORT).collect();
    if s.chars().count() > SHORT {
        out.push('…');
    }
    out
}

/// `doc` は開いたファイル、`annotations` は画面の注釈（未保存の変更を含む）。ページ順の注釈、添付、作成者の順。
pub fn check(doc: &Document, annotations: &[Entry<Annotation>]) -> Result<Vec<Finding>, OpenError> {
    let mut notes: Vec<(usize, Finding)> = Vec::new();
    let mut add = |page: usize, place, memo: &str| {
        let memo = memo.trim();
        let mut message = format!("{}ページに注釈が残っています", page + 1);
        if !memo.is_empty() {
            message += &format!("（メモ: {}）", short(memo));
        }
        notes.push((
            page,
            Finding {
                kind: Kind::Note,
                place,
                message,
            },
        ));
    };
    for (i, e) in annotations.iter().enumerate() {
        if e.change != Change::Deleted {
            add(e.value.page, Place::Annotation(i), &e.value.contents);
        }
    }
    // 画面が扱わない種類の注釈も、ファイルには残る。
    let known: HashSet<_> = annotations.iter().filter_map(|e| e.id).collect();
    let mut seen = 0usize;
    for (n, id) in doc.get_pages() {
        let page = n as usize - 1;
        let Some(arr) = doc
            .get_dictionary(id)
            .ok()
            .and_then(|p| p.get(b"Annots").ok())
            .and_then(|a| doc.dereference(a).ok())
            .and_then(|(_, a)| a.as_array().ok())
        else {
            continue;
        };
        for a in arr {
            seen += 1;
            if seen > MAX_ANNOTS {
                return Err(OpenError::TooLarge(crate::load::Limit::Annots));
            }
            let Ok((id, d)) = doc.dereference(a) else {
                continue;
            };
            let Ok(d) = d.as_dict() else { continue };
            let kind = d.get(b"Subtype").and_then(Object::as_name).unwrap_or(b"");
            if matches!(kind, b"Link" | b"Widget" | b"Popup" | b"FileAttachment")
                || id.is_some_and(|id| known.contains(&id))
            {
                continue;
            }
            let memo = d
                .get(b"Contents")
                .and_then(Object::as_str)
                .map(decode_text)
                .unwrap_or_default();
            add(page, Place::Page(page), &memo);
        }
    }
    notes.sort_by_key(|(page, _)| *page);
    let mut out: Vec<Finding> = notes.into_iter().map(|(_, f)| f).collect();
    for a in attachments(doc, &AttachmentOptions::default())? {
        out.push(Finding {
            kind: Kind::Attachment,
            place: Place::Attachments,
            message: format!("添付ファイル「{}」が入っています", short(&a.name)),
        });
    }
    if let Some(name) = author(doc) {
        out.push(Finding {
            kind: Kind::Author,
            place: Place::Document,
            message: name,
        });
    }
    Ok(out)
}

/// 作成者が残っていれば、その説明。文書情報（/Info の /Author）と、圧縮していない XMP を見る。
// shortcut: 圧縮した XMP は展開しない（展開の上限が要る）。XMP は圧縮しないのが普通。
fn author(doc: &Document) -> Option<String> {
    let info = doc
        .trailer
        .get(b"Info")
        .and_then(|o| doc.dereference(o))
        .ok()
        .and_then(|(_, o)| o.as_dict().ok());
    let name = info
        .and_then(|d| d.get(b"Author").ok())
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_str().ok())
        .map(decode_text)
        .filter(|s| !s.trim().is_empty());
    if let Some(name) = name {
        return Some(format!(
            "作成者の名前が残っています: {}",
            short(name.trim())
        ));
    }
    let xmp = doc
        .catalog()
        .ok()?
        .get(b"Metadata")
        .and_then(|o| doc.dereference(o))
        .ok()?
        .1
        .as_stream()
        .ok()?;
    let tag = b"<dc:creator";
    (!xmp.dict.has(b"Filter") && xmp.content.windows(tag.len()).any(|w| w == tag))
        .then(|| "文書の追加情報（XMP）に作成者の欄があります".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::{Limits, open_lopdf};

    #[test]
    fn preflight_lists_notes_attachments_and_author() {
        let mut s = String::from("%PDF-1.7\n");
        for (n, body) in [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [4 0 R 5 0 R 6 0 R] >>",
            "<< /Type /Annot /Subtype /Stamp /Rect [0 0 9 9] /Contents (hi) >>",
            "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] >>",
            "<< /Type /Annot /Subtype /FileAttachment /Rect [0 0 9 9] /FS << /Type /Filespec /F (a.txt) >> >>",
            "<< /Author (tester) >>",
        ]
        .iter()
        .enumerate()
        {
            s += &format!("{} 0 obj\n{body}\nendobj\n", n + 1);
        }
        s += "trailer\n<< /Root 1 0 R /Info 7 0 R /Size 8 >>\n";
        let doc = open_lopdf(s.as_bytes(), "", &Limits::default()).expect("open");
        let got = check(&doc, &[]).expect("check");
        let kinds: Vec<_> = got.iter().map(|f| (f.kind, f.place)).collect();
        assert_eq!(
            kinds,
            [
                (Kind::Note, Place::Page(0)),
                (Kind::Attachment, Place::Attachments),
                (Kind::Author, Place::Document),
            ]
        );
        assert!(got[0].message.contains("hi") && got[2].message.contains("tester"));
    }
}
