//! 資料モデル（SPEC 13章の用語）。ppew-ooxml が .pptx / .ppt から作り、layout が描画命令にする。
//!
//! - 値は継承（テーマ → マスター → レイアウト → スライド）を**解決済み**で持つ。描画側で解決し直さない。
//! - 各要素は `SourceRef` で元の XML を指す。往復保存で「変えた所だけ書き換える」ために使う。
//! - 長さは EMU の整数（`Emu`）。丸めで位置をずらさない（AC-007）。

use std::borrow::Cow;
use std::sync::Arc;

/// Office の長さの単位。1インチ = 914400 EMU、1ポイント = 12700 EMU。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Emu(pub i64);

impl Emu {
    pub const PER_INCH: i64 = 914_400;
    pub const PER_POINT: i64 = 12_700;

    pub fn to_points(self) -> f32 {
        self.0 as f32 / Self::PER_POINT as f32
    }
}

/// 位置と大きさ（EMU）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: Emu,
    pub y: Emu,
    pub width: Emu,
    pub height: Emu,
}

/// 図形の配置。回転は 1/60000 度（OOXML の `rot` そのまま）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transform {
    pub rect: Rect,
    pub rotation: i32,
    pub flip_h: bool,
    pub flip_v: bool,
}

/// 色（sRGB、不透明度つき）。テーマ色などは解決済みの値を入れる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
}

/// 元の XML の場所。`part` は正規化した部品名（例 `/ppt/slides/slide1.xml`）、
/// `path` は部品のルートからの子要素の番号の列（往復保存で要素を特定する）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SourceRef {
    pub part: String,
    pub path: Vec<u32>,
}

/// 1つの .pptx / .ppt の中身。
#[derive(Clone, Debug, PartialEq)]
pub struct Presentation {
    pub slide_size: (Emu, Emu),
    /// 開いてから変える前のスライドの大きさ（変えた順。読み込んだ直後は空）。保存で同じ縮尺を
    /// 元の XML に掛けるのに使う（D-164）。
    pub prev_sizes: Vec<(Emu, Emu)>,
    pub slides: Vec<Slide>,
    /// 1枚目のスライド番号（`p:presentation/@firstSlideNum`。普通は 1）。
    pub first_slide_number: i64,
    /// 資料が使っているフォント名（無いフォントの通知に使う。AC-019）。
    pub fonts_used: Vec<String>,
    /// 使えるレイアウト（マスターの順、各マスターの中はレイアウトの順）。.ppt では空。
    pub layouts: Vec<LayoutInfo>,
    /// 新しいノートの本文の既定（ノートマスターから継承を解決した、空の段落1つの本文。D-022）。
    /// 新しいノートはこれを写して文字を入れる。同じ書式なら保存で書式を書かない（継承のまま）。
    /// ノートマスターの無い資料では、保存で作る最小のノートマスターの値。保存では比べない。
    pub notes_default: TextBody,
    /// 読み込み時の警告（資料は開けたが読めなかった部品。D-022）。保存では比べない。
    pub warnings: Vec<LoadWarning>,
}

impl Presentation {
    /// `index` 枚目を表示・印刷するときの形。スライド番号の欄を、いまの位置の番号にする。
    pub fn shown_slide(&self, index: usize) -> Option<Cow<'_, Slide>> {
        let slide = self.slides.get(index)?;
        if !slide.shapes.iter().any(has_slide_number) {
            return Some(Cow::Borrowed(slide));
        }
        let number = self.first_slide_number.saturating_add(index as i64);
        let mut slide = slide.clone();
        for shape in &mut slide.shapes {
            set_slide_number(shape, &number.to_string());
        }
        Some(Cow::Owned(slide))
    }
}

fn has_slide_number(shape: &Shape) -> bool {
    let body = |t: &TextBody| {
        let mut runs = t.paragraphs.iter().flat_map(|p| &p.runs);
        runs.any(|r| r.props.slide_number.is_some())
    };
    match &shape.kind {
        ShapeKind::Geometry(g) => g.text.as_ref().is_some_and(body),
        ShapeKind::Table(t) => t.rows.iter().flat_map(|r| &r.cells).any(|c| body(&c.text)),
        ShapeKind::Group { children, .. } => children.iter().any(has_slide_number),
        _ => false,
    }
}

