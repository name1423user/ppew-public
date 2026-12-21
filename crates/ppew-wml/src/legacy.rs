//! .doc（Word 97-2003）の読み込み（WR-M2-2b）。office_oxide の `DocumentIR` を文書モデルにする。
//! 先頭バイトで形式を判定する（D-063）。壊れた .doc でも落ちない（読み込みは別スレッド＋ panic を捕まえる）。
//!
//! shortcut: 画像・ヘッダーフッター・コメント・結合セル・2つ目以降の節のページ設定は読まない
//! （office_oxide が位置や部品を渡さない。WR-M0-4c の資料）。節は1つ目の用紙・余白だけ取る。

use crate::docx::LoadError;
use crate::formats::{
    Loaded, MAX_BLOCKS, MAX_LEVEL, MAX_TEXT_BYTES, NUM_BULLET, NUM_DECIMAL, add_default_defs,
    check_blocks, check_size,
};
use crate::model::*;
use office_oxide::ir::{Element, InlineContent};
use office_oxide::options::ParseOptions;
use office_oxide::{Document as OoDocument, DocumentFormat};

/// OLE2（複合ファイル）の先頭 8 バイト。
const OLE_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// 先頭バイトが .doc（OLE2）か。拡張子ではなく中身で判定する。
pub fn is_ole(bytes: &[u8]) -> bool {
    bytes.starts_with(&OLE_MAGIC)
}

pub fn load_doc_bytes(bytes: &[u8]) -> Result<Loaded, LoadError> {
    load_doc_limited(bytes, MAX_TEXT_BYTES)
}

pub fn load_doc_limited(bytes: &[u8], max: usize) -> Result<Loaded, LoadError> {
    load_doc_with_blocks(bytes, max, MAX_BLOCKS)
}

pub fn load_doc_with_blocks(
    bytes: &[u8],
    max: usize,
    max_blocks: usize,
) -> Result<Loaded, LoadError> {
    check_size(bytes, max)?;
    if !is_ole(bytes) {
        return Err(LoadError::BadFormat);
    }
    let data = bytes.to_vec();
    // office_oxide の open 系は panic を Err にするが、to_ir は捕まえない。まとめて別スレッドで守る
    let ir = std::thread::Builder::new()
        .name("ppew-doc".into())
        .stack_size(16 << 20)
        .spawn(move || {
            let opts = ParseOptions::default();
            let doc = OoDocument::from_reader_with(
                std::io::Cursor::new(data),
                DocumentFormat::Doc,
                &opts,
            )
            .ok()?;
            Some(doc.to_ir())
        })
        .map_err(|_| LoadError::BadFormat)?
        .join()
        .map_err(|_| LoadError::BadFormat)?
        .ok_or(LoadError::BadFormat)?;

    let mut cx = Cx::default();
    let mut doc = Document::default();
    for (i, sec) in ir.sections.iter().enumerate() {
        if i == 0
            && let Some(p) = &sec.page_setup
        {
            doc.sections.push(Section {
                page_size: Some((p.width_twips, p.height_twips)),
                margins: Some([
                    p.margin_top_twips,
                    p.margin_right_twips,
                    p.margin_bottom_twips,
                    p.margin_left_twips,
                ]),
                columns: 1,
                landscape: p.landscape,
                ..Default::default()
            });
        }
        cx.elements(&sec.elements, &mut doc.body, 0);
    }
    check_blocks(doc.body.len(), max_blocks)?;
    doc.footnotes = cx.notes;
    add_default_defs(&mut doc);
    Ok(Loaded {
        doc,
        replaced: ir.metadata.text_truncated,
    })
}

#[derive(Default)]
struct Cx {
    notes: Vec<Footnote>,
}

fn para(runs: Vec<Run>) -> Paragraph {
    Paragraph {
        runs,
        ..Default::default()
    }
}

fn text_run(text: &str) -> Run {
    Run {
        text: text.into(),
        ..Default::default()
    }
}

