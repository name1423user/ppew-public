//! 写真は、画面に出るピクセル数に合わせて縮小した写しを描く。元の大きさの復号はメモリを食う
//! （4000×3000 で約48MB、GPU の分も同じだけ）。大きさは段（320, 640, …）で決めるので、
//! 窓や拡大率の少しの変化では作り直さず、作り直す間は今ある写しを伸び縮みさせて出す。
//! 一覧の段の写しは圧縮して持ち、見えている間だけ広げる。

use std::io::Cursor;
use std::sync::{Arc, Mutex, PoisonError};

use gpui::{App, Asset, Image, RenderImage};
use image::{DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, RgbaImage};

/// 一番小さい段の長辺（画面のピクセル）。スライド一覧の1枚（約150×2）に合わせる。
pub(super) const LIST: u32 = 320;

/// 長辺 `need` ピクセルで描くときに使う写しの段。元が段の1.25倍以下なら、得が小さいので元を使う（`None`）。
pub(super) fn step(bytes: &[u8], need: f32) -> Option<u32> {
    let (w, h) = ppew_core::image::image_pixels(bytes)?;
    let mut step = LIST;
    while (step as f32) < need && step < w.max(h) {
        step *= 2;
    }
    (u64::from(w.max(h)) * 4 > u64::from(step) * 5).then_some(step)
}

/// 長辺 `edge` に縮小する。向き（EXIF）は GPUI の復号と同じく反映する。
fn shrink(bytes: &[u8], edge: u32) -> Option<RgbaImage> {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut full = DynamicImage::from_decoder(decoder).ok()?;
    full.apply_orientation(orientation);
    Some(full.thumbnail(edge, edge).into_rgba8())
}

/// GPUI が描く形（BGRA）にする。
fn render_image(mut rgba: RgbaImage) -> Arc<RenderImage> {
    rgba.as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|p| p.swap(0, 2));
    Arc::new(RenderImage::new(vec![Frame::new(rgba)]))
}

/// 圧縮する。透明な所があれば PNG、無ければ JPEG。
fn pack(small: RgbaImage) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let writer = &mut Cursor::new(&mut out);
    if small.pixels().any(|p| p.0[3] < 255) {
        small.write_to(writer, ImageFormat::Png).ok()?;
    } else {
        DynamicImage::from(small)
            .into_rgb8()
            .write_to(writer, ImageFormat::Jpeg)
            .ok()?;
    }
    Some(out)
}

/// 圧縮した写しを広げる。小さいので描画の中で行える（1枚約1ms）。
pub(super) fn unpack(packed: &[u8]) -> Option<Arc<RenderImage>> {
    Some(render_image(
        image::load_from_memory(packed).ok()?.into_rgba8(),
    ))
}

#[derive(Clone)]
pub(super) enum Copied {
    /// 一覧の段。
    Packed(Arc<[u8]>),
    /// それより大きい段。見えているものだけなので圧縮しない。
    Ready(Arc<RenderImage>),
}

/// (元の画像, 段) の写し。
/// shortcut: 圧縮した写しは閉じるまで残る（1枚数十KB）。何千枚も開き替えるなら、捨てる所を足す。
pub(super) struct PhotoCopy;

impl Asset for PhotoCopy {
    type Source = (Arc<Image>, u32);
    type Output = Option<Copied>;

    // mutants: untested — GPUI の App が要る（中身の `shrink`・`pack` はテスト済み）
    #[allow(clippy::manual_async_fn)] // 返す型は `Asset` の宣言に合わせる
    fn load(
        (source, edge): Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            if edge > LIST {
                return Some(Copied::Ready(render_image(shrink(source.bytes(), edge)?)));
            }
            // 一覧の分は、元の大きさの復号を同時に何枚も持たない（開いた直後の山を低くする）。
            static ONE: Mutex<()> = Mutex::new(());
            let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
            Some(Copied::Packed(pack(shrink(source.bytes(), edge)?)?.into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{pack, shrink, step, unpack};
    use std::io::Cursor;

    fn png(alpha: u8) -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbaImage::from_pixel(2000, 1000, image::Rgba([200, 20, 30, alpha]))
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn large_photo_is_shrunk_and_packed() {
        let opaque = pack(shrink(&png(255), 320).unwrap()).unwrap();
        assert!(opaque.starts_with(&[0xFF, 0xD8]), "透明が無ければ JPEG");
        let small = unpack(&opaque).unwrap();
        assert_eq!(small.size(0).width.0, 320);
        assert_eq!(small.size(0).height.0, 160);
        let bgra = &small.as_bytes(0).unwrap()[..4];
        assert!(bgra[0] < 60 && bgra[2] > 180, "BGRA の並び: {bgra:?}");
        let clear = pack(shrink(&png(128), 320).unwrap()).unwrap();
        assert!(clear.starts_with(&[0x89, b'P']));
    }

    #[test]
    fn steps() {
        let png = png(255);
        assert_eq!(step(&png, 100.0), Some(320));
        assert_eq!(step(&png, 320.0), Some(320));
        assert_eq!(step(&png, 321.0), Some(640));
        assert_eq!(step(&png, 1280.0), Some(1280));
        assert_eq!(step(&png, 1281.0), None, "拡大したら元を使う");
    }
}
