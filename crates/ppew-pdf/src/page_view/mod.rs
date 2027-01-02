//! ファイルを開いて1ページ目を表示する（PD-M1-2c）。描くのは ppew-pdfcore。ここは結果を GPUI に渡すだけ。
//! 読み込みと描画は裏のスレッドで行い、入力を止めない。リンク・JavaScript は扱わない。

mod bmp;

use std::path::Path;
use std::sync::Arc;

use ppew_core::table_grid::Grid;
use ppew_pdfcore::actions::{ActionItem, ActionOptions, actions as read_actions};
use ppew_pdfcore::attachments::{
    Attachment, AttachmentOptions, attachments as read_attachments, extract as extract_attachment,
};
use ppew_pdfcore::load::{
    Limits, OpenError, PasswordError, open_hayro, open_hayro_with_password, open_lopdf,
    open_lopdf_with_password,
};
use ppew_pdfcore::model::Entry;
use ppew_pdfcore::outline::{OutlineItem, OutlineOptions, outline as read_outline};
use ppew_pdfcore::render::{PageGeometry, RenderedPage, page_geometry, page_size, render_page};
use ppew_pdfcore::save::{Annotation, SaveError, load_annotations_for_view};
use ppew_pdfcore::search::{SearchHit, SearchOptions, search as search_pdf};
use ppew_pdfcore::table_source::table_in_area;
use ppew_pdfcore::text_edit::{TextLine, page_text_blocks_with_invisible};
use zeroize::Zeroizing;

/// 開けなかったときの文言（SPEC AC-025）。理由に資料の文字を入れない。
pub const OPEN_ERROR_TEXT: &str = "このファイルは開けません";
pub const PASSWORD_TEXT: &str = "パスワードが要るファイルです";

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
/// リンク・アクションの一覧を読む（実行はしない）。
pub type ActionsFn = dyn Fn() -> Result<Vec<ActionItem>, OpenError> + Send + Sync;
/// 添付の一覧を読む。
pub type AttachmentsFn = dyn Fn() -> Result<Vec<Attachment>, OpenError> + Send + Sync;
/// 添付の中身を取り出す（開かない。保存は画面側）。
pub type ExtractFn = dyn Fn(&Attachment) -> Result<Vec<u8>, OpenError> + Send + Sync;

/// 1ページの文字の行（注釈の文字の選択用。OCR の見えない文字も含む）。裏のスレッドから呼ぶ。
pub type TextLinesFn = dyn Fn(usize) -> Result<Vec<TextLine>, OpenError> + Send + Sync;
/// ページの範囲（`[x0,y0,x1,y1]`）を表にする。
pub type TableFn = dyn Fn(usize, [f32; 4]) -> Result<Option<Grid>, OpenError> + Send + Sync;

/// 開いた文書: 各ページの大きさ（pt）と、描く・検索する・しおりを読む関数。
#[derive(Clone)]
pub struct Doc {
    /// 開いたファイルの中身（注釈・記入を書き足す元）。
    pub bytes: Arc<Vec<u8>>,
    /// 大きすぎて、元からある注釈を読めなかった（画面で知らせる）。
    pub annots_too_large: bool,
    /// 注釈が多すぎる・大きすぎて、一部は直せない（画面で知らせる）。
    pub annots_cut: bool,
    pub sizes: Vec<(f32, f32)>,
    /// 用紙の原点・回転前の大きさ・回転（`sizes` と同じ順）。
    pub geoms: Vec<PageGeometry>,
    pub render: Arc<RenderFn>,
    pub search: Arc<SearchFn>,
    pub outline: Arc<OutlineFn>,
    pub actions: Arc<ActionsFn>,
    pub attachments: Arc<AttachmentsFn>,
    pub extract: Arc<ExtractFn>,
    pub text_lines: Arc<TextLinesFn>,
    pub table: Arc<TableFn>,
    /// ファイルにある注釈（移動・削除・色などを変えられる物）。暗号化などで読めなければ空。
    pub annotations: Vec<Entry<Annotation>>,
}

/// 開いた結果。パスワードが要るときは、読んだバイト列を返す（再入力のたびに読み直さない）。
#[allow(clippy::large_enum_variant)] // 開くたびに1つだけ作る。
pub enum Opened {
    Doc(Doc),
    Locked(Arc<Vec<u8>>),
}

/// ファイルを読み、全ページの大きさを調べる。描くのは `Doc::render`。
pub fn open_document(path: &Path) -> Result<Opened, &'static str> {
    open_document_with(path, None)
}

/// [`open_document`]。`password` があれば、暗号化した PDF をそれで開く（保存後の読み直し用）。
pub fn open_document_with(
    path: &Path,
    password: Option<Zeroizing<String>>,
) -> Result<Opened, &'static str> {
    let limits = Limits::default();
    let len = std::fs::metadata(path).map_err(|_| OPEN_ERROR_TEXT)?.len();
    if len > limits.max_input_bytes as u64 {
        return Err(OPEN_ERROR_TEXT);
    }
    let data = Arc::new(std::fs::read(path).map_err(|_| OPEN_ERROR_TEXT)?);
    if let Some(p) = password {
        return document_with_password(data, p)
            .map(Opened::Doc)
            .map_err(|_| OPEN_ERROR_TEXT);
    }
    match document(Arc::clone(&data)) {
        Ok(doc) => Ok(Opened::Doc(doc)),
        Err(OpenError::Password) => Ok(Opened::Locked(data)),
        Err(_) => Err(OPEN_ERROR_TEXT),
    }
}

