//! 数式の入力の決まり（AC-007）。GPUI に依存しない純関数。
//!
//! 参照を入れてよい位置の判定・参照の文字列の組み立て（シート名のクォート）・数式の中の参照の切り出し・
//! F4 の $ の切り替え・関数の候補・引数の位置・参照の色分け。位置はすべてバイト位置。

use std::ops::Range;

use crate::grid::col_name;

/// Excel の最大の列（XFD）と行。
const MAX_COL: usize = 16_384;
const MAX_ROW: usize = 1_048_576;

/// 参照の 1 端（0 始まり）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRef {
    pub row: usize,
    pub col: usize,
    pub col_abs: bool,
    pub row_abs: bool,
}

impl CellRef {
    pub fn rel(row: usize, col: usize) -> Self {
        Self {
            row,
            col,
            col_abs: false,
            row_abs: false,
        }
    }

    pub(crate) fn text(&self) -> String {
        let d = |abs: bool| if abs { "$" } else { "" };
        format!(
            "{}{}{}{}",
            d(self.col_abs),
            col_name(self.col),
            d(self.row_abs),
            self.row + 1
        )
    }
}

/// 数式の中の参照 1 つ。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ref {
    /// 数式の中のバイト範囲（シート名を含む）。
    pub span: Range<usize>,
    /// シート名（クォートを外したもの）。無ければ数式のあるシート。
    pub sheet: Option<String>,
    pub a: CellRef,
    pub b: Option<CellRef>,
}

impl Ref {
    /// 左上と右下（0 始まり、両端を含む）: (r0, c0, r1, c1)。
    pub fn bounds(&self) -> (usize, usize, usize, usize) {
        let b = self.b.unwrap_or(self.a);
        (
            self.a.row.min(b.row),
            self.a.col.min(b.col),
            self.a.row.max(b.row),
            self.a.col.max(b.col),
        )
    }
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '.'
}

/// `at` が文字列（"..."）の中か。
fn in_string(text: &str, at: usize) -> bool {
    text.get(..at)
        .is_some_and(|s| s.bytes().filter(|&b| b == b'"').count() % 2 == 1)
}

/// 数式の入力中に、`at` に参照を入れてよいか（`=`・演算子・`(`・`,` の直後。Excel の「参照モード」）。
pub fn ref_point(text: &str, at: usize) -> bool {
    if !text.starts_with('=') || at == 0 || at > text.len() || in_string(text, at) {
        return false;
    }
    let (Some(before), Some(after)) = (text.get(..at), text.get(at..)) else {
        return false;
    };
    let prev = before.trim_end_matches(' ').chars().last();
    let next = after.chars().next();
    matches!(
        prev,
        Some('=' | '+' | '-' | '*' | '/' | '^' | '&' | '<' | '>' | '(' | ',')
    ) && !next.is_some_and(|c| is_ident(c) || c == '$' || c == '\'' || c == '"')
}

/// シート名を参照の前置きにする（`Sheet2!`・`'My Sheet'!`）。
/// 英数字と `_`・`.` だけで、数字で始まらず、セルの参照にも見えない名前だけクォートしない。
pub fn sheet_prefix(name: &str) -> String {
    let plain = !name.is_empty()
        && name.chars().all(is_ident)
        && !name.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        && parse_cell(name, 0).is_none_or(|(_, end)| end != name.len())
        && !name.eq_ignore_ascii_case("R")
        && !name.eq_ignore_ascii_case("C");
    if plain {
        format!("{name}!")
    } else {
        format!("'{}'!", name.replace('\'', "''"))
    }
}

/// 参照の文字列。`a`・`b` は (行, 列)、同じなら 1 セル、違えば左上:右下に並べ直す。
pub fn ref_text(sheet: Option<&str>, a: (usize, usize), b: (usize, usize)) -> String {
    let (r0, r1) = (a.0.min(b.0), a.0.max(b.0));
    let (c0, c1) = (a.1.min(b.1), a.1.max(b.1));
    let pre = sheet.map(sheet_prefix).unwrap_or_default();
    let tl = CellRef::rel(r0, c0).text();
    if (r0, c0) == (r1, c1) {
        format!("{pre}{tl}")
    } else {
        format!("{pre}{tl}:{}", CellRef::rel(r1, c1).text())
    }
}

