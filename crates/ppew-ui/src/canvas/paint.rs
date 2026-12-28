//! `walk` の結果を GPUI のウィンドウに描く。
//!
//! ふつうのグリフは GPUI の `paint_glyph` で描く。GPUI はフォントをバイト列や番号では引けないので、
//! `DisplayList` のフォントデータを `TextSystem::add_fonts` で登録し、ファミリー名と太さで引き直す。
//! `paint_glyph` は可変フォントの軸・合成の太字・斜体（skew）・回転を受け取らないので、それらがある
//! ときは輪郭を読んで描く（`outline`、D-158）。
//! shortcut: 輪郭の無い文字（絵文字などのビットマップ）は `paint_glyph` に戻すので、回転・斜体は
//! 反映しない。回した絵文字が要る見本が出たら、画像として描く。

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use gpui::{
    App, Background, Bounds, ContentMask, FillOptions, FillRule, Font, FontStyle, FontWeight,
    GlyphId, Hsla, Image, ImageFormat, PathBuilder, PathStyle, Pixels, RenderImage, Rgba,
    TextSystem, TransformationMatrix, Window, linear_color_stop, linear_gradient, point, px, size,
};
use ppew_core::display_list::{
    Affine, Blob, DisplayItem, DisplayList, Glyph, ImageId, Paint, Path, PathEl, Point, Size,
};
use ppew_core::layout::bundled;
use ppew_core::model::Color;

use super::face::face_info;
use super::outline::{BOLD_WIDTH, Run, Style, TileCache, outline};
use super::thumb::{self, Copied, PhotoCopy};
use super::{Rect, Sink, State, apply, css_angle, fit, mul, scale_of, walk};

/// スライドの周りの余白（論理ピクセル）。
pub const MARGIN: f32 = 24.0;

/// 輪郭の文字をアトラスに載せる大きさの上限（1文字の高さ、画面のピクセル）。
/// これより大きい文字は数が少ないので、毎回パスで塗る。
const MAX_TILE_EM: f32 = 256.0;

/// GPUI で引けるフォント名（端末のものと、こちらで登録したもの）。
type Families = OnceLock<Mutex<HashSet<String>>>;

/// `TextSystem` はアプリに1つなので、窓をまたいで1つ持つ（端末に足したフォントが見えるのは次の起動から）。
static FAMILIES: Families = OnceLock::new();

/// 一覧を作るのは1回だけ。作っている途中で呼んだスレッドは終わるまで待つ。
fn families(cell: &Families, list: impl FnOnce() -> Vec<String>) -> &Mutex<HashSet<String>> {
    cell.get_or_init(|| Mutex::new(list().into_iter().collect()))
}

/// 端末のフォント名の一覧（M1 で約150ms）を作る。起動のときと読み込みの裏で呼び、
/// 最初の `PreparedSlide::new` が UI スレッドで作らずに済むようにする。済んでいればすぐ戻る。
// mutants: untested — GPUI の TextSystem が要る（待ち方は `families` でテスト済み）
pub fn prepare_fonts(ts: &TextSystem) {
    families(&FAMILIES, || ts.all_font_names());
}

/// 画面に出す準備ができた1枚。フォントの登録と画像の読み込み口を済ませてある。
pub struct PreparedSlide {
    pub list: DisplayList,
    images: Vec<Option<Arc<Image>>>,
    fonts: Vec<ResolvedFont>,
    tiles: Arc<Mutex<TileCache>>,
    meshes: Arc<Mutex<MeshCache>>,
    shown: Arc<Mutex<Shown>>,
    /// 写しを使わず、元の画像を描く（発表。前後の先読みが元の画像を復号するため）。
    original: bool,
}

#[derive(Clone)]
struct ResolvedFont {
    /// `paint_glyph` で使う番号。GPUI に登録できなければ `None`。
    gpui: Option<gpui::FontId>,
}

/// GPUI で描けない形式は `None`。
type CachedImage = Option<Arc<Image>>;

