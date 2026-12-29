//! .txt と .md のそのままの保存（WR-M5-1g、SPEC:113・156、AC-005）。
//!
//! .txt は開いた時の文字コード・改行・末尾の改行を保って書く。読めない文字を置き換えて読んだ
//! ものと、その文字コードで書けない文字を含むものは断る（元の文字が失われるため。D-065）。
//! .md は段落・見出し・箇条書き・太字・斜体・表を Markdown で書く。
//! Markdown の記号は `\` で逃がす（WR-M4-6a）。書けない書式の一覧は `markdown_losses`。
//! shortcut: 段落の先頭の空白（4つ以上でコードになる）と、ラン内の改行（`\n`）は逃がさない。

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
    /// 読めない文字を置き換えた・表せない要素があった（上書きすると元の内容が消える）。
    Replaced,
    /// 元の文字コードで書けない文字がある。
    Unencodable,
}

impl std::fmt::Display for SaveTextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SaveTextError::Replaced => {
                "読めない文字や書き戻せない要素があるため、上書きできません。.docx で別名保存してください"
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
    plain(&doc.without_hidden().body, &mut lines);
    encode(&join(&lines, fmt), fmt.encoding)
}

/// 本文の文字を Markdown の記号として読まれないようにする。
fn md_escape(t: &str) -> String {
    let mut s = String::with_capacity(t.len());
    for c in t.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '>' | '&') {
            s.push('\\');
        }
        s.push(c);
    }
    s
}

/// 行の先頭で見出し・箇条書き・引用・番号・区切り線に読まれる記号を逃がす（普通の段落だけ）。
fn md_line_start(t: String) -> String {
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && matches!(t[digits..].chars().next(), Some('.' | ')')) {
        return format!("{}\\{}", &t[..digits], &t[digits..]);
    }
    if t.starts_with(['#', '-', '+', '=', '~']) {
        return format!("\\{t}");
    }
    t
}

fn md_runs(p: &Paragraph) -> String {
    let code = p.style_id.as_deref() == Some("Code");
    let mut s = String::new();
    for r in &p.runs {
        let text = if code {
            r.text.clone()
        } else {
            md_escape(&r.text)
        };
        let m = match (r.bold, r.italic) {
            (true, true) => "***",
            (true, false) => "**",
            (false, true) => "*",
            _ => "",
        };
        let text = if m.is_empty() || r.text.trim().is_empty() {
            text
        } else {
            format!("{m}{text}{m}")
        };
        // .docx から読んだリンクも行き先を書く
        let url = r.link.as_ref().and_then(|l| l.url.clone());
        let link = r
            .md_link
            .clone()
            .or_else(|| url.map(|url| MdLink { url, image: false }));
        match &link {
            Some(l) => {
                // 空白・かっこを含む行き先は <> で囲む（改行を含むものは書けないので空白にする）
                let u = l.url.replace(['\n', '\r'], " ");
                let u = if u.contains([' ', '(', ')', '<', '>']) || u.is_empty() {
                    format!("<{}>", u.replace('<', "%3C").replace('>', "%3E"))
                } else {
                    u
                };
                let bang = if l.image { "!" } else { "" };
                let text = if l.image && r.text == crate::formats::BARE_IMAGE {
                    String::new()
                } else {
                    text
                };
                s.push_str(&format!("{bang}[{text}]({u})"));
            }
            None => s.push_str(&text),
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
                let line = match (head, doc.numbering_of(p)) {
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
                    _ => md_line_start(text),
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
        let next_list = matches!(doc.body.get(i + 1), Some(Block::Paragraph(q)) if doc.numbering_of(q).is_some());
        let this_list = matches!(b, Block::Paragraph(p) if doc.numbering_of(p).is_some());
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
    let doc = doc.without_hidden();
    Ok(format!("{}\n", md_lines(&doc).join("\n")).into_bytes())
}

/// .txt にできない物の一覧（文字だけが残る）。.md で消える物に、.md なら書ける書式も足す。
pub fn text_losses(doc: &Document) -> Vec<String> {
    let mut out: std::collections::BTreeSet<String> = markdown_losses(doc).into_iter().collect();
    text_lose_in(doc, &doc.body, &mut out);
    out.into_iter().collect()
}

fn text_lose_in(doc: &Document, blocks: &[Block], out: &mut std::collections::BTreeSet<String>) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                if !matches!(p.style_id.as_deref(), None | Some("Normal")) {
                    out.insert("段落のスタイル".into());
                }
                if doc.numbering_of(p).is_some() {
                    out.insert("箇条書き・番号".into());
                }
                if p.runs.iter().any(|r| {
                    r.bold
                        || r.italic
                        || r.underline
                        || r.strike
                        || r.vert_align.is_some()
                        || r.font.is_some()
                        || r.size.is_some()
                        || r.color.is_some()
                }) {
                    out.insert("文字の書式".into());
                }
                if p.runs
                    .iter()
                    .any(|r| r.link.is_some() || r.md_link.is_some())
                {
                    out.insert("リンク".into());
                }
            }
            Block::Table(t) => {
                out.insert("表".into());
                for c in t.rows.iter().flat_map(|r| &r.cells) {
                    text_lose_in(doc, c, out);
                }
            }
            _ => {}
        }
    }
}

