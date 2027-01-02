//! 文書モデル（SPEC 13章）。元の XML への対応づけ（`Source`）を各要素が持ち、
//! 保存では変えた要素だけを書き直す（D-064・D-068 と同じ考え）。
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// 元の XML の場所: 部品名と、その親要素の中での子要素の位置（0 始まり）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Source {
    pub part: String,
    pub index: usize,
}

/// `Document::cell_wrapped` の1段落。表の中身と比べる保存に混ぜないよう、表の外に持つ。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CellText {
    /// いちばん外側の表。
    pub table: Source,
    /// その表の、読み込んだときのセル（行, 列）。
    pub cell: (usize, usize),
    /// セルの子の中の位置（`Source::index`）。
    pub at: usize,
    pub para: Paragraph,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Document {
    pub body: Vec<Block>,
    /// 本文のコンテンツコントロール（`w:sdt`。目次・表紙・入力欄）とテキストボックスの中の段落と、
    /// その `body` の番号。表示だけに使う（保存は元のまま）。引くのは `wrapped_after`。
    pub body_wrapped: Vec<(usize, Paragraph)>,
    /// 表のセルの中のコンテンツコントロールの段落。表示だけに使う（保存は元のまま）。
    pub cell_wrapped: Vec<CellText>,
    /// 記入できる入力欄（`form_fill.rs`）。
    pub form_fields: Vec<FormField>,
    pub styles: Vec<Style>,
    pub sections: Vec<Section>,
    pub headers_footers: Vec<HeaderFooter>,
    pub footnotes: Vec<Footnote>,
    pub comments: Vec<Comment>,
    pub images: Vec<Image>,
    /// 描画に使う画像の中身（`Image::part` の部品名 → バイト列）。保存には使わない（元の部品を残す）。
    pub media: std::collections::BTreeMap<String, std::sync::Arc<[u8]>>,
    pub numbering: Numbering,
    /// `docDefaults` の文字の大きさ（half-point）。
    pub default_size: Option<u32>,
    /// `docDefaults` のフォント。
    pub default_face: Face,
    /// `docDefaults` の段落の書式（`pPrDefault`。表示だけに使う）。
    pub default_para: ParaProps,
    /// テーマのフォント（`minorHAnsi`・`minorEastAsia` などの名前 → フォント名）。
    pub theme_fonts: std::collections::BTreeMap<String, String>,
    /// `settings.xml` の `evenAndOddHeaders`（奇数偶数でヘッダーフッターを分ける）。
    pub even_odd_headers: bool,
    /// `settings.xml` の `mirrorMargins`（見開きで左右の余白を入れ替える。左の余白がとじる側）。
    pub mirror_margins: bool,
    /// `settings.xml` の `trackRevisions`（変更履歴の記録がオン）。
    pub track_revisions: bool,
    /// `settings.xml` の `documentProtection`（効いているもの）。保存は元のまま。
    pub protection: Option<Protection>,
    /// `settings.xml` の `defaultTabStop`（twip）。無ければ 720。
    pub default_tab_stop: Option<u32>,
    /// 本文の部品名（例 `/word/document.xml`）。
    pub main_part: String,
    /// マクロ（`vbaProject.bin`）を持つ。実行はしない。保存では部品をそのまま残す。
    pub has_macros: bool,
    /// 本文・スタイルで指定されたフォント名（`w:rFonts`）。
    pub fonts: std::collections::BTreeSet<String>,
    /// 本文と `settings.xml` の rels にある外部の参照（読まずに記録だけ。AC-027）。
    pub external_rels: Vec<ExternalRef>,
}

impl Paragraph {
    /// この段落の終わり（節の区切りを持てる所）が、元はどの段落の終わりか。
    /// つないだ段落は、Word と同じく後ろの段落の終わりが残る（移し印のうち一番後ろ）。
    pub fn break_source(&self) -> (&str, usize) {
        self.runs
            .iter()
            .filter(|r| r.source.index == usize::MAX && r.text.is_empty())
            .filter_map(|r| {
                let (part, i) = r.source.part.rsplit_once('#')?;
                Some((part, i.parse::<usize>().ok()?))
            })
            .max_by_key(|&(_, i)| i)
            .unwrap_or((&self.source.part, self.source.index))
    }
}

/// 編集の制限（Word の「編集の制限」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Protection {
    pub kind: ProtectionKind,
    /// 解除にパスワードが要る（このアプリでは確かめられないので解除できない）。
    pub password: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectionKind {
    ReadOnly,
    /// コメントだけ付けられる。
    Comments,
    /// 変更は必ず履歴に残る。
    Tracked,
    /// 入力欄だけ記入できる。
    Forms,
}

