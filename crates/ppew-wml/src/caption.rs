//! 図表番号。Word と同じ `SEQ` フィールドの段落を入れ、本文の順に番号を振り直す。
//! 読み込んだフィールドは表示の数字だけを書き換える（命令と `Paragraph::fields` は元のまま）。
//! shortcut: 数えるのは本文の段落だけ（表のセル・テキストボックスの中の図表番号は数えない）。
//! shortcut: 章番号で振り直す指定（`\s`）と算用数字でない書式（`\* ROMAN` など）の番号は書き換えない。

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::edit::{Edit, EditError, Editor, Pos, char_len, split_runs};
use crate::model::*;
use crate::revisions::{marks_after_delete, marks_after_insert};

struct Seq {
    label: String,
    /// `\r N`（この番号から振り直す）。
    restart: Option<u32>,
    /// `\c`（直前の番号を繰り返す）。
    repeat: bool,
    /// `\h`（番号を出さない）。
    hidden: bool,
    /// 書き換えられない指定がある。
    keep: bool,
}

fn parse(instr: &str) -> Option<Seq> {
    let mut it = instr.split_whitespace();
    if !it.next()?.eq_ignore_ascii_case("SEQ") {
        return None;
    }
    let mut seq = Seq {
        label: it.next()?.trim_matches('"').to_string(),
        restart: None,
        repeat: false,
        hidden: false,
        keep: false,
    };
    while let Some(t) = it.next() {
        match t {
            "\\r" => seq.restart = it.next().and_then(|n| n.parse().ok()),
            "\\c" => seq.repeat = true,
            "\\h" => seq.hidden = true,
            "\\s" => seq.keep = true,
            "\\*" => {
                seq.keep |= it.next().is_some_and(|f| {
                    !f.eq_ignore_ascii_case("ARABIC") && !f.eq_ignore_ascii_case("MERGEFORMAT")
                })
            }
            _ => {}
        }
    }
    Some(seq)
}

/// `from` 文字目より後ろで最初の「ラベル＋空白＋数字」の、数字の範囲。
fn number_after(text: &[char], label: &str, from: usize) -> Option<Range<usize>> {
    let label: Vec<char> = label.chars().collect();
    (from..text.len()).find_map(|i| {
        if !text.get(i..)?.starts_with(&label) {
            return None;
        }
        let mut a = i + label.len();
        while text.get(a).is_some_and(|c| c.is_whitespace()) {
            a += 1;
        }
        let n = text
            .get(a..)?
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
        (n > 0).then(|| a..a + n)
    })
}

/// 段落の中の `SEQ` を出てくる順に。範囲は番号の文字の位置（見つからなければ `None`）。
fn seqs(p: &Paragraph) -> Vec<(Seq, Option<Range<usize>>)> {
    let text: Vec<char> = p.runs.iter().flat_map(|r| r.text.chars()).collect();
    // 保存前に足したフィールドは、ランがそのまま番号
    let mut out = vec![];
    let mut at = 0;
    for r in &p.runs {
        let n = r.text.chars().count();
        if let Some(s) = r.new_field.and_then(|f| parse(f.instr())) {
            out.push((s, Some(at..at + n)));
        }
        at += n;
    }
    let added: Vec<usize> = out
        .iter()
        .filter_map(|s| Some(s.1.as_ref()?.start))
        .collect();
    let mut from = 0;
    for s in p.fields.iter().filter_map(|f| parse(&f.instr)) {
        // 足したばかりの番号は飛ばして、次の番号を引く。出さない指定（`\h`）は番号が無い
        let hit = std::iter::from_fn(|| {
            if s.hidden {
                return None;
            }
            let h = number_after(&text, &s.label, from)?;
            from = h.end;
            Some(h)
        })
        .find(|h| !added.contains(&h.start));
        out.push((s, hit));
    }
    out.sort_by_key(|s| s.1.as_ref().map_or(usize::MAX, |r| r.start));
    out
}

/// `range` の文字を `with` にする（書式は先頭の文字のランのもの）。
fn set_text(p: &mut Paragraph, range: Range<usize>, with: &str) {
    let mut at = 0;
    let mut put = false;
    for r in &mut p.runs {
        let chars: Vec<char> = r.text.chars().collect();
        let (s, e) = (at, at + chars.len());
        at = e;
        if e <= range.start || s >= range.end {
            continue;
        }
        let head = range.start.saturating_sub(s).min(chars.len());
        let tail = range.end.saturating_sub(s).min(chars.len());
        let mut text: String = chars.iter().take(head).collect();
        if !put {
            text.push_str(with);
            put = true;
        }
        text.extend(chars.iter().skip(tail));
        r.text = text;
    }
    let n = with.chars().count();
    if n != range.len() {
        marks_after_delete(p, range.start, range.end);
        marks_after_insert(p, range.start, n);
    }
}

