//! セルの書式の描画計算（配置・はみ出し・結合・罫線）。GPUI に依存しない純関数。
//! 数値の形式（桁区切り・%・通貨・日付）は ppew-sml の `cell_text` が整形済みなのでここでは扱わない。

use crate::grid::{Axis, CellStyle, is_numeric};
use ppew_sml::{CellFmtDiff, DataBarFmt, VAlign};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HAlign {
    /// 数値は右、それ以外は左（Excel の「標準」）。
    #[default]
    General,
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    pub width: f32,
    pub color: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Borders {
    pub top: Option<Border>,
    pub right: Option<Border>,
    pub bottom: Option<Border>,
    pub left: Option<Border>,
}

/// 結合範囲（0 始まり・両端を含む）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Merge {
    pub r0: usize,
    pub c0: usize,
    pub r1: usize,
    pub c1: usize,
}

/// 実際に描く配置（General を解いたあと）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub fn resolve_align(a: HAlign, numeric: bool) -> Align {
    match a {
        HAlign::Left => Align::Left,
        HAlign::Center => Align::Center,
        HAlign::Right => Align::Right,
        HAlign::General if numeric => Align::Right,
        HAlign::General => Align::Left,
    }
}

/// 文字幅の見積り（px）。全角は 1 文字 = size、半角は 0.55 * size。
pub fn text_width(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|ch| if ch.is_ascii() { size * 0.55 } else { size })
        .sum()
}

/// セルの左右の余白の合計（px）。
pub const CELL_PAD: f32 = 8.0;
/// 数値に合わせて列を広げる上限（px）。
pub const MAX_GROWN_PX: f32 = 320.0;

/// 幅に収まらない数値の表示（収まるなら None）。数値は途中で切ると別の数に見えるので、必ず収める。
/// 「標準」は小数を減らすか指数にし、それも無理な幅とほかの表示形式は `###`（Excel と同じ）。
pub fn fit_number(n: f64, text: &str, fixed_fmt: bool, size: f32, width: f32) -> Option<String> {
    let fits = |s: &str| number_width(s, size) <= width - CELL_PAD;
    if fits(text) {
        return None;
    }
    // 「正確に見せる」の文字は丸めず、点を外して「…」で切る（途中までの点や丸めは別の値に読める）。
    let exact = text.contains('\u{307}') || text.ends_with('…');
    if exact {
        let plain = text.replace('\u{307}', "");
        let head = plain.trim_end_matches('…');
        if let Some(dot) = head.find('.') {
            let cut = (dot + 2..=head.len())
                .rev()
                .map(|end| format!("{}…", &head[..end]))
                .find(|s| fits(s));
            if cut.is_some() {
                return cut;
            }
        }
    }
    if !fixed_fmt && !exact {
        // 整数の部分が全部入るときだけ小数を丸める（0 に丸まるときは指数へ）。
        let plain = (0..10).rev().filter_map(|d| {
            let s = format!("{n:.d$}");
            let s = if d > 0 {
                s.trim_end_matches('0').trim_end_matches('.')
            } else {
                s.as_str()
            };
            (n == 0.0 || s.bytes().any(|b| (b'1'..=b'9').contains(&b))).then(|| s.to_string())
        });
        let exp = (0..6).rev().filter_map(|d| {
            let s = format!("{n:.d$E}");
            let (m, e) = s.split_once('E')?;
            let m = if d > 0 {
                m.trim_end_matches('0').trim_end_matches('.')
            } else {
                m
            };
            Some(format!("{m}E{:+03}", e.parse::<i32>().ok()?))
        });
        if let Some(s) = plain.chain(exp).find(|s| fits(s)) {
            return Some(s);
        }
    }
    let count = ((width - CELL_PAD) / number_width("#", size)).max(1.0);
    Some("#".repeat(count as usize))
}

/// 循環の点（数字の後の U+0307）を外して、(文字, 点の付く数字のバイト位置) にする。
/// 点はフォントに任せると数字の上に載らないので、画面は自分で描く。
pub fn split_dots(text: &str) -> (String, Vec<usize>) {
    let (mut plain, mut dots) = (String::with_capacity(text.len()), Vec::new());
    for c in text.chars() {
        if c == '\u{307}' && plain.ends_with(|p: char| p.is_ascii_digit()) {
            dots.push(plain.len() - 1);
        } else {
            plain.push(c);
        }
    }
    (plain, dots)
}

