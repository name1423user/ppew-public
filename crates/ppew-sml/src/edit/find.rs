//! 検索と置換（PLAN sheets M3-T06、AC-016）。
//!
//! 照合は Excel と同じワイルドカード（`*` は0文字以上、`?` は1文字、`~*`・`~?`・`~~` はその文字）。
//! 正規表現の crate は足さず、状態の集合で進める照合（O(文字数 × 検索語の長さ)）を自前で書いた。
//! 置換は入力の文字（数式なら数式の中）を書き換えた操作（`Edit`）を作るだけで、当てるのは `apply`
//! （入力と同じ経路なので数式の上限 `check_formula`・再計算1回・元に戻すがそのまま効く）。

use super::{Edit, Pos};
use crate::{SmlLimits, Workbook, check_formula, in_grid};
use ironcalc::base::types::Cell;

/// 検索語・置換後の文字の長さの上限（文字数。Excel と同じ）。
pub const FIND_MAX_CHARS: usize = 255;
/// 全件の一覧・すべて置換で扱うセルの数の上限。一覧はここで切り（`truncated`）、すべて置換は断る。
pub const FIND_MAX_CELLS: usize = 100_000;

const TOO_LONG: &str = "検索する文字は 255 文字までです";
const WITH_TOO_LONG: &str = "置換後の文字は 255 文字までです";
const CELL_TOO_LONG: &str =
    "置換すると入力が長すぎる（8,192 文字まで）か、括弧の入れ子が深すぎるため、置換できません";
const TOO_MANY: &str = "置換するセルが多すぎます（10 万個まで）。範囲を絞ってください";

/// 何を対象に照合するか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LookIn {
    /// 入力の文字（数式なら `=SUM(A1)`。数式バーに出る文字）。Excel の既定。
    #[default]
    Formulas,
    /// 表示の文字（数式は計算結果、数値は書式を当てた文字）。
    Values,
}

/// 検索の条件（既定は Excel と同じ: 区別しない・部分一致・数式・シート・行順）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FindOptions {
    /// 大文字と小文字を区別する。
    pub match_case: bool,
    /// セル全体が一致するものだけ。
    pub whole_cell: bool,
    pub look_in: LookIn,
    /// ブック全体（シートの順）。`false` なら今のシートだけ。
    pub whole_book: bool,
    /// 列順（列ごとに上から下）。`false` なら行順（行ごとに左から右）。
    pub by_columns: bool,
}

/// 全件の一覧。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FindAll {
    /// 当たったセル（シート, 行, 列）。シートの順、その中は条件の順（行順か列順）。
    pub cells: Vec<(u32, i32, i32)>,
    /// `FIND_MAX_CELLS` を超えたので先頭だけを返した。
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tok {
    Ch(char),
    One,
    Any,
}

/// 照合の用意をした検索語。
struct Pattern {
    toks: Vec<Tok>,
    case: bool,
    whole: bool,
}

fn fold(c: char, case: bool) -> char {
    if case {
        c
    } else {
        // 1文字を1文字に写す（位置を元の文字と揃えるため）
        c.to_lowercase().next().unwrap_or(c)
    }
}

impl Pattern {
    fn new(query: &str, opts: &FindOptions) -> Result<Option<Pattern>, String> {
        if query.chars().count() > FIND_MAX_CHARS {
            return Err(TOO_LONG.to_string());
        }
        if query.is_empty() {
            return Ok(None);
        }
        let case = opts.match_case;
        let mut toks = Vec::new();
        let mut it = query.chars().peekable();
        while let Some(c) = it.next() {
            toks.push(match c {
                // `~` の後ろが `*`・`?`・`~` ならその文字。それ以外（末尾を含む）は `~` そのもの。
                '~' => match it.peek() {
                    Some(&d @ ('*' | '?' | '~')) => {
                        it.next();
                        Tok::Ch(d)
                    }
                    _ => Tok::Ch('~'),
                },
                '*' => Tok::Any,
                '?' => Tok::One,
                c => Tok::Ch(fold(c, case)),
            });
        }
        Ok(Some(Pattern {
            toks,
            case,
            whole: opts.whole_cell,
        }))
    }

