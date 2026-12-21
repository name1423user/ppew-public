//! ページ割りの結果から描画命令の一覧（`DisplayList`）を作る（WR-M1-8a）。
//! 文字はここで配置済みのグリフにして焼き込む。画面も PDF もこの一覧を描くだけ（AS-004）。
//! 単位は pt、原点はページの左上。

use ppew_core::display_list::{
    DisplayItem, DisplayList, FontData, FontId, Paint, Path, PathEl, Point, Size,
};
use ppew_core::model::Color;

use crate::model::{Block as DocBlock, Document, Section};
use crate::pagination::{
    Block, Fonts, GlyphLayout, LaidPage, LineGlyphs, Note, Page, ParaFormat, Placement,
    SectionFlow, bundled_font_data, layout_glyphs, paginate_sections,
};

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
    pub geo: PageGeometry,
    pub blocks: Vec<Block>,
    /// `blocks` と同じ並び。段落だけ `Some`。
    pub glyphs: Vec<Option<GlyphLayout>>,
    pub notes: Vec<Note>,
    /// `notes` と同じ並びの脚注の本文。
    pub note_glyphs: Vec<GlyphLayout>,
}

const DEFAULT_SIZE_PT: f32 = 10.5;
/// shortcut: 表の行の高さは固定（中身の配置は未対応）。
const TABLE_ROW_PT: f32 = 20.0;

/// 本文を配置する。shortcut: 最初のセクションの用紙設定を全体に使う（段落とセクションの対応づけがモデルに無い）。
/// 脚注の参照位置もモデルに無いので脚注は空。
pub fn layout_body(doc: &Document) -> BodyLayout {
    let geo = doc
        .sections
        .first()
        .map(PageGeometry::from_section)
        .unwrap_or_else(|| PageGeometry::from_section(&Section::default()));
    let mut fonts = Fonts::default();
    let (mut blocks, mut glyphs) = (vec![], vec![]);
    for b in &doc.body {
        match b {
            DocBlock::Paragraph(p) => {
                let st = doc.resolve_style(p.style_id.as_deref());
                let fmt: ParaFormat = p.para_format(st.as_ref());
                let size = st
                    .as_ref()
                    .and_then(|s| s.size)
                    .or(doc.default_size)
                    .map_or(DEFAULT_SIZE_PT, |h| h as f32 / 2.0);
                let l = layout_glyphs(&mut fonts, &p.runs, size, geo.column_width(), &fmt);
                blocks.push(Block::Para(l.para.clone()));
                glyphs.push(Some(l));
            }
            DocBlock::Table(t) => {
                blocks.push(Block::Table(
                    t.rows
                        .iter()
                        .map(|r| crate::pagination::RowItem {
                            height: TABLE_ROW_PT,
                            is_header: r.is_header,
                        })
                        .collect(),
                ));
                glyphs.push(None);
            }
            DocBlock::Other(_) => {}
        }
    }
    BodyLayout {
        geo,
        blocks,
        glyphs,
        notes: vec![],
        note_glyphs: vec![],
    }
}

/// ページに割る（段組み込み）。
pub fn paginate_body(body: &BodyLayout) -> Vec<LaidPage> {
    paginate_sections(&[SectionFlow {
        blocks: body.blocks.clone(),
        notes: body.notes.clone(),
        col_h: body.geo.column_height(),
        columns: body.geo.columns,
    }])
}

/// 1ページぶんの描画命令。
pub fn page_display(body: &BodyLayout, laid: &LaidPage) -> DisplayList {
    let g = &body.geo;
    let mut items = vec![DisplayItem::Fill {
        path: rect(0.0, 0.0, g.width, g.height),
        paint: Paint::Solid(Color::WHITE),
    }];
    for (c, col) in laid.columns.iter().enumerate() {
        let x0 = g.margins[3] + c as f32 * (g.column_width() + g.column_gap);
        column_items(body, col, x0, &mut items);
    }
    DisplayList {
        size: Size {
            width: g.width,
            height: g.height,
        },
        items,
        fonts: vec![FontData {
            data: bundled_font_data(),
            index: 0,
        }],
        images: vec![],
    }
}

/// ページを先頭から順に作る。1ページ目だけ先に使い、残りは後から取り出せる。
pub fn page_displays<'a>(
    body: &'a BodyLayout,
    laid: &'a [LaidPage],
) -> impl Iterator<Item = DisplayList> + 'a {
    laid.iter().map(|p| page_display(body, p))
}

fn column_items(body: &BodyLayout, col: &Page, x0: f32, out: &mut Vec<DisplayItem>) {
    let top = body.geo.margins[0];
    for pl in &col.placements {
        let Placement::Para { block, lines, y } = pl else {
            continue; // shortcut: 表は罫線も文字も出さない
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
        for j in lines.clone() {
            if let Some(lg) = gl.lines.get(j) {
                push_line(out, lg, x0 + gl.para.fmt.indent_left, line_top);
            }
            line_top += gl.para.heights[j];
        }
    }
    // 脚注はその段の下端にそろえて、参照の順に積む。
    let mut ny = top + body.geo.column_height() - col.notes_h;
    for &n in &col.notes {
        let Some(gl) = body.note_glyphs.get(n) else {
            continue;
        };
        for (j, lg) in gl.lines.iter().enumerate() {
            push_line(out, lg, x0, ny);
            ny += gl.para.heights[j];
        }
    }
}

fn push_line(out: &mut Vec<DisplayItem>, line: &LineGlyphs, x: f32, top: f32) {
    for r in &line.runs {
        out.push(DisplayItem::Glyphs {
            font: FontId(0),
            size: r.size,
            color: Color::BLACK,
            origin: Point {
                x,
                y: top + line.baseline,
            },
            text: r.text.clone(),
            glyphs: r.glyphs.clone(),
            variations: if r.bold {
                vec![(*b"wght", 700.0)]
            } else {
                vec![]
            },
            synthetic_bold: false,
            skew: r.italic.then_some(14.0),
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
