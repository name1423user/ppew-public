//! 表のセルを canvas にじかに塗る（AC-032・AC-003）。セルごとに div を作ると、毎フレームの配置の計算（taffy）と
//! 重なりの順の登録（GPUI の BoundsTree）がセルの数だけ掛かる。見え方は前の div のまま:
//! 地 → 罫線 → データバー → 文字 → 枠線。位置は GPUI の配置と同じく機器の画素に丸める。
//!
//! 固定の区画ごとに層を分ける。層の中では四角が先・文字が後になるので、層を分けないと
//! 下の区画の文字が固定のセルの地の上に透ける。

use gpui::{
    App, BorderStyle, Bounds, ContentMask, Edges, FontStyle, FontWeight, Pixels, Point,
    SharedString, TextAlign, UnderlineStyle, Window, fill, point, px, quad, size,
};

use crate::render_format::Align;
use crate::sheet_view::{CellPlan, Piece};
use crate::theme;

/// データバーの濃さ。
pub const BAR_OPACITY: f32 = 0.6;

/// `cells`（描く順）を `origin`（表の左上のウィンドウ内座標）から塗る。`area` は表の全体、`z` は拡大率、
/// `frozen` は固定した行・列の数。
// mutants: untested — GPUI の Window に塗るだけ（座標・順は plan_grid でテスト済み）
pub fn paint(
    cells: &[CellPlan],
    area: Bounds<Pixels>,
    z: f32,
    frozen: (usize, usize),
    window: &mut Window,
    cx: &mut App,
) {
    let block = |p: &CellPlan| (p.at.0 < frozen.0, p.at.1 < frozen.1);
    for cells in cells.chunk_by(|a, b| block(a) == block(b)) {
        window.paint_layer(area, |window| {
            for p in cells {
                paint_cell(p, area.origin, z, window, cx);
            }
        });
    }
}

// mutants: untested — GPUI の Window に塗るだけ
fn paint_cell(p: &CellPlan, origin: Point<Pixels>, z: f32, window: &mut Window, cx: &mut App) {
    let scale = window.scale_factor();
    // 0.5 は 0 の側へ丸める（GPUI の round_half_toward_zero と同じ）。
    let snap = |v: f32| px((v * scale).abs().mul_add(1.0, -0.5).ceil().copysign(v) / scale);
    let at = |o: Point<Pixels>, x: f32, y: f32, w: f32, h: f32| {
        Bounds::new(o + point(snap(x), snap(y)), size(snap(w), snap(h)))
    };
    let bounds = at(origin, p.left, p.top, p.w, p.h);
    if !bounds.intersects(&window.content_mask().bounds) {
        return;
    }
    // 選択中のセルは四辺、ほかは右と下の 1px。中身は枠の内側で切る。
    let one = snap(1.0);
    let (near, color) = if p.active {
        (one, theme::rgb(theme::CELL_SELECT))
    } else {
        (px(0.0), theme::GRID_LINE)
    };
    let inner = Bounds::from_corners(
        bounds.origin + point(near, near),
        bounds.bottom_right() - point(one, one),
    );
    window.paint_quad(fill(bounds, theme::rgb(p.bg)));
    window.with_content_mask(Some(ContentMask { bounds: inner }), |window| {
        let piece = |e: &Piece| at(inner.origin, e.x, e.y, e.w, e.h);
        for e in &p.edges {
            window.paint_quad(fill(piece(e), theme::rgb(e.color)));
        }
        if let Some(bar) = &p.bar {
            let mut c = theme::rgb(bar.color);
            c.a *= BAR_OPACITY;
            window.paint_quad(fill(piece(bar), c));
        }
        paint_text(p, inner, z, snap, window, cx);
    });
    let mut under = color;
    under.a = 0.0;
    window.paint_quad(quad(
        bounds,
        px(0.0),
        under,
        Edges {
            top: near,
            right: one,
            bottom: one,
            left: near,
        },
        color,
        BorderStyle::default(),
    ));
}

// mutants: untested — GPUI の Window に文字を塗るだけ
fn paint_text(
    p: &CellPlan,
    inner: Bounds<Pixels>,
    z: f32,
    snap: impl Fn(f32) -> Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    if p.text.is_empty() {
        return;
    }
    let st = &p.style;
    let mut style = window.text_style();
    style.color = theme::rgb(p.fg).into();
    if let Some(f) = &st.font {
        ppew_ui::canvas::paint::ensure_font(f, window.text_system());
        style.font_family = SharedString::from(f.clone());
    }
    if st.bold {
        style.font_weight = FontWeight::BOLD;
    }
    if st.italic {
        style.font_style = FontStyle::Italic;
    }
    if st.underline {
        style.underline = Some(UnderlineStyle {
            thickness: px(1.0),
            ..Default::default()
        });
    }
    let pad = snap(4.0 * z);
    let width = (inner.size.width - pad - pad).max(px(0.0));
    let line_height = snap(p.line_h);
    let text = SharedString::from(p.text.clone());
    let run = style.to_run(text.len());
    let Ok(lines) =
        window
            .text_system()
            .shape_text(text, px(p.size), &[run], st.wrap.then_some(width), None)
    else {
        return;
    };
    let align = match p.align {
        Align::Left => TextAlign::Left,
        Align::Center => TextAlign::Center,
        Align::Right => TextAlign::Right,
    };
    let area = Bounds::new(
        inner.origin + point(pad, snap(p.text_top)),
        size(width, inner.size.height),
    );
    let mut at = area.origin;
    for line in &lines {
        // 塗れない字形があってもほかのセルは描く（div の文字と同じ扱い）。
        let _ = line.paint(at, line_height, align, Some(area), window, cx);
        at.y += line.size(line_height).height;
    }
}