/// 数値の表示の幅の見積り（px）。数字は本文の見積り（0.55）より広いので、切れないように別に数える。
pub fn number_width(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|ch| match ch {
            // 循環の点は前の数字に重なる。
            '\u{307}' => 0.0,
            ',' | '.' | ':' | ' ' | '/' | '-' => size * 0.4,
            _ if ch.is_ascii() => size * 0.62,
            _ => size,
        })
        .sum()
}

/// 文字 1 行の高さ（px）。11pt（14.67px）で 19.07 → 既定の行 20px に収まる。
pub fn line_h(size: f32) -> f32 {
    size * 1.3
}

/// 文字が何行になるか（見積り）。折り返さなければ 1 行。折り返すなら改行で分け、幅で割る。
pub fn text_lines(text: &str, size: f32, wrap: bool, width: f32) -> usize {
    const PAD: f32 = 8.0;
    if !wrap {
        return 1;
    }
    let avail = (width - PAD).max(1.0);
    // 半角は 0.5 * size で見積る（はみ出しの 0.55 より細く。多く見積ると開いただけで行が広がる）。
    let w = |l: &str| -> f32 {
        l.chars()
            .map(|ch| if ch.is_ascii() { size * 0.5 } else { size })
            .sum()
    };
    text.split('\n')
        .map(|l| ((w(l) / avail).ceil() as usize).max(1))
        .sum()
}

/// 文字の塊の上端（セルの上から px）。塊がセルより高ければ下揃えは上へはみ出す（Excel と同じく上が切れる）。
pub fn text_top(v: VAlign, cell_h: f32, block_h: f32) -> f32 {
    match v {
        VAlign::Top => 0.0,
        VAlign::Center => (cell_h - block_h) / 2.0,
        VAlign::Bottom => cell_h - block_h,
    }
}

/// 文字に合わせた行の高さ（Excel の自動の高さ）。`fixed` の行（高さを手で決めた・非表示）は変えない。
/// `base` は既定と違う高さ、`need` は（行, 要る高さ px）。既定・`base` より高い分だけ広げ、縮めない。
pub fn grow_rows(
    base: &[(u32, f64)],
    fixed: &[u32],
    default: f64,
    need: impl IntoIterator<Item = (u32, f32)>,
) -> Vec<(u32, f64)> {
    let mut out: BTreeMap<u32, f64> = base.iter().copied().collect();
    for (r, h) in need {
        let h = f64::from(h.ceil());
        if h > default && fixed.binary_search(&r).is_err() {
            let e = out.entry(r).or_insert(h);
            *e = e.max(h);
        }
    }
    out.into_iter().collect()
}

/// 左寄せ・折り返しなしの文字が右の空セルへはみ出して占める列数（自分を含む）。
/// `is_empty(c)` は右隣の列が空かどうか。空・数値・折り返し・中央/右寄せ・結合セルははみ出さない（1）。
pub fn overflow_cols(
    align: Align,
    wrap: bool,
    text: &str,
    size: f32,
    col_w: impl Fn(usize) -> f32,
    (first_col, max_col): (usize, usize),
    is_empty: impl Fn(usize) -> bool,
) -> usize {
    overflow_cols_skip(
        align,
        wrap,
        text,
        size,
        col_w,
        (first_col, max_col),
        is_empty,
        |n| n,
    )
}

/// `overflow_cols` と同じ答え。`next(n)` は n 以降で見る必要のある最初の列（間の列は幅 0 で空・結合なしと
/// 呼び手が知っているもの）。幅 0 の列のまとまりを 1 歩で越える（SH-M5-5s17）。
#[allow(clippy::too_many_arguments)]
pub fn overflow_cols_skip(
    align: Align,
    wrap: bool,
    text: &str,
    size: f32,
    col_w: impl Fn(usize) -> f32,
    (first_col, max_col): (usize, usize),
    is_empty: impl Fn(usize) -> bool,
    next: impl Fn(usize) -> usize,
) -> usize {
    const PAD: f32 = 8.0;
    // 空のセルははみ出さない（前は 8px より狭い列・幅 0 の列で右へ広がり、隠れた列ごとに右を全部なめた。SH-M5-5s10）。
    if text.is_empty() || wrap || align != Align::Left || is_numeric(text) {
        return 1;
    }
    let need = text_width(text, size) + PAD;
    let mut have = col_w(first_col);
    let mut n = first_col + 1; // 次に見る列（前の列までが占める列）
    while need > have && n < max_col && is_empty(n) {
        have += col_w(n);
        n = if need > have {
            next(n + 1).max(n + 1).min(max_col) // 飛ばした列は幅 0 で空なので占める
        } else {
            n + 1
        };
    }
    n - first_col
}

