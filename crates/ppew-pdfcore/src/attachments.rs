//! 添付ファイルの一覧（PD-M2-7a、AC-027）。名前の木 /Names /EmbeddedFiles と、FileAttachment 注釈の
//! /FS を読む。**中身（ストリーム本体）は読まない**。名前・説明・宣言された種類（/Subtype）・
//! 宣言された大きさ（/Params /Size）だけを返す。取り出しは PD-M2-7b。通信しない。

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::actions::{ActionOptions, annotations, filespec_name};
use crate::load::{Limit, OpenError};
use crate::outline::decode_text;

pub const MAX_ATTACHMENTS: usize = 10_000;
pub const MAX_NAME_BYTES: usize = 1024;
const MAX_TREE_DEPTH: usize = 32;
const MAX_TREE_NODES: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttachmentOptions {
    pub max_items: usize,
    /// ファイル名・説明のバイト数。
    pub max_name_bytes: usize,
    /// 調べる注釈の総数。
    pub max_annots: usize,
}

impl Default for AttachmentOptions {
    fn default() -> Self {
        Self {
            max_items: MAX_ATTACHMENTS,
            max_name_bytes: MAX_NAME_BYTES,
            max_annots: crate::actions::MAX_ANNOTS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentSource {
    /// 文書全体の添付（/Names /EmbeddedFiles）。
    Embedded,
    /// FileAttachment 注釈（ページは 0 始まり）。
    Annotation { page: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub source: AttachmentSource,
    pub description: Option<String>,
    /// 宣言された種類（例 `application/pdf`）。
    pub mime: Option<String>,
    /// 宣言された大きさ（/Params /Size）。中身から数えない。
    pub size: Option<u64>,
}

/// 添付の一覧。無ければ空。
pub fn attachments(doc: &Document, opts: &AttachmentOptions) -> Result<Vec<Attachment>, OpenError> {
    let mut out = Vec::new();
    let aopts = ActionOptions {
        max_target_bytes: opts.max_name_bytes,
        ..ActionOptions::default()
    };
    let root = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"Names").ok())
        .and_then(|n| doc.dereference(n).ok())
        .and_then(|(_, n)| n.as_dict().ok())
        .and_then(|n| n.get(b"EmbeddedFiles").ok());
    if let Some(root) = root {
        let mut stack: Vec<(&Object, usize)> = vec![(root, 0)];
        let mut seen: HashSet<ObjectId> = HashSet::new();
        let mut nodes = 0usize;
        while let Some((o, depth)) = stack.pop() {
            let Ok((id, o)) = doc.dereference(o) else {
                continue;
            };
            if let Some(id) = id
                && !seen.insert(id)
            {
                return Err(OpenError::Invalid);
            }
            nodes += 1;
            if nodes > MAX_TREE_NODES || depth >= MAX_TREE_DEPTH {
                return Err(OpenError::TooLarge(Limit::Attachments));
            }
            let Ok(node) = o.as_dict() else { continue };
            if let Ok(names) = node.get(b"Names").and_then(Object::as_array) {
                for kv in names.chunks(2) {
                    let [k, v] = kv else { continue };
                    let key = doc
                        .dereference(k)
                        .ok()
                        .and_then(|(_, k)| k.as_str().ok())
                        .unwrap_or_default();
                    if key.len() > opts.max_name_bytes {
                        return Err(OpenError::TooLarge(Limit::NameLength));
                    }
                    let Some(fs) = doc.dereference(v).ok().and_then(|(_, f)| f.as_dict().ok())
                    else {
                        continue;
                    };
                    let a = from_filespec(
                        doc,
                        fs,
                        AttachmentSource::Embedded,
                        &decode_text(key),
                        opts,
                        &aopts,
                    )?;
                    add(&mut out, opts, a)?;
                }
            }
            if let Ok(kids) = node.get(b"Kids").and_then(Object::as_array) {
                // 見える順にするため逆に積む
                stack.extend(kids.iter().rev().map(|k| (k, depth + 1)));
            }
        }
    }
    for (page, d) in annotations(doc, opts.max_annots)? {
        if d.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"FileAttachment") {
            continue;
        }
        let Some(fs) = d
            .get(b"FS")
            .ok()
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, f)| f.as_dict().ok())
        else {
            continue;
        };
        let a = from_filespec(
            doc,
            fs,
            AttachmentSource::Annotation { page },
            "",
            opts,
            &aopts,
        )?;
        add(&mut out, opts, a)?;
    }
    Ok(out)
}