/// 入力欄の中の、直せる段落1つ。`block`・`nth` は元の XML の中の場所。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormField {
    pub block: usize,
    pub nth: usize,
    pub shown: Option<usize>,
    /// 欄の名前（`w:alias`、無ければ `w:tag`、どちらも無ければ空）。
    pub label: String,
    pub text: String,
    /// チェックボックス・選択肢・日付。一覧に見せるだけで、まだ書き換えられない。
    pub fixed: bool,
}

impl Document {
    /// 人に渡す写し（txt・md・rtf・html の書き出し）: 隠し文字とその画像・脚注の参照を抜く。
    pub fn without_hidden(&self) -> std::borrow::Cow<'_, Document> {
        fn strip(doc: &Document, blocks: &mut [Block]) {
            for b in blocks {
                match b {
                    Block::Paragraph(p) => {
                        let style = doc.resolve_style(p.style_id.as_deref());
                        let all = style.and_then(|s| s.vanish) == Some(true);
                        if !all && !p.runs.iter().any(|r| r.hidden) {
                            continue;
                        }
                        let gone: Vec<usize> = p
                            .runs
                            .iter()
                            .filter(|r| all || r.hidden)
                            .map(|r| r.source.index)
                            .collect();
                        p.runs.retain(|r| !(all || r.hidden));
                        p.images.retain(|&i| {
                            let at = doc.images.get(i).map(|img| img.source.index);
                            at.is_none_or(|at| !gone.contains(&at))
                        });
                    }
                    Block::Table(t) => {
                        for c in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                            strip(doc, c);
                        }
                    }
                    Block::Other(_) => {}
                }
            }
        }
        let styled = self.styles.iter().any(|s| s.vanish == Some(true));
        let marked = |blocks: &[Block]| {
            let mut stack: Vec<&Block> = blocks.iter().collect();
            while let Some(b) = stack.pop() {
                match b {
                    Block::Paragraph(p) if p.runs.iter().any(|r| r.hidden) => return true,
                    Block::Table(t) => stack.extend(t.rows.iter().flat_map(|r| &r.cells).flatten()),
                    _ => {}
                }
            }
            false
        };
        if !styled && !marked(&self.body) && !self.footnotes.iter().any(|f| marked(&f.blocks)) {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut out = self.clone();
        strip(self, &mut out.body);
        for f in &mut out.footnotes {
            strip(self, &mut f.blocks);
        }
        std::borrow::Cow::Owned(out)
    }

    /// ブロック `b` の後ろに出す、表示だけの段落。編集で足したブロック（部品名が空）には無い。
    pub fn wrapped_after<'a>(&'a self, b: &'a Block) -> impl Iterator<Item = &'a Paragraph> {
        let source = match b {
            Block::Paragraph(p) => &p.source,
            Block::Table(t) => &t.source,
            Block::Other(s) => s,
        };
        self.body_wrapped
            .iter()
            .filter(move |w| !source.part.is_empty() && w.1.source == *source)
            .map(|w| &w.1)
    }

    /// 段落の読み込んだ画像（直した大きさと位置を当てた写し）。
    pub fn pictures_of<'a>(&'a self, p: &'a Paragraph) -> impl Iterator<Item = Image> + 'a {
        // 並びはランの順（つないだり移したりした後も、開き直した時と同じ重なりになる）。
        let at = |i: usize| p.runs.iter().position(|r| r.image == Some(i));
        let mut order: Vec<(usize, usize)> = p
            .images
            .iter()
            .map(|&i| (at(i).unwrap_or(usize::MAX), i))
            .collect();
        order.sort_by_key(|o| o.0);
        order.into_iter().filter_map(move |(run, i)| {
            let mut img = self.images.get(i)?.clone();
            if let Some(e) = p.runs.get(run).and_then(|r| r.picture) {
                img.size = e.size.or(img.size);
                img.offset = e.offset.or(img.offset);
            }
            Some(img)
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalKind {
    Image,
    Hyperlink,
    Template,
    /// リンクされたファイル（OLE・差し込みなど）。
    LinkedFile,
    /// フィールド（INCLUDETEXT・INCLUDEPICTURE・LINK・IMPORT など）。
    Field,
}

/// 外部の参照。`target` は確認を取るまで読まない（`open_target`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalRef {
    pub kind: ExternalKind,
    pub target: String,
}

impl ExternalRef {
    /// 利用者が確認したときだけ参照先を渡す。読み取りはこの戻り値を受けた側が行う。
    pub fn open_target(&self, user_confirmed: bool) -> Option<&str> {
        user_confirmed.then_some(self.target.as_str())
    }
}

/// フィールド（`w:fldSimple` と `fldChar` の組）。`cached` は保存されている表示値。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Field {
    pub instr: String,
    pub cached: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
    /// 理解しない要素。保存では元のまま残す。
    Other(Source),
}

/// 段落のラン。写しとは中身を共有し、書き換える段落だけ自分の分を持つ
/// （開いた時の本文と今の本文で、変えていない段落を2部持たない）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Runs(Arc<Vec<Run>>);

impl Deref for Runs {
    type Target = Vec<Run>;
    fn deref(&self) -> &Vec<Run> {
        &self.0
    }
}

impl DerefMut for Runs {
    fn deref_mut(&mut self) -> &mut Vec<Run> {
        Arc::make_mut(&mut self.0)
    }
}

impl From<Vec<Run>> for Runs {
    fn from(v: Vec<Run>) -> Self {
        Self(Arc::new(v))
    }
}

impl FromIterator<Run> for Runs {
    fn from_iter<I: IntoIterator<Item = Run>>(it: I) -> Self {
        it.into_iter().collect::<Vec<_>>().into()
    }
}

impl IntoIterator for Runs {
    type Item = Run;
    type IntoIter = std::vec::IntoIter<Run>;
    fn into_iter(self) -> Self::IntoIter {
        Arc::unwrap_or_clone(self.0).into_iter()
    }
}

impl<'a> IntoIterator for &'a Runs {
    type Item = &'a Run;
    type IntoIter = std::slice::Iter<'a, Run>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut Runs {
    type Item = &'a mut Run;
    type IntoIter = std::slice::IterMut<'a, Run>;
    fn into_iter(self) -> Self::IntoIter {
        self.deref_mut().iter_mut()
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Paragraph {
    pub style_id: Option<String>,
    pub numbering: Option<NumRef>,
    pub runs: Runs,
    /// 段落自身の書式（`w:pPr`）。スタイルの指定は `resolve_style` 側。
    pub props: ParaProps,
    pub fields: Vec<Field>,
    /// この段落のラン内にある画像（`Document::images` の番号）。本文・ヘッダーフッター・脚注の段落で共通の番号。
    pub images: Vec<usize>,
    /// 変更履歴（挿入・削除・書式変更）。読み込みで入る。`runs` は「変更後」の文字列。
    pub revisions: Vec<RevisionMark>,
    pub source: Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevisionKind {
    Insert,
    Delete,
    /// 書式の変更（`w:rPrChange`・`w:pPrChange`）。
    Format,
}

/// 変更履歴の1件。範囲は段落の文字（char）の位置。削除は `start == end`（変更後の文字列に無い）で、
/// 消された文字列を `text` に持つ。
/// 文字の挿入・削除・分割では `revisions.rs` が範囲を追従させる（貼り付け・目次の更新などは追従しない）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionMark {
    pub id: i32,
    pub kind: RevisionKind,
    pub author: String,
    pub date: String,
    pub start: usize,
    pub end: usize,
    pub text: String,
    /// 書式の変更の、変更前の（太字・斜体）。`None` は承諾だけできる。下線などと段落の揃えは `text` に持つ
    /// （`revisions::PARA_MARK` のある所）。
    pub old_format: Option<(bool, bool)>,
    /// 書式の変更の、変更前のフォント・大きさ・色（`Run` の直接指定そのまま）。却下で戻し、`rPrChange` に書く。
    pub old_style: Option<OldStyle>,
}

/// 変更前の（フォント名、大きさ（半ポイント）、文字色）。
pub type OldStyle = (Option<String>, Option<u32>, Option<String>);

/// コメント（`comments.xml`）。`range` は本文の対象範囲（本文のブロックの位置。範囲の指定が無ければ `None`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Comment {
    pub id: i32,
    pub author: String,
    pub initials: String,
    pub date: String,
    pub blocks: Vec<Block>,
    /// 返信なら親のコメントの id（`commentsExtended` の `paraIdParent`）。
    pub parent: Option<i32>,
    /// 解決済み（`commentsExtended` の `done`）。
    pub resolved: bool,
    pub range: Option<(crate::edit::Pos, crate::edit::Pos)>,
    /// `w15:paraId`（最後の段落）。返信・解決の対応づけに使う。
    pub para_id: String,
    pub source: Source,
}

impl Comment {
    pub fn text(&self) -> String {
        self.blocks
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => {
                    Some(p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
                }
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// 段落の書式（未指定は `None`＝スタイルから継承）。長さは twip。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParaProps {
    /// `w:spacing` の `line` と `lineRule`。
    pub line: Option<(i32, LineRule)>,
    pub before: Option<u32>,
    pub after: Option<u32>,
    pub left: Option<i32>,
    pub right: Option<i32>,
    /// 1行目（負ならぶら下げ）。
    pub first_line: Option<i32>,
    pub page_break_before: Option<bool>,
    pub keep_next: Option<bool>,
    pub keep_lines: Option<bool>,
    pub widow_control: Option<bool>,
    /// 段落の揃え（`w:jc`）。知らない値は `None`（揃えを変えなければ元のまま残る）。
    pub align: Option<Align>,
    /// タブ位置（`w:tabs`）。`Clear` は同じ位置の継承した指定を消す印。
    pub tabs: Vec<TabStop>,
    /// 段落の罫線（`w:pBdr`。表示だけに使い、保存では元の XML が残る）。
    /// 罫線のある段落は少ないので箱に入れる（段落を大きくしない）。
    pub borders: Option<Box<ParaBorders>>,
}

/// 段落の上下左右の罫線。`None` は指定なし（スタイルから継承）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParaBorders {
    /// （罫線, 文字との間の pt）。
    pub top: Option<(Border, u32)>,
    pub bottom: Option<(Border, u32)>,
    pub left: Option<(Border, u32)>,
    pub right: Option<(Border, u32)>,
}

/// タブ位置1つ。`pos` は段の左端からの twip。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabStop {
    pub pos: i32,
    pub align: TabAlign,
}

/// タブの揃え（`w:tab w:val`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabAlign {
    Left,
    Center,
    Right,
    Decimal,
    Clear,
}

/// 段落の揃え。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    /// 両端揃え（`both`）。
    Justify,
    /// 均等割り付け（`distribute`）。
    Distribute,
}

