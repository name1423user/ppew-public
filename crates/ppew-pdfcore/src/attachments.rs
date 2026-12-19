//! 添付ファイルの一覧（PD-M2-7a、AC-027）。名前の木 /Names /EmbeddedFiles と、FileAttachment 注釈の
//! /FS を読む。**中身（ストリーム本体）は読まない**。名前・説明・宣言された種類（/Subtype）・
//! 宣言された大きさ（/Params /Size）だけを返す。`extract` が中身を返す（PD-M2-7b）。通信しない。

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::actions::{ActionOptions, annotations, filespec_name};
use crate::load::{Limit, OpenError};
use crate::outline::decode_text;

pub const MAX_ATTACHMENTS: usize = 10_000;
pub const MAX_NAME_BYTES: usize = 1024;
/// 一覧に返す文字列の合計の既定の上限。
pub const MAX_TEXT_TOTAL_BYTES: usize = 8 << 20;
/// 宣言された種類（/Subtype）のバイト数。MIME の型名の上限（127/127）。
const MAX_MIME_BYTES: usize = 255;
const MAX_TREE_DEPTH: usize = 32;
const MAX_TREE_NODES: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttachmentOptions {
    pub max_items: usize,
    /// ファイル名・説明のバイト数。
    pub max_name_bytes: usize,
    /// 調べる注釈の総数。
    pub max_annots: usize,
    /// 取り出し（`extract`）の展開後のバイト数。
    pub max_extract_bytes: usize,
    /// 返す名前・説明・種類の合計のバイト数。
    pub max_total_bytes: usize,
}

impl Default for AttachmentOptions {
    fn default() -> Self {
        Self {
            max_items: MAX_ATTACHMENTS,
            max_name_bytes: MAX_NAME_BYTES,
            max_annots: crate::actions::MAX_ANNOTS,
            max_extract_bytes: MAX_EXTRACT_BYTES,
            max_total_bytes: MAX_TEXT_TOTAL_BYTES,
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
    Ok(collect(doc, opts)?.into_iter().map(|(a, _)| a).collect())
}

/// 添付（と中身のストリームの番号）。
type Found = (Attachment, Option<ObjectId>);

fn collect(doc: &Document, opts: &AttachmentOptions) -> Result<Vec<Found>, OpenError> {
    let mut out = Vec::new();
    let mut total = 0usize;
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
                    add(&mut out, &mut total, opts, a)?;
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
        add(&mut out, &mut total, opts, a)?;
    }
    Ok(out)
}

fn add(
    out: &mut Vec<Found>,
    total: &mut usize,
    opts: &AttachmentOptions,
    a: Found,
) -> Result<(), OpenError> {
    if out.len() >= opts.max_items {
        return Err(OpenError::TooLarge(Limit::Attachments));
    }
    let Attachment {
        name,
        description,
        mime,
        ..
    } = &a.0;
    let len = |s: &Option<String>| s.as_ref().map_or(0, String::len);
    *total = total.saturating_add(name.len() + len(description) + len(mime));
    if *total > opts.max_total_bytes {
        return Err(OpenError::TooLarge(Limit::NameLength));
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
) -> Result<Found, OpenError> {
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
    let (stream_id, stream) = fs
        .get(b"EF")
        .ok()
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
        .and_then(|ef| ef.get(b"UF").or_else(|_| ef.get(b"F")).ok())
        .and_then(|o| doc.dereference(o).ok())
        .map_or((None, None), |(id, o)| (id, o.as_stream().ok()));
    let mime = stream.and_then(|s| s.dict.get(b"Subtype").and_then(Object::as_name).ok());
    if mime.is_some_and(|n| n.len() > MAX_MIME_BYTES) {
        return Err(OpenError::TooLarge(Limit::NameLength));
    }
    let mime = mime.map(|n| String::from_utf8_lossy(n).into_owned());
    let size = stream
        .and_then(|s| s.dict.get(b"Params").ok())
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_dict().ok())
        .and_then(|p| p.get(b"Size").and_then(Object::as_i64).ok())
        .and_then(|n| u64::try_from(n).ok());
    let a = Attachment {
        name,
        source,
        description,
        mime,
        size,
    };
    Ok((a, stream_id.filter(|_| stream.is_some())))
}

/// 取り出しの上限（展開後のバイト数）の既定。
pub const MAX_EXTRACT_BYTES: usize = 64 << 20; // Limits::max_stream_bytes と同じ

/// 添付の中身を返す（展開済み。暗号化は開いた時点で復号済み）。`att` は `attachments` が返した物。
/// 展開の途中で `max_bytes` を超えたら `TooLarge(Extract)`。宣言された大きさは信じず、実サイズを返す。
/// 開かない・実行しない。保存は呼び出し側。
pub fn extract(
    doc: &Document,
    att: &Attachment,
    opts: &AttachmentOptions,
) -> Result<Vec<u8>, OpenError> {
    let id = collect(doc, opts)?
        .into_iter()
        .find(|(a, _)| a == att)
        .and_then(|(_, id)| id)
        .ok_or(OpenError::Invalid)?;
    let stream = doc
        .get_object(id)
        .and_then(Object::as_stream)
        .map_err(|_| OpenError::Invalid)?;
    stream
        .decompressed_content_with_limit(opts.max_extract_bytes)
        .map_err(|e| match e {
            lopdf::Error::Decompress(lopdf::DecompressError::MemoryLimitExceeded { .. }) => {
                OpenError::TooLarge(Limit::Extract)
            }
            _ => OpenError::Invalid,
        })
}

/// Unicode Cf（書式文字）のうち名前に紛れて危ないもの（双方向制御・ゼロ幅・BOM など）。
fn is_format_char(c: char) -> bool {
    matches!(c,
        '\u{AD}' | '\u{600}'..='\u{605}' | '\u{61C}' | '\u{6DD}' | '\u{70F}' | '\u{180E}'
        | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}'
        | '\u{E0001}' | '\u{E0020}'..='\u{E007F}')
}

