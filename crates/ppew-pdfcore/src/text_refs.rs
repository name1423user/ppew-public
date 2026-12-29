//! リンクの無い「図1」「表1」「きまり4」「注1」を文字から探す（UX-13b）。読むだけで PDF は変えない。
//! 見出し（行の頭がその番号で始まる行）が1つだけ見つかる番号にだけ、ほかの場所の同じ番号に印を付ける。
//! 迷うもの（見出しが2つ以上、「地図1」のような別の語、目次の行）は出さない。
// shortcut: 英語の Figure / Table は見ない。行をまたぐ番号も見ない。要るときに LABELS を足す。

use std::collections::HashMap;

use crate::search::hit;
use crate::text_edit::TextLine;

const LABELS: [&str; 4] = ["図", "表", "きまり", "注"];
pub const MAX_REFS: usize = 10_000;

/// 印を付ける1か所と、その見出し。座標は検索と同じ（左上原点・下向き・pt）。ページは 0 始まり。
#[derive(Debug, Clone, PartialEq)]
pub struct TextRef {
    pub page: usize,
    pub rect: [f64; 4],
    pub target_page: usize,
    /// 見出しの行の上端と下端。
    pub target_y: [f64; 2],
    /// 中身が見出しの上にある（図）。
    pub above: bool,
}

/// `chars[i..]` が番号つきの呼び名なら、そろえた形（半角）と終わりの位置。
fn label_at(chars: &[char], i: usize) -> Option<(String, usize)> {
    let label = LABELS.into_iter().find(|l| {
        let mut rest = chars[i..].iter();
        l.chars().all(|c| rest.next() == Some(&c))
    })?;
    // 「地図1」「代表1」「脚注1」は別の語。
    let prev = i.checked_sub(1).map(|p| chars[p]);
    if label != "きまり"
        && prev.is_some_and(|c| matches!(c, '一'..='龯' | '々') && !"上下左右次前".contains(c))
    {
        return None;
    }
    let digit = |c: &char| match c {
        '0'..='9' => Some(*c),
        '０'..='９' => char::from_u32(*c as u32 - '０' as u32 + '0' as u32),
        _ => None,
    };
    let mut j = i + label.chars().count();
    if matches!(chars.get(j), Some(' ' | '　')) {
        j += 1;
    }
    let mut key = label.to_string();
    let start = j;
    loop {
        if let Some(d) = chars.get(j).and_then(digit) {
            key.push(d);
            j += 1;
            continue;
        }
        let sep = match chars.get(j) {
            Some('-' | '－' | '‐') => '-',
            Some('.' | '．') => '.',
            _ => break,
        };
        if j == start || chars.get(j + 1).and_then(digit).is_none() {
            break;
        }
        key.push(sep);
        j += 1;
    }
    (j > start).then_some((key, j))
}

/// 行が見出しなら、呼び名と始まりの位置。
fn caption(chars: &[char]) -> Option<(String, usize)> {
    let text: String = chars.iter().collect();
    if ["……", "...", "・・・"].iter().any(|d| text.contains(d)) {
        return None; // 目次の行
    }
    let mut i = chars.iter().take_while(|c| c.is_whitespace()).count();
    if chars.get(i) == Some(&'※') {
        i += 1;
    }
    let bracket = matches!(chars.get(i), Some('(' | '（' | '【' | '[' | '［'));
    i += usize::from(bracket);
    if i >= chars.len() {
        return None;
    }
    let (key, mut end) = label_at(chars, i)?;
    if bracket {
        if !matches!(chars.get(end), Some(')' | '）' | '】' | ']' | '］')) {
            return None;
        }
        end += 1;
    }
    let ok = match chars.get(end) {
        None => true,
        Some(':' | '：' | '|' | '｜' | '.' | '．') => true,
        // 「図1 に示す」のように折り返した本文は見出しにしない。
        Some(c) if c.is_whitespace() || bracket => chars[end..]
            .iter()
            .find(|c| !c.is_whitespace())
            .is_none_or(|c| !"をにはがでのとへ".contains(*c)),
        Some(_) => false,
    };
    ok.then_some((key, i))
}

/// `pages[p]` はページ p の行。
pub fn text_refs(pages: &[Vec<TextLine>]) -> Vec<TextRef> {
    // 呼び名 → 見出し（ページ・行・位置）。2つ以上あれば None。
    let mut captions: HashMap<String, Option<(usize, usize, usize)>> = HashMap::new();
    for (p, lines) in pages.iter().enumerate() {
        for (n, l) in lines.iter().enumerate() {
            let chars: Vec<char> = l.text.chars().collect();
            if let Some((key, at)) = caption(&chars) {
                captions
                    .entry(key)
                    .and_modify(|c| *c = None)
                    .or_insert(Some((p, n, at)));
            }
        }
    }
    let mut out = Vec::new();
    for (p, lines) in pages.iter().enumerate() {
        for (n, l) in lines.iter().enumerate() {
            let chars: Vec<char> = l.text.chars().collect();
            let mut i = 0;
            while i < chars.len() {
                let Some((key, end)) = label_at(&chars, i) else {
                    i += 1;
                    continue;
                };
                let start = i;
                i = end;
                // 「表1枚」は数え方で、表の番号ではない。
                if chars
                    .get(end)
                    .is_some_and(|c| "枚個つ件%％位回年月日円人".contains(*c))
                {
                    continue;
                }
                let Some(&Some((tp, tn, at))) = captions.get(&key) else {
                    continue;
                };
                if (tp, tn, at) == (p, n, start) {
                    continue;
                }
                if out.len() >= MAX_REFS {
                    return out;
                }
                let h = hit(p, l, &chars, start, end - start);
                let t = &pages[tp][tn];
                let [_, top, _, bottom] = t.display_rect([
                    t.x0,
                    t.baseline - 0.8 * t.font_size,
                    t.x1,
                    t.baseline + 0.2 * t.font_size,
                ]);
                out.push(TextRef {
                    page: p,
                    rect: [h.x0, h.y0, h.x1, h.y1],
                    target_page: tp,
                    target_y: [top, bottom],
                    above: key.starts_with('図'),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, baseline: f64) -> TextLine {
        TextLine {
            turn: 0,
            text: text.into(),
            x0: 0.0,
            x1: 10.0 * text.chars().count() as f64,
            baseline,
            font_size: 10.0,
            cells: Vec::new(),
        }
    }

    #[test]
    fn text_refs_marks_only_unique_captions() {
        let pages = vec![
            vec![
                line("詳しくは図1と表２を参照", 20.0),
                line("地図1・表3・表2枚・図12・図4", 40.0),
                line("図1 に示すように、きまり4と（注1）", 60.0),
                line("表2 ………… 3", 80.0),
            ],
            vec![
                line("図１　売上", 100.0),
                line("表2: 内訳", 200.0),
                line("きまり4 あいさつ", 300.0),
                line("（注1）東京都", 400.0),
                line("図4 甲", 500.0),
                line("図4 乙", 520.0),
            ],
        ];
        let got: Vec<_> = text_refs(&pages)
            .iter()
            .map(|r| (r.page, r.rect[0], r.rect[2], r.target_y[0], r.above))
            .collect();
        assert_eq!(
            got,
            [
                (0, 40.0, 60.0, 92.0, true),
                (0, 70.0, 90.0, 192.0, false),
                (0, 0.0, 20.0, 92.0, true),
                (0, 100.0, 140.0, 292.0, false),
                (0, 160.0, 180.0, 392.0, false),
                // 目次の行は見出しにはしないが、番号としてはのぞける。
                (0, 0.0, 20.0, 192.0, false),
            ]
        );
    }
}