/// `at` から `$A$1` の形を読む。読めたら (参照, 終わりのバイト位置)。
fn parse_cell(text: &str, at: usize) -> Option<(CellRef, usize)> {
    let s = text.as_bytes();
    let mut i = at;
    let col_abs = s.get(i) == Some(&b'$');
    i += usize::from(col_abs);
    let c0 = i;
    while s.get(i).is_some_and(u8::is_ascii_alphabetic) && i - c0 < 3 {
        i += 1;
    }
    if i == c0 {
        return None;
    }
    let mut col = 0usize;
    for &b in &s[c0..i] {
        col = col * 26 + usize::from(b.to_ascii_uppercase() - b'A' + 1);
    }
    let row_abs = s.get(i) == Some(&b'$');
    i += usize::from(row_abs);
    let r0 = i;
    while s.get(i).is_some_and(u8::is_ascii_digit) && i - r0 < 7 {
        i += 1;
    }
    let row: usize = text.get(r0..i)?.parse().ok()?;
    if !(1..=MAX_ROW).contains(&row) || col > MAX_COL {
        return None;
    }
    Some((
        CellRef {
            row: row - 1,
            col: col - 1,
            col_abs,
            row_abs,
        },
        i,
    ))
}

/// `at` からシート名の前置き（`Name!`・`'My Sheet'!`）を読む。読めたら (名前, `!` の後ろ)。
fn parse_sheet(text: &str, at: usize) -> Option<(String, usize)> {
    let rest = text.get(at..)?;
    if let Some(q) = rest.strip_prefix('\'') {
        let mut name = String::new();
        let mut it = q.char_indices().peekable();
        while let Some((j, c)) = it.next() {
            if c != '\'' {
                name.push(c);
            } else if it.peek().is_some_and(|&(_, n)| n == '\'') {
                name.push('\'');
                it.next();
            } else {
                let end = at + 1 + j + 1;
                return (text.get(end..end + 1) == Some("!")).then_some((name, end + 1));
            }
        }
        return None;
    }
    let len: usize = rest
        .chars()
        .take_while(|&c| is_ident(c))
        .map(char::len_utf8)
        .sum();
    (len > 0 && text.get(at + len..at + len + 1) == Some("!"))
        .then(|| (rest[..len].to_string(), at + len + 1))
}

/// `at` から参照を 1 つ読む（後ろに識別子の文字や `(` が続くものは参照でない。`LOG10(` など）。
fn parse_ref(text: &str, at: usize) -> Option<Ref> {
    let (sheet, start) = match parse_sheet(text, at) {
        Some((n, e)) => (Some(n), e),
        None => (None, at),
    };
    let (a, mut end) = parse_cell(text, start)?;
    let mut b = None;
    if text.get(end..end + 1) == Some(":")
        && let Some((r, e)) = parse_cell(text, end + 1)
    {
        b = Some(r);
        end = e;
    }
    let next = text.get(end..).and_then(|s| s.chars().next());
    if next.is_some_and(|c| is_ident(c) || c == '(' || c == '!' || c == '$') {
        return None;
    }
    Some(Ref {
        span: at..end,
        sheet,
        a,
        b,
    })
}

/// 1つの参照だけの文字（`A1:C5`・`Sheet1!$A$1:$C$5`・先頭の `=` と前後の空白は無視）。読めなければ None。
pub fn whole_ref(text: &str) -> Option<Ref> {
    let t = text.trim();
    let t = t.strip_prefix('=').unwrap_or(t).trim();
    let r = parse_ref(t, 0)?;
    (r.span.end == t.len()).then_some(r)
}

