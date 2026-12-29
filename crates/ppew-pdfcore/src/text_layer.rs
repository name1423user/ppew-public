//! OCR の結果を見えない文字の層（描画モード 3）としてページに追記保存で足す（PD-M1-8b、AC-018）。
//!
//! 見た目は変わらず、文字の検索・選択・コピーができるようになる。文字は同梱の Noto Sans JP の部分化フォント。
//! 各行は枠の幅に合う水平スケール（`Tz`）、枠の高さを文字サイズとして置く。
//! 限界（shortcut）: 回転したページ・MediaBox の原点が (0,0) でないページは `Unsupported`（7b と同じ。要るとき行列を足す）。
//! 縦書き・斜めの行は横書きの枠として置く。グリフの無い文字を含む行があると全体を断る（`NoGlyph`）。

use crate::font_embed::{append_font, embed_subset};
use crate::load::{Limit, Limits, OpenError, open_hayro};
use crate::render::page_geometry;
use crate::save::SaveError;

pub(crate) static FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSansJP-wght.ttf");

/// OCR が返した1行。座標はページの左上が原点・下向きが正・単位は pt。
#[derive(Debug, Clone, PartialEq)]
pub struct OcrLine {
    pub text: String,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

/// `data`（PDF）の `page`（0 始まり）に `lines` の見えない文字の層を足した新しいバイト列を返す。
/// 先頭の `data.len()` バイトは `data` と同じ。行数・文字数は `limits.max_text_lines`・`max_text_chars` まで。
/// 空白だけの行は飛ばす。枠が有限でない・幅か高さが 0 以下の行、足す行が1つも無いときは `Invalid`。
pub fn add_text_layer(
    data: &[u8],
    page: usize,
    lines: &[OcrLine],
    limits: &Limits,
) -> Result<Vec<u8>, SaveError> {
    let lines: Vec<&OcrLine> = lines.iter().filter(|l| !l.text.trim().is_empty()).collect();
    if lines.is_empty() {
        return Err(SaveError::Invalid);
    }
    if lines.len() > limits.max_text_lines {
        return Err(OpenError::TooLarge(Limit::TextLines).into());
    }
    let mut chars = 0usize;
    for l in &lines {
        let ok =
            [l.x0, l.y0, l.x1, l.y1].iter().all(|v| v.is_finite()) && l.x1 > l.x0 && l.y1 > l.y0;
        if !ok {
            return Err(SaveError::Invalid);
        }
        chars = chars.saturating_add(l.text.chars().count());
    }
    if chars > limits.max_text_chars {
        return Err(OpenError::TooLarge(Limit::TextChars).into());
    }
    // 行の座標は描いた画像の向き（回転と切り抜きの後）なので、同じ形を描画側に聞く。
    let pdf = open_hayro(data.to_vec(), "", limits)?;
    if page >= pdf.pages().len() {
        return Err(SaveError::NoPage);
    }
    let g = page_geometry(&pdf, page)?;
    let [ox, oy] = g.origin;
    let (w, h) = (f64::from(g.width), f64::from(g.height));
    let (ox, oy) = (f64::from(ox), f64::from(oy));
    // 表示の向き（左下原点）→ 用紙の座標。
    let (cm, height) = match g.rotation {
        90 => ([0, 1, -1, 0].map(f64::from), w),
        180 => ([-1, 0, 0, -1].map(f64::from), h),
        270 => ([0, -1, 1, 0].map(f64::from), w),
        _ => ([1, 0, 0, 1].map(f64::from), h),
    };
    let (e, f) = match g.rotation {
        90 => (ox + w, oy),
        180 => (ox + w, oy + h),
        270 => (ox, oy + h),
        _ => (ox, oy),
    };
    let all: String = lines.iter().map(|l| l.text.as_str()).collect();
    let font = embed_subset(FONT, "NotoSansJP-Regular", &all)?;
    let [a, b, c, d] = cm;
    let mut content = format!("q {a} {b} {c} {d} {e} {f} cm 3 Tr BT\n");
    for l in &lines {
        let size = l.y1 - l.y0;
        let natural: i64 = l
            .text
            .chars()
            .map(|c| font.advance(c).unwrap_or(1000))
            .sum();
        let scale = (l.x1 - l.x0) / (natural as f64 * size / 1000.0) * 100.0;
        // 0 幅（送り幅 0 だけの行）は Tz を 100 のままにする。
        let scale = if scale.is_finite() { scale } else { 100.0 };
        let y = height - l.y1 + 0.2 * size;
        content += &format!(
            "/{} {size} Tf {scale} Tz 1 0 0 1 {} {y} Tm {}\n",
            font.resource_name(),
            l.x0,
            font.show(&l.text)?
        );
    }
    content += "ET Q\n";
    append_font(data, page, &font, content.as_bytes(), limits)
}
