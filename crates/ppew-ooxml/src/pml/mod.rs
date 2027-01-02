//! .pptx（PresentationML）から資料モデルを作る（M1-T02）。
//!
//! 部品は `ppew_core::package::Package`（上限つきで検査済み）から読む。外部の関係
//! （`TargetMode="External"`）は辿らない（AC-027）。継承（テーマ → マスター → レイアウト → スライド）は
//! ここで解決し、資料モデルには解決済みの値を入れる。

mod color;
mod text;
pub(crate) mod timing;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use ppew_core::image::{BlipEffect, apply_effects};
use ppew_core::model::{
    ArrowEnd, ArrowKind, Chart, ChartRef, Color, Comment, CommentAuthor, CommentReply, Emu, Fill,
    Geometry, Image, LayoutInfo, LayoutPlaceholder, Line, LoadWarning, LoadWarningKind, Media,
    MediaKind, Paragraph, PathCommand, Picture, Presentation, Rect, Run, RunProps, Shadow, Shape,
    ShapeKind, Slide, SourceRef, Table, TableCell, TableRow, TableStyle, TextBody, Transform,
    VerticalAnchor,
};
use ppew_core::package::{Package, resolve_target};

use crate::LoadError;
use crate::xml::{self, Budget, Element};
use color::{ColorCtx, Theme};
use text::{TextLayers, font_ref_props, text_body};

const REL_OFFICE_DOCUMENT: &str = "/officeDocument";
const REL_SLIDE_LAYOUT: &str = "/slideLayout";
const REL_SLIDE_MASTER: &str = "/slideMaster";
const REL_THEME: &str = "/theme";
const REL_HYPERLINK: &str = "/hyperlink";
const REL_NOTES_SLIDE: &str = "/notesSlide";
const REL_NOTES_MASTER: &str = "/notesMaster";
/// 新しい形式のコメント（スライド → コメント部品、資料 → 作者部品）。従来の `/2006/.../comments` と
/// 区別するため全体で比べる。
const REL_MODERN_COMMENTS: &str =
    "http://schemas.microsoft.com/office/2018/10/relationships/comments";
/// 従来の形式（D-024。表示のみ）。
/// コメントの付け先の図形（`ac:spMk`）。`xml` の接頭の表に無い名前空間は `{URI}名前` になる。
const SP_MK: &str = "{http://schemas.microsoft.com/office/drawing/2013/main/command}spMk";
const REL_LEGACY_COMMENTS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments";
const REL_LEGACY_AUTHORS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/commentAuthors";
/// 従来の作者の識別子（数字）が新しい形式の識別子（GUID）とぶつからないよう、表の鍵に付ける印。
const LEGACY_KEY: &str = "legacy:";
const REL_MODERN_AUTHORS: &str =
    "http://schemas.microsoft.com/office/2018/10/relationships/authors";
/// SmartArt の描画済みの図形（`dsp:`）の名前空間。
const NS_DSP: &str = "{http://schemas.microsoft.com/office/drawing/2008/diagram}";
const DGM_REL_IDS: &str = "{http://schemas.openxmlformats.org/drawingml/2006/diagram}relIds";

/// 検査済みのパッケージから資料モデルを作る。
pub fn load_presentation(pkg: &Package) -> Result<Presentation, LoadError> {
    load_presentation_in(pkg, &Budget::default(), crate::chart::MAX_CHART_POINTS)
}

/// [`load_presentation`] の本体。読み込みの間に同時に生きている木（とグラフの写し）の見積もりの合計を
/// `budget` 1つで数える（D-094。部品ごとの上限だけでは、マスター・レイアウトのキャッシュで何本も立つため）。
fn load_presentation_in(
    pkg: &Package,
    budget: &Budget,
    chart_points: usize,
) -> Result<Presentation, LoadError> {
    load_presentation_with(pkg, budget, chart_points, MAX_SHAPES)
}

fn load_presentation_with(
    pkg: &Package,
    budget: &Budget,
    chart_points: usize,
    max_shapes: usize,
) -> Result<Presentation, LoadError> {
    let root_rels = Rels::read_in(pkg, "/", budget)?;
    let main = root_rels
        .by_type(REL_OFFICE_DOCUMENT)
        .ok_or(LoadError::Missing("officeDocument"))?
        .to_owned();
    let pres = budget.read(pkg, &main)?;
    let pres_rels = Rels::read_in(pkg, &main, budget)?;
    budget.take(pres_rels.cost())?; // 読み込みの終わりまで持つ
    let mut warnings = Vec::new();
    let mut authors = HashMap::new();
    for read in [comment_authors, legacy_comment_authors] {
        match read(pkg, &pres_rels, budget) {
            Ok(m) => authors.extend(m),
            Err(_) => warnings.push(LoadWarning {
                kind: LoadWarningKind::BrokenComments,
                slide: None,
            }),
        }
    }
    let loader = Loader {
        pkg,
        default_text_style: pres.child("p:defaultTextStyle"),
        layouts: RefCell::default(),
        masters: RefCell::default(),
        images: RefCell::default(),
        fonts: RefCell::default(),
        warnings: RefCell::new(warnings),
        authors,
        budget,
        charts: RefCell::default(),
        diagram_ext: RefCell::default(),
        diagrams: RefCell::default(),
        effects: RefCell::default(),
        chart_points: Cell::new(chart_points),
        reading_slide: Cell::new(None),
        shapes_left: Cell::new(max_shapes),
    };
    let size = pres.child("p:sldSz");
    let dim = |n: &str, d: i64| Emu(size.and_then(|s| s.attr_i64(n)).unwrap_or(d));
    // レイアウトの一覧: マスターの順、各マスターの `sldLayoutIdLst` の順。
    // 使われていない壊れたマスター・レイアウトは一覧から外すだけにする（資料は開く）
    let mut layout_parts: Vec<String> = Vec::new();
    for mid in pres
        .child("p:sldMasterIdLst")
        .into_iter()
        .flat_map(|l| l.children_named("p:sldMasterId"))
    {
        let Some(master) = mid
            .attr("r:id")
            .and_then(|r| pres_rels.target(r))
            .and_then(|m| loader.master(m).ok())
        else {
            continue;
        };
        for lid in master
            .root
            .child("p:sldLayoutIdLst")
            .into_iter()
            .flat_map(|l| l.children_named("p:sldLayoutId"))
        {
            if let Some(part) = lid.attr("r:id").and_then(|r| master.rels.target(r))
                && !layout_parts.iter().any(|p| p == part)
                && loader.layout(part).is_ok()
            {
                layout_parts.push(part.to_owned());
            }
        }
    }
    let mut slides = Vec::new();
    let mut seen_slides = std::collections::HashSet::new();
    for id in pres
        .child("p:sldIdLst")
        .into_iter()
        .flat_map(|l| l.children_named("p:sldId"))
    {
        let Some(part) = id.attr("r:id").and_then(|r| pres_rels.target(r)) else {
            continue; // 外部・不正な関係先のスライドは読まない
        };
        // 同じ部品を指す項目の2回目以降は読まない（保存は元の sldIdLst の項目を残す）
        if !seen_slides.insert(part) {
            loader.warnings.borrow_mut().push(LoadWarning {
                kind: LoadWarningKind::DuplicateSlide,
                slide: None,
            });
            continue;
        }
        slides.push(loader.slide(part, slides.len(), &mut layout_parts)?);
    }
    loader.reading_slide.set(None);
    let layouts = layout_parts
        .iter()
        .map(|part| loader.layout(part).map(|l| loader.layout_info(&l)))
        .collect::<Result<_, _>>()?;
    let slide_size = (dim("cx", 12_192_000), dim("cy", 6_858_000));
    // ノートマスター・テーマが壊れている・上限を超えるときは既定の本文で開き、知らせる
    // （各スライドのノートは同じノートマスターを黙ってスライドのマスターで代える。警告はここの1件）
    let notes_default = notes_default(pkg, &pres_rels, slide_size, budget).unwrap_or_else(|_| {
        loader.warnings.borrow_mut().push(LoadWarning {
            kind: LoadWarningKind::BrokenNotes,
            slide: None,
        });
        None
    });
    Ok(Presentation {
        slide_size,
        prev_sizes: Vec::new(),
        slides,
        first_slide_number: pres.attr_i64("firstSlideNum").unwrap_or(1),
        fonts_used: loader.fonts.into_inner(),
        layouts,
        notes_default: notes_default.unwrap_or_else(ppew_core::model::default_notes_body),
        warnings: loader.warnings.into_inner(),
    })
}

/// 新しいノートの本文の既定（D-022）。資料のノートマスター、無ければ保存で作る最小のノートマスター
/// （テーマは最初のスライドマスターのもの。`save_pml::notes` の `notes_inherited` と同じ選び方）から解決する。
/// 部品が無ければ `Ok(None)`、壊れている・上限を超えるなら `Err`（呼び手が警告を積む）。
fn notes_default(
    pkg: &Package,
    pres_rels: &Rels,
    slide_size: (Emu, Emu),
    budget: &Budget,
) -> Result<Option<TextBody>, LoadError> {
    let (root, theme_of) = match pres_rels.by_type(REL_NOTES_MASTER) {
        Some(m) => (budget.read(pkg, m)?, m),
        None => {
            let Some(sm) = pres_rels.by_type(REL_SLIDE_MASTER) else {
                return Ok(None);
            };
            (
                budget.parse(&crate::save_pml::minimal_notes_master(slide_size))?,
                sm,
            )
        }
    };
    let rels = Rels::read_in(pkg, theme_of, budget)?;
    match rels.by_type(REL_THEME) {
        Some(theme) => {
            let (root, _charge) = root.split();
            notes_inherited(pkg, budget, root, theme)
        }
        None => Ok(None),
    }
}

/// 新しい形式のコメントの作者の表（資料の関係の `authors` の `p188:authorLst`）。部品が無ければ空。
fn comment_authors(
    pkg: &Package,
    pres_rels: &Rels,
    budget: &Budget,
) -> Result<HashMap<String, String>, LoadError> {
    let Some(part) = pres_rels.by_type(REL_MODERN_AUTHORS) else {
        return Ok(HashMap::new());
    };
    let root = budget.read(pkg, part)?;
    if root.name != "p188:authorLst" {
        return Err(LoadError::Missing("p188:authorLst"));
    }
    Ok(root
        .children_named("p188:author")
        .filter_map(|a| Some((a.attr("id")?.to_owned(), a.attr("name")?.to_owned())))
        .collect())
}

/// 従来の形式の作者の表（`p:cmAuthorLst`）。鍵は `LEGACY_KEY` ＋ id。
fn legacy_comment_authors(
    pkg: &Package,
    pres_rels: &Rels,
    budget: &Budget,
) -> Result<HashMap<String, String>, LoadError> {
    let Some(part) = pres_rels.by_type(REL_LEGACY_AUTHORS) else {
        return Ok(HashMap::new());
    };
    let root = budget.read(pkg, part)?;
    if root.name != "p:cmAuthorLst" {
        return Err(LoadError::Missing("p:cmAuthorLst"));
    }
    Ok(root
        .children_named("p:cmAuthor")
        .filter_map(|a| {
            Some((
                format!("{LEGACY_KEY}{}", a.attr("id")?),
                a.attr("name")?.to_owned(),
            ))
        })
        .collect())
}

/// 部品の関係（`_rels/*.rels`）。内部の関係だけを、解決した部品名で持つ。
#[derive(Default)]
pub(crate) struct Rels {
    /// Id → (Type, 解決した部品名)。
    map: HashMap<String, (String, String)>,
    order: Vec<String>,
    /// 外部のハイパーリンク（Id → Target そのまま）。辿らず、クリックして確認したときだけ開く（AC-027）。
    hyperlinks: HashMap<String, String>,
    /// 辿らなかった関係（外部・パッケージの外を指す）の Type。読めなかった部品の警告に使う（D-022）。
    rejected: Vec<String>,
    /// `TargetMode="External"` の関係 Id（動画・音声の外部判定に使う）。
    externals: std::collections::HashSet<String>,
}

impl Rels {
    pub(crate) fn read(pkg: &Package, part: &str) -> Result<Self, LoadError> {
        Self::read_in(pkg, part, &Budget::default())
    }

