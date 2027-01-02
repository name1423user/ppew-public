//! ページ割りの結果から描画命令の一覧（`DisplayList`）を作る（WR-M1-8a）。
//! 文字はここで配置済みのグリフにして焼き込む。画面も PDF もこの一覧を描くだけ（AS-004）。
//! 単位は pt、原点はページの左上。

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ppew_core::display_list::{
    Affine, DisplayItem, DisplayList, FontId, ImageId, Paint, Path, PathEl, Point, Size,
};
use ppew_core::layout::TextRect;
use ppew_core::model::Color;

use crate::cell_edit::CellAt;
use crate::fields::{substitute, value_at};
use crate::model::HIGHLIGHTS;
use crate::model::{
    Align, Block as DocBlock, Border, CellLook, CellVAlign, Document, Face, Field, FieldMark,
    HeaderFooter, HeaderFooterKind, HeaderFooterScope, ParaBorders, ParaProps, Paragraph, Run,
    Section, SectionBreak, Style, Table, VertAlign, Wrap,
};
use crate::notes::display_numbers;
use crate::pagination::{
    Block, Float, Fonts, GlyphLayout, LaidPage, LineGlyphs, Note, Page, ParaFormat, Placement,
    SectionFlow, face_data, figure_block, layout_glyphs, layout_kept, paginate_sections,
    parse_color,
};
use crate::revisions::{RevisionView, SegKind, view_chars, view_runs};

/// 用紙・余白・段組み（pt）。
#[derive(Debug, Clone, PartialEq)]
pub struct PageGeometry {
    pub width: f32,
    pub height: f32,
    /// 上・右・下・左。
    pub margins: [f32; 4],
    pub columns: usize,
    pub column_gap: f32,
}

impl PageGeometry {
    /// 未指定は A4・余白 25.4mm（Word の既定）。
    pub fn from_section(s: &Section) -> Self {
        let (w, h) = s.page_size.unwrap_or((11906, 16838));
        let m = s.margins.unwrap_or([1440; 4]);
        PageGeometry {
            width: w as f32 / 20.0,
            height: h as f32 / 20.0,
            margins: m.map(|v| v as f32 / 20.0),
            columns: s.columns.max(1) as usize,
            column_gap: s.column_space as f32 / 20.0,
        }
    }

    pub fn column_width(&self) -> f32 {
        let n = self.columns as f32;
        ((self.width - self.margins[1] - self.margins[3] - self.column_gap * (n - 1.0)) / n)
            .max(1.0)
    }

    pub fn column_height(&self) -> f32 {
        (self.height - self.margins[0] - self.margins[2]).max(1.0)
    }
}

/// 本文を行に分け、グリフまで配置した結果。
pub struct BodyLayout {
    /// 最初のセクションの用紙。ページごとの用紙は `page_geo`。
    pub geo: PageGeometry,
    /// `Document::sections` と同じ並び（節が無い文書は1つ）。
    pub sections: Vec<SectionLayout>,
    /// フィールドを計算した段落だけ、表示の文字と本文の中の文字番号（キャレットの位置合わせ用）。
    pub(crate) field_chars: HashMap<usize, Vec<(char, Option<usize>)>>,
    /// `blocks` と同じ並びのセクション番号。
    block_sections: Vec<usize>,
    pub blocks: Vec<Block>,
    /// `blocks` と同じ並び。段落だけ `Some`。
    pub glyphs: Vec<Option<GlyphLayout>>,
    /// `glyphs` と同じ並び。変更履歴のある段落だけ、本文のバイトごとの種類（挿入・削除の線を引く）。
    pub marks: Vec<Option<Vec<SegKind>>>,
    /// `glyphs` と同じ並び。箇条書き・番号の段落だけ、記号と段の左端からの x（本文の文字には含めない）。
    pub labels: Vec<Option<(f32, GlyphLayout)>>,
    /// `blocks` と同じ並び（足りない分は `None`）。表だけ、セルの配置。
    tables: Vec<Option<TableGlyphs>>,
    pictures: Vec<Picture>,
    /// 本文の脚注・文末脚注の番号: （ブロック, 行, 行の原点からの x, 番号）。本文の文字には含めない。
    note_marks: Vec<(usize, usize, f32, GlyphLayout)>,
    /// `glyphs` と同じ並び。下線・取り消し線・画像の代わりの文字のある段落だけ、本文のバイトごとの指定。
    pub decorations: Vec<Option<Vec<Decoration>>>,
    /// `glyphs` と同じ並び（足りない分は `None`）。罫線のある段落だけ。
    borders: Vec<Option<Box<ParaBorders>>>,
    pub notes: Vec<Note>,
    /// `notes` と同じ並びの脚注の本文。
    pub note_glyphs: Vec<GlyphLayout>,
    /// 縦書き（WR-M2-5）。行は上から下、行の並びは右から左。
    pub vertical: bool,
    /// 奇数偶数で別（`evenAndOddHeaders`）。
    pub even_odd: bool,
    /// 文末脚注の区切り線を引くブロック。
    endnote_rule: Option<usize>,
    /// 表示だけの段落（`Document::body_wrapped`）の、`blocks` の番号。キャレットは入らない。
    pub(crate) frozen: std::collections::HashSet<usize>,
}

/// 1つのセクションの用紙とヘッダーフッター。
pub struct SectionLayout {
    pub geo: PageGeometry,
    /// 先頭ページだけ別（`titlePg`）。
    pub title_pg: bool,
    /// ヘッダーフッターの段落を配置したもの（WR-M2-7a）。
    pub header_footers: Vec<HfLayout>,
    /// ヘッダー・フッターの用紙の端からの距離（pt）。
    pub header_distance: f32,
    pub footer_distance: f32,
    /// 見開きの余白の偶数ページの用紙（左右を入れ替えたもの）。
    even_geo: Option<PageGeometry>,
    /// 前の節と同じページに続ける（連続の区切りで、用紙と段組みが同じ）。
    continues: bool,
    page_start: Option<u32>,
    page_fmt: Option<String>,
}

impl BodyLayout {
    /// ページの点にある本文の画像（`Document::body` の番号・ランの番号）。重なりは上の物。縦書きは掴めない。
    pub fn picture_at(&self, laid: &LaidPage, x: f32, y: f32) -> Option<(usize, usize)> {
        if self.vertical {
            return None;
        }
        let mut pics = placed_pictures(self, laid);
        pics.sort_by_key(|(p, _)| !p.behind);
        pics.iter()
            .rev()
            .filter(|(p, o)| {
                (o.x..o.x + p.size.width).contains(&x) && (o.y..o.y + p.size.height).contains(&y)
            })
            .find_map(|(p, _)| p.source)
    }

    /// 「本文のブロックを図を除いて数えた番号」→ `blocks` の番号。画像の段落は図のブロックが後ろに入る。
    pub fn block_index(&self, n: usize) -> Option<usize> {
        let figure = |k: usize| {
            self.glyphs.get(k).is_some_and(Option::is_none)
                && self.tables.get(k).is_none_or(Option::is_none)
        };
        (0..self.blocks.len()).filter(|&k| !figure(k)).nth(n)
    }

    /// このページの用紙・余白・段組み。
    pub fn page_geo(&self, laid: &LaidPage) -> &PageGeometry {
        self.sections.get(laid.section).map_or(&self.geo, |s| {
            let even = s.even_geo.as_ref();
            even.filter(|_| laid.page_no.is_multiple_of(2))
                .unwrap_or(&s.geo)
        })
    }
}

/// 画像1枚。切り抜きがあれば、`origin`・`size` の枠に残す部分だけが入るように広げて切り抜く。
fn push_image(
    out: &mut Vec<DisplayItem>,
    images: &mut Vec<Arc<[u8]>>,
    data: &Arc<[u8]>,
    origin: Point,
    size: Size,
    crop: [i32; 4],
) {
    let [l, t, r, b] = crop.map(|v| v as f32 / 100_000.0);
    let full = Size {
        width: size.width / (1.0 - l - r).max(0.001),
        height: size.height / (1.0 - t - b).max(0.001),
    };
    if crop != [0; 4] {
        out.push(DisplayItem::PushClip(rect(
            origin.x,
            origin.y,
            size.width,
            size.height,
        )));
    }
    out.push(DisplayItem::Image {
        image: ImageId(images.len() as u32),
        origin: Point {
            x: origin.x - l * full.width,
            y: origin.y - t * full.height,
        },
        size: full,
    });
    images.push(data.clone());
    if crop != [0; 4] {
        out.push(DisplayItem::Pop);
    }
}

/// ブロック `block` の置かれた所を基準に描く画像（pt）。
struct Picture {
    block: usize,
    data: Arc<[u8]>,
    /// 段の左端とブロックの上端からの位置。
    x: f32,
    y: f32,
    size: Size,
    crop: [i32; 4],
    /// 本文より後ろに描く（背面・回り込み）。
    behind: bool,
    /// 画面で掴める本文の画像（`Document::body` の番号・ランの番号）。背面の画像は文字を優先して掴まない。
    source: Option<(usize, usize)>,
}

/// 配置済みの表。行の高さは `blocks` の `Block::Table` と同じ。
#[derive(Clone)]
struct TableGlyphs {
    /// `Document::body` の番号。
    body_index: usize,
    rows: Vec<(f32, Vec<CellGlyphs>)>,
    /// 罫線の太さ（pt）と色。`None` は罫線なし。
    border: Option<(f32, Color)>,
}

#[derive(Clone)]
struct CellGlyphs {
    /// `TableRow::cells` の添字（結合で隠れるセルは並びに無い）。
    index: usize,
    /// 段の左端からの位置と幅。
    x: f32,
    width: f32,
    row_span: usize,
    fill: Option<Color>,
    valign: CellVAlign,
    paras: Vec<CellPara>,
}

#[derive(Clone)]
struct CellPara {
    /// セルの中のブロックの位置。
    block: usize,
    /// 入れ子の表の段落（描くだけで、キャレットは置かない）。
    nested: bool,
    gl: GlyphLayout,
    /// `BodyLayout::marks`・`decorations` と同じ。
    marks: Option<Vec<SegKind>>,
    decorations: Option<Vec<Decoration>>,
    /// `BodyLayout::labels` と同じ。
    label: Option<(f32, GlyphLayout)>,
    figures: Vec<CellFigure>,
    /// 段落の後ろに積む図の高さの合計。
    figures_height: f32,
    /// 脚注の番号: (行, 行の原点からの x, 配置)。`BodyLayout::note_marks` と同じ。
    note_marks: Vec<(usize, f32, GlyphLayout)>,
}

impl CellPara {
    fn height(&self) -> f32 {
        para_height(&self.gl) + self.figures_height
    }
}

/// セル・ヘッダーフッターの中の図（pt）。
#[derive(Clone)]
struct CellFigure {
    /// セルの内側の左端からの位置。
    x: f32,
    /// `flow` なら段落の下端から、ほかは段落の上端から。
    y: f32,
    size: Size,
    flow: bool,
    behind: bool,
    data: Option<Arc<[u8]>>,
    crop: [i32; 4],
}

/// 配置済みのヘッダーまたはフッター（本文の幅で折り返す）。
pub struct HfLayout {
    pub kind: HeaderFooterKind,
    pub scope: HeaderFooterScope,
    pub paras: Vec<HfPara>,
}

/// ヘッダーフッターの段落。フィールドがあればページごとに配置し直す。
pub struct HfPara {
    pub glyphs: GlyphLayout,
    /// 箇条書き・番号の記号と段の左端からの x。
    label: Option<(f32, GlyphLayout)>,
    live: Option<LiveRuns>,
    figures: Vec<CellFigure>,
    figures_height: f32,
}

struct LiveRuns {
    runs: Vec<Run>,
    size: f32,
    width: f32,
    fmt: ParaFormat,
}

thread_local! {
    /// ページごとにヘッダーフッターを配置し直すときのフォント。
    static HF_FONTS: RefCell<Fonts> = RefCell::new(Fonts::default());
}

/// ヘッダーフッターの用紙の端からの距離の既定（pt。Word の既定 720 twip）。
const HF_DISTANCE_PT: f32 = 36.0;