/// セルを含む結合範囲（結合の数に比例。何度も引くときは `MergeIndex`）。
pub fn merge_at(merges: &[Merge], r: usize, c: usize) -> Option<Merge> {
    merges
        .iter()
        .copied()
        .find(|m| (m.r0..=m.r1).contains(&r) && (m.c0..=m.c1).contains(&c))
}

/// 結合の索引（SH-M5-5s10）。始めの行の順に並べ、区間ごとに終わりの行の最大を持つ木。
/// 1 回引くのは log（結合の数）＋その行に掛かる結合の数。メモリは結合の数に比例（高い結合を行ごとに広げない）。
/// 結果は `merge_at`（一覧の先に来るもの）と同じ。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MergeIndex {
    /// （結合, 元の一覧での番号）を始めの行の順に。
    by_r0: Vec<(Merge, usize)>,
    /// 木（1 が根、葉は `leaves` から）。節の下の結合の終わりの行の最大。
    max_r1: Vec<usize>,
    leaves: usize,
}

impl MergeIndex {
    pub fn new(merges: &[Merge]) -> Self {
        let mut by_r0: Vec<(Merge, usize)> = merges.iter().copied().zip(0..).collect();
        by_r0.sort_by_key(|&(m, i)| (m.r0, i));
        let leaves = by_r0.len().next_power_of_two();
        let mut max_r1 = vec![0; 2 * leaves];
        for (slot, (m, _)) in max_r1.iter_mut().skip(leaves).zip(&by_r0) {
            *slot = m.r1;
        }
        for i in (1..leaves).rev() {
            max_r1[i] = max_r1[2 * i].max(max_r1[2 * i + 1]); // 2i+1 < 2*leaves
        }
        Self {
            by_r0,
            max_r1,
            leaves,
        }
    }

    /// セルを含む結合範囲（`merge_at` と同じ答え）。
    pub fn at(&self, r: usize, c: usize) -> Option<Merge> {
        let end = self.by_r0.partition_point(|(m, _)| m.r0 <= r);
        let mut best = None;
        self.walk(1, (0, self.leaves), end, (r, c), &mut best);
        best.map(|(m, _)| m)
    }

    fn walk(
        &self,
        node: usize,
        (lo, hi): (usize, usize),
        end: usize,
        (r, c): (usize, usize),
        best: &mut Option<(Merge, usize)>,
    ) {
        if lo >= end || self.max_r1.get(node).is_none_or(|&m| m < r) {
            return;
        }
        if hi - lo <= 1 {
            if let Some(&(m, i)) = self.by_r0.get(lo)
                && (m.c0..=m.c1).contains(&c)
                && best.is_none_or(|(_, b)| i < b)
            {
                *best = Some((m, i));
            }
            return;
        }
        let mid = (lo + hi) / 2;
        self.walk(2 * node, (lo, mid), end, (r, c), best);
        self.walk(2 * node + 1, (mid, hi), end, (r, c), best);
    }

    /// 左上が (r, c) の結合があるか（重なりがあっても `merges.iter().any(左上 == (r, c))` と同じ。SH-M5-5s17）。
    pub fn starts_at(&self, r: usize, c: usize) -> bool {
        let from = self.by_r0.partition_point(|(m, _)| m.r0 < r);
        self.by_r0[from..]
            .iter()
            .take_while(|(m, _)| m.r0 == r)
            .any(|(m, _)| m.c0 == c)
    }
}

/// 結合の左上以外のセルは描かない。`m` はセルを含む結合（`CellSource::merge_at`）。
pub fn is_merge_hidden(m: Option<Merge>, r: usize, c: usize) -> bool {
    m.is_some_and(|m| (m.r0, m.c0) != (r, c))
}