    /// [`Rels::read`] の木を `budget` から引いて読む（木は読み終えたら捨てて戻す）。
    pub(crate) fn read_in(pkg: &Package, part: &str, budget: &Budget) -> Result<Self, LoadError> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let name = format!("{dir}/_rels/{file}.rels");
        if !pkg.contains(&name) {
            return Ok(Self::default());
        }
        let root = budget.read(pkg, &name)?;
        let mut rels = Self::default();
        for r in root.children_named("rel:Relationship") {
            if r.attr("TargetMode") == Some("External") {
                if let Some(id) = r.attr("Id") {
                    rels.externals.insert(id.to_owned());
                }
                // 外部の関係は辿らない（AC-027）。ハイパーリンクの URL だけ覚えておく
                if let (Some(id), Some(ty), Some(target)) =
                    (r.attr("Id"), r.attr("Type"), r.attr("Target"))
                    && ty.ends_with(REL_HYPERLINK)
                {
                    rels.hyperlinks.insert(id.to_owned(), target.to_owned());
                } else if let Some(ty) = r.attr("Type") {
                    rels.rejected.push(ty.to_owned());
                }
                continue;
            }
            let (Some(id), Some(ty), Some(target)) =
                (r.attr("Id"), r.attr("Type"), r.attr("Target"))
            else {
                continue;
            };
            // パッケージの外を指す関係先は辿らない（AC-025）
            let Ok(target) = resolve_target(part, target) else {
                rels.rejected.push(ty.to_owned());
                continue;
            };
            rels.order.push(id.to_owned());
            rels.map.insert(id.to_owned(), (ty.to_owned(), target));
        }
        Ok(rels)
    }

    /// 表の大きさの見積もり（バイト）。終わりまで持つ表を予算から引くのに使う。
    pub(crate) fn cost(&self) -> usize {
        const ENTRY: usize = 3 * std::mem::size_of::<String>() + 48; // 鍵・型・先の3つ＋表の管理
        let strings = |it: &mut dyn Iterator<Item = usize>| it.sum::<usize>();
        self.map
            .iter()
            .map(|(k, (t, v))| ENTRY + k.len() + t.len() + v.len())
            .sum::<usize>()
            + strings(
                &mut self
                    .order
                    .iter()
                    .map(|s| s.len() + std::mem::size_of::<String>()),
            )
            + strings(
                &mut self
                    .hyperlinks
                    .iter()
                    .map(|(k, v)| ENTRY + k.len() + v.len()),
            )
            + strings(
                &mut self
                    .rejected
                    .iter()
                    .map(|s| s.len() + std::mem::size_of::<String>()),
            )
            + strings(&mut self.externals.iter().map(|s| s.len() + 48))
    }

    pub(crate) fn target(&self, id: &str) -> Option<&str> {
        self.map.get(id).map(|(_, t)| t.as_str())
    }

    /// 動画・音声の参照（`a:videoFile`・`a:audioFile`・`a:quickTimeFile`・`p14:media`）。
    /// 要素名だけで見つけ、外部かどうかは関係の `TargetMode` だけで決める（D-034）。
    /// 関係が無い・解決できないときは `part: None, external: false`。
    pub(crate) fn media(&self, pic: &Element) -> Option<Media> {
        const P14: &str = "{http://schemas.microsoft.com/office/powerpoint/2010/main}media";
        let nv_pr = pic.path(&["p:nvPicPr", "p:nvPr"])?;
        let mut kind = None;
        let mut ids: Vec<&str> = Vec::new();
        for c in &nv_pr.children {
            match c.name.as_str() {
                "a:videoFile" | "a:quickTimeFile" => kind = kind.or(Some(MediaKind::Video)),
                "a:audioFile" => kind = kind.or(Some(MediaKind::Audio)),
                _ => continue,
            }
            ids.extend(c.attr("r:link"));
        }
        for m in nv_pr
            .children_named("p:extLst")
            .flat_map(|l| l.children_named("p:ext"))
            .flat_map(|e| e.children_named(P14))
        {
            kind = kind.or(Some(MediaKind::Video));
            // r:link があれば r:embed より優先（MS-PPTX）
            ids.splice(0..0, m.attr("r:link").into_iter().chain(m.attr("r:embed")));
        }
        let kind = kind?;
        let external = ids.iter().any(|id| self.externals.contains(*id));
        let part = if external {
            None
        } else {
            ids.iter().find_map(|id| self.target(id)).map(str::to_owned)
        };
        Some(Media {
            kind,
            part,
            external,
        })
    }

    /// `a:hlinkClick` の行き先。外部は URL。発表の中の移動は `ppaction://hlinkshowjump?jump=…` のままか、
    /// `ppaction://hlinksldjump?part=<スライドの部品名>`。
    pub(crate) fn hyperlink(&self, link: &Element) -> Option<String> {
        match link.attr("action") {
            Some(a) if a.starts_with("ppaction://hlinkshowjump?") => Some(a.to_owned()),
            Some(a @ "ppaction://hlinksldjump") => {
                Some(format!("{a}?part={}", self.target(link.attr("r:id")?)?))
            }
            _ => self.hyperlinks.get(link.attr("r:id")?).cloned(),
        }
    }

    /// 種類が `suffix` で終わる関係先をすべて（関係の順）。
    pub(crate) fn all_by_type<'s>(&'s self, suffix: &'s str) -> impl Iterator<Item = &'s str> {
        self.order.iter().filter_map(move |id| {
            let (ty, t) = self.map.get(id)?;
            ty.ends_with(suffix).then_some(t.as_str())
        })
    }

    pub(crate) fn by_type(&self, suffix: &str) -> Option<&str> {
        self.order.iter().find_map(|id| {
            let (ty, t) = self.map.get(id)?;
            ty.ends_with(suffix).then_some(t.as_str())
        })
    }
}

struct Master {
    part: String,
    root: Element,
    rels: Rels,
    theme: Theme,
}

struct Layout {
    part: String,
    root: Element,
    rels: Rels,
    master: Rc<Master>,
}

/// 読んだ SmartArt の描画と、読む間に積まれた警告の種類（キャッシュから写す枠でも積み直す）。
type DiagramEntry = (
    Result<Option<(Vec<Shape>, usize)>, ()>,
    Vec<LoadWarningKind>,
);
type EffectCache = HashMap<(String, Vec<BlipEffect>), Option<Arc<[u8]>>>;
type DiagramCache = RefCell<HashMap<(String, String), DiagramEntry>>;

struct Loader<'a> {
    pkg: &'a Package,
    default_text_style: Option<&'a Element>,
    layouts: RefCell<HashMap<String, Rc<Layout>>>,
    masters: RefCell<HashMap<String, Rc<Master>>>,
    images: RefCell<HashMap<String, Arc<[u8]>>>,
    fonts: RefCell<Vec<String>>,
    warnings: RefCell<Vec<LoadWarning>>,
    /// 新しい形式のコメントの作者（`author/@id` → `name`）。
    authors: HashMap<String, String>,
    /// 同時に生きている木の見積もりの合計（D-094）。マスター・レイアウトの木は終わりまで引いたまま。
    budget: &'a Budget,
    /// 読んだグラフ（部品名 → 読めなかったら `None`）。同じ部品を枠ごとに読み直さない。
    charts: RefCell<HashMap<String, Option<Chart>>>,
    /// SmartArt のデータ部品 → 描画の関係の Id（`dsp:dataModelExt/@relId`。無ければ `None`、読めなければ `Err`）。
    diagram_ext: RefCell<HashMap<String, Result<Option<String>, ()>>>,
    /// 読んだ SmartArt の描画（(描画の部品名, マスターの部品名) → 図形と1つの写しの見積もり。`spTree` が
    /// 無ければ `None`、読めない・予算を超えるなら `Err`）。同じ部品を枠ごとに読み直さない。
    diagrams: DiagramCache,
    /// 効果を掛けた画像（(部品名, 効果) → 中身）。同じものを何度も作り直さない。
    effects: RefCell<EffectCache>,
    /// パッケージ全体のグラフの値の枠の残り（`chart::MAX_CHART_POINTS`）。読むときに引く。
    chart_points: Cell<usize>,
    /// いま読んでいるスライド（0 始まり）。図形の奥で積む警告の `slide` に使う。
    reading_slide: Cell<Option<usize>>,
    /// パッケージ全体で資料モデルに入れられる図形（グループの子も数える）の残り。マスター・レイアウトの飾りは
    /// スライドごとに作り直すので、スライド数×飾りの数で膨らむのを止める（`MAX_SHAPES`）。
    shapes_left: Cell<usize>,
}

/// 資料モデル全体の図形の上限（.ppt の `MAX_SHAPES` と同じ値）。
const MAX_SHAPES: usize = 200_000;

fn count_shapes(shapes: &[Shape]) -> usize {
    shapes
        .iter()
        .map(|s| match &s.kind {
            ShapeKind::Group { children, .. } | ShapeKind::Diagram { children } => {
                1usize.saturating_add(count_shapes(children))
            }
            _ => 1,
        })
        .fold(0, usize::saturating_add)
}

/// 図形の木が資料モデルに残るメモリの見積もり（バイト。SmartArt の枠ごとの写しを予算から引く）。
/// 画像の中身は `Arc` で共有なので数えない。
fn shapes_cost(shapes: &[Shape]) -> usize {
    use std::mem::size_of;
    let text = |t: &TextBody| {
        size_of::<TextBody>()
            + t.paragraphs
                .iter()
                .map(|p| {
                    size_of::<Paragraph>()
                        + p.runs
                            .iter()
                            .map(|r| {
                                size_of::<Run>()
                                    + r.text.len()
                                    + r.props.latin_font.len()
                                    + r.props.east_asian_font.len()
                            })
                            .sum::<usize>()
                })
                .sum::<usize>()
    };
    shapes
        .iter()
        .map(|s| {
            let own = size_of::<Shape>()
                + s.name.len()
                + s.source.part.len()
                + s.source.path.len() * size_of::<u32>()
                + s.hyperlink.as_ref().map_or(0, String::len);
            own + match &s.kind {
                ShapeKind::Geometry(g) => {
                    g.preset.as_ref().map_or(0, String::len)
                        + g.adjust.iter().map(|(n, _)| n.len() + 16).sum::<usize>()
                        + g.custom_path.len() * size_of::<PathCommand>()
                        + g.text.as_ref().map_or(0, text)
                }
                ShapeKind::Picture(p) => p.image.part.len(),
                ShapeKind::Table(t) => t
                    .rows
                    .iter()
                    .map(|r| {
                        size_of::<TableRow>()
                            + r.cells
                                .iter()
                                .map(|c| size_of::<TableCell>() + text(&c.text))
                                .sum::<usize>()
                    })
                    .sum::<usize>(),
                ShapeKind::Group { children, .. } | ShapeKind::Diagram { children } => {
                    shapes_cost(children)
                }
                ShapeKind::Chart(c) => {
                    c.part.len() + c.chart.as_ref().map_or(0, crate::chart::chart_cost)
                }
                ShapeKind::Unsupported { fallback } => {
                    fallback.as_ref().map_or(0, |i| i.part.len())
                }
            }
        })
        .fold(0, usize::saturating_add)
}

/// 図形を読むときの部品ごとの文脈。
struct PartCtx<'a> {
    part: &'a str,
    rels: &'a Rels,
    /// スライドの図形のときだけ。プレースホルダの継承元。
    layout: Option<&'a Layout>,
    master: &'a Master,
    /// SmartArt の描画の中か。中では SmartArt を辿らない（自分を指す描画で再帰が止まらないため）。
    in_diagram: bool,
}

/// プレースホルダの種類（`p:ph`）。
struct Placeholder {
    kind: String,
    idx: Option<i64>,
}

impl Placeholder {
    fn into_model(self) -> ppew_core::model::Placeholder {
        ppew_core::model::Placeholder {
            kind: self.kind,
            idx: self.idx.and_then(|v| u32::try_from(v).ok()),
        }
    }

    /// マスターで探すときの種類と、使う `txStyles`。
    fn master_kind(&self) -> &str {
        match self.kind.as_str() {
            "title" | "ctrTitle" => "title",
            "dt" | "ftr" | "sldNum" | "hdr" => &self.kind,
            _ => "body",
        }
    }
}

impl<'a> Loader<'a> {
    /// いま読んでいるスライドの警告を積む。同じスライドの同じ種類は1件にする
    /// （マスター・レイアウトの飾りはスライドごとに読み直すため）。
    fn warn(&self, kind: LoadWarningKind) {
        let w = LoadWarning {
            kind,
            slide: self.reading_slide.get(),
        };
        let mut warnings = self.warnings.borrow_mut();
        if !warnings.contains(&w) {
            warnings.push(w);
        }
    }

    /// 図形を残りの枠から引く。入りきらない分は後ろから切り捨てて警告する。
    fn admit(&self, shapes: &mut Vec<Shape>) {
        let mut left = self.shapes_left.get();
        let mut keep = 0;
        for s in shapes.iter() {
            let n = count_shapes(std::slice::from_ref(s));
            if n > left {
                break;
            }
            left -= n;
            keep += 1;
        }
        if keep < shapes.len() {
            shapes.truncate(keep);
            left = 0;
            self.warn(LoadWarningKind::TooManyShapes);
        }
        self.shapes_left.set(left);
    }

    /// スライドを読む。使うレイアウトが `layout_parts` に無ければ足す。
    fn slide(
        &self,
        part: &str,
        index: usize,
        layout_parts: &mut Vec<String>,
    ) -> Result<Slide, LoadError> {
        self.reading_slide.set(Some(index));
        let root = self.budget.read(self.pkg, part)?;
        let rels = Rels::read_in(self.pkg, part, self.budget)?;
        let layout = rels
            .by_type(REL_SLIDE_LAYOUT)
            .ok_or(LoadError::Missing("slideLayout"))?;
        let layout = self.layout(layout)?;
        text::VERTICAL.set(false);
        let layout_index = match layout_parts.iter().position(|p| *p == layout.part) {
            Some(i) => i,
            None => {
                layout_parts.push(layout.part.clone());
                layout_parts.len() - 1
            }
        };
        let master = &layout.master;
        // マスター・レイアウトのプレースホルダ以外の図形（飾り）を後ろに敷く
        let exhausted = self.shapes_left.get() == 0;
        let mut shapes = if exhausted {
            self.warn(LoadWarningKind::TooManyShapes);
            Vec::new()
        } else if show_master_shapes(&root) {
            // 飾りの警告はスライドごとに重ねず、まとめて slide=None に積む（D-098）
            self.reading_slide.set(None);
            let d = self.decor(&layout);
            self.reading_slide.set(Some(index));
            d
        } else {
            Vec::new()
        };
        let ctx = PartCtx {
            part,
            rels: &rels,
            layout: Some(&layout),
            master,
            in_diagram: false,
        };
        let (animation, animation_over) = timing::animation_limited(&root, timing::MAX_EFFECTS);
        if animation_over {
            self.warnings.borrow_mut().push(LoadWarning {
                kind: LoadWarningKind::AnimationTruncated,
                slide: Some(index),
            });
        }
        if !exhausted {
            shapes.extend(self.tree(&ctx, &root, false));
        }
        if text::VERTICAL.get() {
            self.warn(LoadWarningKind::VerticalText);
        }
        self.admit(&mut shapes);
        let own_bg = root.path(&["p:cSld", "p:bg"]).and_then(|bg| {
            self.background(
                bg,
                &PartCtx {
                    part,
                    rels: &rels,
                    layout: None,
                    master,
                    in_diagram: false,
                },
            )
        });
        // 「背景なし」を明示したスライドは、レイアウトの背景に戻さない
        let no_fill = root
            .path(&["p:cSld", "p:bg", "p:bgPr", "a:noFill"])
            .is_some();
        let background = match own_bg {
            Some(bg) => Some(bg),
            None if no_fill => None,
            None => self.layout_background(&layout),
        };
        Ok(Slide {
            background,
            shapes,
            hidden: root
                .attr("show")
                .is_some_and(|v| matches!(v, "0" | "false")),
            source: SourceRef {
                part: part.to_owned(),
                path: Vec::new(),
            },
            transition: timing::transition(&root),
            animation,
            layout: Some(layout_index),
            notes: self.notes(&rels, master).unwrap_or_else(|kind| {
                self.warnings.borrow_mut().push(LoadWarning {
                    kind,
                    slide: Some(index),
                });
                None
            }),
            comments: self.comments(&rels, master).unwrap_or_else(|_| {
                self.warnings.borrow_mut().push(LoadWarning {
                    kind: LoadWarningKind::BrokenComments,
                    slide: Some(index),
                });
                Vec::new()
            }),
        })
    }

