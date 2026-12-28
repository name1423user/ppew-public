//! .doc（Word 97-2003）の読み込み（WR-M2-2b）。office_oxide の `DocumentIR` を文書モデルにする。
//! 先頭バイトで形式を判定する（D-063）。壊れた .doc でも落ちない（読み込みは別スレッド＋ panic を捕まえる）。
//!
//! 上限: 段落・表の行・セルの合計は `MAX_BLOCKS`。
//!
//! shortcut: office_oxide は開く時点で全段落を作る（`Limits` に段落数の設定は無い）ので、その分の
//! メモリは入力の大きさ（`MAX_TEXT_BYTES`）でしか抑えられない。抑える必要が出たら office_oxide に上限を足す。
//!
//! shortcut: 画像・ヘッダーフッター・コメント・結合セル・2つ目以降の節のページ設定は読まない
//! （office_oxide が位置や部品を渡さない。WR-M0-4c の資料）。節は1つ目の用紙・余白だけ取る。

use crate::docx::LoadError;
use crate::formats::{
    Loaded, MAX_BLOCKS, MAX_LEVEL, MAX_TEXT_BYTES, NUM_BULLET, NUM_DECIMAL, add_default_defs,
    check_blocks, check_size,
};
use crate::model::*;
use office_oxide::ir::{DocumentIR, Element, InlineContent};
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
    // mutants: untested — `!` を消した違いは正しい .doc でしか出ない（CI に .doc の見本が無い）
    if !is_ole(bytes) {
        return Err(LoadError::BadFormat);
    }
    let data = bytes.to_vec();
    let pictures = bytes.to_vec();
    // office_oxide の open 系は panic を Err にするが、to_ir は捕まえない。まとめて別スレッドで守る
    let ir = std::thread::Builder::new()
        .name("ppew-doc".into())
        // mutants: untested — スタックの大きさは深い .doc でしか違いが出ない
        .stack_size(16 << 20)
        .spawn(move || {
            let opts = ParseOptions::default();
            let doc = OoDocument::from_reader_with(
                std::io::Cursor::new(data),
                DocumentFormat::Doc,
                &opts,
            )
            .map_err(|_| LoadError::BadFormat)?;
            // to_ir は段落をもう一度写すので、多すぎる文書はその前に断る
            if let Some(d) = doc.as_doc() {
                check_marks(d.plain_text_ref(), max_blocks)?;
            }
            Ok::<_, LoadError>(doc.to_ir())
        })
        .map_err(|_| LoadError::BadFormat)?
        .join()
        .map_err(|_| LoadError::BadFormat)??;
    let mut loaded = from_ir(&ir, max_blocks)?;
    crate::legacy_pictures::place(&pictures, &mut loaded.doc);
    Ok(loaded)
}

fn from_ir(ir: &DocumentIR, max_blocks: usize) -> Result<Loaded, LoadError> {
    let mut cx = Cx::new(max_blocks);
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
    check_blocks(cx.count, max_blocks)?;
    doc.footnotes = cx.notes;
    add_default_defs(&mut doc);
    Ok(Loaded {
        doc,
        replaced: ir.metadata.text_truncated,
    })
}

/// 段落・セル・行の区切り（office_oxide の本文では `\n` と `\t`）を数える。
/// 改行・タブの文字も混ざるので、上限の2倍までは通し、正確な数は `Cx` で数える。
fn check_marks(text: &str, max_blocks: usize) -> Result<(), LoadError> {
    let n = text.bytes().filter(|&b| b == b'\n' || b == b'\t').count();
    check_blocks(n, max_blocks.saturating_mul(2))
}

struct Cx {
    notes: Vec<Footnote>,
    /// 作った段落・表・行・セルの数。`max` を超えたら残りは変換しない。
    count: usize,
    max: usize,
}

