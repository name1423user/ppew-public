//! 箇条書きと番号（入れ子・振り直し）（WR-M3-4b、SPEC:116）。
//!
//! 番号は段落の並びから毎回数え直す（`labels`）ので、段落を足す・消す・段下げすると自動で振り直される。
//! 数え方は Word と同じ: 同じ `abstractNum` を使う `num` は番号をつなげて数え（別の `num` で
//! 新しく始めれば 1 から）、あるレベルが進むとそれより深いレベルは最初に戻る。

use crate::edit::{Edit, EditError, Editor};
use crate::model::{AbstractNum, Block, Document, Num, NumLevel, NumRef, Numbering};
use std::collections::HashMap;

const MAX_LEVEL: u32 = 8;
/// 英字・ローマ数字で表す番号の上限（Word の開始番号の上限）。超えたら数字。文字列が巨大になるのを防ぐ。
const MAX_LETTER_NUMBER: u32 = 32767;

/// 番号の書式（`w:lvlText`）の上限（文字数）。超えた分は表示しない（資料の定義は変えない）。
const MAX_LVL_TEXT: usize = 255;
/// 置き換えた後の番号の上限（文字数）。英字の番号1つ（最長 1261 文字）は切れない大きさ。
const MAX_LABEL: usize = 2048;

fn capped(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn roman(mut n: u32, upper: bool) -> String {
    const T: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut s = String::new();
    for (v, r) in T {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    if upper { s.to_uppercase() } else { s }
}

/// a, b, … z, aa, bb, …（Word の英字の番号は同じ文字の繰り返し）。
fn letters(n: u32, upper: bool) -> String {
    let n = n.max(1) - 1;
    let c = (b'a' + (n % 26) as u8) as char;
    let c = if upper { c.to_ascii_uppercase() } else { c };
    std::iter::repeat_n(c, (n / 26 + 1) as usize).collect()
}

pub(crate) fn format(fmt: &str, n: u32) -> String {
    match fmt {
        _ if n > MAX_LETTER_NUMBER => n.to_string(),
        "lowerLetter" => letters(n, false),
        "upperLetter" => letters(n, true),
        "lowerRoman" => roman(n, false),
        "upperRoman" => roman(n, true),
        "decimalZero" => format!("{n:02}"),
        _ => n.to_string(),
    }
}

/// 本文のブロックごとの番号の文字列（番号の無い段落・段落でないブロックは `None`）。
/// 箇条書き（`bullet`）は記号そのもの。定義が無い `numId` は `None`。
pub fn labels(doc: &Document) -> Vec<Option<String>> {
    let num = &doc.numbering;
    // abstractNum の id → レベルごとの現在の値
    let mut counters: HashMap<u32, [Option<u32>; 9]> = HashMap::new();
    doc.body
        .iter()
        .map(|b| {
            let Block::Paragraph(p) = b else { return None };
            let r = p.numbering.as_ref()?;
            let lvl = num.level(r.num_id, r.level)?;
            let abs = num.nums.iter().find(|n| n.id == r.num_id)?.abstract_id;
            let cur = counters.entry(abs).or_default();
            let l = r.level.min(MAX_LEVEL) as usize;
            cur[l] = Some(cur[l].map_or(lvl.start, |v| v.saturating_add(1)));
            cur[l + 1..].fill(None);
            if lvl.fmt == "bullet" {
                return Some(capped(&lvl.text, MAX_LVL_TEXT));
            }
            // 置き換える前に切る（`%1` を大量に並べて巨大な文字列を作らせない）
            let mut out = capped(&lvl.text, MAX_LVL_TEXT);
            for k in (0..=MAX_LEVEL as usize).rev() {
                let pat = format!("%{}", k + 1);
                if !out.contains(&pat) {
                    continue;
                }
                let kl = num.level(r.num_id, k as u32);
                let v = cur[k].unwrap_or_else(|| kl.map_or(1, |x| x.start));
                out = out.replace(&pat, &format(kl.map_or("decimal", |x| x.fmt.as_str()), v));
            }
            Some(capped(&out, MAX_LABEL))
        })
        .collect()
}

fn new_list_def(num: &mut Numbering, ordered: bool) -> u32 {
    let abs_id = num.abstracts.iter().map(|a| a.id + 1).max().unwrap_or(0);
    let num_id = num.nums.iter().map(|n| n.id + 1).max().unwrap_or(1).max(1);
    let levels = (0..=MAX_LEVEL)
        .map(|level| NumLevel {
            level,
            start: 1,
            fmt: match (ordered, level % 3) {
                (false, _) => "bullet",
                (true, 0) => "decimal",
                (true, 1) => "lowerLetter",
                (true, _) => "lowerRoman",
            }
            .into(),
            text: if ordered {
                format!("%{}.", level + 1)
            } else {
                "・".into()
            },
        })
        .collect();
    num.abstracts.push(AbstractNum { id: abs_id, levels });
    num.nums.push(Num {
        id: num_id,
        abstract_id: abs_id,
    });
    num_id
}

impl Editor {
    fn map_paras(
        &mut self,
        from: usize,
        to: usize,
        f: impl Fn(&mut crate::model::Paragraph),
    ) -> Result<(), EditError> {
        let body = &self.document().body;
        if from > to || to >= body.len() {
            return Err(EditError::OutOfRange);
        }
        let with = body[from..=to]
            .iter()
            .map(|b| match b {
                Block::Paragraph(p) => {
                    let mut p = p.clone();
                    f(&mut p);
                    Block::Paragraph(p)
                }
                other => other.clone(),
            })
            .collect();
        self.apply(Edit::Replace {
            at: from,
            remove: to - from + 1,
            with,
        })
    }

    /// 新しい箇条書き（`ordered=false`）か番号つきの一覧（1 から数える）を `from`〜`to` に付ける。
    /// 新しい `num` を作るので、前の一覧の続きにはならない（番号の振り直し）。
    pub fn start_list(&mut self, from: usize, to: usize, ordered: bool) -> Result<(), EditError> {
        let mut num = self.document().numbering.clone();
        let id = new_list_def(&mut num, ordered);
        self.map_paras(from, to, |p| {
            p.numbering = Some(NumRef {
                num_id: id,
                level: 0,
            })
        })?;
        self.set_numbering(num);
        Ok(())
    }

    /// 既にある一覧（`num_id`）の続きとして付ける。
    pub fn continue_list(&mut self, from: usize, to: usize, num_id: u32) -> Result<(), EditError> {
        if !self
            .document()
            .numbering
            .nums
            .iter()
            .any(|n| n.id == num_id)
        {
            return Err(EditError::NoSuchNumbering);
        }
        self.map_paras(from, to, |p| {
            p.numbering = Some(NumRef { num_id, level: 0 })
        })
    }

    /// 一覧から外す。
    pub fn remove_list(&mut self, from: usize, to: usize) -> Result<(), EditError> {
        self.map_paras(from, to, |p| p.numbering = None)
    }

    /// 一覧の段落の入れ子の深さを `delta` だけ変える（0〜8 に収める。一覧でない段落は変えない）。
    pub fn shift_list_level(
        &mut self,
        from: usize,
        to: usize,
        delta: i32,
    ) -> Result<(), EditError> {
        self.map_paras(from, to, |p| {
            if let Some(r) = p.numbering.as_mut() {
                r.level = r.level.saturating_add_signed(delta).min(MAX_LEVEL);
            }
        })
    }
}
