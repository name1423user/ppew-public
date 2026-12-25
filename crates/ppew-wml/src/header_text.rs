//! ヘッダー・フッターを1行の文字で直す。ページ番号などのフィールドは `{ページ}` のような語で見せ、
//! 直していない所の書式・フィールド・画像は元のまま残す。

use crate::edit::{EditError, Editor};
use crate::model::*;
use crate::sections_edit::header_footer_part;

/// 段落の区切り。数は変えられない。
pub const HF_BREAK: &str = "{改行}";
const TOKENS: [(&str, &str); 3] = [
    ("{ページ}", "PAGE"),
    ("{総ページ}", "NUMPAGES"),
    ("{日付}", "DATE"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Ch(char),
    /// `TOKENS` の番号。
    Field(usize),
    Break,
}

fn field_of(r: &Run) -> Option<usize> {
    let name = match (&r.field, r.new_field) {
        (Some(m), _) => m.instr.split_whitespace().next()?.to_ascii_uppercase(),
        (None, Some(f)) => f.instr().to_string(),
        _ => return None,
    };
    TOKENS.iter().position(|t| t.1 == name)
}

/// フィールドの前後の区切りなど、画面に何も出さないラン。
fn silent(r: &Run) -> bool {
    r.text.is_empty()
        && r.new_image.is_none()
        && r.image.is_none()
        && r.note_ref.is_none()
        && r.new_field.is_none()
}

/// 段落の並びと、各要素を持つランの番号。
fn units(p: &Paragraph) -> Vec<(Unit, usize)> {
    let mut out = Vec::new();
    let mut last = None;
    for (i, r) in p.runs.iter().enumerate() {
        match field_of(r) {
            Some(t) if !r.text.is_empty() || r.new_field.is_some() => {
                // 読み込んだフィールドの表示値が何ランに分かれていても1つ。
                let id = r.field.as_ref().map(|m| m.id);
                if id.is_none() || last != id {
                    out.push((Unit::Field(t), i));
                }
                last = id;
            }
            _ => {
                if !r.text.is_empty() {
                    last = None;
                }
                out.extend(r.text.chars().map(|c| (Unit::Ch(c), i)));
            }
        }
    }
    out
}

fn parse(mut s: &str) -> Vec<Unit> {
    let mut out = Vec::new();
    while let Some(c) = s.chars().next() {
        if let Some(rest) = s.strip_prefix(HF_BREAK) {
            out.push(Unit::Break);
            s = rest;
        } else if let Some((i, rest)) = TOKENS
            .iter()
            .enumerate()
            .find_map(|(i, t)| Some((i, s.strip_prefix(t.0)?)))
        {
            out.push(Unit::Field(i));
            s = rest;
        } else {
            out.push(Unit::Ch(c));
            s = &s[c.len_utf8()..];
        }
    }
    out
}

/// `like` の書式を持つラン列（文字はまとめ、フィールドは新しいフィールドにする）。
fn runs_of(units: &[Unit], like: &Run) -> Vec<Run> {
    let base = Run {
        text: String::new(),
        new_image: None,
        new_field: None,
        field: None,
        image: None,
        picture: None,
        note_ref: None,
        link: None,
        md_link: None,
        source: Source {
            part: String::new(),
            index: usize::MAX,
        },
        ..like.clone()
    };
    let mut out: Vec<Run> = Vec::new();
    for u in units {
        match *u {
            Unit::Ch(c) => match out.last_mut().filter(|r| r.new_field.is_none()) {
                Some(r) => r.text.push(c),
                None => out.push(Run {
                    text: c.into(),
                    ..base.clone()
                }),
            },
            Unit::Field(i) => {
                let new_field = match i {
                    0 => Some(PageField::Page),
                    1 => Some(PageField::NumPages),
                    _ => None,
                };
                // 日付は新しく作れないので、語のまま文字にする。
                out.push(Run {
                    text: new_field.map_or_else(|| TOKENS[i].0.to_string(), |_| "1".into()),
                    new_field,
                    ..base.clone()
                });
            }
            Unit::Break => {}
        }
    }
    out
}

/// `old` の段落の `from..to`（要素の位置）を `new` に差し替える。
fn replace(p: &mut Paragraph, from: usize, to: usize, new: &[Unit]) {
    let old = units(p);
    let like = old
        .iter()
        .take(from)
        .rev()
        .chain(old.iter().skip(from))
        .find(|(u, _)| matches!(u, Unit::Ch(_)))
        .or(old.first())
        .and_then(|&(_, i)| p.runs.get(i))
        .cloned()
        .unwrap_or_default();
    let mut runs: Vec<Run> = p.runs.iter().cloned().collect();
    if old[from..to]
        .iter()
        .any(|(u, _)| matches!(u, Unit::Field(_)))
    {
        // フィールドを消す直しは段落を作り直す（画像と脚注の参照は残す）。
        let mut all: Vec<Unit> = old.iter().map(|&(u, _)| u).collect();
        all.splice(from..to, new.iter().copied());
        let kept = runs
            .into_iter()
            .filter(|r| r.new_image.is_some() || r.image.is_some() || r.note_ref.is_some());
        let mut next = runs_of(&all, &like);
        next.extend(kept);
        p.fields.clear();
        p.runs = next.into();
        return;
    }
    // 文字だけを消す（後ろから消すので位置がずれない）。
    for k in (from..to).rev() {
        let i = old[k].1;
        let at = old[..k].iter().filter(|(_, j)| *j == i).count();
        if let Some((b, c)) = runs[i].text.char_indices().nth(at) {
            runs[i].text.replace_range(b..b + c.len_utf8(), "");
        }
    }
    let before = from.checked_sub(1).map(|k| old[k]);
    let after = old.get(to).copied();
    let text: Option<String> = new
        .iter()
        .map(|u| match u {
            Unit::Ch(c) => Some(*c),
            _ => None,
        })
        .collect();
    match (before, after, text.clone()) {
        // 隣が文字なら、そのランに足す。
        (Some((Unit::Ch(_), i)), _, Some(t)) => {
            let at = old[..from].iter().filter(|(_, j)| *j == i).count();
            let byte = runs[i]
                .text
                .char_indices()
                .nth(at)
                .map_or(runs[i].text.len(), |(b, _)| b);
            runs[i].text.insert_str(byte, &t);
        }
        (_, Some((Unit::Ch(_), i)), Some(t)) => runs[i].text.insert_str(0, &t),
        // まるごと打ち直したら、元のランに入れて書式を残す。
        _ if text.is_some() && matches!(old.get(from), Some((Unit::Ch(_), _))) && from < to => {
            let i = old[from].1;
            runs[i]
                .text
                .insert_str(0, text.as_deref().unwrap_or_default());
        }
        (before, after, _) => {
            let at = match (before, after) {
                // フィールドの直前: 区切りのランより前に入れる。
                (None, Some((_, mut i))) => {
                    while i > 0 && silent(&runs[i - 1]) {
                        i -= 1;
                    }
                    i
                }
                // 後ろ: 閉じる区切りのランより後。
                (Some((Unit::Ch(_), i)), _) => {
                    let at = old[..from].iter().filter(|(_, j)| *j == i).count();
                    let before: usize = runs[..i].iter().map(|r| r.text.chars().count()).sum();
                    crate::edit::split_runs(&mut runs, before + at)
                }
                (Some((_, mut i)), _) => {
                    let id = runs[i].field.as_ref().map(|m| m.id);
                    while runs.get(i + 1).is_some_and(|r| {
                        silent(r) || (id.is_some() && r.field.as_ref().map(|m| m.id) == id)
                    }) {
                        i += 1;
                    }
                    i + 1
                }
                (None, None) => runs.len(),
            };
            let insert = runs_of(new, &like);
            runs.splice(at..at, insert);
        }
    }
    p.runs = runs.into();
}

fn paragraphs(blocks: &[Block]) -> impl Iterator<Item = &Paragraph> {
    blocks.iter().filter_map(|b| match b {
        Block::Paragraph(p) => Some(p),
        _ => None,
    })
}

fn line(blocks: &[Block]) -> String {
    paragraphs(blocks)
        .map(|p| {
            units(p)
                .iter()
                .map(|&(u, _)| match u {
                    Unit::Ch(c) => c.to_string(),
                    Unit::Field(i) => TOKENS[i].0.to_string(),
                    Unit::Break => HF_BREAK.to_string(),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(HF_BREAK)
}

impl Editor {
    /// 節のヘッダー（フッター）の中身を1行にしたもの（無ければ空）。
    pub fn header_footer_line(
        &self,
        section: usize,
        kind: &HeaderFooterKind,
        scope: &HeaderFooterScope,
    ) -> String {
        header_footer_line(self.document(), section, kind, scope)
    }

    /// 節のヘッダー（フッター）を `text`（`header_footer_line` の形）にする。無ければ新しい部品を作る。
    /// `{改行}` の数を変える直しは `OutOfRange`。
    pub fn set_header_footer_text(
        &mut self,
        section: usize,
        kind: HeaderFooterKind,
        scope: HeaderFooterScope,
        text: &str,
    ) -> Result<(), EditError> {
        let mut secs = self.document().sections.clone();
        let mut hfs = self.document().headers_footers.clone();
        let part = header_footer_part(&mut secs, &hfs, section, &kind, &scope)?;
        let at = match hfs.iter().position(|h| h.source.part == part) {
            Some(at) => at,
            None => {
                hfs.push(HeaderFooter {
                    kind,
                    scope,
                    blocks: vec![],
                    wrapped: vec![],
                    source: Source { part, index: 0 },
                });
                hfs.len() - 1
            }
        };
        let blocks = &mut hfs[at].blocks;
        if paragraphs(blocks).next().is_none() {
            blocks.push(Block::Paragraph(Paragraph::default()));
        }
        let new = parse(text);
        let old = parse(&line(blocks));
        let breaks = |u: &[Unit]| u.iter().filter(|u| **u == Unit::Break).count();
        if breaks(&new) != breaks(&old) {
            return Err(EditError::OutOfRange);
        }
        let mut old_lines = old.split(|u| *u == Unit::Break);
        let mut new_lines = new.split(|u| *u == Unit::Break);
        for b in blocks.iter_mut() {
            let Block::Paragraph(p) = b else { continue };
            let (Some(o), Some(n)) = (old_lines.next(), new_lines.next()) else {
                break;
            };
            // 同じ前後を残して、違う所だけを差し替える。
            let head = o.iter().zip(n).take_while(|(a, b)| a == b).count();
            let tail = o[head..]
                .iter()
                .rev()
                .zip(n[head..].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            if head + tail < o.len() || head + tail < n.len() {
                replace(p, head, o.len() - tail, &n[head..n.len() - tail]);
            }
        }
        self.run(crate::edit::Step::Layout(secs, hfs))
    }
}

/// `Editor::header_footer_line` の文書版。
pub fn header_footer_line(
    doc: &Document,
    section: usize,
    kind: &HeaderFooterKind,
    scope: &HeaderFooterScope,
) -> String {
    let part = doc.sections.get(section).and_then(|s| {
        s.header_footer_refs
            .iter()
            .find(|r| r.kind == *kind && r.scope == *scope)?
            .part
            .as_ref()
    });
    doc.headers_footers
        .iter()
        .find(|h| Some(&h.source.part) == part)
        .map_or_else(String::new, |h| line(&h.blocks))
}