fn para(runs: Vec<Run>) -> Paragraph {
    Paragraph {
        runs: runs.into(),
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
    fn new(max: usize) -> Self {
        Cx {
            notes: vec![],
            count: 0,
            max,
        }
    }

    /// 1つ数える。上限を超えたら `false`。
    fn take(&mut self) -> bool {
        self.count = self.count.saturating_add(1);
        self.count <= self.max
    }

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
            if self.count > self.max {
                return;
            }
            match e {
                Element::Heading(h) => {
                    let mut p = para(self.runs(&h.content));
                    p.style_id = Some(format!("Heading{}", h.level.clamp(1, 6)));
                    self.take();
                    out.push(Block::Paragraph(p));
                }
                Element::Paragraph(p) => {
                    self.take();
                    out.push(Block::Paragraph(para(self.runs(&p.content))));
                }
                Element::Table(t) => {
                    let mut rows = vec![];
                    for r in &t.rows {
                        if !self.take() {
                            return;
                        }
                        let mut cells = vec![];
                        for c in &r.cells {
                            if !self.take() {
                                return;
                            }
                            let mut v = vec![];
                            self.elements(&c.content, &mut v, depth + 1);
                            cells.push(v);
                        }
                        rows.push(TableRow {
                            is_header: r.is_header,
                            cells,
                            ..Default::default()
                        });
                    }
                    out.push(Block::Table(Table::from_uneven(rows)));
                }
                Element::List(l) => self.list(l, out, depth),
                Element::PageBreak => {
                    self.take();
                    out.push(Block::Paragraph(para(vec![text_run("\u{c}")])));
                }
                Element::TextBox(t) => self.elements(&t.content, out, depth + 1),
                Element::CodeBlock(c) => {
                    for line in c.content.lines() {
                        if !self.take() {
                            return;
                        }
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
                        source: Source {
                            index: crate::save::NOTE_WITHOUT_REF,
                            ..Default::default()
                        },
                    });
                }
                // 画像・区切り線・段区切り・図形は読まない
                _ => {}
            }
        }
    }

    fn list(&mut self, l: &office_oxide::ir::List, out: &mut Vec<Block>, depth: usize) {
        // mutants: equivalent — 深さ 32 では項目の中身も入れ子（33）も読まないので、`>` を `>=`・`==` にしても出力は同じ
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

#[cfg(test)]
mod tests {
    use super::*;
    use office_oxide::ir::{
        CodeBlock, FootnoteRef, Heading, List, ListItem, Note, PageSetup, Paragraph as IrPara,
        Section as IrSection, Table as IrTable, TableCell, TableRow as IrRow, TextBox, TextSpan,
    };

    #[test]
    fn marks_limit_exact_and_over() {
        assert!(check_marks("a\nb\tc\nd\n", 2).is_ok()); // 区切り 4 = 2 * 2
        assert!(check_marks("\n\n\t\t\n", 2).is_err());
    }

    #[test]
    fn counts_rows_cells_and_stops_over_the_limit() {
        // 行 1 + セル 3 = 4、続く 2 行は 5・6
        let els = [
            Element::Table(IrTable {
                rows: vec![IrRow {
                    cells: vec![TableCell::default(); 3],
                    ..Default::default()
                }],
                ..Default::default()
            }),
            Element::CodeBlock(CodeBlock {
                content: "x\ny".into(),
                ..Default::default()
            }),
        ];
        let run = |max| {
            let mut cx = Cx::new(max);
            let mut out = vec![];
            cx.elements(&els, &mut out, 0);
            (check_blocks(cx.count, max).is_ok(), out.len())
        };
        assert_eq!(run(6), (true, 3));
        assert!(!run(5).0);
        // 超えた所で打ち切る（表は作りかけのまま捨てる）
        assert_eq!(run(3), (false, 0));
    }

    fn text_para(t: &str) -> Element {
        Element::Paragraph(IrPara {
            content: vec![InlineContent::Text(TextSpan::plain(t))],
            ..Default::default()
        })
    }

    fn convert(els: &[Element], depth: usize, max: usize) -> (Vec<Block>, Vec<Footnote>) {
        let mut cx = Cx::new(max);
        let mut out = vec![];
        cx.elements(els, &mut out, depth);
        (out, cx.notes)
    }

    fn texts(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|b| match b {
                Block::Paragraph(p) => p.runs.iter().map(|r| r.text.as_str()).collect(),
                _ => "table".into(),
            })
            .collect()
    }

    #[test]
    fn runs_keep_format_breaks_and_note_refs() {
        assert!(is_ole(&OLE_MAGIC) && !is_ole(b"PK"));
        let mut t = TextSpan::plain("a");
        (t.bold, t.italic) = (true, true);
        let note = FootnoteRef {
            note_id: 3,
            ..Default::default()
        };
        let runs = Cx::new(9).runs(&[
            InlineContent::Text(t),
            InlineContent::LineBreak,
            InlineContent::FootnoteRef(note.clone()),
            InlineContent::EndnoteRef(note),
        ]);
        assert_eq!(runs.len(), 4);
        assert!(runs[0].text == "a" && runs[0].bold && runs[0].italic);
        assert_eq!(runs[1].text, "\n");
        let refs: Vec<_> = runs[2..].iter().filter_map(|r| r.note_ref).collect();
        assert_eq!(
            refs.iter().map(|r| (r.id, r.endnote)).collect::<Vec<_>>(),
            [(3, false), (3, true)]
        );
    }

    #[test]
    fn elements_become_blocks() {
        let els = [
            Element::Heading(Heading {
                level: 2,
                content: vec![InlineContent::Text(TextSpan::plain("h"))],
                ..Default::default()
            }),
            text_para("p"),
            Element::Table(IrTable {
                rows: vec![IrRow {
                    is_header: true,
                    cells: vec![TableCell {
                        content: vec![text_para("c")],
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }),
            Element::PageBreak,
            Element::TextBox(TextBox {
                content: vec![text_para("box")],
                ..Default::default()
            }),
            Element::Footnote(Note {
                id: 1,
                content: vec![text_para("n")],
                ..Default::default()
            }),
        ];
        let (out, notes) = convert(&els, 0, 99);
        assert_eq!(texts(&out), ["h", "p", "table", "\u{c}", "box"]);
        let Block::Paragraph(h) = &out[0] else {
            panic!()
        };
        assert_eq!(h.style_id.as_deref(), Some("Heading2"));
        let Block::Table(t) = &out[2] else { panic!() };
        assert!(t.rows[0].is_header);
        assert_eq!(texts(&t.rows[0].cells[0]), ["c"]);
        assert_eq!(texts(&notes[0].blocks), ["n"]);

        // 深さ 32 までは読み、その中身（33）は読まない
        let (out, notes) = convert(&els, 32, 99);
        assert_eq!(texts(&out), ["h", "p", "table", "\u{c}"]);
        let Block::Table(t) = &out[2] else { panic!() };
        assert!(t.rows[0].cells[0].is_empty() && notes[0].blocks.is_empty());
        assert!(convert(&els, 33, 99).0.is_empty());
        // 上限を超えたら残りは変換しない
        let three = [text_para("1"), text_para("2"), text_para("3")];
        assert_eq!(convert(&three, 0, 1).0.len(), 2);
    }

    #[test]
    fn lists_number_their_paragraphs() {
        let item = |t: &str, nested: Option<List>| ListItem {
            content: vec![text_para(t)],
            nested,
        };
        let list = |ordered, items| List {
            ordered,
            items,
            ..Default::default()
        };
        let nested = list(false, vec![item("in", None)]);
        let ordered = Element::List(list(true, vec![item("num", None)]));
        let mut outer = item("out", Some(nested));
        outer.content.push(ordered);
        let els = [Element::List(list(false, vec![outer]))];
        let ids = |out: &[Block]| {
            out.iter()
                .map(|b| match b {
                    Block::Paragraph(p) => p.numbering.as_ref().map(|n| n.num_id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let (out, _) = convert(&els, 0, 99);
        assert_eq!(texts(&out), ["out", "num", "in"]);
        assert_eq!(
            ids(&out),
            [Some(NUM_BULLET), Some(NUM_DECIMAL), Some(NUM_BULLET)]
        );
        // 深さ 32 のリストの中身と入れ子（33）は読まない
        assert!(convert(&els, 32, 99).0.is_empty());
        let flat = [Element::List(list(false, vec![item("a", None)]))];
        assert_eq!(convert(&flat, 31, 99).0.len(), 1);
        let mut cx = Cx::new(99);
        let mut out = vec![];
        let Element::List(l) = &flat[0] else { panic!() };
        cx.list(l, &mut out, 32);
        assert!(out.is_empty(), "項目の中身は深さ 33");
        let empty = list(
            false,
            vec![ListItem {
                content: vec![],
                nested: Some(list(false, vec![item("deep", None)])),
            }],
        );
        cx.list(&empty, &mut out, 31);
        assert!(out.is_empty());
    }

    #[test]
    fn page_setup_of_the_first_section_only() {
        let sec = |w| IrSection {
            page_setup: Some(PageSetup {
                width_twips: w,
                height_twips: 2,
                margin_top_twips: 3,
                margin_right_twips: 4,
                margin_bottom_twips: 5,
                margin_left_twips: 6,
                landscape: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let ir = DocumentIR {
            sections: vec![sec(1), sec(9)],
            ..Default::default()
        };
        let d = from_ir(&ir, 9).unwrap().doc;
        assert_eq!(d.sections.len(), 1);
        let s = &d.sections[0];
        assert_eq!(s.page_size, Some((1, 2)));
        assert_eq!(s.margins, Some([3, 4, 5, 6]));
        assert!(s.columns == 1 && s.landscape);
    }
}