const DEFAULT_SIZE_PT: f32 = 10.5;
const LIST_INDENT_PT: f32 = 36.0;
const LIST_HANGING_PT: f32 = 18.0;
/// 記号と本文の間の最小の隙間。
const LABEL_GAP_PT: f32 = 4.0;
/// セルの左右の余白（Word の既定 108 twip）。
const CELL_PAD_PT: f32 = 5.4;
const EMU_PER_PT: f32 = 12700.0;
/// Word の「ハイパーリンク」の色。
const LINK_COLOR: &str = "0563C1";
const IMAGE_ALT_COLOR: &str = "767676";

/// 本文を配置する。shortcut: 最初のセクションの用紙設定を全体に使う（段落とセクションの対応づけがモデルに無い）。
pub fn layout_body(doc: &Document) -> BodyLayout {
    layout_body_with(doc, doc.sections.first().is_some_and(|s| s.vertical))
}

/// 変更履歴を見せ方（`view`）に応じて配置する（WR-M5-1n）。`layout_body_with` は「変更後」（印なし）。
pub fn layout_body_with(doc: &Document, vertical: bool) -> BodyLayout {
    layout_body_view(doc, vertical, RevisionView::Final)
}

/// `vertical` なら縦書き: 行の長さは用紙の高さ（上下の余白の内側）、行を積む幅は用紙の幅（左右の余白の内側）。
/// shortcut: 縦書きは 1 段だけ。
pub fn layout_body_view(doc: &Document, vertical: bool, view: RevisionView) -> BodyLayout {
    layout_body_again(&mut Fonts::default(), doc, vertical, view)
}

/// `layout_body_view` と同じ結果を、前に同じ `fonts` で配置したときと変わらない段落を使い回して作る（編集のたびの組み直し用）。
pub fn layout_body_again(
    fonts: &mut Fonts,
    doc: &Document,
    vertical: bool,
    view: RevisionView,
) -> BodyLayout {
    if fonts.is_empty() {
        prewarm(fonts, doc, vertical, view);
    }
    let body = layout_passes(fonts, doc, vertical, view);
    fonts.drop_unused();
    body
}

/// 並列で先に配置する段落の最少の数。
const PARALLEL_MIN: usize = 200;

/// 最初の配置を速くする: 本文の段落を複数のスレッドで配置して控えに入れる。
/// 結果はこのあとの `layout_pass` が控えの入力を見比べて使うので、外れた段落は組み直されるだけ。
/// shortcut: 表の中・脚注・フィールドの値・回り込みの図を避ける段落は先に配置しない。
fn prewarm(fonts: &mut Fonts, doc: &Document, vertical: bool, view: RevisionView) {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    if threads < 2 || doc.body.len() < PARALLEL_MIN {
        return;
    }
    let of_body = doc.block_sections();
    let line_lens: Vec<f32> = match doc.sections.is_empty() {
        true => vec![PageGeometry::from_section(&Section::default())],
        false => doc
            .sections
            .iter()
            .map(PageGeometry::from_section)
            .collect(),
    }
    .into_iter()
    .map(|mut g| {
        if vertical {
            g.columns = 1;
            g.column_height()
        } else {
            g.column_width()
        }
    })
    .collect();
    let jobs: Vec<(&Paragraph, Option<String>, f32)> = doc
        .body
        .iter()
        .zip(crate::numbering::all_labels(doc))
        .enumerate()
        .filter_map(|(i, (b, (number, _)))| {
            let DocBlock::Paragraph(p) = b else {
                return None;
            };
            let section = of_body.get(i).copied().unwrap_or(0);
            Some((p, number, line_lens.get(section).copied().unwrap_or(1.0)))
        })
        .collect();
    let next = AtomicUsize::new(0);
    let work = || {
        let mut own = Fonts::with_vertical(vertical);
        // 段落の長さの偏りがあるので、少しずつ取り合う。
        loop {
            let start = next.fetch_add(32, Ordering::Relaxed);
            if start >= jobs.len() {
                return own;
            }
            for (p, number, width) in jobs.iter().skip(start).take(32) {
                let st = doc.resolve_style(p.style_id.as_deref());
                let mut fmt = para_fmt(doc, p, st.as_ref());
                let size = para_size(doc, st.as_ref());
                let runs = faced(doc, st.as_ref(), shown_runs(p, view).0);
                let number = number.clone();
                para_label(&mut own, doc, p, st.as_ref(), &runs, size, number, &mut fmt);
                layout_kept(&mut own, &runs, size, *width, &fmt, None);
            }
        }
    };
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        for h in handles {
            // 落ちたスレッドの分は、後で普通に配置する。
            if let Ok(own) = h.join() {
                fonts.absorb(own);
            }
        }
    });
}

fn layout_passes(
    fonts: &mut Fonts,
    doc: &Document,
    vertical: bool,
    view: RevisionView,
) -> BodyLayout {
    let body = layout_pass(fonts, doc, vertical, view, &HashMap::new());
    let needs_page = doc.body.iter().any(|b| match b {
        DocBlock::Paragraph(p) => p.runs.iter().any(|r| {
            r.new_field.is_some()
                || r.field
                    .as_ref()
                    .is_some_and(|f| value_at_without_page(f).is_none())
        }),
        _ => false,
    });
    if !needs_page {
        return body;
    }
    // ページ番号は一度割ってから分かるので、段落のあるページを調べてもう一度配置する。
    // shortcut: 値の長さが変わって段落のページがずれても、もう一度は直さない。
    let mut pages = HashMap::new();
    for laid in paginate_body(&body) {
        let fmt = body.sections[laid.section].page_fmt.clone();
        for pl in laid.columns.iter().flat_map(|c| &c.placements) {
            let (Placement::Para { block, .. } | Placement::Rows { block, .. }) = pl;
            pages
                .entry(*block)
                .or_insert((laid.page_no, laid.total, fmt.clone()));
        }
    }
    layout_pass(fonts, doc, vertical, view, &pages)
}

fn value_at_without_page(f: &FieldMark) -> Option<String> {
    let f = Field {
        instr: f.instr.clone(),
        cached: f.cached.clone(),
    };
    value_at(&f, None)
}

/// `pages` はブロックごとの（ページ番号, 総ページ数, 番号の形式）。
fn layout_pass(
    fonts: &mut Fonts,
    doc: &Document,
    vertical: bool,
    view: RevisionView,
    pages: &HashMap<usize, (u32, u32, Option<String>)>,
) -> BodyLayout {
    let geo_of = |s: &Section| {
        let mut geo = PageGeometry::from_section(s);
        if vertical {
            geo.columns = 1;
        }
        geo
    };
    let geos: Vec<PageGeometry> = match doc.sections.is_empty() {
        true => vec![geo_of(&Section::default())],
        false => doc.sections.iter().map(geo_of).collect(),
    };
    let line_lens: Vec<f32> = geos
        .iter()
        .map(|g| {
            if vertical {
                g.column_height()
            } else {
                g.column_width()
            }
        })
        .collect();
    let of_body = doc.block_sections();
    let mut block_sections = vec![];
    let mut field_chars = HashMap::new();
    fonts.vertical = vertical;
    let (mut blocks, mut glyphs, mut marks) = (vec![], vec![], vec![]);
    let mut decorations = vec![];
    let mut borders = vec![];
    let mut labels = vec![];
    let mut tables = vec![];
    let mut pictures = vec![];
    let mut frozen = std::collections::HashSet::new();
    let (mut notes, mut note_glyphs, mut note_marks) = (vec![], vec![], vec![]);
    let numbers: HashMap<(i32, bool), usize> = display_numbers(doc)
        .into_iter()
        .map(|(r, n)| ((r.id, r.endnote), n))
        .collect();
    let blank = [Run {
        text: " ".into(),
        ..Default::default()
    }];
    let sep_h: f32 = layout_para(fonts, doc, &Paragraph::default(), &blank, 400.0)
        .para
        .heights
        .iter()
        .sum();
    let mut note_cx = NoteCx {
        numbers,
        width: 0.0,
        endnotes: vec![],
    };
    // 回り込む図。上下は次に置く段落の始まりから、と（その節）。
    // shortcut: 図は同時に1つ。改ページで図と別のページになった続きの段落も狭くなる。縦書き・表・脚注は避けない。
    let mut float: Option<(Float, usize)> = None;
    for (body_index, (b, (number, cell_numbers))) in doc
        .body
        .iter()
        .zip(crate::numbering::all_labels(doc))
        .enumerate()
    {
        let section = of_body.get(body_index).copied().unwrap_or(0);
        let line_len = line_lens.get(section).copied().unwrap_or(1.0);
        match b {
            DocBlock::Paragraph(p) => {
                let st = doc.resolve_style(p.style_id.as_deref());
                let mut fmt = para_fmt(doc, p, st.as_ref());
                let size = para_size(doc, st.as_ref());
                let (runs, m) = shown_runs(p, view);
                let mut runs = without_hidden(st.as_ref(), runs);
                // `substitute` と `view_chars` は写しを作るので、要る段落だけで呼ぶ。
                let has_field = runs
                    .iter()
                    .any(|r| r.field.is_some() || r.new_field.is_some());
                let mut chars = if has_field || p.runs.iter().any(|r| r.note_ref.is_some()) {
                    plain_chars(p, view)
                } else {
                    vec![]
                };
                // shortcut: 変更履歴のある段落と表の中は、保存されている値のまま出す。
                if has_field && p.revisions.is_empty() {
                    let page = pages
                        .get(&blocks.len())
                        .map(|(n, t, f)| (*n, *t, f.as_deref()));
                    if let Some((new, subs)) = substitute(&runs, |f| value_at(f, page)) {
                        for (range, value) in subs.into_iter().rev() {
                            let at = range.clone();
                            let new = value
                                .chars()
                                .enumerate()
                                .map(|(k, c)| (c, Some((at.start + k).min(at.end - 1))));
                            chars.splice(range, new);
                        }
                        runs = Cow::Owned(new);
                        field_chars.insert(blocks.len(), chars.clone());
                    }
                }
                let runs = faced(doc, st.as_ref(), runs);
                let label = para_label(fonts, doc, p, st.as_ref(), &runs, size, number, &mut fmt);
                if fmt.page_break_before {
                    float = None;
                }
                float = float.filter(|f| f.1 == section);
                for fig in figures(doc, p) {
                    if vertical || !matches!(fig.wrap, Wrap::Square | Wrap::Tight | Wrap::Through) {
                        continue;
                    }
                    let (x, y) = figure_at(&fig, false, &fmt, line_len);
                    let (s, top) = (fig.pt(), y + fmt.space_before);
                    let f = Float {
                        top,
                        bottom: top + s.height,
                        left: x,
                        right: x + s.width,
                    };
                    float = Some((f, section));
                }
                let around = float.map(|(f, _)| Float {
                    top: f.top - fmt.space_before,
                    bottom: f.bottom - fmt.space_before,
                    ..f
                });
                let mut l = layout_kept(fonts, &runs, size, line_len, &fmt, around.as_ref());
                let mut used = para_height(&l);
                note_cx.width = line_len;
                for (line, x, mark, paras) in note_cx.place(fonts, doc, p, &mut l, &chars, size) {
                    note_marks.push((blocks.len(), line, x, mark));
                    // shortcut: 縦書きは脚注を描かない。
                    for gl in paras.into_iter().filter(|_| !vertical) {
                        notes.push(Note {
                            block: blocks.len(),
                            line,
                            heights: gl.para.heights.clone(),
                            sep: sep_h,
                        });
                        note_glyphs.push(gl);
                    }
                }
                labels.resize(glyphs.len(), None);
                labels.push(label);
                decorations.resize(glyphs.len(), None);
                decorations.push(decoration_bytes(&runs));
                let b = para_props(doc, p, st.as_ref(), None).borders;
                borders.resize(glyphs.len(), None);
                borders.push(b);
                let para = blocks.len();
                blocks.push(Block::Para(l.para.clone()));
                glyphs.push(Some(l));
                marks.push(m);
                // 図は段落の後ろに、高さを持つブロックとして差し込む（折り返しに応じて流れに影響する）
                for fig in figures(doc, p) {
                    let size = fig.pt();
                    let flow = figure_block(&fig.wrap, size.height);
                    let (x, y) = figure_at(&fig, flow.is_some(), &fmt, line_len);
                    let block = if flow.is_some() { blocks.len() } else { para };
                    let source = fig
                        .run
                        .filter(|_| !matches!(fig.wrap, Wrap::Behind))
                        .map(|r| (body_index, r));
                    if let Some(data) = fig.data {
                        pictures.push(Picture {
                            block,
                            data,
                            crop: fig.crop,
                            x,
                            y,
                            size,
                            // 前面のほかは、文字が読めるよう後ろに描く。
                            behind: !matches!(fig.wrap, Wrap::InFront) && flow.is_none(),
                            source,
                        });
                    }
                    if let Some(fb) = flow {
                        used += size.height;
                        blocks.push(fb);
                        glyphs.push(None);
                        marks.push(None);
                    }
                }
                float = float.and_then(|(mut f, s)| {
                    f.top -= used;
                    f.bottom -= used;
                    (f.bottom > 0.0).then_some((f, s))
                });
            }
            DocBlock::Table(t) => {
                float = None;
                note_cx.width = line_len;
                let (mut tg, cell_notes) =
                    layout_table(fonts, doc, t, &cell_numbers, line_len, view, &mut note_cx);
                tg.body_index = body_index;
                for (row, gl) in cell_notes.into_iter().filter(|_| !vertical) {
                    notes.push(Note {
                        block: blocks.len(),
                        line: row,
                        heights: gl.para.heights.clone(),
                        sep: sep_h,
                    });
                    note_glyphs.push(gl);
                }
                blocks.push(Block::Table(
                    tg.rows
                        .iter()
                        .zip(&t.rows)
                        .map(|((height, _), r)| crate::pagination::RowItem {
                            height: *height,
                            is_header: r.is_header,
                        })
                        .collect(),
                ));
                tables.resize(glyphs.len(), None);
                tables.push(Some(tg));
                glyphs.push(None);
                marks.push(None);
            }
            DocBlock::Other(_) => {}
        }
        // コンテンツコントロールとテキストボックスの中の文章は、表示だけの段落として続ける。
        for p in doc.wrapped_after(b) {
            float = None;
            let l = layout_para(fonts, doc, p, &p.runs, line_len);
            frozen.insert(blocks.len());
            labels.resize(glyphs.len(), None);
            decorations.resize(glyphs.len(), None);
            decorations.push(decoration_bytes(&p.runs));
            blocks.push(Block::Para(l.para.clone()));
            glyphs.push(Some(l));
            marks.push(None);
        }
        block_sections.resize(blocks.len(), section);
    }
    // 文末脚注は本文の後ろに段落として続ける。前に区切り線の空の段落を置く。
    let mut endnote_rule = None;
    if !note_cx.endnotes.is_empty() {
        let gl = layout_para(fonts, doc, &Paragraph::default(), &blank, 400.0);
        endnote_rule = Some(blocks.len());
        blocks.push(Block::Para(gl.para.clone()));
        glyphs.push(Some(gl));
        marks.push(None);
    }
    for gl in note_cx.endnotes {
        blocks.push(Block::Para(gl.para.clone()));
        glyphs.push(Some(gl));
        marks.push(None);
    }
    block_sections.resize(blocks.len(), geos.len() - 1);
    // 縦書きの文書でも、ヘッダーフッターは横組みで描く（縦書き用の字形を使わない）。
    fonts.vertical = false;
    let sections = layout_sections(fonts, doc, geos);
    BodyLayout {
        geo: sections[0].geo.clone(),
        sections,
        field_chars,
        block_sections,
        blocks,
        glyphs,
        marks,
        labels,
        tables,
        pictures,
        decorations,
        borders,
        notes,
        note_glyphs,
        note_marks,
        endnote_rule,
        frozen,
        vertical,
        even_odd: doc.even_odd_headers,
    }
}

