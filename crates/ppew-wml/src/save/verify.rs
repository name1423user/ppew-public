//! 書いた .docx を読み直して、画面の文章と書式に合うかをハッシュで比べる。
//! 保存で表し方が変わる所は比べない: ランの分け方・元の場所、空の段落と未対応の要素、XML に書けない
//! 制御文字、脚注の本文の前の空白、本文から参照されていない脚注。

use std::fmt::Write;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::model::{Block, Document, Paragraph};

fn paragraph(out: &mut Vec<String>, p: &Paragraph) {
    let mut s = String::new();
    let mut last = String::new();
    for r in &p.runs {
        let text: String = r
            .text
            .chars()
            .filter(|&c| {
                matches!(c, '\t' | '\n') || (c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}'))
            })
            .collect();
        if text.is_empty() {
            continue;
        }
        let f = format!(
            "{}{}{}{}{:?}{:?}{:?}{:?}",
            r.bold, r.italic, r.underline, r.strike, r.vert_align, r.font, r.size, r.color
        );
        if f != last {
            let _ = write!(s, "\u{0}{f}\u{0}");
            last = f;
        }
        s.push_str(&text);
    }
    if s.is_empty() {
        return;
    }
    let _ = write!(s, "\u{0}{:?}{:?}{:?}", p.style_id, p.numbering, p.props);
    out.push(s);
}

fn blocks(out: &mut Vec<String>, list: &[Block]) {
    for b in list {
        match b {
            Block::Paragraph(p) => paragraph(out, p),
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    blocks(out, cell);
                }
            }
            Block::Other(_) => {}
        }
    }
}

/// 比べる中身。本文・ヘッダーフッター・参照されている脚注の順。
fn contents(doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    blocks(&mut out, &doc.body);
    for x in &doc.headers_footers {
        blocks(&mut out, &x.blocks);
    }
    let mut refs = Vec::new();
    note_refs(&mut refs, &doc.body);
    for (id, endnote) in refs {
        for f in doc
            .footnotes
            .iter()
            .filter(|f| f.id == id && f.endnote == endnote)
        {
            let mut note = Vec::new();
            blocks(&mut note, &f.blocks);
            out.extend(note.into_iter().map(|s| {
                let (head, tail) = s.split_at(s[1..].find('\u{0}').map_or(0, |i| i + 2));
                format!("{head}{}", tail.trim_start())
            }));
        }
    }
    out
}

fn note_refs(out: &mut Vec<(i32, bool)>, list: &[Block]) {
    for b in list {
        match b {
            Block::Paragraph(p) => out.extend(
                p.runs
                    .iter()
                    .filter_map(|r| r.note_ref.as_ref())
                    .map(|n| (n.id, n.endnote)),
            ),
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    note_refs(out, cell);
                }
            }
            Block::Other(_) => {}
        }
    }
}

fn digest(list: &[String]) -> u64 {
    let mut h = DefaultHasher::new();
    list.hash(&mut h);
    h.finish()
}

/// `bytes` を読み直した文書が `doc` と同じ文章・書式か。開けなければ偽。
pub fn reads_back(doc: &Document, bytes: &[u8]) -> bool {
    crate::docx::load_docx_bytes(bytes.to_vec())
        .is_ok_and(|d| digest(&contents(&d)) == digest(&contents(doc)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{Edit, Editor, Pos};
    use crate::model::{Run, TabAlign, TabStop};
    use crate::save::save_new;

    #[test]
    fn tab_stops_of_a_new_paragraph_are_saved() {
        let mut doc = Document::new_blank();
        let tab = TabStop {
            pos: 1440,
            align: TabAlign::Right,
        };
        if let Block::Paragraph(p) = &mut doc.body[0] {
            p.props.tabs = vec![tab];
            p.runs = vec![Run {
                text: "a\tb".into(),
                ..Default::default()
            }]
            .into();
        }
        let bytes = save_new(&doc).expect("save");
        let back = crate::docx::load_docx_bytes(bytes.clone()).expect("load");
        assert!(matches!(&back.body[0], Block::Paragraph(p) if p.props.tabs == [tab]));
        assert!(reads_back(&doc, &bytes));
    }

    #[test]
    fn notices_a_file_that_differs_from_the_screen() {
        let mut ed = Editor::new(Document::new_blank());
        let pos = Pos {
            block: 0,
            offset: 0,
        };
        ed.apply(Edit::InsertText {
            pos,
            text: "あいう".into(),
        })
        .expect("insert");
        let bytes = save_new(ed.document()).expect("save");
        assert!(reads_back(ed.document(), &bytes));
        // 切れた・壊れたファイル
        assert!(!reads_back(ed.document(), &bytes[..bytes.len() / 2]));
        // 画面と 1 文字違う
        let mut other = ed.document().clone();
        if let Block::Paragraph(p) = &mut other.body[0] {
            p.runs[0].text.push('え');
        }
        assert!(!reads_back(&other, &bytes));
        // 書式だけ違う
        let mut bold = ed.document().clone();
        if let Block::Paragraph(p) = &mut bold.body[0] {
            p.runs[0].bold = true;
        }
        assert!(!reads_back(&bold, &bytes));
    }
}