fn set_slide_number(shape: &mut Shape, number: &str) {
    let body = |t: &mut TextBody| {
        for run in t.paragraphs.iter_mut().flat_map(|p| &mut p.runs) {
            if run.props.slide_number.as_ref() == Some(&run.text) {
                run.text = number.to_owned();
            }
        }
    };
    match &mut shape.kind {
        ShapeKind::Geometry(g) => g.text.iter_mut().for_each(body),
        ShapeKind::Table(t) => {
            let cells = t.rows.iter_mut().flat_map(|r| &mut r.cells);
            cells.for_each(|c| body(&mut c.text));
        }
        ShapeKind::Group { children, .. } => {
            children
                .iter_mut()
                .for_each(|c| set_slide_number(c, number));
        }
        _ => {}
    }
}

impl Default for Presentation {
    fn default() -> Self {
        Self {
            slide_size: (Emu::default(), Emu::default()),
            prev_sizes: Vec::new(),
            first_slide_number: 1,
            slides: Vec::new(),
            fonts_used: Vec::new(),
            layouts: Vec::new(),
            notes_default: default_notes_body(),
            warnings: Vec::new(),
        }
    }
}

/// ノートマスターが分からないときのノートの本文の既定（最小のノートマスターと同じ 12pt・黒・余白）。
/// フォント名はテーマが分からないので空。
pub fn default_notes_body() -> TextBody {
    TextBody {
        insets: [Emu(91_440), Emu(45_720), Emu(91_440), Emu(45_720)],
        anchor: VerticalAnchor::default(),
        wrap: true,
        autofit: AutoFit::None,
        paragraphs: vec![Paragraph {
            line_spacing: 1.0,
            end_props: RunProps {
                size: 1200,
                ..RunProps::default()
            },
            ..Paragraph::default()
        }],
    }
}

/// 読み込み時の警告。文言は持たない（画面が日本語にする）。資料の文字列を入れない（CLAUDE.md 0章）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadWarning {
    pub kind: LoadWarningKind,
    /// 対象のスライド（0 始まり）。資料全体なら `None`。
    pub slide: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoadWarningKind {
    /// ノートの部品が壊れている・上限を超える（ノートは空として開く）。
    BrokenNotes,
    /// ノートの関係がパッケージの外・外部を指す（辿らない。AC-025・AC-027）。
    ExternalNotes,
    /// コメントの部品（新しい形式）か作者の部品が壊れている・上限を超える（そのスライドのコメントは空として開く。
    /// 作者の部品のときは `slide` が `None` で、作者名を空として読む）。
    BrokenComments,
    /// アニメーションの効果が上限を超える（上限までを読み、残りは編集不可。保存しても元の XML のまま残る）。
    AnimationTruncated,
    /// SmartArt のデータ・描画の部品（`dsp:drawing`）か描画の関係が壊れている・上限を超える
    /// （図として描けず、代わりの画像か「未対応」の枠で表示する。保存しても元の部品はそのまま残る）。
    BrokenDiagram,
    /// 図形の総数が上限（20万）を超える（超えた分の図形は読まない。保存しても元の XML のまま残る）。
    TooManyShapes,
    /// `p:sldIdLst` に同じスライドの部品を指す項目が2つ以上ある（2つ目以降は読まない。保存しても元の項目は残る）。
    DuplicateSlide,
    /// 縦書きの指定がある文字を横書きで表示する（保存しても指定は残る）。
    VerticalText,
}

/// スライドのレイアウト（`slideLayoutN.xml`）。「レイアウトから追加」で使う。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutInfo {
    /// 表示名（`p:cSld/@name`）。
    pub name: String,
    /// 部品名（例 `/ppt/slideLayouts/slideLayout1.xml`）。
    pub part: String,
    /// 継承を解決した背景。
    pub background: Option<Fill>,
    /// マスター・レイアウト由来の飾りの図形（`inherited = true`。D-010）。
    pub decor: Vec<Shape>,
    pub placeholders: Vec<LayoutPlaceholder>,
}

/// レイアウトのプレースホルダ。`shape` は継承を解決した空の枠（文字は書式だけの空の段落1つ）。
/// `shape.source` はレイアウトの `p:sp` を指す（保存で `p:nvPr/p:ph` を写す手がかり）。
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutPlaceholder {
    /// `p:ph/@type`（無ければ `obj`）。
    pub kind: String,
    pub idx: Option<u32>,
    pub shape: Shape,
}

