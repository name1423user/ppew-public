//! UX-03「つながった数字」（D-167）の .docx 分。記録の型は `ppew_core::links`。
//! 元の表を読むのは呼ぶ側（利用者に確かめてから）。ここは勝手には書き換えない。
//!
//! 数字の場所（`Link::place`）は「前の文字数:前後の文字」。ブロック番号は編集でずれるので使わない。
//! 開いた直後は前後が丸ごと一致する所が1つだけのときに限り場所が決まる。開いている間は
//! 編集のたびの差分で場所を追い、決まらないものは書き換えも保存もしない。

use crate::cell_edit::CellAt;
use crate::docx::main_part_name;
use crate::edit::{EditError, Editor, Pos};
use crate::find_replace::Match;
use crate::model::{Block, Document, Paragraph};
use ppew_core::links::{Copied, Link, safe_source_path};

/// 場所の目印に使う前後の文字数。
const CONTEXT: usize = 20;
/// 段落の区切り。XML の属性で改行は空白になるので、改行は使わない。
const SEP: char = '¶';

/// 本文の段落（表のセルを含む。`find_all` と同じ範囲）を1本につないだもの。
#[derive(Default)]
struct Flat {
    text: Vec<char>,
    /// (始まりの文字位置, 長さ, 表のセル, 段落の番号)
    segments: Vec<(usize, usize, Option<CellAt>, usize)>,
}

impl Flat {
    fn new(doc: &Document) -> Flat {
        let mut flat = Flat::default();
        let mut add = |cell, block, p: &Paragraph| {
            if !flat.segments.is_empty() {
                flat.text.push(SEP);
            }
            let start = flat.text.len();
            // XML に書けない文字と改行・タブは空白にする（文字数は変えない）
            flat.text.extend(p.runs.iter().flat_map(|r| {
                r.text.chars().map(|c| {
                    if c < ' ' || c == '\u{fffe}' || c == '\u{ffff}' {
                        ' '
                    } else {
                        c
                    }
                })
            }));
            flat.segments
                .push((start, flat.text.len() - start, cell, block));
        };
        for (b, block) in doc.body.iter().enumerate() {
            match block {
                Block::Paragraph(p) => add(None, b, p),
                Block::Table(t) => {
                    for (row, r) in t.rows.iter().enumerate() {
                        for (cell, blocks) in r.cells.iter().enumerate() {
                            if t.merge_head(row, cell) != (row, cell) {
                                continue;
                            }
                            let at = CellAt {
                                block: b,
                                row,
                                cell,
                            };
                            for (i, block) in blocks.iter().enumerate() {
                                if let Block::Paragraph(p) = block {
                                    add(Some(at), i, p);
                                }
                            }
                        }
                    }
                }
                Block::Other(_) => {}
            }
        }
        flat
    }

    fn to_match(&self, at: usize, len: usize) -> Option<Match> {
        let &(start, _, cell, block) = self
            .segments
            .iter()
            .find(|&&(start, n, ..)| start <= at && at + len <= start + n)?;
        let pos = |offset| Pos { block, offset };
        Some(Match {
            cell,
            from: pos(at - start),
            to: pos(at - start + len),
        })
    }

    fn offset(&self, cell: Option<CellAt>, pos: Pos) -> Option<usize> {
        self.segments
            .iter()
            .find(|s| s.2 == cell && s.3 == pos.block && pos.offset <= s.1)
            .map(|s| s.0 + pos.offset)
    }

    /// `at` に `value` がそのままあるか。`100` が `1000` や `1,100` の一部なら違う。
    fn holds(&self, at: usize, value: &[char]) -> bool {
        let end = at + value.len();
        let t = &self.text;
        let joins = |c: char| c.is_numeric() || c == '.' || c == ',';
        !value.is_empty()
            && t.get(at..end) == Some(value)
            && self.to_match(at, value.len()).is_some()
            && !at.checked_sub(1).is_some_and(|i| joins(t[i]))
            && !t.get(end).is_some_and(|&c| {
                c.is_numeric()
                    || ((c == '.' || c == ',') && t.get(end + 1).is_some_and(|d| d.is_numeric()))
            })
    }