pub fn document(data: Arc<Vec<u8>>) -> Result<Doc, OpenError> {
    build(data, None).map_err(|e| match e {
        PasswordError::Open(e) => e,
        PasswordError::Required | PasswordError::Wrong => OpenError::Password,
    })
}

/// パスワードで開く。パスワードは開く間だけ持ち、`Doc` には残さない（使い終わったら消える）。
pub fn document_with_password(
    data: Arc<Vec<u8>>,
    password: Zeroizing<String>,
) -> Result<Doc, PasswordError> {
    build(data, Some(password))
}

fn build(bytes: Arc<Vec<u8>>, password: Option<Zeroizing<String>>) -> Result<Doc, PasswordError> {
    let limits = Limits::default();
    // しおり・リンク・添付は lopdf で読む。パスワード付きは開くときに一度だけ復号し、パスワードはここで捨てる
    // （復号済みの文書だけを持つ）。パスワードなしは使うときに読み直す。
    let decrypted = match &password {
        Some(p) => Some(Arc::new(open_lopdf_with_password(
            &bytes,
            p.clone(),
            &limits,
        )?)),
        None => None,
    };
    // 注釈（lopdf で全体を読む）と hayro の解釈は互いに要らないので、並べて読む。
    let (annotations, pdf) = std::thread::scope(|s| {
        let read = || {
            let password = password.as_ref().map(|p| p.as_str());
            load_annotations_for_view(&bytes, password, &limits)
        };
        let handle = std::thread::Builder::new().spawn_scoped(s, read);
        let pdf = match &password {
            None => open_hayro((*bytes).clone(), "", &limits).map_err(PasswordError::Open),
            Some(p) => open_hayro_with_password((*bytes).clone(), p.clone(), &limits),
        };
        // スレッドを作れなければ順に読む（空にすると、元からある注釈が直せなくなる）。
        let annotations = match handle {
            Ok(h) => h.join().unwrap_or_else(|_| Ok(Default::default())),
            Err(_) => read(),
        };
        (annotations, pdf)
    });
    let annots_too_large = matches!(annotations, Err(SaveError::Open(OpenError::TooLarge(_))));
    let (annotations, copy, annots_cut) = annotations.unwrap_or_default();
    let pdf = Arc::new(pdf?);
    // 見た目の無い注釈がある文書は、補った写しを描く（検索・文字の選択は元のまま）。
    let drawn = copy
        .and_then(|c| match &password {
            None => open_hayro(c, "", &limits).ok(),
            Some(p) => open_hayro_with_password(c, p.clone(), &limits).ok(),
        })
        .map_or_else(|| Arc::clone(&pdf), Arc::new);
    let mut sizes = Vec::new();
    let mut geoms = Vec::new();
    for i in 0..pdf.pages().len() {
        let (w, h) = page_size(&pdf, i, 1.0).map_err(PasswordError::Open)?;
        sizes.push((w as f32, h as f32));
        geoms.push(page_geometry(&pdf, i).map_err(PasswordError::Open)?);
    }
    if sizes.is_empty() {
        return Err(PasswordError::Open(OpenError::Invalid));
    }
    let (p, lp, tp) = (drawn, Arc::clone(&pdf), Arc::clone(&pdf));
    let text_lines: Arc<TextLinesFn> = Arc::new(move |i| {
        let blocks = page_text_blocks_with_invisible(&lp, i, &Limits::default())?;
        Ok(blocks.into_iter().flat_map(|b| b.lines).collect())
    });
    let table: Arc<TableFn> =
        Arc::new(move |i, area| table_in_area(&tp, i, area, &Limits::default()));
    let render: Arc<RenderFn> = Arc::new(move |i, scale| render_page(&p, i, scale, &limits));
    let search: Arc<SearchFn> = Arc::new(move |q, case_sensitive| {
        let opts = SearchOptions {
            case_sensitive,
            ..Default::default()
        };
        search_pdf(&pdf, q, &opts, &Limits::default())
    });
    // `$d` に lopdf の文書（&）が入る読み取りの関数にする。
    macro_rules! reader {
        (|$d:ident $(, $arg:ident)*| $body:expr) => {{
            let (bytes, decrypted) = (Arc::clone(&bytes), decrypted.clone());
            move |$($arg),*| match &decrypted {
                Some(a) => {
                    let $d = &**a;
                    $body
                }
                None => {
                    let doc = open_lopdf(&bytes, "", &Limits::default())?;
                    let $d = &doc;
                    $body
                }
            }
        }};
    }
    let outline: Arc<OutlineFn> =
        Arc::new(reader!(|d| read_outline(d, &OutlineOptions::default())));
    let actions: Arc<ActionsFn> = Arc::new(reader!(|d| read_actions(d, &ActionOptions::default())));
    let attachments: Arc<AttachmentsFn> = Arc::new(reader!(|d| read_attachments(
        d,
        &AttachmentOptions::default()
    )));
    let extract: Arc<ExtractFn> = Arc::new(reader!(|d, att| extract_attachment(
        d,
        att,
        &AttachmentOptions::default()
    )));
    Ok(Doc {
        annotations,
        annots_too_large,
        annots_cut,
        bytes,
        sizes,
        geoms,
        render,
        search,
        outline,
        actions,
        attachments,
        extract,
        text_lines,
        table,
    })
}

#[cfg(test)]
pub(crate) mod tests;