/// 節ごとのヘッダーフッター。指定の無い（種類, 適用先）は前の節のものを引き継ぐ（Word と同じ）。
/// どの節からも参照されない部品は、部品自身の種類で最初の節に使う。
fn layout_sections(
    fonts: &mut Fonts,
    doc: &Document,
    geos: Vec<PageGeometry>,
) -> Vec<SectionLayout> {
    type Use = (HeaderFooterKind, HeaderFooterScope, usize);
    let referenced = |part: &str| {
        doc.sections
            .iter()
            .flat_map(|s| &s.header_footer_refs)
            .any(|r| r.part.as_deref() == Some(part))
    };
    let mut current: Vec<Use> = doc
        .headers_footers
        .iter()
        .enumerate()
        .filter(|(_, h)| !referenced(&h.source.part))
        .map(|(i, h)| (h.kind.clone(), h.scope.clone(), i))
        .collect();
    let mut out: Vec<SectionLayout> = vec![];
    for (si, geo) in geos.into_iter().enumerate() {
        let section = doc.sections.get(si);
        for r in section.into_iter().flat_map(|s| &s.header_footer_refs) {
            let Some(i) = doc
                .headers_footers
                .iter()
                .position(|h| r.part.as_deref() == Some(h.source.part.as_str()))
            else {
                continue;
            };
            current.retain(|u| (&u.0, &u.1) != (&r.kind, &r.scope));
            current.push((r.kind.clone(), r.scope.clone(), i));
        }
        let width = geo.width - geo.margins[1] - geo.margins[3];
        let header_footers: Vec<HfLayout> = current
            .iter()
            .map(|(kind, scope, i)| HfLayout {
                kind: kind.clone(),
                scope: scope.clone(),
                paras: hf_paragraphs(&doc.headers_footers[*i])
                    .zip(hf_numbers(doc, &doc.headers_footers[*i]))
                    .map(|(p, number)| {
                        let st = doc.resolve_style(p.style_id.as_deref());
                        let (size, mut fmt) =
                            (para_size(doc, st.as_ref()), para_fmt(doc, p, st.as_ref()));
                        let runs = faced(doc, st.as_ref(), Cow::Borrowed(p.runs.as_slice()));
                        let label =
                            para_label(fonts, doc, p, st.as_ref(), &runs, size, number, &mut fmt);
                        let live = p
                            .runs
                            .iter()
                            .any(|r| r.field.is_some() || r.new_field.is_some())
                            .then(|| LiveRuns {
                                runs: runs.to_vec(),
                                size,
                                width,
                                fmt: fmt.clone(),
                            });
                        let (figures, figures_height) = stacked_figures(doc, p, &fmt, width);
                        HfPara {
                            figures,
                            figures_height,
                            glyphs: layout_kept(fonts, &runs, size, width, &fmt, None),
                            label,
                            live,
                        }
                    })
                    .collect(),
            })
            .collect();
        let distance = |v: Option<u32>| v.map_or(HF_DISTANCE_PT, |v| v as f32 / 20.0);
        let (header_distance, footer_distance) = (
            distance(section.and_then(|s| s.header_distance)),
            distance(section.and_then(|s| s.footer_distance)),
        );
        let mut geo = geo;
        if !fonts.vertical {
            clear_header_footer(&mut geo, &header_footers, header_distance, footer_distance);
        }
        let continues = section.is_some_and(|s| s.break_kind == SectionBreak::Continuous)
            && out.last().is_some_and(|p| p.geo == geo);
        out.push(SectionLayout {
            title_pg: section.is_some_and(|s| s.title_pg),
            header_distance,
            footer_distance,
            header_footers,
            continues,
            page_start: section.and_then(|s| s.page_start),
            page_fmt: section.and_then(|s| s.page_fmt.clone()),
            even_geo: doc.mirror_margins.then(|| {
                let mut g = geo.clone();
                g.margins.swap(1, 3);
                g
            }),
            geo,
        });
    }
    out
}

/// 背の高いヘッダー・フッターは、Word と同じく本文を押し下げる（上げる）。
/// shortcut: 先頭ページ別・偶数ページ別があれば一番高い物に合わせる。余白は紙の4割まで。
fn clear_header_footer(geo: &mut PageGeometry, hf: &[HfLayout], header: f32, footer: f32) {
    let limit = geo.height * 0.4;
    for (kind, side, from_edge) in [
        (HeaderFooterKind::Header, 0, header),
        (HeaderFooterKind::Footer, 2, footer),
    ] {
        let tallest = hf
            .iter()
            .filter(|h| h.kind == kind)
            .map(|h| {
                h.paras
                    .iter()
                    .map(|p| p.glyphs.para.heights.iter().sum::<f32>() + p.figures_height)
                    .sum::<f32>()
            })
            .fold(0.0, f32::max);
        if tallest > 0.0 {
            geo.margins[side] = geo.margins[side].max((from_edge + tallest).min(limit));
        }
    }
}

/// ヘッダーフッターの表示する段落（`sdt` の中は、その `sdt` が残っている所に出す）。
fn hf_paragraphs(h: &HeaderFooter) -> impl Iterator<Item = &Paragraph> {
    h.blocks.iter().flat_map(|b| {
        let (own, at) = match b {
            DocBlock::Paragraph(p) => (Some(p), None),
            DocBlock::Other(s) => (None, Some(s.index)),
            DocBlock::Table(_) => (None, None),
        };
        let inner = h.wrapped.iter().filter(move |w| Some(w.0) == at);
        own.into_iter().chain(inner.map(|w| &w.1))
    })
}

/// `hf_paragraphs` と同じ並びの番号。部品ごとに 1 から数える。
fn hf_numbers(doc: &Document, h: &HeaderFooter) -> Vec<Option<String>> {
    crate::numbering::labels(&Document {
        numbering: doc.numbering.clone(),
        styles: doc.styles.clone(),
        body: hf_paragraphs(h)
            .map(|p| DocBlock::Paragraph(p.clone()))
            .collect(),
        ..Default::default()
    })
}

/// 行 `byte` の位置に番号の幅だけ隙間を空け、（行, 行の原点からの x, 番号の配置）を返す。
/// shortcut: 行は分け直さないので、詰まった行は番号の幅だけ右の余白にはみ出す。
fn note_mark(
    fonts: &mut Fonts,
    gl: &mut GlyphLayout,
    byte: usize,
    number: &str,
    size: f32,
) -> (usize, f32, GlyphLayout) {
    let run = Run {
        text: number.into(),
        vert_align: Some(VertAlign::Superscript),
        ..Default::default()
    };
    let mark = layout_kept(fonts, &[run], size, f32::MAX, &ParaFormat::default(), None);
    let width: f32 = mark
        .lines
        .iter()
        .flat_map(|l| &l.runs)
        .flat_map(|r| &r.glyphs)
        .map(|g| g.advance)
        .sum();
    // 直前の文字がある行（番号は前の語に付く）。
    let line = gl
        .para
        .ranges
        .iter()
        .position(|r| r.contains(&byte.saturating_sub(1)))
        .unwrap_or(0);
    let mut at = gl.para.ranges.get(line).map_or(0, |r| r.start);
    let (mut end, mut next) = (gl.para.fmt.first_line.max(0.0), None);
    if line > 0 {
        end = 0.0;
    }
    for r in Arc::make_mut(&mut gl.lines)
        .get_mut(line)
        .into_iter()
        .flat_map(|l| &mut l.runs)
    {
        for g in &mut r.glyphs {
            if at + g.text_range.start < byte {
                end = g.x + g.advance;
            } else {
                next.get_or_insert(g.x);
                g.x += width;
            }
        }
        at += r.text.len();
    }
    (line, next.unwrap_or(end), mark)
}

/// 脚注の番号と本文を、参照のある段落（本文とセル）ごとに用意する。
struct NoteCx {
    /// (id, 文末脚注) ごとの表示の番号。
    numbers: HashMap<(i32, bool), usize>,
    /// 脚注の本文の折り返し幅（段の幅）。
    width: f32,
    /// 本文の後ろに続ける文末脚注の段落（参照の順）。
    endnotes: Vec<GlyphLayout>,
}

impl NoteCx {
    /// `p` の参照ごとに、番号の隙間を `l` に空けて (行, x, 番号, 脚注の段落) を返す。
    /// 文末脚注の段落は `endnotes` にためる。
    fn place(
        &mut self,
        fonts: &mut Fonts,
        doc: &Document,
        p: &Paragraph,
        l: &mut GlyphLayout,
        chars: &[(char, Option<usize>)],
        size: f32,
    ) -> Vec<(usize, f32, GlyphLayout, Vec<GlyphLayout>)> {
        let mut out = vec![];
        let mut offset = 0;
        for r in &p.runs {
            offset += r.text.chars().count();
            let Some(nr) = r.note_ref.filter(|_| !r.hidden) else {
                continue;
            };
            let Some(&n) = self.numbers.get(&(nr.id, nr.endnote)) else {
                continue;
            };
            let number = if nr.endnote {
                crate::numbering::format("lowerRoman", n as u32)
            } else {
                n.to_string()
            };
            let byte = chars
                .iter()
                .take_while(|c| c.1.is_none_or(|i| i < offset))
                .map(|c| c.0.len_utf8())
                .sum();
            let (line, x, mark) = note_mark(fonts, l, byte, &number, size);
            let note = doc
                .footnotes
                .iter()
                .find(|f| f.id == nr.id && f.endnote == nr.endnote);
            let mut paras = note.map_or_else(Vec::new, |note| {
                note_paras(fonts, doc, &note.blocks, &number, self.width)
            });
            if nr.endnote {
                self.endnotes.append(&mut paras);
            }
            out.push((line, x, mark, paras));
        }
        out
    }
}

