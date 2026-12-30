//! 表のセルを canvas にじかに塗る（AC-032・AC-003）。セルごとに div を作ると、毎フレームの配置の計算（taffy）と
//! 重なりの順の登録（GPUI の BoundsTree）がセルの数だけ掛かる。見え方は前の div のまま:
//! 地 → 罫線 → データバー → 文字 → 枠線。位置は GPUI の配置と同じく機器の画素に丸める。
//!
//! 文字の並びは 100% の大きさで組み、拡大率は字形を置く位置と大きさに掛ける。拡大縮小のたびに全セルを
//! 組み直すと 1 コマが 30ms 近くになる（GPUI は並びを大きさごとに、前の 1 コマぶんだけ覚える）。
//!
//! 固定の区画ごとに層を分ける。層の中では四角が先・文字が後になるので、層を分けないと
//! 下の区画の文字が固定のセルの地の上に透ける。

use gpui::{
    App, BorderStyle, Bounds, ContentMask, Edges, FontStyle, FontWeight, Pixels, Point,
    SharedString, TextAlign, UnderlineStyle, Window, WrappedLine, fill, point, px, quad, size,
    underline_y_offset,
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
    // 罫線はマスの枠線の上に描く（中身の内側に描くと、右と下の細い線が枠線の下に隠れる）。
    // 縮小しても 1 画素より細くしない
    let edges = |window: &mut Window| {
        let thin = |v: f32| v.max(1.0 / scale);
        for e in &p.edges {
            let r = at(bounds.origin, e.x, e.y, thin(e.w), thin(e.h));
            window.paint_quad(fill(r, theme::rgb(e.color)));
        }
    };
    let inner = Bounds::from_corners(
        bounds.origin + point(near, near),
        bounds.bottom_right() - point(one, one),
    );
    window.paint_quad(fill(bounds, theme::rgb(p.bg)));
    window.with_content_mask(Some(ContentMask { bounds: inner }), |window| {
        let piece = |e: &Piece| at(inner.origin, e.x, e.y, e.w, e.h);
        if let Some(bar) = &p.bar {
            let mut c = theme::rgb(bar.color);
            c.a *= BAR_OPACITY;
            window.paint_quad(fill(piece(bar), c));
        }
        paint_text(p, inner, z, snap, window, cx);
    });
    // 選択中のマスは、選択の枠を手前にする
    if p.active {
        edges(window);
    }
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
    if !p.active {
        edges(window);
    }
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
    let mark = if p.mark {
        snap(crate::precision_ui::MARK_W * z)
    } else {
        px(0.0)
    };
    let width = (inner.size.width - pad - pad - mark).max(px(0.0));
    // 組む幅は右の枠 1px と左右の余白 4px を除いた 100% の幅（拡大中も同じ折り返し・同じ並びを使う）。
    let wrap = st.wrap.then(|| px((unzoom(p.w, z) - 9.0).max(0.0)));
    let line_height = snap(p.line_h);
    let (plain, dots) = crate::render_format::split_dots(&p.text);
    let text = SharedString::from(plain);
    let run = style.to_run(text.len());
    let Ok(lines) =
        window
            .text_system()
            .shape_text(text, px(unzoom(p.size, z)), &[run], wrap, None)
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
        if z == 1.0 {
            let _ = line.paint(at, line_height, align, Some(area), window, cx);
        } else {
            let style = style.underline.map(|u| UnderlineStyle {
                color: Some(style.color),
                ..u
            });
            paint_zoomed(line, at, width, line_height, align, z, p.fg, style, window);
        }
        at.y += line.size(line_height).height;
    }
    // 循環の点は数字の上に自分で描く（点のある数値は `fit_number` で 1 行に収まっている）。
    if let Some(line) = lines.first() {
        let layout = &line.unwrapped_layout;
        let ascent = layout.ascent * z;
        let baseline = (line_height - ascent - layout.descent * z) / 2.0 + ascent;
        let size = p.size;
        let d = px((size * 0.16).max(1.5));
        let left = area.origin.x + px(aligned_x(align, width.into(), (layout.width * z).into()));
        for i in dots {
            let mid = (layout.x_for_index(i) + layout.x_for_index(i + 1)) * (z / 2.0);
            let top = area.origin.y + baseline - px(size * 0.76) - d * 1.4;
            let dot = Bounds::new(point(left + mid - d / 2.0, top), gpui::size(d, d));
            window.paint_quad(fill(dot, theme::rgb(p.fg)).corner_radii(d / 2.0));
        }
    }
}

