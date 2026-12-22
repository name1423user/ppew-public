//! .rtf の読み込み（WR-M2-4b）。自作の読み取り（TBD-001、D-xxx 案: docs/writer/RTF-CRATES.md の候補は
//! unwrap・上限なしで使えない）。依存は encoding_rs（`\ansicpg`・`\'hh` の文字コード）だけ。
//!
//! 上限: 入力の大きさ（`MAX_TEXT_BYTES`）、段落・表の行・セルの合計と文字の区切りの数（`MAX_BLOCKS`、読みながら数える）、グループの入れ子 [`MAX_DEPTH`]、`\binN` は残りのバイト数まで。
//! 外部の画像・オブジェクトは読まない（`pict`・`object` は読み飛ばす）。
//!
//! shortcut: 文字の太字・斜体と段落・表（結合なし）・タブ・改ページ・改行だけ読む。フォントの名前・大きさ・
//! 色・配置・スタイル・リスト・画像・脚注・ヘッダーフッターは読まない。途中で切れた RTF は読めた所までを
//! 開き、`replaced`（上書き保存は断る）にする。

use crate::docx::LoadError;
use crate::formats::{
    Loaded, MAX_BLOCKS, MAX_TEXT_BYTES, add_default_defs, check_blocks, check_size,
};
use crate::model::*;
use encoding_rs::Encoding;

/// グループ（`{`）の入れ子の上限。
pub const MAX_DEPTH: usize = 64;

/// 中身を読まない行き先。
const SKIP: &[&str] = &[
    "fonttbl",
    "colortbl",
    "stylesheet",
    "info",
    "pict",
    "object",
    "header",
    "footer",
    "headerl",
    "headerr",
    "headerf",
    "footerl",
    "footerr",
    "footerf",
    "footnote",
    "listtable",
    "listoverridetable",
    "revtbl",
    "rsidtbl",
    "generator",
    "themedata",
    "colorschememapping",
    "datastore",
    "latentstyles",
    "fldinst",
    "bkmkstart",
    "bkmkend",
    "xmlnstbl",
    "userprops",
    "nonshppict",
    "shpinst",
    "private1",
];

pub fn load_rtf_bytes(bytes: &[u8]) -> Result<Loaded, LoadError> {
    load_rtf_limited(bytes, MAX_TEXT_BYTES)
}

pub fn load_rtf_limited(bytes: &[u8], max: usize) -> Result<Loaded, LoadError> {
    load_rtf_with_blocks(bytes, max, MAX_BLOCKS)
}

pub fn load_rtf_with_blocks(
    bytes: &[u8],
    max: usize,
    max_blocks: usize,
) -> Result<Loaded, LoadError> {
    check_size(bytes, max)?;
    let head = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if !head.starts_with(b"{\\rtf") {
        return Err(LoadError::BadFormat);
    }
    let mut p = Parser::new(bytes, max_blocks);
    p.run()?;
    let body = p.finish();
    p.check_limit()?;
    let mut doc = Document {
        body,
        ..Default::default()
    };
    add_default_defs(&mut doc);
    Ok(Loaded {
        doc,
        replaced: p.replaced,
    })
}

fn codec_of(cp: i64) -> &'static Encoding {
    match cp {
        932 => encoding_rs::SHIFT_JIS,
        936 => encoding_rs::GBK,
        949 => encoding_rs::EUC_KR,
        950 => encoding_rs::BIG5,
        65001 => encoding_rs::UTF_8,
        874 | 1250..=1258 => Encoding::for_label(format!("windows-{cp}").as_bytes())
            .unwrap_or(encoding_rs::WINDOWS_1252),
        _ => encoding_rs::WINDOWS_1252,
    }
}

#[derive(Clone)]
struct Gs {
    skip: bool,
    bold: bool,
    italic: bool,
    /// `\uN` の後に読み飛ばす代替文字の数（`\ucN`）。
    uc: usize,
    codec: &'static Encoding,
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    stack: Vec<Gs>,
    cur: Gs,
    /// `\uN` の代替として読み飛ばす残り。
    skip_left: usize,
    /// 上位サロゲート待ち。
    high: Option<u16>,
    pending: Vec<u8>,
    text: String,
    runs: Vec<Run>,
    body: Vec<Block>,
    in_row: bool,
    cell: Vec<Block>,
    row: Vec<Vec<Block>>,
    rows: Vec<TableRow>,
    replaced: bool,
    closed: bool,
    /// 作った段落・表の行・セルの数と、文字の区切り（`Run`）の数。
    blocks: usize,
    run_count: usize,
    max_blocks: usize,
}

