//! 検索と置換（WR-M3-8a）。本文と表のセルの段落が対象（ヘッダー・脚注の中は未対応）。
//! shortcut: セルの中の表は探さない（`cell_edit.rs` が編集できないのと同じ）。
//! 置換は全部まとめて本文の差し替え1歩なので、1回で元に戻せる。変更履歴の記録中の置換は削除と挿入の印になる（WR-M4-2a、`revisions.rs`）。

use crate::cell_edit::CellAt;
use crate::edit::{EditError, Editor, PASTE_MAX_CHARS, Pos, Step, char_len, split_runs};
use crate::model::*;
use crate::revisions::{Rec, tracked_replace};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FindOptions {
    pub case_sensitive: bool,
    /// 前後が文字・数字でないときだけ該当にする。
    pub whole_word: bool,
    /// 指定した書式のランだけを該当にする（`None` は問わない）。
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    /// この段落スタイル（id）の段落の中だけを該当にする。
    pub style: Option<String>,
}

/// 該当の範囲（`to` は含めない。段落をまたがない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    /// 表のセルの中なら、その場所。`from`・`to` の `block` はセルの中の番号になる。
    pub cell: Option<CellAt>,
    pub from: Pos,
    pub to: Pos,
}

/// 文書の順に比べるための鍵。
pub fn doc_order(cell: Option<CellAt>, pos: Pos) -> (usize, usize, usize, Pos) {
    cell.map_or((pos.block, 0, 0, pos), |c| {
        (c.block, c.row + 1, c.cell, pos)
    })
}

fn same(a: char, b: char, case: bool) -> bool {
    a == b || (!case && a.to_lowercase().eq(b.to_lowercase()))
}

fn para_matches(doc: &Document, p: &Paragraph, q: &[char], o: &FindOptions) -> Vec<(usize, usize)> {
    let style = doc.resolve_style(p.style_id.as_deref());
    if let Some(want) = &o.style
        && style.as_ref().map(|s| &s.id) != Some(want)
    {
        return vec![];
    }
    // 太字・斜体は段落スタイルの指定も数える（画面に見える書式）。
    // shortcut: ランで明示的に切った太字（`w:b w:val="0"`）は区別しない。
    let bold = style.as_ref().and_then(|s| s.bold) == Some(true);
    let italic = style.as_ref().and_then(|s| s.italic) == Some(true);
    // 文字ごとの (文字, 太字, 斜体, 下線)
    let cs: Vec<(char, bool, bool, bool)> = p
        .runs
        .iter()
        .flat_map(|r| {
            let f = (r.bold || bold, r.italic || italic, r.underline);
            r.text.chars().map(move |c| (c, f.0, f.1, f.2))
        })
        .collect();
    let word = |i: Option<usize>| {
        i.and_then(|i| cs.get(i))
            .is_some_and(|c| c.0.is_alphanumeric())
    };
    let mut out = vec![];
    let mut i = 0;
    while i + q.len() <= cs.len() {
        let w = &cs[i..i + q.len()];
        let hit = w
            .iter()
            .zip(q)
            .all(|(c, &x)| same(c.0, x, o.case_sensitive))
            && w.iter().all(|c| {
                o.bold.is_none_or(|b| c.1 == b)
                    && o.italic.is_none_or(|v| c.2 == v)
                    && o.underline.is_none_or(|v| c.3 == v)
            })
            && (!o.whole_word || (!word(i.checked_sub(1)) && !word(Some(i + q.len()))));
        if hit {
            out.push((i, i + q.len()));
            i += q.len();
        } else {
            i += 1;
        }
    }
    out
}

