//! .rtf と .html への書き出し（UI-2x、SPEC AC-034）。文書は変えない写しで、読み戻しは目的にしない。
//!
//! 出すもの: 段落の揃え・間隔・字下げ、見出し（HTML）、番号と記号（文字として）、文字の太字・斜体・下線・
//! 取り消し線・上付き下付き・フォント・大きさ・色、表（結合・塗り・列幅）、画像（埋め込み）、脚注と文末脚注。
//! HTML は外部の参照を一切書かない（リンクは文字だけ、画像は data: の埋め込み）。
//!
//! shortcut: ヘッダー・フッター・コメント・段組みは出さない。用紙の設定は最初のセクションだけ（RTF）。
//! 変更履歴は「変更後」の姿。入れ子の表は、RTF では外のセルの段落にまとめる。画像は段落の末尾に置く。

use std::fmt::Write;

use crate::model::*;
use crate::numbering::{CellLabels, all_labels};

/// 文字の大きさの指定が無いとき（半ポイント。画面と同じ 10.5pt）。
const DEFAULT_HALF_PT: u32 = 21;
const DEFAULT_FONT: &str = "Yu Mincho";
/// 表の幅の指定が無いときに分ける幅（twip）。
const TABLE_TWIP: u32 = 9000;

/// 段落を出すときに効いている書式。
struct Look {
    size: u32,
    bold: bool,
    italic: bool,
    props: ParaProps,
}

fn look(doc: &Document, p: &Paragraph) -> Look {
    let st = doc.resolve_style(p.style_id.as_deref());
    let st = st.as_ref();
    let mut props = st.map_or_else(|| p.props.clone(), |s| p.props.or(&s.para));
    // 番号の定義の字下げはモデルに無いので、画面と同じ既定（段ごとに 36pt、ぶら下げ 18pt）。
    if let Some(n) = &p.numbering
        && props.left.is_none()
        && props.first_line.is_none()
    {
        props.left = Some(720 * (n.level.min(8) as i32 + 1));
        props.first_line = Some(-360);
    }
    Look {
        size: st
            .and_then(|s| s.size)
            .or(doc.default_size)
            .unwrap_or(DEFAULT_HALF_PT),
        bold: st.and_then(|s| s.bold) == Some(true),
        italic: st.and_then(|s| s.italic) == Some(true),
        props,
    }
}

/// `RRGGBB` だけを通す（文書の値をそのまま書き出しに混ぜない）。
fn rgb(c: &str) -> Option<[u8; 3]> {
    if c.len() != 6 || !c.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(c, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// 記号の番号は Symbol フォントの私用領域の文字のことがあるので、普通の記号にする。
fn label_text(l: &str) -> String {
    l.chars()
        .map(|c| match c {
            '\u{e000}'..='\u{f8ff}' => '\u{2022}',
            c => c,
        })
        .collect()
}

struct Picture<'a> {
    bytes: &'a [u8],
    mime: &'static str,
    /// 大きさ（EMU）。
    size: Option<(u64, u64)>,
}

fn mime(b: &[u8]) -> Option<&'static str> {
    [
        (&b"\x89PNG"[..], "image/png"),
        (b"\xff\xd8", "image/jpeg"),
        (b"GIF8", "image/gif"),
        (b"BM", "image/bmp"),
    ]
    .into_iter()
    .find_map(|(head, m)| b.starts_with(head).then_some(m))
}

/// 段落の画像（読み込んだものと、新しく足したもの）。中身が分からないものは出さない。
fn pictures<'a>(doc: &'a Document, p: &'a Paragraph) -> Vec<Picture<'a>> {
    let old = p.images.iter().filter_map(|&i| {
        let im = doc.images.get(i)?;
        let bytes: &[u8] = doc.media.get(im.part.as_ref()?)?;
        Some((bytes, im.size))
    });
    let new = p
        .runs
        .iter()
        .filter_map(|r| r.new_image.as_ref())
        .map(|n| (&n.bytes[..], Some((n.cx, n.cy))));
    old.chain(new)
        .filter_map(|(bytes, size)| {
            let mime = mime(bytes)?;
            Some(Picture { bytes, mime, size })
        })
        .collect()
}

