//! 「なんでも打てる検索」（UX-04）: ⌘K の欄に打った計算・行き先・大きさ・色・最近のファイル名を候補にする。
//! 打った物をプログラムとして動かすことはしない（計算は四則と括弧だけの自前の解析）。

use std::path::PathBuf;

use crate::command_palette::{Entry, norm};

/// 打った文字から作る候補の中身。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    /// 計算の結果（`number` で文字にする）。Enter でコピーする。
    Calc(Ratio),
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

/// 誤差の出ない分数（分子, 分母）。分母は正で、約分済み。
/// shortcut: i128 に収まらない計算は候補を出さない。約 1.7×10³⁸ を超える数が要るなら多倍長にする。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ratio(i128, i128);

impl Ratio {
    fn new(n: i128, d: i128) -> Option<Self> {
        let (mut a, mut b) = (n.unsigned_abs(), d.unsigned_abs());
        while b != 0 {
            (a, b) = (b, a % b);
        }
        // d == 0（0 で割る）はここで落ちる。
        let g = i128::try_from(a).ok()?;
        let sign = if d < 0 { -1 } else { 1 };
        (d != 0).then_some(())?;
        Some(Self((n / g).checked_mul(sign)?, (d / g).checked_mul(sign)?))
    }

    fn add(self, o: Self) -> Option<Self> {
        let n = self
            .0
            .checked_mul(o.1)?
            .checked_add(o.0.checked_mul(self.1)?)?;
        Self::new(n, self.1.checked_mul(o.1)?)
    }

    fn neg(self) -> Option<Self> {
        Some(Self(self.0.checked_neg()?, self.1))
    }

    fn mul(self, o: Self) -> Option<Self> {
        Self::new(self.0.checked_mul(o.0)?, self.1.checked_mul(o.1)?)
    }

    fn div(self, o: Self) -> Option<Self> {
        Self::new(self.0.checked_mul(o.1)?, self.1.checked_mul(o.0)?)
    }
}

/// 四則と括弧の式の値。演算子の無いただの数・読めない式・0 で割る式・大きすぎる値は `None`。
pub fn calc(query: &str) -> Option<Ratio> {
    let q = norm(query);
    // shortcut: 長さで再帰の深さを抑える。長い式が要るなら繰り返しの解析にする。
    if q.len() > 200 {
        return None;
    }
    let s: Vec<char> = q
        .trim()
        .trim_end_matches('=')
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ',' && *c != '、')
        .map(|c| match c {
            '×' => '*',
            '÷' | '・' => '/',
            '−' | 'ー' => '-',
            '。' => '.',
            c => c,
        })
        .collect();
    // 先頭の符号を除いて演算子が要る。
    if !s.iter().skip(1).any(|c| "+-*/".contains(*c)) {
        return None;
    }
    let mut p = Parser { s: &s, i: 0 };
    let v = p.sum()?;
    (p.i == s.len()).then_some(v)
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

    fn sum(&mut self) -> Option<Ratio> {
        let mut v = self.product()?;
        loop {
            if self.eat('+') {
                v = v.add(self.product()?)?;
            } else if self.eat('-') {
                v = v.add(self.product()?.neg()?)?;
            } else {
                return Some(v);
            }
        }
    }

    fn product(&mut self) -> Option<Ratio> {
        let mut v = self.atom()?;
        loop {
            if self.eat('*') {
                v = v.mul(self.atom()?)?;
            } else if self.eat('/') {
                v = v.div(self.atom()?)?;
            } else {
                return Some(v);
            }
        }
    }

    fn atom(&mut self) -> Option<Ratio> {
        if self.eat('-') {
            return self.atom()?.neg();
        }
        if self.eat('(') {
            let v = self.sum()?;
            return self.eat(')').then_some(v);
        }
        let (mut n, mut d, mut digits, mut dot) = (0i128, 1i128, false, false);
        while let Some(&c) = self.s.get(self.i) {
            if let Some(x) = c.to_digit(10) {
                n = n.checked_mul(10)?.checked_add(x.into())?;
                if dot {
                    d = d.checked_mul(10)?;
                }
                digits = true;
            } else if c == '.' && !dot {
                dot = true;
            } else {
                break;
            }
            self.i += 1;
        }
        digits.then(|| Ratio::new(n, d))?
    }
}

