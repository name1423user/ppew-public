//! 「なんでも打てる検索」（UX-04）: ⌘K の欄に打った計算・行き先・大きさ・色・最近のファイル名を候補にする。
//! 打った物をプログラムとして動かすことはしない（計算は四則と括弧だけの自前の解析）。

use std::path::PathBuf;

use crate::command_palette::{Entry, norm};

/// 打った文字から作る候補の中身。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    /// 計算の結果（`f64` のビット。`number` で文字にする）。Enter でコピーする。
    Calc(u64),
    /// N 枚目・N ページへ（0 始まり）。
    Nth(usize),
    /// セルへ（シート, 行, 列。0 始まり）。
    Cell(usize, usize, usize),
    /// 文字の大きさ（1/100 ポイント）。
    Size(u32),
    /// 文字・注釈の色（`0xRRGGBB`）。
    Color(u32),
    /// 最近開いたファイルの番号。
    Recent(usize),
    /// 打った語を本文の検索に回す（当たりを先に数えられないアプリ用）。
    Find,
}

impl Quick {
    /// 選んでいる間、画面で試した姿を出せる（表示の位置だけで、文書は変えない）。
    pub fn previews(self) -> bool {
        matches!(self, Quick::Nth(_) | Quick::Cell(..))
    }
}

pub fn entry<C>(command: C, name: String) -> Entry<C> {
    Entry {
        command,
        name,
        keywords: "",
        shortcut: "",
    }
}

const COLORS: [(&str, u32); 13] = [
    ("黒", 0x000000),
    ("白", 0xffffff),
    ("灰", 0x7f7f7f),
    ("赤", 0xff0000),
    ("朱", 0xeb6101),
    ("桃", 0xf09199),
    ("橙", 0xed7d31),
    ("黄", 0xffc000),
    ("緑", 0x00b050),
    ("青", 0x0070c0),
    ("紺", 0x1f3864),
    ("紫", 0x7030a0),
    ("茶", 0x843c0c),
];

/// 「朱」「朱色」「色 赤」→ 色の名前と `0xRRGGBB`。
pub fn color(query: &str) -> Option<(&'static str, u32)> {
    let q = norm(query);
    let q = q.trim();
    let q = ["文字色", "色"]
        .iter()
        .find_map(|p| q.strip_prefix(p))
        .unwrap_or(q)
        .trim();
    let q = q.strip_suffix('色').unwrap_or(q);
    COLORS.iter().find(|(n, _)| *n == q).copied()
}

/// 「文字 48」「サイズ10.5」「48pt」→ 1/100 ポイント。
pub fn size(query: &str) -> Option<u32> {
    let q = norm(query);
    let q = q.trim();
    let named = [
        "文字の大きさ",
        "文字サイズ",
        "フォントサイズ",
        "文字",
        "サイズ",
        "大きさ",
    ]
    .iter()
    .find_map(|p| q.strip_prefix(p));
    let n = match named {
        Some(rest) => rest.trim().trim_end_matches("pt"),
        None => q.strip_suffix("pt")?,
    };
    let n: f64 = n.trim().parse().ok()?;
    (1.0..=400.0)
        .contains(&n)
        .then(|| (n * 100.0).round() as u32)
}

/// 「6枚目」「3ページ」→ 0 始まりの番号。`units` は後ろに付く語、`count` は総数。
pub fn nth(query: &str, units: &[&str], count: usize) -> Option<usize> {
    let q = norm(query);
    let q = q.trim();
    let n = units.iter().find_map(|u| q.strip_suffix(u))?;
    let n: usize = n.trim().parse().ok()?;
    (1..=count).contains(&n).then(|| n - 1)
}

/// `B12` → (行, 列)。0 始まり。
pub fn cell(query: &str) -> Option<(usize, usize)> {
    let q = norm(query);
    let q = q.trim();
    let split = q.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = q.split_at(split);
    if !(1..=3).contains(&letters.len()) || !letters.chars().all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    if !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let col = letters
        .bytes()
        .fold(0usize, |n, b| n * 26 + usize::from(b - b'a') + 1);
    let row: usize = digits.parse().ok()?;
    Some((row.checked_sub(1)?, col - 1))
}

/// 四則と括弧の式の値。演算子の無いただの数・読めない式・0 で割る式は `None`。
pub fn calc(query: &str) -> Option<f64> {
    let q = norm(query);
    // shortcut: 長さで再帰の深さを抑える。長い式が要るなら繰り返しの解析にする。
    if q.len() > 200 {
        return None;
    }
    let s: Vec<char> = q
        .trim()
        .trim_end_matches('=')
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ',')
        .map(|c| match c {
            '×' => '*',
            '÷' => '/',
            '−' | 'ー' => '-',
            c => c,
        })
        .collect();
    // 先頭の符号を除いて演算子が要る。
    if !s.iter().skip(1).any(|c| "+-*/".contains(*c)) {
        return None;
    }
    let mut p = Parser { s: &s, i: 0 };
    let v = p.sum()?;
    (p.i == s.len() && v.is_finite()).then_some(v)
}

struct Parser<'a> {
    s: &'a [char],
    i: usize,
}