/// 復号して持っている画像（`release_*` が捨てる）。鍵は `Image` の番号。
#[derive(Default)]
struct Shown {
    /// 元の大きさ（復号したものは GPUI が持つ）。
    full: HashMap<u64, Arc<Image>>,
    /// (画像, 段) の、描ける形の写し。
    copies: HashMap<(u64, u32), (Arc<Image>, Arc<RenderImage>)>,
}

impl Shown {
    /// その画像の写しのうち一番大きいもの（作り直す間のつなぎ）。
    fn any(&self, id: u64) -> Option<Arc<RenderImage>> {
        self.copies
            .iter()
            .filter(|((i, _), _)| *i == id)
            .max_by_key(|((_, step), _)| *step)
            .map(|(_, (_, data))| data.clone())
    }

    fn lock(shown: &Mutex<Self>) -> std::sync::MutexGuard<'_, Self> {
        shown.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
type CachedFont = (Blob<u8>, ResolvedFont);

/// 覚えておく形の頂点の合計の上限（1頂点32バイトで約6MB）。超えたら全部捨てて、使う分から作り直す。
const MAX_VERTICES: usize = 200_000;

/// 三角形に分けた形を覚えておく所。分割は楕円1つで十数 µs、破線は数十 µs かかるので毎フレームやり直さない。
/// 鍵は形の中身と描き方なので、編集で `PreparedSlide` を作り直しても、変わらない形はそのまま使う。
#[derive(Default)]
struct MeshCache {
    /// 平行移動を除いて分割したもの（スクロールしても作り直さない）。
    meshes: HashMap<u64, Option<gpui::Path<Pixels>>>,
    vertices: usize,
}

impl MeshCache {
    /// `stroke` は線の太さ（画面）と破線（スライドの座標）。`None` は塗り。
    fn get(
        &mut self,
        path: &Path,
        transform: Affine,
        stroke: Option<(f32, &[f32])>,
    ) -> Option<gpui::Path<Pixels>> {
        let [a, b, c, d, e, f] = transform.0;
        let scale = scale_of(&transform);
        let mut h = DefaultHasher::new();
        [a, b, c, d].map(f32::to_bits).hash(&mut h);
        if let Some((width, dash)) = stroke {
            (width.to_bits(), dash.len()).hash(&mut h);
            dash.iter().for_each(|v| v.to_bits().hash(&mut h));
        }
        stroke.is_some().hash(&mut h);
        for el in &path.0 {
            let (kind, pts) = match *el {
                PathEl::MoveTo(p) => (0u8, [p; 3]),
                PathEl::LineTo(p) => (1, [p; 3]),
                PathEl::QuadTo(c, p) => (2, [c, p, p]),
                PathEl::CubicTo(c1, c2, p) => (3, [c1, c2, p]),
                PathEl::Close => (4, [Point::default(); 3]),
            };
            kind.hash(&mut h);
            pts.map(|p| [p.x.to_bits(), p.y.to_bits()]).hash(&mut h);
        }
        let key = h.finish();
        if !self.meshes.contains_key(&key) {
            let builder = match stroke {
                None => PathBuilder::fill(),
                Some((width, dash)) => {
                    let mut b = PathBuilder::stroke(px(width));
                    if !dash.is_empty() {
                        let dash: Vec<Pixels> = dash.iter().map(|d| px(d * scale)).collect();
                        b = b.dash_array(&dash);
                    }
                    b
                }
            };
            let st = State {
                transform: Affine([a, b, c, d, 0.0, 0.0]),
                clip: Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 0.0,
                    y1: 0.0,
                },
            };
            let mesh = build(path, &st, builder);
            if self.vertices >= MAX_VERTICES {
                self.meshes.clear();
                self.vertices = 0;
            }
            // 失敗や空の形も1と数え、数が際限なく増えないようにする。
            self.vertices += mesh.as_ref().map_or(1, |m| m.vertices.len().max(1));
            self.meshes.insert(key, mesh);
        }
        let mut mesh = self.meshes.get(&key)?.clone()?;
        let offset = point(px(e), px(f));
        for v in &mut mesh.vertices {
            v.xy_position += offset;
        }
        mesh.bounds.origin += offset;
        Some(mesh)
    }
}