fn add(
    out: &mut Vec<Attachment>,
    opts: &AttachmentOptions,
    a: Attachment,
) -> Result<(), OpenError> {
    if out.len() >= opts.max_items {
        return Err(OpenError::TooLarge(Limit::Attachments));
    }
    out.push(a);
    Ok(())
}

fn from_filespec(
    doc: &Document,
    fs: &Dictionary,
    source: AttachmentSource,
    fallback: &str,
    opts: &AttachmentOptions,
    aopts: &ActionOptions,
) -> Result<Attachment, OpenError> {
    let name = filespec_name(doc, fs, aopts)?.unwrap_or_else(|| fallback.to_owned());
    let description = match fs
        .get(b"Desc")
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_str().ok())
    {
        Some(b) if b.len() > opts.max_name_bytes => {
            return Err(OpenError::TooLarge(Limit::NameLength));
        }
        Some(b) => Some(decode_text(b)),
        None => None,
    };
    // 中身のストリームは辞書だけ見る（content には触れない）
    let stream = fs
        .get(b"EF")
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
        .and_then(|ef| ef.get(b"UF").or_else(|_| ef.get(b"F")).ok())
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_stream().ok());
    let mime = stream
        .and_then(|s| s.dict.get(b"Subtype").and_then(Object::as_name).ok())
        .map(|n| String::from_utf8_lossy(n).into_owned());
    let size = stream
        .and_then(|s| s.dict.get(b"Params").ok())
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
        .and_then(|p| p.get(b"Size").and_then(Object::as_i64).ok())
        .and_then(|n| u64::try_from(n).ok());
    Ok(Attachment {
        name,
        source,
        description,
        mime,
        size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::{Limits, open_lopdf};

    fn pdf(objs: &[(u32, String)]) -> Vec<u8> {
        let mut s = String::from("%PDF-1.7\n");
        for (n, b) in objs {
            s += &format!("{n} 0 obj\n{b}\nendobj\n");
        }
        s += "trailer\n<< /Root 1 0 R /Size 99 >>\n";
        s.into_bytes()
    }

    fn doc(cat: &str, annots: &[&str], extra: &[(u32, String)]) -> Document {
        let refs: String = (0..annots.len())
            .map(|i| format!("{} 0 R ", 10 + i))
            .collect();
        let mut o = vec![
            (1, format!("<< /Type /Catalog /Pages 2 0 R {cat} >>")),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (
                3,
                format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [{refs}] >>"),
            ),
        ];
        for (i, a) in annots.iter().enumerate() {
            o.push((10 + i as u32, (*a).to_string()));
        }
        o.extend_from_slice(extra);
        open_lopdf(&pdf(&o), "", &Limits::default()).expect("open")
    }

    fn list(d: &Document) -> Vec<Attachment> {
        attachments(d, &AttachmentOptions::default()).expect("ok")
    }

    /// 30 番: ファイル指定（名前 `name`）、31 番: 中身。
    fn files(name: &str) -> Vec<(u32, String)> {
        vec![
            (
                30,
                format!(
                    "<< /Type /Filespec /F (a.txt) /UF {name} /Desc (memo) /EF << /F 31 0 R >> >>"
                ),
            ),
            (
                31,
                "<< /Type /EmbeddedFile /Subtype /application#2Fpdf /Params << /Size 5 >> /Length 5 >>\nstream\nabcde\nendstream"
                    .into(),
            ),
        ]
    }

    #[test]
    fn attachments_none_is_empty() {
        assert!(list(&doc("", &[], &[])).is_empty());
    }

    #[test]
    fn attachments_embedded_metadata_only() {
        let mut e = files("(a.txt)");
        e.push((20, "<< /Names [(key) 30 0 R] >>".into()));
        let d = doc("/Names << /EmbeddedFiles 20 0 R >>", &[], &e);
        assert_eq!(
            list(&d),
            vec![Attachment {
                name: "a.txt".into(),
                source: AttachmentSource::Embedded,
                description: Some("memo".into()),
                mime: Some("application/pdf".into()),
                size: Some(5),
            }]
        );
    }

    #[test]
    fn attachments_many_in_tree_and_annotation() {
        let mut e = files("(a.txt)");
        e.push((20, "<< /Kids [21 0 R 22 0 R] >>".into()));
        e.push((
            21,
            "<< /Names [(k1) 30 0 R (k2) << /UF (b.txt) >>] >>".into(),
        ));
        e.push((22, "<< /Names [(k3) << /F (c.txt) >>] >>".into()));
        let d = doc(
            "/Names << /EmbeddedFiles 20 0 R >>",
            &["<< /Type /Annot /Subtype /FileAttachment /Rect [0 0 1 1] /FS 30 0 R >>"],
            &e,
        );
        let v = list(&d);
        let got: Vec<_> = v.iter().map(|a| (a.name.as_str(), a.source)).collect();
        assert_eq!(
            got,
            vec![
                ("a.txt", AttachmentSource::Embedded),
                ("b.txt", AttachmentSource::Embedded),
                ("c.txt", AttachmentSource::Embedded),
                ("a.txt", AttachmentSource::Annotation { page: 0 }),
            ]
        );
        assert_eq!(v[1].size, None);
        assert_eq!(v[1].mime, None);
    }

    #[test]
    fn attachments_japanese_name() {
        let mut h = String::from("<FEFF");
        for u in "資料😀.txt".encode_utf16() {
            h.push_str(&format!("{u:04X}"));
        }
        h.push('>');
        let mut e = files(&h);
        e.push((20, "<< /Names [(k) 30 0 R] >>".into()));
        let d = doc("/Names << /EmbeddedFiles 20 0 R >>", &[], &e);
        assert_eq!(list(&d)[0].name, "資料😀.txt");
    }

    #[test]
    fn attachments_tree_cycle_is_invalid() {
        let e = vec![
            (20, "<< /Kids [21 0 R] >>".into()),
            (21, "<< /Kids [20 0 R] >>".into()),
        ];
        let d = doc("/Names << /EmbeddedFiles 20 0 R >>", &[], &e);
        assert_eq!(
            attachments(&d, &AttachmentOptions::default()),
            Err(OpenError::Invalid)
        );
    }

    #[test]
    fn attachments_count_limit_exact_and_over() {
        let mut e = files("(a.txt)");
        e.push((20, "<< /Names [(a) 30 0 R (b) 30 0 R (c) 30 0 R] >>".into()));
        let d = doc("/Names << /EmbeddedFiles 20 0 R >>", &[], &e);
        let o = |n| AttachmentOptions {
            max_items: n,
            ..Default::default()
        };
        assert_eq!(attachments(&d, &o(3)).expect("ok").len(), 3);
        assert_eq!(
            attachments(&d, &o(2)),
            Err(OpenError::TooLarge(Limit::Attachments))
        );
    }

    #[test]
    fn attachments_name_length_limit_exact_and_over() {
        let mut e = files("(abcde)");
        e.push((20, "<< /Names [(k) 30 0 R] >>".into()));
        let d = doc("/Names << /EmbeddedFiles 20 0 R >>", &[], &e);
        let o = |n| AttachmentOptions {
            max_name_bytes: n,
            ..Default::default()
        };
        assert_eq!(attachments(&d, &o(5)).expect("ok").len(), 1);
        assert_eq!(
            attachments(&d, &o(4)),
            Err(OpenError::TooLarge(Limit::NameLength))
        );
    }

    #[test]
    fn attachments_annot_limit_exact_and_over() {
        let a = "<< /Type /Annot /Subtype /FileAttachment /Rect [0 0 1 1] /FS 30 0 R >>";
        let d = doc("", &[a, a], &files("(a.txt)"));
        let o = |n| AttachmentOptions {
            max_annots: n,
            ..Default::default()
        };
        assert_eq!(attachments(&d, &o(2)).expect("ok").len(), 2);
        assert_eq!(
            attachments(&d, &o(1)),
            Err(OpenError::TooLarge(Limit::Annots))
        );
    }
}