    /// 新しい形式のコメント（スライドの関係から辿る `p188:cmLst`。M8-T02a、AC-041、D-024）。
    /// 外部・パッケージの外を指す関係は `Rels` が外してあるので辿らない（AC-025・AC-027）。
    /// 部品が壊れている・上限を超えるときは `Err`（呼び手がコメントを空にして警告を積む）。
    fn comments(&self, slide_rels: &Rels, master: &Master) -> Result<Vec<Comment>, LoadError> {
        let mut out = Vec::new();
        for part in slide_rels.all_by_type(REL_MODERN_COMMENTS) {
            let root = self.budget.read(self.pkg, part)?;
            if root.name != "p188:cmLst" {
                return Err(LoadError::Missing("p188:cmLst"));
            }
            let rels = Rels::read_in(self.pkg, part, self.budget)?;
            let cc = ColorCtx {
                theme: &master.theme,
                clr_map: master.root.child("p:clrMap"),
            };
            let mut fonts = self.fonts.borrow_mut();
            let mut body = |el: &Element| match el.child("p188:txBody") {
                Some(tx) => {
                    let layers = TextLayers {
                        rels: &rels,
                        own: tx.child("a:lstStyle"),
                        font_ref: None,
                        inherited: Vec::new(),
                    };
                    let body_prs: Vec<&Element> = tx.child("a:bodyPr").into_iter().collect();
                    text_body(tx, &body_prs, &layers, &cc, &mut fonts)
                }
                None => TextBody::default(),
            };
            let source = |path: Vec<u32>| SourceRef {
                part: part.to_owned(),
                path,
            };
            for (i, cm) in root.children.iter().enumerate() {
                if cm.name != "p188:cm" {
                    continue;
                }
                let Ok(i) = u32::try_from(i) else { break };
                let mut replies = Vec::new();
                if let Some((li, list)) = cm
                    .children
                    .iter()
                    .enumerate()
                    .find(|(_, c)| c.name == "p188:replyLst")
                {
                    for (ri, r) in list.children.iter().enumerate() {
                        if r.name != "p188:reply" {
                            continue;
                        }
                        let (Ok(li), Ok(ri)) = (u32::try_from(li), u32::try_from(ri)) else {
                            break;
                        };
                        replies.push(CommentReply {
                            author: self.comment_author(r),
                            created: r.attr("created").unwrap_or_default().to_owned(),
                            body: body(r),
                            source: source(vec![i, li, ri]),
                        });
                    }
                }
                out.push(Comment {
                    author: self.comment_author(cm),
                    created: cm.attr("created").unwrap_or_default().to_owned(),
                    body: body(cm),
                    // shortcut: pos の単位は未確定（D-025、PowerPoint の見本で確かめる）
                    position: cm
                        .child("p188:pos")
                        .and_then(|p| Some((Emu(p.attr_i64("x")?), Emu(p.attr_i64("y")?)))),
                    // 付け先（deMkLst・txMkLst など）の直下の図形の印
                    anchor_shape: cm
                        .children
                        .iter()
                        .find_map(|c| c.child(SP_MK))
                        .and_then(|m| m.attr("id")?.parse().ok()),
                    resolved: matches!(cm.attr("status"), Some("resolved" | "closed")),
                    replies,
                    legacy: false,
                    source: source(vec![i]),
                });
            }
        }
        for part in slide_rels.all_by_type(REL_LEGACY_COMMENTS) {
            let root = self.budget.read(self.pkg, part)?;
            if root.name != "p:cmLst" {
                return Err(LoadError::Missing("p:cmLst"));
            }
            for (i, cm) in root.children.iter().enumerate() {
                if cm.name != "p:cm" {
                    continue;
                }
                let Ok(i) = u32::try_from(i) else { break };
                let id = cm.attr("authorId").unwrap_or_default();
                let paragraph = |line: &str| Paragraph {
                    runs: vec![Run {
                        text: line.to_owned(),
                        props: RunProps::default(),
                    }],
                    ..Paragraph::default()
                };
                out.push(Comment {
                    author: CommentAuthor {
                        name: self
                            .authors
                            .get(&format!("{LEGACY_KEY}{id}"))
                            .cloned()
                            .unwrap_or_default(),
                        id: id.to_owned(),
                    },
                    created: cm.attr("dt").unwrap_or_default().to_owned(),
                    body: TextBody {
                        paragraphs: cm
                            .child("p:text")
                            .map(|t| t.text.lines().map(paragraph).collect())
                            .unwrap_or_default(),
                        ..TextBody::default()
                    },
                    // shortcut: pos の単位は未確認（SL-M8-8）。読んだ値をそのまま持つ
                    position: cm
                        .child("p:pos")
                        .and_then(|p| Some((Emu(p.attr_i64("x")?), Emu(p.attr_i64("y")?)))),
                    anchor_shape: None,
                    resolved: false,
                    replies: Vec::new(),
                    legacy: true,
                    source: SourceRef {
                        part: part.to_owned(),
                        path: vec![i],
                    },
                });
            }
        }
        Ok(out)
    }

    fn comment_author(&self, el: &Element) -> CommentAuthor {
        let id = el.attr("authorId").unwrap_or_default();
        CommentAuthor {
            name: self.authors.get(id).cloned().unwrap_or_default(),
            id: id.to_owned(),
        }
    }

    /// スライドのノート（関係の `notesSlide` の本文のプレースホルダの文字。M7-T02、AC-040）。
    /// 書式はノートマスターの本文のプレースホルダと `p:notesStyle` から継承する。
    /// ノートの部品が無い・本文が無いときは `None`。読めない（壊れている・上限を超える）・外を指すときは
    /// 警告の種類を返す（資料は開く。D-022）。
    fn notes(
        &self,
        slide_rels: &Rels,
        slide_master: &Master,
    ) -> Result<Option<TextBody>, LoadWarningKind> {
        let Some(part) = slide_rels.by_type(REL_NOTES_SLIDE) else {
            if slide_rels
                .rejected
                .iter()
                .any(|t| t.ends_with(REL_NOTES_SLIDE))
            {
                return Err(LoadWarningKind::ExternalNotes);
            }
            return Ok(None);
        };
        let broken = |_| LoadWarningKind::BrokenNotes;
        let root = self.budget.read(self.pkg, part).map_err(broken)?;
        let rels = Rels::read_in(self.pkg, part, self.budget).map_err(broken)?;
        // ノートマスターが無い・読めないときは、色とテーマをスライドのマスターから引く
        let notes_master = rels
            .by_type(REL_NOTES_MASTER)
            .and_then(|m| self.master(m).ok());
        let master = notes_master.as_deref().unwrap_or(slide_master);
        let Some(body) = notes_body(&root) else {
            return Ok(None);
        };
        Ok(notes_text(
            body,
            &rels,
            notes_master.as_deref(),
            master,
            &mut self.fonts.borrow_mut(),
        ))
    }

    /// マスター（レイアウトが隠さなければ）とレイアウトの飾りの図形。`inherited` の印を立てる（D-010）。
    fn decor(&self, layout: &Layout) -> Vec<Shape> {
        let master = &layout.master;
        let mut shapes = Vec::new();
        if show_master_shapes(&layout.root) {
            let ctx = PartCtx {
                part: &master.part,
                rels: &master.rels,
                layout: None,
                master,
                in_diagram: false,
            };
            shapes.extend(self.tree(&ctx, &master.root, true));
        }
        let ctx = PartCtx {
            part: &layout.part,
            rels: &layout.rels,
            layout: None,
            master,
            in_diagram: false,
        };
        shapes.extend(self.tree(&ctx, &layout.root, true));
        for s in &mut shapes {
            s.inherited = true;
        }
        shapes
    }

    /// レイアウト → マスターの順に探した背景。
    fn layout_background(&self, layout: &Layout) -> Option<Fill> {
        let master = &layout.master;
        [
            (&layout.root, layout.part.as_str(), &layout.rels),
            (&master.root, master.part.as_str(), &master.rels),
        ]
        .into_iter()
        .find_map(|(r, p, rl)| {
            let bg = r.path(&["p:cSld", "p:bg"])?;
            self.background(
                bg,
                &PartCtx {
                    part: p,
                    rels: rl,
                    layout: None,
                    master,
                    in_diagram: false,
                },
            )
        })
    }

    /// 「レイアウトから追加」用の情報。プレースホルダはマスターからの継承を解決し、文字を空にする。
    fn layout_info(&self, layout: &Layout) -> LayoutInfo {
        let ctx = PartCtx {
            part: &layout.part,
            rels: &layout.rels,
            // プレースホルダ自身をレイアウトの段として、マスターから位置・書式を継承させる
            layout: Some(layout),
            master: &layout.master,
            in_diagram: false,
        };
        let mut path = Vec::new();
        let tree = child_indexed(&layout.root, "p:cSld", &mut path)
            .and_then(|c| child_indexed(c, "p:spTree", &mut path));
        let placeholders = tree
            .into_iter()
            .flat_map(|t| t.children.iter().enumerate())
            .filter_map(|(i, el)| {
                let ph = placeholder(el)?;
                let mut p = path.clone();
                p.push(u32::try_from(i).ok()?);
                let mut shape = self.shape(&ctx, el, p)?;
                if let ShapeKind::Geometry(g) = &mut shape.kind
                    && let Some(text) = &mut g.text
                {
                    // 入力の案内（「タイトルを入力」など）は消し、最初の段落の書式だけ残す
                    text.paragraphs.truncate(1);
                    for para in &mut text.paragraphs {
                        if let Some(run) = para.runs.first() {
                            para.end_props = run.props.clone();
                            // 欄そのものは写さない（文字は空から）。
                            para.end_props.slide_number = None;
                        }
                        para.runs.clear();
                    }
                }
                Some(LayoutPlaceholder {
                    kind: ph.kind,
                    idx: ph.idx.and_then(|v| u32::try_from(v).ok()),
                    shape,
                })
            })
            .collect();
        LayoutInfo {
            name: layout
                .root
                .child("p:cSld")
                .and_then(|c| c.attr("name"))
                .unwrap_or("")
                .to_owned(),
            part: layout.part.clone(),
            background: self.layout_background(layout),
            decor: {
                let mut d = self.decor(layout);
                self.admit(&mut d);
                d
            },
            placeholders,
        }
    }

    fn layout(&self, part: &str) -> Result<Rc<Layout>, LoadError> {
        if let Some(l) = self.layouts.borrow().get(part) {
            return Ok(l.clone());
        }
        let root = self.budget.read(self.pkg, part)?;
        let rels = Rels::read_in(self.pkg, part, self.budget)?;
        let master = rels
            .by_type(REL_SLIDE_MASTER)
            .ok_or(LoadError::Missing("slideMaster"))?;
        let master = self.master(master)?;
        // 表も終わりまで持つので予算から引く（木の `keep` の前に引き、足りなければ木は戻る）
        self.budget.take(rels.cost())?;
        let layout = Rc::new(Layout {
            part: part.to_owned(),
            root: root.keep(),
            rels,
            master,
        });
        self.layouts
            .borrow_mut()
            .insert(part.to_owned(), layout.clone());
        Ok(layout)
    }

    fn master(&self, part: &str) -> Result<Rc<Master>, LoadError> {
        if let Some(m) = self.masters.borrow().get(part) {
            return Ok(m.clone());
        }
        let root = self.budget.read(self.pkg, part)?;
        let rels = Rels::read_in(self.pkg, part, self.budget)?;
        let theme = rels.by_type(REL_THEME).ok_or(LoadError::Missing("theme"))?;
        let theme_rels = Rels::read_in(self.pkg, theme, self.budget)?;
        let theme = self.budget.read(self.pkg, theme)?;
        self.budget
            .take(rels.cost().saturating_add(theme_rels.cost()))?;
        let theme = Theme {
            root: theme.keep(),
            rels: theme_rels,
        };
        let master = Rc::new(Master {
            part: part.to_owned(),
            root: root.keep(),
            rels,
            theme,
        });
        self.masters
            .borrow_mut()
            .insert(part.to_owned(), master.clone());
        Ok(master)
    }

    /// グラフの部品 `part` を読む。同じ部品は1回だけ読み（値の枠はパッケージ全体の `chart_points` から引く）、
    /// 枠ごとに写す。読んだもの・写しの見積もりは資料モデルに残るので `budget` から引いて戻さない。
    /// 読めない・予算を超えるなら `None`（枠と「未対応のグラフ」を表示し、資料全体は開く）。
    fn chart(&self, part: &str) -> Option<Chart> {
        if !self.charts.borrow().contains_key(part) {
            let mut points = self.chart_points.get();
            let read = crate::chart::read_chart_in(self.pkg, part, self.budget, &mut points)
                .ok()
                .filter(|c| self.budget.take(crate::chart::chart_cost(c)).is_ok());
            if read.is_some() {
                self.chart_points.set(points);
            }
            self.charts.borrow_mut().insert(part.to_owned(), read);
        }
        let charts = self.charts.borrow();
        let chart = charts.get(part)?.as_ref()?;
        self.budget.take(crate::chart::chart_cost(chart)).ok()?;
        Some(chart.clone())
    }

    /// 関係 `id` の画像を読む（同じ部品は共有する）。読めなければ `None`。
    fn image(&self, rels: &Rels, id: &str) -> Option<Image> {
        let part = rels.target(id)?;
        if let Some(data) = self.images.borrow().get(part) {
            return Some(Image {
                part: part.to_owned(),
                data: data.clone(),
            });
        }
        let data = self.pkg.read_part_shared(part).ok()?;
        self.images
            .borrow_mut()
            .insert(part.to_owned(), data.clone());
        Some(Image {
            part: part.to_owned(),
            data,
        })
    }

    /// `a:blip` の効果を掛けた、描くときの中身。効果が無い・復号できないときは `None`。
    fn effected(&self, image: &Image, blip: &Element) -> Option<Arc<[u8]>> {
        let effects: Vec<BlipEffect> = blip
            .children
            .iter()
            .filter_map(|c| {
                let v = |n: &str, d: i64| i32::try_from(c.attr_i64(n).unwrap_or(d)).unwrap_or(0);
                Some(match c.name.as_str() {
                    "a:alphaModFix" => BlipEffect::Alpha(v("amt", 100_000)),
                    "a:lum" => BlipEffect::Lum {
                        bright: v("bright", 0),
                        contrast: v("contrast", 0),
                    },
                    "a:grayscl" => BlipEffect::Gray,
                    "a:biLevel" => BlipEffect::BiLevel(v("thresh", 50_000)),
                    _ => return None,
                })
            })
            .filter(|e| *e != BlipEffect::Alpha(100_000))
            .collect();
        if effects.is_empty() {
            return None;
        }
        let key = (image.part.clone(), effects);
        if let Some(made) = self.effects.borrow().get(&key) {
            return made.clone();
        }
        let made = apply_effects(&image.data, &key.1).map(Into::into);
        self.effects.borrow_mut().insert(key, made.clone());
        made
    }