/// 脚注の段落。最初の段落の頭に番号を付ける。
fn note_paras(
    fonts: &mut Fonts,
    doc: &Document,
    blocks: &[DocBlock],
    number: &str,
    width: f32,
) -> Vec<GlyphLayout> {
    let paras = blocks.iter().filter_map(|b| match b {
        DocBlock::Paragraph(p) => Some(p),
        _ => None,
    });
    paras
        .enumerate()
        .map(|(i, p)| {
            let mut runs = p.runs.clone();
            if i == 0 {
                runs.insert(
                    0,
                    Run {
                        text: number.into(),
                        vert_align: Some(VertAlign::Superscript),
                        ..Default::default()
                    },
                );
            }
            layout_para(fonts, doc, p, &runs, width)
        })
        .collect()
}

struct Figure {
    run: Option<usize>,
    wrap: Wrap,
    /// 大きさ・位置（EMU）。
    size: (u64, u64),
    offset: Option<(i64, i64)>,
    /// 中身が無い（外部・読めない）図は場所だけ取る。
    data: Option<Arc<[u8]>>,
    crop: [i32; 4],
}

impl Figure {
    fn pt(&self) -> Size {
        Size {
            width: self.size.0 as f32 / EMU_PER_PT,
            height: self.size.1 as f32 / EMU_PER_PT,
        }
    }
}

/// 幅 `width` の段かセルの左端と、段落の上端からの図の位置。流れる図は段落の揃えに合わせる。
/// shortcut: 浮動の図の位置は段と段落が基準とみなす（`relativeFrom` はモデルに無い）。
fn figure_at(fig: &Figure, flow: bool, fmt: &ParaFormat, width: f32) -> (f32, f32) {
    if !flow {
        let (x, y) = fig.offset.unwrap_or_default();
        return (x as f32 / EMU_PER_PT, y as f32 / EMU_PER_PT);
    }
    let free = (width - fmt.indent_left - fig.pt().width).max(0.0);
    let dx = match fmt.align {
        Align::Center => free / 2.0,
        Align::Right => free,
        _ => 0.0,
    };
    (fmt.indent_left + dx, 0.0)
}

/// セルやヘッダーフッターの段落の図。流れる図は段落の下に積み、その高さの合計も返す。
fn stacked_figures(
    doc: &Document,
    p: &Paragraph,
    fmt: &ParaFormat,
    width: f32,
) -> (Vec<CellFigure>, f32) {
    let mut figures_height = 0.0;
    let figures = figures(doc, p)
        .map(|fig| {
            let size = fig.pt();
            let flow = figure_block(&fig.wrap, size.height).is_some();
            let (x, y) = figure_at(&fig, flow, fmt, width);
            let y = if flow { figures_height } else { y };
            if flow {
                figures_height += size.height;
            }
            CellFigure {
                x,
                y,
                size,
                flow,
                behind: !matches!(fig.wrap, Wrap::InFront) && !flow,
                data: fig.data,
                crop: fig.crop,
            }
        })
        .collect();
    (figures, figures_height)
}

/// 段落の図: 読み込んだ画像と、まだ保存していない挿入した画像。
fn figures<'a>(doc: &'a Document, p: &'a Paragraph) -> impl Iterator<Item = Figure> + 'a {
    // `pictures_of` はランの順（ランの無い画像は最後）。
    let runs = p
        .runs
        .iter()
        .enumerate()
        .filter(|(_, r)| r.image.is_some_and(|i| p.images.contains(&i)) && r.text.is_empty())
        .map(|(i, _)| Some(i))
        .chain(std::iter::repeat(None));
    let shown = |img: &crate::model::Image| {
        let at = img.source.index;
        !p.runs.iter().any(|r| r.hidden && r.source.index == at)
    };
    let loaded = doc.pictures_of(p).zip(runs).filter(move |(i, _)| shown(i));
    let loaded = loaded.map(|(img, run)| Figure {
        run,
        wrap: img.wrap.clone(),
        size: img.size.unwrap_or_default(),
        offset: img.offset,
        data: img.part.as_ref().and_then(|p| doc.media.get(p)).cloned(),
        crop: img.crop,
    });
    let new = p
        .runs
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.hidden)
        .filter_map(|(i, r)| Some((i, r.picture, r.new_image.as_ref()?)))
        .map(|(i, edit, img)| Figure {
            run: Some(i),
            wrap: img.wrap.clone().unwrap_or(Wrap::Inline),
            size: (img.cx, img.cy),
            offset: edit.and_then(|e| e.offset),
            data: Some(Arc::from(img.bytes.as_slice())),
            crop: [0; 4],
        });
    loaded.chain(new)
}

/// 隠し文字（ランか段落スタイルの `vanish`）の中身を抜いた写し。無ければ写さない。
fn without_hidden<'a>(st: Option<&Style>, runs: Cow<'a, [Run]>) -> Cow<'a, [Run]> {
    let all = st.and_then(|s| s.vanish) == Some(true);
    let hides = |r: &Run| {
        (all || r.hidden)
            && !(r.text.is_empty()
                && r.note_ref.is_none()
                && r.new_image.is_none()
                && r.field.is_none()
                && r.new_field.is_none())
    };
    if !runs.iter().any(hides) {
        return runs;
    }
    let mut runs = runs.into_owned();
    for r in runs.iter_mut().filter(|r| hides(r)) {
        r.text.clear();
        (r.note_ref, r.new_image, r.field, r.new_field) = (None, None, None, None);
    }
    Cow::Owned(runs)
}

/// ランに使うフォントと太字・斜体を決めた写し: ランの指定 → 段落スタイル → 文書の既定。変わらなければ写さない。
/// shortcut: ランの太字・斜体は「無し」と「指定なし」を区別できないので、スタイルの太字はランで打ち消せない。
fn faced<'a>(doc: &Document, st: Option<&Style>, runs: Cow<'a, [Run]>) -> Cow<'a, [Run]> {
    let runs = without_hidden(st, runs);
    let base = st.map_or_else(
        || doc.default_face.clone(),
        |s| s.face.or(&doc.default_face),
    );
    let theme = |name: Option<String>| match name {
        Some(n) => match n.strip_prefix('+') {
            Some(key) => doc.theme_fonts.get(key).cloned(),
            None => Some(n),
        },
        None => None,
    };
    let of = |r: &Run| {
        let own = match &r.face {
            f if *f == Face::default() => Face {
                latin: r.font.clone(),
                east_asia: r.font.clone(),
            },
            f => f.clone(),
        };
        let f = own.or(&base);
        Face {
            latin: theme(f.latin),
            east_asia: theme(f.east_asia),
        }
    };
    let bold = st.and_then(|s| s.bold) == Some(true);
    let italic = st.and_then(|s| s.italic) == Some(true);
    let color = st.and_then(|s| s.color.as_ref());
    if runs.iter().all(|r| {
        of(r) == r.face
            && (r.bold || !bold)
            && (r.italic || !italic)
            && (r.color.is_some() || color.is_none())
            && r.md_link.is_none()
    }) {
        return runs;
    }
    let mut runs = runs.into_owned();
    for r in &mut runs {
        r.face = of(r);
        r.bold |= bold;
        r.italic |= italic;
        // Markdown のリンクは色と下線。画像は取りに行かず（AC-028）、代わりの文字を灰色にする（枠は線で描く）。
        if let Some(link) = &r.md_link {
            let color = if link.image {
                IMAGE_ALT_COLOR
            } else {
                LINK_COLOR
            };
            r.color.get_or_insert_with(|| color.into());
            r.underline |= !link.image;
        }
        if r.color.is_none() {
            r.color = color.cloned();
        }
    }
    Cow::Owned(runs)
}

/// 段落をスタイルの書式と大きさで `width` に配置する（ヘッダーフッター・表のセル）。
fn layout_para(
    fonts: &mut Fonts,
    doc: &Document,
    p: &Paragraph,
    runs: &[Run],
    width: f32,
) -> GlyphLayout {
    let st = doc.resolve_style(p.style_id.as_deref());
    let size = para_size(doc, st.as_ref());
    let runs = faced(doc, st.as_ref(), Cow::Borrowed(runs));
    let fmt = para_fmt(doc, p, st.as_ref());
    layout_kept(fonts, &runs, size, width, &fmt, None)
}

/// 段落の書式に、文書の既定のタブ間隔を足す。
fn para_fmt(doc: &Document, p: &Paragraph, st: Option<&Style>) -> ParaFormat {
    para_fmt_in(doc, p, st, None)
}

/// 直接の指定 → 段落スタイル → 表スタイル（`table`）→ 文書の既定の順。
fn para_fmt_in(
    doc: &Document,
    p: &Paragraph,
    st: Option<&Style>,
    table: Option<&Style>,
) -> ParaFormat {
    let mut merged = p.clone();
    merged.props = para_props(doc, p, st, table);
    let mut fmt = merged.para_format(None);
    if let Some(t) = doc.default_tab_stop.filter(|&t| t > 0) {
        fmt.default_tab = t as f32 / 20.0;
    }
    fmt
}

fn para_props(
    doc: &Document,
    p: &Paragraph,
    st: Option<&Style>,
    table: Option<&Style>,
) -> ParaProps {
    let none = ParaProps::default();
    let of = |s: Option<&Style>| s.map_or(none.clone(), |s| s.para.clone());
    p.props.or(&of(st).or(&of(table).or(&doc.default_para)))
}

fn para_size(doc: &Document, st: Option<&Style>) -> f32 {
    st.and_then(|s| s.size)
        .or(doc.default_size)
        .map_or(DEFAULT_SIZE_PT, |h| h as f32 / 2.0)
}

/// 見せ方に応じたランと、変更履歴があればバイトごとの種類。
fn shown_runs(p: &Paragraph, view: RevisionView) -> (Cow<'_, [Run]>, Option<Vec<SegKind>>) {
    if p.revisions.is_empty() {
        return (Cow::Borrowed(&p.runs), None);
    }
    let (runs, kinds) = view_runs(p, view);
    (Cow::Owned(runs), Some(kinds))
}

/// 見せ方に応じた（文字, 本文の中の文字番号）。
fn plain_chars(p: &Paragraph, view: RevisionView) -> Vec<(char, Option<usize>)> {
    view_chars(p, view)
        .into_iter()
        .map(|(c, _, i)| (c, i))
        .collect()
}

fn para_height(gl: &GlyphLayout) -> f32 {
    gl.para.fmt.space_before + gl.para.heights.iter().sum::<f32>() + gl.para.fmt.space_after
}

/// 記号か番号を配置し、`fmt` の字下げを合わせる。
#[allow(clippy::too_many_arguments)]
fn para_label(
    fonts: &mut Fonts,
    doc: &Document,
    p: &Paragraph,
    st: Option<&Style>,
    runs: &[Run],
    size: f32,
    number: Option<String>,
    fmt: &mut ParaFormat,
) -> Option<(f32, GlyphLayout)> {
    let text = number.filter(|t| !t.is_empty())?;
    let size = runs
        .first()
        .and_then(|r| r.size)
        .map_or(size, |h| h as f32 / 2.0);
    let props = st.map_or_else(|| p.props.clone(), |s| p.props.or(&s.para));
    // 番号の定義の字下げはモデルに無いので、指定が無ければ Word の既定（段ごとに 36pt、ぶら下げ 18pt）。
    if props.left.is_none() && props.first_line.is_none() {
        let level = doc.numbering_of(p).map_or(0, |n| n.level.min(8));
        fmt.indent_left = LIST_INDENT_PT * (level + 1) as f32;
        fmt.first_line = -LIST_HANGING_PT;
    }
    Some(list_label(fonts, text, size, fmt))
}