/// 数式の中の参照を前から順に切り出す（文字列の中は見ない）。数式でなければ空。
pub fn refs(text: &str) -> Vec<Ref> {
    let mut out = Vec::new();
    if !text.starts_with('=') {
        return out;
    }
    let mut i = 1;
    let mut prev: Option<char> = Some('=');
    while let Some(c) = text.get(i..).and_then(|s| s.chars().next()) {
        if c == '"' {
            i = text[i + 1..]
                .find('"')
                .map_or(text.len(), |j| i + 1 + j + 1);
            prev = Some('"');
            continue;
        }
        let starts = !prev.is_some_and(|p| is_ident(p) || p == '$');
        if starts && let Some(r) = parse_ref(text, i) {
            i = r.span.end;
            prev = text[..i].chars().last();
            out.push(r);
            continue;
        }
        if starts && c == '\'' {
            // 読めなかったクォートは閉じるまで飛ばす（中の文字を参照と見ない）。
            i = text[i + 1..]
                .find('\'')
                .map_or(text.len(), |j| i + 1 + j + 1);
            prev = Some('\'');
            continue;
        }
        i += c.len_utf8();
        prev = Some(c);
    }
    out
}

/// カーソル（`at`）が乗っている参照（参照の直後も含む）。
pub fn ref_at(text: &str, at: usize) -> Option<Ref> {
    refs(text)
        .into_iter()
        .find(|r| r.span.start <= at && at <= r.span.end)
}

/// F4: A1 → $A$1 → A$1 → $A1 → A1（範囲なら両端とも、左の端の状態から決める）。
fn next_abs(c: CellRef) -> (bool, bool) {
    match (c.col_abs, c.row_abs) {
        (false, false) => (true, true),
        (true, true) => (false, true),
        (false, true) => (true, false),
        (true, false) => (false, false),
    }
}

/// F4 を当てた後の (数式, 置き換えたバイト範囲の新しい終わり)。カーソルが参照の上になければ None。
pub fn toggle_abs(text: &str, at: usize) -> Option<(String, Range<usize>)> {
    let r = ref_at(text, at)?;
    let (col_abs, row_abs) = next_abs(r.a);
    let set = |c: CellRef| CellRef {
        col_abs,
        row_abs,
        ..c
    };
    let sheet_end = r.span.start + text[r.span.clone()].rfind('!').map_or(0, |i| i + 1);
    let mut s = format!("{}{}", &text[r.span.start..sheet_end], set(r.a).text());
    if let Some(b) = r.b {
        s = format!("{s}:{}", set(b).text());
    }
    let new = r.span.start..r.span.start + s.len();
    let mut out = text.to_string();
    out.replace_range(r.span, &s);
    Some((out, new))
}

pub use ppew_sml::FunctionInfo as Func;

/// 候補と引数の説明に出せるか。引数がくり返しだけ（名前の無い「何個でも」。LAMBDA・FORECAST.ETS 系）は説明を組み立てられないので出さない。
fn shown(f: &Func) -> bool {
    f.args.is_empty() || f.args.iter().any(|a| !a.repeat)
}

pub fn func(name: &str) -> Option<&'static Func> {
    ppew_sml::function(name).filter(|f| shown(f))
}

/// カーソルの直前で打っている関数名と、前方一致する候補。打った名前のバイト範囲を返す。
/// 関数名を打ち始めてよい位置（参照を入れてよい位置と同じ）でだけ出す。
pub fn suggest(text: &str, at: usize) -> Option<(Range<usize>, Vec<&'static Func>)> {
    let before = text.get(..at)?;
    let len: usize = before
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.')
        .map(char::len_utf8)
        .sum();
    let start = at - len;
    let word = &before[start..];
    if !word.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    // 名前の前が参照を入れてよい位置で、後ろに識別子が続かないこと。
    let mut probe = text[..start].to_string();
    probe.push_str(&text[at..]);
    if !ref_point(&probe, start) {
        return None;
    }
    let list: Vec<_> = ppew_sml::functions()
        .iter()
        .filter(|f| shown(f))
        .filter(|f| f.name.len() >= word.len() && f.name[..word.len()].eq_ignore_ascii_case(word))
        .collect();
    (!list.is_empty()).then_some((start..at, list))
}