    fn colors<'c>(&self, ctx: &'c PartCtx<'_>) -> ColorCtx<'c> {
        ColorCtx {
            theme: &ctx.master.theme,
            clr_map: ctx.master.root.child("p:clrMap"),
        }
    }

    fn background(&self, bg: &Element, ctx: &PartCtx<'_>) -> Option<Fill> {
        let cc = self.colors(ctx);
        let img = |id: &str| self.image(ctx.rels, id);
        if let Some(pr) = bg.child("p:bgPr") {
            return cc.fill(pr, None, &img).flatten();
        }
        let r = bg.child("p:bgRef")?;
        let idx = r.attr_i64("idx")?;
        let ph = cc.color_in(r, None);
        let style = if idx >= 1001 {
            cc.theme.format_style("a:bgFillStyleLst", idx - 1000)
        } else {
            cc.theme.format_style("a:fillStyleLst", idx)
        };
        cc.fill_element(style?, ph, &|id: &str| self.image(&cc.theme.rels, id))
            .flatten()
    }

    /// 部品の `p:cSld/p:spTree` の図形。`decor_only` はプレースホルダを飛ばす（マスター・レイアウト用）。
    fn tree(&self, ctx: &PartCtx<'_>, root: &Element, decor_only: bool) -> Vec<Shape> {
        let mut path = Vec::new();
        let Some(tree) = child_indexed(root, "p:cSld", &mut path)
            .and_then(|c| child_indexed(c, "p:spTree", &mut path))
        else {
            return Vec::new();
        };
        self.children(ctx, tree, &path, decor_only)
    }

    fn children(
        &self,
        ctx: &PartCtx<'_>,
        parent: &Element,
        path: &[u32],
        decor_only: bool,
    ) -> Vec<Shape> {
        let mut out = Vec::new();
        for (i, el) in parent.children.iter().enumerate() {
            let mut p = path.to_vec();
            p.push(u32::try_from(i).unwrap_or(u32::MAX));
            if el.name == "mc:AlternateContent" {
                // 理解できる保証のある Fallback 側を使う
                if let Some((j, fb)) = el
                    .children
                    .iter()
                    .enumerate()
                    .find(|(_, c)| c.name == "mc:Fallback")
                {
                    p.push(u32::try_from(j).unwrap_or(u32::MAX));
                    out.extend(self.children(ctx, fb, &p, decor_only));
                }
                continue;
            }
            if decor_only && placeholder(el).is_some() {
                continue;
            }
            if let Some(shape) = self.shape(ctx, el, p) {
                out.push(shape);
            }
        }
        out
    }

    fn shape(&self, ctx: &PartCtx<'_>, el: &Element, path: Vec<u32>) -> Option<Shape> {
        let nv = el.children.iter().find(|c| c.name.starts_with("p:nv"));
        let c_nv_pr = nv.and_then(|n| n.child("p:cNvPr"));
        let id = c_nv_pr
            .and_then(|c| c.attr_i64("id"))
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);
        let name = c_nv_pr
            .and_then(|c| c.attr("name"))
            .unwrap_or("")
            .to_owned();
        let source = SourceRef {
            part: ctx.part.to_owned(),
            path: path.clone(),
        };
        let (transform, kind) = match el.name.as_str() {
            "p:sp" | "p:cxnSp" => self.geometry_shape(ctx, el),
            "p:pic" => {
                let t = own_or_inherited_xfrm(ctx, el);
                let blip = el.path(&["p:blipFill", "a:blip"]);
                let image = blip
                    .and_then(|b| b.attr("r:embed"))
                    .and_then(|id| self.image(ctx.rels, id));
                let kind = match image {
                    Some(image) => {
                        let src = el.path(&["p:blipFill", "a:srcRect"]);
                        let c = |n: &str| {
                            src.and_then(|s| s.attr_i64(n))
                                .and_then(|v| i32::try_from(v).ok())
                                .unwrap_or(0)
                        };
                        let shown = blip.and_then(|b| self.effected(&image, b));
                        ShapeKind::Picture(Picture {
                            shown,
                            image,
                            crop: [c("l"), c("t"), c("r"), c("b")],
                            line: outline(
                                &self.colors(ctx),
                                &el.child("p:spPr").into_iter().collect::<Vec<_>>(),
                                el.child("p:style"),
                            ),
                            shadow: self.shadow(
                                &self.colors(ctx),
                                &el.child("p:spPr").into_iter().collect::<Vec<_>>(),
                                el.child("p:style"),
                            ),
                            media: ctx.rels.media(el),
                            descr: c_nv_pr
                                .and_then(|c| c.attr("descr"))
                                .unwrap_or_default()
                                .to_owned(),
                        })
                    }
                    // 外部の画像（r:link）は取りに行かない（AC-027）。枠だけ表示する
                    None => ShapeKind::Unsupported { fallback: None },
                };
                (t, kind)
            }
            "p:graphicFrame" => {
                let t = xfrm(el.child("p:xfrm")).unwrap_or_default();
                (t, self.graphic_frame(ctx, el))
            }
            "p:grpSp" => {
                let x = el.path(&["p:grpSpPr", "a:xfrm"]);
                let t = xfrm(x).unwrap_or_default();
                let child_rect = x
                    .map(|x| rect(x.child("a:chOff"), x.child("a:chExt")))
                    .unwrap_or(t.rect);
                let children = self.children(ctx, el, &path, false);
                (
                    t,
                    ShapeKind::Group {
                        child_rect,
                        children,
                    },
                )
            }
            _ => return None,
        };
        Some(Shape {
            id,
            name,
            transform,
            kind,
            source,
            // 飾りの図形の印は、マスター・レイアウトから足す側で立てる（D-010）
            inherited: false,
            hyperlink: c_nv_pr
                .and_then(|c| c.child("a:hlinkClick"))
                .and_then(|l| ctx.rels.hyperlink(l)),
            placeholder: placeholder(el).map(|p| p.into_model()),
        })
    }

    fn geometry_shape(&self, ctx: &PartCtx<'_>, el: &Element) -> (Transform, ShapeKind) {
        let ph = placeholder(el);
        let (layout_sp, master_sp) = inherited(ctx, ph.as_ref());
        let chain: Vec<&Element> = [Some(el), layout_sp, master_sp]
            .into_iter()
            .flatten()
            .collect();
        let sp_prs: Vec<&Element> = chain.iter().filter_map(|e| e.child("p:spPr")).collect();
        let transform = sp_prs
            .iter()
            .find_map(|p| xfrm(p.child("a:xfrm")))
            .unwrap_or_default();
        let cc = self.colors(ctx);
        let img = |id: &str| self.image(ctx.rels, id);
        let style = el.child("p:style");
        let style_ref = |n: &str| style.and_then(|s| s.child(n));

        let mut geometry = Geometry::default();
        let cxn = el.path(&["p:nvCxnSpPr", "p:cNvCxnSpPr"]);
        geometry.connect = ["a:stCxn", "a:endCxn"].map(|n| {
            let c = cxn?.child(n)?;
            let v = |a: &str| u32::try_from(c.attr_i64(a)?).ok();
            Some((v("id")?, v("idx")?))
        });
        if let Some(prst) = sp_prs.iter().find_map(|p| p.child("a:prstGeom")) {
            geometry.preset = prst.attr("prst").map(str::to_owned);
            geometry.adjust = prst
                .child("a:avLst")
                .into_iter()
                .flat_map(|l| l.children_named("a:gd"))
                .filter_map(|gd| {
                    let v = gd.attr("fmla")?.strip_prefix("val ")?.trim().parse().ok()?;
                    Some((gd.attr("name")?.to_owned(), v))
                })
                .collect();
        } else if let Some(cust) = sp_prs.iter().find_map(|p| p.child("a:custGeom")) {
            geometry.custom_path = custom_path(cust, transform.rect);
            let scaled = cust
                .child("a:pathLst")
                .into_iter()
                .flat_map(|l| l.children_named("a:path"))
                .any(|p| p.attr_i64("w").is_some_and(|w| w > 0));
            let r = transform.rect;
            geometry.custom_size = scaled.then_some((r.width, r.height));
        } else {
            geometry.preset = Some("rect".to_owned());
        }
        geometry.fill = sp_prs
            .iter()
            .find_map(|p| cc.fill(p, None, &img))
            .or_else(|| {
                let r = style_ref("a:fillRef")?;
                let s = cc
                    .theme
                    .format_style("a:fillStyleLst", r.attr_i64("idx")?)?;
                let img = |id: &str| self.image(&cc.theme.rels, id);
                cc.fill_element(s, cc.color_in(r, None), &img)
            })
            .flatten();
        // 図形の `a:gradFill` が向きだけを持つときは、様式の色をその向きで塗る
        let own_angle = sp_prs
            .iter()
            .find_map(|p| p.child("a:gradFill")?.child("a:lin")?.attr_i64("ang"))
            .and_then(|a| i32::try_from(a).ok());
        if let (Some(Fill::LinearGradient { angle, .. }), Some(a)) = (&mut geometry.fill, own_angle)
        {
            *angle = a;
        }
        geometry.line = outline(&cc, &sp_prs, style);
        geometry.shadow = self.shadow(&cc, &sp_prs, style);
        geometry.arrows = ["a:headEnd", "a:tailEnd"].map(|name| {
            sp_prs
                .iter()
                .find_map(|p| p.child("a:ln")?.child(name))
                .and_then(arrow_end)
        });

        if let Some(tx) = el.child("p:txBody") {
            let body_prs: Vec<&Element> = chain
                .iter()
                .filter_map(|e| e.path(&["p:txBody", "a:bodyPr"]))
                .collect();
            let master_style = ph.as_ref().and_then(|ph| {
                let styles = ctx.master.root.child("p:txStyles")?;
                styles.child(match ph.master_kind() {
                    "title" => "p:titleStyle",
                    "body" => "p:bodyStyle",
                    _ => "p:otherStyle",
                })
            });
            let layers = TextLayers {
                rels: ctx.rels,
                own: tx.child("a:lstStyle"),
                font_ref: style_ref("a:fontRef").map(font_ref_props),
                inherited: [layout_sp, master_sp]
                    .into_iter()
                    .flatten()
                    .filter_map(|e| e.path(&["p:txBody", "a:lstStyle"]))
                    .chain(master_style)
                    .chain(self.default_text_style)
                    .collect(),
            };
            geometry.text = Some(text_body(
                tx,
                &body_prs,
                &layers,
                &cc,
                &mut self.fonts.borrow_mut(),
            ));
        }
        (transform, ShapeKind::Geometry(geometry))
    }

    /// 図形の影。`sp_prs` を順に見て、無ければ `p:style` の `a:effectRef`（テーマの効果の様式）。
    fn shadow(
        &self,
        cc: &ColorCtx<'_>,
        sp_prs: &[&Element],
        style: Option<&Element>,
    ) -> Option<Shadow> {
        sp_prs
            .iter()
            .find_map(|p| cc.shadow(p, None))
            .or_else(|| {
                let r = style?.child("a:effectRef")?;
                let s = cc
                    .theme
                    .format_style("a:effectStyleLst", r.attr_i64("idx")?)?;
                cc.shadow(s, cc.color_in(r, None))
            })
            .flatten()
    }

    /// SmartArt の描画済みの図形（データ部品の `dsp:dataModelExt` が指す `diagrams/drawingN.xml`）。
    /// 無い・読めないときは `None`。
    /// SmartArt の描画（`dsp:drawing`）を図形として読む。描画を持たない SmartArt は `Ok(None)`。
    /// データ・描画の部品か描画の関係が壊れている・予算を超えるときは `Err`（呼び手が警告を積む。
    /// ノート・コメント・グラフと同じく資料全体は開く。D-094）。
    fn diagram(&self, ctx: &PartCtx<'_>, data: &Element) -> Result<Option<Vec<Shape>>, LoadError> {
        // 描画の中の SmartArt は辿らない（描画が自分を指すと部品をまたいで再帰が止まらない）
        if ctx.in_diagram {
            return Ok(None);
        }
        let Some(dm) = data
            .child(DGM_REL_IDS)
            .and_then(|ids| ids.attr("r:dm"))
            .and_then(|id| ctx.rels.target(id))
        else {
            return Ok(None);
        };
        let broken = || LoadError::Missing("dsp:drawing");
        if !self.diagram_ext.borrow().contains_key(dm) {
            // データ部品の木は描画の関係の Id を引いたら捨てる（2本を同時に持たない）
            let ext = self.budget.read(self.pkg, dm).map(|root| {
                find_named(&root, &format!("{NS_DSP}dataModelExt"))
                    .and_then(|ext| ext.attr("relId"))
                    .map(str::to_owned)
            });
            self.diagram_ext
                .borrow_mut()
                .insert(dm.to_owned(), ext.map_err(|_| ()));
        }
        let ext = self.diagram_ext.borrow().get(dm).cloned();
        let Some(drawing) = ext
            .ok_or_else(broken)?
            .map_err(|()| broken())?
            .and_then(|id| ctx.rels.target(&id).map(str::to_owned))
        else {
            return Ok(None);
        };
        let key = (drawing, ctx.master.part.clone());
        if !self.diagrams.borrow().contains_key(&key) {
            // 描画の中で積まれた警告を別に集める（キャッシュから写す別のスライドでも積み直すため）
            let outer = std::mem::take(&mut *self.warnings.borrow_mut());
            // 読んだ図形はキャッシュとして終わりまで持つので、1つ分を予算から引いて戻さない
            let read = self.read_diagram(ctx, &key.0).and_then(|d| {
                if let Some((_, cost)) = &d {
                    self.budget.take(*cost)?;
                }
                Ok(d)
            });
            let inner = std::mem::replace(&mut *self.warnings.borrow_mut(), outer);
            let kinds = inner.into_iter().map(|w| w.kind).collect();
            self.diagrams
                .borrow_mut()
                .insert(key.clone(), (read.map_err(|_| ()), kinds));
        }
        let diagrams = self.diagrams.borrow();
        let (read, kinds) = diagrams.get(&key).ok_or_else(broken)?;
        for &k in kinds {
            self.warn(k);
        }
        let Some((shapes, cost)) = read.as_ref().map_err(|()| broken())? else {
            return Ok(None);
        };
        // 枠ごとの写しも資料モデルに残る
        self.budget.take(*cost)?;
        Ok(Some(shapes.clone()))
    }

    /// SmartArt の描画の部品 `drawing` の図形と、1つの写しの見積もり（図形モデルの見積もり `shapes_cost`）。
    fn read_diagram(
        &self,
        ctx: &PartCtx<'_>,
        drawing: &str,
    ) -> Result<Option<(Vec<Shape>, usize)>, LoadError> {
        #[cfg(test)]
        DIAGRAM_READS.with(|n| n.set(n.get() + 1));
        #[cfg(test)]
        if let Some(k) = DIAGRAM_WARN.with(Cell::get) {
            self.warn(k);
        }
        let mut root = self.budget.read(self.pkg, drawing)?;
        // dsp:sp などは p:sp と同じ形なので、名前をそろえて図形の読み取りを使い回す
        rename_ns(&mut root, NS_DSP, "p:");
        let rels = Rels::read_in(self.pkg, drawing, self.budget)?;
        let dctx = PartCtx {
            part: drawing,
            rels: &rels,
            layout: None,
            master: ctx.master,
            in_diagram: true,
        };
        let mut path = Vec::new();
        let Some(tree) = child_indexed(&root, "p:spTree", &mut path) else {
            return Ok(None);
        };
        // shortcut: 文字の枠（dsp:txXfrm）は使わず図形の枠に置く。ずれが目立つ見本が出たら足す
        let shapes = self.children(&dctx, tree, &path, false);
        let cost = shapes_cost(&shapes);
        Ok(Some((shapes, cost)))
    }

    fn graphic_frame(&self, ctx: &PartCtx<'_>, el: &Element) -> ShapeKind {
        let Some(data) = el.path(&["a:graphic", "a:graphicData"]) else {
            return ShapeKind::Unsupported { fallback: None };
        };
        if let Some(tbl) = data.child("a:tbl") {
            return ShapeKind::Table(self.table(ctx, tbl));
        }
        if let Some(part) = data
            .child("c:chart")
            .and_then(|c| c.attr("r:id"))
            .and_then(|id| ctx.rels.target(id))
        {
            return ShapeKind::Chart(ChartRef {
                part: part.to_owned(),
                // 読めないグラフは枠だけ表示する（資料全体は開く）
                // PowerPoint は指定の無いグラフの文字を 18pt で出す
                chart: self.chart(part).map(|c| Chart {
                    text_pt: Some(chart_text_pt(self.pkg, part).unwrap_or(18.0)),
                    ..c
                }),
            });
        }
        match self.diagram(ctx, data) {
            Ok(Some(children)) => return ShapeKind::Diagram { children },
            Ok(None) => {}
            Err(_) => self.warn(LoadWarningKind::BrokenDiagram),
        }
        // OLE など。中に代わりの画像（a:blip）があれば使う
        ShapeKind::Unsupported {
            fallback: find_blip(data).and_then(|id| self.image(ctx.rels, id)),
        }
    }

    fn table(&self, ctx: &PartCtx<'_>, tbl: &Element) -> Table {
        let cc = self.colors(ctx);
        let img = |id: &str| self.image(ctx.rels, id);
        let tbl_pr = tbl.child("a:tblPr");
        let tbl_flag = |n: &str| tbl_pr.and_then(|p| p.attr_bool(n)) == Some(true);
        let style_id = tbl_pr
            .and_then(|p| p.child("a:tableStyleId"))
            .map(|e| e.text.as_str());
        let medium = style_id
            .and_then(medium_style_2_accent)
            .and_then(|name| cc.theme.scheme_color(name))
            .map(|accent| TableStyle {
                accent,
                band: tint_linear(accent, 0.4),
                base: tint_linear(accent, 0.2),
                first_col: tbl_flag("firstCol"),
                last_row: tbl_flag("lastRow"),
            });
        // 淡色スタイル2は見出し行だけ塗り、本文は透明（描画側は透明を外枠だけの印にする）
        let style = medium.or_else(|| {
            let accent = cc.theme.scheme_color(light_style_2_accent(style_id?)?)?;
            let clear = Color { a: 0, ..accent };
            Some(TableStyle {
                accent,
                band: clear,
                base: clear,
                first_col: false,
                last_row: false,
            })
        });
        // 様式のある表と「スタイルなし、グリッドなし」は、指定の無い辺に黒線を引かない
        let plain_borders =
            style.is_none() && style_id != Some("{2D5ABB26-0587-4C30-8999-92F81FD0307C}");
        let column_widths = tbl
            .child("a:tblGrid")
            .into_iter()
            .flat_map(|g| g.children_named("a:gridCol"))
            .map(|c| Emu(c.attr_i64("w").unwrap_or(0)))
            .collect();
        let column_sources = (0..tbl
            .child("a:tblGrid")
            .map_or(0, |g| g.children_named("a:gridCol").count()))
            .map(|i| u32::try_from(i).ok())
            .collect();
        let rows = tbl
            .children_named("a:tr")
            .enumerate()
            .map(|(ri, tr)| TableRow {
                height: Emu(tr.attr_i64("h").unwrap_or(0)),
                source: u32::try_from(ri).ok(),
                cells: tr
                    .children_named("a:tc")
                    .enumerate()
                    .map(|(ci, tc)| {
                        let span = |n: &str| {
                            tc.attr_i64(n)
                                .and_then(|v| u32::try_from(v).ok())
                                .unwrap_or(1)
                        };
                        let tc_pr = tc.child("a:tcPr");
                        let mut text = tc
                            .child("a:txBody")
                            .map(|tx| {
                                let layers = TextLayers {
                                    rels: ctx.rels,
                                    own: tx.child("a:lstStyle"),
                                    font_ref: None,
                                    inherited: self.default_text_style.into_iter().collect(),
                                };
                                let body: Vec<&Element> =
                                    tx.child("a:bodyPr").into_iter().collect();
                                text_body(tx, &body, &layers, &cc, &mut self.fonts.borrow_mut())
                            })
                            .unwrap_or_default();
                        // セルの余白と縦の配置は a:bodyPr ではなく a:tcPr にある
                        let mar =
                            |n: &str, d: i64| Emu(tc_pr.and_then(|p| p.attr_i64(n)).unwrap_or(d));
                        text.insets = [
                            mar("marL", 91_440),
                            mar("marT", 45_720),
                            mar("marR", 91_440),
                            mar("marB", 45_720),
                        ];
                        text::note_vertical(tc_pr.and_then(|p| p.attr("vert")));
                        text.anchor = match tc_pr.and_then(|p| p.attr("anchor")) {
                            Some("ctr") => VerticalAnchor::Middle,
                            Some("b") => VerticalAnchor::Bottom,
                            _ => VerticalAnchor::Top,
                        };
                        let border = |n: &str| match tc_pr
                            .and_then(|p| p.child(n))
                            .and_then(|ln| cc.line(ln, None))
                        {
                            Some(line) => line,
                            // shortcut: 中間スタイル2とグリッドなし以外の様式は読まないので、指定の無い辺は細い黒線。
                            None => plain_borders.then_some(Line {
                                dash: Default::default(),
                                color: Color::BLACK,
                                width: Emu(9_525),
                            }),
                        };
                        TableCell {
                            text,
                            fill: tc_pr.and_then(|p| cc.fill(p, None, &img)).flatten(),
                            grid_span: span("gridSpan"),
                            row_span: span("rowSpan"),
                            merged: tc.attr_bool("hMerge") == Some(true)
                                || tc.attr_bool("vMerge") == Some(true),
                            borders: [
                                border("a:lnL"),
                                border("a:lnT"),
                                border("a:lnR"),
                                border("a:lnB"),
                            ],
                            source: u32::try_from(ci).ok(),
                        }
                    })
                    .collect(),
            })
            .collect();
        Table {
            first_row: tbl_flag("firstRow"),
            band_row: tbl_flag("bandRow"),
            style,
            column_widths,
            column_sources,
            rows,
        }
    }
}