/// セルの段落。図は本文と同じく、流れるものは段落の後ろに積み、ほかは段落の上端からの位置に置く。
#[allow(clippy::too_many_arguments)]
fn cell_para(
    fonts: &mut Fonts,
    doc: &Document,
    block: usize,
    p: &Paragraph,
    number: Option<String>,
    width: f32,
    view: RevisionView,
    notes: &mut NoteCx,
    table: Option<&Style>,
    look: Option<&CellLook>,
) -> (CellPara, Vec<GlyphLayout>) {
    let (runs, marks) = shown_runs(p, view);
    let st = doc.resolve_style(p.style_id.as_deref());
    let mut fmt = para_fmt_in(doc, p, st.as_ref(), table);
    let size = para_size(doc, st.as_ref());
    let mut runs = faced(doc, st.as_ref(), runs);
    if let Some(k) = look.filter(|k| k.bold || k.color.is_some()) {
        for r in runs.to_mut() {
            r.bold |= k.bold;
            r.color = r.color.take().or_else(|| k.color.clone());
        }
    }
    let label = para_label(fonts, doc, p, st.as_ref(), &runs, size, number, &mut fmt);
    let mut gl = layout_kept(fonts, &runs, size, width, &fmt, None);
    let chars = if p.runs.iter().any(|r| r.note_ref.is_some()) {
        plain_chars(p, view)
    } else {
        vec![]
    };
    let (mut note_marks, mut note_paras) = (vec![], vec![]);
    for (line, x, mark, paras) in notes.place(fonts, doc, p, &mut gl, &chars, size) {
        note_marks.push((line, x, mark));
        note_paras.extend(paras);
    }
    let (figures, figures_height) = stacked_figures(doc, p, &fmt, width);
    let para = CellPara {
        block,
        nested: false,
        gl,
        marks,
        decorations: decoration_bytes(&runs),
        label,
        figures,
        figures_height,
        note_marks,
    };
    (para, note_paras)
}

/// 入れ子の表の段落を順に集める。`block` は外側のセルの中の表の位置。
fn nested_paras<'a>(t: &'a Table, block: usize, out: &mut Vec<(usize, bool, &'a Paragraph)>) {
    for b in t.rows.iter().flat_map(|r| &r.cells).flatten() {
        match b {
            DocBlock::Paragraph(p) => out.push((block, true, p)),
            DocBlock::Table(t) => nested_paras(t, block, out),
            DocBlock::Other(_) => {}
        }
    }
}

/// 列の幅は編集で決めた値、無ければ等分。行の高さはセルの中身と `trHeight` から決める。
/// 罫線は指定が無ければ 0.5pt の黒（表スタイルの罫線は読み込んでいない）。
/// shortcut: 入れ子の表は表として組まず、中の段落をセルの順に縦に並べて描く（編集はできない）。
/// 直すときは `CellPara` に表を持たせて `layout_table` を再帰する。
fn layout_table(
    fonts: &mut Fonts,
    doc: &Document,
    t: &Table,
    numbers: &crate::numbering::CellLabels,
    width: f32,
    view: RevisionView,
    notes: &mut NoteCx,
) -> (TableGlyphs, Vec<(usize, GlyphLayout)>) {
    let l = &t.layout;
    let ncols = t.cols();
    let w: Vec<f32> = (0..ncols)
        .map(|c| {
            l.col_widths
                .get(c)
                .copied()
                .flatten()
                .map_or(width / ncols as f32, |t| t as f32 / 20.0)
        })
        .collect();
    let merges = t.merge_map();
    let style = l
        .style
        .as_deref()
        .and_then(|id| doc.resolve_style(Some(id)));
    let fills: HashMap<_, _> = l.fills.iter().map(|f| ((f.0, f.1), &f.2)).collect();
    let mut rows = vec![];
    // shortcut: 縦に結合したセルの脚注は、結合の先頭の行のページに置く。
    let mut row_notes = vec![];
    for (ri, row) in t.rows.iter().enumerate() {
        let mut cells = vec![];
        let spare = width - w.iter().sum::<f32>();
        let mut x = match l.align {
            Some(Align::Center) => spare / 2.0,
            Some(Align::Right) => spare,
            _ => 0.0,
        };
        for (ci, cell) in row.cells.iter().enumerate() {
            let cx = x;
            x += w.get(ci).copied().unwrap_or(0.0);
            let merge = merges.get(&(ri, ci));
            if ci < row.grid_before || merge.is_some_and(|m| (m.row, m.col) != (ri, ci)) {
                continue; // 行の前の空きと、結合で隠れるセル
            }
            let (row_span, col_span) = merge.map_or((1, 1), |m| (m.row_span, m.col_span));
            let width: f32 = w.iter().skip(ci).take(col_span).sum();
            let inner = (width - CELL_PAD_PT * 2.0).max(1.0);
            let mut shown = vec![];
            let origin = row.from(ci).first().copied();
            let look = origin.and_then(|o| l.looks.get(&o));
            for (block, b) in cell.iter().enumerate() {
                match b {
                    DocBlock::Paragraph(p) => shown.push((block, false, p)),
                    DocBlock::Table(t) => nested_paras(t, block, &mut shown),
                    DocBlock::Other(_) => {}
                }
                // このブロックの位置にあった欄の段落（編集できない）。
                let s = match b {
                    DocBlock::Paragraph(p) => &p.source,
                    DocBlock::Table(t) => &t.source,
                    DocBlock::Other(s) => s,
                };
                if let Some(origin) = origin
                    && s.part == t.source.part
                {
                    let here = doc
                        .cell_wrapped
                        .iter()
                        .filter(|w| w.table == t.source && w.cell == origin && w.at == s.index);
                    shown.extend(here.map(|w| (block, true, &w.para)));
                }
            }
            let paras = shown
                .into_iter()
                .map(|(block, nested, p)| {
                    let number = (!nested)
                        .then(|| numbers.get(&(ri, ci, block)).cloned())
                        .flatten();
                    let (mut para, found) = cell_para(
                        fonts,
                        doc,
                        block,
                        p,
                        number,
                        inner,
                        view,
                        notes,
                        style.as_ref(),
                        look,
                    );
                    para.nested = nested;
                    row_notes.extend(found.into_iter().map(|gl| (ri, gl)));
                    para
                })
                .collect();
            let fill = fills
                .get(&(ri, ci))
                .copied()
                .or(look.and_then(|k| k.fill.as_ref()))
                .and_then(|f| parse_color(f));
            cells.push(CellGlyphs {
                index: ci,
                x: cx,
                width,
                row_span,
                fill,
                valign: look.map_or(CellVAlign::Top, |k| k.valign),
                paras,
            });
        }
        let height = cells
            .iter()
            .filter(|c| c.row_span == 1)
            .map(|c| c.paras.iter().map(CellPara::height).sum())
            .fold(0.0, f32::max);
        let height = match row.height {
            Some((h, true)) => h as f32 / 20.0,
            Some((h, false)) => height.max(h as f32 / 20.0),
            None => height,
        };
        rows.push((height, cells));
    }
    // 縦に結合したセルが入り切らなければ、範囲の最後の行を伸ばす。
    for ri in 0..rows.len() {
        for ci in 0..rows[ri].1.len() {
            let c = &rows[ri].1[ci];
            if c.row_span < 2 {
                continue;
            }
            let need: f32 = c.paras.iter().map(CellPara::height).sum();
            let end = (ri + c.row_span).min(rows.len());
            let have: f32 = rows[ri..end].iter().map(|r| r.0).sum();
            if need > have {
                rows[end - 1].0 += need - have;
            }
        }
    }
    let border = match &l.border {
        Some(b) => (b.width > 0).then(|| {
            let color = parse_color(&b.color).unwrap_or(Color::BLACK);
            (b.width as f32 / 8.0, color)
        }),
        None => Some((0.5, Color::BLACK)),
    };
    let table = TableGlyphs {
        body_index: 0,
        rows,
        border,
    };
    (table, row_notes)
}

/// ページに描くセル1つ。縦に結合してページをまたぐセルは、ページごとに分かれる。
struct CellPart<'a> {
    row: usize,
    cell: &'a CellGlyphs,
    rect: TextRect,
    /// セルの中身のうち、ここに描く高さの範囲（セルの上端から。終わりが無限大なら残り全部）。
    from: f32,
    to: f32,
    /// 次のページで繰り返した見出し行。
    repeated: bool,
}

/// 表の行（繰り返す見出し行が先）を段の左端 `x0`・高さ `top` から並べたときのセル。
/// 描画・当たり判定・キャレットはすべてこれを使う。
fn cell_parts(
    t: &TableGlyphs,
    repeated: Range<usize>,
    rows: Range<usize>,
    x0: f32,
    top: f32,
) -> Vec<CellPart<'_>> {
    let height =
        |r: Range<usize>| -> f32 { t.rows.get(r).into_iter().flatten().map(|r| r.0).sum() };
    let mut out = vec![];
    let mut group_top = top;
    for (group, repeated) in [(repeated, true), (rows, false)] {
        for (r, (_, cells)) in t.rows.iter().enumerate().take(group.end) {
            for c in cells {
                let end = (r + c.row_span).min(t.rows.len());
                if end <= group.start {
                    continue;
                }
                let (a, b) = (r.max(group.start), end.min(group.end));
                out.push(CellPart {
                    row: r,
                    cell: c,
                    rect: TextRect {
                        x: x0 + c.x,
                        y: group_top + height(group.start..a),
                        width: c.width,
                        height: height(a..b),
                    },
                    from: height(r..a),
                    to: if b == end {
                        f32::INFINITY
                    } else {
                        height(r..b)
                    },
                    repeated,
                });
            }
        }
        group_top += height(group);
    }
    out
}

/// セルの中の1行の置き場所。
pub(crate) struct CellLine {
    /// `CellGlyphs::paras` の番号と、その段落の中の行。
    pub para: usize,
    pub line: usize,
    /// 行の文字の原点と上端。
    pub x: f32,
    pub top: f32,
    pub height: f32,
    /// セルの内側（余白を除く）の左端と幅。
    pub col: (f32, f32),
    pub repeated: bool,
}

/// `part` に描く行。ページの境目にかかる行は次のページへ送る。
/// shortcut: 送った分だけ続きの行も下がるので、最後の行がセルの下に1行ぶんまではみ出すことがある。
/// 直すときは、ページ割りの後で縦に結合した行の高さを決め直す。
fn part_lines(part: &CellPart) -> Vec<CellLine> {
    part_contents(part).0
}

/// `part` に描く行と、図（段落, 図の番号, 左上）。
fn part_contents(part: &CellPart) -> (Vec<CellLine>, Vec<(usize, usize, Point)>) {
    const EPS: f32 = 1e-3;
    let (mut out, mut figures) = (vec![], vec![]);
    // 中央・下寄せ。ページで分かれたセルは上寄せのまま。
    let frac = match part.cell.valign {
        _ if part.from != 0.0 || part.to != f32::INFINITY => 0.0,
        CellVAlign::Top => 0.0,
        CellVAlign::Center => 0.5,
        CellVAlign::Bottom => 1.0,
    };
    let content: f32 = part.cell.paras.iter().map(CellPara::height).sum();
    let (mut v, mut shift) = ((part.rect.height - content).max(0.0) * frac, None);
    let shows =
        |bottom: f32| (part.from == 0.0 || bottom > part.from + EPS) && bottom <= part.to + EPS;
    for (k, p) in part.cell.paras.iter().enumerate() {
        v += p.gl.para.fmt.space_before;
        let para_top = v;
        for (line, &height) in p.gl.para.heights.iter().enumerate() {
            let bottom = v + height;
            if shows(bottom) {
                let shift = *shift.get_or_insert((part.from - v).max(0.0));
                let x = part.rect.x + CELL_PAD_PT;
                out.push(CellLine {
                    para: k,
                    line,
                    x: x + p.gl.para.fmt.indent_left,
                    top: part.rect.y + v - part.from + shift,
                    height,
                    col: (x, (part.rect.width - CELL_PAD_PT * 2.0).max(1.0)),
                    repeated: part.repeated,
                });
            }
            v = bottom;
        }
        v += p.gl.para.fmt.space_after;
        for (i, f) in p.figures.iter().enumerate() {
            // 流れる図は行と同じく次のページへ送る。ほかは段落の1行目と同じページに置く
            let (top, bottom) = if f.flow {
                (v + f.y, v + f.y + f.size.height)
            } else {
                let first = p.gl.para.heights.first().copied().unwrap_or(0.0);
                (para_top + f.y, para_top + first)
            };
            if shows(bottom) {
                let shift = *shift.get_or_insert((part.from - top).max(0.0));
                let at = Point {
                    x: part.rect.x + CELL_PAD_PT + f.x,
                    y: part.rect.y + top - part.from + shift,
                };
                figures.push((k, i, at));
            }
        }
        v += p.figures_height;
    }
    (out, figures)
}