    /// 状態 `i`（`toks[..i]` まで済み）の集合に、`*` を0文字で飛ばした状態を足す。
    fn close(&self, set: &mut [bool]) {
        for i in 0..self.toks.len() {
            if set[i] && self.toks[i] == Tok::Any {
                set[i + 1] = true;
            }
        }
    }

    fn step(&self, set: &[bool], c: char, next: &mut [bool]) {
        next.iter_mut().for_each(|x| *x = false);
        for (i, t) in self.toks.iter().enumerate() {
            if !set[i] {
                continue;
            }
            match t {
                Tok::Ch(x) if *x == c => next[i + 1] = true,
                Tok::One => next[i + 1] = true,
                Tok::Any => next[i] = true,
                Tok::Ch(_) => {}
            }
        }
        self.close(next);
    }

    /// `text[start..]` で始まる一致の、一番長い終わり（無ければ `None`）。
    fn longest_from(&self, text: &[char], start: usize) -> Option<usize> {
        let m = self.toks.len();
        let mut set = vec![false; m + 1];
        let mut next = vec![false; m + 1];
        set[0] = true;
        self.close(&mut set);
        let mut best = set[m].then_some(start);
        for (j, &c) in text.iter().enumerate().skip(start) {
            self.step(&set, c, &mut next);
            std::mem::swap(&mut set, &mut next);
            if !set.iter().any(|x| *x) {
                break;
            }
            if set[m] {
                best = Some(j + 1);
            }
        }
        best
    }

    /// どこかに一致があるか（部分一致。O(n·m)）。
    fn contains(&self, text: &[char]) -> bool {
        let m = self.toks.len();
        let mut set = vec![false; m + 1];
        let mut next = vec![false; m + 1];
        set[0] = true;
        self.close(&mut set);
        if set[m] {
            return true;
        }
        for &c in text {
            self.step(&set, c, &mut next);
            std::mem::swap(&mut set, &mut next);
            set[0] = true;
            self.close(&mut set);
            if set[m] {
                return true;
            }
        }
        false
    }

    fn chars(&self, s: &str) -> Vec<char> {
        s.chars().map(|c| fold(c, self.case)).collect()
    }

    fn is_match(&self, s: &str) -> bool {
        let t = self.chars(s);
        if self.whole {
            self.longest_from(&t, 0) == Some(t.len())
        } else {
            self.contains(&t)
        }
    }

    /// 一致する所を左から重ならずに（それぞれ一番長く）返す。空の一致は数えない。
    // shortcut: 一致の無い開始位置ごとに先まで読むので、最悪 O(n²·m)。長い文字のセルで遅ければ
    // 後ろ向きの照合で開始位置を一度に求める。
    fn spans(&self, t: &[char]) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        if !self.contains(t) {
            return out;
        }
        let first = match self.toks.first() {
            Some(Tok::Ch(x)) => Some(*x),
            _ => None,
        };
        let mut i = 0;
        while i < t.len() {
            if first.is_some_and(|x| t[i] != x) {
                i += 1;
                continue;
            }
            match self.longest_from(t, i) {
                // mutants: equivalent — i < t.len() で一致があれば e > i（空の一致は `*` だけの検索語で、それは末尾まで伸びる）。`true`・`>=` にしても同じ
                Some(e) if e > i => {
                    out.push((i, e));
                    i = e;
                }
                _ => i += 1,
            }
        }
        out
    }
}

impl Workbook {
    /// 照合する文字（`None` は対象外のセル）。数式を対象にするときは、こぼれた配列のセル（自分の
    /// 入力が無い）を外し、`'` を付けた文字のセルは `'` を除いて照合する（Excel と同じ）。
    fn find_text(&self, (sheet, row, col): Pos, cell: &Cell, look_in: LookIn) -> Option<String> {
        let t = match look_in {
            LookIn::Values => self.cell_text(sheet, row, col),
            LookIn::Formulas => {
                if matches!(cell, Cell::SpillCell { .. }) {
                    return None;
                }
                let input = self.cell_input(sheet, row, col);
                match self.quote_prefixed(sheet, row, col) {
                    true => input.strip_prefix('\'').unwrap_or(&input).to_string(),
                    false => input,
                }
            }
        };
        (!t.is_empty()).then_some(t)
    }