/// 結合セルの大きさ（px）。結合でなければ 1 セル分。`m` はセルを含む結合。
pub fn cell_extent(m: Option<Merge>, r: usize, c: usize, cols: &Axis, rows: &Axis) -> (f32, f32) {
    let m = m.unwrap_or(Merge {
        r0: r,
        c0: c,
        r1: r,
        c1: c,
    });
    (
        cols.start(m.c1 + 1) - cols.start(m.c0),
        rows.start(m.r1 + 1) - rows.start(m.r0),
    )
}

fn luminance(c: u32) -> f32 {
    let ch = |s: u32| {
        let v = ((c >> s) & 0xff) as f32 / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
}

pub(crate) fn contrast(a: u32, b: u32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// 隣り合う辺の罫線は太い方を 1 回だけ描く（同じ太さなら先の辺）。
pub fn shared_border(a: Option<Border>, b: Option<Border>) -> Option<Border> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if y.width > x.width { y } else { x }),
        (x, None) => x,
        (None, y) => y,
    }
}

/// 条件付き書式の差分を基の書式に重ねる（差分の無い欄は基のまま）。
pub fn apply_diff(mut s: CellStyle, d: &CellFmtDiff) -> CellStyle {
    s.bg = d.fill.or(s.bg);
    s.color = d.text_color.or(s.color);
    s.bold = d.bold.unwrap_or(s.bold);
    s.italic = d.italic.unwrap_or(s.italic);
    s.underline = d.underline.unwrap_or(s.underline);
    s.data_bar = d.data_bar.or(s.data_bar);
    s.icon = d.icon.or(s.icon);
    s
}

/// データバーの（左端 px, 幅 px, 色）。0 の位置 `axis` から、正は右へ・負は左へ伸ばす。セル内に収める。
pub fn data_bar_span(b: &DataBarFmt, cell_w: f32) -> (f32, f32, u32) {
    let axis = (b.axis as f32).clamp(0.0, 1.0) * cell_w;
    let len = (b.len as f32).abs().clamp(0.0, 1.0) * cell_w;
    if b.len >= 0.0 {
        (axis, len.min(cell_w - axis), b.color)
    } else {
        let w = len.min(axis);
        (axis - w, w, b.negative_color)
    }
}

