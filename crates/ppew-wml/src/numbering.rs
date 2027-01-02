//! 箇条書きと番号（入れ子・振り直し）（WR-M3-4b、SPEC:116）。
//!
//! 番号は段落の並びから毎回数え直す（`labels`）ので、段落を足す・消す・段下げすると自動で振り直される。
//! 数え方は Word と同じ: 同じ `abstractNum` を使う `num` は番号をつなげて数え（別の `num` で
//! 新しく始めれば 1 から）、あるレベルが進むとそれより深いレベルは最初に戻る。

use crate::edit::{Edit, EditError, Editor};
use crate::model::{
    AbstractNum, Block, Document, Num, NumLevel, NumRef, Numbering, Paragraph, Table,
};
use std::collections::{HashMap, HashSet};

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

const AIUEO_HALF: &str = "ｱｲｳｴｵｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓﾔﾕﾖﾗﾘﾙﾚﾛﾜｦﾝ";
const AIUEO_FULL: &str =
    "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン";
const IROHA_HALF: &str = "ｲﾛﾊﾆﾎﾍﾄﾁﾘﾇﾙｦﾜｶﾖﾀﾚｿﾂﾈﾅﾗﾑｳｲﾉｵｸﾔﾏｹﾌｺｴﾃｱｻｷﾕﾒﾐｼｴﾋﾓｾｽ";
const IROHA_FULL: &str = "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセス";
const CIRCLED: &str = "①②③④⑤⑥⑦⑧⑨⑩⑪⑫⑬⑭⑮⑯⑰⑱⑲⑳";
const PARENTHESIZED: &str = "⑴⑵⑶⑷⑸⑹⑺⑻⑼⑽⑾⑿⒀⒁⒂⒃⒄⒅⒆⒇";
const FULL_STOP: &str = "⒈⒉⒊⒋⒌⒍⒎⒏⒐⒑⒒⒓⒔⒕⒖⒗⒘⒙⒚⒛";
const CIRCLED_IDEOGRAPH: &str = "㊀㊁㊂㊃㊄㊅㊆㊇㊈㊉";
const STEMS: &str = "甲乙丙丁戊己庚辛壬癸";
const BRANCHES: &str = "子丑寅卯辰巳午未申酉戌亥";

/// `table` の `n` 番目（1 から）。範囲の外は算用数字。
fn nth(table: &str, n: u32) -> String {
    let c = n.checked_sub(1).and_then(|i| table.chars().nth(i as usize));
    c.map_or_else(|| n.to_string(), String::from)
}

/// `nth` で、終わりまで行ったら最初に戻る（かなの番号）。
fn cycle(table: &str, n: u32) -> String {
    match n {
        0 => "0".into(),
        _ => nth(table, (n - 1) % table.chars().count() as u32 + 1),
    }
}

/// 算用数字の桁ごとの置き換え。
fn digits(n: u32, table: &str) -> String {
    n.to_string()
        .bytes()
        .filter_map(|b| table.chars().nth(usize::from(b - b'0')))
        .collect()
}

/// 位取りつきの漢数字（`n` は 1〜99999）。`one` は「十」などの前の一も書く（大字）。
fn kanji(n: u32, digit: &str, units: [(u32, char); 4], one: bool) -> String {
    if n == 0 {
        return "〇".into();
    }
    let mut s = String::new();
    let mut rest = n;
    for (v, u) in units {
        let d = rest / v;
        rest %= v;
        if d == 0 {
            continue;
        }
        // 「一万」は一を書く
        if d > 1 || one || v == 10000 {
            s.extend(digit.chars().nth(d as usize - 1));
        }
        s.push(u);
    }
    if rest > 0 {
        s.extend(digit.chars().nth(rest as usize - 1));
    }
    s
}