/// 名前 `name` の最初の子と、その添字を `path` に足す。
fn child_indexed<'e>(el: &'e Element, name: &str, path: &mut Vec<u32>) -> Option<&'e Element> {
    let (i, c) = el
        .children
        .iter()
        .enumerate()
        .find(|(_, c)| c.name == name)?;
    path.push(u32::try_from(i).ok()?);
    Some(c)
}

/// ノートの本文のプレースホルダ `sp` の文字。書式は `notes_master` の本文のプレースホルダと、`master`
/// （ノートマスター、無ければスライドのマスター）の `p:notesStyle` から継承する。
fn notes_text(
    sp: &Element,
    rels: &Rels,
    notes_master: Option<&Master>,
    master: &Master,
    fonts: &mut Vec<String>,
) -> Option<TextBody> {
    let tx = sp.child("p:txBody")?;
    let master_sp = notes_master.and_then(|m| notes_body(&m.root));
    let body_prs: Vec<&Element> = [Some(sp), master_sp]
        .into_iter()
        .flatten()
        .filter_map(|e| e.path(&["p:txBody", "a:bodyPr"]))
        .collect();
    let layers = TextLayers {
        rels,
        own: tx.child("a:lstStyle"),
        font_ref: sp.path(&["p:style", "a:fontRef"]).map(font_ref_props),
        inherited: master_sp
            .and_then(|e| e.path(&["p:txBody", "a:lstStyle"]))
            .into_iter()
            .chain(master.root.child("p:notesStyle"))
            .collect(),
    };
    let cc = ColorCtx {
        theme: &master.theme,
        clr_map: master.root.child("p:clrMap"),
    };
    Some(text_body(tx, &body_prs, &layers, &cc, fonts))
}

/// 新しく書くノートの本文が何も書かずに継承する書式（空の段落1つ）。保存はこれと同じ値の書式を書かない。
/// `master` はノートマスターの木、`theme` はそのテーマの部品（元のパッケージにあるもの）。
/// テーマが壊れている・上限を超えるなら `Err`。
pub(crate) fn notes_inherited(
    pkg: &Package,
    budget: &Budget,
    master: Element,
    theme: &str,
) -> Result<Option<TextBody>, LoadError> {
    let (theme, _charge) = budget.read(pkg, theme)?.split();
    let master = Master {
        part: String::new(),
        root: master,
        rels: Rels::default(),
        theme: Theme {
            root: theme,
            rels: Rels::default(),
        },
    };
    let sp = xml::parse(
        br#"<p:sp xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody></p:sp>"#,
    )?;
    Ok(notes_text(
        &sp,
        &Rels::default(),
        Some(&master),
        &master,
        &mut Vec::new(),
    ))
}

/// ノート・ノートマスターの本文のプレースホルダ（`p:spTree` 直下の `p:ph type="body"` の `p:sp`）。
fn notes_body(root: &Element) -> Option<&Element> {
    root.path(&["p:cSld", "p:spTree"])?
        .children_named("p:sp")
        .find(|sp| placeholder(sp).is_some_and(|p| p.kind == "body"))
}

fn show_master_shapes(root: &Element) -> bool {
    root.attr("showMasterSp")
        .is_none_or(|v| !matches!(v, "0" | "false"))
}

fn placeholder(el: &Element) -> Option<Placeholder> {
    let ph = el
        .children
        .iter()
        .find(|c| c.name.starts_with("p:nv"))?
        .path(&["p:nvPr", "p:ph"])?;
    Some(Placeholder {
        kind: ph.attr("type").unwrap_or("obj").to_owned(),
        idx: ph.attr_i64("idx"),
    })
}

/// プレースホルダの継承元（レイアウトの図形、マスターの図形）。
fn inherited<'c>(
    ctx: &PartCtx<'c>,
    ph: Option<&Placeholder>,
) -> (Option<&'c Element>, Option<&'c Element>) {
    let Some(ph) = ph else {
        return (None, None);
    };
    let find = |root: &'c Element, by: &dyn Fn(&Placeholder) -> bool| {
        root.path(&["p:cSld", "p:spTree"])?
            .children
            .iter()
            .find(|c| placeholder(c).is_some_and(|p| by(&p)))
    };
    let layout = ctx.layout.and_then(|l| {
        let by_idx = |p: &Placeholder| ph.idx.is_some() && p.idx == ph.idx;
        let by_kind = |p: &Placeholder| p.master_kind() == ph.master_kind();
        find(&l.root, &by_idx).or_else(|| find(&l.root, &by_kind))
    });
    let kind = layout.and_then(placeholder).map_or_else(
        || ph.master_kind().to_owned(),
        |p| p.master_kind().to_owned(),
    );
    let master = if ctx.layout.is_some() {
        find(&ctx.master.root, &|p: &Placeholder| p.master_kind() == kind)
    } else {
        None
    };
    (layout, master)
}

fn own_or_inherited_xfrm(ctx: &PartCtx<'_>, el: &Element) -> Transform {
    let ph = placeholder(el);
    let (l, m) = inherited(ctx, ph.as_ref());
    [Some(el), l, m]
        .into_iter()
        .flatten()
        .find_map(|e| xfrm(e.path(&["p:spPr", "a:xfrm"])))
        .unwrap_or_default()
}

fn rect(off: Option<&Element>, ext: Option<&Element>) -> Rect {
    let v = |e: Option<&Element>, n: &str| Emu(e.and_then(|e| e.attr_i64(n)).unwrap_or(0));
    Rect {
        x: v(off, "x"),
        y: v(off, "y"),
        width: v(ext, "cx"),
        height: v(ext, "cy"),
    }
}

fn xfrm(x: Option<&Element>) -> Option<Transform> {
    let x = x?;
    Some(Transform {
        rect: rect(x.child("a:off"), x.child("a:ext")),
        rotation: x
            .attr_i64("rot")
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or(0),
        flip_h: x.attr_bool("flipH").unwrap_or(false),
        flip_v: x.attr_bool("flipV").unwrap_or(false),
    })
}

fn find_named<'e>(el: &'e Element, name: &str) -> Option<&'e Element> {
    if el.name == name {
        return Some(el);
    }
    el.children.iter().find_map(|c| find_named(c, name))
}