/// 上付き・下付き（`w:vertAlign`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VertAlign {
    Superscript,
    Subscript,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineRule {
    /// `line` は 1/240 行。
    #[default]
    Auto,
    Exact,
    AtLeast,
}

impl ParaProps {
    /// `self` を優先し、無い項目を `base` で埋める。
    pub fn or(&self, base: &ParaProps) -> ParaProps {
        ParaProps {
            line: self.line.or(base.line),
            before: self.before.or(base.before),
            after: self.after.or(base.after),
            left: self.left.or(base.left),
            right: self.right.or(base.right),
            first_line: self.first_line.or(base.first_line),
            page_break_before: self.page_break_before.or(base.page_break_before),
            keep_next: self.keep_next.or(base.keep_next),
            keep_lines: self.keep_lines.or(base.keep_lines),
            widow_control: self.widow_control.or(base.widow_control),
            align: self.align.or(base.align),
            tabs: {
                let mut tabs = base.tabs.clone();
                tabs.retain(|b| self.tabs.iter().all(|t| t.pos != b.pos));
                tabs.extend_from_slice(&self.tabs);
                tabs
            },
            borders: match (&self.borders, &base.borders) {
                (Some(a), Some(b)) => {
                    let side = |own: &Option<(Border, u32)>, base: &Option<(Border, u32)>| {
                        own.clone().or_else(|| base.clone())
                    };
                    Some(Box::new(ParaBorders {
                        top: side(&a.top, &b.top),
                        bottom: side(&a.bottom, &b.bottom),
                        left: side(&a.left, &b.left),
                        right: side(&a.right, &b.right),
                    }))
                }
                (a, b) => a.clone().or_else(|| b.clone()),
            },
        }
    }
}