fn table_items(
    t: &TableGlyphs,
    parts: &[CellPart],
    images: &mut Vec<Arc<[u8]>>,
    out: &mut Vec<DisplayItem>,
) {
    for part in parts {
        let at = part.rect;
        let path = rect(at.x, at.y, at.width, at.height);
        if let Some(color) = part.cell.fill {
            out.push(DisplayItem::Fill {
                path: path.clone(),
                paint: Paint::Solid(color),
            });
        }
        if let Some((width, color)) = t.border {
            out.push(DisplayItem::Stroke {
                path,
                paint: Paint::Solid(color),
                width,
            });
        }
        let (lines, figures) = part_contents(part);
        let mut draw = |behind: bool, out: &mut Vec<DisplayItem>| {
            for &(para, i, origin) in &figures {
                let f = &part.cell.paras[para].figures[i];
                if let Some(data) = f.data.as_ref().filter(|_| f.behind == behind) {
                    push_image(out, images, data, origin, f.size, f.crop);
                }
            }
        };
        draw(true, out);
        for l in lines {
            let p = &part.cell.paras[l.para];
            let Some(lg) = p.gl.lines.get(l.line) else {
                continue;
            };
            if let Some((lx, label)) = p.label.as_ref().filter(|_| l.line == 0)
                && let Some(m) = label.lines.first()
            {
                push_line(out, m, l.col.0 + lx, l.top + lg.baseline - m.baseline);
            }
            for (_, x, mark) in p.note_marks.iter().filter(|m| m.0 == l.line) {
                if let Some(m) = mark.lines.first() {
                    push_line(out, m, l.x + x, l.top + lg.baseline - m.baseline);
                }
            }
            if let (Some(deco), Some(r)) = (&p.decorations, p.gl.para.ranges.get(l.line)) {
                push_highlights(out, lg, r.start, deco, (l.x, l.top, l.height));
            }
            push_line(out, lg, l.x, l.top);
            let Some(r) = p.gl.para.ranges.get(l.line) else {
                continue;
            };
            if let Some(deco) = &p.decorations {
                push_decorations(out, lg, r.start, deco, l.x, l.top);
            }
            if let Some(kinds) = &p.marks {
                push_marks(out, lg, r.start, kinds, l.x, l.top);
            }
        }
        draw(false, out);
    }
}

/// このページの表と、そのセル。縦書きは表を描かないので空。
fn page_tables<'a>(
    body: &'a BodyLayout,
    laid: &'a LaidPage,
) -> impl Iterator<Item = (&'a TableGlyphs, Vec<CellPart<'a>>)> {
    let columns = laid.columns.iter().enumerate().filter(|_| !body.vertical);
    columns.flat_map(move |(c, col)| {
        col.placements.iter().filter_map(move |pl| {
            let Placement::Rows {
                block,
                rows,
                repeated,
                y,
            } = pl
            else {
                return None;
            };
            let t = body.tables.get(*block)?.as_ref()?;
            let g = body.page_geo(laid);
            let (x0, top) = (column_x(g, c), g.margins[0] + y);
            Some((t, cell_parts(t, repeated.clone(), rows.clone(), x0, top)))
        })
    })
}

/// 配置済みのセルの段落（セルの中のブロックの位置, 配置）。描かないセルは `None`。
pub(crate) fn cell_paras(body: &BodyLayout, at: CellAt) -> Option<Vec<(usize, &GlyphLayout)>> {
    let t = body
        .tables
        .iter()
        .flatten()
        .find(|t| t.body_index == at.block)?;
    let c = t.rows.get(at.row)?.1.iter().find(|c| c.index == at.cell)?;
    let own = c.paras.iter().filter(|p| !p.nested);
    Some(own.map(|p| (p.block, &p.gl)).collect())
}

/// このページに描いた、セル `at` の行。
pub(crate) fn cell_lines(body: &BodyLayout, laid: &LaidPage, at: CellAt) -> Vec<CellLine> {
    page_tables(body, laid)
        .filter(|(t, _)| t.body_index == at.block)
        .flat_map(|(_, parts)| parts)
        .filter(|p| (p.row, p.cell.index) == (at.row, at.cell))
        .flat_map(|p| {
            // 番号は `cell_paras` の並び（入れ子の表の段落を除く）に合わせる。
            let paras = &p.cell.paras;
            part_lines(&p).into_iter().filter_map(move |mut l| {
                if paras[l.para].nested {
                    return None;
                }
                l.para = paras[..l.para].iter().filter(|q| !q.nested).count();
                Some(l)
            })
        })
        .collect()
}

/// ページに描いた表のセル1つの位置。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellRect {
    /// `Document::body` の番号。
    pub block: usize,
    pub row: usize,
    /// `TableRow::cells` の添字。
    pub cell: usize,
    /// pt、原点はページの左上。
    pub rect: TextRect,
}

/// このページの表のセル（クリックの当たりと選択の枠に使う）。位置は `page_display` が描くのと同じ。
/// 結合したセルは、続きの部分もすべて先頭のセルの番号で返す（同じ番号の四角形が複数になる）。
pub fn page_cells(body: &BodyLayout, laid: &LaidPage) -> Vec<CellRect> {
    page_tables(body, laid)
        .flat_map(|(t, parts)| {
            parts.into_iter().map(|p| CellRect {
                block: t.body_index,
                row: p.row,
                cell: p.cell.index,
                rect: p.rect,
            })
        })
        .collect()
}

fn column_x(g: &PageGeometry, column: usize) -> f32 {
    g.margins[3] + column as f32 * (g.column_width() + g.column_gap)
}

/// 記号を配置し、本文の1行目が記号に重ならないように `fmt` の1行目の位置を直す。
/// 記号は1行目の始まる位置（`indent_left + first_line`）に置く。
fn list_label(
    fonts: &mut Fonts,
    text: String,
    size: f32,
    fmt: &mut ParaFormat,
) -> (f32, GlyphLayout) {
    // Word の箇条書きは Symbol・Wingdings の私用領域の文字で、同梱フォントに無いので「•」にする。
    let text = text
        .chars()
        .map(|c| match c {
            '\u{e000}'..='\u{f8ff}' => '•',
            c => c,
        })
        .collect();
    let run = Run {
        text,
        ..Default::default()
    };
    let gl = layout_kept(fonts, &[run], size, f32::MAX, &ParaFormat::default(), None);
    let width = gl
        .lines
        .iter()
        .flat_map(|l| &l.runs)
        .flat_map(|r| &r.glyphs)
        .fold(0.0, |w: f32, g| w.max(g.x + g.advance));
    let x = fmt.indent_left + fmt.first_line;
    fmt.first_line = (x + width + LABEL_GAP_PT - fmt.indent_left).max(0.0);
    (x, gl)
}

/// ページに割る（段組み込み）。セクションは新しいページから始める（`continues` の節は前の節に続ける）。
/// shortcut: 偶数・奇数ページの区切りで白紙は挟まない。用紙か段組みが変わる連続の区切りも改ページする。
pub fn paginate_body(body: &BodyLayout) -> Vec<LaidPage> {
    // 同じ流れに入るブロックの範囲と、その流れの最初の節。
    let mut flows: Vec<(usize, Range<usize>)> = vec![];
    for (i, &s) in body.block_sections.iter().enumerate() {
        match flows.last_mut() {
            Some((f, r)) if *f == s || body.sections[*f + 1..=s].iter().all(|x| x.continues) => {
                r.end = i + 1
            }
            _ => flows.push((s, i..i + 1)),
        }
    }
    if flows.is_empty() {
        flows.push((0, 0..0));
    }
    let notes_before = |block| body.notes.partition_point(|n| n.block < block);
    let secs: Vec<SectionFlow> = flows
        .iter()
        .map(|(f, r)| {
            let geo = &body.sections[*f].geo;
            SectionFlow {
                blocks: body.blocks[r.clone()].to_vec(),
                notes: body.notes[notes_before(r.start)..notes_before(r.end)]
                    .iter()
                    .map(|n| Note {
                        block: n.block - r.start,
                        ..n.clone()
                    })
                    .collect(),
                col_h: if body.vertical {
                    geo.width - geo.margins[1] - geo.margins[3]
                } else {
                    geo.column_height()
                },
                columns: geo.columns,
            }
        })
        .collect();
    let mut pages = paginate_sections(&secs);
    let mut number = 0;
    // 流れの中の番号を文書全体の番号に戻す。
    for p in &mut pages {
        let (section, range) = &flows[p.section];
        let (first_block, first_note) = (range.start, notes_before(range.start));
        p.section = *section;
        let start = body.sections[*section].page_start;
        number = start.filter(|_| p.first_in_section).unwrap_or(number + 1);
        p.page_no = number;
        for col in &mut p.columns {
            for pl in &mut col.placements {
                let (Placement::Para { block, .. } | Placement::Rows { block, .. }) = pl;
                *block += first_block;
            }
            for n in &mut col.notes {
                *n += first_note;
            }
        }
    }
    pages
}

/// 1ページぶんの描画命令。
pub fn page_display(body: &BodyLayout, laid: &LaidPage) -> DisplayList {
    let g = body.page_geo(laid);
    let mut items = vec![DisplayItem::Fill {
        path: rect(0.0, 0.0, g.width, g.height),
        paint: Paint::Solid(Color::WHITE),
    }];
    let mut images = vec![];
    picture_items(body, laid, true, &mut images, &mut items);
    for (c, col) in laid.columns.iter().enumerate() {
        let x0 = column_x(g, c);
        if body.vertical {
            vertical_items(body, g, col, &mut items);
        } else {
            column_items(body, g, col, x0, &mut images, &mut items);
        }
    }
    picture_items(body, laid, false, &mut images, &mut items);
    let mut behind = vec![];
    header_footer_items(body, laid, &mut images, &mut behind, &mut items);
    // ヘッダーフッターの背面の図（透かしなど）は白い地のすぐ上。
    items.splice(1..1, behind);
    // 全体の番号を、このページのフォントの並びの番号に直す。先頭は同梱フォント。
    let mut faces = vec![0u32];
    for item in &mut items {
        if let DisplayItem::Glyphs { font, .. } = item {
            let at = faces.iter().position(|f| *f == font.0);
            let at = at.unwrap_or_else(|| {
                faces.push(font.0);
                faces.len() - 1
            });
            *font = FontId(at as u32);
        }
    }
    DisplayList {
        size: Size {
            width: g.width,
            height: g.height,
        },
        items,
        fonts: faces.into_iter().map(face_data).collect(),
        images,
    }
}

/// このページの画像のうち、本文の後ろ（`behind`）か前のもの。
/// 表の中の画像は `table_items` が描く。
/// shortcut: 縦書きの画像は描かない。
fn picture_items(
    body: &BodyLayout,
    laid: &LaidPage,
    behind: bool,
    images: &mut Vec<Arc<[u8]>>,
    out: &mut Vec<DisplayItem>,
) {
    if body.vertical {
        return;
    }
    for (p, origin) in placed_pictures(body, laid) {
        if p.behind != behind {
            continue;
        }
        push_image(out, images, &p.data, origin, p.size, p.crop);
    }
}

/// このページの画像と左上の位置（pt）。並びは描く順。
fn placed_pictures<'a>(body: &'a BodyLayout, laid: &LaidPage) -> Vec<(&'a Picture, Point)> {
    let g = body.page_geo(laid);
    let mut out = vec![];
    for (c, col) in laid.columns.iter().enumerate() {
        let x0 = column_x(g, c);
        for pl in &col.placements {
            // ブロックの先頭が置かれた所。
            let (block, top) = match pl {
                Placement::Para { block, lines, y } if lines.start == 0 => {
                    let before = match body.glyphs.get(*block) {
                        Some(Some(gl)) if *y > 0.0 => gl.para.fmt.space_before,
                        _ => 0.0,
                    };
                    (*block, g.margins[0] + y + before)
                }
                Placement::Rows { block, rows, y, .. } if rows.start == 0 => {
                    (*block, g.margins[0] + y)
                }
                _ => continue,
            };
            out.extend(body.pictures.iter().filter(|p| p.block == block).map(|p| {
                let origin = Point {
                    x: x0 + p.x,
                    y: top + p.y,
                };
                (p, origin)
            }));
        }
    }
    out
}