/// 名前空間 `ns`（`{URI}`）の要素名を接頭辞 `prefix` に付け替える。
fn rename_ns(el: &mut Element, ns: &str, prefix: &str) {
    if let Some(local) = el.name.strip_prefix(ns) {
        el.name = format!("{prefix}{local}");
    }
    for c in &mut el.children {
        rename_ns(c, ns, prefix);
    }
}

fn find_blip(el: &Element) -> Option<&str> {
    if el.name == "a:blip" {
        return el.attr("r:embed");
    }
    el.children.iter().find_map(find_blip)
}

/// 自由形状のパスを図形の大きさに合わせて EMU にする。
fn custom_path(cust: &Element, r: Rect) -> Vec<PathCommand> {
    let mut out = Vec::new();
    for path in cust
        .child("a:pathLst")
        .into_iter()
        .flat_map(|l| l.children_named("a:path"))
    {
        let w = path.attr_i64("w").filter(|v| *v > 0);
        let h = path.attr_i64("h").filter(|v| *v > 0);
        let scale = |v: i64, size: Emu, full: Option<i64>| match full {
            Some(full) => Emu(saturate(
                i128::from(v) * i128::from(size.0) / i128::from(full),
            )),
            None => Emu(v),
        };
        let pt = |e: &Element| {
            (
                scale(e.attr_i64("x").unwrap_or(0), r.width, w),
                scale(e.attr_i64("y").unwrap_or(0), r.height, h),
            )
        };
        let mut last = (Emu(0), Emu(0));
        for c in &path.children {
            let pts: Vec<(Emu, Emu)> = c.children_named("a:pt").map(pt).collect();
            match (c.name.as_str(), pts.as_slice()) {
                ("a:moveTo", [p, ..]) => {
                    out.push(PathCommand::MoveTo(p.0, p.1));
                    last = *p;
                }
                ("a:lnTo", [p, ..]) => {
                    out.push(PathCommand::LineTo(p.0, p.1));
                    last = *p;
                }
                ("a:cubicBezTo", [a, b, p, ..]) => {
                    out.push(PathCommand::CubicTo(a.0, a.1, b.0, b.1, p.0, p.1));
                    last = *p;
                }
                ("a:quadBezTo", [q, p, ..]) => {
                    // 2次ベジェを3次にする（制御点 = 端点 + 2/3 (q - 端点)）
                    let ctrl = |from: Emu, q: Emu| {
                        let v = i128::from(from.0) + 2 * (i128::from(q.0) - i128::from(from.0)) / 3;
                        Emu(saturate(v))
                    };
                    out.push(PathCommand::CubicTo(
                        ctrl(last.0, q.0),
                        ctrl(last.1, q.1),
                        ctrl(p.0, q.0),
                        ctrl(p.1, q.1),
                        p.0,
                        p.1,
                    ));
                    last = *p;
                }
                ("a:arcTo", _) => {
                    let a = |n: &str| c.attr_i64(n).unwrap_or(0);
                    let wr = scale(a("wR"), r.width, w).0 as f64;
                    let hr = scale(a("hR"), r.height, h).0 as f64;
                    let deg = |n: &str| (a(n) as f64 / 60_000.0).to_radians();
                    last = arc_to(&mut out, last, wr, hr, deg("stAng"), deg("swAng"));
                }
                ("a:close", _) => out.push(PathCommand::Close),
                _ => {}
            }
        }
    }
    out
}

/// 今の点 `from` から楕円（半径 `wr`・`hr`）の弧を、開始角 `st` から `sw` だけ回す（ラジアン、見た目の角度）。
/// 90度ごとの3次ベジェで近似し、終点を返す。
fn arc_to(
    out: &mut Vec<PathCommand>,
    from: (Emu, Emu),
    wr: f64,
    hr: f64,
    st: f64,
    sw: f64,
) -> (Emu, Emu) {
    use std::f64::consts::{FRAC_PI_2, TAU};
    // 見た目の角度 → 楕円の媒介変数の角度
    let param = |ang: f64| (wr * ang.sin()).atan2(hr * ang.cos());
    let t1 = param(st);
    let mut dt = param(st + sw) - t1;
    if sw.abs() >= TAU {
        dt = sw.signum() * TAU;
    } else if sw > 0.0 && dt <= 0.0 {
        dt += TAU;
    } else if sw < 0.0 && dt >= 0.0 {
        dt -= TAU;
    } else if sw == 0.0 {
        return from;
    }
    let (cx, cy) = (
        from.0.0 as f64 - wr * t1.cos(),
        from.1.0 as f64 - hr * t1.sin(),
    );
    let at = |t: f64| (cx + wr * t.cos(), cy + hr * t.sin());
    let tangent = |t: f64| (-wr * t.sin(), hr * t.cos());
    let e = |v: f64| Emu(v.round() as i64);
    let n = (dt.abs() / FRAC_PI_2).ceil().max(1.0);
    let step = dt / n;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let mut end = from;
    for i in 0..n as usize {
        let (a, b) = (t1 + step * i as f64, t1 + step * (i + 1) as f64);
        let (p0, d0, p3, d3) = (at(a), tangent(a), at(b), tangent(b));
        out.push(PathCommand::CubicTo(
            e(p0.0 + k * d0.0),
            e(p0.1 + k * d0.1),
            e(p3.0 - k * d3.0),
            e(p3.1 - k * d3.1),
            e(p3.0),
            e(p3.1),
        ));
        end = (e(p3.0), e(p3.1));
    }
    end
}

fn saturate(v: i128) -> i64 {
    // mutants: equivalent — `<=` が違うのは v == 0 だけで、0 は i64 に収まるので使われない（同じ行の `==`・`>` はテストで殺す）
    i64::try_from(v).unwrap_or(if v < 0 { i64::MIN } else { i64::MAX })
}

#[cfg(test)]
thread_local! {
    /// SmartArt の描画を読んだ回数（試験用）。
    static DIAGRAM_READS: Cell<usize> = const { Cell::new(0) };
    /// SmartArt の描画を読む間に積む警告（試験用。いまは描画の中で警告が出る道が無いため差し込む）。
    static DIAGRAM_WARN: Cell<Option<LoadWarningKind>> = const { Cell::new(None) };
}

#[cfg(test)]
mod budget_tests {
    use std::io::{Cursor, Read, Write};

    use ppew_core::package::{Limits, open_package_bytes};

    use super::*;

    const MAX: usize = crate::chart::MAX_CHART_POINTS;