impl Cx {
    fn runs(&self, content: &[InlineContent]) -> Vec<Run> {
        let mut out = vec![];
        for c in content {
            match c {
                InlineContent::Text(t) => out.push(Run {
                    text: t.text.clone(),
                    bold: t.bold,
                    italic: t.italic,
                    ..Default::default()
                }),
                InlineContent::LineBreak => out.push(text_run("\n")),
                InlineContent::FootnoteRef(r) | InlineContent::EndnoteRef(r) => out.push(Run {
                    note_ref: i32::try_from(r.note_id).ok().map(|id| NoteRef {
                        id,
                        endnote: matches!(c, InlineContent::EndnoteRef(_)),
                    }),
                    ..Default::default()
                }),
                // コメントの範囲は読まない（コメントの本文は Endnote の "Comment"）
                InlineContent::CommentStart(_) | InlineContent::CommentRef(_) => {}
                _ => {}
            }
        }
        out
    }

    fn elements(&mut self, els: &[Element], out: &mut Vec<Block>, depth: usize) {
        // 入れ子の深さの上限（表の中の表・リスト・テキストボックス）
        if depth > 32 {
            return;
        }
        for e in els {
            match e {
                Element::Heading(h) => {
                    let mut p = para(self.runs(&h.content));
                    p.style_id = Some(format!("Heading{}", h.level.clamp(1, 6)));
                    out.push(Block::Paragraph(p));
                }
                Element::Paragraph(p) => out.push(Block::Paragraph(para(self.runs(&p.content)))),
                Element::Table(t) => {
                    let rows = t
                        .rows
                        .iter()
                        .map(|r| TableRow {
                            is_header: r.is_header,
                            cells: r
                                .cells
                                .iter()
                                .map(|c| {
                                    let mut v = vec![];
                                    self.elements(&c.content, &mut v, depth + 1);
                                    v
                                })
                                .collect(),
                            ..Default::default()
                        })
                        .collect();
                    out.push(Block::Table(Table {
                        rows,
                        ..Default::default()
                    }));
                }
                Element::List(l) => self.list(l, out, depth),
                Element::PageBreak => out.push(Block::Paragraph(para(vec![text_run("\u{c}")]))),
                Element::TextBox(t) => self.elements(&t.content, out, depth + 1),
                Element::CodeBlock(c) => {
                    for line in c.content.lines() {
                        let mut p = para(vec![text_run(line)]);
                        p.style_id = Some("Code".into());
                        out.push(Block::Paragraph(p));
                    }
                }
                Element::Footnote(n) | Element::Endnote(n) => {
                    // コメントの本文は読まない（コメントは WR-M4-3a）
                    let is_comment = n
                        .marker
                        .as_deref()
                        .is_some_and(|m| m.starts_with("Comment"));
                    let (Some(id), false) = (i32::try_from(n.id).ok(), is_comment) else {
                        continue;
                    };
                    let mut blocks = vec![];
                    self.elements(&n.content, &mut blocks, depth + 1);
                    self.notes.push(Footnote {
                        id,
                        endnote: matches!(e, Element::Endnote(_)),
                        blocks,
                        source: Source::default(),
                    });
                }
                Element::Image(_) | Element::ThematicBreak | Element::ColumnBreak => {}
                Element::Shape(_) => {}
                _ => {}
            }
        }
    }

    fn list(&mut self, l: &office_oxide::ir::List, out: &mut Vec<Block>, depth: usize) {
        if depth > 32 {
            return;
        }
        let num_id = if l.ordered { NUM_DECIMAL } else { NUM_BULLET };
        for item in &l.items {
            let mut inner = vec![];
            self.elements(&item.content, &mut inner, depth + 1);
            for b in inner {
                out.push(match b {
                    Block::Paragraph(mut p) if p.numbering.is_none() => {
                        p.numbering = Some(NumRef {
                            num_id,
                            level: u32::from(l.level).min(MAX_LEVEL),
                        });
                        Block::Paragraph(p)
                    }
                    other => other,
                });
            }
            if let Some(n) = &item.nested {
                self.list(n, out, depth + 1);
            }
        }
    }
}