/// 資料の1ページ。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slide {
    pub background: Option<Fill>,
    pub shapes: Vec<Shape>,
    /// 発表しないスライド（`show="0"`）。
    pub hidden: bool,
    pub source: SourceRef,
    /// このスライドに入るときの画面切り替え（`p:transition`）。
    pub transition: Option<Transition>,
    /// 発表でのアニメーションの手順（`p:timing` の主シーケンス）。PowerPoint と同じ順。
    pub animation: Vec<AnimationStep>,
    /// 使うレイアウト（`Presentation::layouts` の番号）。.ppt では `None`。
    pub layout: Option<usize>,
    /// 発表者のノート（`notesSlide` の本文のプレースホルダの文字。M7、AC-040）。無ければ `None`。
    pub notes: Option<TextBody>,
    /// コメント（M8、AC-041）。新しい形式（p188）があればそれ、無ければ従来の形式（編集不可）。D-024。
    pub comments: Vec<Comment>,
}

/// スライドのコメント（M8、AC-041。形式は D-020 の TBD-007、決め事は D-024）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comment {
    pub author: CommentAuthor,
    /// 作った日時。読んだ文字列のまま（新形式 `@created`、従来 `@dt`。従来で無ければ空）。
    /// 新しく作るときは ISO 8601（例 `2026-11-22T10:00:00.000`）。
    pub created: String,
    /// 本文（新形式 `p188:txBody`、従来 `p:text` は段落に分けて入れる）。
    pub body: TextBody,
    /// スライド上の印の位置（EMU に換算済み。換算は ppew-ooxml）。新形式で `pos` が無ければ `None`。
    pub position: Option<(Emu, Emu)>,
    /// 付け先の図形の番号（`ac:spMk/@id` = その図形の `Shape::id`。D-118）。
    /// スライドに付けた・従来の形式・値が壊れているときは `None`。
    pub anchor_shape: Option<u32>,
    /// 解決済み（`status` が `resolved`・`closed`）。D-024 (2)。
    pub resolved: bool,
    /// 返信（新形式 `p188:replyLst`）。従来の形式には無い。
    pub replies: Vec<CommentReply>,
    /// 従来の形式で読んだ（表示のみ。編集の操作は断る。部品はバイト単位で残す。D-024 (1)）。
    pub legacy: bool,
    /// 元の `cm` 要素（`part` はコメントの部品名）。新しく足したコメントは空。
    pub source: SourceRef,
}

/// コメントの返信（新形式 `p188:reply`）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommentReply {
    pub author: CommentAuthor,
    pub created: String,
    pub body: TextBody,
    /// 元の `reply` 要素。新しく足した返信は空。
    pub source: SourceRef,
}

/// コメントの作者。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommentAuthor {
    /// 表示名（作者の部品の `name`）。新しく作るときは TBD-008 の作者名。
    pub name: String,
    /// 読んだ作者の識別子（新形式 `author/@id`、従来 `cmAuthor/@id` の文字列）。
    /// 新しい作者は空（保存で作者の部品に足して振る）。
    pub id: String,
}

/// 向き。画面切り替えでは動く向き（OOXML の `dir`）、スライドインでは入ってくる側。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// 画面切り替え。
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub kind: TransitionKind,
    pub duration_ms: u32,
}

/// 画面切り替えの種類（`p:transition` の子要素。M9、D-029・D-030）。向き以外の細かい属性は
/// 読み込み時の XML に残り、触らなければそのまま保存される。知らない種類・属性が未確認の種類は `Other`
/// （SL-M9-10 で io が属性を確かめてから足す。足すときは持つ値の形を出典どおりにする）。
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TransitionKind {
    Fade,
    Push(Direction),
    Wipe(Direction),
    /// 新しいスライドが上から覆う（`p:cover`。向きは 8 方向。出典: docs/vendor/ooxml-animation の U23）。
    Cover(EightDirection),
    /// 古いスライドが引き抜かれる（`p:pull`。向きは 8 方向。U24）。
    Pull(EightDirection),
    /// 切り替えなし。`thru_black` は一度黒を通る（`p:cut/@thruBlk`）。
    Cut {
        thru_black: bool,
    },
    Dissolve,
    Circle,
    Diamond,
    Newsflash,
    Plus,
    Random,
    Wedge,
    /// ブラインド（`p:blinds/@dir` の horz・vert）。
    Blinds(Orient),
    Checker(Orient),
    Comb(Orient),
    RandomBar(Orient),
    /// ズーム（`p:zoom/@dir` の in・out）。
    Zoom(InOut),
    /// 分割（`p:split/@orient` と `@dir`）。
    Split {
        orient: Orient,
        dir: InOut,
    },
    /// 斜めに流れる帯（`p:strips/@dir` は ld・lu・rd・ru の斜め 4 方向。他の値は `Other`）。
    Strips(EightDirection),
    /// 回転（`p:wheel/@spokes`。スポークの数）。
    Wheel {
        spokes: u32,
    },
    /// 再生しない種類（要素名）。切り替えずにすぐ表示する。
    Other(String),
}