/// アイコンの番号（IronCalc の `Icon` の並び順）→ 記号。範囲外は空。
pub fn icon_glyph(icon: u32) -> &'static str {
    const G: [&str; 20] = [
        "▲", "▶", "▼", "↗", "↘", "●", "△", "▽", "▲", "▼", "▬", "◆", "⚑", "✔", "✘", "!", "★", "♥",
        "👍", "👎",
    ];
    G.get(icon as usize).copied().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bd(w: f32, c: u32) -> Option<Border> {
        Some(Border { width: w, color: c })
    }

    #[test]
    fn split_dots_marks_only_digits() {
        assert_eq!(
            split_dots("0.1\u{307}42857\u{307}"),
            ("0.142857".into(), vec![2, 7])
        );
        assert_eq!(split_dots("e\u{307}"), ("e\u{307}".into(), vec![]));
    }

    #[test]
    fn fit_number_cuts_exact_text_without_rounding() {
        let third = "0.3\u{307}";
        assert_eq!(fit_number(1.0 / 3.0, third, false, 12.0, 64.0), None);
        let long = "0.1\u{307}42857\u{307}";
        let cut = fit_number(1.0 / 7.0, long, false, 12.0, 48.0);
        assert_eq!(cut.as_deref(), Some("0.14…"));
        assert_eq!(
            fit_number(1.0 / 7.0, long, false, 12.0, 20.0).as_deref(),
            Some("#")
        );
    }

    #[test]
    fn a_number_too_wide_is_never_cut() {
        let fit = |n: f64, t: &str, fixed, w| fit_number(n, t, fixed, 16.0, w);
        assert_eq!(fit(123.0, "123", false, 64.0), None);
        assert_eq!(
            fit(1234567.0, "1234567", false, 64.0).as_deref(),
            Some("1E+06")
        );
        assert_eq!(
            fit(1.0 / 3.0, "0.333333333", false, 64.0).as_deref(),
            Some("0.3333")
        );
        assert_eq!(
            fit(1234567.0, "1,234,567", true, 64.0).as_deref(),
            Some("#####")
        );
        assert_eq!(fit(1234567.0, "1234567", false, 24.0).as_deref(), Some("#"));
    }

    #[test]
    fn align_general_splits_numbers_and_text() {
        assert_eq!(resolve_align(HAlign::General, true), Align::Right);
        assert_eq!(resolve_align(HAlign::General, false), Align::Left);
        assert_eq!(resolve_align(HAlign::General, false), Align::Left);
        assert_eq!(resolve_align(HAlign::Center, true), Align::Center);
        assert_eq!(resolve_align(HAlign::Left, true), Align::Left);
        assert_eq!(resolve_align(HAlign::Right, false), Align::Right);
    }

    #[test]
    fn text_width_counts_wide_chars() {
        assert_eq!(text_width("ab", 10.0), 11.0);
        assert_eq!(text_width("あい", 10.0), 20.0);
    }

    #[test]
    fn overflow_spills_into_empty_neighbors_only() {
        let f = |t: &str, align, wrap, empty: &dyn Fn(usize) -> bool| {
            overflow_cols(align, wrap, t, 12.0, |_| 64.0, (0, 26), empty)
        };
        let long = "あああああああああ"; // 108 + 8 = 116 → 2 列で足りる
        assert_eq!(f(long, Align::Left, false, &|_| true), 2);
        assert_eq!(f(long, Align::Left, false, &|c| c != 1), 1); // 右が埋まっている
        assert_eq!(f(long, Align::Left, true, &|_| true), 1); // 折り返し
        assert_eq!(f(long, Align::Right, false, &|_| true), 1);
        assert_eq!(f("あ", Align::Left, false, &|_| true), 1); // 収まる
        assert_eq!(f("12345678901234567890", Align::Left, false, &|_| true), 1); // 数値
        // 表の右端で止まる。
        assert_eq!(
            overflow_cols(Align::Left, false, long, 12.0, |_| 64.0, (25, 26), |_| true),
            1
        );
        // ちょうど収まる幅（半角 10 文字 * 6.6 + 8 = 74 は 64 を超える → 2 列）。
        assert_eq!(f("abcdefghij", Align::Left, false, &|_| true), 2);
        // 空のセルは幅 0・8px より狭い列でもはみ出さない（前は右の空の列を全部なめた）。
        let empty_in =
            |w: f32| overflow_cols(Align::Left, false, "", 12.0, |_| w, (0, 9), |_| true);
        assert_eq!((empty_in(0.0), empty_in(4.0)), (1, 1));
        // 1 文字でも入っていれば、幅 0 の列を越えてはみ出す。
        assert_eq!(
            overflow_cols(Align::Left, false, "a", 12.0, |_| 0.0, (0, 9), |_| true),
            9
        );
    }

    #[test]
    fn merge_lookup_and_extent() {
        let m = [Merge {
            r0: 1,
            c0: 1,
            r1: 2,
            c1: 3,
        }];
        assert_eq!(merge_at(&m, 2, 3), Some(m[0]));
        assert_eq!(merge_at(&m, 3, 3), None);
        assert_eq!(merge_at(&m, 0, 1), None);
        let hidden = |r, c| is_merge_hidden(merge_at(&m, r, c), r, c);
        assert!(!hidden(1, 1));
        assert!(hidden(1, 2));
        assert!(hidden(2, 1));
        assert!(!hidden(5, 5));
        let (cols, rows) = (Axis::new(6, 64.0, &[(2, 100.0)]), Axis::new(6, 20.0, &[]));
        let ext = |r, c| cell_extent(merge_at(&m, r, c), r, c, &cols, &rows);
        assert_eq!(ext(1, 1), (228.0, 40.0));
        assert_eq!(ext(0, 0), (64.0, 20.0));
        assert_eq!(ext(5, 5), (64.0, 20.0));
    }

    /// 索引は線形の `merge_at` と同じ答え（境目・高い結合・1×1・重なり・空）。
    #[test]
    fn merge_index_matches_linear() {
        let mk = |r0, c0, r1, c1| Merge { r0, c0, r1, c1 };
        let sets = [
            vec![],
            vec![mk(3, 3, 3, 3)],
            vec![
                mk(1, 1, 2, 3),
                mk(0, 5, 40, 5), // 高い結合
                mk(4, 0, 4, 1),
                mk(6, 2, 9, 4),
                mk(7, 3, 8, 3), // 重なり（先の 6,2 が勝つ）
                mk(2, 4, 2, 4),
                mk(10, 0, 10, 0),
                mk(4, 3, 4, 4), // 同じ始めの行（4, 0 と）
            ],
        ];
        for ms in sets {
            let ix = MergeIndex::new(&ms);
            for r in 0..45 {
                for c in 0..8 {
                    assert_eq!(ix.at(r, c), merge_at(&ms, r, c), "{r},{c}");
                    // 左上の判定（重なりの 7,3 は 6,2 に含まれても左上として数える）。
                    let any = ms.iter().any(|m| (m.r0, m.c0) == (r, c));
                    assert_eq!(ix.starts_at(r, c), any, "{r},{c}");
                }
            }
        }
    }

    #[test]
    fn overflow_uses_variable_widths() {
        let long = "あああああああああ"; // 必要 116
        let ov = |w: &dyn Fn(usize) -> f32| {
            overflow_cols(Align::Left, false, long, 12.0, w, (0, 9), |_| true)
        };
        assert_eq!(ov(&|c| if c == 0 { 40.0 } else { 100.0 }), 2); // 40 + 100
        assert_eq!(ov(&|c| if c == 1 { 0.0 } else { 40.0 }), 4); // 非表示の列は幅 0 で進む
    }

    #[test]
    fn luminance_and_contrast_values() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(near(luminance(0xff0000), 0.2126));
        assert!(near(luminance(0x00ff00), 0.7152));
        assert!(near(luminance(0x0000ff), 0.0722));
        assert!(near(luminance(0x808080), 0.21586));
        // 暗い側は直線（10/255 <= 0.03928）。
        assert!(near(luminance(0x0a0a0a), 10.0 / 255.0 / 12.92));
        assert!(near(contrast(0xffffff, 0), 21.0));
        assert!(near(contrast(0, 0xffffff), 21.0));
    }

    #[test]
    fn overflow_needs_strictly_more_than_width() {
        let (t, size) = ("abcdefgh", 12.0);
        let exact = text_width(t, size) + 8.0;
        let ov = |w: f32| overflow_cols(Align::Left, false, t, size, |_| w, (0, 9), |_| true);
        assert_eq!(ov(exact), 1); // ちょうど収まる
        assert_eq!(ov(exact - 0.5), 2); // 少し足りない
    }

    #[test]
    fn shared_border_prefers_thicker() {
        assert_eq!(shared_border(bd(1.0, 1), bd(2.0, 2)), bd(2.0, 2));
        assert_eq!(shared_border(bd(2.0, 1), bd(1.0, 2)), bd(2.0, 1));
        assert_eq!(shared_border(bd(1.0, 1), bd(1.0, 2)), bd(1.0, 1));
        assert_eq!(shared_border(None, bd(1.0, 2)), bd(1.0, 2));
        assert_eq!(shared_border(bd(1.0, 1), None), bd(1.0, 1));
        assert_eq!(shared_border(None, None), None);
    }

    #[test]
    fn diff_overlays_only_set_fields() {
        let base = CellStyle {
            bg: Some(1),
            color: Some(2),
            bold: true,
            ..CellStyle::default()
        };
        assert_eq!(apply_diff(base.clone(), &CellFmtDiff::default()), base);
        let d = CellFmtDiff {
            fill: Some(9),
            italic: Some(true),
            bold: Some(false),
            ..CellFmtDiff::default()
        };
        let r = apply_diff(base, &d);
        assert_eq!(
            (r.bg, r.color, r.bold, r.italic),
            (Some(9), Some(2), false, true)
        );
    }

    #[test]
    fn data_bar_spans() {
        let bar = |len, axis| DataBarFmt {
            len,
            color: 1,
            negative_color: 2,
            axis,
            show_value: true,
        };
        assert_eq!(data_bar_span(&bar(0.5, 0.0), 64.0), (0.0, 32.0, 1));
        assert_eq!(data_bar_span(&bar(1.0, 0.0), 64.0), (0.0, 64.0, 1));
        assert_eq!(data_bar_span(&bar(2.0, 0.0), 64.0), (0.0, 64.0, 1));
        assert_eq!(data_bar_span(&bar(0.0, 0.0), 64.0), (0.0, 0.0, 1));
        assert_eq!(data_bar_span(&bar(0.75, 0.5), 64.0), (32.0, 32.0, 1));
        assert_eq!(data_bar_span(&bar(-0.25, 0.5), 64.0), (16.0, 16.0, 2));
        assert_eq!(data_bar_span(&bar(-0.75, 0.5), 64.0), (0.0, 32.0, 2));
    }

    #[test]
    fn valign_places_text_top_center_bottom() {
        // 行 40px・1 行（12px * 1.3 = 15.6）の塊。
        let lh = line_h(12.0);
        assert_eq!(lh, 12.0 * 1.3);
        assert_eq!(text_top(VAlign::Top, 40.0, lh), 0.0);
        assert_eq!(text_top(VAlign::Center, 40.0, lh), (40.0 - lh) / 2.0);
        assert_eq!(text_top(VAlign::Bottom, 40.0, lh), 40.0 - lh);
        // 折り返して 2 行でも同じ決まり。塊が高ければ下揃えは上へはみ出す。
        assert_eq!(text_top(VAlign::Bottom, 40.0, 2.0 * lh), 40.0 - 2.0 * lh);
        assert_eq!(text_top(VAlign::Center, 40.0, 50.0), -5.0);
        assert_eq!(text_top(VAlign::Bottom, 20.0, 30.0), -10.0);
    }

    #[test]
    fn text_lines_counts_wraps_and_breaks() {
        // 半角 10 文字 * 6 = 60。幅 64 - 余白 8 = 56 → 2 行。
        assert_eq!(text_lines("abcdefghij", 12.0, true, 64.0), 2);
        assert_eq!(text_lines("abcdefghij", 12.0, false, 64.0), 1);
        assert_eq!(text_lines("abcdefghij", 12.0, true, 68.0), 1); // ちょうど 60
        assert_eq!(text_lines("abcdefghij", 12.0, true, 67.0), 2);
        assert_eq!(text_lines("ああああ", 12.0, true, 56.0), 1); // 全角は 1 文字 = size
        assert_eq!(text_lines("あああああ", 12.0, true, 64.0), 2);
        assert_eq!(text_lines("a\nb\n", 12.0, true, 64.0), 3); // 空の行も 1 行
        assert_eq!(text_lines("", 12.0, true, 64.0), 1);
        assert_eq!(text_lines("あ", 12.0, true, 0.0), 12); // 幅 0 でも割り切れる
    }

    #[test]
    fn grow_rows_keeps_fixed_and_never_shrinks() {
        // 1: 手で 40、3: 非表示、5: 手で既定と同じ高さ（base に無い）、6: 自動の 25（customHeight なし）。
        let (base, fixed) = ([(1, 40.0), (3, 0.0), (6, 25.0)], [1, 3, 5]);
        let need = [
            (0, 19.07),
            (1, 63.0),
            (2, 62.4),
            (2, 30.0),
            (3, 50.0),
            (4, 21.0),
            (5, 30.0),
            (6, 24.0),
            (6, 30.2),
        ];
        assert_eq!(
            grow_rows(&base, &fixed, 20.0, need),
            vec![(1, 40.0), (2, 63.0), (3, 0.0), (4, 21.0), (6, 31.0)]
        );
        // 自動の行は base より低い要求では縮めない。
        assert_eq!(
            grow_rows(&[(0, 25.0)], &[], 20.0, [(0, 22.0)]),
            vec![(0, 25.0)]
        );
        // ちょうど既定は広げない。
        assert_eq!(grow_rows(&[], &[], 20.0, [(0, 20.0)]), vec![]);
        assert_eq!(grow_rows(&[], &[], 20.0, [(0, 20.01)]), vec![(0, 21.0)]);
    }

    #[test]
    fn icon_glyph_bounds() {
        assert_eq!(icon_glyph(0), "▲");
        assert_eq!(icon_glyph(19), "👎");
        assert_eq!(icon_glyph(20), "");
    }
}