    /// charts.pptx の slide1 にグラフ1の枠を `frames` 個置いたパッケージ。
    fn with_frames(frames: usize) -> Package {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/charts.pptx"
        );
        let src = std::fs::read(path).unwrap(); // allow-compliance
        let mut archive = zip::ZipArchive::new(Cursor::new(src)).unwrap(); // allow-compliance
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).unwrap(); // allow-compliance
            let name = f.name().unwrap().into_owned(); // allow-compliance
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap(); // allow-compliance
            if name == "ppt/slides/slide1.xml" {
                let s = String::from_utf8(data).unwrap(); // allow-compliance
                let a = s.find("<p:graphicFrame>").unwrap(); // allow-compliance
                let b = s.find("</p:spTree>").unwrap(); // allow-compliance
                let frames = s[a..b].repeat(frames);
                data = format!("{}{frames}{}", &s[..a], &s[b..]).into_bytes();
            }
            out.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap(); // allow-compliance
            out.write_all(&data).unwrap(); // allow-compliance
        }
        let bytes = out.finish().unwrap().into_inner(); // allow-compliance
        open_package_bytes(bytes, &Limits::default()).unwrap() // allow-compliance
    }

    fn charts(p: &Presentation, slide: usize) -> Vec<Option<Chart>> {
        p.slides[slide]
            .shapes
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Chart(c) => Some(c.chart.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn same_chart_is_read_once_and_points_are_shared_by_package() {
        let pkg = with_frames(2);
        let mut left = MAX;
        let budget = Budget::default();
        crate::chart::read_chart_in(&pkg, "/ppt/charts/chart1.xml", &budget, &mut left).unwrap(); // allow-compliance
        let slots = MAX - left;
        assert!(slots > 0);
        // ちょうど: グラフ1の2つの枠は両方読める（同じ部品は1回分しか枠を使わない）、次のグラフは枠切れ
        let p = load_presentation_in(&pkg, &Budget::default(), slots).unwrap(); // allow-compliance
        let s1 = charts(&p, 0);
        assert_eq!(s1.len(), 2);
        assert!(s1[0].is_some());
        assert_eq!(s1[0], s1[1]);
        assert_eq!(charts(&p, 1), [None]);
        // 1つ足りない: グラフ1も読めない（資料は開く）
        let p = load_presentation_in(&pkg, &Budget::default(), slots - 1).unwrap(); // allow-compliance
        assert_eq!(charts(&p, 0), [None, None]);
        // 既定ではすべて読める
        let p = load_presentation(&pkg).unwrap(); // allow-compliance
        assert!(charts(&p, 1)[0].is_some());
    }

    #[test]
    fn each_chart_copy_is_charged_to_the_tree_budget() {
        let left_after = |frames: usize| {
            let budget = Budget::default();
            let p = load_presentation_in(&with_frames(frames), &budget, MAX).unwrap(); // allow-compliance
            (budget.left(), p)
        };
        let (one, p) = left_after(1);
        let (two, _) = left_after(2);
        let cost = crate::chart::chart_cost(charts(&p, 0)[0].as_ref().unwrap()); // allow-compliance
        assert!(cost > 0);
        // 読んだ木は戻り、残るのはマスター・レイアウトの木とグラフ（キャッシュと枠ごとの写し）
        assert_eq!(one - two, cost);
        // 予算が足りなければ落ちずにエラー
        assert!(load_presentation_in(&with_frames(2), &Budget::new(1000), MAX).is_err());
    }

    type Edit<'e> = (&'e str, &'e dyn Fn(&str) -> String);

    /// fidelity.pptx（slide2 が SmartArt）の部品を書き換えたパッケージ（無い部品は空の文字列から足す）。
    fn fidelity(edits: &[Edit<'_>]) -> Package {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/fidelity.pptx"
        );
        let src = std::fs::read(path).unwrap(); // allow-compliance
        let mut archive = zip::ZipArchive::new(Cursor::new(src)).unwrap(); // allow-compliance
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        let mut done = Vec::new();
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).unwrap(); // allow-compliance
            let name = f.name().unwrap().into_owned(); // allow-compliance
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap(); // allow-compliance
            if let Some((n, edit)) = edits.iter().find(|(n, _)| *n == name) {
                data = edit(std::str::from_utf8(&data).unwrap()).into_bytes(); // allow-compliance
                done.push(*n);
            }
            out.start_file(name, opts).unwrap(); // allow-compliance
            out.write_all(&data).unwrap(); // allow-compliance
        }
        for (n, edit) in edits.iter().filter(|(n, _)| !done.contains(n)) {
            out.start_file(*n, opts).unwrap(); // allow-compliance
            out.write_all(edit("").as_bytes()).unwrap(); // allow-compliance
        }
        let bytes = out.finish().unwrap().into_inner(); // allow-compliance
        open_package_bytes(bytes, &Limits::default()).unwrap() // allow-compliance
    }

    /// slide2 の SmartArt の枠を `n` 個にする（どれも同じ `r:dm`）。
    fn smartart_frames(n: usize) -> Package {
        let frames = move |s: &str| {
            let a = s.find("<p:graphicFrame>").unwrap(); // allow-compliance
            let b = s.find("</p:spTree>").unwrap(); // allow-compliance
            format!("{}{}{}", &s[..a], s[a..b].repeat(n), &s[b..])
        };
        fidelity(&[("ppt/slides/slide2.xml", &frames)])
    }

    fn diagrams(p: &Presentation) -> Vec<Option<usize>> {
        p.slides[1]
            .shapes
            .iter()
            .map(|s| match &s.kind {
                ShapeKind::Diagram { children } => Some(children.len()),
                _ => None,
            })
            .collect()
    }

    /// H-1（5s27）: 描画が rels 経由で自分自身（data → drawing）を指しても、描画の中の SmartArt は辿らない。
    #[test]
    fn smartart_drawing_pointing_to_itself_is_not_followed() {
        let drawing = |s: &str| {
            s.replace(
                "</dsp:spTree>",
                r#"<dsp:graphicFrame xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds r:dm="rId3" r:lo="" r:qs="" r:cs=""/></a:graphicData></a:graphic></dsp:graphicFrame></dsp:spTree>"#,
            )
        };
        let rels = |_: &str| {
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2007/relationships/diagramDrawing" Target="drawing1.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramData" Target="data1.xml"/></Relationships>"#
                .to_owned()
        };
        let pkg = fidelity(&[
            ("ppt/diagrams/drawing1.xml", &drawing),
            ("ppt/diagrams/_rels/drawing1.xml.rels", &rels),
        ]);
        let p = load_presentation(&pkg).unwrap(); // allow-compliance
        let ShapeKind::Diagram { children } = &p.slides[1].shapes[0].kind else {
            panic!("{:?}", p.slides[1].shapes[0].kind); // allow-compliance
        };
        assert_eq!(children.len(), 4);
        assert!(matches!(children[3].kind, ShapeKind::Unsupported { .. }));
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    }

    /// H-2（5s27）: 同じ SmartArt を指す枠が多数あっても描画は1回だけ読み、枠ごとの写しを予算から引く。
    #[test]
    fn same_smartart_is_read_once_and_each_copy_is_charged() {
        DIAGRAM_READS.with(|n| n.set(0));
        let p = load_presentation(&smartart_frames(50)).unwrap(); // allow-compliance
        assert_eq!(DIAGRAM_READS.with(Cell::get), 1);
        assert_eq!(diagrams(&p), vec![Some(3); 50]);

        let left_after = |frames: usize| {
            let budget = Budget::default();
            load_presentation_in(&smartart_frames(frames), &budget, MAX).unwrap(); // allow-compliance
            budget.left()
        };
        let p1 = load_presentation(&smartart_frames(1)).unwrap(); // allow-compliance
        let ShapeKind::Diagram { children } = &p1.slides[1].shapes[0].kind else {
            panic!("not a diagram"); // allow-compliance
        };
        let cost = shapes_cost(children);
        assert!(cost > 0);
        assert_eq!(left_after(1) - left_after(2), cost);
    }

    /// H-2（5s27）: 写しの予算のちょうどでは全部の枠が読め、1つ足りなければ最後の枠が未対応の枠になって
    /// 警告する（資料は開く）。枠を多くして、最初の木の読み込みより写しの合計が予算を決めるようにする。
    #[test]
    fn smartart_copy_budget_exact_and_one_short() {
        const N: usize = 50;
        let pkg = smartart_frames(N);
        let load = |b: usize| load_presentation_in(&pkg, &Budget::new(b), MAX);
        let good = |b: usize| load(b).is_ok_and(|p| diagrams(&p) == [Some(3); N]);
        let (mut lo, mut hi) = (0, Budget::default().left());
        assert!(good(hi));
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if good(mid) { hi = mid } else { lo = mid }
        }
        let exact = load(hi).unwrap(); // allow-compliance
        assert_eq!(diagrams(&exact), [Some(3); N]);
        let short = load(hi - 1).unwrap(); // allow-compliance
        let d = diagrams(&short);
        assert_eq!(d.last(), Some(&None));
        assert_eq!(d.iter().filter(|x| x.is_none()).count(), 1);
        assert!(short.warnings.contains(&LoadWarning {
            kind: LoadWarningKind::BrokenDiagram,
            slide: Some(1),
        }));
        assert!(
            !exact
                .warnings
                .iter()
                .any(|w| w.kind == LoadWarningKind::BrokenDiagram)
        );
    }

    /// H-3（5s28）: 図形の総数（マスター・レイアウトの飾りをスライドごとに作り直した分を含む）の上限は
    /// ちょうどなら全部読め、1つ超えると警告して切り捨てる。
    #[test]
    fn total_shape_limit_exact_and_one_over() {
        let pkg = fidelity(&[]);
        let total = |p: &Presentation| {
            p.slides
                .iter()
                .map(|s| count_shapes(&s.shapes))
                .chain(p.layouts.iter().map(|l| count_shapes(&l.decor)))
                .sum::<usize>()
        };
        let full = load_presentation(&pkg).unwrap(); // allow-compliance
        let n = total(&full);
        assert!(n > 2);
        let load = |max| load_presentation_with(&pkg, &Budget::default(), MAX, max).unwrap(); // allow-compliance
        let exact = load(n);
        assert_eq!(total(&exact), n);
        assert!(
            !exact
                .warnings
                .iter()
                .any(|w| w.kind == LoadWarningKind::TooManyShapes)
        );
        let over = load(n - 1);
        assert!(total(&over) < n);
        assert!(
            over.warnings
                .iter()
                .any(|w| w.kind == LoadWarningKind::TooManyShapes)
        );
        let none = load(0);
        assert_eq!(total(&none), 0);
        assert_eq!(none.slides.len(), 2);
    }

    /// 211: 縦書きの指定がある資料は、横書きで出ることを知らせる。
    #[test]
    fn vertical_text_is_warned() {
        let vertical = |s: &str| s.replacen("<a:bodyPr", r#"<a:bodyPr vert="eaVert""#, 1);
        let p = load_presentation(&fidelity(&[("ppt/slides/slide1.xml", &vertical)])).unwrap(); // allow-compliance
        assert_eq!(
            p.warnings,
            [LoadWarning {
                kind: LoadWarningKind::VerticalText,
                slide: Some(0),
            }]
        );
    }

    /// H-3（5s28）: sldIdLst の同じ部品の重複は2回目以降を飛ばして警告する。
    #[test]
    fn duplicate_slide_entries_are_skipped_with_warning() {
        let dup = |s: &str| {
            s.replace(
                r#"<p:sldId id="257" r:id="rId8"/>"#,
                r#"<p:sldId id="257" r:id="rId8"/><p:sldId id="258" r:id="rId8"/>"#,
            )
        };
        let p = load_presentation(&fidelity(&[("ppt/presentation.xml", &dup)])).unwrap(); // allow-compliance
        assert_eq!(p.slides.len(), 2);
        assert!(
            p.warnings
                .iter()
                .any(|w| w.kind == LoadWarningKind::DuplicateSlide)
        );
    }

    /// M-2（5s28）: 終わりまで持つ Rels の表の見積もりを読み込みの予算から引く（戻さない）。
    /// 関係を1件足すと、読み込みで減る額がちょうど表の見積もりの増えた分だけ増える。
    #[test]
    fn kept_rels_tables_are_charged_to_the_budget() {
        let extra = |s: &str| {
            s.replace(
                "</Relationships>",
                r#"<Relationship Id="rId99" Type="http://example.com/t" Target="slides/slide1.xml"/></Relationships>"#,
            )
        };
        let base = fidelity(&[]);
        let more = fidelity(&[("ppt/_rels/presentation.xml.rels", &extra)]);
        let cost = |p: &Package| Rels::read(p, "/ppt/presentation.xml").unwrap().cost(); // allow-compliance
        let used = |p: &Package| {
            let b = Budget::default();
            load_presentation_in(p, &b, MAX).unwrap(); // allow-compliance
            Budget::default().left() - b.left()
        };
        let delta = cost(&more) - cost(&base);
        assert!(delta > 0);
        assert_eq!(used(&more) - used(&base), delta);
        assert_eq!(Rels::default().cost(), 0);
    }

    /// M-2（5s28）の続き: マスター・レイアウトの Rels の表も、終わりまで持つ分として読み込みの予算から
    /// ちょうど引く（関係を1件足すと、減る額がちょうど表の見積もりの増えた分だけ増える）。
    #[test]
    fn kept_master_and_layout_rels_are_charged_exactly() {
        let extra = |s: &str| {
            s.replace(
                "</Relationships>",
                r#"<Relationship Id="rId99" Type="http://example.com/t" Target="x.xml"/></Relationships>"#,
            )
        };
        let used = |p: &Package| {
            let b = Budget::default();
            load_presentation_in(p, &b, MAX).unwrap(); // allow-compliance
            Budget::default().left() - b.left()
        };
        let base = fidelity(&[]);
        for (rels, part) in [
            (
                "ppt/slideMasters/_rels/slideMaster1.xml.rels",
                "/ppt/slideMasters/slideMaster1.xml",
            ),
            (
                "ppt/slideLayouts/_rels/slideLayout7.xml.rels",
                "/ppt/slideLayouts/slideLayout7.xml",
            ),
        ] {
            let more = fidelity(&[(rels, &extra)]);
            let cost = |p: &Package| Rels::read(p, part).unwrap().cost(); // allow-compliance
            let delta = cost(&more) - cost(&base);
            assert!(delta > 0, "{part}");
            assert_eq!(used(&more) - used(&base), delta, "{part}");
        }
    }

    /// Rels の表の額を固定する: どの欄（内部の関係・順・外部のリンク・辿らない関係・外部の Id）も持つ表の
    /// 見積もりは手で数えた値ちょうど。予算がちょうどなら引けて残りは0、1バイト足りなければ引かずに断る。
    #[test]
    fn rels_cost_is_pinned_and_budget_boundary_is_exact() {
        let table = |_: &str| {
            concat!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
                r#"<Relationship Id="rId1" Type="t" Target="slides/slide1.xml"/>"#,
                r#"<Relationship Id="rId2" Type="x/hyperlink" Target="https://example.com/" TargetMode="External"/>"#,
                r#"<Relationship Id="rId3" Type="u" Target="../../out.xml"/>"#,
                "</Relationships>"
            )
            .to_owned()
        };
        let pkg = fidelity(&[("ppt/_rels/presentation.xml.rels", &table)]);
        let rels = Rels::read(&pkg, "/ppt/presentation.xml").unwrap(); // allow-compliance
        assert_eq!(rels.target("rId1"), Some("/ppt/slides/slide1.xml"));
        // 発表の中の移動は、行き先つきの `ppaction:` にして返す
        let link = |action: &str, id: &str| {
            let e = Element {
                name: "a:hlinkClick".to_owned(),
                attrs: vec![("action".into(), action.into()), ("r:id".into(), id.into())],
                children: Vec::new(),
                text: String::new(),
            };
            rels.hyperlink(&e)
        };
        assert_eq!(
            link("ppaction://hlinksldjump", "rId1").as_deref(),
            Some("ppaction://hlinksldjump?part=/ppt/slides/slide1.xml")
        );
        assert_eq!(link("ppaction://hlinksldjump", "rId9"), None);
        assert_eq!(
            link("ppaction://hlinkshowjump?jump=endshow", "").as_deref(),
            Some("ppaction://hlinkshowjump?jump=endshow")
        );
        assert_eq!(
            link("ppaction://hlinkfile", "rId2").as_deref(),
            Some("https://example.com/")
        );
        let s = std::mem::size_of::<String>();
        let entry = 3 * s + 48;
        let want = (entry + "rId1".len() + "t".len() + "/ppt/slides/slide1.xml".len())
            + ("rId1".len() + s)
            + (entry + "rId2".len() + "https://example.com/".len())
            + ("u".len() + s)
            + ("rId2".len() + 48);
        let cost = rels.cost();
        assert_eq!(cost, want);

        let exact = Budget::new(cost);
        assert!(exact.take(cost).is_ok());
        assert_eq!(exact.left(), 0);
        let short = Budget::new(cost - 1);
        assert!(short.take(cost).is_err());
        assert_eq!(short.left(), cost - 1);
    }

    /// 5s31 (b): 描画を読む間に積まれた警告は、キャッシュから写す別のスライドにも積む。
    #[test]
    fn diagram_warnings_are_replayed_for_cached_copies() {
        let frame = |s: &str| {
            let f = r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="100" name="SA"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" r:dm="rId3" r:lo="" r:qs="" r:cs=""/></a:graphicData></a:graphic></p:graphicFrame>"#;
            s.replace("</p:spTree>", &format!("{f}</p:spTree>"))
        };
        // slide1 にも slide2 と同じ SmartArt を置く（画像の rId2 は描画の関係に譲る）
        let rels = |s: &str| {
            s.replace(r#"Id="rId2""#, r#"Id="rId7""#).replace(
                "</Relationships>",
                r#"<Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2007/relationships/diagramDrawing" Target="../diagrams/drawing1.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramData" Target="../diagrams/data1.xml"/></Relationships>"#,
            )
        };
        let pkg = fidelity(&[
            ("ppt/slides/slide1.xml", &frame),
            ("ppt/slides/_rels/slide1.xml.rels", &rels),
        ]);
        DIAGRAM_READS.with(|n| n.set(0));
        DIAGRAM_WARN.with(|w| w.set(Some(LoadWarningKind::TooManyShapes)));
        let p = load_presentation(&pkg);
        DIAGRAM_WARN.with(|w| w.set(None));
        let p = p.unwrap(); // allow-compliance
        assert_eq!(DIAGRAM_READS.with(Cell::get), 1);
        assert!(
            p.slides[0]
                .shapes
                .iter()
                .any(|s| matches!(s.kind, ShapeKind::Diagram { .. }))
        );
        for slide in [Some(0), Some(1)] {
            assert!(
                p.warnings.contains(&LoadWarning {
                    kind: LoadWarningKind::TooManyShapes,
                    slide,
                }),
                "{slide:?} {:?}",
                p.warnings
            );
        }
    }

    /// D-098: マスター・レイアウトの飾りの壊れた SmartArt の警告は、それを敷くスライドごとに重ねず1件にする。
    #[test]
    fn broken_smartart_in_layout_warns_once() {
        let layout = |s: &str| {
            let frame = r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="100" name="SA"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:dm="rId3" r:lo="" r:qs="" r:cs=""/></a:graphicData></a:graphic></p:graphicFrame>"#;
            s.replace("</p:spTree>", &format!("{frame}</p:spTree>"))
        };
        let rels = |s: &str| {
            s.replace(
                "</Relationships>",
                r#"<Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2007/relationships/diagramDrawing" Target="../diagrams/drawing1.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramData" Target="../diagrams/data1.xml"/></Relationships>"#,
            )
        };
        let broken = |_: &str| "<broken".to_owned();
        let pkg = fidelity(&[
            ("ppt/slideLayouts/slideLayout7.xml", &layout),
            ("ppt/slideLayouts/_rels/slideLayout7.xml.rels", &rels),
            ("ppt/diagrams/drawing1.xml", &broken),
        ]);
        let p = load_presentation(&pkg).unwrap(); // allow-compliance
        let from = |slide: Option<usize>| {
            p.warnings
                .iter()
                .filter(|w| w.kind == LoadWarningKind::BrokenDiagram && w.slide == slide)
                .count()
        };
        assert_eq!(from(None), 1);
        assert_eq!(from(Some(0)), 0);
        // 2枚目は自分の枠の分だけ（飾りの分は重ねない）
        assert_eq!(from(Some(1)), 1);
    }
}

/// SH-M5-1m-j: 読み込みの小さな関数の値を固定する（ミュータント検査の missed）。
#[cfg(test)]
mod value_tests {
    use std::mem::size_of;

    use super::*;

    fn shape(name: &str, kind: ShapeKind) -> Shape {
        Shape {
            id: 1,
            name: name.into(),
            transform: Transform::default(),
            kind,
            source: SourceRef::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }
    }

    fn el(name: &str, attrs: &[(&str, &str)], children: Vec<Element>) -> Element {
        Element {
            name: name.into(),
            attrs: attrs
                .iter()
                .map(|(a, v)| ((*a).to_owned(), (*v).to_owned()))
                .collect(),
            children,
            text: String::new(),
        }
    }

    fn run(text: &str, latin: &str, ea: &str) -> Run {
        Run {
            text: text.into(),
            props: RunProps {
                latin_font: latin.into(),
                east_asian_font: ea.into(),
                ..RunProps::default()
            },
        }
    }

    #[test]
    fn count_shapes_counts_group_and_diagram_children() {
        let leaf = || shape("a", ShapeKind::Unsupported { fallback: None });
        let group = shape(
            "g",
            ShapeKind::Group {
                child_rect: Rect::default(),
                children: vec![leaf(), leaf()],
            },
        );
        let diagram = shape(
            "d",
            ShapeKind::Diagram {
                children: vec![leaf()],
            },
        );
        assert_eq!(count_shapes(std::slice::from_ref(&group)), 3);
        assert_eq!(count_shapes(std::slice::from_ref(&diagram)), 2);
        assert_eq!(count_shapes(&[group, diagram, leaf()]), 6);
    }