    fn quote_prefixed(&self, sheet: u32, row: i32, col: i32) -> bool {
        self.model
            .get_style_for_cell(sheet, row, col)
            .is_ok_and(|s| s.quote_prefix)
    }

    /// 対象のシートのセルのうち、条件に当たるものを `f` に渡す（順は決まらない）。
    fn scan(&self, p: &Pattern, opts: &FindOptions, sheet: u32, mut f: impl FnMut(Pos)) {
        let all: Vec<u32> = match opts.whole_book {
            true => {
                // 非表示のシートは探さない（Excel と同じ）。全部が非表示の壊れたファイルは画面が
                // 全部見せるので全部探す（D-082）
                let n = self.model.workbook.worksheets.len() as u32;
                let shown: Vec<u32> = (0..n)
                    .filter(|&s| self.sheet_visibility(s) == Some(crate::SheetVisibility::Visible))
                    .collect();
                if shown.is_empty() {
                    (0..n).collect()
                } else {
                    shown
                }
            }
            false => vec![sheet],
        };
        for s in all {
            let Ok(ws) = self.model.workbook.worksheet(s) else {
                continue;
            };
            // 隠れた行・列のセルも対象（Excel と同じ）
            for (row, col, cell) in ws.sheet_data.cells() {
                let pos = (s, row, col);
                if self
                    .find_text(pos, &cell, opts.look_in)
                    .is_some_and(|t| p.is_match(&t))
                {
                    f(pos);
                }
            }
        }
    }

    fn check_sheet(&self, sheet: u32) -> Result<(), String> {
        self.model
            .workbook
            .worksheet(sheet)
            .map(|_| ())
            .map_err(|_| "シートがありません".to_string())
    }

    /// 当たったセルの全件（シートの順、その中は行順か列順）。`opts.whole_book` が `false` なら
    /// `sheet` だけ。検索語が空なら空の一覧。`FIND_MAX_CELLS` を超えたら先頭だけ（`truncated`）。
    pub fn find_all(&self, query: &str, opts: &FindOptions, sheet: u32) -> Result<FindAll, String> {
        self.find_all_limited(query, opts, sheet, FIND_MAX_CELLS)
    }

    pub(crate) fn find_all_limited(
        &self,
        query: &str,
        opts: &FindOptions,
        sheet: u32,
        limit: usize,
    ) -> Result<FindAll, String> {
        self.check_sheet(sheet)?;
        let Some(p) = Pattern::new(query, opts)? else {
            return Ok(FindAll::default());
        };
        let mut cells = Vec::new();
        self.scan(&p, opts, sheet, |pos| cells.push(pos));
        cells.sort_by_key(|&pos| order_key(pos, opts));
        let truncated = cells.len() > limit;
        cells.truncate(limit);
        Ok(FindAll { cells, truncated })
    }