impl Paragraph {
    /// ページ割りへ渡す書式。`style` は `Document::resolve_style` の結果。
    /// 改ページ文字（`w:br type=page`）は `Run.text` の U+000C として入っている。
    pub fn para_format(&self, style: Option<&Style>) -> crate::pagination::ParaFormat {
        use crate::pagination::{LineSpacing, ParaFormat};
        let p = match style {
            Some(s) => self.props.or(&s.para),
            None => self.props.clone(),
        };
        let pt = |t: i32| t as f32 / 20.0;
        let d = ParaFormat::default();
        ParaFormat {
            line_spacing: match p.line {
                Some((v, LineRule::Auto)) => LineSpacing::Auto(v as f32 / 240.0),
                Some((v, LineRule::Exact)) => LineSpacing::Exact(pt(v)),
                Some((v, LineRule::AtLeast)) => LineSpacing::AtLeast(pt(v)),
                None => d.line_spacing,
            },
            space_before: p.before.map_or(0.0, |v| pt(v as i32)),
            space_after: p.after.map_or(0.0, |v| pt(v as i32)),
            indent_left: p.left.map_or(0.0, pt),
            indent_right: p.right.map_or(0.0, pt),
            first_line: p.first_line.map_or(0.0, pt),
            page_break_before: p.page_break_before.unwrap_or(false),
            keep_next: p.keep_next.unwrap_or(false),
            keep_lines: p.keep_lines.unwrap_or(false),
            widow_control: p.widow_control.unwrap_or(d.widow_control),
            align: p.align.unwrap_or_default(),
            tabs: {
                let mut tabs: Vec<_> = p
                    .tabs
                    .iter()
                    .filter(|t| t.align != TabAlign::Clear)
                    .map(|t| (pt(t.pos), t.align))
                    .collect();
                tabs.sort_by(|a, b| a.0.total_cmp(&b.0));
                tabs
            },
            default_tab: d.default_tab,
        }
    }
}

