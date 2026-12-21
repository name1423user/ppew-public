//! 文書モデル（SPEC 13章）。元の XML への対応づけ（`Source`）を各要素が持ち、
//! 保存では変えた要素だけを書き直す（D-064・D-068 と同じ考え）。

/// 元の XML の場所: 部品名と、その親要素の中での子要素の位置（0 始まり）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Source {
    pub part: String,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Document {
    pub body: Vec<Block>,
    pub styles: Vec<Style>,
    pub sections: Vec<Section>,
    pub headers_footers: Vec<HeaderFooter>,
    pub footnotes: Vec<Footnote>,
    pub images: Vec<Image>,
    pub numbering: Numbering,
    /// `docDefaults` の文字の大きさ（half-point）。
    pub default_size: Option<u32>,
    /// `settings.xml` の `evenAndOddHeaders`（奇数偶数でヘッダーフッターを分ける）。
    pub even_odd_headers: bool,
    /// 本文の部品名（例 `/word/document.xml`）。
    pub main_part: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
    /// 理解しない要素。保存では元のまま残す。
    Other(Source),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Paragraph {
    pub style_id: Option<String>,
    pub numbering: Option<NumRef>,
    pub runs: Vec<Run>,
    pub source: Source,
}

/// 番号つき段落の参照（`w:numPr`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumRef {
    pub num_id: u32,
    pub level: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Style {
    pub id: String,
    pub name: String,
    pub based_on: Option<String>,
    pub is_paragraph: bool,
    /// `w:default="1"`（段落なら既定の段落スタイル）。
    pub is_default: bool,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    /// 文字の大きさ（half-point）。
    pub size: Option<u32>,
    pub source: Source,
}

impl Document {
    /// スタイルを `basedOn` の連鎖で畳み込む。`None` は既定の段落スタイル。
    /// 子の指定が親に勝つ。循環は連鎖の長さで打ち切る。
    pub fn resolve_style(&self, id: Option<&str>) -> Option<Style> {
        let mut cur = match id {
            Some(i) => self.styles.iter().find(|s| s.id == i),
            None => self.styles.iter().find(|s| s.is_default && s.is_paragraph),
        }?;
        let mut out = cur.clone();
        for _ in 0..self.styles.len() {
            let Some(base) = cur
                .based_on
                .as_deref()
                .and_then(|b| self.styles.iter().find(|s| s.id == b))
            else {
                break;
            };
            out.bold = out.bold.or(base.bold);
            out.italic = out.italic.or(base.italic);
            out.size = out.size.or(base.size);
            cur = base;
        }
        Some(out)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NumLevel {
    pub level: u32,
    pub start: u32,
    /// `decimal`・`bullet` など。
    pub fmt: String,
    /// 例 `%1.%2`。
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AbstractNum {
    pub id: u32,
    pub levels: Vec<NumLevel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Num {
    pub id: u32,
    pub abstract_id: u32,
}

/// `numbering.xml`（`lvlOverride` はまだ読まない）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Numbering {
    pub abstracts: Vec<AbstractNum>,
    pub nums: Vec<Num>,
}

impl Numbering {
    pub fn level(&self, num_id: u32, level: u32) -> Option<&NumLevel> {
        let n = self.nums.iter().find(|n| n.id == num_id)?;
        let a = self.abstracts.iter().find(|a| a.id == n.abstract_id)?;
        a.levels.iter().find(|l| l.level == level)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Section {
    /// 用紙の幅・高さ・余白（twip）。未指定は `None`。
    pub page_size: Option<(u32, u32)>,
    pub margins: Option<[u32; 4]>,
    pub columns: u32,
    pub landscape: bool,
    /// 段の間隔（twip）。
    pub column_space: u32,
    pub break_kind: SectionBreak,
    /// 先頭ページだけ別のヘッダーフッター（`titlePg`）。
    pub title_pg: bool,
    pub header_footer_refs: Vec<HeaderFooterRef>,
    pub source: Source,
}

/// 区切りの種類（このセクションの始まり方）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SectionBreak {
    #[default]
    NextPage,
    Continuous,
    EvenPage,
    OddPage,
    NextColumn,
}

/// セクションが参照するヘッダーフッター。`part` は rels をたどった先（無ければ `None`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderFooterRef {
    pub kind: HeaderFooterKind,
    pub scope: HeaderFooterScope,
    pub rel_id: String,
    pub part: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub rows: Vec<TableRow>,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TableRow {
    /// 見出し行（ページをまたぐとき繰り返す）。
    pub is_header: bool,
    pub cells: Vec<Vec<Block>>,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImagePlacement {
    Inline,
    Floating,
}

/// 文字列の折り返し。行内は `Inline`、浮動で指定が無ければ `InFront`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wrap {
    Inline,
    Square,
    Tight,
    Through,
    TopAndBottom,
    Behind,
    InFront,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    /// `a:blip` の `r:embed`。
    pub rel_id: Option<String>,
    pub wrap: Wrap,
    /// 大きさ（EMU）。
    pub size: Option<(u64, u64)>,
    /// 浮動の位置（EMU。`positionH`・`positionV` の `posOffset`）。
    pub offset: Option<(i64, i64)>,
    /// 画像の部品名（rels をたどった先。外部の Target は `None`）。
    pub part: Option<String>,
    pub placement: ImagePlacement,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderFooterKind {
    Header,
    Footer,
}

/// 適用先（先頭ページ別・奇数偶数別）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderFooterScope {
    Default,
    First,
    Even,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HeaderFooter {
    pub kind: HeaderFooterKind,
    pub scope: HeaderFooterScope,
    pub blocks: Vec<Block>,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Footnote {
    pub id: i32,
    pub endnote: bool,
    pub blocks: Vec<Block>,
    pub source: Source,
}