/// 本文に出てくる順の脚注番号（脚注と文末脚注は別々に数える）。
#[derive(Default)]
struct Notes {
    seen: Vec<(NoteRef, usize)>,
}

impl Notes {
    fn number(&mut self, r: NoteRef) -> usize {
        let n = self
            .seen
            .iter()
            .filter(|(s, _)| s.endnote == r.endnote)
            .count()
            + 1;
        self.seen.push((r, n));
        n
    }
}

fn note_blocks(doc: &Document, r: NoteRef) -> &[Block] {
    doc.footnotes
        .iter()
        .find(|f| f.id == r.id && f.endnote == r.endnote)
        .map_or(&[], |f| &f.blocks)
}

/// 結合の先頭なら（行数, 列数）。結合で隠れるセルは `None`。
fn span(t: &Table, row: usize, col: usize) -> Option<(usize, usize)> {
    for m in &t.layout.merges {
        let inside = (m.row..m.row.saturating_add(m.row_span)).contains(&row)
            && (m.col..m.col.saturating_add(m.col_span)).contains(&col);
        if inside {
            return (m.row == row && m.col == col).then_some((m.row_span, m.col_span));
        }
    }
    Some((1, 1))
}

fn fill(t: &Table, row: usize, col: usize) -> Option<[u8; 3]> {
    t.layout
        .fills
        .iter()
        .find(|f| f.0 == row && f.1 == col)
        .and_then(|f| rgb(&f.2))
}

fn cell_label(labels: &CellLabels, row: usize, col: usize, i: usize) -> Option<&str> {
    labels.get(&(row, col, i)).map(String::as_str)
}