impl Editor {
    /// すべての該当（本文の並び順）。`query` が空なら断る。
    pub fn find_all(&self, query: &str, opts: &FindOptions) -> Result<Vec<Match>, EditError> {
        if query.is_empty() {
            return Err(EditError::OutOfRange);
        }
        let q: Vec<char> = query.chars().collect();
        let mut out = vec![];
        let doc = self.document();
        let mut add = |cell, block, p: &Paragraph| {
            for (s, e) in para_matches(doc, p, &q, opts) {
                out.push(Match {
                    cell,
                    from: Pos { block, offset: s },
                    to: Pos { block, offset: e },
                });
            }
        };
        for (b, blk) in doc.body.iter().enumerate() {
            match blk {
                Block::Paragraph(p) => add(None, b, p),
                Block::Table(t) => {
                    for (row, r) in t.rows.iter().enumerate() {
                        for (cell, blocks) in r.cells.iter().enumerate() {
                            // 結合で隠れたセルは見えないので探さない。
                            if t.merge_head(row, cell) != (row, cell) {
                                continue;
                            }
                            let at = CellAt {
                                block: b,
                                row,
                                cell,
                            };
                            for (i, blk) in blocks.iter().enumerate() {
                                if let Block::Paragraph(p) = blk {
                                    add(Some(at), i, p);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// `after` 以降で最初の該当（`after` より前から始まるものは数えない）。末尾まで無ければ先頭から探す。
    pub fn find_next(
        &self,
        query: &str,
        opts: &FindOptions,
        after: Pos,
    ) -> Result<Option<Match>, EditError> {
        let all = self.find_all(query, opts)?;
        Ok(all
            .iter()
            .find(|m| doc_order(m.cell, m.from) >= doc_order(None, after))
            .or_else(|| all.first())
            .copied())
    }

    /// `m`（`find_all` で得たもの）を `with` に置き換える。
    pub fn replace_match(&mut self, m: Match, with: &str) -> Result<(), EditError> {
        self.replace_matches(&[m], with).map(|_| ())
    }

    /// すべて置き換えて件数を返す（該当が無ければ何もしない）。
    pub fn replace_all(
        &mut self,
        query: &str,
        with: &str,
        opts: &FindOptions,
    ) -> Result<usize, EditError> {
        let all = self.find_all(query, opts)?;
        self.replace_matches(&all, with)
    }

    fn replace_matches(&mut self, ms: &[Match], with: &str) -> Result<usize, EditError> {
        if with.contains(['\n', '\r']) {
            return Err(EditError::OutOfRange);
        }
        let (Some(first), Some(last)) = (ms.first(), ms.last()) else {
            return Ok(0);
        };
        let grow = ms.len().saturating_mul(with.chars().count());
        if grow > PASTE_MAX_CHARS {
            return Err(EditError::TooLarge);
        }
        let top = |m: &Match| m.cell.map_or(m.from.block, |c| c.block);
        let (a, z) = (top(first), top(last));
        let mut blocks = vec![];
        let mut rec = self.recorder();
        for b in a..=z {
            let mut block = self
                .document()
                .body
                .get(b)
                .cloned()
                .ok_or(EditError::NoSuchBlock)?;
            let mine: Vec<Match> = ms.iter().filter(|m| top(m) == b).copied().collect();
            // 段落（本文かセルの中）ごとにまとめて差し替える。
            for same in mine.chunk_by(|x, y| (x.cell, x.from.block) == (y.cell, y.from.block)) {
                let (cell, inner) = (same[0].cell, same[0].from.block);
                let para = match (&mut block, cell) {
                    (Block::Paragraph(p), None) => p,
                    (Block::Table(t), Some(c))
                        if t.merge_head(c.row, c.cell) == (c.row, c.cell) =>
                    {
                        match t
                            .rows
                            .get_mut(c.row)
                            .and_then(|r| r.cells.get_mut(c.cell))
                            .and_then(|c| c.get_mut(inner))
                        {
                            Some(Block::Paragraph(p)) => p,
                            _ => return Err(EditError::NotParagraph),
                        }
                    }
                    _ => return Err(EditError::NotParagraph),
                };
                replace_in(para, same, with, rec.as_mut())?;
            }
            blocks.push(block);
        }
        self.run(Step::Body(a, z - a + 1, blocks))?;
        Ok(ms.len())
    }
}

/// 1つの段落の該当（前から順）を `with` に置き換える。
fn replace_in(
    para: &mut Paragraph,
    ms: &[Match],
    with: &str,
    rec: Option<&mut Rec>,
) -> Result<(), EditError> {
    let len = char_len(&para.runs);
    let mut at = 0;
    for m in ms {
        if m.from.offset < at || m.to.offset > len || m.from.offset > m.to.offset {
            return Err(EditError::OutOfRange);
        }
        at = m.to.offset;
    }
    if let Some(rec) = rec {
        let spans: Vec<_> = ms.iter().map(|m| (m.from.offset, m.to.offset)).collect();
        *para = tracked_replace(para, &spans, with, rec);
        return Ok(());
    }
    // 後ろから差し替える。該当の中の文字の無いラン（挿入画像・脚注の参照）は置き換えた文字の前に残す
    let runs = &mut para.runs;
    for m in ms.iter().rev() {
        let i = split_runs(runs, m.from.offset);
        let j = split_runs(runs, m.to.offset);
        let (mut kept, text): (Vec<_>, Vec<_>) = runs.drain(i..j).partition(|r| r.text.is_empty());
        if !with.is_empty()
            && let Some(mut r) = text.into_iter().next()
        {
            r.text = with.to_string();
            kept.push(r);
        }
        runs.splice(i..i, kept);
    }
    Ok(())
}
