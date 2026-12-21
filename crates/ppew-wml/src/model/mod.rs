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
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Section {
    /// 用紙の幅・高さ・余白（twip）。未指定は `None`。
    pub page_size: Option<(u32, u32)>,
    pub margins: Option<[u32; 4]>,
    pub columns: u32,
    pub landscape: bool,
    pub source: Source,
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

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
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