/// ページを先頭から順に作る。1ページ目だけ先に使い、残りは後から取り出せる。
pub fn page_displays<'a>(
    body: &'a BodyLayout,
    laid: &'a [LaidPage],
) -> impl Iterator<Item = DisplayList> + 'a {
    laid.iter().map(|p| page_display(body, p))
}

/// このページに使うヘッダー・フッターの種類（先頭ページ別 > 奇数偶数別 > 既定）を選んで描く。
/// 該当する種類が文書に無ければ何も描かない（Word と同じく空）。
fn header_footer_items(
    body: &BodyLayout,
    laid: &LaidPage,
    images: &mut Vec<Arc<[u8]>>,
    behind: &mut Vec<DisplayItem>,
    out: &mut Vec<DisplayItem>,
) {
    let Some(section) = body.sections.get(laid.section) else {
        return;
    };
    let scope = if section.title_pg && laid.first_in_section {
        HeaderFooterScope::First
    } else if body.even_odd && laid.page_no.is_multiple_of(2) {
        HeaderFooterScope::Even
    } else {
        HeaderFooterScope::Default
    };
    let g = body.page_geo(laid);
    for kind in [HeaderFooterKind::Header, HeaderFooterKind::Footer] {
        let Some(hf) = section
            .header_footers
            .iter()
            .find(|h| h.kind == kind && h.scope == scope)
        else {
            continue;
        };
        let page = (laid.page_no, laid.total, section.page_fmt.as_deref());
        let paras: Vec<Cow<'_, GlyphLayout>> = hf
            .paras
            .iter()
            .map(|p| {
                let live = p.live.as_ref().and_then(|l| {
                    let (runs, _) = substitute(&l.runs, |f| value_at(f, Some(page)))?;
                    Some(HF_FONTS.with(|fonts| {
                        layout_glyphs(&mut fonts.borrow_mut(), &runs, l.size, l.width, &l.fmt)
                    }))
                });
                live.map_or(Cow::Borrowed(&p.glyphs), Cow::Owned)
            })
            .collect();
        let total: f32 = paras.iter().flat_map(|p| &p.para.heights).sum::<f32>()
            + hf.paras.iter().map(|p| p.figures_height).sum::<f32>();
        let mut y = if kind == HeaderFooterKind::Header {
            section.header_distance
        } else {
            g.height - section.footer_distance - total
        };
        for (gl, p) in paras.iter().zip(&hf.paras) {
            let top = y;
            if let (Some((lx, label)), Some(first)) = (&p.label, gl.lines.first())
                && let Some(lg) = label.lines.first()
            {
                let at = y + first.baseline - lg.baseline;
                push_line(out, lg, g.margins[3] + lx, at);
            }
            for (j, lg) in gl.lines.iter().enumerate() {
                push_line(out, lg, g.margins[3] + gl.para.fmt.indent_left, y);
                y += gl.para.heights[j];
            }
            for f in &p.figures {
                let Some(data) = &f.data else { continue };
                let origin = Point {
                    x: g.margins[3] + f.x,
                    y: f.y + if f.flow { y } else { top },
                };
                let to = if f.behind { &mut *behind } else { &mut *out };
                push_image(to, images, data, origin, f.size, f.crop);
            }
            y += p.figures_height;
        }
    }
}

/// 縦書きの段: 配置済みの「行」を縦の列にする。列は右の余白から左へ積み、
/// 文字は列の中央に正立のまま上から並べる。句読点・括弧・長音は配置時の `vert` 字形、
/// 英数字（ASCII）は時計回りに 90 度回して寝かせる。
/// shortcut: 回すのは ASCII の英数字だけ（半角カナ・全角英数は正立）。回した字の中心は字の高さの 0.35 で決め打ち。
fn vertical_items(body: &BodyLayout, g: &PageGeometry, col: &Page, out: &mut Vec<DisplayItem>) {
    let right = g.width - g.margins[1];
    for pl in &col.placements {
        let Placement::Para { block, lines, y } = pl else {
            continue;
        };
        let Some(Some(gl)) = body.glyphs.get(*block) else {
            continue;
        };
        let mut off = *y;
        if lines.start == 0
            && let Some(Some((lx, label))) = body.labels.get(*block)
            && let Some(&thick) = gl.para.heights.first()
        {
            let center = right - off - thick / 2.0;
            for r in label.lines.iter().flat_map(|l| &l.runs) {
                for (rot, part) in vertical_parts(r) {
                    push_vertical(out, r, &part, rot, center, g.margins[0] + lx);
                }
            }
        }
        for j in lines.clone() {
            let thick = gl.para.heights[j];
            let center = right - off - thick / 2.0;
            let top = g.margins[0] + gl.para.fmt.indent_left;
            if let Some(lg) = gl.lines.get(j) {
                for r in &lg.runs {
                    for (rot, part) in vertical_parts(r) {
                        push_vertical(out, r, &part, rot, center, top);
                    }
                }
            }
            off += thick;
        }
    }
}

/// ランを「回す字（ASCII 英数字）」と「正立の字」の連続ごとに分ける。
fn vertical_parts(
    r: &crate::pagination::GlyphRun,
) -> Vec<(bool, Vec<ppew_core::display_list::Glyph>)> {
    let mut parts: Vec<(bool, Vec<ppew_core::display_list::Glyph>)> = vec![];
    for gy in &r.glyphs {
        let rot = r
            .text
            .get(gy.text_range.clone())
            .is_some_and(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric()));
        match parts.last_mut() {
            Some((k, v)) if *k == rot => v.push(gy.clone()),
            _ => parts.push((rot, vec![gy.clone()])),
        }
    }
    parts
}

fn push_vertical(
    out: &mut Vec<DisplayItem>,
    r: &crate::pagination::GlyphRun,
    part: &[ppew_core::display_list::Glyph],
    rot: bool,
    center: f32,
    top: f32,
) {
    let (Some(first), Some(last)) = (part.first(), part.last()) else {
        return;
    };
    let start = first.text_range.start.min(last.text_range.start);
    let end = part.iter().map(|g| g.text_range.end).max().unwrap_or(start);
    let text = r.text.get(start..end).unwrap_or_default().to_string();
    let x0 = first.x;
    let shift = |gy: &ppew_core::display_list::Glyph, x, y| ppew_core::display_list::Glyph {
        x,
        y,
        text_range: gy.text_range.start - start..gy.text_range.end - start,
        ..gy.clone()
    };
    // 回す字は横書きのまま並べ、まとめて 90 度回す。正立の字は送りを縦にする。
    let glyphs = part
        .iter()
        .map(|gy| {
            if rot {
                shift(gy, gy.x - x0, 0.0)
            } else {
                shift(gy, 0.0, gy.x - x0 + r.size * 0.88)
            }
        })
        .collect();
    let origin = if rot {
        Point { x: 0.0, y: 0.0 }
    } else {
        Point {
            x: center - r.size / 2.0,
            y: top + x0,
        }
    };
    if rot {
        out.push(DisplayItem::PushTransform(Affine([
            0.0,
            1.0,
            -1.0,
            0.0,
            center - r.size * 0.35,
            top + x0,
        ])));
    }
    out.push(DisplayItem::Glyphs {
        font: FontId(r.face),
        size: r.size,
        color: r.color.unwrap_or(Color::BLACK),
        origin,
        text,
        glyphs,
        variations: r.variations.clone(),
        synthetic_bold: r.embolden,
        skew: r.skew,
    });
    if rot {
        out.push(DisplayItem::Pop);
    }
}

/// 段落の罫線。`ends` は段落の先頭・末尾がこのページにあるか。
/// shortcut: 同じ罫線の段落が続いても1つの枠にまとめず、罫線の分の高さも取らない。
fn border_items(
    b: &ParaBorders,
    (left, top, right, bottom): (f32, f32, f32, f32),
    ends: (bool, bool),
    out: &mut Vec<DisplayItem>,
) {
    let mut line = |side: &Option<(Border, u32)>, from: (f32, f32), to: (f32, f32)| {
        if let Some((b, _)) = side.as_ref().filter(|s| s.0.width > 0) {
            out.push(DisplayItem::Stroke {
                path: Path(vec![
                    PathEl::MoveTo(Point {
                        x: from.0,
                        y: from.1,
                    }),
                    PathEl::LineTo(Point { x: to.0, y: to.1 }),
                ]),
                paint: Paint::Solid(parse_color(&b.color).unwrap_or(Color::BLACK)),
                width: b.width as f32 / 8.0,
            });
        }
    };
    let gap = |side: &Option<(Border, u32)>| side.as_ref().map_or(0.0, |s| s.1 as f32);
    let (l, r) = (left - gap(&b.left), right + gap(&b.right));
    let (t, u) = (top - gap(&b.top), bottom + gap(&b.bottom));
    if ends.0 {
        line(&b.top, (l, t), (r, t));
    }
    if ends.1 {
        line(&b.bottom, (l, u), (r, u));
    }
    line(&b.left, (l, t), (l, u));
    line(&b.right, (r, t), (r, u));
}

fn column_items(
    body: &BodyLayout,
    g: &PageGeometry,
    col: &Page,
    x0: f32,
    images: &mut Vec<Arc<[u8]>>,
    out: &mut Vec<DisplayItem>,
) {
    let top = g.margins[0];
    for pl in &col.placements {
        let (block, lines, y) = match pl {
            Placement::Para { block, lines, y } => (block, lines, y),
            Placement::Rows {
                block,
                rows,
                repeated,
                y,
            } => {
                if let Some(Some(t)) = body.tables.get(*block) {
                    let parts = cell_parts(t, repeated.clone(), rows.clone(), x0, top + y);
                    table_items(t, &parts, images, out);
                }
                continue;
            }
        };
        let Some(Some(gl)) = body.glyphs.get(*block) else {
            continue;
        };
        // shortcut: 段落前の間隔は、ページの先頭（y=0）では自然な改ページとみなして省く。
        let before = if lines.start == 0 && *y > 0.0 {
            gl.para.fmt.space_before
        } else {
            0.0
        };
        let mut line_top = top + y + before;
        if body.endnote_rule == Some(*block)
            && let Some(&h) = gl.para.heights.first()
        {
            out.push(rule(x0, line_top + h * 0.6, g.width));
            continue;
        }
        if lines.start == 0
            && let (Some(Some((lx, label))), Some(first)) =
                (body.labels.get(*block), gl.lines.first())
            && let Some(lg) = label.lines.first()
        {
            // 本文の1行目とベースラインをそろえる。
            push_line(out, lg, x0 + lx, line_top + first.baseline - lg.baseline);
        }
        if let Some(Some(b)) = body.borders.get(*block) {
            let height: f32 = gl
                .para
                .heights
                .get(lines.clone())
                .into_iter()
                .flatten()
                .sum();
            let left = x0 + gl.para.fmt.indent_left;
            let right = x0 + g.column_width() - gl.para.fmt.indent_right;
            let ends = (lines.start == 0, lines.end >= gl.lines.len());
            border_items(b, (left, line_top, right, line_top + height), ends, out);
        }
        for j in lines.clone() {
            if let Some(lg) = gl.lines.get(j) {
                let x = x0 + gl.para.fmt.indent_left;
                for (_, _, nx, mark) in body.note_marks.iter().filter(|m| (m.0, m.1) == (*block, j))
                {
                    if let Some(m) = mark.lines.first() {
                        push_line(out, m, x + nx, line_top + lg.baseline - m.baseline);
                    }
                }
                if let (Some(Some(deco)), Some(r)) =
                    (body.decorations.get(*block), gl.para.ranges.get(j))
                {
                    let at = (x, line_top, gl.para.heights[j]);
                    push_highlights(out, lg, r.start, deco, at);
                }
                push_line(out, lg, x, line_top);
                if let (Some(Some(deco)), Some(r)) =
                    (body.decorations.get(*block), gl.para.ranges.get(j))
                {
                    push_decorations(out, lg, r.start, deco, x, line_top);
                }
                if let (Some(Some(kinds)), Some(r)) =
                    (body.marks.get(*block), gl.para.ranges.get(j))
                {
                    push_marks(out, lg, r.start, kinds, x, line_top);
                }
            }
            line_top += gl.para.heights[j];
        }
    }
    // 脚注はその段の下端にそろえて、参照の順に積む。
    let mut ny = top + g.column_height() - col.notes_h;
    // 区切り線（Word と同じ、本文の1行ぶんの中に短い横線）。
    if let Some(n) = col.notes.first().and_then(|&n| body.notes.get(n)) {
        out.push(rule(x0, ny + n.sep * 0.6, g.width));
        ny += n.sep;
    }
    for (&n, lines) in col.notes.iter().zip(&col.note_lines) {
        let Some(gl) = body.note_glyphs.get(n) else {
            continue;
        };
        for j in lines.clone() {
            if let Some(lg) = gl.lines.get(j) {
                push_line(out, lg, x0, ny);
                ny += gl.para.heights[j];
            }
        }
    }
}

