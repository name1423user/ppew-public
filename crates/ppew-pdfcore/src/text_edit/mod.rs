//! 文字の編集の土台（PD-M1-6、POC-003）。hayro の解釈から文字の位置を取り、行と段落を推定する。
//!
//! 座標はページの左上が原点・下向きが正・単位は pt（回転したページは見た目の向き）。
//! 見た目で横倒し・逆さの行は、原点の周りに向きを戻した座標で持つ（[`TextLine::turn`]）。
//! 判定できない所（表・斜め・縦書き・重なり・Unicode が取れない文字）は [`EditUnit::SingleLine`] にする。
//! 限界（shortcut）: 上付き・下付きは別の行になり段落が切れる。段組は行の隙間で分けるだけで、
//! 段をまたぐ読み順は決めない。同じ大きさ・同じ間隔の「短い1行目＋本文」は1段落になる。

mod edit;
pub use edit::{
    Align, EditOutcome, EditResult, FONT_CHOICES, FontChoice, TextStyle, block_style, block_text,
    delete_range, edit_block, edit_block_checked, edit_block_reporting, edit_block_with_font,
    font_choices, replace_range, replace_text,
};

use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{Affine, Point, Rect, Shape};
use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, SoftMask, TransformExt, interpret_page,
};

use crate::load::{Limit, Limits, OpenError, guard};
use crate::render::{interpreter_settings, page_only_settings};

/// 1行単位の編集になるときに見せる文言（SPEC:149）。
pub const SINGLE_LINE_NOTICE: &str = "この部分は1行ずつの編集になります";

/// 送り幅が分からず、消した文字を不可視で残したときの文言（文字を取り出す道具には読める）。
pub const RESIDUE_NOTICE: &str = "消した文字の一部がファイルの中に残っています";

/// 編集の単位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditUnit {
    /// 段落として流し込み直せる。
    Paragraph,
    /// 判定できないので1行ずつ（[`SINGLE_LINE_NOTICE`]）。
    SingleLine,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    pub text: String,
    pub x0: f64,
    pub x1: f64,
    pub baseline: f64,
    pub font_size: f64,
    /// `text` の1文字ごとの左端と右端。分からない行（斜め・縦書きなど）は空。
    pub cells: Vec<(f64, f64)>,
    /// 見た目の文字の向き（時計回りに 0・90・180・270 度。90 は上から下へ読む）。
    /// `x0`・`x1`・`baseline`・`cells` は、この向きを 0 に戻した座標。
    pub turn: u16,
}

impl TextLine {
    /// 見た目の点を、この行の座標にする。
    pub fn to_line(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        match self.turn {
            90 => [y, -x],
            180 => [-x, -y],
            270 => [-y, x],
            _ => [x, y],
        }
    }

    /// この行の座標の矩形 `[x0,y0,x1,y1]` を見た目の矩形にする。
    pub fn display_rect(&self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
        match self.turn {
            90 => [-y1, x0, -y0, x1],
            180 => [-x1, -y1, -x0, -y0],
            270 => [y0, -x1, y1, -x0],
            _ => [x0, y0, x1, y1],
        }
    }

    /// 見た目の矩形をこの行の座標にする。
    pub fn rect_to_line(&self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
        let ([ax, ay], [bx, by]) = (self.to_line([x0, y0]), self.to_line([x1, y1]));
        [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)]
    }
}