impl<'a> Parser<'a> {
    fn new(b: &'a [u8], max_blocks: usize) -> Self {
        Parser {
            b,
            i: 0,
            stack: vec![],
            cur: Gs {
                skip: false,
                bold: false,
                italic: false,
                uc: 1,
                codec: encoding_rs::WINDOWS_1252,
            },
            skip_left: 0,
            high: None,
            pending: vec![],
            text: String::new(),
            runs: vec![],
            body: vec![],
            in_row: false,
            cell: vec![],
            row: vec![],
            rows: vec![],
            replaced: false,
            closed: false,
            blocks: 0,
            run_count: 0,
            max_blocks,
        }
    }

    fn check_limit(&self) -> Result<(), LoadError> {
        check_blocks(self.blocks.max(self.run_count), self.max_blocks)
    }

    fn flush_pending(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let (s, bad) = self.cur.codec.decode_without_bom_handling(&self.pending);
        self.replaced |= bad;
        self.text.push_str(&s);
        self.pending.clear();
    }

    fn flush_text(&mut self) {
        self.flush_pending();
        if !self.text.is_empty() {
            self.run_count += 1;
            self.runs.push(Run {
                text: std::mem::take(&mut self.text),
                bold: self.cur.bold,
                italic: self.cur.italic,
                ..Default::default()
            });
        }
    }

    fn push_str(&mut self, s: &str) {
        if !self.cur.skip {
            self.flush_pending();
            self.text.push_str(s);
        }
    }

    fn close_table(&mut self) {
        if !self.rows.is_empty() {
            self.body.push(Block::Table(Table {
                rows: std::mem::take(&mut self.rows),
                ..Default::default()
            }));
        }
    }

    fn end_para(&mut self) {
        self.flush_text();
        self.blocks += 1;
        let p = Block::Paragraph(Paragraph {
            runs: std::mem::take(&mut self.runs),
            ..Default::default()
        });
        if self.in_row {
            self.cell.push(p);
        } else {
            self.close_table();
            self.body.push(p);
        }
    }

    fn end_cell(&mut self) {
        if !self.runs.is_empty() || !self.text.is_empty() || !self.pending.is_empty() {
            self.end_para();
        }
        self.blocks += 1;
        self.row.push(std::mem::take(&mut self.cell));
    }

    fn end_row(&mut self) {
        if !self.cell.is_empty() || !self.runs.is_empty() {
            self.end_cell();
        }
        self.blocks += 1;
        self.rows.push(TableRow {
            cells: std::mem::take(&mut self.row),
            ..Default::default()
        });
        self.in_row = false;
    }

    fn finish(&mut self) -> Vec<Block> {
        if self.in_row {
            self.end_row();
        } else if !self.runs.is_empty() || !self.text.is_empty() || !self.pending.is_empty() {
            self.end_para();
        }
        self.close_table();
        std::mem::take(&mut self.body)
    }

    /// 文字の1バイト（`\'hh` か生のバイト）。
    fn byte(&mut self, v: u8) {
        if self.skip_left > 0 {
            self.skip_left -= 1;
        } else if !self.cur.skip {
            self.pending.push(v);
        }
    }

    fn unicode(&mut self, n: i64) {
        let u = (if n < 0 { n + 65536 } else { n }) as u16;
        self.skip_left = self.cur.uc;
        if self.cur.skip {
            return;
        }
        self.flush_pending();
        match (self.high.take(), u) {
            (Some(h), 0xDC00..=0xDFFF) => {
                let c = 0x10000 + ((u32::from(h) - 0xD800) << 10) + (u32::from(u) - 0xDC00);
                self.text.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
            }
            (_, 0xD800..=0xDBFF) => self.high = Some(u),
            (_, 0xDC00..=0xDFFF) => {
                self.replaced = true;
                self.text.push('\u{FFFD}')
            }
            _ => self
                .text
                .push(char::from_u32(u32::from(u)).unwrap_or('\u{FFFD}')),
        }
    }

    fn run(&mut self) -> Result<(), LoadError> {
        let b = self.b;
        while self.i < b.len() {
            let c = b[self.i];
            self.i += 1;
            match c {
                b'{' => {
                    if self.stack.len() >= MAX_DEPTH {
                        return Err(LoadError::TooComplex);
                    }
                    self.flush_text();
                    self.stack.push(self.cur.clone());
                }
                b'}' => {
                    self.flush_text();
                    let Some(g) = self.stack.pop() else {
                        return Err(LoadError::BadFormat);
                    };
                    self.cur = g;
                    if self.stack.is_empty() {
                        self.closed = true;
                        break;
                    }
                }
                b'\\' => self.control()?,
                b'\r' | b'\n' => {}
                _ => self.byte(c),
            }
            self.check_limit()?;
        }
        // 閉じていない（途中で切れた）RTF は読めた所までを開き、上書きは断る
        self.replaced |= !self.closed;
        Ok(())
    }