/// 画面の値 `v` を 100% の値に戻す。掛けて割った端数で並びを覚える鍵がぶれないよう 1/64 に丸める。
fn unzoom(v: f32, z: f32) -> f32 {
    (v / z * 64.0).round() / 64.0
}

/// 行の左端（`width` の中の寄せ）。
fn aligned_x(align: TextAlign, width: f32, line_width: f32) -> f32 {
    match align {
        TextAlign::Left => 0.0,
        TextAlign::Center => (width - line_width) / 2.0,
        TextAlign::Right => width - line_width,
    }
}

/// 100% で組んだ並びを `z` 倍して塗る（`gpui::WrappedLine::paint` の位置の決め方に合わせる）。
// mutants: untested — GPUI の Window に塗るだけ（寄せと大きさの戻しは unzoom・aligned_x でテスト済み）
#[allow(clippy::too_many_arguments)]
fn paint_zoomed(
    line: &WrappedLine,
    origin: Point<Pixels>,
    width: Pixels,
    line_height: Pixels,
    align: TextAlign,
    z: f32,
    fg: u32,
    underline: Option<UnderlineStyle>,
    window: &mut Window,
) {
    let layout = &line.unwrapped_layout;
    let (ascent, descent) = (layout.ascent * z, layout.descent * z);
    let baseline = (line_height - ascent - descent) / 2.0 + ascent;
    let color = theme::rgb(fg).into();
    let size = layout.font_size * z;
    // 折り返した各行の先頭の字の 100% での x。
    let starts: Vec<Pixels> = line
        .wrap_boundaries
        .iter()
        .map(|b| layout.runs[b.run_ix].glyphs[b.glyph_ix].position.x)
        .collect();
    let row_box = |row: usize| {
        let start = row.checked_sub(1).map_or(px(0.0), |i| starts[i]);
        let w = (starts.get(row).copied().unwrap_or(layout.width) - start) * z;
        let x = origin.x + px(aligned_x(align, width.into(), w.into()));
        (start, point(x, origin.y + line_height * row as f32), w)
    };
    let mut row = 0;
    let (mut start, mut at, _) = row_box(0);
    for (run_ix, run) in layout.runs.iter().enumerate() {
        for (glyph_ix, g) in run.glyphs.iter().enumerate() {
            let boundary = line.wrap_boundaries.get(row);
            if boundary.is_some_and(|b| b.run_ix == run_ix && b.glyph_ix == glyph_ix) {
                row += 1;
                (start, at, _) = row_box(row);
            }
            let o = at + point((g.position.x - start) * z, baseline + g.position.y * z);
            // 塗れない字形があってもほかは描く。
            let _ = if g.is_emoji {
                window.paint_emoji(o, run.font_id, g.id, size)
            } else {
                window.paint_glyph(o, run.font_id, g.id, size, color)
            };
        }
    }
    if let Some(u) = underline {
        let y = underline_y_offset(line_height, ascent, descent);
        for row in 0..=starts.len() {
            let (_, at, w) = row_box(row);
            window.paint_underline(point(at.x, at.y + y), w, &u);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unzoom_gives_the_same_key_at_every_zoom() {
        for i in 0..=150 {
            let z = 0.5 + i as f32 * 0.01;
            assert_eq!(unzoom(12.0 * z, z), 12.0);
            assert_eq!(unzoom(73.0 * z, z) - 9.0, 64.0);
        }
    }

    #[test]
    fn aligned_x_places_the_row() {
        assert_eq!(aligned_x(TextAlign::Left, 100.0, 40.0), 0.0);
        assert_eq!(aligned_x(TextAlign::Center, 100.0, 40.0), 30.0);
        assert_eq!(aligned_x(TextAlign::Right, 100.0, 40.0), 60.0);
    }
}
