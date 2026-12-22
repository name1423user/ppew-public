//! `paint_glyph` で正しく出ない文字（可変フォントの軸・合成の太字・斜体・回転）を、輪郭の SVG にする。
//!
//! GPUI は SVG を「名前と大きさ」でアトラスに1度だけ載せる。1文字ぶんを、画面のピクセルにそろえた
//! 整数の大きさのタイルにし、1ピクセル未満の位置は輪郭の側に焼き込むので、にじみも位置のずれも出ない。

use std::collections::HashMap;
use std::fmt::Write;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use gpui::SharedString;
use ppew_core::display_list::{Affine, Path, PathEl, Point};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};

use super::{apply, path_bounds, scale_of};

/// 合成の太字の線の幅（文字の大きさ1あたり）。PDF（`ppew_core::pdf`）と同じ。
pub(super) const BOLD_WIDTH: f32 = 0.03;
/// 1ピクセルを何段に分けて位置を合わせるか（GPUI の `SUBPIXEL_VARIANTS_X` と同じ）。
const STEPS: f32 = 4.0;
/// 覚えておくタイルの数の上限（1つ約 1〜3KB）。超えたら全部捨てて、使う分から作り直す。
const MAX_TILES: usize = 8192;
/// タイルの1辺の上限（ピクセル）。壊れたフォントの大きすぎる座標を弾く。
const MAX_SIDE: f32 = 2048.0;

struct Pen {
    path: Vec<PathEl>,
    /// フォントの単位 → 文字の大きさ1あたり。
    scale: f32,
}