    fn place(&self, at: usize, len: usize) -> String {
        let before = &self.text[at.saturating_sub(CONTEXT)..at];
        let after = &self.text[at + len..self.text.len().min(at + len + CONTEXT)];
        let joined: String = before.iter().chain(after).collect();
        format!("{}:{joined}", before.len())
    }

    /// `place` と前後が一致する場所が1つだけなら、その位置。
    fn resolve(&self, link: &Link) -> Option<usize> {
        let value: Vec<char> = link.value.chars().collect();
        let (n, context) = link.place.split_once(':')?;
        let n: usize = n.parse().ok()?;
        let context: Vec<char> = context.chars().collect();
        let (before, after) = context.split_at_checked(n)?;
        if before.len() > CONTEXT || after.len() > CONTEXT {
            return None;
        }
        let mut found = (0..self.text.len()).filter(|&at| {
            // 目印が短いのは文書の端だったから。端でない所には当てない
            self.holds(at, &value)
                && self.text[..at].ends_with(before)
                && (before.len() == CONTEXT || at == before.len())
                && self.text[at + value.len()..].starts_with(after)
                && (after.len() == CONTEXT || at + value.len() + after.len() == self.text.len())
        });
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }
}

/// 古くなった（か、元が読めない）数字1件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stale {
    /// `LinkedNumbers::update` に渡す番号。
    pub link: usize,
    /// 元の表のいまの文字。`None` は読めない。
    pub now: Option<String>,
}

/// 開いている文書のつながった数字。番号は閉じるまで変わらない。
pub struct LinkedNumbers {
    links: Vec<Link>,
    at: Vec<Option<usize>>,
    flat: Flat,
}

impl LinkedNumbers {
    /// `links` は `load_links` の結果（新しい文書は空）。
    pub fn new(doc: &Document, links: Vec<Link>) -> Self {
        let flat = Flat::new(doc);
        let at = links.iter().map(|l| flat.resolve(l)).collect();
        LinkedNumbers { links, at, flat }
    }

    /// 編集・元に戻す・やり直すのたびに呼ぶ。呼び忘れて複数の編集が重なると、
    /// その間の数字は前後の文字だけで探し直す（決まらなければ外れる）。
    pub fn sync(&mut self, doc: &Document) {
        let now = Flat::new(doc);
        let (old, new) = (&self.flat.text, &now.text);
        let min = old.len().min(new.len());
        let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let tail = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        // 変わった所の位置が一つに決まらない（同じ文字の並び）ときは、広い方に取る
        let safe_head = head.min(min - tail);
        let safe_tail = tail.min(min - head);
        let unchanged = old == new;
        for (link, at) in self.links.iter_mut().zip(&mut self.at) {
            let value: Vec<char> = link.value.chars().collect();
            let moved = at.and_then(|a| {
                if unchanged || a + value.len() <= safe_head {
                    Some(a)
                } else if a >= old.len() - safe_tail {
                    Some(a + new.len() - old.len())
                } else {
                    None
                }
            });
            *at = moved
                .filter(|&a| now.holds(a, &value))
                .or_else(|| now.resolve(link));
            // 場所が分かる間は目印を書き直す。外れたら前の目印を残す（元に戻すと当たる）
            if let Some(a) = *at {
                link.place = now.place(a, value.len());
            }
        }
        self.flat = now;
    }

    /// 場所が分かっているつながり（番号, 記録, 本文の場所）。同じ場所は新しい方だけ。
    pub fn items(&mut self, doc: &Document) -> Vec<(usize, Link, Match)> {
        // つないだ数字が無ければ、打鍵のたびに全文を写さない（paste と update は自分で sync する）。
        if self.links.is_empty() {
            return vec![];
        }
        self.sync(doc);
        (0..self.links.len())
            .filter_map(|i| {
                let at = self.at[i]?;
                let value = &self.links[i].value;
                let newer = (i + 1..self.links.len())
                    .any(|j| self.at[j] == Some(at) && self.links[j].value == *value);
                let m = self.flat.to_match(at, value.chars().count())?;
                (!newer).then(|| (i, self.links[i].clone(), m))
            })
            .collect()
    }