/// 番号つき段落の参照（`w:numPr`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumRef {
    pub num_id: u32,
    pub level: u32,
}

/// `w:highlight` の名前と色（`RRGGBB`）。
pub const HIGHLIGHTS: [(&str, &str); 16] = [
    ("yellow", "FFFF00"),
    ("green", "00FF00"),
    ("cyan", "00FFFF"),
    ("magenta", "FF00FF"),
    ("blue", "0000FF"),
    ("red", "FF0000"),
    ("darkBlue", "000080"),
    ("darkCyan", "008080"),
    ("darkGreen", "008000"),
    ("darkMagenta", "800080"),
    ("darkRed", "800000"),
    ("darkYellow", "808000"),
    ("darkGray", "808080"),
    ("lightGray", "C0C0C0"),
    ("black", "000000"),
    ("white", "FFFFFF"),
];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    /// 下線（`w:u`。種類は持たず、変えなければ元のまま）。
    pub underline: bool,
    /// 取り消し線（`w:strike`・`w:dstrike`）。
    pub strike: bool,
    /// 隠し文字（`w:vanish`）。画面と PDF には出さず、保存では残す。
    pub hidden: bool,
    pub vert_align: Option<VertAlign>,
    /// ランに直接指定したフォント名（`w:rFonts`）。`None` はスタイルのまま。
    pub font: Option<String>,
    /// 読み込んだ `w:rFonts` の欧文と和文の指定（表示だけに使う。`font` を変えたら空にする）。
    pub face: Face,
    /// ランに直接指定した大きさ（`w:sz`、半ポイント）。
    pub size: Option<u32>,
    /// ランに直接指定した文字色（`w:color`、`RRGGBB`）。
    pub color: Option<String>,
    /// 蛍光ペン（`w:highlight w:val`。名前は `HIGHLIGHTS` のもの）。
    pub highlight: Option<&'static str>,
    /// 脚注・文末脚注の参照（`w:footnoteReference`・`w:endnoteReference`）。`id` は `Footnote::id` と対応。
    pub note_ref: Option<NoteRef>,
    /// 保存で新しく足す行内画像（WR-M5-1c）。読み込んだ画像は入らない（`Document::images`）。
    pub new_image: Option<NewImage>,
    /// Markdown のリンク・画像の行き先（WR-M5-1o）。.md から開いたときだけ入り、.md に書くときに使う。
    /// 画像の行き先は読みに行かない（AC-028）。
    pub md_link: Option<MdLink>,
    /// 読み込んだ .docx のハイパーリンク（`w:hyperlink`・`HYPERLINK` の `w:fldSimple`）。
    /// `None` にすると保存で包みの要素を外す（`Editor::unlink`）。足すことはできない。
    pub link: Option<Hyperlink>,
    /// このランが読み込んだ画像だけを持つときの `Document::images` の番号（`Editor::delete_image`）。
    pub image: Option<usize>,
    /// 新しく挿入したページ番号・総ページ数のフィールド（WR-M2-13）。`text` は表示値で、保存で `w:fldSimple` にする。
    /// 読み込んだフィールドはここに入らない（`Paragraph::fields`）。
    pub new_field: Option<PageField>,
    /// 読み込んだ `PAGE`・`NUMPAGES`・`DATE` の表示値のラン（画面と PDF で計算し直す。保存には使わない）。
    pub field: Option<FieldMark>,
    pub source: Source,
    /// 画像の大きさと位置の直し（読み込んだ画像と、挿入した浮動の画像の位置）。
    pub picture: Option<PictureEdit>,
}

