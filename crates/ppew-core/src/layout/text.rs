//! 文字の配置（parley）。段落ごとに parley の `Layout` を作り、上から積む。

use std::borrow::Cow;

use parley::{
    Affinity, Alignment, AlignmentOptions, Cluster, Cursor, FontFamily, FontFamilyName, FontStyle,
    FontWeight, IndentOptions, Layout, LineHeight, OverflowWrap, PositionedLayoutItem,
    StyleProperty, TextWrapMode,
};

use crate::display_list::{DisplayItem, Glyph, Paint, Point, Size};
use crate::model::{Align, AutoFit, Bullet, Paragraph, RunProps, TextBody, VerticalAnchor};

use super::{BUNDLED_FAMILY, Builder, FontSystem, Ink, geometry, pt};

/// 1つの段落の配置結果。
pub(crate) struct Para {
    pub(crate) layout: Layout<Ink>,
    pub(crate) text: String,
    /// 段落の左端（余白の内側の左端から）。
    pub(crate) x: f32,
    space_before: f32,
    pub(crate) space_after: f32,
    pub(crate) height: f32,
    bullet: Option<(Layout<Ink>, String, f32)>,
}

/// 文字の枠（図形の左上が原点、大きさ `size`）に `body` を配置して描画命令を足す。
pub(crate) fn layout_text(b: &mut Builder, fonts: &mut FontSystem, body: &TextBody, size: Size) {
    let placed = place(fonts, body, size);
    for (p, &y) in placed.paras.iter().zip(&placed.tops) {
        // 文字の無い段落の記号は描かない（字下げと高さは記号があるときのまま）。
        if let Some((layout, text, bx)) = p.bullet.as_ref().filter(|_| !p.text.is_empty()) {
            // 箇条書きの記号は1行目の基準線にそろえる。
            let first =
                |lay: &Layout<Ink>| lay.lines().next().map_or(0.0, |ln| ln.metrics().baseline);
            let dy = first(&p.layout) - first(layout);
            emit(
                b,
                layout,
                text,
                Point {
                    x: placed.left + bx,
                    y: y + dy,
                },
            );
        }
        emit(
            b,
            &p.layout,
            &p.text,
            Point {
                x: placed.left + p.x,
                y,
            },
        );
    }
}

/// 配置済みの文字の枠。段落ごとの配置と、各段落の上端（枠の座標）を持つ。
pub(crate) struct Placed {
    pub(crate) paras: Vec<Para>,
    pub(crate) tops: Vec<f32>,
    /// 左の余白（段落の `x` に足すと枠の座標）。
    pub(crate) left: f32,
}

/// 文字の枠に `body` を配置する（描画と、カーソル・当たり判定の両方がこれを使う）。
pub(crate) fn place(fonts: &mut FontSystem, body: &TextBody, size: Size) -> Placed {
    let [l, t, r, btm] = body.insets.map(pt);
    let inner_w = (size.width - l - r).max(0.0);
    let inner_h = (size.height - t - btm).max(0.0);
    let (scale, spacing_cut) = match body.autofit {
        AutoFit::Shrink {
            font_scale,
            line_spacing_reduction,
        } => (
            if font_scale > 0.0 {
                font_scale.min(1.0)
            } else {
                1.0
            },
            line_spacing_reduction.clamp(0.0, 1.0),
        ),
        _ => (1.0, 0.0),
    };

    let mut numbers = Numbering::default();
    let paras: Vec<Para> = body
        .paragraphs
        .iter()
        .map(|p| {
            // 文字の無い段落は番号を進めない（PowerPoint と同じ）。
            let empty = p.runs.iter().all(|r| r.text.is_empty());
            let label = if empty && p.bullet.is_some() {
                numbers.clone().label(p)
            } else {
                numbers.label(p)
            };
            paragraph(fonts, p, label, inner_w, body.wrap, scale, spacing_cut)
        })
        .collect();

    let total: f32 = paras
        .iter()
        .map(|p| p.space_before + p.height + p.space_after)
        .sum();
    let mut y = t + match body.anchor {
        VerticalAnchor::Top => 0.0,
        VerticalAnchor::Middle => (inner_h - total) / 2.0,
        VerticalAnchor::Bottom => inner_h - total,
    };
    let mut tops = Vec::with_capacity(paras.len());
    for p in &paras {
        y += p.space_before;
        tops.push(y);
        y += p.height + p.space_after;
    }
    Placed {
        paras,
        tops,
        left: l,
    }
}