/// 追加の同梱フォント（D-194）を GPUI に足す。それ以外の名前と、端末にある名前は何もしない。
// mutants: untested — GPUI の TextSystem が要る。手動確認待ち
pub fn ensure_font(family: &str, ts: &TextSystem) {
    static DONE: Mutex<Vec<&str>> = Mutex::new(Vec::new());
    let Some(name) = bundled::canonical(family) else {
        return;
    };
    let mut done = DONE.lock().unwrap_or_else(PoisonError::into_inner);
    if done.contains(&name) {
        return;
    }
    done.push(name);
    if ts.all_font_names().iter().any(|n| n == name) {
        return;
    }
    // GPUI は足したフォントを手放さないので、持ち主を残して借用で渡す。1つの名前につき1回だけ。
    let fonts = bundled::blobs(name)
        .into_iter()
        .map(|b| Cow::Borrowed(Box::leak(Box::new(b)).data()))
        .collect();
    // 足せなければ GPUI の代わりのフォントで描く。
    let _ = ts.add_fonts(fonts);
}

/// `DisplayList` のフォント（データの場所と番号）→ GPUI のフォント。ウィンドウで1つ持つ。
#[derive(Default)]
pub struct FontRegistry {
    /// 鍵は Blob の番号（使い回さない）。持っている Blob が自分だけになった行は捨てる。
    resolved: HashMap<(u64, u32), CachedFont>,
    tiles: Arc<Mutex<TileCache>>,
    meshes: Arc<Mutex<MeshCache>>,
    /// 資料モデルの画像（`Arc<[u8]>` の場所）→ GPUI の画像。編集のたびに同じ画像を写し・ハッシュし直さない。
    /// `Weak` が場所の使い回しを防ぐ。資料から消えた画像（強い参照 0）は次に足すときに捨てる。
    images: HashMap<usize, (Weak<[u8]>, CachedImage)>,
    shown: Arc<Mutex<Shown>>,
}

impl FontRegistry {
    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn resolve(&mut self, data: &Blob<u8>, index: u32, ts: &TextSystem) -> ResolvedFont {
        let key = (data.id(), index);
        if let Some((_, font)) = self.resolved.get(&key) {
            return font.clone();
        }
        self.resolved.retain(|_, (w, _)| w.strong_count() > 1);
        let gpui = face_info(data.data(), index).and_then(|info| {
            ensure_font(&info.family, ts);
            let mut families = families(&FAMILIES, || ts.all_font_names())
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            // 端末に同じ名前のフォントがあれば、それは parley が使ったのと同じファイル（同じ端末のフォント）。
            // 無いもの（同梱フォントなど）だけ登録する。登録できなければその文字は描かない。
            if !families.contains(&info.family) {
                // GPUI は足したフォントを手放さないので、持ち主を1つ残して借用で渡す（写しを作らない）。
                // 来るのは端末に無い名前（同梱フォント）だけなので、残る数は増えない。
                let kept: &'static Blob<u8> = Box::leak(Box::new(data.clone()));
                ts.add_fonts(vec![Cow::Borrowed(kept.data())]).ok()?;
                families.insert(info.family.clone());
            }
            Some(ts.resolve_font(&Font {
                family: info.family.into(),
                weight: FontWeight(info.weight as f32),
                style: if info.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                ..Font::default()
            }))
        });
        let font = ResolvedFont { gpui };
        self.resolved.insert(key, (data.clone(), font.clone()));
        font
    }

    /// 開いている `keep` に無い画像の、元の大きさの復号と大きい写しを捨てる（次に描くときに作り直す）。
    // mutants: untested — GPUI の Window と画像の読み込みが要る。手動確認待ち
    pub fn release_full(&self, keep: &PreparedSlide, window: &mut Window, cx: &mut App) {
        let kept = |id: u64| keep.images.iter().flatten().any(|k| k.id() == id);
        let mut shown = Shown::lock(&self.shown);
        shown.full.retain(|id, image| {
            if !kept(*id) {
                if let Some(data) = image.clone().get_render_image(window, cx) {
                    cx.drop_image(data, Some(window));
                }
                image.clone().remove_asset(cx);
            }
            kept(*id)
        });
        shown.copies.retain(|&(id, step), (image, data)| {
            let keep = step == thumb::LIST || kept(id);
            if !keep {
                cx.drop_image(data.clone(), Some(window));
                cx.remove_asset::<PhotoCopy>(&(image.clone(), step));
            }
            keep
        });
    }