// ---- HTML ----

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\t' | '\n' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &v)| n | u32::from(v) << (16 - 8 * i));
        for i in 0..4 {
            s.push(if i <= c.len() {
                T[(n >> (18 - 6 * i)) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    s
}

struct Html<'a> {
    doc: &'a Document,
    notes: Notes,
    out: String,
}

impl Html<'_> {
    fn run(&mut self, r: &Run, look: &Look) {
        let mut css = String::new();
        if let Some(f) = &r.font {
            // 名前に使える文字だけを残す（引用符や括弧で CSS を足せないように）。
            let f: String = f
                .chars()
                .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
                .collect();
            let _ = write!(css, "font-family:'{f}';");
        }
        let size = r.size.unwrap_or(look.size);
        if size != self.doc.default_size.unwrap_or(DEFAULT_HALF_PT) {
            let _ = write!(css, "font-size:{}pt;", f64::from(size) / 2.0);
        }
        if let Some([a, b, c]) = r.color.as_deref().and_then(rgb) {
            let _ = write!(css, "color:#{a:02x}{b:02x}{c:02x};");
        }
        let tags: Vec<&str> = [
            (r.bold || look.bold, "b"),
            (r.italic || look.italic, "i"),
            (r.underline, "u"),
            (r.strike, "s"),
            (r.vert_align == Some(VertAlign::Superscript), "sup"),
            (r.vert_align == Some(VertAlign::Subscript), "sub"),
        ]
        .into_iter()
        .filter_map(|(on, tag)| on.then_some(tag))
        .collect();
        let text = r
            .text
            .split('\u{c}')
            .map(|s| esc(s).replace('\n', "<br>"))
            .collect::<Vec<_>>()
            .join("<br style=\"page-break-before:always\">");
        if !text.is_empty() {
            for t in &tags {
                let _ = write!(self.out, "<{t}>");
            }
            if css.is_empty() {
                self.out.push_str(&text);
            } else {
                let _ = write!(self.out, "<span style=\"{css}\">{text}</span>");
            }
            for t in tags.iter().rev() {
                let _ = write!(self.out, "</{t}>");
            }
        }
        if let Some(n) = r.note_ref {
            let (k, mark) = if n.endnote { ("e", "*") } else { ("f", "") };
            let i = self.notes.number(n);
            let _ = write!(
                self.out,
                "<sup><a id=\"{k}ref{i}\" href=\"#{k}note{i}\">{mark}{i}</a></sup>"
            );
        }
    }

    fn paragraph(&mut self, p: &Paragraph, label: Option<&str>) {
        let look = look(self.doc, p);
        let heading = p
            .style_id
            .as_deref()
            .and_then(|s| s.strip_prefix("Heading"))
            .and_then(|n| n.parse::<u8>().ok())
            .filter(|n| (1..=6).contains(n));
        let tag = heading.map_or_else(|| "p".into(), |n| format!("h{n}"));
        let pr = &look.props;
        let pt = |t: i32| f64::from(t) / 20.0;
        let mut css = String::new();
        let align = match pr.align {
            Some(Align::Center) => "center",
            Some(Align::Right) => "right",
            Some(Align::Justify | Align::Distribute) => "justify",
            _ => "",
        };
        if !align.is_empty() {
            let _ = write!(css, "text-align:{align};");
        }
        let _ = write!(
            css,
            "margin:{}pt {}pt {}pt {}pt;",
            pr.before.map_or(0.0, |v| pt(v as i32)),
            pr.right.map_or(0.0, pt),
            pr.after.map_or(0.0, |v| pt(v as i32)),
            pr.left.map_or(0.0, pt),
        );
        if let Some(v) = pr.first_line {
            let _ = write!(css, "text-indent:{}pt;", pt(v));
        }
        match pr.line {
            Some((v, LineRule::Auto)) => {
                let _ = write!(css, "line-height:{:.2};", f64::from(v) / 200.0);
            }
            Some((v, _)) => {
                let _ = write!(css, "line-height:{}pt;", pt(v));
            }
            None => {}
        }
        if pr.page_break_before == Some(true) {
            css.push_str("page-break-before:always;");
        }
        // 見出しの大きさと太さは、ランの指定（スタイル）に合わせる。
        if heading.is_some() {
            let _ = write!(
                css,
                "font-size:{}pt;font-weight:normal;",
                f64::from(look.size) / 2.0
            );
        }
        let _ = write!(self.out, "<{tag} style=\"{css}\">");
        let start = self.out.len();
        if let Some(l) = label {
            let _ = write!(self.out, "{}\t", esc(&label_text(l)));
        }
        for r in &p.runs {
            self.run(r, &look);
        }
        for pic in pictures(self.doc, p) {
            let size = pic.size.map_or_else(String::new, |(w, h)| {
                format!(" width=\"{}\" height=\"{}\"", w / 9525, h / 9525)
            });
            let _ = write!(
                self.out,
                "<img alt=\"\"{size} src=\"data:{};base64,{}\">",
                pic.mime,
                base64(pic.bytes)
            );
        }
        if self.out.len() == start {
            self.out.push_str("<br>");
        }
        let _ = writeln!(self.out, "</{tag}>");
    }

    fn table(&mut self, t: &Table, labels: &CellLabels) {
        self.out.push_str("<table>\n");
        for (r, row) in t.rows.iter().enumerate() {
            self.out.push_str("<tr>");
            for (c, cell) in row.cells.iter().enumerate() {
                if c < row.grid_before {
                    self.out.push_str("<td style=\"border:none\"></td>");
                    continue;
                }
                let Some((rs, cs)) = span(t, r, c) else {
                    continue;
                };
                self.out.push_str("<td");
                if rs > 1 {
                    let _ = write!(self.out, " rowspan=\"{rs}\"");
                }
                if cs > 1 {
                    let _ = write!(self.out, " colspan=\"{cs}\"");
                }
                let mut css = String::new();
                if let Some([a, b, c]) = fill(t, r, c) {
                    let _ = write!(css, "background:#{a:02x}{b:02x}{c:02x};");
                }
                if let Some(Some(w)) = t.layout.col_widths.get(c)
                    && cs == 1
                {
                    let _ = write!(css, "width:{}pt;", f64::from(*w) / 20.0);
                }
                if t.layout.border.as_ref().is_some_and(|b| b.width == 0) {
                    css.push_str("border:none;");
                }
                let _ = writeln!(self.out, " style=\"{css}\">");
                for (i, b) in cell.iter().enumerate() {
                    match b {
                        Block::Paragraph(p) => self.paragraph(p, cell_label(labels, r, c, i)),
                        Block::Table(inner) => self.table(inner, &CellLabels::new()),
                        Block::Other(_) => {}
                    }
                }
                self.out.push_str("</td>");
            }
            self.out.push_str("</tr>\n");
        }
        self.out.push_str("</table>\n");
    }

    fn notes(&mut self) {
        // 脚注の中の参照は数えない（増えた分は回さない）。
        let seen = self.notes.seen.clone();
        if seen.is_empty() {
            return;
        }
        self.out.push_str("<hr>\n");
        for endnote in [false, true] {
            for &(r, i) in seen.iter().filter(|s| s.0.endnote == endnote) {
                let (k, mark) = if endnote { ("e", "*") } else { ("f", "") };
                let _ = writeln!(
                    self.out,
                    "<div id=\"{k}note{i}\"><a href=\"#{k}ref{i}\">{mark}{i}</a>"
                );
                for b in note_blocks(self.doc, r) {
                    if let Block::Paragraph(p) = b {
                        self.paragraph(p, None);
                    }
                }
                self.out.push_str("</div>\n");
            }
        }
    }
}

/// .html のバイト列（UTF-8）。`title` はタブに出る名前。
pub fn save_html(doc: &Document, title: &str) -> Vec<u8> {
    let size = f64::from(doc.default_size.unwrap_or(DEFAULT_HALF_PT)) / 2.0;
    let mut h = Html {
        doc,
        notes: Notes::default(),
        out: format!(
            "<!DOCTYPE html>\n<html lang=\"ja\">\n<head>\n<meta charset=\"utf-8\">\n\
             <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'\">\n\
             <title>{}</title>\n<style>\nbody{{font-family:'{DEFAULT_FONT}',serif;font-size:{size}pt;max-width:40em;margin:2em auto;padding:0 1em}}\n\
             p,h1,h2,h3,h4,h5,h6{{white-space:pre-wrap}}\ntable{{border-collapse:collapse}}\ntd{{border:1px solid #000;padding:2pt 4pt;vertical-align:top}}\n</style>\n</head>\n<body>\n",
            esc(title)
        ),
    };
    for (b, (label, cells)) in doc.body.iter().zip(all_labels(doc)) {
        match b {
            Block::Paragraph(p) => h.paragraph(p, label.as_deref()),
            Block::Table(t) => h.table(t, &cells),
            Block::Other(_) => {}
        }
    }
    h.notes();
    h.out.push_str("</body>\n</html>\n");
    h.out.into_bytes()
}

// ---- RTF ----

fn rtf_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '\\' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\line "),
            '\t' => out.push_str("\\tab "),
            '\u{c}' => out.push_str("\\page "),
            c if c.is_control() => {}
            c if c.is_ascii() => out.push(c),
            c => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{}?", *u as i16);
                }
            }
        }
    }
}