/// 水平・垂直（`horz` `vert`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orient {
    Horizontal,
    Vertical,
}

/// 内向き・外向き（`in` `out`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InOut {
    In,
    Out,
}

/// 8 方向（`ST_TransitionEightDirectionType`。`l` `r` `u` `d` `lu` `ru` `ld` `rd`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EightDirection {
    Left,
    Right,
    Up,
    Down,
    LeftUp,
    RightUp,
    LeftDown,
    RightDown,
}

/// クリック1回分のアニメーション。`on_click` が偽なら（最初の手順だけ）スライドに入った直後に始まる。
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationStep {
    pub on_click: bool,
    /// 開始が図形のクリックのとき、その図形の `Shape::id`（`p:cond evt="onClick"` の `p:spTgt`）。M9。
    pub trigger_shape: Option<u32>,
    pub effects: Vec<Effect>,
}

/// 1つの効果。開始はその手順の開始からの `delay_ms`。
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    /// 対象の図形の `Shape::id`（スライド自身の図形）。
    pub shape_id: u32,
    pub class: EffectClass,
    pub kind: EffectKind,
    /// 手順の中での開始のきっかけ（`nodeType`。クリック・直前と同時・直前の後）。M9。
    pub start: EffectStart,
    pub delay_ms: u32,
    pub duration_ms: u32,
    /// 軌跡（`p:animMotion/@path`）の文字列そのまま（`EffectKind::Motion` のとき）。M9。
    pub motion_path: Option<String>,
    /// PowerPoint の `presetID`・`presetSubtype`・`grpId`。見た目の決め手にはせず、書き戻しのために持つ（D-029）。M9。
    pub preset: Option<EffectPreset>,
}

/// 効果の開始のきっかけ（`p:cTn/@nodeType` の `clickEffect` `withEffect` `afterEffect`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EffectStart {
    OnClick,
    WithPrevious,
    AfterPrevious,
}

/// `p:cTn` の `presetID`・`presetSubtype`（ビットのフラグ）・`grpId`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectPreset {
    pub id: u32,
    pub subtype: u32,
    pub group: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EffectClass {
    /// 登場（`entr`）。最初の効果が登場の図形は、それまで隠れている。
    Entrance,
    /// 退場（`exit`）。終わった後は隠れる。
    Exit,
    /// 強調（`emph`）。図形はそのまま見え、効果の間だけ見た目が変わる。M9。
    Emphasis,
    /// 軌跡（`path`）。図形は見えたまま動く。M9。
    Path,
    /// その他（`verb`・`mediacall` など。何も実行せず、見た目も変えない。D-029）。
    Other,
}

/// 効果の種類。見た目は動作の要素（`p:set`・`p:animScale`・`p:animRot` など）から決め、
/// `presetID` から決めない（D-029）。io は動作要素 → 種類で読む。知らないものは `Other`（表示だけ。何も実行しない）。
/// 数値は出典（U21・U22）の単位のまま: 角度は 60000 分の 1 度、拡大率は 1000 分の 1 パーセント。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EffectKind {
    Fade,
    /// スライドイン（PowerPoint の英語名 Fly In）。入ってくる側。
    FlyIn(Direction),
    Zoom,
    /// 現れる・消えるだけ（`p:set` による表示の切り替え）。M9。
    Appear,
    /// 回転（`p:animRot`）。`by` は回転量（60000 分の 1 度）。M9。
    Spin {
        by: i32,
    },
    /// 拡大・縮小（`p:animScale`）。`by_x`・`by_y` は 1000 分の 1 パーセント。M9。
    Scale {
        by_x: i32,
        by_y: i32,
    },
    /// 色の変化（`p:animClr`）。色の値は元の XML に残る。見た目は表示だけ（M9 は再生しない）。
    ColorChange,
    /// 軌跡（`p:animMotion`）。点列は `Effect::motion_path`。M9。
    Motion,
    /// 動かさない種類（`presetID`）。そのステップで表示だけする。
    Other(u32),
}