/// 脚注・文末脚注の区切り線（長さ 2 インチ）。
fn rule(x: f32, y: f32, page_width: f32) -> DisplayItem {
    DisplayItem::Fill {
        path: rect(x, y, 144.0_f32.min(page_width - x), 0.5),
        paint: Paint::Solid(Color::rgb(0, 0, 0)),
    }
}

const INSERT_COLOR: Color = Color::rgb(0, 90, 200);
const DELETE_COLOR: Color = Color::rgb(200, 30, 30);

/// 下線・取り消し線の高さ（字の大きさに対する、ベースラインからの比）。
const UNDERLINE_DY: f32 = 0.12;
const STRIKE_DY: f32 = -0.3;

/// 文字1バイトぶんの線の指定。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Decoration {
    underline: bool,
    strike: bool,
    /// Markdown の画像の代わりの文字（枠で囲む）。
    image: bool,
    /// 蛍光ペンの名前。
    highlight: Option<&'static str>,
}

fn decoration_bytes(runs: &[Run]) -> Option<Vec<Decoration>> {
    let of = |r: &Run| Decoration {
        underline: r.underline,
        strike: r.strike,
        image: r.md_link.as_ref().is_some_and(|l| l.image),
        highlight: r.highlight,
    };
    runs.iter()
        .any(|r| of(r) != Decoration::default())
        .then(|| {
            runs.iter()
                .flat_map(|r| std::iter::repeat_n(of(r), r.text.len()))
                .collect()
        })
}

/// 蛍光ペンの下地。字より先に積む（PDF にも出る `Fill`）。
/// shortcut: 縦書き・脚注・ヘッダーは出さない。
fn push_highlights(
    out: &mut Vec<DisplayItem>,
    line: &LineGlyphs,
    line_start: usize,
    deco: &[Decoration],
    (x, top, height): (f32, f32, f32),
) {
    let mut at = line_start;
    for r in &line.runs {
        let mut spans: Vec<(&str, f32, f32)> = vec![];
        for g in &r.glyphs {
            let Some(name) = deco.get(at + g.text_range.start).and_then(|d| d.highlight) else {
                continue;
            };
            match spans.last_mut() {
                Some(s) if s.0 == name && (g.x - s.2).abs() < 0.5 => s.2 = g.x + g.advance,
                _ => spans.push((name, g.x, g.x + g.advance)),
            }
        }
        for (name, x0, x1) in spans {
            let color = HIGHLIGHTS.iter().find(|h| h.0 == name);
            if let Some(color) = color.and_then(|h| parse_color(h.1)) {
                out.push(DisplayItem::Fill {
                    path: rect(x + x0, top, x1 - x0, height),
                    paint: Paint::Solid(color),
                });
            }
        }
        at += r.text.len();
    }
}

/// 文字の下線・取り消し線（色は文字色）と、画像の代わりの文字の枠。
fn push_decorations(
    out: &mut Vec<DisplayItem>,
    line: &LineGlyphs,
    line_start: usize,
    deco: &[Decoration],
    x: f32,
    top: f32,
) {
    for (dy, strike) in [(UNDERLINE_DY, false), (STRIKE_DY, true)] {
        push_spans(
            out,
            line,
            line_start,
            (x, top),
            |at| {
                deco.get(at)
                    .filter(|d| if strike { d.strike } else { d.underline })
                    .map(|_| ())
            },
            |(), r| (r.size * dy, r.color.unwrap_or(Color::BLACK)),
        );
    }
    let mut at = line_start;
    for r in &line.runs {
        let framed = r
            .glyphs
            .iter()
            .filter(|g| deco.get(at + g.text_range.start).is_some_and(|d| d.image));
        let (x0, x1) = framed.fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), g| {
            (a.min(g.x), b.max(g.x + g.advance))
        });
        if x0 < x1 {
            out.push(DisplayItem::Stroke {
                path: rect(
                    x + x0 - 1.0,
                    top + line.baseline - r.size,
                    x1 - x0 + 2.0,
                    r.size * 1.3,
                ),
                paint: Paint::Solid(r.color.unwrap_or(Color::BLACK)),
                width: 0.7,
            });
        }
        at += r.text.len();
    }
}

/// 挿入の下線・削除の取り消し線。
fn push_marks(
    out: &mut Vec<DisplayItem>,
    line: &LineGlyphs,
    line_start: usize,
    kinds: &[SegKind],
    x: f32,
    top: f32,
) {
    push_spans(
        out,
        line,
        line_start,
        (x, top),
        |at| kinds.get(at).copied().filter(|k| *k != SegKind::Normal),
        |k, r| {
            if k == SegKind::Inserted {
                (r.size * UNDERLINE_DY, INSERT_COLOR)
            } else {
                (r.size * STRIKE_DY, DELETE_COLOR)
            }
        },
    );
}

/// `key` が同じ値を返す字の連続を1本の線にする。`style` は（ベースラインからの高さ, 色）。
/// 上付き・下付きのずれ（グリフの y）も線に足し、ずれが変わる所で線を分ける。
/// shortcut: ラン先頭の位置は「行の先頭から、前のランの長さの合計」で決める（結合・合字で字数がずれると線がずれる）。縦書き・脚注・ヘッダーは線なし。
fn push_spans<K: PartialEq + Copy>(
    out: &mut Vec<DisplayItem>,
    line: &LineGlyphs,
    line_start: usize,
    (x, top): (f32, f32),
    key: impl Fn(usize) -> Option<K>,
    style: impl Fn(K, &crate::pagination::GlyphRun) -> (f32, Color),
) {
    let mut at = line_start;
    for r in &line.runs {
        let mut cur: Option<(K, f32, f32, f32)> = None;
        let mut flush = |c: &mut Option<(K, f32, f32, f32)>| {
            if let Some((k, x0, x1, rise)) = c.take() {
                let (dy, color) = style(k, r);
                let y = top + line.baseline + rise + dy;
                out.push(DisplayItem::Stroke {
                    path: Path(vec![
                        PathEl::MoveTo(Point { x: x + x0, y }),
                        PathEl::LineTo(Point { x: x + x1, y }),
                    ]),
                    paint: Paint::Solid(color),
                    width: 0.7,
                });
            }
        };
        for g in &r.glyphs {
            let k = key(at + g.text_range.start);
            let (g0, g1) = (g.x, g.x + g.advance);
            match (&mut cur, k) {
                (Some((ck, _, e, rise)), Some(k)) if *ck == k && *rise == g.y => *e = g1,
                _ => {
                    flush(&mut cur);
                    cur = k.map(|k| (k, g0, g1, g.y));
                }
            }
        }
        flush(&mut cur);
        at += r.text.len();
    }
}

fn push_line(out: &mut Vec<DisplayItem>, line: &LineGlyphs, x: f32, top: f32) {
    for r in &line.runs {
        out.push(DisplayItem::Glyphs {
            font: FontId(r.face),
            size: r.size,
            color: r.color.unwrap_or(Color::BLACK),
            origin: Point {
                x,
                y: top + line.baseline,
            },
            text: r.text.clone(),
            glyphs: r.glyphs.clone(),
            variations: r.variations.clone(),
            synthetic_bold: r.embolden,
            skew: r.skew,
        });
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Path {
    let p = |x, y| Point { x, y };
    Path(vec![
        PathEl::MoveTo(p(x, y)),
        PathEl::LineTo(p(x + w, y)),
        PathEl::LineTo(p(x + w, y + h)),
        PathEl::LineTo(p(x, y + h)),
        PathEl::Close,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{RevisionKind, RevisionMark};

    fn doc() -> Document {
        let mut d = Document::new_blank();
        let mark = |kind, start, end, text: &str| RevisionMark {
            id: 1,
            kind,
            author: "a".into(),
            date: String::new(),
            start,
            end,
            text: text.into(),
            old_format: None,
            old_style: None,
        };
        d.body = vec![DocBlock::Paragraph(Paragraph {
            runs: vec![Run {
                text: "あいう".into(),
                ..Default::default()
            }]
            .into(),
            revisions: vec![
                mark(RevisionKind::Insert, 1, 3, ""),
                mark(RevisionKind::Delete, 1, 1, "xy"),
            ],
            ..Default::default()
        })];
        d
    }

    fn strokes(d: &Document, v: RevisionView) -> (usize, String) {
        let b = layout_body_view(d, false, v);
        let l = paginate_body(&b);
        let pg = page_display(&b, &l[0]);
        let n = pg
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Stroke { .. }))
            .count();
        let t = pg
            .items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::Glyphs { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        (n, t)
    }

    #[test]
    fn parallel_first_layout_draws_the_same_pages() {
        let mut d = doc();
        let p = d.body[0].clone();
        d.body = (0..PARALLEL_MIN + 50)
            .map(|i| {
                let mut p = p.clone();
                if let DocBlock::Paragraph(p) = &mut p {
                    p.runs[0].text = format!("{i} {}", "あいうえお".repeat(i % 20));
                }
                p
            })
            .collect();
        let pages = |fonts: &mut Fonts| {
            let b = layout_body_again(fonts, &d, false, RevisionView::Final);
            let laid = paginate_body(&b);
            page_displays(&b, &laid).collect::<Vec<_>>()
        };
        // 控えがある道具では先回りの配置をしない（逐次）。
        let mut used = Fonts::default();
        layout_kept(&mut used, &[], 10.0, 100.0, &ParaFormat::default(), None);
        let same =
            format!("{:?}", pages(&mut Fonts::default())) == format!("{:?}", pages(&mut used));
        assert!(same);
    }

    #[test]
    fn underline_and_strike_draw_one_line_each() {
        let mut d = Document::new_blank();
        let run = |t: &str, underline, strike| Run {
            text: t.into(),
            underline,
            strike,
            ..Default::default()
        };
        d.body = vec![DocBlock::Paragraph(Paragraph {
            runs: vec![run("あ", false, false), run("いう", true, true)].into(),
            ..Default::default()
        })];
        assert_eq!(strokes(&d, RevisionView::Final), (2, "あいう".into()));
    }

    #[test]
    fn markup_draws_insert_underline_and_delete_strike() {
        let d = doc();
        let (n, t) = strokes(&d, RevisionView::AllMarkup);
        assert_eq!((n, t.as_str()), (2, "あxyいう"));
        assert_eq!(strokes(&d, RevisionView::Final), (0, "あいう".into()));
        assert_eq!(strokes(&d, RevisionView::Original), (0, "あxy".into()));
    }
}

#[cfg(test)]
mod crop_tests {
    use super::*;

    #[test]
    fn a_cropped_picture_shows_only_the_kept_part() {
        let (mut out, mut images) = (vec![], vec![]);
        let at = Point { x: 10.0, y: 20.0 };
        let size = Size {
            width: 50.0,
            height: 40.0,
        };
        let data: Arc<[u8]> = Arc::from([0u8].as_slice());
        push_image(
            &mut out,
            &mut images,
            &data,
            at,
            size,
            [25_000, 0, 25_000, 0],
        );
        assert!(matches!(out[0], DisplayItem::PushClip(_)));
        let DisplayItem::Image { origin, size, .. } = out[1] else {
            panic!()
        };
        assert_eq!((origin.x, size.width, size.height), (-15.0, 100.0, 40.0));
        assert!(matches!(out[2], DisplayItem::Pop));
    }
}