    /// `from`（今のセル）の次（`forward` が `false` なら前）に当たるセル。端まで行けば反対の端から
    /// 続ける（今のセルしか当たらなければ今のセル）。無ければ `None`。一覧を作らずに1回読むだけなので
    /// 当たりがいくつあっても止まらない。シートの範囲は `from` のシート（`whole_book` なら全シート）。
    pub fn find_next(
        &self,
        query: &str,
        opts: &FindOptions,
        from: (u32, i32, i32),
        forward: bool,
    ) -> Result<Option<(u32, i32, i32)>, String> {
        self.check_sheet(from.0)?;
        let Some(p) = Pattern::new(query, opts)? else {
            return Ok(None);
        };
        let now = order_key(from, opts);
        // (今より先で一番近い, 折り返した先の端)
        let (mut near, mut wrap): (Option<Key>, Option<Key>) = (None, None);
        self.scan(&p, opts, from.0, |pos| {
            let k = order_key(pos, opts);
            if forward {
                // mutants: equivalent — `k < n` を `<=` にしても同じキーは同じセルなので置き換えても結果は同じ。同じ行の `==` は find_next_by_columns_takes_the_nearest_not_the_first_read で殺す
                if k > now && near.is_none_or(|n| k < n) {
                    near = Some(k);
                }
                // mutants: equivalent — `k < w` を `<=` にしても同じキーは同じセルなので置き換えても結果は同じ。同じ行の `==` は find_next_by_columns_takes_the_nearest_not_the_first_read で殺す
                if wrap.is_none_or(|w| k < w) {
                    wrap = Some(k);
                }
            } else {
                // mutants: equivalent — `k > n` を `>=` にしても同じキーは同じセルなので置き換えても結果は同じ
                if k < now && near.is_none_or(|n| k > n) {
                    near = Some(k);
                }
                // mutants: equivalent — `k > w` を `>=` にしても同じキーは同じセルなので置き換えても結果は同じ
                if wrap.is_none_or(|w| k > w) {
                    wrap = Some(k);
                }
            }
        });
        Ok(near.or(wrap).map(|k| from_key(k, opts)))
    }

    /// `at` の1セルを置換する操作（Excel の「置換」）。入力の文字（数式なら数式の中）の一致を全部
    /// `with` にする（`whole_cell` なら入力全体）。`at` が条件に当たらない・値（表示）だけで当たって
    /// 入力には無い・こぼれた配列のセル・配列数式なら `None`（置換しない。Excel と同じ）。
    /// 置換した結果が `=` 始まりなら数式になる。結果が入力の上限（`check_formula`。長さ 8,192 文字・
    /// 括弧の入れ子 64）を超えるなら `Err`。
    pub fn replace_edit(
        &self,
        query: &str,
        with: &str,
        opts: &FindOptions,
        at: (u32, i32, i32),
    ) -> Result<Option<Edit>, String> {
        self.check_sheet(at.0)?;
        let Some(p) = Pattern::new(query, opts)? else {
            return Ok(None);
        };
        check_with(with)?;
        let Ok(ws) = self.model.workbook.worksheet(at.0) else {
            return Ok(None);
        };
        if !in_grid(at.1, at.2) {
            return Ok(None);
        }
        let Some(cell) = ws.cell(at.1, at.2) else {
            return Ok(None);
        };
        let hit = self
            .find_text(at, &cell, opts.look_in)
            .is_some_and(|t| p.is_match(&t));
        if !hit {
            return Ok(None);
        }
        Ok(self
            .replaced(&p, with, at, &cell)?
            .map(|text| Edit::SetInput {
                sheet: at.0,
                row: at.1,
                col: at.2,
                text,
            }))
    }

    /// 当たったセルを全部置換する操作と、置換するセルの数（Excel の「すべて置換」。1歩で元に戻す）。
    /// 対象は `replace_edit` と同じ決まり。置換するセルが無ければ `None`。`FIND_MAX_CELLS` を超える・
    /// どれかのセルが入力の上限（`check_formula`）を超えるなら `Err`（何も置換しない）。
    pub fn replace_all_edit(
        &self,
        query: &str,
        with: &str,
        opts: &FindOptions,
        sheet: u32,
    ) -> Result<Option<(Edit, usize)>, String> {
        self.replace_all_limited(query, with, opts, sheet, FIND_MAX_CELLS)
    }

