//! ページの文字をドラッグで選んでコピーする。座標は表示の pt（`TextLine` と同じ）。
// shortcut: 1ページの中だけ。ページをまたぐ選択が要るなら `Selection` をページの範囲にする。

use ppew_pdfcore::text_edit::TextLine;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selection {
    pub page: usize,
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub dragging: bool,
}

impl Selection {
    pub fn start(page: usize, p: [f32; 2]) -> Self {
        Self {
            page,
            from: p,
            to: p,
            dragging: true,
        }
    }

    /// ページの全部。
    pub fn all(page: usize) -> Self {
        Self {
            page,
            from: [f32::MIN, f32::MIN],
            to: [f32::MAX, f32::MAX],
            dragging: false,
        }
    }
}

/// 字の左右。位置が無い行（回転など）は幅を文字数で等分する（検索と同じ）。
pub(crate) fn cells(l: &TextLine) -> Vec<(f64, f64)> {
    let n = l.text.chars().count();
    if l.cells.len() == n {
        return l.cells.clone();
    }
    let w = (l.x1 - l.x0) / n.max(1) as f64;
    (0..n)
        .map(|i| (l.x0 + w * i as f64, l.x0 + w * (i + 1) as f64))
        .collect()
}

/// 点に一番近い行と、その中の文字の切れ目（上下の近さを先に、次に左右）。
fn caret(lines: &[TextLine], p: [f32; 2]) -> Option<(usize, usize)> {
    let (x, y) = (f64::from(p[0]), f64::from(p[1]));
    let away = |v: f64, lo: f64, hi: f64| (lo - v).max(v - hi).max(0.0);
    if y <= f64::from(f32::MIN) {
        return Some((0, 0));
    }
    if y >= f64::from(f32::MAX) {
        let i = lines.len().checked_sub(1)?;
        return Some((i, lines[i].text.chars().count()));
    }
    let key = |l: &TextLine| {
        let [x, y] = l.to_line([x, y]);
        (
            away(
                y,
                l.baseline - 0.8 * l.font_size,
                l.baseline + 0.2 * l.font_size,
            ),
            away(x, l.x0, l.x1),
        )
    };
    let (i, l) = lines.iter().enumerate().min_by(|a, b| {
        let (a, b) = (key(a.1), key(b.1));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    })?;
    let [x, _] = l.to_line([x, y]);
    let n = cells(l).iter().filter(|c| (c.0 + c.1) / 2.0 < x).count();
    Some((i, n))
}

/// 選んだ部分の矩形 `[x0,y0,x1,y1]` と文字（行は改行でつなぐ）。行の順は `lines` のまま。
pub fn selected(lines: &[TextLine], sel: &Selection) -> (Vec<[f32; 4]>, String) {
    let (mut rects, mut text) = (Vec::new(), Vec::new());
    let (Some(a), Some(b)) = (caret(lines, sel.from), caret(lines, sel.to)) else {
        return (rects, String::new());
    };
    let (a, b) = (a.min(b), a.max(b));
    // 向きの違う行（横倒しの見出しなど）は混ぜない。
    let turn = lines[a.0].turn;
    for (i, l) in lines.iter().enumerate().take(b.0 + 1).skip(a.0) {
        if l.turn != turn {
            continue;
        }
        let c = cells(l);
        let from = if i == a.0 { a.1 } else { 0 };
        let to = if i == b.0 { b.1 } else { c.len() };
        if from >= to {
            continue;
        }
        let r = l.display_rect([
            c[from].0,
            l.baseline - 0.8 * l.font_size,
            c[to - 1].1,
            l.baseline + 0.2 * l.font_size,
        ]);
        rects.push(r.map(|v| v as f32));
        text.push(
            l.text
                .chars()
                .skip(from)
                .take(to - from)
                .collect::<String>(),
        );
    }
    (rects, text.join("\n"))
}

/// `p` が選んだ範囲（選んだ字と、引き始め・引き終わりを囲む枠）の中か。
pub fn in_area(sel: &Selection, rects: &[[f32; 4]], p: [f32; 2]) -> bool {
    let Some(&first) = rects.first() else {
        return false;
    };
    // 「全部選ぶ」の端は紙の外なので数えない。
    let ends = [sel.from, sel.to]
        .into_iter()
        .filter(|e| e[0] > f32::MIN && e[0] < f32::MAX)
        .map(|[x, y]| [x, y, x, y]);
    let a = rects.iter().copied().chain(ends).fold(first, |a, r| {
        [
            a[0].min(r[0]),
            a[1].min(r[1]),
            a[2].max(r[2]),
            a[3].max(r[3]),
        ]
    });
    (a[0]..=a[2]).contains(&p[0]) && (a[1]..=a[3]).contains(&p[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x0: f64, baseline: f64) -> TextLine {
        let n = text.chars().count() as f64;
        TextLine {
            turn: 0,
            text: text.into(),
            x0,
            x1: x0 + 10.0 * n,
            baseline,
            font_size: 10.0,
            cells: Vec::new(),
        }
    }

    #[test]
    fn drag_selects_text_between_the_two_points_in_either_direction() {
        let lines = [
            line("abcd", 10.0, 100.0),
            line("いろは", 10.0, 120.0),
            line("xyz", 10.0, 140.0),
        ];
        let mut s = Selection::start(0, [21.0, 98.0]);
        s.to = [31.0, 118.0];
        let (rects, text) = selected(&lines, &s);
        assert_eq!(text, "bcd\nいろ");
        assert_eq!(rects[0], [20.0, 92.0, 50.0, 102.0]);
        std::mem::swap(&mut s.from, &mut s.to);
        assert_eq!(selected(&lines, &s).1, "bcd\nいろ");
        assert_eq!(selected(&lines, &Selection::all(0)).1, "abcd\nいろは\nxyz");
        assert_eq!(selected(&lines, &Selection::start(0, [21.0, 98.0])).1, "");
        assert_eq!(selected(&[], &Selection::all(0)).1, "");
    }

    #[test]
    fn a_cell_margin_inside_the_dragged_area_counts_as_selected() {
        let rects = [[10., 10., 40., 20.], [100., 30., 130., 40.]];
        let mut sel = Selection::start(0, [10., 10.]);
        sel.to = [150., 45.];
        assert!(in_area(&sel, &rects, [60., 25.]));
        assert!(in_area(&sel, &rects, [145., 42.]));
        assert!(!in_area(&sel, &rects, [200., 25.]));
        assert!(!in_area(&Selection::all(0), &rects, [200., 25.]));
        assert!(!in_area(&sel, &[], [60., 25.]));
    }
}
