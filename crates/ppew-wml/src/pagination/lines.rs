//! 段落を行に分ける（WR-M1-4a・4b）。

use ppew_core::display_list::Blob;
use ppew_core::layout::bundled;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use parley::fontique::Synthesis;
use parley::{
    FontContext, FontFamily, FontFamilyName, FontStyle, FontWeight, IndentOptions, LayoutContext,
    LineBreak, OverflowWrap, StyleProperty,
};

use super::faces::{face_id, family_stack, sources};
use crate::model::{Align, Run, TabAlign, VertAlign};
use ppew_core::display_list::Glyph;
use ppew_core::model::Color;

/// 上付き・下付きの字の縮小率と、ベースラインからのずれ（元の大きさに対する比、下が正）。
/// shortcut: フォントの OS/2 の値は読まず固定。上付き・下付きだけの行は行の高さも縮む。
const VERT_SCALE: f32 = 0.65;
const SUPER_RISE: f32 = -0.35;
const SUB_RISE: f32 = 0.14;

/// ランの大きさ（半ポイント）。無ければ段落の大きさ。
fn base_size(r: &Run, default_pt: f32) -> f32 {
    r.size.map_or(default_pt, |h| h as f32 / 2.0)
}

/// 描く大きさ（上付き・下付きは縮める）。
fn run_size(r: &Run, default_pt: f32) -> f32 {
    base_size(r, default_pt) * r.vert_align.map_or(1.0, |_| VERT_SCALE)
}

fn rise(r: &Run, default_pt: f32) -> f32 {
    base_size(r, default_pt)
        * match r.vert_align {
            Some(VertAlign::Superscript) => SUPER_RISE,
            Some(VertAlign::Subscript) => SUB_RISE,
            None => 0.0,
        }
}

/// バイト位置の文字を持つラン。
fn run_at(runs: &[Run], byte: usize) -> Option<&Run> {
    let mut at = 0;
    runs.iter().find(|r| {
        at += r.text.len();
        byte < at
    })
}

