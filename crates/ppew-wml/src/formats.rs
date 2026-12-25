//! .txt と .md の読み込み（WR-M2-2c・WR-M2-3）。
//! どちらも外部のファイル・画像は読まない（AC-028）。

use crate::docx::LoadError;
use crate::model::*;
use ppew_core::package::OpenError;
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};

/// .txt・.md・.rtf・.doc の大きさの上限（バイト）。改行だけの巨大ファイルで段落が億になるのを防ぐ。
pub const MAX_TEXT_BYTES: usize = 64 << 20;
/// テキスト系で読む段落・ブロック数の上限。
pub const MAX_BLOCKS: usize = 1_000_000;

pub(crate) fn check_blocks(n: usize, max: usize) -> Result<(), LoadError> {
    if n > max {
        return Err(LoadError::TooComplex);
    }
    Ok(())
}

/// 読み込んだ文書と、元の内容を失って読んだか（読めない文字の置き換え・.md の表せない要素。
/// 真なら上書き保存は断る＝D-065）。
pub struct Loaded {
    pub doc: Document,
    pub replaced: bool,
}

/// BOM → 厳密な UTF-8 → Shift_JIS（エラーなし）の順で判定し、だめなら UTF-8 で置き換えて読む（D-038）。
pub fn decode_text(bytes: &[u8]) -> (String, bool) {
    if let Some((enc, _)) = encoding_rs::Encoding::for_bom(bytes) {
        let (s, _, bad) = enc.decode(bytes);
        return (s.into_owned(), bad);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.to_owned(), false);
    }
    if let Some(s) =
        encoding_rs::SHIFT_JIS.decode_without_bom_handling_and_without_replacement(bytes)
    {
        return (s.into_owned(), false);
    }
    (String::from_utf8_lossy(bytes).into_owned(), true)
}

pub(crate) fn check_size(bytes: &[u8], max: usize) -> Result<(), LoadError> {
    if bytes.len() > max {
        return Err(LoadError::Open(OpenError::TotalTooLarge));
    }
    Ok(())
}

pub fn load_text_bytes(bytes: &[u8]) -> Result<Loaded, LoadError> {
    load_text_limited(bytes, MAX_TEXT_BYTES)
}

pub fn load_text_limited(bytes: &[u8], max: usize) -> Result<Loaded, LoadError> {
    load_text_with_blocks(bytes, max, MAX_BLOCKS)
}