    /// 見えている `keep` に無い一覧の写しは、圧縮した方だけ残す。
    // mutants: untested — GPUI の Window が要る。手動確認待ち
    pub fn release_thumbs(&self, keep: &[Arc<PreparedSlide>], window: &mut Window, cx: &mut App) {
        Shown::lock(&self.shown)
            .copies
            .retain(|&(id, step), (_, data)| {
                let kept = step != thumb::LIST
                    || keep
                        .iter()
                        .flat_map(|s| s.images.iter().flatten())
                        .any(|k| k.id() == id);
                if !kept {
                    cx.drop_image(data.clone(), Some(window));
                }
                kept
            });
    }

    /// 描画命令の画像を GPUI の画像にする（`PreparedSlide::new` と計測の bench-input が使う）。
    pub fn images(&mut self, list: &DisplayList) -> Vec<Option<Arc<Image>>> {
        list.images
            .iter()
            .map(|d| {
                let key = Arc::as_ptr(d) as *const u8 as usize;
                if let Some((_, image)) = self.images.get(&key) {
                    return image.clone();
                }
                self.images.retain(|_, (w, _)| w.strong_count() > 0);
                // 大きすぎる画像は GPUI に復号させない（描かない）。
                // EMF・WMF は `drawable` が描ける画像に替えるので、形式は替えた後の中身で見る。
                let image = ppew_core::image::drawable(d).and_then(|bytes| {
                    let f = image_format(&bytes)?;
                    Some(Arc::new(Image::from_bytes(f, bytes.into_owned())))
                });
                self.images.insert(key, (Arc::downgrade(d), image.clone()));
                image
            })
            .collect()
    }
}

impl PreparedSlide {
    /// 画像を縮小せずに描く（発表用）。
    pub fn original(mut self) -> Self {
        self.original = true;
        self
    }

    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    pub fn new(list: DisplayList, registry: &mut FontRegistry, ts: &TextSystem) -> Self {
        let fonts = list
            .fonts
            .iter()
            .map(|f| registry.resolve(&f.data, f.index, ts))
            .collect();
        let images = registry.images(&list);
        Self {
            list,
            images,
            fonts,
            tiles: registry.tiles.clone(),
            meshes: registry.meshes.clone(),
            shown: registry.shown.clone(),
            original: false,
        }
    }
}

/// 画像の形式を先頭のバイトで見分ける。GPUI で描けない形式（EMF・WMF など）は `None`。
pub fn image_format(d: &[u8]) -> Option<ImageFormat> {
    Some(match d {
        [0x89, b'P', b'N', b'G', ..] => ImageFormat::Png,
        [0xFF, 0xD8, 0xFF, ..] => ImageFormat::Jpeg,
        [b'G', b'I', b'F', b'8', ..] => ImageFormat::Gif,
        [b'B', b'M', ..] => ImageFormat::Bmp,
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => ImageFormat::Tiff,
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => ImageFormat::Webp,
        _ => return None,
    })
}

// mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
fn color(c: Color) -> Hsla {
    Rgba {
        r: c.r as f32 / 255.0,
        g: c.g as f32 / 255.0,
        b: c.b as f32 / 255.0,
        a: c.a as f32 / 255.0,
    }
    .into()
}

// mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
fn bounds(r: Rect) -> Bounds<Pixels> {
    Bounds {
        origin: point(px(r.x0), px(r.y0)),
        size: size(px(r.x1 - r.x0), px(r.y1 - r.y0)),
    }
}

