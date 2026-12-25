//! RGBA を GPUI が読める BMP（32bit・上から下）にする。GPUI の画像は BGRA を使う。

use ppew_pdfcore::render::RenderedPage;

pub fn encode(page: &RenderedPage) -> Vec<u8> {
    let data = page.rgba.len() as u32;
    let mut out = Vec::with_capacity(54 + page.rgba.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + data).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(page.width as i32).to_le_bytes());
    out.extend_from_slice(&(-(page.height as i32)).to_le_bytes()); // 負＝上から下
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 4]); // 無圧縮
    out.extend_from_slice(&data.to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&page.rgba);
    // まとめて写してから R と B を入れ替える（1画素ずつ足すより速い）。
    for px in out[54..].as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    out
}