    pub(crate) fn replace_all_limited(
        &self,
        query: &str,
        with: &str,
        opts: &FindOptions,
        sheet: u32,
        limit: usize,
    ) -> Result<Option<(Edit, usize)>, String> {
        self.check_sheet(sheet)?;
        let Some(p) = Pattern::new(query, opts)? else {
            return Ok(None);
        };
        check_with(with)?;
        let mut hits = Vec::new();
        self.scan(&p, opts, sheet, |pos| hits.push(pos));
        hits.sort_by_key(|&pos| order_key(pos, opts));
        let mut cells = Vec::new();
        for pos in hits {
            let Ok(ws) = self.model.workbook.worksheet(pos.0) else {
                continue;
            };
            let Some(cell) = ws.cell(pos.1, pos.2) else {
                continue;
            };
            if let Some(text) = self.replaced(&p, with, pos, &cell)? {
                if cells.len() == limit {
                    return Err(TOO_MANY.to_string());
                }
                cells.push((pos.0, pos.1, pos.2, text));
            }
        }
        let n = cells.len();
        Ok((n > 0).then_some((Edit::SetInputsInBook { cells }, n)))
    }

    /// セルの入力を置換した後の入力。入力に一致が無い・変わらない・配列のセルなら `None`。
    fn replaced(
        &self,
        p: &Pattern,
        with: &str,
        (sheet, row, col): Pos,
        cell: &Cell,
    ) -> Result<Option<String>, String> {
        // shortcut: 配列数式は一部を変えられず、全体の置き換えもまだ書いていない（Excel は数式全体を置換）
        if matches!(cell, Cell::SpillCell { .. } | Cell::ArrayFormula { .. }) {
            return Ok(None);
        }
        let Some(input) = self.find_text((sheet, row, col), cell, LookIn::Formulas) else {
            return Ok(None);
        };
        let src: Vec<char> = input.chars().collect();
        let folded = p.chars(&input);
        let new: String = if p.whole {
            if p.longest_from(&folded, 0) != Some(folded.len()) {
                return Ok(None);
            }
            with.to_string()
        } else {
            let spans = p.spans(&folded);
            if spans.is_empty() {
                return Ok(None);
            }
            let mut out = String::new();
            let mut at = 0;
            for (s, e) in spans {
                out.extend(&src[at..s]);
                out.push_str(with);
                at = e;
            }
            out.extend(&src[at..]);
            out
        };
        if new == input {
            return Ok(None);
        }
        let is_formula = !matches!(
            cell,
            Cell::EmptyCell { .. }
                | Cell::BooleanCell { .. }
                | Cell::NumberCell { .. }
                | Cell::ErrorCell { .. }
                | Cell::SharedString { .. }
        );
        // `'` 付きの文字は `'` を付け直して文字のまま残す
        let keep_quote = !is_formula && self.quote_prefixed(sheet, row, col);
        let new = if keep_quote { format!("'{new}") } else { new };
        // セルへの入力と同じ上限（数式でなくても長さを見る）を、すべて置換を作る前にかける
        check_formula(&new, &SmlLimits::default()).map_err(|_| CELL_TOO_LONG.to_string())?;
        Ok(Some(new))
    }
}

fn check_with(with: &str) -> Result<(), String> {
    if with.chars().count() > FIND_MAX_CHARS {
        return Err(WITH_TOO_LONG.to_string());
    }
    Ok(())
}

/// 並べる順のキー（シート, 主, 従）。
type Key = (u32, i32, i32);

fn order_key((s, r, c): Pos, opts: &FindOptions) -> Key {
    if opts.by_columns {
        (s, c, r)
    } else {
        (s, r, c)
    }
}

