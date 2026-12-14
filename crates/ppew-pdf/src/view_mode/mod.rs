//! 表示モード（単ページ・連続・見開き）とズームの決まり（PD-M2-3、AC-003、SPEC:104, 115）。
//! ウィンドウなしでテストできる純関数。長さの単位は、ページは pt、画面は論理 px。

use std::ops::Range;

pub const ZOOM_MIN: f32 = 0.1;
pub const ZOOM_MAX: f32 = 8.0;
/// ページどうし・ページと端の間（px）。
pub const GAP: f32 = 12.0;
/// ボタン・ショートカットで1回に変える倍率。
pub const ZOOM_STEP: f32 = 1.25;
/// ホイールの1pxあたりの倍率の変化（指数）。
pub const WHEEL_ZOOM_RATE: f32 = 0.005;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    Single,
    #[default]
    Continuous,
    Spread,
}

impl ViewMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Single => "単ページ",
            Self::Continuous => "連続",
            Self::Spread => "見開き",
        }
    }
    /// 選ばれているときのボタンの文言。
    pub fn label_on(self) -> &'static str {
        match self {
            Self::Single => "[単ページ]",
            Self::Continuous => "[連続]",
            Self::Spread => "[見開き]",
        }
    }
}

/// 10〜800% に収め、1% 単位に丸める。数でないものは 100%。
pub fn clamp_zoom(z: f32) -> f32 {
    if !z.is_finite() {
        return 1.0;
    }
    ((z * 100.0).round() / 100.0).clamp(ZOOM_MIN, ZOOM_MAX)
}

pub fn zoom_in(z: f32) -> f32 {
    step(z, ZOOM_STEP, 0.01)
}

pub fn zoom_out(z: f32) -> f32 {
    step(z, 1.0 / ZOOM_STEP, -0.01)
}

// 丸めで動かないときは 1% 動かす（下限・上限では clamp で止まる）。
fn step(z: f32, ratio: f32, min_move: f32) -> f32 {
    let z = clamp_zoom(z);
    let n = clamp_zoom(z * ratio);
    if (n - z) * min_move > 0.0 {
        n
    } else {
        clamp_zoom(z + min_move)
    }
}

/// ホイール（⌘/Ctrl 押下）の縦の量（px、上向きが正）でのズーム。
pub fn wheel_zoom(z: f32, delta_y: f32) -> f32 {
    clamp_zoom(clamp_zoom(z) * (delta_y * WHEEL_ZOOM_RATE).exp())
}