    #[test]
    fn shapes_cost_is_pinned() {
        let body = TextBody {
            paragraphs: vec![
                Paragraph {
                    runs: vec![
                        run("abcde", "Arial", "MS"),
                        run("xyz", "Calibri", "Yu Gothic"),
                    ],
                    ..Paragraph::default()
                },
                Paragraph {
                    runs: vec![run("q", "Fo", "Ea")],
                    ..Paragraph::default()
                },
            ],
            ..TextBody::default()
        };
        let (tb, p, r) = (
            size_of::<TextBody>(),
            size_of::<Paragraph>(),
            size_of::<Run>(),
        );
        let body_cost = tb + (p + (r + 5 + 5 + 2) + (r + 3 + 7 + 9)) + (p + (r + 1 + 2 + 2));
        let s = size_of::<Shape>();

        // 図形: 名前7・部品22・道3×4・リンク20、形4・調整(3+16)+(4+16)・パス3・文字
        let mut geo = shape(
            "Shape A",
            ShapeKind::Geometry(Geometry {
                preset: Some("rect".into()),
                adjust: vec![("adj".into(), 5), ("adj2".into(), 9)],
                custom_path: vec![PathCommand::Close; 3],
                text: Some(body.clone()),
                ..Geometry::default()
            }),
        );
        geo.source = SourceRef {
            part: "/ppt/slides/slide1.xml".into(),
            path: vec![1, 2, 3],
        };
        geo.hyperlink = Some("https://example.com/".into());
        let geo_cost = s
            + 7
            + 22
            + 3 * size_of::<u32>()
            + 20
            + (4 + (3 + 16) + (4 + 16) + 3 * size_of::<PathCommand>() + body_cost);
        assert_eq!(shapes_cost(std::slice::from_ref(&geo)), geo_cost);

        // 表: 2行（2セルと1セル）
        let cell = |t: &TextBody| TableCell {
            text: t.clone(),
            ..TableCell::default()
        };
        let table = shape(
            "Tbl",
            ShapeKind::Table(Table {
                rows: vec![
                    TableRow {
                        cells: vec![cell(&body), cell(&TextBody::default())],
                        ..TableRow::default()
                    },
                    TableRow {
                        cells: vec![cell(&body)],
                        ..TableRow::default()
                    },
                ],
                ..Table::default()
            }),
        );
        let (row, tc) = (size_of::<TableRow>(), size_of::<TableCell>());
        let table_cost = s + 3 + (row + (tc + body_cost) + (tc + tb)) + (row + (tc + body_cost));
        assert_eq!(shapes_cost(std::slice::from_ref(&table)), table_cost);

        // グラフ: 部品名22＋中身
        let chart = Chart {
            title: Some("Title".into()),
            ..Chart::default()
        };
        let chart_shape = shape(
            "C",
            ShapeKind::Chart(ChartRef {
                part: "/ppt/charts/chart1.xml".into(),
                chart: Some(chart.clone()),
            }),
        );
        let chart_cost = s + 1 + (22 + crate::chart::chart_cost(&chart));
        assert_eq!(shapes_cost(std::slice::from_ref(&chart_shape)), chart_cost);

        assert_eq!(
            shapes_cost(&[geo, table, chart_shape]),
            geo_cost + table_cost + chart_cost
        );
    }

    #[test]
    fn master_kind_maps_placeholder_types() {
        let kind = |k: &str| {
            Placeholder {
                kind: k.into(),
                idx: None,
            }
            .master_kind()
            .to_owned()
        };
        assert_eq!(kind("title"), "title");
        assert_eq!(kind("ctrTitle"), "title");
        for k in ["dt", "ftr", "sldNum", "hdr"] {
            assert_eq!(kind(k), k);
        }
        assert_eq!(kind("obj"), "body");
        assert_eq!(kind("body"), "body");
    }

    #[test]
    fn show_master_shapes_reads_the_flag() {
        let root = |v: Option<&str>| match v {
            Some(v) => el("p:sld", &[("showMasterSp", v)], Vec::new()),
            None => el("p:sld", &[], Vec::new()),
        };
        assert!(show_master_shapes(&root(None)));
        assert!(show_master_shapes(&root(Some("1"))));
        assert!(show_master_shapes(&root(Some("true"))));
        assert!(!show_master_shapes(&root(Some("0"))));
        assert!(!show_master_shapes(&root(Some("false"))));
    }

    #[test]
    fn find_blip_returns_the_first_embed() {
        let nested = el(
            "p:blipFill",
            &[("r:embed", "rIdOuter")],
            vec![el(
                "a:other",
                &[],
                vec![el("a:blip", &[("r:embed", "rId5")], Vec::new())],
            )],
        );
        assert_eq!(find_blip(&nested), Some("rId5"));
        let own = el(
            "a:blip",
            &[("r:embed", "rId7")],
            vec![el("a:blip", &[("r:embed", "rId9")], Vec::new())],
        );
        assert_eq!(find_blip(&own), Some("rId7"));
        assert_eq!(find_blip(&el("p:spPr", &[], Vec::new())), None);
    }

    #[test]
    fn custom_path_reads_each_command() {
        let pt = |x: &str, y: &str| el("a:pt", &[("x", x), ("y", y)], Vec::new());
        // w・h が 0 のときは割らずにそのまま（0 で割らない）
        let path = el(
            "a:path",
            &[("w", "0"), ("h", "0")],
            vec![
                el("a:moveTo", &[], vec![pt("0", "0")]),
                el(
                    "a:cubicBezTo",
                    &[],
                    vec![pt("10", "20"), pt("30", "40"), pt("50", "60")],
                ),
                el("a:lnTo", &[], vec![pt("300", "600")]),
                el("a:quadBezTo", &[], vec![pt("900", "1500"), pt("1200", "0")]),
                el("a:close", &[], Vec::new()),
            ],
        );
        let cust = el("a:custGeom", &[], vec![el("a:pathLst", &[], vec![path])]);
        let r = Rect {
            width: Emu(5000),
            height: Emu(7000),
            ..Rect::default()
        };
        let e = Emu;
        assert_eq!(
            custom_path(&cust, r),
            [
                PathCommand::MoveTo(e(0), e(0)),
                PathCommand::CubicTo(e(10), e(20), e(30), e(40), e(50), e(60)),
                PathCommand::LineTo(e(300), e(600)),
                // 制御点 = 端点 + 2/3 (q - 端点)。始点は直前の lnTo の (300, 600)
                PathCommand::CubicTo(e(700), e(1200), e(1000), e(1000), e(1200), e(0)),
                PathCommand::Close,
            ]
        );
    }

    /// 楕円（横 2000・縦 1000）の弧の制御点を固定する（値は同じ式を別に計算して丸めたもの）。
    #[test]
    fn arc_to_is_pinned() {
        let from = (Emu(10_000), Emu(5_000));
        let arc = |st: f64, sw: f64| {
            let mut out = Vec::new();
            let end = arc_to(
                &mut out,
                from,
                2000.0,
                1000.0,
                st.to_radians(),
                sw.to_radians(),
            );
            let pts: Vec<[i64; 6]> = out
                .iter()
                .map(|c| match *c {
                    PathCommand::CubicTo(a, b, c, d, e, f) => [a.0, b.0, c.0, d.0, e.0, f.0],
                    _ => panic!("{c:?}"), // allow-compliance
                })
                .collect();
            ((end.0.0, end.1.0), pts)
        };
        // 正の回転
        assert_eq!(
            arc(30.0, 135.0),
            (
                (6928, 4716),
                vec![
                    [9541, 5199, 8925, 5283, 8328, 5227],
                    [7730, 5172, 7215, 4984, 6928, 4716],
                ]
            )
        );
        // 負の回転で媒介変数の差が正になる（1周引く）
        assert_eq!(
            arc(30.0, -300.0),
            (
                (8691, 5244),
                vec![
                    [10731, 4683, 10905, 4150, 10411, 3734],
                    [9917, 3318, 8899, 3138, 7992, 3307],
                    [7085, 3476, 6551, 3945, 6722, 4422],
                    [6894, 4898, 7723, 5244, 8691, 5244],
                ]
            )
        );
        // 正の回転で媒介変数の差が負になる（1周足す）
        assert_eq!(
            arc(30.0, 300.0),
            (
                (10000, 3488),
                vec![
                    [9193, 5349, 7980, 5320, 7243, 4934],
                    [6507, 4548, 6507, 3940, 7243, 3554],
                    [7980, 3168, 9193, 3139, 10000, 3488],
                ]
            )
        );
        // 0 は何も足さず、今の点のまま
        assert_eq!(arc(30.0, 0.0), ((10000, 5000), vec![]));
        // 1周以上は1周（負の向き）で元の点に戻る
        assert_eq!(
            arc(30.0, -400.0),
            (
                (10000, 5000),
                vec![
                    [10835, 4638, 10926, 4007, 10203, 3589],
                    [9479, 3172, 8216, 3127, 7381, 3488],
                    [6546, 3850, 6456, 4481, 7179, 4899],
                    [7902, 5316, 9165, 5362, 10000, 5000],
                ]
            )
        );
    }

    #[test]
    fn saturate_clamps_both_ends() {
        assert_eq!(saturate(5), 5);
        assert_eq!(saturate(-5), -5);
        assert_eq!(saturate(0), 0);
        assert_eq!(saturate(i128::from(i64::MAX) + 1), i64::MAX);
        assert_eq!(saturate(i128::from(i64::MIN) - 1), i64::MIN);
        assert_eq!(saturate(i128::MIN), i64::MIN);
        assert_eq!(saturate(i128::MAX), i64::MAX);
    }
}

/// グラフの部品の `c:txPr` の文字の大きさ（ポイント）。
fn chart_text_pt(pkg: &Package, part: &str) -> Option<f32> {
    let root = crate::xml::parse(&pkg.read_part(part).ok()?).ok()?;
    let sz = root
        .path(&["c:txPr", "a:p", "a:pPr", "a:defRPr"])?
        .attr_i64("sz")?;
    Some(sz.clamp(100, 40_000) as f32 / 100.0)
}

/// 「中間スタイル 2」系の `tableStyleId` に対応するテーマの色の名前。
fn medium_style_2_accent(id: &str) -> Option<&'static str> {
    Some(match id {
        "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}" => "a:accent1",
        "{21E4AEA4-8DFA-4A89-87EB-49C32662AFE8}" => "a:accent2",
        "{F5AB1C69-6EDB-4FF4-983F-18BD219EF322}" => "a:accent3",
        "{00A15C55-8517-42AA-B614-E9B94910E393}" => "a:accent4",
        "{7DF18680-E054-41AD-8BC1-D1AEF772440D}" => "a:accent5",
        "{93296810-A885-4BE3-A3E7-6D5998E7A5EC}" => "a:accent6",
        "{073A0DAA-6AF3-43AB-8588-CEC1D06C72B9}" => "a:dk1",
        _ => return None,
    })
}

/// 「淡色スタイル 2 - アクセント 1〜6」の `tableStyleId` に対応するテーマの色の名前。
fn light_style_2_accent(id: &str) -> Option<&'static str> {
    Some(match id {
        "{69012ECD-51FC-41F1-AA8D-1B2483CD663E}" => "a:accent1",
        "{72833802-FEF1-4C79-8D5D-14CF1EAF98D9}" => "a:accent2",
        "{F2DE63D5-997A-4646-A377-4702673A728D}" => "a:accent3",
        "{17292A2E-F333-43FB-9621-5CBBE7FDCDCB}" => "a:accent4",
        "{5A111915-BE36-4E01-A7E5-04B1672EAD32}" => "a:accent5",
        "{912C8C85-51F0-491E-9774-3900AFEF0FD7}" => "a:accent6",
        _ => return None,
    })
}

/// PowerPoint の `a:tint` は線形の RGB で白へ寄せる（`t` が元の色の割合）。
fn tint_linear(c: Color, t: f32) -> Color {
    let f = |v: u8| {
        let s = f32::from(v) / 255.0;
        let lin = if s <= 0.040_45 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        };
        let lin = lin * t + 1.0 - t;
        let out = if lin <= 0.003_130_8 {
            lin * 12.92
        } else {
            1.055 * lin.powf(1.0 / 2.4) - 0.055
        };
        (out * 255.0).round() as u8
    };
    Color {
        r: f(c.r),
        g: f(c.g),
        b: f(c.b),
        ..c
    }
}

/// 図形・画像の線。`sp_prs` は近い順の `p:spPr`、無ければ様式（`p:style/a:lnRef`）。
fn outline(cc: &ColorCtx<'_>, sp_prs: &[&Element], style: Option<&Element>) -> Option<Line> {
    let style_ref = |n: &str| style.and_then(|s| s.child(n));
    let style_ln = || {
        let r = style_ref("a:lnRef")?;
        let s = cc.theme.format_style("a:lnStyleLst", r.attr_i64("idx")?)?;
        Some((s, r))
    };
    let mut line = sp_prs
        .iter()
        .filter_map(|p| p.child("a:ln"))
        .find_map(|ln| {
            let ph = style_ref("a:lnRef").and_then(|r| cc.color_in(r, None));
            cc.line(ln, ph)
        })
        .or_else(|| style_ln().and_then(|(s, r)| cc.line(s, cc.color_in(r, None))))
        .flatten();
    // 太さも色と別に継承する（色だけの `a:ln` は様式の太さ）
    let width = sp_prs
        .iter()
        .filter_map(|p| p.child("a:ln"))
        .find_map(|ln| ln.attr_i64("w"))
        .or_else(|| style_ln()?.0.attr_i64("w"));
    if let (Some(line), Some(w)) = (&mut line, width) {
        line.width = Emu(w);
    }
    // 線種は色と別に継承する（`a:ln` に線種だけがある場合もある）
    let dash = sp_prs
        .iter()
        .filter_map(|p| p.child("a:ln"))
        .find_map(color::dash_of);
    if let (Some(line), Some(dash)) = (&mut line, dash) {
        line.dash = dash;
    }
    line
}

fn arrow_end(e: &Element) -> Option<ArrowEnd> {
    let kind = match e.attr("type")? {
        "triangle" | "stealth" => ArrowKind::Triangle,
        "arrow" => ArrowKind::Open,
        "oval" => ArrowKind::Oval,
        "diamond" => ArrowKind::Diamond,
        _ => return None,
    };
    let size = |name| match e.attr(name) {
        Some("sm") => 2,
        Some("lg") => 5,
        _ => 3,
    };
    Some(ArrowEnd {
        kind,
        width: size("w"),
        length: size("len"),
    })
}