/// スライド上の物の総称。
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub id: u32,
    pub name: String,
    pub transform: Transform,
    pub kind: ShapeKind,
    pub source: SourceRef,
    /// マスター・レイアウト由来の飾りの図形（D-010）。描くが、選択・編集はできない。
    pub inherited: bool,
    /// 図形のハイパーリンク（`p:cNvPr/a:hlinkClick` の外部の関係先の URL そのまま）。
    /// 開くのはクリックして確認した後だけ（AC-027）。
    pub hyperlink: Option<String>,
    /// プレースホルダの種類と番号（`p:nvPr/p:ph`）。プレースホルダでなければ `None`。
    pub placeholder: Option<Placeholder>,
}

/// プレースホルダの種類と番号（`p:ph/@type`（無ければ `obj`）と `@idx`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder {
    pub kind: String,
    pub idx: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ShapeKind {
    /// 図形・テキストボックス（`p:sp`）。
    Geometry(Geometry),
    /// 画像（`p:pic`）。
    Picture(Picture),
    Table(Table),
    /// グループ（`p:grpSp`）。子の座標は `child_rect` を基準にした値。
    Group {
        child_rect: Rect,
        children: Vec<Shape>,
    },
    /// グラフ（`c:chart` を指す graphicFrame）。中身は chart で読む。
    Chart(ChartRef),
    /// まだ理解しない物（SmartArt など）。ファイル内の代わりの画像があれば表示する。
    Unsupported {
        fallback: Option<Image>,
    },
    /// SmartArt。ファイル内の描画済みの図形（`dsp:drawing`）で表示する。子の座標は枠の左上が原点。
    /// 描くが、選択・編集はできない（中身は保存時にそのまま残す）。
    Diagram {
        children: Vec<Shape>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    /// プリセット形状の名前（`rect`・`roundRect`・`ellipse` など、OOXML の `prst` そのまま）。
    /// `None` は自由形状（`custGeom`）で、`custom_path` を使う。
    pub preset: Option<String>,
    /// プリセットの調整値（`a:gd` の名前と値）。
    pub adjust: Vec<(String, i64)>,
    pub custom_path: Vec<PathCommand>,
    /// `custom_path` を作った時の図形の幅と高さ（元のパスが `w`・`h` を持つときだけ）。大きさを
    /// 変えたら、この比で伸ばして描く。`None` はそのまま描く。
    pub custom_size: Option<(Emu, Emu)>,
    pub fill: Option<Fill>,
    pub line: Option<Line>,
    pub text: Option<TextBody>,
    pub shadow: Option<Shadow>,
    /// 線の始点・終点の矢印（`a:headEnd`・`a:tailEnd`）。
    pub arrows: [Option<ArrowEnd>; 2],
    /// コネクタの始点・終点をつないだ図形の ID と接続点の番号（`a:stCxn`・`a:endCxn`）。
    pub connect: [Option<(u32, u32)>; 2],
}

impl Geometry {
    /// 線とコネクタの形か（`flowChartConnector` は丸い図形なので含めない）。
    pub fn is_line(&self) -> bool {
        self.preset.as_deref().is_some_and(|p| {
            p == "line"
                || ["straightConnector", "bentConnector", "curvedConnector"]
                    .iter()
                    .any(|k| p.starts_with(k))
        })
    }
}

/// 線の端の矢印。`width`・`length` は線の太さに対する倍率（sm=2・med=3・lg=5）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArrowEnd {
    pub kind: ArrowKind,
    pub width: u8,
    pub length: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowKind {
    /// `triangle`・`stealth`。
    Triangle,
    /// `arrow`（開いた矢じり）。
    Open,
    Oval,
    Diamond,
}

/// 外側の影（`a:outerShdw`）。ずれは方向と距離から求めた x・y。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub color: Color,
    pub offset_x: Emu,
    pub offset_y: Emu,
    /// ぼかしの半径。
    pub blur: Emu,
}

/// 自由形状のパス。座標は図形の左上を原点にした EMU。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCommand {
    MoveTo(Emu, Emu),
    LineTo(Emu, Emu),
    CubicTo(Emu, Emu, Emu, Emu, Emu, Emu),
    Close,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Solid(Color),
    /// 位置（0〜100000）と色の組、角度（1/60000 度）。
    LinearGradient {
        stops: Vec<(u32, Color)>,
        angle: i32,
    },
    Image(Image),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub color: Color,
    pub width: Emu,
    pub dash: Dash,
}