fn family_list(fonts: &mut FontSystem, props: &RunProps) -> FontFamily<'static> {
    let latin = fonts.resolve_family(&props.latin_font);
    let ea = fonts.resolve_family(&props.east_asian_font);
    // 欧文 → 和文 → 同梱の順。1文字ずつ、持っている最初のフォントが使われる。
    FontFamily::List(Cow::Owned(vec![
        FontFamilyName::Named(Cow::Owned(latin)),
        FontFamilyName::Named(Cow::Owned(ea)),
        FontFamilyName::Named(Cow::Borrowed(BUNDLED_FAMILY)),
    ]))
}

/// 既定のタブ位置の間隔（ポイント）。
const TAB_STOP: f32 = 72.0;

/// 上付き・下付きの文字の大きさ（PowerPoint の見た目に近い値）。
const SCRIPT_SCALE: f32 = 2.0 / 3.0;

fn run_styles(
    fonts: &mut FontSystem,
    props: &RunProps,
    scale: f32,
) -> Vec<StyleProperty<'static, Ink>> {
    vec![
        StyleProperty::FontFamily(family_list(fonts, props)),
        StyleProperty::FontSize(
            props.size as f32 / 100.0
                * scale
                * if props.baseline == 0 {
                    1.0
                } else {
                    SCRIPT_SCALE
                },
        ),
        StyleProperty::FontWeight(if props.bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        }),
        StyleProperty::FontStyle(if props.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        }),
        StyleProperty::Underline(props.underline),
        StyleProperty::Strikethrough(props.strike),
        StyleProperty::Brush(Ink {
            color: props.color,
            // 元の大きさに対する割合だけ上げる（下げる）
            raise: props.baseline as f32 / 100_000.0 * (props.size as f32 / 100.0) * scale,
        }),
    ]
}

#[allow(clippy::too_many_arguments)]
fn build(
    fonts: &mut FontSystem,
    text: &str,
    default: &RunProps,
    runs: &[(std::ops::Range<usize>, &RunProps)],
    scale: f32,
    line_height: LineHeight,
    wrap: bool,
    tabs: &[(usize, f32)],
) -> Layout<Ink> {
    let defaults = run_styles(fonts, default, scale);
    let ranged: Vec<_> = runs
        .iter()
        .map(|(range, props)| (range.clone(), run_styles(fonts, props, scale)))
        .collect();
    let FontSystem {
        font_cx, layout_cx, ..
    } = fonts;
    let mut builder = layout_cx.ranged_builder(font_cx, text, 1.0, false);
    for s in defaults {
        builder.push_default(s);
    }
    builder.push_default(StyleProperty::LineHeight(line_height));
    // 枠より長い語は途中で折る（PowerPoint と同じ）。表のセルでは隣に隠れない。
    builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
    if !wrap {
        builder.push_default(StyleProperty::TextWrapMode(TextWrapMode::NoWrap));
    }
    for (range, styles) in ranged {
        for s in styles {
            builder.push(s, range.clone());
        }
    }
    for &(at, extra) in tabs {
        builder.push(StyleProperty::LetterSpacing(extra), at..at + 1);
    }
    builder.build(text)
}