pub fn load_text_with_blocks(
    bytes: &[u8],
    max: usize,
    max_blocks: usize,
) -> Result<Loaded, LoadError> {
    check_size(bytes, max)?;
    let (text, replaced) = decode_text(bytes);
    let mut body = Vec::new();
    for l in text.lines() {
        check_blocks(body.len() + 1, max_blocks)?;
        body.push(Block::Paragraph(Paragraph {
            runs: vec![Run {
                text: l.into(),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        }));
    }
    Ok(Loaded {
        doc: Document {
            body,
            ..Default::default()
        },
        replaced,
    })
}

pub fn load_markdown_bytes(bytes: &[u8]) -> Result<Loaded, LoadError> {
    load_markdown_limited(bytes, MAX_TEXT_BYTES)
}

/// 番号の定義: 1 = 箇条書き、2 = 番号つき。
pub(crate) const NUM_BULLET: u32 = 1;
pub(crate) const NUM_DECIMAL: u32 = 2;
/// 入れ子の深さの上限（Word の段落の番号は 9 段）。
pub(crate) const MAX_LEVEL: u32 = 8;

fn heading_style(l: HeadingLevel) -> String {
    format!("Heading{}", l as usize)
}

/// 見出し 1〜6・Code のスタイルと、箇条書き（1）・番号つき（2）の定義を足す（.md・.doc・.rtf の読み込み共通）。
pub(crate) fn add_default_defs(doc: &mut Document) {
    doc.styles = (1..=6)
        .map(|i| (format!("Heading{i}"), format!("heading {i}")))
        .chain([("Code".into(), "Code".into())])
        .map(|(id, name): (String, String)| Style {
            bold: id.starts_with('H').then_some(true),
            face: Face {
                latin: (id == "Code").then(|| "Menlo".into()),
                ..Default::default()
            },
            is_paragraph: true,
            id,
            name,
            ..Default::default()
        })
        .collect();
    for (id, fmt, t) in [(NUM_BULLET, "bullet", "•"), (NUM_DECIMAL, "decimal", "%1.")] {
        doc.numbering.abstracts.push(AbstractNum {
            id,
            levels: (0..=MAX_LEVEL)
                .map(|level| NumLevel {
                    level,
                    start: 1,
                    fmt: fmt.into(),
                    text: t.into(),
                })
                .collect(),
        });
        doc.numbering.nums.push(Num {
            id,
            abstract_id: id,
        });
    }
}

pub fn load_markdown_limited(bytes: &[u8], max: usize) -> Result<Loaded, LoadError> {
    load_markdown_with_blocks(bytes, max, MAX_BLOCKS)
}

pub fn load_markdown_with_blocks(
    bytes: &[u8],
    max: usize,
    max_blocks: usize,
) -> Result<Loaded, LoadError> {
    check_size(bytes, max)?;
    let (text, replaced) = decode_text(bytes);
    // mutants: equivalent — 別々のビットなので `|` と `^` は同じ値
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    let mut b = MdBuilder::default();
    for ev in Parser::new_ext(&text, opts) {
        b.event(ev);
        check_blocks(b.out.len(), max_blocks)?;
    }
    b.flush();
    check_blocks(b.out.len(), max_blocks)?;
    let mut doc = Document {
        body: b.out,
        ..Default::default()
    };
    add_default_defs(&mut doc);
    let replaced = replaced || md_lossy(&text, &doc, opts);
    Ok(Loaded { doc, replaced })
}

/// 書き戻すと意味が変わるか。元と書き出し結果を Markdown として読み比べる（読み捨てる要素を数え漏らさない）。
fn md_lossy(src: &str, doc: &Document, opts: Options) -> bool {
    let Ok(out) = crate::save_text::save_md(doc, false) else {
        return true;
    };
    // 使われていない参照の定義は、出来事に現れないので別に見る
    Parser::new_ext(src, opts)
        .reference_definitions()
        .iter()
        .next()
        .is_some()
        || md_events(src, opts) != md_events(&String::from_utf8_lossy(&out), opts)
}

/// 書き方の違いだけのもの（自動リンク・空の言語のコード枠・分かれた文字）をそろえた出来事の並び。
fn md_events(s: &str, opts: Options) -> Vec<Event<'_>> {
    let mut out: Vec<Event> = Vec::new();
    // 分かれた文字はためてから1つにする（出来事ごとに作り直すと二乗になる）。
    let mut text = String::new();
    for mut ev in Parser::new_ext(s, opts) {
        if let Event::Text(t) = &ev {
            text.push_str(t);
            continue;
        }
        if !text.is_empty() {
            out.push(Event::Text(std::mem::take(&mut text).into()));
        }
        match &mut ev {
            Event::Start(Tag::Link { link_type, .. }) => *link_type = LinkType::Inline,
            Event::Start(Tag::CodeBlock(k @ CodeBlockKind::Fenced(_))) => {
                if matches!(k, CodeBlockKind::Fenced(l) if l.is_empty()) {
                    *k = CodeBlockKind::Indented;
                }
            }
            _ => {}
        }
        out.push(ev);
    }
    if !text.is_empty() {
        out.push(Event::Text(text.into()));
    }
    out
}

/// 代わりの文字が空の画像の場所を示す全角空白。
pub(crate) const BARE_IMAGE: &str = "\u{3000}";

#[derive(Default)]
struct MdBuilder {
    out: Vec<Block>,
    /// 開いている表（行 → セル → 段落）。
    table: Option<Vec<TableRow>>,
    row: Vec<Vec<Block>>,
    in_head: bool,
    cell: Vec<Block>,
    para: Option<Paragraph>,
    style: Option<String>,
    /// 入れ子の箇条書き（true = 番号つき）。
    lists: Vec<bool>,
    bold: u32,
    italic: u32,
    /// 開いているリンク・画像の行き先。
    link: Option<String>,
    image: Option<String>,
    /// 開いている画像に代わりの文字がまだ無い。
    image_bare: bool,
}

impl MdBuilder {
    fn push_block(&mut self, b: Block) {
        if self.table.is_some() {
            self.cell.push(b);
        } else {
            self.out.push(b);
        }
    }

    fn flush(&mut self) {
        if let Some(p) = self.para.take() {
            self.push_block(Block::Paragraph(p));
        }
    }

    fn start_para(&mut self, style: Option<String>) {
        self.flush();
        let numbering = (style.is_none() && !self.lists.is_empty()).then(|| NumRef {
            num_id: if self.lists.last() == Some(&true) {
                NUM_DECIMAL
            } else {
                NUM_BULLET
            },
            level: (self.lists.len() as u32 - 1).min(MAX_LEVEL),
        });
        self.para = Some(Paragraph {
            style_id: style,
            numbering,
            ..Default::default()
        });
    }

    fn text(&mut self, t: &str) {
        self.image_bare = false;
        if self.para.is_none() {
            self.start_para(self.style.clone());
        }
        if let Some(p) = &mut self.para {
            p.runs.push(Run {
                text: t.into(),
                bold: self.bold > 0,
                italic: self.italic > 0,
                md_link: match (&self.image, &self.link) {
                    (Some(u), _) => Some(MdLink {
                        url: u.clone(),
                        image: true,
                    }),
                    (None, Some(u)) => Some(MdLink {
                        url: u.clone(),
                        image: false,
                    }),
                    _ => None,
                },
                ..Default::default()
            });
        }
    }

    fn event(&mut self, ev: Event) {
        match ev {
            Event::Start(Tag::Heading { level, .. }) => self.start_para(Some(heading_style(level))),
            Event::Start(Tag::Paragraph) => self.start_para(None),
            Event::Start(Tag::CodeBlock(_)) => {
                self.style = Some("Code".into());
                self.start_para(self.style.clone());
            }
            Event::Start(Tag::List(first)) => {
                self.flush();
                self.lists.push(first.is_some());
            }
            Event::Start(Tag::Item) => self.start_para(None),
            Event::Start(Tag::Link { dest_url, .. }) => self.link = Some(dest_url.to_string()),
            Event::Start(Tag::Image { dest_url, .. }) => {
                self.image = Some(dest_url.to_string());
                self.image_bare = true;
            }
            Event::End(TagEnd::Link) => self.link = None,
            Event::End(TagEnd::Image) => {
                // 枠を出すための字（保存では空の代わりの文字に戻す）。
                if self.image_bare {
                    self.text(BARE_IMAGE);
                }
                self.image = None;
            }
            Event::Start(Tag::Strong) => self.bold += 1,
            Event::Start(Tag::Emphasis) => self.italic += 1,
            // リンクの文字だけ残す。リンク先は読まない。画像の代わりは alt 文字（取得しない＝AC-028）
            Event::Start(Tag::Table(_)) => self.table = Some(vec![]),
            Event::Start(Tag::TableHead) => self.in_head = true,
            Event::End(TagEnd::Heading(_) | TagEnd::Paragraph | TagEnd::Item) => self.flush(),
            Event::End(TagEnd::CodeBlock) => {
                self.flush();
                self.style = None;
            }
            Event::End(TagEnd::List(_)) => {
                self.flush();
                self.lists.pop();
            }
            Event::End(TagEnd::Strong) => self.bold = self.bold.saturating_sub(1),
            Event::End(TagEnd::Emphasis) => self.italic = self.italic.saturating_sub(1),
            Event::End(TagEnd::TableCell) => {
                self.flush();
                self.row.push(std::mem::take(&mut self.cell));
            }
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                let is_header = self.in_head;
                let cells = std::mem::take(&mut self.row);
                if let Some(t) = &mut self.table {
                    t.push(TableRow {
                        is_header,
                        cells,
                        ..Default::default()
                    });
                }
                if matches!(ev, Event::End(TagEnd::TableHead)) {
                    self.in_head = false;
                }
            }
            Event::End(TagEnd::Table) => {
                if let Some(rows) = self.table.take() {
                    self.out.push(Block::Table(Table {
                        rows,
                        ..Default::default()
                    }));
                }
            }
            Event::Text(t) | Event::Code(t) => self.text(&t),
            Event::SoftBreak | Event::HardBreak => self.text("\n"),
            _ => {}
        }
    }
}