/// 読み込んだフィールドを、貼り付け先でも保存できる形にする。図・表の番号は新しいフィールドのランにして
/// 振り直せるまま残し、ほかは表示の文字になる。
/// shortcut: ラベルが図・表でない番号、`\r` などの指定がある番号も文字になる。
pub(crate) fn detach_fields(p: &mut Paragraph) {
    let found: Vec<_> = seqs(p)
        .into_iter()
        .filter(|(s, _)| !s.keep && !s.repeat && !s.hidden && s.restart.is_none())
        .filter_map(|(s, range)| {
            let field = match s.label.as_str() {
                "図" => PageField::SeqFigure,
                "表" => PageField::SeqTable,
                _ => return None,
            };
            Some((range?, field))
        })
        .collect();
    for (range, field) in found {
        let runs: &mut Vec<Run> = &mut p.runs;
        let i = split_runs(runs, range.start);
        let j = split_runs(runs, range.end);
        let Some(first) = runs.get(i).filter(|r| r.new_field.is_none()) else {
            continue;
        };
        let mut one = first.clone();
        one.text = runs
            .get(i..j)
            .into_iter()
            .flatten()
            .map(|r| &*r.text)
            .collect();
        one.new_field = Some(field);
        runs.splice(i..j, [one]);
    }
    if !p.fields.is_empty() {
        p.fields.clear();
        p.runs.iter_mut().for_each(|r| r.field = None);
    }
}

/// 番号を振り直し、変えたブロックの位置を返す。
fn renumber(body: &mut [Block]) -> BTreeSet<usize> {
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    let mut changed = BTreeSet::new();
    for (i, b) in body.iter_mut().enumerate() {
        let Block::Paragraph(p) = b else { continue };
        let mut wanted = vec![];
        for (s, range) in seqs(p) {
            let n = counts.entry(s.label).or_default();
            *n = match s.restart {
                Some(r) => r,
                None if s.repeat => *n,
                None => n.saturating_add(1),
            };
            if let Some(r) = range.filter(|_| !s.keep) {
                wanted.push((r, n.to_string()));
            }
        }
        // 後ろから書き換えると、前の範囲がずれない
        for (r, n) in wanted.into_iter().rev() {
            let now: String = p
                .runs
                .iter()
                .flat_map(|r| r.text.chars())
                .skip(r.start)
                .take(r.len())
                .collect();
            if now != n {
                set_text(p, r, &n);
                changed.insert(i);
            }
        }
    }
    changed
}

impl Editor {
    /// ブロック `block` の図表番号を入れる（表は上、図は下。番号の振り直しまで1歩で戻る）。
    /// 題を打つ位置（入れた段落の末尾）を返す。
    pub fn insert_caption(&mut self, block: usize, field: PageField) -> Result<Pos, EditError> {
        let doc = self.document();
        if block >= doc.body.len() {
            return Err(EditError::NoSuchBlock);
        }
        let seq = parse(field.instr()).ok_or(EditError::OutOfRange)?;
        let at = if field == PageField::SeqTable {
            block
        } else {
            block + 1
        };
        // 定義の無い文書でも、Word で見分けられるよう `Caption` を付ける
        let style = doc
            .styles
            .iter()
            .find(|s| {
                s.is_paragraph && (s.name.eq_ignore_ascii_case("caption") || s.id == "Caption")
            })
            .map_or_else(|| "Caption".to_string(), |s| s.id.clone());
        let run = |text: String, new_field| Run {
            text,
            new_field,
            ..Default::default()
        };
        // 末尾の空白は、題を打つ文字がフィールドの中に入らないようにする
        let caption = Paragraph {
            style_id: Some(style),
            runs: vec![
                run(format!("{} ", seq.label), None),
                run("1".into(), Some(field)),
                run(" ".into(), None),
            ]
            .into(),
            ..Default::default()
        };
        let mut body = doc.body.clone();
        body.insert(at, Block::Paragraph(caption));
        let changed = renumber(&mut body);
        let first = changed.first().map_or(at, |&c| c.min(at));
        let last = changed.last().map_or(at, |&c| c.max(at));
        let offset = match body.get(at) {
            Some(Block::Paragraph(p)) => char_len(&p.runs),
            _ => 0,
        };
        let with = body.get(first..=last).unwrap_or_default().to_vec();
        self.apply(Edit::Replace {
            at: first,
            remove: last - first,
            with,
        })?;
        Ok(Pos { block: at, offset })
    }

    /// 図表番号を本文の順に振り直し、変えた段落の数を返す（変わらなければ何もしない）。
    pub fn renumber_captions(&mut self) -> Result<usize, EditError> {
        let mut body = self.document().body.clone();
        let changed = renumber(&mut body);
        let (Some(&first), Some(&last)) = (changed.first(), changed.last()) else {
            return Ok(0);
        };
        let with = body.get(first..=last).unwrap_or_default().to_vec();
        self.apply(Edit::Replace {
            at: first,
            remove: with.len(),
            with,
        })?;
        Ok(changed.len())
    }
}