/// 線種（`a:prstDash`）。`sys*` などは近いものに読み、線種を変えない限り元の値を保存する。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dash {
    #[default]
    Solid,
    Dot,
    Dash,
    DashDot,
    LongDash,
}

/// 画像のデータ。同じ部品は `Arc` で共有する。
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    /// 部品名（往復保存で同じ部品を指すため）。
    pub part: String,
    pub data: Arc<[u8]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub image: Image,
    /// 切り抜き（各辺 1/1000 %、`a:srcRect` そのまま）。
    pub crop: [i32; 4],
    pub shadow: Option<Shadow>,
    /// 動画・音声の印（`a:videoFile`・`a:audioFile`・`p14:media`）。画像は動画のポスター。
    pub media: Option<Media>,
    /// 代わりの文（`p:cNvPr/@descr`）。
    pub descr: String,
    /// 効果（透明度・白黒など）を掛けた、描くときだけの中身。保存には使わない。
    pub shown: Option<Arc<[u8]>>,
    /// 枠の線（`p:spPr/a:ln`、無ければ様式）。
    pub line: Option<Line>,
}

/// 動画・音声の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MediaKind {
    Video,
    Audio,
}

/// 図形に付く動画・音声の参照。再生設定（trim・fade・音量）は元の XML のまま保持し、ここには持たない。
#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    pub kind: MediaKind,
    /// 埋め込みの部品名（`/ppt/media/…`）。外部を指す・解決できないときは `None`。
    pub part: Option<String>,
    /// 関係が `TargetMode="External"`。再生しない（AC-045）。
    pub external: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub column_widths: Vec<Emu>,
    /// 各列の元の `a:gridCol` の番号。足した列は `None`。
    pub column_sources: Vec<Option<u32>>,
    pub rows: Vec<TableRow>,
    /// `a:tblPr/@firstRow`（1行目を見出しにする）。
    pub first_row: bool,
    /// `a:tblPr/@bandRow`（1行おきに塗る）。
    pub band_row: bool,
    /// 表の様式（`a:tableStyleId`）の色。描くときだけ使い、セルには書き込まない。
    pub style: Option<TableStyle>,
}

/// PowerPoint の「中間スタイル 2」系の表の色。1行目・1列目などの指定が無いセルに使う。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableStyle {
    pub accent: Color,
    /// しま模様の濃い方。
    pub band: Color,
    /// 表全体の薄い塗り。
    pub base: Color,
    pub first_col: bool,
    pub last_row: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableRow {
    pub height: Emu,
    pub cells: Vec<TableCell>,
    /// 元の何番目の `a:tr` か。足した行は `None`。
    pub source: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableCell {
    pub text: TextBody,
    pub fill: Option<Fill>,
    /// 罫線（左・上・右・下）。`None` は線なし。
    pub borders: [Option<Line>; 4],
    pub grid_span: u32,
    pub row_span: u32,
    /// 結合されて隠れているセル（`hMerge` / `vMerge`）。
    pub merged: bool,
    /// 元の行（`TableRow::source`）の何番目の `a:tc` か。足したセルは `None`。
    pub source: Option<u32>,
}

/// グラフの部品への参照と、読み取った中身。ppew-ooxml::chart が読み、ppew-core::chart が描く。
#[derive(Clone, Debug, PartialEq)]
pub struct ChartRef {
    pub part: String,
    /// 読めなかった・未対応の種類のときは `None`（枠と「未対応のグラフ」を表示）。
    pub chart: Option<Chart>,
}

/// グラフの中身（描画と数値の編集に要る分）。値は `c:numCache` の値。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chart {
    pub kind: ChartKind,
    pub title: Option<String>,
    /// 分類（棒・折れ線・円の項目名）。散布図では空。
    pub categories: Vec<String>,
    pub series: Vec<ChartSeries>,
    pub show_legend: bool,
    /// 値の軸の目盛線（`c:majorGridlines`）が無い。`false`（既定）は線を引く。
    pub hide_gridlines: bool,
    /// データラベル（`c:dLbls`）。無ければ出さない。
    pub data_labels: Option<DataLabels>,
    /// 凡例を下（か上）に横に並べる（`c:legendPos val="b"`・`t`）。偽は右に縦に並べる（仕様の既定で、
    /// 保存で書くのもこちら）。
    pub legend_bottom: bool,
    /// 文字の大きさ（ポイント）。`None` は Excel の既定の 9。
    pub text_pt: Option<f32>,
}