/// 開ける形式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Docx,
    Docm,
    Doc,
    Rtf,
    Txt,
    Md,
}

/// 保存のしかた（WR-M2-2d、SPEC 113）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveMode {
    /// そのままの形式で保存できる。
    InPlace,
    /// .docx で別名保存を求める（.doc・.rtf）。
    DocxSaveAsOnly,
    /// そのまま保存も .docx で別名保存も選べる（.txt・.md。書式は消える旨を伝える）。
    InPlaceOrDocxSaveAs,
}

impl Format {
    pub fn from_extension(ext: &str) -> Option<Format> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "docx" => Format::Docx,
            "docm" => Format::Docm,
            "doc" => Format::Doc,
            "rtf" => Format::Rtf,
            "txt" => Format::Txt,
            "md" | "markdown" => Format::Md,
            _ => return None,
        })
    }

    pub fn save_mode(self) -> SaveMode {
        match self {
            Format::Docx | Format::Docm => SaveMode::InPlace,
            Format::Doc | Format::Rtf => SaveMode::DocxSaveAsOnly,
            Format::Txt | Format::Md => SaveMode::InPlaceOrDocxSaveAs,
        }
    }
}

/// マクロつき文書（.docm）の別名保存の扱い。vbaProject を黙って消さない（実行はしない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocmSaveAs {
    /// そのまま保存してよい（マクロなし、または .docm のまま）。
    Plain,
    /// .docx に変えるとマクロが失われる（または壊れる）。確認してから保存する。
    ConfirmMacroLoss,
}

/// `has_macros` の文書を `target_ext`（拡張子、ドットなし）で別名保存するときの判定。
pub fn docm_save_as_target(has_macros: bool, target_ext: &str) -> DocmSaveAs {
    if has_macros && !target_ext.eq_ignore_ascii_case("docm") {
        DocmSaveAs::ConfirmMacroLoss
    } else {
        DocmSaveAs::Plain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `&amp;` は1文字ずつの出来事になる。まとめるのが二乗だと、ここが終わらない。
    #[test]
    fn many_split_texts_join_in_linear_time() {
        let src = "&amp;".repeat(1_000_000);
        let ev = md_events(&src, Options::empty());
        assert_eq!(ev.len(), 3);
        assert!(matches!(&ev[1], Event::Text(t) if t.len() == 1_000_000));
    }
}