/// カーソルを囲む一番内側の関数と、何番目（0 始まり）の引数か。表に無い関数は外側を探す。
pub fn arg_at(text: &str, at: usize) -> Option<(&'static Func, usize)> {
    if !text.starts_with('=') {
        return None;
    }
    let before = text.get(..at)?;
    // (関数名, それまでの , の数)
    let mut stack: Vec<(Option<&'static Func>, usize)> = Vec::new();
    let mut quote: Option<char> = None;
    for (i, c) in before.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' => {
                let name_len: usize = before[..i]
                    .chars()
                    .rev()
                    .take_while(|&c| is_ident(c))
                    .map(char::len_utf8)
                    .sum();
                stack.push((func(&before[i - name_len..i]), 0));
            }
            ')' => {
                stack.pop();
            }
            ',' => {
                if let Some(top) = stack.last_mut() {
                    top.1 += 1;
                }
            }
            _ => {}
        }
    }
    if quote == Some('"') {
        return None;
    }
    stack.iter().rev().find_map(|&(f, n)| f.map(|f| (f, n)))
}

/// 引数の説明（`SUM(数値1, [数値2], ...)`）を太字の印つきの断片に分ける。省略できる引数は `[ ]` で囲む。
/// `index` が末尾のくり返しのまとまりを越えたら、まとまりの中の同じ位置を太字にする（SUMIFS は 2 個ずつ）。
pub fn hint_parts(f: &Func, index: usize) -> Vec<(String, bool)> {
    let group = f.args.iter().filter(|a| a.repeat).count();
    let base = f.args.len() - group;
    let bold = if group > 0 && index >= base {
        base + (index - base) % group
    } else {
        index
    };
    let mut out = vec![(format!("{}(", f.name), false)];
    for (i, a) in f.args.iter().enumerate() {
        if i > 0 {
            out.push((", ".into(), false));
        }
        let name = if a.optional {
            format!("[{}]", a.name)
        } else {
            a.name.to_string()
        };
        out.push((name, i == bold));
    }
    if group > 0 {
        out.push((", ...".into(), false));
    }
    out.push((")".into(), false));
    out
}

/// 参照の色（Excel と同じく、出てきた順に色を回す。同じ文字の参照は同じ色）。
pub const REF_COLORS: [u32; 7] = [
    0x3f7fd8, 0xd94452, 0x9566e0, 0x2e9140, 0xb86a12, 0xc04fb2, 0x1b8a83,
];

/// 参照ごとの色（`refs` と同じ順）。
pub fn ref_colors(text: &str, refs: &[Ref]) -> Vec<u32> {
    let mut seen: Vec<String> = Vec::new();
    refs.iter()
        .map(|r| {
            let key = text[r.span.clone()].replace('$', "").to_ascii_uppercase();
            let i = seen.iter().position(|s| *s == key).unwrap_or_else(|| {
                seen.push(key);
                seen.len() - 1
            });
            REF_COLORS[i % REF_COLORS.len()]
        })
        .collect()
}

/// 数式を描く断片（色つきの文字とカーソル）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    Text(String, Option<u32>),
    Caret,
}