struct Rtf<'a> {
    doc: &'a Document,
    notes: Notes,
    fonts: Vec<String>,
    colors: Vec<[u8; 3]>,
    out: String,
}

/// 表の中での色・フォントの番号（無ければ足す）。
fn index_of<T: PartialEq>(list: &mut Vec<T>, v: T) -> usize {
    list.iter().position(|x| *x == v).unwrap_or_else(|| {
        list.push(v);
        list.len() - 1
    })
}

impl Rtf<'_> {
    fn run(&mut self, r: &Run, look: &Look) {
        let font = r
            .font
            .as_ref()
            .map_or(0, |f| index_of(&mut self.fonts, f.clone()));
        let _ = write!(
            self.out,
            "{{\\plain\\f{font}\\fs{}",
            r.size.unwrap_or(look.size)
        );
        for (on, word) in [
            (r.bold || look.bold, "\\b"),
            (r.italic || look.italic, "\\i"),
            (r.underline, "\\ul"),
            (r.strike, "\\strike"),
            (r.vert_align == Some(VertAlign::Superscript), "\\super"),
            (r.vert_align == Some(VertAlign::Subscript), "\\sub"),
        ] {
            if on {
                self.out.push_str(word);
            }
        }
        if let Some(c) = r.color.as_deref().and_then(rgb) {
            // 色の表の 0 番は「自動」。
            let _ = write!(self.out, "\\cf{}", index_of(&mut self.colors, c) + 1);
        }
        self.out.push(' ');
        rtf_text(&r.text, &mut self.out);
        self.out.push('}');
        if let Some(n) = r.note_ref {
            let i = self.notes.number(n);
            let kind = if n.endnote { "\\ftnalt" } else { "" };
            let _ = write!(
                self.out,
                "{{\\super {i}}}{{\\footnote{kind}\\pard\\plain\\fs{} {{\\super {i}}} ",
                look.size
            );
            let text: Vec<String> = note_blocks(self.doc, n)
                .iter()
                .filter_map(|b| match b {
                    Block::Paragraph(p) => Some(p.runs.iter().map(|r| r.text.as_str()).collect()),
                    _ => None,
                })
                .collect();
            rtf_text(&text.join("\n"), &mut self.out);
            self.out.push('}');
        }
    }

    /// 段落の中身（末尾の `\par`・`\cell` は呼ぶ側が付ける）。
    fn paragraph(&mut self, p: &Paragraph, label: Option<&str>, in_table: bool) {
        let look = look(self.doc, p);
        let pr = &look.props;
        self.out.push_str("\\pard");
        if in_table {
            self.out.push_str("\\intbl");
        }
        self.out.push_str(match pr.align {
            Some(Align::Center) => "\\qc",
            Some(Align::Right) => "\\qr",
            Some(Align::Justify) => "\\qj",
            Some(Align::Distribute) => "\\qd",
            _ => "",
        });
        for (v, word) in [
            (pr.left, "li"),
            (pr.right, "ri"),
            (pr.first_line, "fi"),
            (pr.before.map(|v| v as i32), "sb"),
            (pr.after.map(|v| v as i32), "sa"),
        ] {
            if let Some(v) = v {
                let _ = write!(self.out, "\\{word}{v}");
            }
        }
        if let Some((v, rule)) = pr.line {
            let _ = match rule {
                LineRule::Auto => write!(self.out, "\\sl{v}\\slmult1"),
                LineRule::Exact => write!(self.out, "\\sl-{v}\\slmult0"),
                LineRule::AtLeast => write!(self.out, "\\sl{v}\\slmult0"),
            };
        }
        if pr.page_break_before == Some(true) {
            self.out.push_str("\\pagebb");
        }
        self.out.push(' ');
        if let Some(l) = label {
            let _ = write!(self.out, "{{\\plain\\fs{} ", look.size);
            rtf_text(&label_text(l), &mut self.out);
            self.out.push_str("\\tab }");
        }
        for r in &p.runs {
            self.run(r, &look);
        }
        for pic in pictures(self.doc, p) {
            let blip = match pic.mime {
                "image/png" => "\\pngblip",
                "image/jpeg" => "\\jpegblip",
                _ => continue, // RTF に入れられる形式だけ
            };
            let _ = write!(self.out, "{{\\pict{blip}");
            if let Some((w, h)) = pic.size {
                let _ = write!(self.out, "\\picwgoal{}\\pichgoal{}", w / 635, h / 635);
            }
            self.out.push(' ');
            for b in pic.bytes {
                let _ = write!(self.out, "{b:02x}");
            }
            self.out.push('}');
        }
    }

    /// セルの中の段落を順に（入れ子の表は中身の段落を並べる）。
    fn cell_paragraphs<'b>(cell: &'b [Block], out: &mut Vec<(usize, &'b Paragraph)>) {
        for (i, b) in cell.iter().enumerate() {
            match b {
                Block::Paragraph(p) => out.push((i, p)),
                Block::Table(t) => {
                    for c in t.rows.iter().flat_map(|r| &r.cells) {
                        Self::cell_paragraphs(c, out);
                    }
                }
                Block::Other(_) => {}
            }
        }
    }

    fn table(&mut self, t: &Table, labels: &CellLabels) {
        let cols = t.cols().max(1);
        let even = TABLE_TWIP / cols as u32;
        for (r, row) in t.rows.iter().enumerate() {
            self.out.push_str("\\trowd");
            let mut right = 0u32;
            for c in 0..row.cells.len() {
                for m in &t.layout.merges {
                    let cols_in = (m.col..m.col.saturating_add(m.col_span)).contains(&c);
                    let rows_in = (m.row..m.row.saturating_add(m.row_span)).contains(&r);
                    if cols_in && rows_in {
                        if m.col_span > 1 {
                            self.out
                                .push_str(if c == m.col { "\\clmgf" } else { "\\clmrg" });
                        }
                        if m.row_span > 1 {
                            self.out
                                .push_str(if r == m.row { "\\clvmgf" } else { "\\clvmrg" });
                        }
                    }
                }
                if t.layout.border.as_ref().is_none_or(|b| b.width != 0) && c >= row.grid_before {
                    self.out.push_str(
                        "\\clbrdrt\\brdrs\\clbrdrl\\brdrs\\clbrdrb\\brdrs\\clbrdrr\\brdrs",
                    );
                }
                if let Some(color) = fill(t, r, c) {
                    let i = index_of(&mut self.colors, color) + 1;
                    let _ = write!(self.out, "\\clcbpat{i}");
                }
                let w = t.layout.col_widths.get(c).copied().flatten();
                right = right.saturating_add(w.unwrap_or(even));
                let _ = write!(self.out, "\\cellx{right}");
            }
            self.out.push('\n');
            for (c, cell) in row.cells.iter().enumerate() {
                let mut paras = vec![];
                Self::cell_paragraphs(cell, &mut paras);
                if paras.is_empty() {
                    self.out.push_str("\\pard\\intbl ");
                }
                for (k, (i, p)) in paras.iter().enumerate() {
                    if k > 0 {
                        self.out.push_str("\\par\n");
                    }
                    self.paragraph(p, cell_label(labels, r, c, *i), true);
                }
                self.out.push_str("\\cell\n");
            }
            self.out.push_str("\\row\n");
        }
    }
}