/// `None` の所は元のまま。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PictureEdit {
    /// 大きさ（EMU）。
    pub size: Option<(u64, u64)>,
    /// 浮動の位置（EMU）。
    pub offset: Option<(i64, i64)>,
}

/// `id` はそのラン群のフィールド（`Paragraph::fields` の番号）。同じ `id` の続くランの文字が
/// `cached` のままのときだけ計算した値に差し替える（編集した所は編集どおり出す）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FieldMark {
    pub id: usize,
    pub instr: String,
    pub cached: String,
}

/// 欧文と和文のフォント名。`+` で始まる名前はテーマの指定（`Document::theme_fonts` の鍵）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Face {
    pub latin: Option<String>,
    pub east_asia: Option<String>,
}

impl Face {
    /// 指定の無い方を `base` で埋める。
    pub fn or(&self, base: &Face) -> Face {
        Face {
            latin: self.latin.clone().or_else(|| base.latin.clone()),
            east_asia: self.east_asia.clone().or_else(|| base.east_asia.clone()),
        }
    }
}

/// 挿入できるフィールド。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageField {
    /// このページの番号（`PAGE`）。
    Page,
    /// 総ページ数（`NUMPAGES`）。
    NumPages,
    /// 図の図表番号（`SEQ 図`、`caption.rs`）。
    SeqFigure,
    /// 表の図表番号（`SEQ 表`）。
    SeqTable,
}

impl PageField {
    pub fn instr(self) -> &'static str {
        match self {
            PageField::Page => "PAGE",
            PageField::NumPages => "NUMPAGES",
            PageField::SeqFigure => "SEQ 図 \\* ARABIC",
            PageField::SeqTable => "SEQ 表 \\* ARABIC",
        }
    }
}

/// Markdown のリンク `[文字](url)`・画像 `![代替文字](url)` の行き先。ランの文字が表示の文字・代替文字。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdLink {
    pub url: String,
    pub image: bool,
}

/// .docx のリンク。`url` は外の行き先（文書の中への移動は `None`）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Hyperlink {
    pub url: Option<String>,
    /// `w:hyperlink` の `r:id`（読み込みで `url` を引く）。
    pub rel_id: Option<String>,
    /// 解除で一緒に外す文字スタイル（Word の「ハイパーリンク」）。
    pub style: Option<String>,
}

/// 新しく挿入する画像のバイト列。保存で `/word/media/` の部品・rels・Content_Types にする（D-058）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewImage {
    /// 文書の中で重ならない番号（部品名・関係の id に使う）。
    pub id: u32,
    /// 拡張子（png・jpeg・jpg・gif・bmp）。
    pub ext: String,
    pub bytes: Vec<u8>,
    /// 大きさ（EMU）。
    pub cx: u64,
    pub cy: u64,
    /// 折り返し。`None` は行内。
    pub wrap: Option<Wrap>,
}

/// ラン内の脚注参照の位置。本文は `Document::footnotes` から `id`・`endnote` で引く。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteRef {
    pub id: i32,
    pub endnote: bool,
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
    /// 隠し文字（`w:vanish`）。
    pub vanish: Option<bool>,
    /// 文字の大きさ（half-point）。
    pub size: Option<u32>,
    /// `w:rFonts`（表示だけに使う）。
    pub face: Face,
    /// 文字色（`w:color`、`RRGGBB`。表示だけに使い、保存では元の XML が残る）。
    pub color: Option<String>,
    /// `w:pPr`（段落スタイルの書式）。
    pub para: ParaProps,
    /// スタイル側の `w:numPr`（`numId`・`ilvl`）。指定の無い方は `basedOn` の親から。
    pub num_id: Option<u32>,
    pub num_level: Option<u32>,
    pub source: Source,
}