/// 文字を色の区切りとカーソルで断片に分ける。`marks` は (バイト範囲, 色) を前から順に。
pub fn runs(text: &str, caret: Option<usize>, marks: &[(Range<usize>, u32)]) -> Vec<Run> {
    let mut cuts: Vec<(usize, Option<u32>)> = vec![(0, None)];
    for (r, c) in marks {
        cuts.push((r.start, Some(*c)));
        cuts.push((r.end, None));
    }
    cuts.push((text.len(), None));
    let mut out = Vec::new();
    for w in cuts.windows(2) {
        let ((a, color), (b, _)) = (w[0], w[1]);
        let Some(seg) = text.get(a..b) else {
            continue;
        };
        match caret {
            Some(k) if a <= k && k < b || (k == b && b == text.len() && a < b) => {
                let (x, y) = seg.split_at_checked(k - a).unwrap_or((seg, ""));
                if !x.is_empty() {
                    out.push(Run::Text(x.into(), color));
                }
                out.push(Run::Caret);
                if !y.is_empty() {
                    out.push(Run::Text(y.into(), color));
                }
            }
            _ if !seg.is_empty() => out.push(Run::Text(seg.into(), color)),
            _ => {}
        }
    }
    if caret.is_some() && !out.contains(&Run::Caret) {
        out.push(Run::Caret);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(text: &str) -> Vec<&str> {
        refs(text).iter().map(|r| &text[r.span.clone()]).collect()
    }

    #[test]
    fn formula_input_ref_point_after_operators_only() {
        for (t, at, ok) in [
            ("=", 1, true),
            ("=A1+", 4, true),
            ("=SUM(", 5, true),
            ("=SUM(A1,", 8, true),
            ("=SUM(A1, ", 9, true),
            ("=1*", 3, true),
            ("=A1<", 4, true),
            ("=A1&", 4, true),
            ("=A1", 3, false),
            ("=SUM(A1)", 8, false),
            ("=12", 3, false),
            ("A+", 2, false),    // 数式でない
            ("=\"a+", 4, false), // 文字列の中
            ("=A1", 1, false),   // 後ろに参照が続く
            ("=+A1", 1, true),
            ("=", 0, false),
            ("=", 5, false),
        ] {
            assert_eq!(ref_point(t, at), ok, "{t} @ {at}");
        }
    }

    #[test]
    fn formula_input_ref_text_and_sheet_quotes() {
        assert_eq!(ref_text(None, (0, 0), (0, 0)), "A1");
        assert_eq!(ref_text(None, (2, 1), (0, 0)), "A1:B3");
        assert_eq!(ref_text(None, (0, 27), (9, 26)), "AA1:AB10");
        assert_eq!(ref_text(Some("Sheet2"), (0, 0), (0, 0)), "Sheet2!A1");
        assert_eq!(
            ref_text(Some("My Sheet"), (0, 0), (1, 1)),
            "'My Sheet'!A1:B2"
        );
        assert_eq!(sheet_prefix("売上"), "売上!");
        assert_eq!(sheet_prefix("Bob's"), "'Bob''s'!");
        assert_eq!(sheet_prefix("2024"), "'2024'!");
        assert_eq!(sheet_prefix("A1"), "'A1'!");
        assert_eq!(sheet_prefix("R"), "'R'!");
        assert_eq!(sheet_prefix("a-b"), "'a-b'!");
        assert_eq!(sheet_prefix(""), "''!");
        assert_eq!(sheet_prefix("Data_1.x"), "Data_1.x!");
    }

    #[test]
    fn formula_input_refs_are_cut_out() {
        assert_eq!(spans("=A1+$B$2*c3"), ["A1", "$B$2", "c3"]);
        assert_eq!(spans("=SUM(A1:B3, Sheet2!C4)"), ["A1:B3", "Sheet2!C4"]);
        assert_eq!(
            spans("='My Sheet'!A1+'Bob''s'!B2"),
            ["'My Sheet'!A1", "'Bob''s'!B2"]
        );
        assert_eq!(spans("=\"A1\"&B2"), ["B2"]); // 文字列の中は見ない
        assert_eq!(spans("=LOG10(A1)"), ["A1"]); // 関数名
        assert_eq!(spans("=ABC+XFD1+XFE1+A0+A1048577"), ["XFD1"]);
        assert_eq!(spans("A1"), Vec::<&str>::new());
        assert_eq!(spans("=\"あ\"&売上!A1"), ["売上!A1"]);
        let r = &refs("=Sheet2!$B3:C$1")[0];
        assert_eq!(r.sheet.as_deref(), Some("Sheet2"));
        assert_eq!(
            r.a,
            CellRef {
                row: 2,
                col: 1,
                col_abs: true,
                row_abs: false
            }
        );
        assert_eq!(r.bounds(), (0, 1, 2, 2));
        assert_eq!(refs("='Bob''s'!A1")[0].sheet.as_deref(), Some("Bob's"));
        assert!(refs("='open").is_empty());
    }

    #[test]
    fn formula_input_f4_cycles_four_states() {
        let mut t = "=A1+1".to_string();
        let mut got = Vec::new();
        for _ in 0..4 {
            let (n, r) = toggle_abs(&t, 3).unwrap();
            got.push(n[r].to_string());
            t = n;
        }
        assert_eq!(got, ["$A$1", "A$1", "$A1", "A1"]);
        assert_eq!(t, "=A1+1");
        // 範囲は両端とも、シート名は残す
        let (n, r) = toggle_abs("=SUM('My Sheet'!A1:B2)", 10).unwrap();
        assert_eq!(n, "=SUM('My Sheet'!$A$1:$B$2)");
        assert_eq!(r, 5..25);
        // 参照の直後（打ち終わった直後）も対象。参照の外は None
        assert_eq!(toggle_abs("=B2", 3).unwrap().0, "=$B$2");
        assert!(toggle_abs("=B2+1", 5).is_none());
        // 前に全角の文字があってもバイト位置で合う
        assert_eq!(toggle_abs("=\"あ\"&A1", 9).unwrap().0, "=\"あ\"&$A$1");
    }

    #[test]
    fn formula_input_suggest_filters_by_prefix() {
        let names = |t: &str| {
            let (r, list) = suggest(t, t.len()).unwrap();
            (r, list.iter().map(|f| f.name).collect::<Vec<_>>())
        };
        assert_eq!(names("=sumi"), (1..5, vec!["SUMIF", "SUMIFS"]));
        let (r, su) = names("=su");
        assert_eq!(r, 1..3);
        assert_eq!(
            su,
            [
                "SUBSTITUTE",
                "SUBTOTAL",
                "SUM",
                "SUMIF",
                "SUMIFS",
                "SUMPRODUCT",
                "SUMSQ",
                "SUMX2MY2",
                "SUMX2PY2",
                "SUMXMY2"
            ]
        );
        let (r, cou) = names("=A1+cou");
        assert_eq!(r, 4..7);
        assert_eq!(
            &cou[..5],
            ["COUNT", "COUNTA", "COUNTBLANK", "COUNTIF", "COUNTIFS"]
        );
        assert!(cou.iter().all(|n| n.starts_with("COU")));
        // 名前の無い「何個でも」の関数は出さない（数だけの関数は出す）
        assert!(suggest("=lambda", 7).is_none());
        assert_eq!(names("=forecast").1, ["FORECAST", "FORECAST.LINEAR"]);
        assert!(func("LAMBDA").is_none() && func("forecast.ets").is_none());
        assert_eq!(names("=sumx2").1, ["SUMX2MY2", "SUMX2PY2"]);
        assert!(suggest("=zz", 3).is_none()); // 一致なし
        assert!(suggest("su", 2).is_none()); // 数式でない
        assert!(suggest("=A1", 3).is_none()); // 参照
        assert!(suggest("=1su", 4).is_none()); // 数字の続き
        assert!(suggest("=\"su", 4).is_none()); // 文字列の中
        assert!(suggest("=sum(", 5).is_none());
        assert!(suggest("=", 1).is_none());
    }

    #[test]
    fn formula_input_arg_position() {
        let at = |t: &str| arg_at(t, t.len()).map(|(f, i)| (f.name, i));
        assert_eq!(at("=SUM("), Some(("SUM", 0)));
        assert_eq!(at("=SUM(A1,"), Some(("SUM", 1)));
        assert_eq!(at("=IF(A1>0, SUM(B1, B2), "), Some(("IF", 2)));
        assert_eq!(at("=IF(A1>0, SUM(B1, "), Some(("SUM", 1)));
        assert_eq!(at("=SUM((A1,"), Some(("SUM", 0))); // かっこだけの組は外側を見る
        assert_eq!(at("=SUM(\"a,b\","), Some(("SUM", 1))); // 文字列の中の , は数えない
        assert_eq!(at("=SUM(A1)"), None);
        assert_eq!(at("=FOO("), None);
        assert_eq!(at("SUM("), None);
        assert_eq!(at("=SUM(\"a"), None);
    }

    #[test]
    fn formula_input_hint_bolds_current_arg() {
        let text = |name: &str| -> String {
            hint_parts(func(name).unwrap(), 0)
                .into_iter()
                .map(|x| x.0)
                .collect()
        };
        let bold = |name: &str, i: usize| -> Vec<String> {
            hint_parts(func(name).unwrap(), i)
                .into_iter()
                .filter(|x| x.1)
                .map(|x| x.0)
                .collect()
        };
        assert_eq!(text("sum"), "SUM(数値1, [数値2], ...)");
        assert_eq!(bold("SUM", 0), ["数値1"]);
        assert_eq!(bold("SUM", 1), ["[数値2]"]);
        assert_eq!(bold("SUM", 5), ["[数値2]"]); // くり返しは最後の引数
        assert_eq!(text("IF"), "IF(論理式, 値が真の場合, [値が偽の場合])");
        assert_eq!(bold("IF", 2), ["[値が偽の場合]"]);
        assert!(bold("IF", 3).is_empty()); // 引数が多すぎる
        assert_eq!(
            text("SUMIFS"),
            "SUMIFS(合計対象範囲, 条件範囲1, 条件1, [条件範囲2], [条件2], ...)"
        );
        // くり返しは 2 個ずつ: 4・5 番目（0 始まりの 3・4）の後は 条件範囲2・条件2 に戻る
        assert_eq!(bold("SUMIFS", 2), ["条件1"]);
        assert_eq!(bold("SUMIFS", 3), ["[条件範囲2]"]);
        assert_eq!(bold("SUMIFS", 4), ["[条件2]"]);
        assert_eq!(bold("SUMIFS", 5), ["[条件範囲2]"]);
        assert_eq!(bold("SUMIFS", 6), ["[条件2]"]);
        assert_eq!(text("VLOOKUP"), "VLOOKUP(検索値, 範囲, 列番号, [検索方法])");
        assert_eq!(bold("VLOOKUP", 2), ["列番号"]);
        assert!(bold("VLOOKUP", 9).is_empty()); // 引数が多すぎる
        assert_eq!(text("TODAY"), "TODAY()");
        assert!(bold("TODAY", 0).is_empty());
    }

    #[test]
    fn formula_input_colors_and_runs() {
        let t = "=A1+B2+$A$1";
        let rs = refs(t);
        assert_eq!(
            ref_colors(t, &rs),
            [REF_COLORS[0], REF_COLORS[1], REF_COLORS[0]]
        );
        let marks = [(1..3, 7), (4..6, 8)];
        assert_eq!(
            runs("=A1+B2", Some(2), &marks),
            [
                Run::Text("=".into(), None),
                Run::Text("A".into(), Some(7)),
                Run::Caret,
                Run::Text("1".into(), Some(7)),
                Run::Text("+".into(), None),
                Run::Text("B2".into(), Some(8)),
            ]
        );
        assert_eq!(
            runs("=A1", Some(3), &[(1..3, 7)]),
            [
                Run::Text("=".into(), None),
                Run::Text("A1".into(), Some(7)),
                Run::Caret
            ]
        );
        assert_eq!(runs("", Some(0), &[]), [Run::Caret]);
        assert_eq!(runs("ab", None, &[]), [Run::Text("ab".into(), None)]);
        assert_eq!(
            runs("ab", Some(0), &[]),
            [Run::Caret, Run::Text("ab".into(), None)]
        );
    }
}