fn ordinal(n: u32) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// shortcut: 英語で綴る `cardinalText`・`ordinalText` などは算用数字。
pub(crate) fn format(fmt: &str, n: u32) -> String {
    const FULL_DIGITS: &str = "０１２３４５６７８９";
    const KANJI_DIGITS: &str = "〇一二三四五六七八九";
    match fmt {
        _ if n > MAX_LETTER_NUMBER => n.to_string(),
        "lowerLetter" => letters(n, false),
        "upperLetter" => letters(n, true),
        "lowerRoman" => roman(n, false),
        "upperRoman" => roman(n, true),
        "decimalZero" => format!("{n:02}"),
        "aiueo" => cycle(AIUEO_HALF, n),
        "aiueoFullWidth" => cycle(AIUEO_FULL, n),
        "iroha" => cycle(IROHA_HALF, n),
        "irohaFullWidth" => cycle(IROHA_FULL, n),
        "decimalFullWidth" | "decimalFullWidth2" => digits(n, FULL_DIGITS),
        "ideographDigital" | "japaneseDigitalTenThousand" => digits(n, KANJI_DIGITS),
        "japaneseCounting" => kanji(
            n,
            "一二三四五六七八九",
            [(10000, '万'), (1000, '千'), (100, '百'), (10, '十')],
            false,
        ),
        "japaneseLegal" => kanji(
            n,
            "壱弐参四伍六七八九",
            [(10000, '萬'), (1000, '阡'), (100, '百'), (10, '拾')],
            true,
        ),
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" => nth(CIRCLED, n),
        "decimalEnclosedParen" => nth(PARENTHESIZED, n),
        "decimalEnclosedFullstop" => nth(FULL_STOP, n),
        "ideographEnclosedCircle" => nth(CIRCLED_IDEOGRAPH, n),
        "ideographTraditional" => nth(STEMS, n),
        "ideographZodiac" => nth(BRANCHES, n),
        "ideographZodiacTraditional" => match n.checked_sub(1) {
            Some(i) => nth(STEMS, i % 10 + 1) + &nth(BRANCHES, i % 12 + 1),
            None => "0".into(),
        },
        "ordinal" => ordinal(n),
        "none" => String::new(),
        _ => n.to_string(),
    }
}

#[derive(Default)]
struct Counters {
    /// abstractNum の id → レベルごとの現在の値。
    current: HashMap<u32, [Option<u32>; 9]>,
    /// `startOverride` で振り直し済みの（`numId`, レベル）。
    restarted: HashSet<(u32, usize)>,
}

/// 次の段落 `p` の番号の文字列。
fn next_label(doc: &Document, counters: &mut Counters, p: &Paragraph) -> Option<String> {
    let num = &doc.numbering;
    let r = doc.numbering_of(p)?;
    let lvl = num.level(r.num_id, r.level)?;
    let abs = num.nums.iter().find(|n| n.id == r.num_id)?.abstract_id;
    let start = |level: usize| {
        let found = num
            .start_overrides
            .iter()
            .find(|o| o.num_id == r.num_id && o.level as usize == level);
        found.map(|o| o.start)
    };
    let cur = counters.current.entry(abs).or_default();
    let l = r.level.min(MAX_LEVEL) as usize;
    // Word と同じく、上書きのある `num` が最初に出た所で振り直す
    if start(l).is_some() && counters.restarted.insert((r.num_id, l)) {
        cur[l] = None;
    }
    cur[l] = Some(cur[l].map_or_else(|| start(l).unwrap_or(lvl.start), |v| v.saturating_add(1)));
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
        let v = cur[k].unwrap_or_else(|| start(k).unwrap_or_else(|| kl.map_or(1, |x| x.start)));
        out = out.replace(&pat, &format(kl.map_or("decimal", |x| x.fmt.as_str()), v));
    }
    Some(capped(&out, MAX_LABEL))
}

/// 表のセルの段落の番号（行, セル, セルの中のブロック）。
pub(crate) type CellLabels = HashMap<(usize, usize, usize), String>;

/// 表の中を文書の順に数える。結合で隠れるセルは数えない。入れ子の表は数えるだけ。
fn cell_labels(doc: &Document, counters: &mut Counters, t: &Table) -> CellLabels {
    let mut out = CellLabels::new();
    let merges = t.merge_map();
    for (ri, r) in t.rows.iter().enumerate() {
        for (ci, cell) in r.cells.iter().enumerate() {
            let head = merges.get(&(ri, ci));
            if head.is_some_and(|m| (m.row, m.col) != (ri, ci)) {
                continue;
            }
            for (i, b) in cell.iter().enumerate() {
                match b {
                    Block::Paragraph(p) => {
                        if let Some(l) = next_label(doc, counters, p) {
                            out.insert((ri, ci, i), l);
                        }
                    }
                    Block::Table(t) => {
                        cell_labels(doc, counters, t);
                    }
                    Block::Other(_) => {}
                }
            }
        }
    }
    out
}