fn paragraph(
    fonts: &mut FontSystem,
    p: &Paragraph,
    label: Option<String>,
    inner_w: f32,
    wrap: bool,
    scale: f32,
    spacing_cut: f32,
) -> Para {
    let mut text = String::new();
    let mut runs = Vec::with_capacity(p.runs.len());
    for run in &p.runs {
        let start = text.len();
        text.push_str(&run.text);
        runs.push((start..text.len(), &run.props));
    }
    let spacing = if p.line_spacing > 0.0 {
        p.line_spacing
    } else {
        1.0
    };
    // 固定値の行間があれば倍率より優先する。
    let line_height = match p.line_spacing_points {
        Some(h) => LineHeight::Absolute(pt(h) * scale),
        None => LineHeight::MetricsRelative((spacing - spacing_cut).max(0.1)),
    };
    let first_props = p.runs.first().map_or(&p.end_props, |r| &r.props);

    let margin = pt(p.margin_left);
    let indent = pt(p.indent);
    let bullet = label.map(|label| {
        let mut lay = build(
            fonts,
            &label,
            first_props,
            &[],
            scale,
            line_height,
            false,
            &[],
        );
        lay.break_all_lines(None);
        let w = lay.width();
        (lay, label, w)
    });
    // OOXML: 記号は marL+indent に置き、本文は marL から（indent が負＝ぶら下げのとき）。
    let first_line = match &bullet {
        Some((_, _, w)) if indent >= 0.0 => indent + w,
        Some(_) => 0.0,
        None => indent,
    };

    // 固定値の行間では、土台の書式の大きさが文字と違うと行が指定より高くなる。
    let base = match p.line_spacing_points {
        Some(_) => first_props,
        None => &p.end_props,
    };
    let align = match p.align {
        Align::Left => Alignment::Left,
        Align::Center => Alignment::Center,
        Align::Right => Alignment::Right,
        Align::Justify => Alignment::Justify,
    };
    let wrap_w = (inner_w - margin).max(0.0);
    // タブは字形が無いと豆腐になるので空白で配置し、次のタブ位置まで字間を足す（バイト位置は変わらない）。
    let shaped = text.replace('\t', " ");
    let mut tabs: Vec<(usize, f32)> = Vec::new();
    let mut pending = text
        .match_indices('\t')
        .map(|(i, _)| i)
        // shortcut: 中央・右揃えと33個目からのタブは、空白1つ分だけ。
        .filter(|_| matches!(p.align, Align::Left | Align::Justify))
        .take(32);
    let layout = loop {
        let mut layout = build(fonts, &shaped, base, &runs, scale, line_height, wrap, &tabs);
        layout.set_text_indent(first_line, IndentOptions::default());
        layout.set_alignment(align, AlignmentOptions::default());
        layout.break_all_lines(Some(wrap_w));
        let Some(at) = pending.next() else {
            break layout;
        };
        let x = margin
            + Cursor::from_byte_index(&layout, at, Affinity::Downstream)
                .geometry(&layout, 1.0)
                .x0 as f32;
        let space = Cluster::from_byte_index(&layout, at).map_or(0.0, |c| c.advance());
        // shortcut: 段落ごとのタブ位置（`a:tabLst`）は持たず、PowerPoint の既定の1インチ刻み。
        let stop = ((x / TAB_STOP + 0.001).floor() + 1.0) * TAB_STOP;
        tabs.push((at, stop - x - space));
    };

    // 中央・右揃えでは、記号も1行目の本文と一緒に寄せる。
    let shift = layout
        .lines()
        .next()
        .and_then(|line| {
            line.items().find_map(|i| match i {
                PositionedLayoutItem::GlyphRun(gr) => Some(gr.offset()),
                _ => None,
            })
        })
        .filter(|_| matches!(p.align, Align::Center | Align::Right))
        .map_or(0.0, |x| x - first_line);
    // 空の段落も parley が末尾の書式で1行分の高さを取る。
    let height = layout.height();
    Para {
        layout,
        text,
        x: margin,
        space_before: pt(p.space_before),
        space_after: pt(p.space_after),
        height,
        bullet: bullet.map(|(lay, s, _)| (lay, s, margin + indent + shift)),
    }
}