/// 1行に並ぶページ（見開きは表紙だけ単独、あとは2ページずつ）。
pub fn rows(mode: ViewMode, count: usize, current: usize) -> Vec<Vec<usize>> {
    match mode {
        ViewMode::Single => {
            let c = current.min(count.saturating_sub(1));
            if count == 0 { vec![] } else { vec![vec![c]] }
        }
        ViewMode::Continuous => (0..count).map(|i| vec![i]).collect(),
        ViewMode::Spread => (0..count)
            .filter(|i| *i == 0 || i % 2 == 1)
            .map(|i| (i..(i + if i == 0 { 1 } else { 2 }).min(count)).collect())
            .collect(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageBox {
    pub page: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub boxes: Vec<PageBox>,
    pub width: f32,
    pub height: f32,
}

/// ページの置き場所。`sizes` は各ページの (幅, 高さ)（pt）。行は中央に揃え、行の高さは最も高いページ。
pub fn layout(mode: ViewMode, sizes: &[(f32, f32)], zoom: f32, current: usize) -> Layout {
    let z = clamp_zoom(zoom);
    let rows = rows(mode, sizes.len(), current);
    let row_w = |r: &Vec<usize>| {
        r.iter().map(|&p| sizes[p].0 * z).sum::<f32>() + GAP * (r.len().saturating_sub(1)) as f32
    };
    let width = rows.iter().map(row_w).fold(0.0, f32::max) + 2.0 * GAP;
    let mut boxes = Vec::new();
    let mut y = GAP;
    for r in &rows {
        let mut x = (width - row_w(r)) / 2.0;
        let h = r.iter().map(|&p| sizes[p].1 * z).fold(0.0, f32::max);
        for &p in r {
            let (pw, ph) = (sizes[p].0 * z, sizes[p].1 * z);
            boxes.push(PageBox {
                page: p,
                x,
                y: y + (h - ph) / 2.0,
                w: pw,
                h: ph,
            });
            x += pw + GAP;
        }
        y += h + GAP;
    }
    Layout {
        boxes,
        width,
        height: y,
    }
}

/// 見えているページ（`boxes` の添字の範囲）。`margin` は先読みの余白（px）。
pub fn visible(l: &Layout, scroll_y: f32, viewport_h: f32, margin: f32) -> Range<usize> {
    let (top, bottom) = (scroll_y - margin, scroll_y + viewport_h + margin);
    let hit = |b: &PageBox| b.y + b.h > top && b.y < bottom;
    let Some(first) = l.boxes.iter().position(hit) else {
        return 0..0;
    };
    let last = l.boxes.iter().rposition(hit).unwrap_or(first);
    first..last + 1
}

/// いま見ているページ: 見えている面積が最も大きいページ（同じなら若い番号）。
pub fn current_page(l: &Layout, scroll_y: f32, viewport_h: f32) -> Option<usize> {
    let area = |b: &PageBox| {
        let v = (b.y + b.h).min(scroll_y + viewport_h) - b.y.max(scroll_y);
        v.max(0.0) * b.w
    };
    let mut best: Option<(f32, usize)> = None;
    for b in &l.boxes {
        let a = area(b);
        if best.is_none_or(|(m, _)| a > m) {
            best = Some((a, b.page));
        }
    }
    best.map(|(_, p)| p)
}

/// スクロール量を内容と窓の大きさに収める（内容が小さいときは 0）。
pub fn clamp_scroll(v: f32, content: f32, viewport: f32) -> f32 {
    if !v.is_finite() {
        return 0.0;
    }
    v.clamp(0.0, (content - viewport).max(0.0))
}

/// ズームを変えたときのスクロール量（見ている場所を保つ）。
pub fn rescale_scroll(scroll: f32, old_zoom: f32, new_zoom: f32) -> f32 {
    if old_zoom > 0.0 {
        scroll * new_zoom / old_zoom
    } else {
        0.0
    }
}

fn target_row(mode: ViewMode, sizes: &[(f32, f32)], current: usize) -> Vec<usize> {
    let rs = rows(mode, sizes.len(), current);
    if mode == ViewMode::Continuous {
        // 連続は全ページのうち最も幅の広いものに合わせる。
        let widest = (0..sizes.len()).fold(None, |m: Option<usize>, i| match m {
            Some(j) if sizes[j].0 >= sizes[i].0 => m,
            _ => Some(i),
        });
        return widest.into_iter().collect();
    }
    rs.into_iter()
        .find(|r| r.contains(&current))
        .unwrap_or_default()
}

/// 幅に合わせる倍率（スクロールバーの分は呼び出し側が引く）。
pub fn fit_width(mode: ViewMode, viewport_w: f32, sizes: &[(f32, f32)], current: usize) -> f32 {
    let row = target_row(mode, sizes, current);
    let pts: f32 = row.iter().map(|&p| sizes[p].0).sum();
    if pts <= 0.0 {
        return 1.0;
    }
    let fixed = 2.0 * GAP + GAP * (row.len() - 1) as f32;
    clamp_zoom((viewport_w - fixed) / pts)
}

/// ページに合わせる倍率: 幅に合わせた倍率と、高さが収まる倍率の小さいほう。
pub fn fit_page(
    mode: ViewMode,
    viewport_w: f32,
    viewport_h: f32,
    sizes: &[(f32, f32)],
    current: usize,
) -> f32 {
    let row = target_row(mode, sizes, current);
    let h = row.iter().map(|&p| sizes[p].1).fold(0.0, f32::max);
    if h <= 0.0 {
        return 1.0;
    }
    let by_h = clamp_zoom((viewport_h - 2.0 * GAP) / h);
    fit_width(mode, viewport_w, sizes, current).min(by_h)
}

/// 描く倍率。画面の拡大率を掛け、1枚の画素数が上限を超えるなら下げる（超える分は引き伸ばして出す）。
pub fn render_scale(zoom: f32, dpr: f32, page_pts: (f32, f32), max_pixels: u64) -> f32 {
    let s = clamp_zoom(zoom) * dpr.clamp(1.0, 4.0);
    let px = f64::from(page_pts.0) * f64::from(page_pts.1) * f64::from(s) * f64::from(s);
    if px <= max_pixels as f64 || px <= 0.0 {
        return s;
    }
    s * ((max_pixels as f64 / px).sqrt() * 0.99) as f32
}

#[cfg(test)]
mod tests;
