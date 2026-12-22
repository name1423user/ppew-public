//! 検索と置換（WR-M3-8a）。本文の段落だけが対象（表のセル・ヘッダー・脚注の中は WR-M3-8b 以降）。
//! 置換は全部まとめて本文の差し替え1歩なので、1回で元に戻せる。変更履歴の記録中の置換は削除と挿入の印になる（WR-M4-2a、`revisions.rs`）。

use crate::edit::{EditError, Editor, PASTE_MAX_CHARS, Pos, Step, char_len, split_runs};
use crate::model::*;
use crate::revisions::tracked_replace;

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
    pub from: Pos,
    pub to: Pos,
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
        for (b, blk) in self.document().body.iter().enumerate() {
            if let Block::Paragraph(p) = blk {
                for (s, e) in para_matches(self.document(), p, &q, opts) {
                    out.push(Match {
                        from: Pos {
                            block: b,
                            offset: s,
                        },
                        to: Pos {
                            block: b,
                            offset: e,
                        },
                    });
                }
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
            .find(|m| m.from >= after)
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
        let (a, z) = (first.from.block, last.from.block);
        let mut blocks = vec![];
        let mut rec = self.recorder();
        for b in a..=z {
            let para = match self.document().body.get(b) {
                Some(Block::Paragraph(p)) => p.clone(),
                // 表など段落でない所は手を付けずそのまま残す。
                Some(other) => {
                    blocks.push(other.clone());
                    continue;
                }
                None => return Err(EditError::NoSuchBlock),
            };
            let mine: Vec<&Match> = ms.iter().filter(|m| m.from.block == b).collect();
            if mine.is_empty() {
                blocks.push(Block::Paragraph(para));
                continue;
            }
            let len = char_len(&para.runs);
            if let Some(rec) = rec.as_mut() {
                let mut spans = vec![];
                let mut at = 0;
                for m in &mine {
                    if m.from.offset < at || m.to.offset > len || m.from.offset > m.to.offset {
                        return Err(EditError::OutOfRange);
                    }
                    spans.push((m.from.offset, m.to.offset));
                    at = m.to.offset;
                }
                blocks.push(Block::Paragraph(tracked_replace(&para, &spans, with, rec)));
                continue;
            }
            let mut at = 0;
            for m in &mine {
                if m.from.offset < at || m.to.offset > len || m.from.offset > m.to.offset {
                    return Err(EditError::OutOfRange);
                }
                at = m.to.offset;
            }
            // 後ろから差し替える。該当の中の文字の無いラン（挿入画像・脚注の参照）は置き換えた文字の前に残す
            let mut runs = para.runs.clone();
            for m in mine.iter().rev() {
                let i = split_runs(&mut runs, m.from.offset);
                let j = split_runs(&mut runs, m.to.offset);
                let (mut kept, text): (Vec<_>, Vec<_>) =
                    runs.drain(i..j).partition(|r| r.text.is_empty());
                if !with.is_empty()
                    && let Some(mut r) = text.into_iter().next()
                {
                    r.text = with.to_string();
                    kept.push(r);
                }
                runs.splice(i..i, kept);
            }
            blocks.push(Block::Paragraph(Paragraph { runs, ..para }));
        }
        self.run(Step::Body(a, z - a + 1, blocks))?;
        Ok(ms.len())
    }
}