/// .rtf のバイト列（ASCII。ほかの文字は `\u`）。
pub fn save_rtf(doc: &Document) -> Vec<u8> {
    let mut r = Rtf {
        doc,
        notes: Notes::default(),
        fonts: vec![DEFAULT_FONT.into()],
        colors: vec![],
        out: String::new(),
    };
    for (b, (label, cells)) in doc.body.iter().zip(all_labels(doc)) {
        match b {
            Block::Paragraph(p) => {
                r.paragraph(p, label.as_deref(), false);
                r.out.push_str("\\par\n");
            }
            Block::Table(t) => r.table(t, &cells),
            Block::Other(_) => {}
        }
    }
    let mut head = String::from("{\\rtf1\\ansi\\ansicpg1252\\uc1\\deff0\n{\\fonttbl");
    for (i, f) in r.fonts.iter().enumerate() {
        let _ = write!(head, "{{\\f{i} ");
        rtf_text(&f.replace(';', ""), &mut head);
        head.push_str(";}");
    }
    head.push_str("}\n{\\colortbl;");
    for [a, b, c] in &r.colors {
        let _ = write!(head, "\\red{a}\\green{b}\\blue{c};");
    }
    head.push_str("}\n");
    if let Some(s) = doc.sections.first() {
        if let Some((w, h)) = s.page_size {
            let _ = write!(head, "\\paperw{w}\\paperh{h}");
        }
        if let Some([t, rt, b, l]) = s.margins {
            let _ = write!(head, "\\margt{t}\\margr{rt}\\margb{b}\\margl{l}");
        }
        if s.landscape {
            head.push_str("\\landscape");
        }
        head.push('\n');
    }
    if doc.mirror_margins {
        head.push_str("\\margmirror\n");
    }
    head.push_str(&r.out);
    head.push('}');
    head.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rtf::load_rtf_bytes;

    fn para(text: &str) -> Block {
        Block::Paragraph(Paragraph {
            runs: vec![Run {
                text: text.into(),
                bold: true,
                color: Some("FF0000".into()),
                ..Default::default()
            }],
            ..Default::default()
        })
    }

    fn sample() -> Document {
        let row = |a: &str, b: &str| TableRow {
            cells: vec![vec![para(a)], vec![para(b)]],
            ..Default::default()
        };
        Document {
            body: vec![
                para("<a href=\"http://x\">&{\\}\t日本𠮷"),
                Block::Table(Table::from_uneven(vec![row("甲", "乙"), row("丙", "丁")])),
                para("末"),
            ],
            ..Default::default()
        }
    }

    fn texts(blocks: &[Block], out: &mut Vec<String>) {
        for b in blocks {
            match b {
                Block::Paragraph(p) => out.push(p.runs.iter().map(|r| r.text.as_str()).collect()),
                Block::Table(t) => t
                    .rows
                    .iter()
                    .flat_map(|r| &r.cells)
                    .for_each(|c| texts(c, out)),
                Block::Other(_) => {}
            }
        }
    }

    #[test]
    fn rtf_reads_back_with_the_same_text() {
        let doc = sample();
        let bytes = save_rtf(&doc);
        assert!(bytes.is_ascii());
        let back = load_rtf_bytes(&bytes).expect("rtf");
        assert!(!back.replaced);
        let (mut a, mut b) = (vec![], vec![]);
        texts(&doc.body, &mut a);
        texts(&back.doc.body, &mut b);
        assert_eq!(a, b);
        let s = String::from_utf8(bytes).expect("ascii");
        assert!(s.contains("\\red255\\green0\\blue0;") && s.contains("\\b\\cf1"));
    }

    #[test]
    fn html_escapes_text_and_refers_to_nothing_outside() {
        let mut doc = sample();
        if let Block::Paragraph(p) = &mut doc.body[2] {
            p.runs[0].md_link = Some(MdLink {
                url: "http://example.com/x.png".into(),
                image: true,
            });
            p.runs[0].font = Some("a';x:url(http://y)".into());
            p.runs[0].color = Some("red;}".into());
        }
        let s = String::from_utf8(save_html(&doc, "<t>")).expect("utf8");
        assert!(s.contains("&lt;a href=&quot;http://x&quot;&gt;&amp;{\\}\t日本𠮷"));
        assert!(s.contains("<title>&lt;t&gt;</title>"));
        assert!(s.contains("<b><span style=\"color:#ff0000;\">甲</span></b>"));
        assert!(!s.contains("example.com") && !s.contains("url(") && !s.contains("red;"));
        assert!(!s.contains("<a href=\"http") && !s.contains("src=\"http"));
    }

    #[test]
    fn base64_pads() {
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
