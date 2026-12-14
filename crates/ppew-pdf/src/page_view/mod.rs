//! ファイルを開いて1ページ目を表示する（PD-M1-2c）。描くのは ppew-pdfcore。ここは結果を GPUI に渡すだけ。
//! 読み込みと描画は裏のスレッドで行い、入力を止めない。リンク・JavaScript は扱わない。

mod bmp;

use std::path::Path;
use std::sync::Arc;

use ppew_pdfcore::load::{Limits, OpenError, open_hayro, open_lopdf};
use ppew_pdfcore::outline::{OutlineItem, OutlineOptions, outline as read_outline};
use ppew_pdfcore::render::{RenderedPage, page_size, render_page};
use ppew_pdfcore::search::{SearchHit, SearchOptions, search as search_pdf};

/// 開けなかったときの文言（SPEC AC-025）。理由に資料の文字を入れない。
pub const OPEN_ERROR_TEXT: &str = "このファイルは開けません";
pub const PASSWORD_TEXT: &str = "パスワードが要るファイルです（まだ対応していません）";

/// 画面に出す1ページ分（BMP にした画像）。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)] // pdf-bench-open と試験が使う
pub struct FirstPage {
    pub width: u32,
    pub height: u32,
    pub bmp: Vec<u8>,
}

/// 1ページ目の表示倍率（画面で 1.5 倍＝約 144 dpi）。
const SCALE: f32 = 1.5;

/// PDF のバイト列から1ページ目を描く。
#[allow(dead_code)] // pdf-bench-open と試験が使う
pub fn first_page(data: Vec<u8>) -> Result<FirstPage, OpenError> {
    let limits = Limits::default();
    let pdf = open_hayro(data, "", &limits)?;
    let page = render_page(&pdf, 0, SCALE, &limits)?;
    Ok(FirstPage {
        width: page.width,
        height: page.height,
        bmp: bmp::encode(&page),
    })
}

/// ファイルを読んで1ページ目を描く。失敗は画面に出す文言にする。
#[allow(dead_code)] // pdf-bench-open と試験が使う
pub fn open_first_page(path: &Path) -> Result<FirstPage, &'static str> {
    let limits = Limits::default();
    // 巨大なファイルは読む前に断る。
    let len = std::fs::metadata(path).map_err(|_| OPEN_ERROR_TEXT)?.len();
    if len > limits.max_input_bytes as u64 {
        return Err(OPEN_ERROR_TEXT);
    }
    let data = std::fs::read(path).map_err(|_| OPEN_ERROR_TEXT)?;
    first_page(data).map_err(|e| match e {
        OpenError::Password => PASSWORD_TEXT,
        _ => OPEN_ERROR_TEXT,
    })
}

#[allow(unused_imports)] // main だけが使う
pub use bmp::encode as to_bmp;

/// 1ページを描く関数（裏のスレッドから呼ぶ）。倍率はページを pt から画素にする比。
pub type RenderFn = dyn Fn(usize, f32) -> Result<RenderedPage, OpenError> + Send + Sync;

/// 全文検索（語・大文字小文字を区別するか）。裏のスレッドから呼ぶ。
pub type SearchFn = dyn Fn(&str, bool) -> Result<Vec<SearchHit>, OpenError> + Send + Sync;
/// しおりを読む。裏のスレッドから呼ぶ。
pub type OutlineFn = dyn Fn() -> Result<Vec<OutlineItem>, OpenError> + Send + Sync;

/// 開いた文書: 各ページの大きさ（pt）と、描く・検索する・しおりを読む関数。
#[derive(Clone)]
pub struct Doc {
    pub sizes: Vec<(f32, f32)>,
    pub render: Arc<RenderFn>,
    pub search: Arc<SearchFn>,
    pub outline: Arc<OutlineFn>,
}

/// ファイルを読み、全ページの大きさを調べる。描くのは `Doc::render`。
pub fn open_document(path: &Path) -> Result<Doc, &'static str> {
    let limits = Limits::default();
    let len = std::fs::metadata(path).map_err(|_| OPEN_ERROR_TEXT)?.len();
    if len > limits.max_input_bytes as u64 {
        return Err(OPEN_ERROR_TEXT);
    }
    let data = std::fs::read(path).map_err(|_| OPEN_ERROR_TEXT)?;
    document(data).map_err(|e| match e {
        OpenError::Password => PASSWORD_TEXT,
        _ => OPEN_ERROR_TEXT,
    })
}

pub fn document(data: Vec<u8>) -> Result<Doc, OpenError> {
    let limits = Limits::default();
    // しおりは lopdf で読むので、開く前のバイト列を持っておく（上限は max_input_bytes）。
    let bytes = Arc::new(data.clone());
    let pdf = Arc::new(open_hayro(data, "", &limits)?);
    let mut sizes = Vec::new();
    for i in 0..pdf.pages().len() {
        let (w, h) = page_size(&pdf, i, 1.0)?;
        sizes.push((w as f32, h as f32));
    }
    if sizes.is_empty() {
        return Err(OpenError::Invalid);
    }
    let p = Arc::clone(&pdf);
    let render: Arc<RenderFn> = Arc::new(move |i, scale| render_page(&p, i, scale, &limits));
    let search: Arc<SearchFn> = Arc::new(move |q, case_sensitive| {
        let opts = SearchOptions {
            case_sensitive,
            ..Default::default()
        };
        search_pdf(&pdf, q, &opts, &Limits::default())
    });
    let outline: Arc<OutlineFn> = Arc::new(move || {
        let doc = open_lopdf(&bytes, "", &Limits::default())?;
        read_outline(&doc, &OutlineOptions::default())
    });
    Ok(Doc {
        sizes,
        render,
        search,
        outline,
    })
}

#[cfg(test)]
mod tests;