fn lose_in(blocks: &[Block], out: &mut std::collections::BTreeSet<&'static str>) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                let head = p
                    .style_id
                    .as_deref()
                    .is_some_and(|s| s.strip_prefix("Heading").is_some_and(|n| n.len() == 1));
                if !matches!(p.style_id.as_deref(), None | Some("Normal" | "Code")) && !head {
                    out.insert("段落のスタイル");
                }
                if p.props != ParaProps::default() {
                    out.insert("段落の間隔・インデント・改ページ");
                }
                if p.runs
                    .iter()
                    .any(|r| r.link.as_ref().is_some_and(|l| l.url.is_none()))
                {
                    out.insert("文書の中へのリンク");
                }
                if !p.images.is_empty() || p.runs.iter().any(|r| r.new_image.is_some()) {
                    out.insert("画像");
                }
                if !p.fields.is_empty() || p.runs.iter().any(|r| r.new_field.is_some()) {
                    out.insert("フィールド（ページ番号・目次など）");
                }
                if !p.revisions.is_empty() {
                    out.insert("変更履歴");
                }
                if p.runs.iter().any(|r| r.hidden) {
                    out.insert("隠し文字");
                }
                if p.runs.iter().any(|r| r.note_ref.is_some()) {
                    out.insert("脚注の参照");
                }
                // 太字・斜体のほかの、ランに直接指定した書式は md に書けない。
                if p.runs.iter().any(|r| {
                    r.underline
                        || r.strike
                        || r.vert_align.is_some()
                        || r.font.is_some()
                        || r.size.is_some()
                        || r.color.is_some()
                }) {
                    out.insert("文字の書式");
                }
                if p.runs.iter().any(|r| r.text.contains('\u{c}')) {
                    out.insert("改ページ");
                }
            }
            Block::Table(t) => {
                if t.layout != TableLayout::default() {
                    out.insert("表の幅・結合・罫線・塗り");
                }
                for c in t.rows.iter().flat_map(|r| &r.cells) {
                    if c.iter()
                        .filter(|b| matches!(b, Block::Paragraph(_)))
                        .count()
                        > 1
                    {
                        out.insert("セルの中の段落（1行にまとまります）");
                    }
                    if c.iter().any(|b| matches!(b, Block::Table(_))) {
                        out.insert("表の中の表");
                    }
                    lose_in(c, out);
                }
            }
            Block::Other(_) => {
                out.insert("図形などの要素");
            }
        }
    }
}

/// Markdown にできない書式の一覧（保存前の「消えます（〇〇）」の確認に使う。重複なし・並びは固定）。
/// .md を開いただけの文書では空になる。
pub fn markdown_losses(doc: &Document) -> Vec<String> {
    let mut out = std::collections::BTreeSet::new();
    lose_in(&doc.body, &mut out);
    if !doc.images.is_empty() {
        out.insert("画像");
    }
    if !doc.footnotes.is_empty() {
        out.insert("脚注・文末脚注");
    }
    if !doc.comments.is_empty() {
        out.insert("コメント");
    }
    if !doc.headers_footers.is_empty() {
        out.insert("ヘッダー・フッター");
    }
    if doc.sections.len() > 1
        || doc
            .sections
            .iter()
            .any(|s| s.columns > 1 || s.landscape || s.title_pg || s.vertical)
    {
        out.insert("ページ設定（段・向き・セクション）");
    }
    out.into_iter().map(String::from).collect()
}

#[cfg(test)]
mod link_tests {
    use super::*;
    use crate::model::{Hyperlink, Run};

    #[test]
    fn markdown_keeps_loaded_links_and_names_the_ones_it_cannot() {
        let link = |url: Option<&str>| Run {
            text: "a".into(),
            link: Some(Hyperlink {
                url: url.map(Into::into),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut d = Document::new_blank();
        d.body = vec![Block::Paragraph(Paragraph {
            runs: vec![link(Some("https://example.com/"))].into(),
            ..Default::default()
        })];
        let md = save_md(&d, false).unwrap_or_default();
        assert_eq!(md, b"[a](https://example.com/)\n");
        assert!(markdown_losses(&d).is_empty());
        d.body = vec![Block::Paragraph(Paragraph {
            runs: vec![link(None)].into(),
            ..Default::default()
        })];
        assert_eq!(markdown_losses(&d), ["文書の中へのリンク"]);
    }
}