impl Pen {
    /// フォントは上向き、`DisplayList` は下向きが正。
    fn at(&self, x: f32, y: f32) -> Point {
        Point {
            x: x * self.scale,
            y: -y * self.scale,
        }
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.push(PathEl::MoveTo(self.at(x, y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.push(PathEl::LineTo(self.at(x, y)));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.path
            .push(PathEl::QuadTo(self.at(cx, cy), self.at(x, y)));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.path.push(PathEl::CubicTo(
            self.at(cx0, cy0),
            self.at(cx1, cy1),
            self.at(x, y),
        ));
    }
    fn close(&mut self) {
        self.path.push(PathEl::Close);
    }
}

/// 文字の輪郭（文字の大きさ1あたり、下向きが正）。壊れたフォントや、輪郭の無い文字（空白・ビットマップ）は `None`。
pub(super) fn outline(
    data: &[u8],
    index: u32,
    variations: &[([u8; 4], f32)],
    glyph: u32,
) -> Option<Path> {
    let font = FontRef::from_index(data, index).ok()?;
    let location = font
        .axes()
        .location(variations.iter().map(|(t, v)| (Tag::new(t), *v)));
    let upem = font
        .metrics(Size::unscaled(), LocationRef::default())
        .units_per_em;
    if upem == 0 {
        return None;
    }
    let mut pen = Pen {
        path: Vec::new(),
        scale: 1.0 / f32::from(upem),
    };
    font.outline_glyphs()
        .get(GlyphId::new(glyph))?
        .draw(
            DrawSettings::unhinted(Size::unscaled(), &location),
            &mut pen,
        )
        .ok()?;
    (!pen.path.is_empty()).then_some(Path(pen.path))
}

/// 1つの `Glyphs` に共通の描き方。
pub(super) struct Style<'a> {
    pub data: &'a [u8],
    pub index: u32,
    /// フォントの中身から作った番号。アトラスの名前に使うので、場所（ポインタ）では代わりにならない。
    pub font: u64,
    pub variations: &'a [([u8; 4], f32)],
    pub bold: bool,
    /// 文字の大きさ1あたり → 画面のピクセル（平行移動を除く4つ）。
    pub matrix: [f32; 4],
}

/// 1文字ぶんの絵。`x`・`y` は文字の原点（整数のピクセル）からの左上の位置。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tile {
    pub name: SharedString,
    pub svg: Arc<[u8]>,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// 描き方・文字の番号・1ピクセル未満の位置（横・縦）。
type Key = (u64, u32, u8, u8);

/// 作ったタイルを覚えておく所。輪郭が取れない文字は `None` を覚える。
#[derive(Default)]
pub(super) struct TileCache {
    tiles: HashMap<Key, Option<Tile>>,
}

/// 浮動小数の誤差で別のタイルにならないよう、変換を 1/16 ピクセルに丸める。
fn round_matrix(m: [f32; 4]) -> [f32; 4] {
    m.map(|v| (v * 16.0).round() / 16.0)
}

/// 位置を整数のピクセルと端数の段に分ける。丸め方は GPUI の `paint_glyph` と同じ（0 に近い方）。
fn split(v: f32, steps: f32) -> (i32, u8) {
    let v = v * steps;
    let q = (v.abs() - 0.5).ceil().copysign(v);
    let whole = (q / steps).floor();
    (whole as i32, ((q - whole * steps) * (STEPS / steps)) as u8)
}

/// 描き方1つぶんの、丸めた変換と名前。
pub(super) struct Run<'a> {
    style: Style<'a>,
    id: u64,
}

impl<'a> Run<'a> {
    pub(super) fn new(mut style: Style<'a>) -> Self {
        style.matrix = round_matrix(style.matrix);
        let mut h = DefaultHasher::new();
        (style.font, style.index, style.bold).hash(&mut h);
        for (tag, v) in style.variations {
            (tag, v.to_bits()).hash(&mut h);
        }
        // -0.0 と 0.0 を同じにする。
        style.matrix.map(|v| (v + 0.0).to_bits()).hash(&mut h);
        Self {
            style,
            id: h.finish(),
        }
    }
}

impl TileCache {
    /// 画面のピクセル `(x, y)` に原点を置く文字のタイルと、その左上の位置。
    pub(super) fn get(
        &mut self,
        run: &Run<'_>,
        glyph: u32,
        x: f32,
        y: f32,
    ) -> Option<(&Tile, i32, i32)> {
        let (ix, sx) = split(x, STEPS);
        // 横書きの行は縦を整数にそろえる（`paint_glyph` と同じ）。回転した行はどちらも細かく合わせる。
        let level = run.style.matrix[1] == 0.0;
        let (iy, sy) = split(y, if level { 1.0 } else { STEPS });
        let key = (run.id, glyph, sx, sy);
        if self.tiles.len() >= MAX_TILES && !self.tiles.contains_key(&key) {
            self.tiles.clear();
        }
        let tile = self
            .tiles
            .entry(key)
            .or_insert_with(|| make_tile(run, key))
            .as_ref()?;
        Some((tile, ix.saturating_add(tile.x), iy.saturating_add(tile.y)))
    }
}

fn make_tile(run: &Run<'_>, key: Key) -> Option<Tile> {
    let s = &run.style;
    let (id, glyph, sx, sy) = key;
    let path = outline(s.data, s.index, s.variations, glyph)?;
    let [a, b, c, d] = s.matrix;
    let to_px = Affine([a, b, c, d, f32::from(sx) / STEPS, f32::from(sy) / STEPS]);
    let stroke = if s.bold {
        BOLD_WIDTH * scale_of(&to_px)
    } else {
        0.0
    };
    // 角の尖り（SVG の既定の miter の上限 4）まで入る余白。
    let pad = stroke / 2.0 * 4.0;
    let r = path_bounds(&to_px, &path)?;
    let (x0, y0) = ((r.x0 - pad).floor(), (r.y0 - pad).floor());
    let (w, h) = ((r.x1 + pad).ceil() - x0, (r.y1 + pad).ceil() - y0);
    // 幅の無い輪郭と NaN もここで弾く。
    if !((1.0..=MAX_SIDE).contains(&w) && (1.0..=MAX_SIDE).contains(&h)) {
        return None;
    }
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="{x0} {y0} {w} {h}"><path stroke="black" stroke-width="{stroke}" d=""#
    );
    let p = |q: Point| {
        let q = apply(&to_px, q);
        format!("{:.3} {:.3}", q.x, q.y)
    };
    for el in &path.0 {
        // String への書き込みは失敗しない。
        let _ = match *el {
            PathEl::MoveTo(q) => write!(svg, "M{}", p(q)),
            PathEl::LineTo(q) => write!(svg, "L{}", p(q)),
            PathEl::QuadTo(c, q) => write!(svg, "Q{} {}", p(c), p(q)),
            PathEl::CubicTo(c1, c2, q) => write!(svg, "C{} {} {}", p(c1), p(c2), p(q)),
            PathEl::Close => write!(svg, "Z"),
        };
    }
    svg.push_str(r#""/></svg>"#);
    Some(Tile {
        name: format!("ppew-glyph/{id:016x}/{glyph}/{sx}{sy}").into(),
        svg: svg.into_bytes().into(),
        x: x0 as i32,
        y: y0 as i32,
        w: w as i32,
        h: h as i32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    static BUNDLED: &[u8] = include_bytes!("../../../../assets/fonts/NotoSansJP-wght.ttf");

    fn glyph(c: char) -> u32 {
        let font = FontRef::new(BUNDLED).unwrap();
        font.charmap().map(c).unwrap().to_u32()
    }

    fn style(variations: &[([u8; 4], f32)], matrix: [f32; 4]) -> Style<'_> {
        Style {
            data: BUNDLED,
            index: 0,
            font: 1,
            variations,
            bold: false,
            matrix,
        }
    }

    const REGULAR: &[([u8; 4], f32)] = &[(*b"wght", 400.0)];
    const UPRIGHT: [f32; 4] = [20.0, 0.0, 0.0, 20.0];

    #[test]
    fn weight_changes_the_outline() {
        let g = glyph('字');
        let at = |v: &[([u8; 4], f32)]| outline(BUNDLED, 0, v, g).unwrap();
        let (thin, regular, bold) = (at(&[]), at(REGULAR), at(&[(*b"wght", 700.0)]));
        assert_ne!(thin, regular);
        assert_ne!(regular, bold);
        assert_ne!(thin, bold);
    }

    #[test]
    fn missing_or_broken_outline_is_none() {
        assert_eq!(outline(&[], 0, REGULAR, 1), None);
        assert_eq!(outline(b"broken font data", 0, REGULAR, 1), None);
        assert_eq!(outline(&BUNDLED[..4096], 0, REGULAR, 1), None);
        assert_eq!(outline(BUNDLED, 9, REGULAR, 1), None);
        assert_eq!(outline(BUNDLED, 0, REGULAR, u32::MAX), None);
        assert_eq!(outline(BUNDLED, 0, REGULAR, glyph(' ')), None);
    }

    #[test]
    fn split_matches_paint_glyph_and_handles_negative() {
        assert_eq!(split(10.0, 4.0), (10, 0));
        assert_eq!(split(10.3, 4.0), (10, 1));
        assert_eq!(split(10.95, 4.0), (11, 0));
        assert_eq!(split(-0.3, 4.0), (-1, 3));
        // 縦は整数だけ。ちょうど半分は 0 に近い方。
        assert_eq!(split(10.5, 1.0), (10, 0));
        assert_eq!(split(10.6, 1.0), (11, 0));
    }

    #[test]
    fn tile_follows_position_and_ignores_float_noise() {
        let g = glyph('字');
        let mut cache = TileCache::default();
        let run = Run::new(style(REGULAR, UPRIGHT));
        let (tile, x, y) = cache.get(&run, g, 100.0, 50.0).unwrap();
        let tile = tile.clone();
        // 20px の漢字は基線の上に約1文字ぶん。
        assert!((15..=22).contains(&tile.w) && (15..=22).contains(&tile.h));
        assert!(
            (100..=103).contains(&x) && (30..=36).contains(&y),
            "{x} {y}"
        );
        // 同じ端数なら同じ絵を、ちょうど動いた分だけずらす。
        let noisy = Run::new(style(REGULAR, [20.001, 0.0, -0.0, 19.999]));
        let (moved, mx, my) = cache.get(&noisy, g, 107.0, 47.0).unwrap();
        assert_eq!((moved, mx, my), (&tile, x + 7, y - 3));
        // 太さ・位置の端数・回転が違えば別の名前（アトラスで混ざらない）。
        let heavy = [(*b"wght", 700.0)];
        let bold = Run::new(style(&heavy, UPRIGHT));
        let turned = Run::new(style(REGULAR, [0.0, 20.0, -20.0, 0.0]));
        for (r, x) in [(&run, 100.25), (&bold, 100.0), (&turned, 100.0)] {
            assert_ne!(cache.get(r, g, x, 50.0).unwrap().0.name, tile.name);
        }
        // 90度回すと、基線の右側に出る。
        let (_, tx, _) = cache.get(&turned, g, 100.0, 50.0).unwrap();
        assert!((96..=104).contains(&tx), "{tx}");
    }

    #[test]
    fn synthetic_bold_widens_the_tile() {
        let g = glyph('一');
        let mut cache = TileCache::default();
        let big = [100.0, 0.0, 0.0, 100.0];
        let plain = Run::new(style(REGULAR, big));
        let bold = Run::new(Style {
            bold: true,
            ..style(REGULAR, big)
        });
        let h = cache.get(&plain, g, 0.0, 0.0).unwrap().0.h;
        assert!(cache.get(&bold, g, 0.0, 0.0).unwrap().0.h > h);
    }

    #[test]
    fn cache_is_bounded() {
        let mut cache = TileCache::default();
        let run = Run::new(style(REGULAR, UPRIGHT));
        // 無い番号も `None` として数える。
        let first = u32::MAX - MAX_TILES as u32;
        for i in 0..MAX_TILES as u32 {
            cache.get(&run, first + i, 0.0, 0.0);
        }
        assert_eq!(cache.tiles.len(), MAX_TILES);
        cache.get(&run, first, 0.0, 0.0);
        assert_eq!(cache.tiles.len(), MAX_TILES, "覚えている文字では捨てない");
        cache.get(&run, glyph('字'), 0.0, 0.0);
        assert_eq!(cache.tiles.len(), 1);
    }
}