/// データラベルに出す値の形。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataLabels {
    Value,
    /// 値を百分率で（書式の `0%`・`0.0%`）。中身は小数の桁数。
    ValuePercent(u8),
    /// 円の割合（`c:showPercent`）。
    Share,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum ChartKind {
    /// 棒（`horizontal` は横棒、`stacked` は積み上げ）。
    #[default]
    Bar,
    BarHorizontal,
    BarStacked,
    Line,
    Pie,
    Scatter,
    /// 面（`c:areaChart`・`c:area3DChart`）。読み込みだけで、新しく作って保存はできない（D-051）。
    Area,
    /// 読めたが描けない種類（要素名をそのまま）。
    Unsupported(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartSeries {
    pub name: String,
    /// 値（空のセルは `None`）。
    pub values: Vec<Option<f64>>,
    /// 散布図の x の値。
    pub x_values: Vec<Option<f64>>,
    /// 系列の色（指定が無ければ描画側がテーマの順番の色を使う）。
    pub color: Option<Color>,
}

/// 縦方向の配置（`anchor`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VerticalAnchor {
    #[default]
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AutoFit {
    #[default]
    None,
    /// 文字を縮めて収める（`normAutofit`）。縮小率と行間の減少率（0〜1）。
    Shrink {
        font_scale: f32,
        line_spacing_reduction: f32,
    },
    /// 図形を文字に合わせる（`spAutoFit`）。描画では大きさを変えない。
    ResizeShape,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextBody {
    /// 内側の余白（左・上・右・下）。
    pub insets: [Emu; 4],
    pub anchor: VerticalAnchor,
    pub wrap: bool,
    pub autofit: AutoFit,
    pub paragraphs: Vec<Paragraph>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Bullet {
    Char(String),
    /// 番号（`autoNum` の種類と開始番号）。
    AutoNumber {
        scheme: String,
        start_at: u32,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paragraph {
    pub align: Align,
    pub level: u8,
    pub indent: Emu,
    pub margin_left: Emu,
    /// 行間（1.0 = 100%）。`line_spacing_points` があればそちらを使う。
    pub line_spacing: f32,
    /// 固定値の行間（`a:spcPts`）。
    pub line_spacing_points: Option<Emu>,
    pub space_before: Emu,
    pub space_after: Emu,
    pub bullet: Option<Bullet>,
    pub runs: Vec<Run>,
    /// 段落の末尾の書式（空の段落の高さに使う）。
    pub end_props: RunProps,
}

/// 文字の連なり。段落内の改行（`a:br`）は `text` の `"\n"` で表す（D-010）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub text: String,
    pub props: RunProps,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunProps {
    /// フォント名（元の名前のまま。代わりのフォントは layout が決める）。
    pub latin_font: String,
    pub east_asian_font: String,
    /// 大きさ（1/100 ポイント、OOXML の `sz` そのまま）。
    pub size: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// 取り消し線（`a:rPr/@strike`。二重線も1本で描く）。
    pub strike: bool,
    /// 上付き（正）・下付き（負）。OOXML の `baseline` そのまま（1/1000 パーセント。30000 = 30%）。
    pub baseline: i32,
    pub color: Color,
    /// 文字のハイパーリンク（`a:rPr/a:hlinkClick` の外部の関係先の URL そのまま。AC-027）。
    pub hyperlink: Option<String>,
    /// スライド番号の欄（`a:fld type="slidenum"`）なら、ファイルに入っていた表示の文字。文字がこのままの間は、
    /// 表示と印刷でいまの番号にする（[`Presentation::shown_slide`]）。保存では書き換えない。
    pub slide_number: Option<String>,
}

impl Default for RunProps {
    fn default() -> Self {
        Self {
            latin_font: String::new(),
            east_asian_font: String::new(),
            size: 1800,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            baseline: 0,
            color: Color::BLACK,
            hyperlink: None,
            slide_number: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emu_to_points() {
        assert_eq!(Emu(12_700).to_points(), 1.0);
        assert_eq!(Emu(Emu::PER_INCH).to_points(), 72.0);
    }
}