    fn control(&mut self) -> Result<(), LoadError> {
        let b = self.b;
        let Some(&c) = b.get(self.i) else {
            return Ok(());
        };
        self.i += 1;
        match c {
            b'\'' => {
                let hex = |x: Option<&u8>| x.and_then(|v| (*v as char).to_digit(16));
                match (hex(b.get(self.i)), hex(b.get(self.i + 1))) {
                    (Some(h), Some(l)) => {
                        self.i += 2;
                        self.byte((h * 16 + l) as u8);
                    }
                    _ => self.replaced = true,
                }
            }
            b'\\' | b'{' | b'}' => {
                let s = (c as char).to_string();
                if self.skip_left > 0 {
                    self.skip_left -= 1;
                } else {
                    self.push_str(&s);
                }
            }
            b'~' => self.push_str("\u{a0}"),
            b'_' => self.push_str("\u{2011}"),
            b'-' | b'|' | b':' => {}
            b'*' => self.cur.skip = true,
            b'\r' | b'\n' => {
                if !self.cur.skip {
                    self.end_para();
                }
            }
            c if c.is_ascii_alphabetic() => {
                let start = self.i - 1;
                while b.get(self.i).is_some_and(u8::is_ascii_alphabetic) {
                    self.i += 1;
                }
                let word = String::from_utf8_lossy(&b[start..self.i]).into_owned();
                let mut neg = false;
                if b.get(self.i) == Some(&b'-') {
                    neg = true;
                    self.i += 1;
                }
                let ds = self.i;
                while self.i - ds < 10 && b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    self.i += 1;
                }
                let param = (self.i > ds)
                    .then(|| {
                        String::from_utf8_lossy(&b[ds..self.i])
                            .parse::<i64>()
                            .ok()
                            .map(|v| if neg { -v } else { v })
                    })
                    .flatten();
                if b.get(self.i) == Some(&b' ') {
                    self.i += 1;
                }
                self.word(&word, param)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn word(&mut self, w: &str, n: Option<i64>) -> Result<(), LoadError> {
        if SKIP.contains(&w) {
            self.flush_text();
            self.cur.skip = true;
            return Ok(());
        }
        if w == "bin" {
            // 後ろの n バイトは読み飛ばす（残りより多ければ壊れている）
            let n = usize::try_from(n.unwrap_or(0)).map_err(|_| LoadError::BadFormat)?;
            if n > self.b.len() - self.i {
                return Err(LoadError::BadFormat);
            }
            self.i += n;
            return Ok(());
        }
        if self.cur.skip {
            return Ok(());
        }
        match w {
            "ansicpg" => {
                self.flush_pending();
                self.cur.codec = codec_of(n.unwrap_or(1252));
            }
            "uc" => self.cur.uc = usize::try_from(n.unwrap_or(1)).unwrap_or(1).min(8),
            "u" => self.unicode(n.unwrap_or(0)),
            "par" | "sect" => self.end_para(),
            "line" => self.push_str("\n"),
            "tab" => self.push_str("\t"),
            "page" => self.push_str("\u{c}"),
            "emdash" => self.push_str("\u{2014}"),
            "endash" => self.push_str("\u{2013}"),
            "bullet" => self.push_str("\u{2022}"),
            "lquote" => self.push_str("\u{2018}"),
            "rquote" => self.push_str("\u{2019}"),
            "ldblquote" => self.push_str("\u{201c}"),
            "rdblquote" => self.push_str("\u{201d}"),
            "b" | "i" => {
                self.flush_text();
                let on = n != Some(0);
                if w == "b" {
                    self.cur.bold = on
                } else {
                    self.cur.italic = on
                }
            }
            "plain" => {
                self.flush_text();
                (self.cur.bold, self.cur.italic) = (false, false);
            }
            "trowd" => {
                if !self.in_row {
                    self.flush_text();
                    if !self.runs.is_empty() {
                        self.end_para();
                    }
                }
                self.in_row = true;
            }
            "cell" => {
                self.in_row = true;
                self.end_cell();
            }
            "row" => self.end_row(),
            _ => {}
        }
        Ok(())
    }
}