/// 保存用の安全な名前。パス区切り・制御文字を落とし、`..` と先頭のドットをなくす。空なら `attachment`。
pub fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = base
        .chars()
        .filter(|c| {
            !c.is_control()
                && !is_format_char(*c)
                && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect();
    let t = cleaned
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .trim();
    if t.is_empty() {
        return "attachment".into();
    }
    let t: String = t.chars().take(200).collect();
    // Windows の予約名（拡張子があっても予約）
    let stem = t
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    if reserved { format!("_{t}") } else { t }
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

    fn flate(data: &[u8]) -> Vec<u8> {
        let mut s = lopdf::Stream::new(Dictionary::new(), data.to_vec());
        s.compress().expect("compress");
        s.content
    }

    /// 本体を持つ PDF。`streams` は (番号, 辞書の追加, 中身)。
    fn with_streams(streams: &[(u32, &str, &[u8])], names: &str) -> Document {
        let mut b = String::from("%PDF-1.7\n");
        let mut objs: Vec<(u32, Vec<u8>)> = vec![
            (
                1,
                b"<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles 20 0 R >> >>".to_vec(),
            ),
            (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec()),
            (
                3,
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>".to_vec(),
            ),
            (20, format!("<< /Names [{names}] >>").into_bytes()),
        ];
        for (n, extra, data) in streams {
            let mut v = format!(
                "<< /Type /EmbeddedFile {extra} /Length {} >>\nstream\n",
                data.len()
            )
            .into_bytes();
            v.extend_from_slice(data);
            v.extend_from_slice(b"\nendstream");
            objs.push((*n, v));
        }
        let mut out = std::mem::take(&mut b).into_bytes();
        for (n, body) in objs {
            out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
            out.extend_from_slice(&body);
            out.extend_from_slice(b"\nendobj\n");
        }
        out.extend_from_slice(b"trailer\n<< /Root 1 0 R /Size 99 >>\n");
        open_lopdf(&out, "", &Limits::default()).expect("open")
    }

    #[test]
    fn attachments_extract_plain_and_flate_and_fake_size() {
        let plain = b"hello compressed ".repeat(50);
        let z = flate(&plain);
        let d = with_streams(
            &[
                (31, "/Params << /Size 3 >>", b"plain bytes"),
                (32, "/Filter /FlateDecode", &z),
            ],
            "(k1) << /F (a.txt) /EF << /F 31 0 R >> >> (k2) << /F (b.txt) /EF << /F 32 0 R >> >>",
        );
        let o = AttachmentOptions::default();
        let v = attachments(&d, &o).expect("list");
        assert_eq!(v.len(), 2);
        assert_eq!(extract(&d, &v[0], &o).expect("a"), b"plain bytes");
        assert_eq!(extract(&d, &v[1], &o).expect("b"), plain);
    }

    #[test]
    fn attachments_extract_limit_exact_and_over() {
        let z = flate(&[7u8; 1000]);
        let d = with_streams(
            &[(31, "/Filter /FlateDecode", &z)],
            "(k) << /F (a.bin) /EF << /F 31 0 R >> >>",
        );
        let o = |n| AttachmentOptions {
            max_extract_bytes: n,
            ..Default::default()
        };
        let a = attachments(&d, &o(1000)).expect("l").remove(0);
        assert_eq!(extract(&d, &a, &o(1000)).expect("ok").len(), 1000);
        assert_eq!(
            extract(&d, &a, &o(999)),
            Err(OpenError::TooLarge(Limit::Extract))
        );
    }

    #[test]
    fn attachments_extract_without_stream_or_unknown_is_invalid() {
        let d = with_streams(&[], "(k) << /F (a.txt) >>");
        let o = AttachmentOptions::default();
        let a = attachments(&d, &o).expect("l").remove(0);
        assert_eq!(extract(&d, &a, &o), Err(OpenError::Invalid));
    }

    #[test]
    fn attachments_safe_file_name_cases() {
        assert_eq!(safe_file_name("../evil"), "evil");
        assert_eq!(safe_file_name("..\\..\\evil.exe"), "evil.exe");
        assert_eq!(safe_file_name("/etc/passwd"), "passwd");
        assert_eq!(safe_file_name(".hidden"), "hidden");
        assert_eq!(safe_file_name(".."), "attachment");
        assert_eq!(safe_file_name(""), "attachment");
        assert_eq!(safe_file_name("a/"), "attachment");
        assert_eq!(safe_file_name("a\u{0}b\u{7}.txt"), "ab.txt");
        assert_eq!(safe_file_name("資料😀.txt"), "資料😀.txt");
    }

    fn tree(extra: Vec<(u32, String)>) -> Document {
        doc("/Names << /EmbeddedFiles 20 0 R >>", &[], &extra)
    }

    #[test]
    fn attachments_default_limits_are_fixed() {
        assert_eq!(MAX_ATTACHMENTS, 10_000);
        assert_eq!(MAX_NAME_BYTES, 1024);
        assert_eq!(MAX_EXTRACT_BYTES, 67_108_864);
        let o = AttachmentOptions::default();
        assert_eq!(
            (
                o.max_items,
                o.max_name_bytes,
                o.max_annots,
                o.max_extract_bytes
            ),
            (10_000, 1024, 100_000, 67_108_864)
        );
    }

    #[test]
    fn attachments_tree_node_limit_exact_and_over() {
        // 根1つ + 直接の子 n 個 = n+1 ノード。上限は 100_000
        let wide = |n: usize| tree(vec![(20, format!("<< /Kids [{}] >>", "<< >> ".repeat(n)))]);
        assert!(list(&wide(99_999)).is_empty());
        assert_eq!(
            attachments(&wide(100_000), &AttachmentOptions::default()),
            Err(OpenError::TooLarge(Limit::Attachments))
        );
    }

    #[test]
    fn attachments_tree_depth_limit_exact_and_over() {
        // 深さ 0..n-1 の n ノードの鎖。深さ 32 から失敗
        let chain = |n: u32| {
            tree(
                (0..n)
                    .map(|i| {
                        let kids = if i + 1 < n {
                            format!("/Kids [{} 0 R]", 21 + i)
                        } else {
                            String::new()
                        };
                        (20 + i, format!("<< {kids} >>"))
                    })
                    .collect(),
            )
        };
        assert!(list(&chain(32)).is_empty());
        assert_eq!(
            attachments(&chain(33), &AttachmentOptions::default()),
            Err(OpenError::TooLarge(Limit::Attachments))
        );
    }

    #[test]
    fn attachments_tree_key_length_limit_exact_and_over() {
        let d = tree(vec![
            (30, "<< /UF (a) >>".into()),
            (20, "<< /Names [(abcdefg) 30 0 R] >>".into()),
        ]);
        let o = |n| AttachmentOptions {
            max_name_bytes: n,
            ..Default::default()
        };
        assert_eq!(attachments(&d, &o(7)).expect("ok").len(), 1);
        assert_eq!(
            attachments(&d, &o(6)),
            Err(OpenError::TooLarge(Limit::NameLength))
        );
    }

    #[test]
    fn attachments_description_length_limit_exact_and_over() {
        let d = tree(vec![
            (30, "<< /UF (a) /Desc (abcde) >>".into()),
            (20, "<< /Names [(k) 30 0 R] >>".into()),
        ]);
        let o = |n| AttachmentOptions {
            max_name_bytes: n,
            ..Default::default()
        };
        let v = attachments(&d, &o(5)).expect("ok");
        assert_eq!(v[0].description.as_deref(), Some("abcde"));
        assert_eq!(
            attachments(&d, &o(4)),
            Err(OpenError::TooLarge(Limit::NameLength))
        );
    }

    #[test]
    fn attachments_extract_plain_limit_exact_and_over() {
        let d = with_streams(
            &[(31, "", b"0123456789")],
            "(k) << /F (a.bin) /EF << /F 31 0 R >> >>",
        );
        let o = |n| AttachmentOptions {
            max_extract_bytes: n,
            ..Default::default()
        };
        let a = attachments(&d, &o(10)).expect("l").remove(0);
        assert_eq!(extract(&d, &a, &o(10)).expect("ok"), b"0123456789");
        assert_eq!(
            extract(&d, &a, &o(9)),
            Err(OpenError::TooLarge(Limit::Extract))
        );
    }

    #[test]
    fn attachments_safe_file_name_removes_each_reserved_char() {
        for c in [':', '*', '?', '"', '<', '>', '|', '\t', '\n', '\u{7f}'] {
            assert_eq!(safe_file_name(&format!("a{c}b")), "ab", "{c:?}");
        }
        assert_eq!(safe_file_name("  a b  "), "a b");
        assert_eq!(safe_file_name(".. a"), "a");
        assert_eq!(safe_file_name("x/.y"), "y");
        assert_eq!(safe_file_name("..."), "attachment");
        assert_eq!(safe_file_name(" . "), "attachment");
        assert_eq!(safe_file_name("a.b.c"), "a.b.c");
    }

    #[test]
    fn attachments_safe_file_name_windows_reserved_and_format_chars() {
        assert_eq!(safe_file_name("CON"), "_CON");
        assert_eq!(safe_file_name("con.txt"), "_con.txt");
        assert_eq!(safe_file_name("Nul.tar.gz"), "_Nul.tar.gz");
        assert_eq!(safe_file_name("COM1"), "_COM1");
        assert_eq!(safe_file_name("lpt9.x"), "_lpt9.x");
        assert_eq!(safe_file_name("COM0"), "COM0");
        assert_eq!(safe_file_name("COM10"), "COM10");
        assert_eq!(safe_file_name("CONSOLE"), "CONSOLE");
        assert_eq!(safe_file_name("a.txt. . "), "a.txt");
        assert_eq!(safe_file_name("CON. "), "_CON");
        assert_eq!(safe_file_name("a\u{202E}txt.exe\u{200B}"), "atxt.exe");
        assert_eq!(safe_file_name("\u{FEFF}x"), "x");
    }

    #[test]
    fn attachments_shared_annots_array_is_bounded() {
        // 多数のページが同じ大きな /Annots 配列（辞書でない要素）を共有しても、総数の上限で終わる
        let pages = 2000;
        let kids: String = (0..pages).map(|i| format!("{} 0 R ", 100 + i)).collect();
        let elems = "0 ".repeat(1000);
        let mut o = vec![
            (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
            (
                2,
                format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>"),
            ),
            (3, format!("[{elems}]")),
        ];
        for i in 0..pages {
            o.push((
                100 + i,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Annots 3 0 R >>".to_string(),
            ));
        }
        let d = open_lopdf(&pdf(&o), "", &Limits::default()).expect("open");
        let t = std::time::Instant::now();
        let o = |n| AttachmentOptions {
            max_annots: n,
            ..Default::default()
        };
        assert_eq!(
            attachments(&d, &o(1000)),
            Err(OpenError::TooLarge(Limit::Annots))
        );
        assert_eq!(attachments(&d, &o(2_000_000)).expect("ok").len(), 0);
        assert!(t.elapsed().as_secs() < 30);
        // 1ページ分ちょうどは通り、1つ足りないと超過
        let d1 = doc("", &["null", "null"], &[]);
        assert!(attachments(&d1, &o(2)).is_ok());
        assert_eq!(
            attachments(&d1, &o(1)),
            Err(OpenError::TooLarge(Limit::Annots))
        );
    }

    #[test]
    fn attachments_safe_file_name_length_boundary_in_chars() {
        let n = |k: usize| safe_file_name(&"あ".repeat(k)).chars().count();
        assert_eq!((n(199), n(200), n(201), n(500)), (199, 200, 200, 200));
        assert_eq!(safe_file_name(&"a".repeat(201)), "a".repeat(200));
    }

    /// 名前 3・説明 4・種類 15 バイト。
    #[test]
    fn attachments_total_and_mime_bytes_exact_and_over() {
        let cat = "/Names << /EmbeddedFiles << /Names [(k) 30 0 R] >> >>";
        let d = doc(cat, &[], &files("(abc)"));
        let o = |max_total_bytes| AttachmentOptions {
            max_total_bytes,
            ..Default::default()
        };
        assert_eq!(attachments(&d, &o(22)).expect("ok").len(), 1);
        let over = Err(OpenError::TooLarge(Limit::NameLength));
        assert_eq!(attachments(&d, &o(21)), over);
        let mime = |n: usize| {
            let mut f = files("(abc)");
            f[1].1 = f[1].1.replace("application#2Fpdf", &"m".repeat(n));
            attachments(&doc(cat, &[], &f), &AttachmentOptions::default()).map(|v| v.len())
        };
        assert_eq!(mime(255), Ok(1));
        assert_eq!(mime(256), Err(OpenError::TooLarge(Limit::NameLength)));
    }
}