/// スライドの白地の位置（論理ピクセル）。描けない大きさなら `None`。
pub fn slide_rect(list: &DisplayList, area: Bounds<Pixels>, margin: f32) -> Option<(Affine, Rect)> {
    let a = fit(
        list.size,
        area.size.width.into(),
        area.size.height.into(),
        margin,
    )?;
    let mut a = a.0;
    a[4] += f32::from(area.origin.x);
    a[5] += f32::from(area.origin.y);
    let base = Affine(a);
    let tl = apply(&base, Point::default());
    let br = apply(
        &base,
        Point {
            x: list.size.width,
            y: list.size.height,
        },
    );
    Some((
        base,
        Rect {
            x0: tl.x,
            y0: tl.y,
            x1: br.x,
            y1: br.y,
        },
    ))
}

/// 1枚を `area` の中央に、周りに `margin` 論理ピクセルを空けて描く（中央は `MARGIN`、サムネイルは小さく）。スライド自体の色はそのまま（地は白、PowerPoint と同じ）。
// mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
pub fn paint_slide(
    slide: &PreparedSlide,
    area: Bounds<Pixels>,
    margin: f32,
    window: &mut Window,
    cx: &mut App,
) {
    paint_layer(slide, area, margin, true, window, cx);
}

/// `paint_slide` と同じ位置に描く。`opaque` が偽なら白地を敷かない（発表で上に重ねる層）。
// mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
pub fn paint_layer(
    slide: &PreparedSlide,
    area: Bounds<Pixels>,
    margin: f32,
    opaque: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some((base, rect)) = slide_rect(&slide.list, area, margin) else {
        return;
    };
    // 画面の外のページは描かない（長い資料で、見えない文字まで絵にしない）。
    if !bounds(rect).intersects(&window.content_mask().bounds) {
        return;
    }
    if opaque {
        window.paint_quad(gpui::fill(bounds(rect), color(Color::WHITE)));
    }
    let mut sink = GpuiSink { slide, window, cx };
    walk(&slide.list, base, rect, &mut sink);
}

struct GpuiSink<'a> {
    slide: &'a PreparedSlide,
    window: &'a mut Window,
    cx: &'a mut App,
}

// mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
fn build(path: &Path, st: &State, mut b: PathBuilder) -> Option<gpui::Path<Pixels>> {
    let p = |q: Point| {
        let q = apply(&st.transform, q);
        point(px(q.x), px(q.y))
    };
    for el in &path.0 {
        match *el {
            PathEl::MoveTo(a) => b.move_to(p(a)),
            PathEl::LineTo(a) => b.line_to(p(a)),
            PathEl::QuadTo(c, a) => b.curve_to(p(a), p(c)),
            PathEl::CubicTo(c1, c2, a) => b.cubic_bezier_to(p(a), p(c1), p(c2)),
            PathEl::Close => b.close(),
        }
    }
    b.build().ok()
}

// mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
fn background(paint: &Paint, st: &State) -> Background {
    match paint {
        Paint::Solid(c) => color(*c).into(),
        // shortcut: GPUI のグラデーションは2色で、形の外接矩形いっぱいに掛かる。
        // 途中の色と始点・終点の位置は捨てる。3色以上の見本で崩れたら自前で塗り分ける。
        Paint::LinearGradient { start, end, stops } => {
            let first = stops.first().map_or(Color::BLACK, |s| s.1);
            let last = stops.last().map_or(first, |s| s.1);
            linear_gradient(
                css_angle(&st.transform, *start, *end),
                linear_color_stop(color(first), 0.0),
                linear_color_stop(color(last), 1.0),
            )
        }
    }
}

impl GpuiSink<'_> {
    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn shape(&mut self, path: &Path, paint: &Paint, stroke: Option<(f32, &[f32])>, st: &State) {
        let mesh = self
            .slide
            .meshes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(path, st.transform, stroke);
        if let Some(p) = mesh {
            let bg = background(paint, st);
            self.masked(st, |w, _| w.paint_path(p, bg));
        }
    }

    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn masked(&mut self, st: &State, f: impl FnOnce(&mut Window, &mut App)) {
        let cx = &mut *self.cx;
        self.window.with_content_mask(
            Some(ContentMask {
                bounds: bounds(st.clip),
            }),
            |w| f(w, cx),
        );
    }
}