fn from_key((s, a, b): Key, opts: &FindOptions) -> Pos {
    if opts.by_columns {
        (s, b, a)
    } else {
        (s, a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pat(q: &str, case: bool, whole: bool) -> Pattern {
        let opts = FindOptions {
            match_case: case,
            whole_cell: whole,
            ..Default::default()
        };
        Pattern::new(q, &opts).unwrap().unwrap()
    }

    #[test]
    fn find_replace_wildcards_and_escapes() {
        assert!(pat("a*c", false, true).is_match("abbbc"));
        assert!(pat("a*c", false, true).is_match("ac"));
        assert!(!pat("a?c", false, true).is_match("ac"));
        assert!(pat("a?c", false, true).is_match("abc"));
        assert!(pat("~*", false, true).is_match("*"));
        assert!(!pat("~*", false, true).is_match("x"));
        assert!(pat("~?", false, false).is_match("why?"));
        assert!(!pat("~?", false, false).is_match("why"));
        assert!(pat("~~", false, true).is_match("~"));
        // `~` の後ろが特殊文字でなければ `~` そのもの、末尾の `~` も同じ
        assert!(pat("~a", false, true).is_match("~a"));
        assert!(pat("a~", false, true).is_match("a~"));
        assert!(pat("*", false, true).is_match("anything"));
        assert!(!pat("ABC", true, false).is_match("xabcx"));
        assert!(pat("ABC", false, false).is_match("xabcx"));
        assert!(!pat("abc", false, true).is_match("xabcx"));
    }

    #[test]
    fn find_replace_spans_are_leftmost_longest_without_overlap() {
        let p = pat("a*c", false, false);
        let t: Vec<char> = "xabcabcx".chars().collect();
        assert_eq!(p.spans(&t), vec![(1, 7)]);
        let p = pat("aa", false, false);
        let t: Vec<char> = "aaaaa".chars().collect();
        assert_eq!(p.spans(&t), vec![(0, 2), (2, 4)]);
        let p = pat("?", false, false);
        let t: Vec<char> = "ab".chars().collect();
        assert_eq!(p.spans(&t), vec![(0, 1), (1, 2)]);
    }

    #[test]
    fn find_replace_query_length_limit() {
        let ok = "a".repeat(FIND_MAX_CHARS);
        let opts = FindOptions::default();
        assert!(Pattern::new(&ok, &opts).unwrap().is_some());
        let over = "a".repeat(FIND_MAX_CHARS + 1);
        assert_eq!(Pattern::new(&over, &opts).err().as_deref(), Some(TOO_LONG));
        assert!(check_with(&ok).is_ok());
        assert_eq!(check_with(&over).err().as_deref(), Some(WITH_TOO_LONG));
    }

    #[test]
    fn find_replace_list_and_replace_all_limits() {
        let mut wb = crate::tests::blank();
        let cells = (1..=3).map(|r| (r, 1, "x".to_string())).collect();
        wb.apply(Edit::SetInputs { sheet: 0, cells }).unwrap();
        let o = FindOptions::default();
        let exact = wb.find_all_limited("x", &o, 0, 3).unwrap();
        assert_eq!(exact.cells, vec![(0, 1, 1), (0, 2, 1), (0, 3, 1)]);
        assert!(!exact.truncated);
        let over = wb.find_all_limited("x", &o, 0, 2).unwrap();
        assert_eq!(over.cells, vec![(0, 1, 1), (0, 2, 1)]);
        assert!(over.truncated);
        let (_, n) = wb.replace_all_limited("x", "y", &o, 0, 3).unwrap().unwrap();
        assert_eq!(n, 3);
        assert_eq!(
            wb.replace_all_limited("x", "y", &o, 0, 2).err().as_deref(),
            Some(TOO_MANY)
        );
    }

    /// 列順では読む順（行順）の最初の当たりが一番近いとは限らない（SH-M5-1m-i）。
    #[test]
    fn find_next_by_columns_takes_the_nearest_not_the_first_read() {
        let mut wb = crate::tests::blank();
        let cells = vec![(1, 3, "x".to_string()), (2, 2, "x".to_string())];
        wb.apply(Edit::SetInputs { sheet: 0, cells }).unwrap();
        let o = FindOptions {
            by_columns: true,
            ..Default::default()
        };
        // 行順では C1 を先に読むが、列順で A1 の次は B2
        assert_eq!(
            wb.find_next("x", &o, (0, 1, 1), true).unwrap(),
            Some((0, 2, 2))
        );
        // 後ろに無ければ列順の先頭（B2）へ折り返す
        assert_eq!(
            wb.find_next("x", &o, (0, 1, 9), true).unwrap(),
            Some((0, 2, 2))
        );
    }
}