impl Document {
    /// `body` の各ブロックがどのセクションか。最後以外の節は、その節の区切りの段落（`sectPr` を持つ段落）で終わる。
    /// 区切りの段落が消えた節は数えない。
    pub fn block_sections(&self) -> Vec<usize> {
        let last = self.sections.len().saturating_sub(1);
        let mut ends: Vec<(usize, usize)> = self
            .sections
            .iter()
            .take(last)
            .enumerate()
            .filter(|(_, s)| !s.source.part.is_empty())
            .filter_map(|(i, s)| {
                let at = self.body.iter().position(|b| {
                    matches!(b, Block::Paragraph(p)
                            if p.break_source() == (s.source.part.as_str(), s.source.index))
                })?;
                Some((at, i))
            })
            .collect();
        ends.sort_unstable();
        let mut next = ends.into_iter().peekable();
        let mut out = Vec::with_capacity(self.body.len());
        for b in 0..self.body.len() {
            while next.peek().is_some_and(|e| e.0 < b) {
                next.next();
            }
            out.push(next.peek().map_or(last, |e| e.1));
        }
        out
    }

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
            out.vanish = out.vanish.or(base.vanish);
            out.size = out.size.or(base.size);
            out.face = out.face.or(&base.face);
            out.color = out.color.or_else(|| base.color.clone());
            out.para = out.para.or(&base.para);
            out.num_id = out.num_id.or(base.num_id);
            out.num_level = out.num_level.or(base.num_level);
            cur = base;
        }
        Some(out)
    }

    /// 段落に効いている番号。段落の `w:numPr` が無ければスタイルのもの。`numId` 0 は番号なし。
    pub fn numbering_of(&self, p: &Paragraph) -> Option<NumRef> {
        let r = p.numbering.clone().or_else(|| {
            let s = self.resolve_style(p.style_id.as_deref())?;
            Some(NumRef {
                num_id: s.num_id?,
                level: s.num_level.unwrap_or(0),
            })
        })?;
        (r.num_id != 0).then_some(r)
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

/// `numbering.xml`（`lvlOverride` は `startOverride` だけ読む）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Numbering {
    /// 部品名（例 `/word/numbering.xml`）。部品が無い文書は `None`。
    pub part: Option<String>,
    pub abstracts: Vec<AbstractNum>,
    pub nums: Vec<Num>,
    /// `w:lvlOverride/w:startOverride`。
    pub start_overrides: Vec<StartOverride>,
}

/// `num` ごとの開始番号の上書き。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StartOverride {
    pub num_id: u32,
    pub level: u32,
    pub start: u32,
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
    /// 縦書き（`w:textDirection` が `tbRl`・`tbRlV`）。
    pub vertical: bool,
    /// ヘッダー・フッターの用紙の端からの距離（`w:pgMar` の header・footer。twip）。
    pub header_distance: Option<u32>,
    pub footer_distance: Option<u32>,
    pub header_footer_refs: Vec<HeaderFooterRef>,
    /// この節の最初のページの番号（`w:pgNumType` の `start`）。
    pub page_start: Option<u32>,
    /// ページ番号の形式（`w:pgNumType` の `fmt`。`lowerRoman` など）。
    pub page_fmt: Option<String>,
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

/// 1つの表の列の上限（Word と同じ）。
pub(crate) const MAX_COLS: usize = 63;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub rows: Vec<TableRow>,
    /// 幅・結合・罫線・塗り。
    pub layout: TableLayout,
    pub source: Source,
}

impl Table {
    /// 列の数（いちばん長い行）。
    pub fn cols(&self) -> usize {
        self.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0)
    }

    /// 結合で隠れるセルなら、その結合の先頭のセル。行の前の空きなら行の最初のセル。ほかは自分。
    pub fn merge_head(&self, row: usize, cell: usize) -> (usize, usize) {
        if let Some(r) = self.rows.get(row)
            && cell < r.grid_before
        {
            return (row, r.grid_before);
        }
        self.layout
            .merges
            .iter()
            .find(|m| {
                (m.row..m.row + m.row_span).contains(&row)
                    && (m.col..m.col + m.col_span).contains(&cell)
            })
            .map_or((row, cell), |m| (m.row, m.col))
    }

    /// セル → そのセルを含む結合。
    pub(crate) fn merge_map(&self) -> std::collections::HashMap<(usize, usize), CellMerge> {
        let mut out = std::collections::HashMap::new();
        let cols = self.cols();
        for m in &self.layout.merges {
            for r in m.row..m.row.saturating_add(m.row_span).min(self.rows.len()) {
                for c in m.col..m.col.saturating_add(m.col_span).min(cols) {
                    out.insert((r, c), *m);
                }
            }
        }
        out
    }

    /// 行ごとにセルの数が違う形式（.doc・.rtf）の表。短い行は最後のセルを残りの列に広げる。
    pub(crate) fn from_uneven(mut rows: Vec<TableRow>) -> Table {
        let mut layout = TableLayout::default();
        let cols = rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
        // 小さなファイルで大量のセルを作らせない
        if cols <= MAX_COLS && rows.len().saturating_mul(cols) <= MAX_GRID_CELLS {
            for (row, r) in rows.iter_mut().enumerate() {
                let len = r.cells.len().max(1);
                if len < cols {
                    layout.merges.push(CellMerge {
                        row,
                        col: len - 1,
                        row_span: 1,
                        col_span: cols - len + 1,
                    });
                }
                r.cells.resize(cols, vec![]);
            }
        }
        Table {
            rows,
            layout,
            ..Default::default()
        }
    }
}

