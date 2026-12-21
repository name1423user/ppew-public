//! .txt と .md のそのままの保存（WR-M5-1g、SPEC:113・156、AC-005）。
//!
//! .txt は開いた時の文字コード・改行・末尾の改行を保って書く。読めない文字を置き換えて読んだ
//! ものと、その文字コードで書けない文字を含むものは断る（元の文字が失われるため。D-065）。
//! .md は段落・見出し・箇条書き・太字・斜体・表を Markdown で書く。
//! shortcut: Markdown の記号のエスケープはしない（本文に `*` や `#` があるとそのまま出る）。必要になったら足す。

use crate::formats::decode_text;
use crate::model::*;
use crate::numbering::labels;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    ShiftJis,
}

/// 開いた時の .txt の形。保存で同じ形に戻す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextFormat {
    pub encoding: TextEncoding,
    pub crlf: bool,
    pub final_newline: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveTextError {
    /// 読めない文字を置き換えて開いた（上書きすると元の文字が消える）。
    Replaced,
    /// 元の文字コードで書けない文字がある。
    Unencodable,
}

impl std::fmt::Display for SaveTextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SaveTextError::Replaced => {
                "読めない文字を置き換えて開いたため、上書きできません。.docx で別名保存してください"
            }
            SaveTextError::Unencodable => {
                "元の文字コードで書けない文字があります。.docx で別名保存してください"
            }
        })
    }
}

impl std::error::Error for SaveTextError {}

/// 元のバイト列から形を調べる（`decode_text` と同じ順で判定）。
pub fn detect_format(bytes: &[u8]) -> TextFormat {
    let encoding = match encoding_rs::Encoding::for_bom(bytes) {
        Some((e, _)) if e == encoding_rs::UTF_16LE => TextEncoding::Utf16Le,
        Some((e, _)) if e == encoding_rs::UTF_16BE => TextEncoding::Utf16Be,
        Some(_) => TextEncoding::Utf8Bom,
        None if std::str::from_utf8(bytes).is_ok() => TextEncoding::Utf8,
        None => TextEncoding::ShiftJis,
    };
    let (text, _) = decode_text(bytes);
    TextFormat {
        encoding,
        crlf: text.find('\n').is_some_and(|i| text[..i].ends_with('\r')),
        final_newline: text.ends_with('\n'),
    }
}

fn plain(blocks: &[Block], out: &mut Vec<String>) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => out.push(p.runs.iter().map(|r| r.text.as_str()).collect()),
            Block::Table(t) => {
                for row in &t.rows {
                    for cell in &row.cells {
                        plain(cell, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn join(lines: &[String], f: &TextFormat) -> String {
    let nl = if f.crlf { "\r\n" } else { "\n" };
    let mut s = lines.join(nl);
    if f.final_newline {
        s.push_str(nl);
    }
    s
}

fn encode(s: &str, enc: TextEncoding) -> Result<Vec<u8>, SaveTextError> {
    Ok(match enc {
        TextEncoding::Utf8 => s.as_bytes().to_vec(),
        TextEncoding::Utf8Bom => [&[0xEF, 0xBB, 0xBF][..], s.as_bytes()].concat(),
        TextEncoding::Utf16Le => [
            &[0xFF, 0xFE][..],
            &s.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        ]
        .concat(),
        TextEncoding::Utf16Be => [
            &[0xFE, 0xFF][..],
            &s.encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect::<Vec<_>>(),
        ]
        .concat(),
        TextEncoding::ShiftJis => {
            let (b, _, bad) = encoding_rs::SHIFT_JIS.encode(s);
            if bad {
                return Err(SaveTextError::Unencodable);
            }
            b.into_owned()
        }
    })
}

/// .txt のバイト列を作る。`replaced` は読み込み時の `Loaded::replaced`。
pub fn save_txt(
    doc: &Document,
    fmt: &TextFormat,
    replaced: bool,
) -> Result<Vec<u8>, SaveTextError> {
    if replaced {
        return Err(SaveTextError::Replaced);
    }
    let mut lines = vec![];
    plain(&doc.body, &mut lines);
    encode(&join(&lines, fmt), fmt.encoding)
}

fn md_runs(p: &Paragraph) -> String {
    let mut s = String::new();
    for r in &p.runs {
        let m = match (r.bold, r.italic) {
            (true, true) => "***",
            (true, false) => "**",
            (false, true) => "*",
            _ => "",
        };
        if m.is_empty() || r.text.trim().is_empty() {
            s.push_str(&r.text);
        } else {
            s.push_str(&format!("{m}{}{m}", r.text));
        }
    }
    s
}

fn md_cell(blocks: &[Block]) -> String {
    let mut v = vec![];
    for b in blocks {
        if let Block::Paragraph(p) = b {
            v.push(md_runs(p));
        }
    }
    v.join(" ").replace('|', "\\|")
}

fn md_lines(doc: &Document) -> Vec<String> {
    let labels = labels(doc);
    let mut out: Vec<String> = vec![];
    for (i, b) in doc.body.iter().enumerate() {
        match b {
            Block::Paragraph(p) => {
                let text = md_runs(p);
                let head = p
                    .style_id
                    .as_deref()
                    .and_then(|s| s.strip_prefix("Heading"))
                    .and_then(|n| n.parse::<usize>().ok())
                    .filter(|n| (1..=6).contains(n));
                let line = match (head, &p.numbering) {
                    (Some(n), _) => format!("{} {text}", "#".repeat(n)),
                    (None, Some(r)) => {
                        let ordered = labels[i].as_deref().is_some_and(|l| {
                            l.ends_with('.')
                                && l.chars().next().is_some_and(|c| c.is_alphanumeric())
                        });
                        let mark = if ordered {
                            labels[i].clone().unwrap_or_default()
                        } else {
                            "-".into()
                        };
                        format!("{}{mark} {text}", "  ".repeat(r.level as usize))
                    }
                    _ if p.style_id.as_deref() == Some("Code") => format!("    {text}"),
                    _ => text,
                };
                out.push(line);
            }
            Block::Table(t) => {
                for (k, row) in t.rows.iter().enumerate() {
                    let cells: Vec<String> = row.cells.iter().map(|c| md_cell(c)).collect();
                    out.push(format!("| {} |", cells.join(" | ")));
                    if k == 0 {
                        out.push(format!("|{}|", vec![" --- "; cells.len().max(1)].join("|")));
                    }
                }
            }
            _ => {}
        }
        // 段落と段落の間は空行（箇条書きの続きは詰める）
        let next_list =
            matches!(doc.body.get(i + 1), Some(Block::Paragraph(q)) if q.numbering.is_some());
        let this_list = matches!(b, Block::Paragraph(p) if p.numbering.is_some());
        if i + 1 < doc.body.len() && !(this_list && next_list) {
            out.push(String::new());
        }
    }
    out
}

/// .md のバイト列を作る（文字コードは UTF-8、読めない文字を置き換えて開いたものは断る）。
pub fn save_md(doc: &Document, replaced: bool) -> Result<Vec<u8>, SaveTextError> {
    if replaced {
        return Err(SaveTextError::Replaced);
    }
    Ok(format!("{}\n", md_lines(doc).join("\n")).into_bytes())
}