/// 配置済みの段落を `Glyphs`（と下線）にする。`origin` は段落の左上。
fn emit(b: &mut Builder, layout: &Layout<Ink>, text: &str, origin: Point) {
    for line in layout.lines() {
        let mut clusters: Option<(usize, _)> = None;
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(gr) = item else {
                continue;
            };
            let run = gr.run();
            if clusters.as_ref().map(|(i, _)| *i) != Some(run.index()) {
                clusters = Some((run.index(), run.visual_clusters().peekable()));
            }
            let positioned: Vec<_> = gr.positioned_glyphs().collect();
            if positioned.is_empty() {
                continue;
            }
            // 各グリフが表す文字の範囲を、同じ順に並ぶクラスターから取る。
            let mut ranges: Vec<std::ops::Range<usize>> = Vec::with_capacity(positioned.len());
            if let Some((_, it)) = clusters.as_mut() {
                // 最後のグリフの後に続く、グリフを持たないクラスター（"ffi" の合字の "fi" など）も取り込む。
                // 同じランの次のグリフの塊（色違いなど）の分は残す。
                while let Some(c) =
                    it.next_if(|c| ranges.len() < positioned.len() || c.glyphs().next().is_none())
                {
                    let r = c.text_range();
                    match c.glyphs().count() {
                        // 合字の続きなど、グリフを持たないクラスターは直前のグリフの範囲に含める。
                        0 => {
                            if let Some(last) = ranges.last_mut() {
                                last.start = last.start.min(r.start);
                                last.end = last.end.max(r.end);
                            }
                        }
                        n => ranges.extend(std::iter::repeat_n(r, n)),
                    }
                }
            }
            let fallback = run.text_range();
            ranges.resize(positioned.len(), fallback.end..fallback.end);
            let start = ranges
                .iter()
                .map(|r| r.start)
                .min()
                .unwrap_or(fallback.start);
            let end = ranges.iter().map(|r| r.end).max().unwrap_or(fallback.end);
            let slice = text.get(start..end).unwrap_or_default().to_string();

            let style = gr.style();
            let origin = Point {
                x: origin.x,
                y: origin.y - style.brush.raise,
            };
            let font = run.font();
            let data = font.data.clone();
            let font_id = b.font(data, font.index);
            let synthesis = run.synthesis();
            b.push(DisplayItem::Glyphs {
                variations: synthesis
                    .variation_settings()
                    .iter()
                    .map(|(tag, value)| (tag.to_be_bytes(), *value))
                    .collect(),
                synthetic_bold: synthesis.embolden(),
                skew: synthesis.skew(),
                font: font_id,
                size: run.font_size(),
                color: style.brush.color,
                origin,
                text: slice,
                glyphs: positioned
                    .iter()
                    .zip(ranges)
                    .map(|(g, r)| Glyph {
                        id: g.id,
                        x: g.x,
                        y: g.y,
                        advance: g.advance,
                        text_range: r.start - start..r.end - start,
                    })
                    .collect(),
            });
            let m = run.font_metrics();
            let under = style
                .underline
                .as_ref()
                .map(|d| (d, m.underline_offset, m.underline_size));
            let strike = style
                .strikethrough
                .as_ref()
                .map(|d| (d, m.strikethrough_offset, m.strikethrough_size));
            for (deco, offset, size) in under.into_iter().chain(strike) {
                let size = deco.size.unwrap_or(size).max(0.5);
                let top = gr.baseline() - deco.offset.unwrap_or(offset);
                let mut path = geometry::rect(gr.advance(), size);
                for el in &mut path.0 {
                    translate(el, origin.x + gr.offset(), origin.y + top);
                }
                b.push(DisplayItem::Fill {
                    path,
                    paint: Paint::Solid(deco.brush.color),
                });
            }
        }
    }
}

fn translate(el: &mut crate::display_list::PathEl, dx: f32, dy: f32) {
    use crate::display_list::PathEl;
    let mv = |p: &mut Point| {
        p.x += dx;
        p.y += dy;
    };
    match el {
        PathEl::MoveTo(a) | PathEl::LineTo(a) => mv(a),
        PathEl::QuadTo(a, c) => {
            mv(a);
            mv(c);
        }
        PathEl::CubicTo(a, c, d) => {
            mv(a);
            mv(c);
            mv(d);
        }
        PathEl::Close => {}
    }
}

/// 箇条書きの記号と番号を決める。番号は同じ種類・同じ段落レベルが続く間だけ数える。
#[derive(Clone, Default)]
struct Numbering {
    current: Option<(String, u8, u32)>,
}

impl Numbering {
    fn label(&mut self, p: &Paragraph) -> Option<String> {
        match &p.bullet {
            Some(Bullet::Char(c)) => {
                self.current = None;
                Some(c.clone())
            }
            Some(Bullet::AutoNumber { scheme, start_at }) => {
                let n = match &self.current {
                    Some((s, lv, n)) if s == scheme && *lv == p.level => n + 1,
                    _ => (*start_at).max(1),
                };
                self.current = Some((scheme.clone(), p.level, n));
                Some(number_label(scheme, n))
            }
            None => {
                if p.level == 0 {
                    self.current = None;
                }
                None
            }
        }
    }
}

/// shortcut: 数字・英字の番号だけ（ローマ数字・丸数字などは数字で代用）。見本で出たら足す。
fn number_label(scheme: &str, n: u32) -> String {
    let body = if scheme.starts_with("alphaLc") || scheme.starts_with("alphaUc") {
        let mut s = String::new();
        let mut k = n;
        while k > 0 {
            k -= 1;
            s.insert(0, char::from(b'a' + (k % 26) as u8));
            k /= 26;
        }
        if scheme.starts_with("alphaUc") {
            s.make_ascii_uppercase();
        }
        s
    } else {
        n.to_string()
    };
    if scheme.ends_with("ParenBoth") {
        format!("({body})")
    } else if scheme.ends_with("ParenR") {
        format!("{body})")
    } else if scheme.ends_with("Plain") {
        body
    } else {
        format!("{body}.")
    }
}