/// 結合を格子に広げるときのセルの数の上限（1つの部品の合計）。
pub(crate) const MAX_GRID_CELLS: usize = 200_000;

/// 表の見た目の指定。読み込んだ表では、元の指定が分かるものが入る。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TableLayout {
    /// 列の幅（twip）。`None` は指定なし。
    pub col_widths: Vec<Option<u32>>,
    pub merges: Vec<CellMerge>,
    /// セルごとの塗り（`RRGGBB`）。
    pub fills: Vec<(usize, usize, String)>,
    /// 表全体の罫線。`None` は指定なし（0.5pt の黒で描く）。読み込みでは、外枠と内側が同じでセルごとの
    /// 指定が無い表だけ入る。
    pub border: Option<Border>,
    /// 表スタイルの id（段落の間隔などの既定。表示だけに使う）。
    pub style: Option<String>,
    /// 表そのものの寄せ（`tblPr/jc`。表示だけに使う）。
    pub align: Option<Align>,
    /// セルの見た目（塗り・縦の位置・表スタイルの文字。表示だけに使う）。鍵は読み込んだときのセル
    /// （行, 列）= `TableRow::cell_from` の先頭なので、行や列を足し引きしてもずれない。
    pub looks: std::collections::BTreeMap<(usize, usize), CellLook>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CellLook {
    /// 表・表スタイルから来る塗り（セル自身の塗りは `TableLayout::fills`）。
    pub fill: Option<String>,
    pub color: Option<String>,
    pub bold: bool,
    pub valign: CellVAlign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CellVAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

/// 表スタイルの塗りと文字。`cond` は `tblStylePr` の種類（`firstRow` など）ごと。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TableStyleLook {
    pub base: CellLook,
    pub cond: std::collections::BTreeMap<String, CellLook>,
}

/// 結合したセルの範囲（左上が `row`・`col`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellMerge {
    pub row: usize,
    pub col: usize,
    pub row_span: usize,
    pub col_span: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Border {
    /// 太さ（1/8 pt）。0 は罫線なし。
    pub width: u32,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TableRow {
    /// 見出し行（ページをまたぐとき繰り返す）。
    pub is_header: bool,
    /// `w:cantSplit`（行の途中でページを分けない）。
    pub cant_split: bool,
    /// 表の格子の列ごとのセル。横の結合で隠れるセルも並びに入る（中身は空）。
    pub cells: Vec<Vec<Block>>,
    /// 行の前の空き（`w:gridBefore`）。`cells` の先頭のこの数は、セルではない。
    pub grid_before: usize,
    /// `w:trHeight`（twip, ちょうどか）。ちょうどでなければ「以上」。表示だけに使う。
    pub height: Option<(u32, bool)>,
    /// セルごとの、中身の元のセル（読み込んだ表の行, 列）。先頭がセルの設定（`tcPr`）の元。結合で中身を
    /// 移すと増え、`Block` の `Source::index` は並べた元のセルの子を通しで数えた位置になる。
    /// 足りない分は新しいセル。
    pub cell_from: Vec<Vec<(usize, usize)>>,
    pub source: Source,
}

impl TableRow {
    pub(crate) fn from(&self, col: usize) -> &[(usize, usize)] {
        self.cell_from.get(col).map_or(&[], |v| v)
    }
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
    /// 切り抜き（左・上・右・下。各辺 1/1000 %、`a:srcRect` そのまま）。
    pub crop: [i32; 4],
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
    /// `w:sdt`（Word の「ページ番号」の部品など）の中の段落と、その `sdt` の部品内の番号。表示にだけ使う。
    pub wrapped: Vec<(usize, Paragraph)>,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Footnote {
    pub id: i32,
    pub endnote: bool,
    pub blocks: Vec<Block>,
    pub source: Source,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pagination::LineSpacing;

    #[test]
    fn para_format_merges_style() {
        let st = Style {
            para: ParaProps {
                before: Some(240),
                keep_next: Some(true),
                line: Some((360, LineRule::Auto)),
                ..Default::default()
            },
            ..Default::default()
        };
        let p = Paragraph {
            props: ParaProps {
                before: Some(100),
                first_line: Some(-20),
                widow_control: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        let f = p.para_format(Some(&st));
        assert_eq!(f.space_before, 5.0);
        assert_eq!(f.first_line, -1.0);
        assert!(f.keep_next && !f.widow_control);
        assert_eq!(f.line_spacing, LineSpacing::Auto(1.5));
        assert!(Paragraph::default().para_format(None).widow_control);
    }
}
