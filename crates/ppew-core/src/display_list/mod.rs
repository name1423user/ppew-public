//! 描画命令の一覧（`DisplayList`）。配置済みの内容を、画面（GPUI）と PDF（krilla）の両方に出せる形にしたもの。
//!
//! - 単位はポイント（1/72 インチ）、原点はスライドの左上、y は下向き。
//! - 文字は配置済みのグリフ（ID と位置）で持つ。出力側で配置し直さない（Mac・Windows・PDF で改行をそろえる）。
//! - フォントと画像は一覧の中で番号で参照し、データは `Arc` で共有する。

use std::sync::Arc;

use crate::model::Color;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

/// 2次元のアフィン変換 `[a, b, c, d, e, f]`（x' = a·x + c·y + e、y' = b·x + d·y + f）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine(pub [f32; 6]);

impl Affine {
    pub const IDENTITY: Affine = Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn translate(x: f32, y: f32) -> Self {
        Affine([1.0, 0.0, 0.0, 1.0, x, y])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathEl {
    MoveTo(Point),
    LineTo(Point),
    QuadTo(Point, Point),
    CubicTo(Point, Point, Point),
    Close,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path(pub Vec<PathEl>);

#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Solid(Color),
    /// 始点・終点と、位置（0〜1）と色の組。
    LinearGradient {
        start: Point,
        end: Point,
        stops: Vec<(f32, Color)>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageId(pub u32);

/// フォントの中身の持ち主。複製しても中身（端末のフォントはメモリマップ）は写さない。
pub use parley::fontique::Blob;

/// フォントのデータ（ファイルの中身と、コレクション内の番号）。
#[derive(Clone, Debug)]
pub struct FontData {
    pub data: Blob<u8>,
    pub index: u32,
}

/// 配置済みのグリフ。位置は `Glyphs::origin` からの相対。
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub advance: f32,
    /// `Glyphs::text` の中でこのグリフが表すバイト範囲（PDF の文字の検索・コピー用）。
    pub text_range: std::ops::Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DisplayItem {
    /// 今の変換に掛け合わせる（入れ子）。対応する `Pop` で1つ前の変換に戻る。
    PushTransform(Affine),
    /// 今の切り抜きと重ねる（入れ子）。対応する `Pop` で戻る。
    PushClip(Path),
    /// 直前の `PushTransform` / `PushClip` を1つ戻す。
    Pop,
    Fill {
        path: Path,
        paint: Paint,
    },
    Stroke {
        path: Path,
        paint: Paint,
        width: f32,
    },
    /// 破線・点線の線。`dash` は線と隙間の長さ（ポイント）の繰り返し。
    DashedStroke {
        path: Path,
        paint: Paint,
        width: f32,
        dash: Vec<f32>,
    },
    Image {
        image: ImageId,
        origin: Point,
        size: Size,
    },
    Glyphs {
        font: FontId,
        size: f32,
        color: Color,
        origin: Point,
        text: String,
        glyphs: Vec<Glyph>,
        /// 可変フォントの軸の値（例 `wght` = 700）。軸のタグは4バイト。
        variations: Vec<([u8; 4], f32)>,
        /// 合成の太字（フォントに太字が無いとき、輪郭を太らせる）。
        synthetic_bold: bool,
        /// 合成の斜体の傾き（度）。
        skew: Option<f32>,
    },
    /// 検索の当たりの強調（M6、AC-033）。今の変換の中の矩形を `color`（半透明でよい）で塗る。
    /// 画面だけに出す。PDF には出さない。
    Highlight {
        origin: Point,
        size: Size,
        color: Color,
    },
}

/// 1枚のスライドの描画命令。
#[derive(Clone, Debug, Default)]
pub struct DisplayList {
    pub size: Size,
    pub items: Vec<DisplayItem>,
    pub fonts: Vec<FontData>,
    pub images: Vec<Arc<[u8]>>,
}