impl Sink for GpuiSink<'_> {
    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn fill(&mut self, path: &Path, paint: &Paint, st: &State) {
        self.shape(path, paint, None, st);
    }

    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn stroke(&mut self, path: &Path, paint: &Paint, width: f32, dash: &[f32], st: &State) {
        // 細い線も消えないよう、画面で最低1ピクセルにする。
        let w = (width * scale_of(&st.transform)).max(1.0);
        self.shape(path, paint, Some((w, dash)), st);
    }

    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn image(&mut self, image: ImageId, origin: Point, sz: Size, st: &State) {
        let Some(Some(img)) = self.slide.images.get(image.0 as usize) else {
            return;
        };
        let img = img.clone();
        // shortcut: 画像は回転を反映せず、変換後の外接矩形に描く（GPUI の画像は軸に沿う）。
        let Some(r) = super::path_bounds(
            &st.transform,
            &Path(vec![
                PathEl::MoveTo(origin),
                PathEl::LineTo(Point {
                    x: origin.x + sz.width,
                    y: origin.y + sz.height,
                }),
            ]),
        ) else {
            return;
        };
        let visible = r.intersect(st.clip);
        if visible.is_empty() {
            return;
        }
        let shown = self.slide.shown.clone();
        let original = self.slide.original;
        self.masked(st, |w, cx| {
            let id = img.id();
            let need = (r.x1 - r.x0).max(r.y1 - r.y0) * w.scale_factor();
            // 読み込み（デコード）は裏で行い、終わったら描き直す。
            let data = match thumb::step(img.bytes(), need).filter(|_| !original) {
                Some(step) => {
                    let live = Shown::lock(&shown)
                        .copies
                        .get(&(id, step))
                        .map(|(_, data)| data.clone());
                    live.or_else(|| {
                        let copy = w.use_asset::<PhotoCopy>(&(img.clone(), step), cx);
                        let data = match copy.flatten()? {
                            Copied::Packed(packed) => thumb::unpack(&packed)?,
                            Copied::Ready(data) => data,
                        };
                        Shown::lock(&shown)
                            .copies
                            .insert((id, step), (img.clone(), data.clone()));
                        Some(data)
                    })
                    .or_else(|| Shown::lock(&shown).any(id))
                }
                None => {
                    Shown::lock(&shown).full.insert(id, img.clone());
                    let data = img.clone().use_render_image(w, cx);
                    data.or_else(|| Shown::lock(&shown).any(id))
                }
            };
            if let Some(data) = data {
                let _ = w.paint_image(
                    bounds(visible),
                    bounds(r),
                    Default::default(),
                    data,
                    0,
                    false,
                );
            }
        });
    }

    // mutants: untested — GPUI の Window／TextSystem が要る（ウィンドウなしでは描けない）。手動確認待ち
    fn glyphs(&mut self, item: &DisplayItem, st: &State) {
        let DisplayItem::Glyphs {
            font,
            size: font_size,
            color: c,
            origin,
            glyphs,
            variations,
            synthetic_bold,
            skew,
            ..
        } = item
        else {
            return;
        };
        let slide = self.slide;
        let (Some(resolved), Some(data)) = (
            slide.fonts.get(font.0 as usize),
            slide.list.fonts.get(font.0 as usize),
        ) else {
            return;
        };
        let fs = px(font_size * scale_of(&st.transform));
        if f32::from(fs) < 0.5 {
            return;
        }
        let c = color(*c);
        // 文字の原点を (0, 0) とする座標 → 画面。斜体は PDF と同じく、原点からの位置にも掛ける。
        let mut to_screen = mul(st.transform, Affine::translate(origin.x, origin.y));
        if let Some(deg) = skew {
            let k = -deg.to_radians().tan();
            to_screen = mul(to_screen, Affine([1.0, 0.0, k, 1.0, 0.0, 0.0]));
        }
        let at = |g: &Glyph| apply(&to_screen, Point { x: g.x, y: g.y });
        let native = |w: &mut Window, g: &Glyph| {
            if let Some(id) = resolved.gpui {
                let p = at(g);
                let _ = w.paint_glyph(point(px(p.x), px(p.y)), id, GlyphId(g.id), fs, c);
            }
        };
        if variations.is_empty() && !synthetic_bold && is_upright(&to_screen) {
            self.masked(st, |w, _| glyphs.iter().for_each(|g| native(w, g)));
            return;
        }

        let [a0, a1, a2, a3, ..] = to_screen.0;
        let em = [a0, a1, a2, a3].map(|v| v * font_size);
        let sf = self.window.scale_factor();
        if f32::from(fs) * sf > MAX_TILE_EM {
            self.masked(st, |w, _| {
                for g in glyphs {
                    let Some(path) = outline(data.data.data(), data.index, variations, g.id) else {
                        native(w, g);
                        continue;
                    };
                    let p = at(g);
                    let st = State {
                        transform: Affine([em[0], em[1], em[2], em[3], p.x, p.y]),
                        ..*st
                    };
                    // 可変フォントの輪郭は重なるので、既定の偶奇則では穴があく。
                    let nonzero = FillOptions::default().with_fill_rule(FillRule::NonZero);
                    let fill = PathBuilder::fill().with_style(PathStyle::Fill(nonzero));
                    let bold = synthetic_bold.then(|| PathBuilder::stroke(fs * BOLD_WIDTH));
                    for b in [Some(fill), bold].into_iter().flatten() {
                        if let Some(p) = build(&path, &st, b) {
                            w.paint_path(p, c);
                        }
                    }
                }
            });
            return;
        }

        let run = Run::new(Style {
            data: data.data.data(),
            index: data.index,
            font: data.data.id(),
            variations,
            bold: *synthetic_bold,
            matrix: em.map(|v| v * sf),
        });
        let mut tiles = slide.tiles.lock().unwrap_or_else(PoisonError::into_inner);
        self.masked(st, |w, cx| {
            let visible = w.content_mask().bounds;
            for g in glyphs {
                let p = at(g);
                let Some((tile, x, y)) = tiles.get(&run, g.id, p.x * sf, p.y * sf) else {
                    native(w, g);
                    continue;
                };
                let dp = |v: i32| px(v as f32 / sf);
                let b = Bounds {
                    origin: point(dp(x), dp(y)),
                    size: size(dp(tile.w), dp(tile.h)),
                };
                // 見えない文字まで絵にしない。
                if b.intersects(&visible) {
                    let unit = TransformationMatrix::unit();
                    let _ = w.paint_svg(b, tile.name.clone(), Some(&tile.svg), unit, c, cx);
                }
            }
        });
    }
}