impl Parser<'_> {
    fn eat(&mut self, c: char) -> bool {
        let hit = self.s.get(self.i) == Some(&c);
        self.i += usize::from(hit);
        hit
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        loop {
            if self.eat('+') {
                v += self.product()?;
            } else if self.eat('-') {
                v -= self.product()?;
            } else {
                return Some(v);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.atom()?;
        loop {
            if self.eat('*') {
                v *= self.atom()?;
            } else if self.eat('/') {
                v /= self.atom()?;
                if !v.is_finite() {
                    return None;
                }
            } else {
                return Some(v);
            }
        }
    }

    fn atom(&mut self) -> Option<f64> {
        if self.eat('-') {
            return Some(-self.atom()?);
        }
        if self.eat('(') {
            let v = self.sum()?;
            return self.eat(')').then_some(v);
        }
        let start = self.i;
        while self
            .s
            .get(self.i)
            .is_some_and(|c| c.is_ascii_digit() || *c == '.')
        {
            self.i += 1;
        }
        self.s[start..self.i]
            .iter()
            .collect::<String>()
            .parse()
            .ok()
    }
}

/// 計算の結果の表示（有効 12 桁。0.1+0.2 は 0.3）。
pub fn number(bits: u64) -> String {
    let v = f64::from_bits(bits);
    let v: f64 = format!("{v:.11e}").parse().unwrap_or(v);
    // -0 は 0
    format!("{}", v + 0.0)
}

/// 計算の候補（どのアプリでも同じ）。
pub fn calc_entry<C>(query: &str, wrap: impl Fn(Quick) -> C) -> Option<Entry<C>> {
    let bits = calc(query)?.to_bits();
    Some(entry(
        wrap(Quick::Calc(bits)),
        format!("{} = {}（Enter でコピー）", query.trim(), number(bits)),
    ))
}

/// 最近開いたファイルのうち、名前に打った語を含むもの（5件まで）。フォルダは調べない。
pub fn recent_entries<C>(
    query: &str,
    recent: &[PathBuf],
    wrap: impl Fn(Quick) -> C,
) -> Vec<Entry<C>> {
    let q = norm(query);
    let q = q.trim();
    if q.is_empty() {
        return Vec::new();
    }
    recent
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let name = p.file_name()?.to_string_lossy();
            norm(&name).contains(q).then(|| {
                entry(
                    wrap(Quick::Recent(i)),
                    format!("最近のファイルを開く: {name}"),
                )
            })
        })
        .take(5)
        .collect()
}

/// 本文の当たりを見せる短い文（改行は空白、30字まで）。
pub fn excerpt(text: &str) -> String {
    let mut s: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(30)
        .collect();
    if text.chars().nth(30).is_some() {
        s.push('…');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_calc_is_four_operations_only() {
        let n = |q| calc(q).map(|v| number(v.to_bits()));
        assert_eq!(n("420-372.9").as_deref(), Some("47.1"));
        assert_eq!(n("１＋２×３").as_deref(), Some("7"));
        assert_eq!(n("(1,000+1)÷7=").as_deref(), Some("143"));
        assert_eq!(n("-(2-5)*2").as_deref(), Some("6"));
        assert_eq!(n("0.1+0.2").as_deref(), Some("0.3"));
        for bad in [
            "5", "-5", "1/0", "1+", "(1+2", "1+2)", "a+1", "=sum(1)", "1..2+1", "",
        ] {
            assert_eq!(calc(bad), None, "{bad}");
        }
        assert_eq!(calc(&"(".repeat(10_000)), None);
    }

    #[test]
    fn quick_reads_places_sizes_and_colors() {
        assert_eq!(nth("６枚目", &["枚目", "枚"], 8), Some(5));
        assert_eq!(nth("9枚目", &["枚目"], 8), None);
        assert_eq!(nth("0ページ", &["ページ"], 8), None);
        assert_eq!(nth("6", &["枚目"], 8), None);
        assert_eq!(cell("B12"), Some((11, 1)));
        assert_eq!(cell("aa1"), Some((0, 26)));
        for bad in ["B0", "B", "12", "ABCD1", "B1x", "朱1"] {
            assert_eq!(cell(bad), None, "{bad}");
        }
        assert_eq!(size("文字 48"), Some(4800));
        assert_eq!(size("サイズ10.5"), Some(1050));
        assert_eq!(size("24pt"), Some(2400));
        assert_eq!(size("48"), None);
        assert_eq!(size("文字 0"), None);
        assert_eq!(size("文字 401"), None);
        assert_eq!(color("朱").map(|c| c.0), Some("朱"));
        assert_eq!(color("朱色").map(|c| c.0), Some("朱"));
        assert_eq!(color("文字色 赤").map(|c| c.1), Some(0xff0000));
        assert_eq!(color("太字"), None);
    }

    #[test]
    fn quick_recent_matches_names_only() {
        let r = [
            PathBuf::from("/x/予算/a.xlsx"),
            PathBuf::from("/x/予算.xlsx"),
        ];
        let hit = recent_entries("予算", &r, |q| q);
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].command, Quick::Recent(1));
        assert!(recent_entries("", &r, |q| q).is_empty());
    }
}