    /// 保存する一覧（場所の分からないものは落とす）。
    pub fn to_save(&mut self, doc: &Document) -> Vec<Link> {
        self.items(doc).into_iter().map(|(_, l, _)| l).collect()
    }

    /// 元の表と違う数字。`current` は元のいまの文字（読めなければ `None`）。何も書き換えない。
    pub fn stale(
        &mut self,
        doc: &Document,
        mut current: impl FnMut(&Link) -> Option<String>,
    ) -> Vec<Stale> {
        self.items(doc)
            .into_iter()
            .filter_map(|(i, link, _)| {
                let now = current(&link);
                (now.as_ref() != Some(&link.value)).then_some(Stale { link: i, now })
            })
            .collect()
    }

    /// Sheets の数字を `pos` に入れてつなぐ（本文の差し替え1歩）。`file` は
    /// `ppew_core::links::relative_source` で作った相対パス。選択は呼ぶ側が先に消す。
    pub fn paste(
        &mut self,
        ed: &mut Editor,
        cell: Option<CellAt>,
        pos: Pos,
        copied: &Copied,
        file: &str,
    ) -> Result<(), EditError> {
        let value = copied.value.trim();
        if value.is_empty() || value.chars().any(char::is_control) || !safe_source_path(file) {
            return Err(EditError::OutOfRange);
        }
        self.sync(ed.document());
        match cell {
            Some(c) => ed.paste_text_in_cell(c, pos, value)?,
            None => ed.paste_text(pos, value)?,
        }
        self.sync(ed.document());
        let at = self.flat.offset(cell, pos);
        let len = value.chars().count();
        // 隣が数字だと別の数になるので、文字は入れるがつながない
        let chars: Vec<char> = value.chars().collect();
        if let Some(at) = at.filter(|&a| self.flat.holds(a, &chars)) {
            self.links.push(Link {
                file: file.into(),
                sheet: copied.sheet.clone(),
                cell: copied.cell.clone(),
                value: value.into(),
                place: self.flat.place(at, len),
            });
            self.at.push(Some(at));
        }
        Ok(())
    }

    /// 1件を `now` に直す（1回で元に戻せる。古い記録は残すので、戻しても追える）。
    pub fn update(&mut self, ed: &mut Editor, link: usize, now: &str) -> Result<(), EditError> {
        self.sync(ed.document());
        let now = now.trim();
        if now.is_empty() || now.chars().any(char::is_control) {
            return Err(EditError::OutOfRange);
        }
        let (Some(old), Some(at)) = (self.links.get(link), self.at.get(link).copied().flatten())
        else {
            return Err(EditError::OutOfRange);
        };
        let mut new = old.clone();
        new.value = now.into();
        let m = self
            .flat
            .to_match(at, old.value.chars().count())
            .ok_or(EditError::OutOfRange)?;
        ed.replace_match(m, now)?;
        self.sync(ed.document());
        new.place = self.flat.place(at, now.chars().count());
        self.links.push(new);
        self.at.push(Some(at));
        Ok(())
    }
}

/// 文書に覚えてある、つながった数字（D-167）。無い・壊れているときは空。
pub fn load_links(pkg: &ppew_core::package::Package) -> Vec<Link> {
    crate::save::links_part(pkg)
        .and_then(|n| pkg.read_xml_part(&n).ok())
        .and_then(|b| ppew_core::links::from_xml(&b).ok())
        .unwrap_or_default()
}

/// 保存したばかりの .docx（`save_edited`・`save_new` の結果）に一覧を書く。
pub fn write_links(docx: Vec<u8>, links: &[Link]) -> Result<Vec<u8>, ppew_ooxml::SaveError> {
    use ppew_core::package::{Limits, open_package_bytes};
    let pkg = open_package_bytes(docx.clone(), &Limits::default())
        .map_err(|_| ppew_ooxml::SaveError::Broken)?;
    let main = main_part_name(&pkg).map_err(|_| ppew_ooxml::SaveError::Broken)?;
    Ok(crate::save::links(&pkg, &main, links)?.unwrap_or(docx))
}
