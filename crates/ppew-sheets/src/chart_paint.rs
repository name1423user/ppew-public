//! 表の上のグラフを GPUI のウィンドウに描く（SH-M4-1f）。位置・変換・控えの決まりは
//! chart_render（ウィンドウなしでテスト済み）。描く中身は Slides と共用の `ppew_ui::canvas`（D-053）。

use gpui::{App, Bounds, ContentMask, Pixels, Window, point, px, size};
use ppew_ui::canvas::paint::{PreparedSlide, paint_layer};

use crate::chart_render::{Placed, Rect};

pub use ppew_ui::canvas::paint::FontRegistry;
/// 画面に出す準備ができたグラフ（フォントを GPUI に登録済み）。
pub type Prepared = PreparedSlide;

// mutants: untested — 矩形を GPUI の型に写すだけ
fn bounds(r: Rect, origin: (f32, f32)) -> Bounds<Pixels> {
    Bounds {
        origin: point(px(origin.0 + r.x), px(origin.1 + r.y)),
        size: size(px(r.w), px(r.h)),
    }
}

/// 1つのグラフを描く（`opaque` は白地を敷くか。写真は敷かない）。`origin` は表の左上のウィンドウ内座標。`Placed::clip` の外は描かない。
/// 描画命令の大きさは枠をポイントにしたもの（chart_render::build_view）なので、余白 0 で枠いっぱいに収まる。
// mutants: untested — GPUI の Window に描くだけ（ウィンドウなしでは描けない）。位置・切り抜きは chart_render でテスト済み
pub fn paint(
    chart: &Prepared,
    at: Placed,
    opaque: bool,
    origin: (f32, f32),
    window: &mut Window,
    cx: &mut App,
) {
    let mask = ContentMask {
        bounds: bounds(at.clip, origin),
    };
    // with_content_mask は今の切り抜きと重ねる（内側の命令ごとの切り抜きも外へ出ない）。
    window.with_content_mask(Some(mask), |w| {
        paint_layer(chart, bounds(at.rect, origin), 0.0, opaque, w, cx)
    });
}