/// `RRGGBB`（`auto` や不正は `None`）。
pub(crate) fn parse_color(s: &str) -> Option<Color> {
    let v = u32::from_str_radix(s, 16).ok().filter(|_| s.len() == 6)?;
    Some(Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

pub(super) static BUNDLED_FONT: &[u8] =
    include_bytes!("../../../../assets/fonts/NotoSansJP-wght.ttf");
pub(super) const FAMILY: &str = "Noto Sans JP";

/// 配置の道具。フォントは `faces::sources`（アプリは端末のフォントも、テストは同梱フォントだけ）。
pub struct Fonts {
    font_cx: FontContext,
    layout_cx: LayoutContext<()>,
    /// 縦書きの字形（OpenType の `vert`: 句読点・括弧・長音）を使う。行分けは変わらない（全角の送りは同じ）。
    pub vertical: bool,
    /// 前の配置の控え（段落の文字ごと）。`layout_kept` だけが使う。
    kept: HashMap<String, Vec<Kept>>,
}

/// 控えの1つ。`out` を決める入力の全部と、その結果。
struct Kept {
    vertical: bool,
    runs: Vec<Run>,
    size_pt: f32,
    width_pt: f32,
    fmt: ParaFormat,
    float: Option<Float>,
    out: GlyphLayout,
    /// 前の `drop_unused` の後で使った。
    used: bool,
}

impl Fonts {
    /// 前の `drop_unused` の後で使わなかった控えを捨てる（文書1つ分の配置が終わるたびに呼ぶ）。
    pub(crate) fn drop_unused(&mut self) {
        self.kept.retain(|_, v| {
            v.retain_mut(|k| std::mem::take(&mut k.used));
            !v.is_empty()
        });
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// 別の道具で作った控えを引き取る。使わなければ次の `drop_unused` で捨てる。
    pub(crate) fn absorb(&mut self, other: Self) {
        for (text, mut v) in other.kept {
            v.iter_mut().for_each(|k| k.used = false);
            self.kept.entry(text).or_default().append(&mut v);
        }
    }

    pub fn with_vertical(vertical: bool) -> Self {
        Self {
            vertical,
            ..Self::default()
        }
    }
}

impl Default for Fonts {
    fn default() -> Self {
        let (collection, source_cache) = sources();
        Self {
            font_cx: FontContext {
                collection,
                source_cache,
            },
            layout_cx: LayoutContext::new(),
            vertical: false,
            kept: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineSpacing {
    /// 自動: フォントの行の高さの倍数（1.0 = 1行、`w:line` / 240）。
    Auto(f32),
    /// 固定値（pt）。
    Exact(f32),
    /// 最小値（pt）。
    AtLeast(f32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParaFormat {
    pub line_spacing: LineSpacing,
    pub space_before: f32,
    pub space_after: f32,
    pub indent_left: f32,
    pub indent_right: f32,
    /// 1行目のインデント（負ならぶら下げ）。
    pub first_line: f32,
    pub page_break_before: bool,
    pub keep_next: bool,
    pub keep_lines: bool,
    /// ウィドウとオーファンの制御（Word の既定は有効）。
    pub widow_control: bool,
    /// 揃え（グリフの位置だけを変える。行の分け方は同じ）。
    pub align: Align,
    /// タブ位置（段の左端からの pt、揃え）。小さい順。
    pub tabs: Vec<(f32, TabAlign)>,
    /// タブ位置の指定より先の、既定の間隔（pt）。
    pub default_tab: f32,
}

impl Default for ParaFormat {
    fn default() -> Self {
        Self {
            line_spacing: LineSpacing::Auto(1.0),
            space_before: 0.0,
            space_after: 0.0,
            indent_left: 0.0,
            indent_right: 0.0,
            first_line: 0.0,
            page_break_before: false,
            keep_next: false,
            keep_lines: false,
            widow_control: true,
            align: Align::Left,
            tabs: vec![],
            default_tab: 36.0,
        }
    }
}

/// 行に分けた結果。
#[derive(Debug, Clone, PartialEq)]
pub struct ParaLines {
    pub fmt: ParaFormat,
    /// 各行の高さ（行間を適用済み）。
    pub heights: Vec<f32>,
    /// 各行の文字範囲（バイト）。
    pub ranges: Vec<Range<usize>>,
    /// 改ページ文字（U+000C）を含む行の番号。次の行から新しいページになる。
    pub break_after: Vec<usize>,
}

/// 本文が避けて流れる四角い図（pt）。上下は段落の文字の上端から、左右は段の左端から。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Float {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
}

/// 図と文字の間（Word の既定 114300 EMU）。
const FLOAT_GAP: f32 = 9.0;
/// 図の横にこれより狭い所しか残らなければ、避けずに全幅で置く。
const MIN_BESIDE: f32 = 36.0;

/// 上端が `y` の行の（左へのずれ, 使える幅）。図にかかる行は、左右の広い方に置く。
/// shortcut: 両側への回り込み（`wrapText="bothSides"`）と輪郭に沿う回り込みはせず、外接の四角で片側に流す。
/// 行の高さは字の大きさの 1.45 倍と見積もる。
fn line_room(float: &Float, y: f32, size: f32, width: f32, fmt: &ParaFormat) -> (f32, f32) {
    let full = (0.0, (width - fmt.indent_left - fmt.indent_right).max(1.0));
    if y >= float.bottom || y + size * 1.45 <= float.top {
        return full;
    }
    let (from, to) = (fmt.indent_left, width - fmt.indent_right);
    let left = (from, to.min(float.left - FLOAT_GAP));
    let right = (from.max(float.right + FLOAT_GAP), to);
    let (a, b) = if left.1 - left.0 >= right.1 - right.0 {
        left
    } else {
        right
    };
    if b - a < MIN_BESIDE {
        full
    } else {
        (a - from, b - a)
    }
}

/// ランをつなげた文字を `size_pt` で `width_pt` の幅に折り返す。
/// 日本語の禁則は parley（UAX#14）の `LineBreak::Strict` に任せる（行頭禁止・行末禁止。ぶら下げは無し）。
pub fn layout_runs(
    fonts: &mut Fonts,
    runs: &[Run],
    size_pt: f32,
    width_pt: f32,
    fmt: &ParaFormat,
) -> ParaLines {
    layout(fonts, runs, size_pt, width_pt, fmt, None, false).0
}

/// 配置済みのグリフ 1 まとまり（同じ書式）。位置は行の左端・ベースラインからの相対。
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphRun {
    pub text: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    /// ランの文字色。`None` は既定（黒）。
    pub color: Option<Color>,
    /// ランに指定されたフォント名（元のまま）。
    pub font: Option<String>,
    /// 実際に使うフォントの番号（`face_data`）。0 は同梱フォント。
    pub face: u32,
    /// 太さなどの軸の値と、太字・斜体の代わりの加工（フォントに無いとき）。
    pub variations: Vec<([u8; 4], f32)>,
    pub embolden: bool,
    pub skew: Option<f32>,
    pub glyphs: Vec<Glyph>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LineGlyphs {
    /// 行の上端からベースラインまでの高さ（pt）。
    pub baseline: f32,
    pub runs: Vec<GlyphRun>,
}

/// 行の分け方（`ParaLines`）と、描画用のグリフ。ページに置く位置は含まない。
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphLayout {
    pub para: ParaLines,
    /// 打つたびの組み直しで段落ごとに写すので、写しを軽くする（AC-029）。
    pub lines: Arc<Vec<LineGlyphs>>,
}

/// `layout_runs` と同じ行分けに、各行のグリフを付ける（画面・PDF 用。AS-004）。
pub fn layout_glyphs(
    fonts: &mut Fonts,
    runs: &[Run],
    size_pt: f32,
    width_pt: f32,
    fmt: &ParaFormat,
) -> GlyphLayout {
    layout_glyphs_around(fonts, runs, size_pt, width_pt, fmt, None)
}

/// `layout_glyphs` の、図を避けて行を狭める版（四角・外周の回り込み）。
pub fn layout_glyphs_around(
    fonts: &mut Fonts,
    runs: &[Run],
    size_pt: f32,
    width_pt: f32,
    fmt: &ParaFormat,
    float: Option<&Float>,
) -> GlyphLayout {
    let (para, lines) = layout(fonts, runs, size_pt, width_pt, fmt, float, true);
    GlyphLayout {
        para,
        lines: Arc::new(lines),
    }
}

/// `layout_glyphs_around` と同じ結果を、同じ入力の控えがあれば使い回して返す（1文字ごとに全部の段落を組み直さない）。
pub(crate) fn layout_kept(
    fonts: &mut Fonts,
    runs: &[Run],
    size_pt: f32,
    width_pt: f32,
    fmt: &ParaFormat,
    float: Option<&Float>,
) -> GlyphLayout {
    let text: String = runs.iter().map(|r| r.text.as_str()).collect();
    let vertical = fonts.vertical;
    let hit = fonts.kept.get_mut(&text).and_then(|v| {
        v.iter_mut().find(|k| {
            k.vertical == vertical
                && k.size_pt == size_pt
                && k.width_pt == width_pt
                && k.float.as_ref() == float
                && k.fmt == *fmt
                && k.runs.iter().map(look).eq(runs.iter().map(look))
        })
    });
    if let Some(k) = hit {
        k.used = true;
        return k.out.clone();
    }
    // 見比べる項目だけを写したランで配置する。見比べない項目が結果に効くことは無い。
    let runs: Vec<Run> = runs
        .iter()
        .map(|r| Run {
            text: r.text.clone(),
            bold: r.bold,
            italic: r.italic,
            vert_align: r.vert_align,
            font: r.font.clone(),
            face: r.face.clone(),
            size: r.size,
            color: r.color.clone(),
            ..Default::default()
        })
        .collect();
    let out = layout_glyphs_around(fonts, &runs, size_pt, width_pt, fmt, float);
    fonts.kept.entry(text).or_default().push(Kept {
        vertical,
        runs,
        size_pt,
        width_pt,
        fmt: fmt.clone(),
        float: float.copied(),
        out: out.clone(),
        used: true,
    });
    out
}

/// ランのうち配置に効く項目。`layout_kept` が写す項目と同じにする。
fn look(r: &Run) -> impl PartialEq + '_ {
    (
        (&r.text, r.bold, r.italic, r.vert_align),
        (&r.font, &r.face, r.size, &r.color),
    )
}

/// 同梱フォント（全ページで共有する 1 つのデータ）。
pub fn bundled_font_data() -> Blob<u8> {
    static D: std::sync::OnceLock<Blob<u8>> = std::sync::OnceLock::new();
    D.get_or_init(|| Blob::new(Arc::new(BUNDLED_FONT))).clone()
}

fn layout(
    fonts: &mut Fonts,
    runs: &[Run],
    size_pt: f32,
    width_pt: f32,
    fmt: &ParaFormat,
    float: Option<&Float>,
    want_glyphs: bool,
) -> (ParaLines, Vec<LineGlyphs>) {
    let text: String = runs.iter().map(|r| r.text.as_str()).collect();
    // parley は改ページ文字で行を分けないので、同じ長さの改行にして渡す。
    // タブは字形が無いので空白にして、次のタブ位置までの分を字間で足す（バイト位置はずれない）。
    let shown = text.replace('\t', " ");
    let broken = shown.replace('\u{c}', "\n");
    let avail = (width_pt - fmt.indent_left - fmt.indent_right).max(1.0);
    let spacing = tab_spacing(fonts, &text, &broken, runs, size_pt, avail, fmt);
    let mut layout = build(fonts, &broken, runs, size_pt, &spacing);
    layout.set_text_indent(fmt.first_line, IndentOptions::default());
    let spaced = |natural: f32| match fmt.line_spacing {
        LineSpacing::Auto(m) => natural * m,
        LineSpacing::Exact(v) => v,
        LineSpacing::AtLeast(v) => natural.max(v),
    };
    // 図を避ける行の（左へのずれ, 幅）。
    let mut rooms = vec![];
    if let Some(float) = float {
        let mut breaker = layout.break_lines();
        breaker.state_mut().set_layout_max_advance(avail);
        let mut y = 0.0;
        loop {
            let room = line_room(float, y, size_pt, width_pt, fmt);
            breaker.state_mut().set_line_max_advance(room.1);
            let top = breaker.committed_y();
            if breaker.break_next().is_none() {
                break;
            }
            y += spaced((breaker.committed_y() - top) as f32);
            rooms.push(room);
        }
        breaker.finish();
    } else {
        layout.break_all_lines(Some(avail));
    }
    let mut out = ParaLines {
        fmt: fmt.clone(),
        heights: vec![],
        ranges: vec![],
        break_after: vec![],
    };
    let mut glyph_lines = vec![];
    for (i, line) in layout.lines().enumerate() {
        let natural = line.metrics().line_height;
        out.heights.push(spaced(natural));
        let r = line.text_range();
        if text[r.clone()].contains('\u{c}') {
            out.break_after.push(i);
        }
        out.ranges.push(r);
        if want_glyphs {
            let mut lg = line_glyphs(&line, &shown, runs, size_pt);
            let line_text = &text[out.ranges[i].clone()];
            let last = i + 1 == layout.len() || line_text.ends_with(['\n', '\u{c}']);
            let indent = if i == 0 { fmt.first_line } else { 0.0 };
            let (dx, room) = rooms.get(i).copied().unwrap_or((0.0, avail));
            align_line(&mut lg, fmt.align, room, indent, last);
            for g in lg.runs.iter_mut().flat_map(|r| &mut r.glyphs) {
                g.x += dx;
            }
            glyph_lines.push(lg);
        }
    }
    (out, glyph_lines)
}

/// ランの書式を付けて parley の配置を作る（行分けはまだしない）。`spacing` はタブの（バイト位置, 足す幅）。
fn build(
    fonts: &mut Fonts,
    text: &str,
    runs: &[Run],
    size_pt: f32,
    spacing: &[(usize, f32)],
) -> parley::Layout<()> {
    // 追加の同梱フォントは、配置を組み始める前に使えるようにする。
    for r in runs {
        for n in family_stack(&r.face) {
            bundled::register(&mut fonts.font_cx.collection, n);
        }
    }
    let mut b = fonts
        .layout_cx
        .ranged_builder(&mut fonts.font_cx, text, 1.0, true);
    b.push_default(StyleProperty::FontSize(size_pt));
    b.push_default(StyleProperty::FontFamily(FontFamily::Single(
        FontFamilyName::Named(FAMILY.into()),
    )));
    b.push_default(StyleProperty::LineBreak(LineBreak::Strict));
    // 幅に入らない長い半角の語（URL）は、Word と同じく途中で折る。和文に掛けると禁則が崩れる。
    let mut from = 0;
    for word in text.split_inclusive(|c: char| !c.is_ascii_graphic()) {
        let len = word.trim_end_matches(|c: char| !c.is_ascii_graphic()).len();
        // 短い語まで指定すると描画のまとまりが細切れになる。
        if len >= 12 {
            let wrap = StyleProperty::OverflowWrap(OverflowWrap::BreakWord);
            b.push(wrap, from..from + len);
        }
        from += word.len();
    }
    if fonts.vertical {
        b.push_default(StyleProperty::FontFeatures("\"vert\"".into()));
    }
    let mut at = 0;
    for r in runs {
        let end = at + r.text.len();
        if r.face.latin.is_some() || r.face.east_asia.is_some() {
            let list = family_stack(&r.face)
                .into_iter()
                .map(|n| FontFamilyName::Named(n.to_string().into()))
                .collect::<Vec<_>>();
            b.push(
                StyleProperty::FontFamily(FontFamily::List(list.into())),
                at..end,
            );
        }
        if r.size.is_some() || r.vert_align.is_some() {
            b.push(StyleProperty::FontSize(run_size(r, size_pt)), at..end);
        }
        if r.bold {
            b.push(StyleProperty::FontWeight(FontWeight::BOLD), at..end);
        }
        if r.italic {
            b.push(StyleProperty::FontStyle(FontStyle::Italic), at..end);
        }
        at = end;
    }
    for &(at, extra) in spacing {
        b.push(StyleProperty::LetterSpacing(extra), at..at + 1);
    }
    b.build(text)
}

/// 段の左端から `x` の位置のタブが進む先（位置, 揃え）。
fn next_stop(x: f32, first: bool, fmt: &ParaFormat) -> (f32, TabAlign) {
    let custom = fmt.tabs.iter().find(|t| t.0 > x + 0.01).copied();
    // ぶら下げの1行目は、左インデントもタブ位置になる（Word と同じ）。
    let hanging = first && fmt.first_line < 0.0 && x + 0.01 < fmt.indent_left;
    if hanging && custom.is_none_or(|c| fmt.indent_left < c.0) {
        return (fmt.indent_left, TabAlign::Left);
    }
    custom.unwrap_or_else(|| {
        let step = fmt.default_tab.max(1.0);
        ((((x + 0.01) / step).floor() + 1.0) * step, TabAlign::Left)
    })
}

/// 各タブに足す幅。前のタブの幅で後ろの位置と改行が変わるので、前から順に決める。
/// 中央・右・小数点は、次のタブか改行までの文字の幅を引く。
/// shortcut: 段落ごとに 64 個まで（組み直しの回数の上限）。回り込みの図は見ない。リーダー（点線）は描かない。
fn tab_spacing(
    fonts: &mut Fonts,
    text: &str,
    broken: &str,
    runs: &[Run],
    size_pt: f32,
    avail: f32,
    fmt: &ParaFormat,
) -> Vec<(usize, f32)> {
    let tabs: Vec<usize> = text.match_indices('\t').map(|t| t.0).take(64).collect();
    if tabs.is_empty() {
        return vec![];
    }
    let x_of = |l: &parley::Layout<()>, at: usize| {
        let c = parley::Cursor::from_byte_index(l, at, parley::Affinity::Downstream);
        c.geometry(l, 0.0).x0 as f32
    };
    // 折り返さない配置で、各タブの空白の幅と、後ろの文字の幅を測る。
    let mut one = build(fonts, broken, runs, size_pt, &[]);
    one.set_text_indent(fmt.first_line, IndentOptions::default());
    one.break_all_lines(None);
    let measured: Vec<(f32, f32, f32)> = tabs
        .iter()
        .map(|&at| {
            let rest = &text[at + 1..];
            let end = at + 1 + rest.find(['\t', '\n', '\u{c}']).unwrap_or(rest.len());
            let dot = text[at + 1..end].find('.').map_or(end, |d| at + 1 + d);
            let from = x_of(&one, at + 1);
            let space = from - x_of(&one, at);
            (space, x_of(&one, end) - from, x_of(&one, dot) - from)
        })
        .collect();
    let mut out: Vec<(usize, f32)> = vec![];
    for (&at, (space, segment, before_dot)) in tabs.iter().zip(measured) {
        let mut l = build(fonts, broken, runs, size_pt, &out);
        l.set_text_indent(fmt.first_line, IndentOptions::default());
        l.break_all_lines(Some(avail));
        let first = l.get(0).is_some_and(|line| at < line.text_range().end);
        let x = fmt.indent_left + x_of(&l, at);
        let (stop, align) = next_stop(x, first, fmt);
        let lead = match align {
            TabAlign::Center => segment / 2.0,
            TabAlign::Right => segment,
            TabAlign::Decimal => before_dot,
            TabAlign::Left | TabAlign::Clear => 0.0,
        };
        // 右端ぴったりだと丸めの誤差で次の行に送られるので、少し手前で止める。
        let end = (stop - lead).min(fmt.indent_left + avail - segment.min(lead) - 0.01);
        out.push((at, (end - x).max(0.0) - space));
    }
    out
}

/// 中身の無い行で、文字（キャレット）の始まる位置。
pub(crate) fn empty_line_x(align: Align, avail: f32, indent: f32) -> f32 {
    indent + shift(align, (avail - indent).max(0.0))
}

/// 余り `free` のうち、行全体を右へ送る量。
fn shift(align: Align, free: f32) -> f32 {
    match align {
        Align::Center | Align::Distribute => free / 2.0,
        Align::Right => free,
        Align::Left | Align::Justify => 0.0,
    }
}

/// 揃え。parley の両端揃えは空白しか広げないので自前で配置する（行末の半角空白・改行は数えない）。
/// 両端揃えは段落の最後の行を除き、空白の後ろと和文の字間を広げる。均等は全部の行の全部の字間を広げる。
/// shortcut: 左から右だけ。タブより前も広げる。
fn align_line(line: &mut LineGlyphs, align: Align, avail: f32, indent: f32, last: bool) {
    if align == Align::Left || (align == Align::Justify && last) {
        return;
    }
    // （文字, 右端）をグリフの順に。
    let chars: Vec<(char, f32)> = line
        .runs
        .iter()
        .flat_map(|r| {
            r.glyphs.iter().map(|g| {
                let c = r.text.get(g.text_range.start..);
                let c = c.and_then(|t| t.chars().next()).unwrap_or(' ');
                (c, g.x + g.advance)
            })
        })
        .collect();
    let used = chars.iter().rposition(|c| !c.0.is_ascii_whitespace());
    let free = (avail - used.map_or(indent, |i| chars[i].1)).max(0.0);
    // 後ろを広げるグリフ。
    let gaps: Vec<bool> = (0..chars.len())
        .map(|i| {
            used.is_some_and(|u| i < u)
                && match align {
                    Align::Distribute => true,
                    Align::Justify => {
                        chars[i].0 == ' ' || !chars[i].0.is_ascii() || !chars[i + 1].0.is_ascii()
                    }
                    _ => false,
                }
        })
        .collect();
    let n = gaps.iter().filter(|g| **g).count();
    let (mut dx, each) = if n == 0 {
        (shift(align, free), 0.0)
    } else {
        (0.0, free / n as f32)
    };
    let glyphs = line.runs.iter_mut().flat_map(|r| &mut r.glyphs);
    for (g, gap) in glyphs.zip(gaps) {
        g.x += dx;
        if gap {
            g.advance += each;
            dx += each;
        }
    }
}

fn line_glyphs(line: &parley::Line<'_, ()>, text: &str, runs: &[Run], size_pt: f32) -> LineGlyphs {
    let m = line.metrics();
    let mut out = LineGlyphs {
        baseline: m.baseline - m.block_min_coord,
        runs: vec![],
    };
    // 1つのランが複数の塊に分かれることがあるので、クラスターはラン単位で読み進める。
    let mut clusters = None;
    for item in line.items() {
        let parley::PositionedLayoutItem::GlyphRun(gr) = item else {
            continue;
        };
        let run = gr.run();
        if clusters.as_ref().map(|(i, _)| *i) != Some(run.index()) {
            clusters = Some((run.index(), run.visual_clusters().peekable()));
        }
        let glyphs: Vec<parley::layout::Glyph> = gr.positioned_glyphs().collect();
        if glyphs.is_empty() {
            continue;
        }
        // 各グリフが表す文字の範囲。グリフを持たないクラスター（合字の続き）は直前の範囲に含める。
        let mut ranges: Vec<Range<usize>> = Vec::with_capacity(glyphs.len());
        if let Some((_, it)) = clusters.as_mut() {
            while let Some(c) =
                it.next_if(|c| ranges.len() < glyphs.len() || c.glyphs().next().is_none())
            {
                let r = c.text_range();
                match (c.glyphs().count(), ranges.last_mut()) {
                    (0, Some(last)) => {
                        last.start = last.start.min(r.start);
                        last.end = last.end.max(r.end);
                    }
                    (n, _) => ranges.extend(std::iter::repeat_n(r, n)),
                }
            }
        }
        let fallback = run.text_range();
        ranges.resize(glyphs.len(), fallback.end..fallback.end);
        let start_of = ranges.iter().map(|r| r.start).min();
        let end_of = ranges.iter().map(|r| r.end).max();
        let range = start_of.unwrap_or(fallback.start)..end_of.unwrap_or(fallback.end);
        let out_g: Vec<Glyph> = glyphs
            .iter()
            .zip(ranges)
            .map(|(g, r)| Glyph {
                id: g.id,
                x: g.x,
                y: g.y - m.baseline + run_at(runs, r.start).map_or(0.0, |s| rise(s, size_pt)),
                advance: g.advance,
                text_range: r,
            })
            .collect();
        let face = face_id(run.font());
        let (variations, embolden, skew) = synthesis(face, run.synthesis());
        // parley は色やフォント名の違いでは塊を分けないので、元のランの書式が変わる所で分ける。
        // shortcut: 左から右だけ分ける（グリフが文字の順に並ぶ前提）。右から左の塊は先頭の書式のまま。
        let rtl = run.is_rtl();
        let format = |byte: usize| {
            let src = run_at(runs, if rtl { range.start } else { byte });
            (
                src.map_or(size_pt, |r| run_size(r, size_pt)),
                src.is_some_and(|r| r.bold),
                src.is_some_and(|r| r.italic),
                src.and_then(|r| r.color.as_deref()).and_then(parse_color),
                src.and_then(|r| r.font.as_deref()),
            )
        };
        let mut start = range.start;
        let mut rest = out_g.into_iter().peekable();
        while rest.peek().is_some() {
            let key = format(start);
            let mut part = vec![];
            while let Some(mut g) = rest.next_if(|g| format(g.text_range.start) == key) {
                g.text_range = g.text_range.start - start..g.text_range.end - start;
                part.push(g);
            }
            let end = rest.peek().map_or(range.end, |g| g.text_range.start);
            let (size, bold, italic, color, font) = key;
            out.runs.push(GlyphRun {
                text: text.get(start..end).unwrap_or_default().to_string(),
                size,
                bold,
                italic,
                color,
                font: font.map(str::to_string),
                face,
                // 同梱フォントの既定は 100（極細）なので、ふつうの文字にも太さを渡す。
                variations: match face {
                    0 => vec![(*b"wght", if bold { 700.0 } else { 400.0 })],
                    _ => variations.clone(),
                },
                embolden,
                skew: match face {
                    0 => italic.then_some(14.0),
                    _ => skew,
                },
                glyphs: part,
            });
            start = end;
        }
    }
    out
}

type Variations = Vec<([u8; 4], f32)>;

/// 端末のフォントの軸の値と加工。同梱フォントは書式から決める。
fn synthesis(face: u32, s: Synthesis) -> (Variations, bool, Option<f32>) {
    if face == 0 {
        return (vec![], false, None);
    }
    let v = s.variation_settings().iter();
    let v = v.map(|(tag, value)| (tag.to_be_bytes(), *value)).collect();
    (v, s.embolden(), s.skew())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(t: &str) -> Run {
        Run {
            text: t.into(),
            ..Default::default()
        }
    }

    fn lay(text: &str, w: f32, fmt: &ParaFormat) -> (String, ParaLines) {
        let mut f = Fonts::default();
        (text.into(), layout_runs(&mut f, &[run(text)], 10.0, w, fmt))
    }

    #[test]
    fn japanese_wraps_per_character_with_fixed_width() {
        // 10pt の全角は 10pt 幅: 35pt なら 1 行 3 文字。
        let (t, l) = lay("あいうえおかきくけこ", 35.0, &ParaFormat::default());
        let n: Vec<usize> = l
            .ranges
            .iter()
            .map(|r| t[r.clone()].chars().count())
            .collect();
        assert_eq!(n, [3, 3, 3, 1]);
    }

    #[test]
    fn a_long_word_wraps_inside_the_width() {
        let (t, l) = lay(&"a".repeat(100), 100.0, &ParaFormat::default());
        assert!(l.ranges.len() > 1, "{t}");
    }

    #[test]
    fn line_spacing_modes() {
        let (_, a) = lay("あ", 100.0, &ParaFormat::default());
        let natural = a.heights[0];
        assert!(natural > 10.0 && natural < 20.0, "{natural}");
        let f = |ls| ParaFormat {
            line_spacing: ls,
            ..Default::default()
        };
        assert_eq!(
            lay("あ", 100.0, &f(LineSpacing::Exact(30.0))).1.heights,
            [30.0]
        );
        assert_eq!(
            lay("あ", 100.0, &f(LineSpacing::AtLeast(5.0))).1.heights,
            [natural]
        );
        assert_eq!(
            lay("あ", 100.0, &f(LineSpacing::AtLeast(40.0))).1.heights,
            [40.0]
        );
        let d = lay("あ", 100.0, &f(LineSpacing::Auto(2.0))).1.heights[0];
        assert!((d - natural * 2.0).abs() < 1e-3);
    }

    #[test]
    fn indent_narrows_width() {
        let fmt = ParaFormat {
            indent_left: 20.0,
            indent_right: 10.0,
            ..Default::default()
        };
        // 実効幅 35pt → 3 文字
        let (t, l) = lay("あいうえお", 65.0, &fmt);
        assert_eq!(t[l.ranges[0].clone()].chars().count(), 3);
        // 1 行目だけ 10pt 字下げ → 1行目は 2 文字
        let fmt = ParaFormat {
            first_line: 10.0,
            ..Default::default()
        };
        let (t, l) = lay("あいうえお", 30.0, &fmt);
        assert_eq!(t[l.ranges[0].clone()].chars().count(), 2);
    }

    #[test]
    fn page_break_char_recorded() {
        let (_, l) = lay("あ\u{c}い", 100.0, &ParaFormat::default());
        assert_eq!(l.break_after, [0]);
    }

    #[test]
    fn kinsoku_no_prohibited_line_start_or_end() {
        // 行頭禁止: 、。」）ぁっ ー  行末禁止: 「（
        let text = "彼は「こんにちは」と言った。そして、（注意）して歩いた、ぁっ。ーを確かめる「」";
        let start_ng = "、。」）ぁっー";
        let end_ng = "「（";
        for w in (20..=120).step_by(5) {
            let (t, l) = lay(text, w as f32, &ParaFormat::default());
            for (i, r) in l.ranges.iter().enumerate() {
                let s = &t[r.clone()];
                if i > 0 {
                    let c = s.chars().next().unwrap();
                    assert!(!start_ng.contains(c), "w={w} 行頭 {c}");
                }
                if i + 1 < l.ranges.len() {
                    let c = s.chars().last().unwrap();
                    assert!(!end_ng.contains(c), "w={w} 行末 {c}");
                }
            }
        }
    }

    #[test]
    fn kept_layout_follows_every_input_and_forgets_the_unused() {
        let f = &mut Fonts::default();
        let mut check = |vertical, r: Run, size, width, fmt: &ParaFormat, float| {
            f.vertical = vertical;
            let kept = layout_kept(f, std::slice::from_ref(&r), size, width, fmt, float);
            let fresh = &mut Fonts::with_vertical(vertical);
            assert!(kept == layout_glyphs_around(fresh, &[r], size, width, fmt, float));
        };
        let base = run("「あー」abc、かきくけこ");
        let with = |set: fn(&mut Run)| {
            let mut r = base.clone();
            set(&mut r);
            r
        };
        let runs = [
            base.clone(),
            with(|r| r.bold = true),
            with(|r| r.italic = true),
            with(|r| r.size = Some(30)),
            with(|r| r.vert_align = Some(VertAlign::Superscript)),
            with(|r| r.color = Some("FF0000".into())),
            with(|r| r.font = Some("X".into())),
            with(|r| r.face.latin = Some("X".into())),
            with(|r| r.underline = true),
        ];
        let fmt = ParaFormat::default();
        let indented = ParaFormat {
            indent_left: 20.0,
            ..fmt.clone()
        };
        let float = Float {
            top: 0.0,
            bottom: 20.0,
            left: 0.0,
            right: 30.0,
        };
        // 2周目は控えから。
        for _ in 0..2 {
            for r in &runs {
                check(false, r.clone(), 10.0, 100.0, &fmt, None);
            }
            check(true, base.clone(), 10.0, 100.0, &fmt, None);
            check(false, base.clone(), 12.0, 100.0, &fmt, None);
            check(false, base.clone(), 10.0, 60.0, &fmt, None);
            check(false, base.clone(), 10.0, 100.0, &indented, None);
            check(false, base.clone(), 10.0, 100.0, &fmt, Some(&float));
        }
        // 下線は配置に効かないので、控えは増えない。
        assert_eq!(f.kept.values().map(Vec::len).sum::<usize>(), 13);
        f.drop_unused();
        f.vertical = false;
        layout_kept(f, &[base], 10.0, 100.0, &fmt, None);
        f.drop_unused();
        assert_eq!(f.kept.values().map(Vec::len).sum::<usize>(), 1);
        f.drop_unused();
        assert!(f.kept.is_empty());
    }

    /// 1行のグリフの（文字, x）。
    fn xs(text: &str, fmt: &ParaFormat) -> Vec<(char, f32)> {
        let mut f = Fonts::default();
        let l = layout_glyphs(&mut f, &[run(text)], 10.0, 200.0, fmt);
        assert_eq!(l.lines.len(), 1, "{:?}", l.para.ranges);
        l.lines[0]
            .runs
            .iter()
            .flat_map(|r| {
                r.glyphs.iter().map(|g| {
                    let c = r.text[g.text_range.clone()].chars().next().unwrap_or('?');
                    (c, g.x)
                })
            })
            .collect()
    }

    fn x_at(text: &str, fmt: &ParaFormat, c: char) -> f32 {
        let found = xs(text, fmt).into_iter().find(|g| g.0 == c);
        (found.expect("glyph").1 * 100.0).round() / 100.0
    }

    #[test]
    fn tabs_go_to_the_default_stops() {
        let fmt = ParaFormat::default();
        assert_eq!(x_at("あ\tい", &fmt, 'い'), 36.0);
        assert_eq!(x_at("\t\tい", &fmt, 'い'), 72.0);
        // ちょうどタブ位置にいるときは次の位置へ。
        let fmt = ParaFormat {
            default_tab: 20.0,
            ..Default::default()
        };
        assert_eq!(x_at("ああ\tい", &fmt, 'い'), 40.0);
    }

    #[test]
    fn tabs_align_left_center_right_and_decimal() {
        let at = |align| ParaFormat {
            tabs: vec![(100.0, align)],
            ..Default::default()
        };
        assert_eq!(x_at("あ\tいう", &at(TabAlign::Left), 'い'), 100.0);
        assert_eq!(x_at("あ\tいう", &at(TabAlign::Center), 'い'), 90.0);
        assert_eq!(x_at("あ\tいう", &at(TabAlign::Right), 'い'), 80.0);
        assert_eq!(x_at("あ\tいう.え", &at(TabAlign::Decimal), '.'), 100.0);
        // 指定の位置より先は既定の間隔。
        assert_eq!(x_at("\t\tい", &at(TabAlign::Left), 'い'), 108.0);
    }

    #[test]
    fn a_right_tab_at_the_margin_stays_on_one_line() {
        let fmt = ParaFormat {
            tabs: vec![(200.0, TabAlign::Right)],
            ..Default::default()
        };
        assert!((x_at("あ\t12", &fmt, '2') - 194.45).abs() < 0.1);
    }

    #[test]
    fn a_hanging_indent_is_a_tab_stop_on_the_first_line() {
        let fmt = ParaFormat {
            indent_left: 24.0,
            first_line: -24.0,
            ..Default::default()
        };
        // グリフの x は左インデントが原点。
        assert_eq!(x_at("あ\tい", &fmt, 'い'), 0.0);
    }
}