/// `paint_glyph` で正しく出る変換か（回転・傾き・反転・縦横で違う拡大が無い）。
fn is_upright(a: &Affine) -> bool {
    let [a0, a1, a2, a3, ..] = a.0;
    let eps = a0 * 1e-4;
    a0 > 0.0 && a1.abs() <= eps && a2.abs() <= eps && (a0 - a3).abs() <= eps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_image_formats() {
        assert_eq!(
            image_format(&[0x89, b'P', b'N', b'G', 0x0d]),
            Some(ImageFormat::Png)
        );
        assert_eq!(
            image_format(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some(ImageFormat::Jpeg)
        );
        assert_eq!(
            image_format(b"RIFF\0\0\0\0WEBPVP8 "),
            Some(ImageFormat::Webp)
        );
        // EMF（先頭は 1）や空は描けない。
        assert_eq!(image_format(&[1, 0, 0, 0]), None);
        assert_eq!(image_format(&[]), None);
    }

    #[test]
    fn cached_mesh_matches_direct_build() {
        let p = |x, y| Point { x, y };
        let path = Path(vec![
            PathEl::MoveTo(p(0.0, 0.0)),
            PathEl::CubicTo(p(40.0, -20.0), p(80.0, 60.0), p(120.0, 30.0)),
            PathEl::LineTo(p(0.0, 90.0)),
            PathEl::Close,
        ]);
        let mut cache = MeshCache::default();
        for stroke in [None, Some((2.0, &[][..])), Some((2.0, &[6.0, 3.0][..]))] {
            // 2回目は覚えた形を、別の位置へ動かして返す。
            for (x, y) in [(10.0, 20.0), (300.5, -40.25)] {
                let transform = Affine([1.5, 0.0, 0.0, 1.5, x, y]);
                let builder = match stroke {
                    None => PathBuilder::fill(),
                    Some((w, [])) => PathBuilder::stroke(px(w)),
                    Some((w, dash)) => PathBuilder::stroke(px(w))
                        .dash_array(&dash.iter().map(|d| px(d * 1.5)).collect::<Vec<_>>()),
                };
                let st = State {
                    transform,
                    clip: Rect {
                        x0: 0.0,
                        y0: 0.0,
                        x1: 0.0,
                        y1: 0.0,
                    },
                };
                let want = build(&path, &st, builder).unwrap();
                let got = cache.get(&path, transform, stroke).unwrap();
                let near = |a: gpui::Point<Pixels>, b: gpui::Point<Pixels>| {
                    f32::from(a.x - b.x).abs() < 0.01 && f32::from(a.y - b.y).abs() < 0.01
                };
                assert_eq!(got.vertices.len(), want.vertices.len());
                assert!(near(got.bounds.origin, want.bounds.origin));
                for (g, w) in got.vertices.iter().zip(&want.vertices) {
                    assert!(near(g.xy_position, w.xy_position));
                }
            }
        }
        assert_eq!(cache.meshes.len(), 3, "位置だけ違えば作り直さない");
        cache.vertices = MAX_VERTICES;
        cache.get(&path, Affine::IDENTITY, None);
        assert_eq!(cache.meshes.len(), 1, "上限で捨てる");
    }

    #[test]
    fn upright_is_only_uniform_scale() {
        let up = |m: [f32; 4]| is_upright(&Affine([m[0], m[1], m[2], m[3], 5.0, 7.0]));
        assert!(up([1.5, 0.0, 0.0, 1.5]));
        assert!(up([1.5, 1e-7, -1e-7, 1.5]));
        assert!(!up([0.0, 1.0, -1.0, 0.0]), "回転");
        assert!(!up([1.0, 0.0, -0.2, 1.0]), "斜体");
        assert!(!up([-1.0, 0.0, 0.0, 1.0]), "左右反転");
        assert!(!up([-1.0, 0.0, 0.0, -1.0]), "180度");
        assert!(!up([1.0, 0.0, 0.0, 2.0]), "縦だけ拡大");
    }

    #[test]
    fn images_are_reused_until_dropped() {
        let png_bytes = |n: u8| -> Arc<[u8]> {
            let head = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01";
            [&head[..], &[n]].concat().into()
        };
        let png: Arc<[u8]> = png_bytes(1);
        let other: Arc<[u8]> = png_bytes(2);
        let list = |imgs: Vec<Arc<[u8]>>| DisplayList {
            images: imgs,
            ..DisplayList::default()
        };
        let mut reg = FontRegistry::default();
        let a = reg.images(&list(vec![png.clone(), other.clone()]));
        let b = reg.images(&list(vec![png.clone()]));
        let (Some(a0), Some(a1), Some(b0)) = (&a[0], &a[1], &b[0]) else {
            panic!("PNG が画像にならない");
        };
        assert!(Arc::ptr_eq(a0, b0), "同じ画像は作り直さない");
        assert_eq!(a1.bytes, other.to_vec());
        drop(other);
        let fresh: Arc<[u8]> = png_bytes(3);
        let c = reg.images(&list(vec![fresh.clone()]));
        assert_eq!(c[0].as_ref().map(|i| i.bytes.clone()), Some(fresh.to_vec()));
        assert_eq!(reg.images.len(), 2, "消えた画像は捨てる");
    }

    #[test]
    fn early_caller_waits_for_the_font_list() {
        let cell = Families::new();
        let (started, wait) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(|| {
                families(&cell, || {
                    started.send(()).ok();
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    vec!["A".into()]
                });
            });
            assert!(wait.recv().is_ok());
            // 作っている途中で呼んでも、空の一覧ではなく出来上がりを受け取る。作り直さない。
            let got = families(&cell, || vec!["B".into()]);
            let got = got.lock().unwrap_or_else(PoisonError::into_inner);
            assert_eq!(*got, HashSet::from(["A".to_string()]));
        });
    }
}