/// 表示の向きを `turn` 度ぶん戻す変換（[`TextLine::to_line`] と同じ）。
fn unturn(turn: u16) -> Affine {
    Affine::new(match turn {
        90 => [0.0, -1.0, 1.0, 0.0, 0.0, 0.0],
        180 => [-1.0, 0.0, 0.0, -1.0, 0.0, 0.0],
        270 => [0.0, 1.0, -1.0, 0.0, 0.0, 0.0],
        _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextBlock {
    pub unit: EditUnit,
    pub lines: Vec<TextLine>,
}

struct G {
    text: String,
    x: f64,
    end: f64,
    y: f64,
    size: f64,
    unmapped: bool,
}

struct Collector {
    max_chars: usize,
    count: usize,
    over: bool,
    /// 見えない文字（描画モード 3 など）も集めるか。
    invisible: bool,
    /// [見える, 見えない] の、向き（0・90・180・270 度）ごと。混ぜると重なって行が崩れるので分けて持つ。
    glyphs: [[Vec<G>; 4]; 2],
    odd: [[Vec<TextLine>; 4]; 2],
}

impl<'a> Device<'a> for Collector {
    fn draw_path(&mut self, _: &hayro::kurbo::BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        let hidden = matches!(mode, DrawMode::Invisible);
        if (hidden && !self.invisible) || self.over {
            return;
        }
        let gl = run.glyphs();
        self.count += gl.len();
        if self.count > self.max_chars {
            self.over = true;
            return;
        }
        let vertical = !matches!(run.writing_mode(), WritingMode::Horizontal);
        let mut items = Vec::with_capacity(gl.len());
        let mut upright = !vertical;
        // 文字の送りの向き（最初の字で決める）。
        let turn: u16 = match gl.first() {
            Some(pg) if !vertical => {
                let [a, b, ..] = (props.transform * pg.transform()).as_coeffs();
                if b > a.abs() {
                    90
                } else if -b > a.abs() {
                    270
                } else if a < 0.0 {
                    180
                } else {
                    0
                }
            }
            _ => 0,
        };
        for pg in gl {
            let t: Affine = unturn(turn) * props.transform * pg.transform();
            let [a, b, c, d, e, f] = t.as_coeffs();
            // 傾けただけ（合成の斜体）の字は、縦の倍率が文字の大きさ。
            let italic = b == 0.0 && c.abs() < 0.25 * d.abs();
            let size = if italic { d.abs() } else { c.hypot(d) } * 1000.0;
            // mutants: untested — 大きさがちょうど 0.1 pt になる行列は作れない（0.1 Tf は丸めで 0.1 を超える）
            let big = size > 0.1;
            if !(size.is_finite() && big && e.is_finite() && f.is_finite()) {
                continue;
            }
            // 上下左右とも反っていない向き（y は下向きなので d < 0）だけを横書きとみなす。
            // mutants: equivalent — a = 0 なら b.abs() < 0.02 * a が偽なので a >= 0.0 と同じ
            let forward = a > 0.0;
            upright &= forward && d < 0.0 && b.abs() < 0.02 * a;
            let (text, unmapped) = match pg.as_unicode() {
                Some(BfString::Char(ch)) => (ch.to_string(), false),
                Some(BfString::String(s)) => (s, false),
                None => ("\u{FFFD}".to_string(), true),
            };
            // 次の字の原点までを幅とする。最後の字だけは輪郭の右端（空白は 0.25 em）。
            let origin = t * Point::ORIGIN;
            let right = match &**pg {
                Glyph::Outline(o) => {
                    let bb = (t * o.outline()).bounding_box();
                    if bb.is_finite() && bb.x1 > origin.x {
                        bb.x1
                    } else {
                        origin.x + size * 0.25
                    }
                }
                Glyph::Type3(_) => origin.x + size * 0.5,
            };
            items.push((
                G {
                    text,
                    x: origin.x,
                    end: right,
                    y: origin.y,
                    size,
                    unmapped,
                },
                t,
            ));
        }
        for i in 0..items.len().saturating_sub(1) {
            let next = items[i + 1].0.x;
            if next > items[i].0.x {
                items[i].0.end = next;
            }
        }
        let gs: Vec<G> = items.into_iter().map(|(g, _)| g).collect();
        if gs.is_empty() {
            return;
        }
        let side = usize::from(turn / 90);
        if upright {
            self.glyphs[usize::from(hidden)][side].extend(gs);
        } else {
            let x0 = gs.iter().map(|g| g.x).fold(f64::INFINITY, f64::min);
            let x1 = gs.iter().map(|g| g.end).fold(f64::NEG_INFINITY, f64::max);
            self.odd[usize::from(hidden)][side].push(TextLine {
                text: gs.iter().map(|g| g.text.as_str()).collect(),
                x0,
                x1,
                baseline: gs[0].y,
                font_size: gs[0].size,
                cells: Vec::new(),
                turn,
            });
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// 1ページの文字を、編集の単位ごとのまとまり（上から下・左から右の順）にして返す。
/// 見えない文字（OCR の層）は含めない（編集するブロック用）。上限（文字数・行数）を超えたら `TooLarge`。
pub fn page_text_blocks(
    pdf: &Pdf,
    index: usize,
    limits: &Limits,
) -> Result<Vec<TextBlock>, OpenError> {
    blocks_of(pdf, index, false, limits)
}

/// [`page_text_blocks`] に見えない文字（OCR の層）のブロックも足したもの（検索・文字の選択用。編集には使わない）。
pub fn page_text_blocks_with_invisible(
    pdf: &Pdf,
    index: usize,
    limits: &Limits,
) -> Result<Vec<TextBlock>, OpenError> {
    blocks_of(pdf, index, true, limits)
}

fn blocks_of(
    pdf: &Pdf,
    index: usize,
    invisible: bool,
    limits: &Limits,
) -> Result<Vec<TextBlock>, OpenError> {
    guard(|| {
        let page = pdf.pages().get(index).ok_or(OpenError::Invalid)?;
        let cache = InterpreterCache::new();
        let target = Rect::new(0.0, 0.0, f64::from(u16::MAX), f64::from(u16::MAX));
        // 編集用（`invisible` でない）は注釈の文字（記入欄の値など）を含めない。ページの内容に無いので直せない。
        let settings = match invisible {
            true => interpreter_settings(),
            false => page_only_settings(),
        };
        let mut ctx = Context::new(
            page.initial_transform(true).to_kurbo(),
            target,
            &cache,
            page.xref(),
            settings,
        );
        let mut c = Collector {
            max_chars: limits.max_text_chars,
            count: 0,
            over: false,
            invisible,
            glyphs: Default::default(),
            odd: Default::default(),
        };
        interpret_page(page, &mut ctx, &mut c);
        if c.over {
            return Err(OpenError::TooLarge(Limit::TextChars));
        }
        let mut blocks = Vec::new();
        for (sides, odds) in c.glyphs.into_iter().zip(c.odd) {
            for (turn, (gs, odd)) in (0u16..).step_by(90).zip(sides.into_iter().zip(odds)) {
                let mut found = blocks_from(gs, odd);
                for l in found.iter_mut().flat_map(|b| &mut b.lines) {
                    l.turn = turn;
                }
                blocks.extend(found);
            }
        }
        sort_blocks(&mut blocks);
        if blocks.iter().map(|b| b.lines.len()).sum::<usize>() > limits.max_text_lines {
            return Err(OpenError::TooLarge(Limit::TextLines));
        }
        Ok(blocks)
    })
}

fn blocks_from(mut gs: Vec<G>, odd: Vec<TextLine>) -> Vec<TextBlock> {
    gs.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut rows: Vec<Vec<G>> = Vec::new();
    for g in gs {
        match rows.last_mut() {
            Some(r)
                if r.last()
                    .is_some_and(|l| (g.y - l.y).abs() <= 0.3 * g.size.min(l.size)) =>
            {
                r.push(g)
            }
            _ => rows.push(vec![g]),
        }
    }
    let mut plain: Vec<TextLine> = Vec::new();
    let mut single: Vec<TextLine> = odd;
    for mut row in rows {
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        let mut frags: Vec<(Vec<G>, bool)> = Vec::new();
        for g in row {
            let split = match frags.last_mut() {
                Some((f, bad)) => {
                    let p = &f[f.len() - 1];
                    if g.x < p.end - 0.5 * p.size {
                        *bad = true; // 重なり
                    }
                    g.x - p.end > 2.0 * p.size.max(g.size)
                }
                None => true,
            };
            if split {
                frags.push((vec![g], false));
            } else if let Some((f, _)) = frags.last_mut() {
                f.push(g);
            }
        }
        let multi = frags.len() > 1;
        for (f, overlap) in frags {
            let bad = multi || overlap || f.iter().any(|g| g.unmapped);
            let line = line_of(&f);
            if bad {
                single.push(line)
            } else {
                plain.push(line)
            }
        }
    }
    let mut out: Vec<TextBlock> = group_paragraphs(plain)
        .into_iter()
        .map(|lines| TextBlock {
            unit: EditUnit::Paragraph,
            lines,
        })
        .chain(single.into_iter().map(|l| TextBlock {
            unit: EditUnit::SingleLine,
            lines: vec![l],
        }))
        .collect();
    sort_blocks(&mut out);
    out
}

/// 向きごとに、その向きで上から下・左から右の順。
fn sort_blocks(blocks: &mut [TextBlock]) {
    blocks.sort_by(|a, b| {
        let (p, q) = (&a.lines[0], &b.lines[0]);
        p.turn
            .cmp(&q.turn)
            .then(p.baseline.total_cmp(&q.baseline))
            .then(p.x0.total_cmp(&q.x0))
    });
}

fn line_of(f: &[G]) -> TextLine {
    let mut text = String::new();
    let mut cells = Vec::new();
    let mut prev: Option<&G> = None;
    for g in f {
        if let Some(p) = prev
            && g.x - p.end > 0.25 * p.size
            && !text.ends_with(' ')
            && !g.text.starts_with(' ')
        {
            text.push(' ');
            cells.push((p.end, g.x));
        }
        text.push_str(&g.text);
        // 合字などは字の幅を文字数で分ける。
        let n = g.text.chars().count();
        let w = (g.end - g.x) / n as f64;
        cells.extend((0..n).map(|i| (g.x + w * i as f64, g.x + w * (i + 1) as f64)));
        prev = Some(g);
    }
    TextLine {
        text,
        cells,
        x0: f.iter().map(|g| g.x).fold(f64::INFINITY, f64::min),
        x1: f.iter().map(|g| g.end).fold(f64::NEG_INFINITY, f64::max),
        baseline: f.iter().map(|g| g.y).sum::<f64>() / f.len() as f64,
        font_size: f.iter().map(|g| g.size).fold(0.0, f64::max),
        turn: 0,
    }
}

/// 上から下に並んだ（`baseline` 昇順）横書きの行を段落に分ける。
/// 続くのは、大きさが同じ・行の間隔が 0.8〜1.8 倍・間隔が揃う・左がそろう（1行目だけ字下げ可）・
/// 前の行が右端まで届いている（短い行は段落の終わり）とき。
pub fn group_paragraphs(mut lines: Vec<TextLine>) -> Vec<Vec<TextLine>> {
    lines.sort_by(|a, b| {
        a.baseline
            .total_cmp(&b.baseline)
            .then(a.x0.total_cmp(&b.x0))
    });
    let mut groups: Vec<Vec<TextLine>> = Vec::new();
    for l in lines {
        match groups.last_mut() {
            Some(g) if continues(g, &l) => g.push(l),
            _ => groups.push(vec![l]),
        }
    }
    groups
}

fn continues(g: &[TextLine], l: &TextLine) -> bool {
    let Some(prev) = g.last() else { return false };
    let size = prev.font_size;
    let gap = l.baseline - prev.baseline;
    if (l.font_size - size).abs() > 0.05 * size || gap < 0.8 * size || gap > 1.8 * size {
        return false;
    }
    if l.x0 > prev.x1 {
        return false;
    }
    let left_ok = match g.get(1) {
        Some(body) => {
            let gap0 = body.baseline - g[0].baseline;
            (gap - gap0).abs() <= 0.15 * gap0 && (l.x0 - body.x0).abs() <= 0.5 * size
        }
        None => (l.x0 - prev.x0).abs() <= 3.0 * size,
    };
    let edge = g.iter().map(|x| x.x1).fold(f64::NEG_INFINITY, f64::max);
    (left_ok && prev.x1 >= edge - 3.0 * size) || aligned(g, l)
}

/// 中央・右揃えで折り返した段落の続きか。短い行の積み重ね（日付・氏名など）はまとめないよう、
/// 前の行が長く（大きさの 10 倍以上）いちばん長い行に近いときだけ。
fn aligned(g: &[TextLine], l: &TextLine) -> bool {
    let Some(prev) = g.last() else { return false };
    let size = prev.font_size;
    let width = |x: &TextLine| x.x1 - x.x0;
    let widest = g.iter().map(width).fold(0.0, f64::max);
    if width(prev) < 10.0 * size
        || width(prev) < widest - 3.0 * size
        || (l.x0 - prev.x0).abs() <= 0.5 * size
    {
        return false;
    }
    if let [first, second, ..] = g {
        let gap0 = second.baseline - first.baseline;
        if (l.baseline - prev.baseline - gap0).abs() > 0.15 * gap0 {
            return false;
        }
    }
    let all =
        |tol: f64, f: fn(&TextLine) -> f64| g.iter().all(|x| (f(x) - f(l)).abs() <= tol * size);
    all(0.35, |x| (x.x0 + x.x1) / 2.0) || (l.x0 - prev.x0).abs() > 4.0 * size && all(0.4, |x| x.x1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(x: f64, end: f64, y: f64, text: &str) -> G {
        G {
            text: text.into(),
            x,
            end,
            y,
            size: 10.0,
            unmapped: false,
        }
    }

    fn shape(gs: Vec<G>) -> Vec<(EditUnit, String)> {
        blocks_from(gs, Vec::new())
            .into_iter()
            .map(|b| {
                let t: Vec<&str> = b.lines.iter().map(|l| l.text.as_str()).collect();
                (b.unit, t.join("/"))
            })
            .collect()
    }

    #[test]
    fn blocks_from_rows_overlap_and_gaps() {
        use EditUnit::{Paragraph as P, SingleLine as S};
        let two = |a: G, b: G| shape(vec![a, b]);
        let a = || g(0.0, 10.0, 100.0, "a");
        // 同じ行とみなす高さの差は大きさの 0.3 倍まで。
        assert_eq!(two(a(), g(10.0, 20.0, 102.9, "b")), [(P, "ab".to_string())]);
        assert_eq!(two(a(), g(10.0, 20.0, 103.5, "b")).len(), 2);
        // 重なりは前の字の右端から半分を超えて戻ったとき。
        assert_eq!(two(a(), g(5.0, 15.0, 100.0, "b")), [(P, "ab".to_string())]);
        assert_eq!(two(a(), g(4.9, 15.0, 100.0, "b")), [(S, "ab".to_string())]);
        assert_eq!(two(a(), g(7.0, 17.0, 100.0, "b")), [(P, "ab".to_string())]);
        // 大きさの 2 倍を超える隙間で分ける。
        assert_eq!(
            two(a(), g(30.0, 40.0, 100.0, "b")),
            [(P, "a b".to_string())]
        );
        assert_eq!(
            two(a(), g(30.5, 40.0, 100.0, "b")),
            [(S, "a".to_string()), (S, "b".to_string())]
        );
    }

    #[test]
    fn line_of_inserts_spaces_past_a_quarter_em() {
        let text = |x: f64, first: &str, next: &str| {
            line_of(&[g(90.0, 100.0, 0.0, first), g(x, x + 10.0, 0.0, next)]).text
        };
        assert_eq!(text(102.5, "a", "b"), "ab");
        assert_eq!(text(103.0, "a", "b"), "a b");
        assert_eq!(text(101.0, "a", "b"), "ab");
        assert_eq!(text(103.0, "a ", "b"), "a b");
        assert_eq!(text(103.0, "a", " b"), "a b");
    }

    fn line(x0: f64, x1: f64, baseline: f64, font_size: f64) -> TextLine {
        TextLine {
            turn: 0,
            cells: Vec::new(),
            text: String::new(),
            x0,
            x1,
            baseline,
            font_size,
        }
    }

    #[test]
    fn continues_second_line_boundaries() {
        let ok = |size: f64, l: TextLine| continues(&[line(0.0, 20.0, 0.0, size)], &l);
        // 大きさの差は 5% まで。
        assert!(ok(20.0, line(0.0, 20.0, 24.0, 21.0)));
        assert!(ok(20.0, line(0.0, 20.0, 24.0, 20.5)));
        assert!(!ok(20.0, line(0.0, 20.0, 24.0, 21.5)));
        // 行の間隔は 0.8〜1.8 倍。
        for (gap, want) in [
            (5.0, false),
            (7.0, false),
            (8.0, true),
            (9.0, true),
            (18.0, true),
            (19.0, false),
        ] {
            assert_eq!(ok(10.0, line(0.0, 20.0, gap, 10.0)), want, "{gap}");
        }
        // 前の行の右端より右から始まる行は続かない。
        assert!(ok(10.0, line(20.0, 40.0, 12.0, 10.0)));
        assert!(!ok(10.0, line(21.0, 40.0, 12.0, 10.0)));
        // 1行目の字下げは大きさの 3 倍まで。
        let far = continues(
            &[line(100.0, 300.0, 0.0, 10.0)],
            &line(140.0, 300.0, 12.0, 10.0),
        );
        assert!(!far);
    }

    #[test]
    fn continues_third_line_boundaries() {
        // 本文は左 100・間隔 10・大きさ 10。
        let g = [
            line(100.0, 200.0, 0.0, 10.0),
            line(100.0, 200.0, 10.0, 10.0),
        ];
        for (x0, gap, want) in [
            (100.0, 10.0, true),
            (100.0, 11.0, true),
            (100.0, 12.0, false),
            (103.0, 10.0, true),
            (108.0, 10.0, false),
            (110.0, 10.0, false),
        ] {
            let l = line(x0, 200.0, 10.0 + gap, 10.0);
            assert_eq!(continues(&g, &l), want, "{x0} {gap}");
        }
    }
}