/// コピーする形（区切りなし。貼った先で数として読める）。割り切れない値は小数 10 桁ほどで四捨五入する。
pub fn number(v: Ratio) -> String {
    let (n, d) = (v.0.unsigned_abs(), v.1.unsigned_abs());
    let (mut int, mut rem) = (n / d, n % d);
    let mut frac: Vec<u8> = Vec::new();
    // 0.000…の小さい値は、数字が出るまで 30 桁まで伸ばす。
    while rem != 0
        && frac.len() < 30
        && (frac.len() < 10 || (int == 0 && frac.iter().all(|&x| x == 0)))
    {
        // shortcut: 分母が u128::MAX / 10 を超えると打ち切る。
        let Some(r) = rem.checked_mul(10) else { break };
        frac.push((r / d) as u8);
        rem = r % d;
    }
    if rem >= d - rem {
        let mut up = true;
        for x in frac.iter_mut().rev() {
            up = *x == 9;
            *x = if up { 0 } else { *x + 1 };
            if !up {
                break;
            }
        }
        int += u128::from(up);
    }
    while frac.last() == Some(&0) {
        frac.pop();
    }
    let sign = if v.0 < 0 && (int != 0 || !frac.is_empty()) {
        "-"
    } else {
        ""
    };
    let mut s = format!("{sign}{int}");
    if !frac.is_empty() {
        s.push('.');
        s.extend(frac.iter().map(|&x| char::from(b'0' + x)));
    }
    s
}

/// 画面に出す形（整数部を3桁ごとに区切る）。
pub fn grouped(v: Ratio) -> String {
    let s = number(v);
    let (sign, rest) = s.split_at(usize::from(s.starts_with('-')));
    let (int, frac) = rest.split_at(rest.find('.').unwrap_or(rest.len()));
    let mut out = String::from(sign);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out + frac
}

/// 計算の候補（どのアプリでも同じ）。
pub fn calc_entry<C>(query: &str, wrap: impl Fn(Quick) -> C) -> Option<Entry<C>> {
    let v = calc(query)?;
    Some(entry(
        wrap(Quick::Calc(v)),
        format!(
            "{} = {}（Enter でコピー）",
            query.trim().trim_end_matches(['=', '＝']),
            grouped(v)
        ),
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
        let n = |q| calc(q).map(number);
        for (q, want) in [
            ("420-372.9", "47.1"),
            ("１＋２×３", "7"),
            ("(1,000+1)÷7=", "143"),
            ("-(2-5)*2", "6"),
            ("0.1+0.2", "0.3"),
            ("１２。５・５、０００＋０", "0.0025"),
            ("1234567890123+1", "1234567890124"),
            ("99999999999999999999-1", "99999999999999999998"),
            ("123456789012.3-123456789012", "0.3"),
            ("1/3*3", "1"),
            ("2/3", "0.6666666667"),
            ("-1/3", "-0.3333333333"),
            ("0.99999999999+0", "1"),
            ("1/1000000000000", "0.000000000001"),
            (".5+5.", "5.5"),
        ] {
            assert_eq!(n(q).as_deref(), Some(want), "{q}");
        }
        let huge = format!("{0}*{0}", "9".repeat(30));
        for bad in [
            "5",
            "-5",
            "1/0",
            "1+",
            "(1+2",
            "1+2)",
            "a+1",
            "=sum(1)",
            "1..2+1",
            ".+1",
            "",
            huge.as_str(),
        ] {
            assert_eq!(calc(bad), None, "{bad}");
        }
        assert_eq!(calc(&"(".repeat(10_000)), None);
        assert_eq!(
            calc("0-1234567.5").map(grouped).as_deref(),
            Some("-1,234,567.5")
        );
        assert_eq!(calc("100+23").map(grouped).as_deref(), Some("123"));
        assert_eq!(
            calc_entry("1000*1000=", |q| q).map(|e| e.name).as_deref(),
            Some("1000*1000 = 1,000,000（Enter でコピー）")
        );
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