/// 本文のブロックごとの、段落の番号と、表のセルの番号。
pub(crate) fn all_labels(doc: &Document) -> Vec<(Option<String>, CellLabels)> {
    let mut counters = Counters::default();
    let one = |b: &Block| match b {
        Block::Paragraph(p) => (next_label(doc, &mut counters, p), CellLabels::new()),
        Block::Table(t) => (None, cell_labels(doc, &mut counters, t)),
        Block::Other(_) => (None, CellLabels::new()),
    };
    doc.body.iter().map(one).collect()
}

/// 本文のブロックごとの番号の文字列（番号の無い段落・段落でないブロックは `None`）。
/// 箇条書き（`bullet`）は記号そのもの。定義が無い `numId` は `None`。
pub fn labels(doc: &Document) -> Vec<Option<String>> {
    all_labels(doc).into_iter().map(|l| l.0).collect()
}

pub(crate) fn new_list_def(num: &mut Numbering, ordered: bool) -> u32 {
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

/// 定義の無い段へ下げると記号も字下げも消えるので、一番近い浅い段を写して足す。
fn add_level(num: &mut Numbering, num_id: u32, level: u32) {
    let Some(abs) = num
        .nums
        .iter()
        .find(|n| n.id == num_id)
        .map(|n| n.abstract_id)
    else {
        return;
    };
    let Some(a) = num.abstracts.iter_mut().find(|a| a.id == abs) else {
        return;
    };
    if a.levels.iter().any(|l| l.level == level) {
        return;
    }
    let Some(mut new) = a
        .levels
        .iter()
        .filter(|l| l.level < level)
        .max_by_key(|l| l.level)
        .cloned()
    else {
        return;
    };
    new.text = new
        .text
        .replace(&format!("%{}", new.level + 1), &format!("%{}", level + 1));
    // 記号フォントの字は、写した段にはフォントが付かないので普通の記号にする。
    if new
        .text
        .chars()
        .any(|c| ('\u{e000}'..='\u{f8ff}').contains(&c))
    {
        new.text = "•".into();
    }
    new.level = level;
    a.levels.push(new);
}

impl Editor {
    fn map_paras(
        &mut self,
        from: usize,
        to: usize,
        f: impl Fn(&Document, &mut Paragraph),
    ) -> Result<(), EditError> {
        let doc = self.document();
        let body = &doc.body;
        if from > to || to >= body.len() {
            return Err(EditError::OutOfRange);
        }
        let with = body[from..=to]
            .iter()
            .map(|b| match b {
                Block::Paragraph(p) => {
                    let mut p = p.clone();
                    f(doc, &mut p);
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
        self.map_paras(from, to, |_, p| {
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
        self.map_paras(from, to, |_, p| {
            p.numbering = Some(NumRef { num_id, level: 0 })
        })
    }

    /// 一覧から外す。
    pub fn remove_list(&mut self, from: usize, to: usize) -> Result<(), EditError> {
        self.map_paras(from, to, |doc, p| {
            p.numbering = None;
            // スタイルに番号がある段落は `numId` 0 で打ち消す
            if doc.numbering_of(p).is_some() {
                p.numbering = Some(NumRef {
                    num_id: 0,
                    level: 0,
                });
            }
        })
    }

    /// 一覧の段落の入れ子の深さを `delta` だけ変える（0〜8 に収める。一覧でない段落は変えない）。
    pub fn shift_list_level(
        &mut self,
        from: usize,
        to: usize,
        delta: i32,
    ) -> Result<(), EditError> {
        let mut num = self.document().numbering.clone();
        let doc = self.document();
        for b in doc.body.get(from..=to).unwrap_or_default() {
            if let Block::Paragraph(p) = b
                && let Some(r) = doc.numbering_of(p)
            {
                let level = r.level.saturating_add_signed(delta).min(MAX_LEVEL);
                add_level(&mut num, r.num_id, level);
            }
        }
        self.map_paras(from, to, |doc, p| {
            if let Some(mut r) = doc.numbering_of(p) {
                r.level = r.level.saturating_add_signed(delta).min(MAX_LEVEL);
                p.numbering = Some(r);
            }
        })?;
        self.set_numbering(num);
        Ok(())
    }
}

#[cfg(test)]
mod level_tests {
    use super::*;

    #[test]
    fn shifting_into_an_undefined_level_keeps_the_mark() {
        let mut ed = Editor::new(Document::new_blank());
        ed.start_list(0, 0, false).unwrap();
        let mut num = ed.document().numbering.clone();
        num.abstracts[0].levels.truncate(1);
        ed.set_numbering(num);
        ed.shift_list_level(0, 0, 1).unwrap();
        assert_eq!(labels(ed.document())[0].as_deref(), Some("・"));
    }
}
