//! OCR の画面の決まり（PD-M4-5a・5b、AC-018）。認識は ppew-ocr、透明の文字の層は ppew-pdfcore。
//! どちらも裏のスレッドから呼ぶ（GPUI の結線は `view`）。認識した文字はログにも画面の案内にも出さない。

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use ppew_ocr::{Error, Languages, Line};
use ppew_pdfcore::load::{Limits, open_lopdf};
use ppew_pdfcore::render::RenderedPage;
use ppew_pdfcore::text_layer::{OcrLine, add_text_layer};

use crate::page_view::{self, Doc};

mod view;
pub use view::Ui;

pub const PRIVACY_TEXT: &str = "このパソコンの中だけで読み取ります。見た目は変わりません。";
pub const CLOSE_ASK: &str = "文字認識の途中です";
pub const CLOSE_DETAIL: &str = "閉じると、読み取った結果は捨てます。ファイルは変わりません。";
pub const CLOSE_STOP: &str = "やめて閉じる";
/// 一覧に出す行の上限。
pub const LIST_MAX: usize = 500;
pub const PREPARING_TEXT: &str = "OCR の準備中…（初回は時間がかかります）";
pub const TIMEOUT_TEXT: &str =
    "文字認識に時間がかかりすぎたので、やめました。ファイルは変えていません";
pub const SIGNED_DETAIL: &str = "文字の層はページの内容に足すので、署名が無効と表示されることがあります。元のファイルは控えに残します。";
pub const SAVE_FIRST_TEXT: &str = if cfg!(target_os = "macos") {
    "未保存の変更があります。先に保存（⌘S）してから文字認識をしてください"
} else {
    "未保存の変更があります。先に保存（Ctrl+S）してから文字認識をしてください"
};
pub const NO_PATH_TEXT: &str = "パスワード付きの PDF は、文字認識ができません";
pub const BUSY_TEXT: &str = "保存中は文字認識ができません";
pub const BROKEN_TEXT: &str = "この PDF は文字認識できません。元のファイルは変えていません";

/// 1ページの待ち時間の上限（初回の Vision の読み込み約30秒より長く取る）。
const TIMEOUT: Duration = Duration::from_secs(120);
/// 認識に渡す画像の長い辺の上限（画素）。
const MAX_SIDE: f32 = 4000.0;

/// 起動直後のウォームアップが終わったか（M1 の PoC の決め: 初回の読み込みは裏で先に済ませる）。
static WARM: AtomicBool = AtomicBool::new(false);

pub fn is_warm() -> bool {
    WARM.load(Ordering::Relaxed)
}

/// 起動時に立てる。試験は立てないので、本物の認識を読み込まない。
static WARM_PENDING: AtomicBool = AtomicBool::new(false);

pub fn arm_warm_up() {
    WARM_PENDING.store(true, Ordering::Relaxed);
}

/// 初回の認識の読み込み（約30秒）を裏で始める。起動ごとに一度だけ。
pub fn start_warm_up<T>(cx: &gpui::Context<T>) {
    if WARM_PENDING.swap(false, Ordering::Relaxed) {
        cx.background_executor().spawn(async { warm_up() }).detach();
    }
}

/// 小さな白い画像を一度認識して、OS の文字認識を読み込ませる。結果は使わない。
fn warm_up() {
    let white = RenderedPage {
        width: 64,
        height: 64,
        rgba: vec![255; 64 * 64 * 4],
    };
    let _ = ppew_ocr::recognize(&page_view::to_bmp(&white), Languages::default());
    WARM.store(true, Ordering::Relaxed);
}

/// 認識用の描画の倍率（約 200 dpi。大きいページは `MAX_SIDE` まで）。
pub fn ocr_scale((w, h): (f32, f32)) -> f32 {
    (200.0 / 72.0_f32).min(MAX_SIDE / w.max(h).max(1.0))
}

/// 画像の 0〜1・左下原点の枠を、ページの pt・左上原点にする。
pub fn to_ocr_lines(lines: Vec<Line>, (w, h): (f64, f64)) -> Vec<OcrLine> {
    lines
        .into_iter()
        .map(|l| OcrLine {
            x0: l.x * w,
            y0: (1.0 - l.y - l.height) * h,
            x1: (l.x + l.width) * w,
            y1: (1.0 - l.y) * h,
            text: l.text,
        })
        .collect()
}

/// 読み取る範囲。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Range {
    #[default]
    Current,
    All,
}

impl Range {
    /// 読み取るページ（0 始まり）。
    pub fn pages(self, current: usize, total: usize) -> std::ops::Range<usize> {
        match self {
            Range::Current => current.min(total)..(current + 1).min(total),
            Range::All => 0..total,
        }
    }
}

/// 進み具合。`total` が 0 の間は、ファイルを読み込んでいる。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    /// いま読み取っているページ（0 始まり）。
    pub page: usize,
}

impl Progress {
    pub fn percent(self) -> usize {
        self.done * 100 / self.total.max(1)
    }

    pub fn label(self, warm: bool) -> String {
        if self.done == 0 && !warm {
            PREPARING_TEXT.into()
        } else if self.total == 0 {
            "読み込み中…".into()
        } else if self.total == 1 {
            format!("{}ページを読み取っています", self.page + 1)
        } else {
            format!(
                "{}ページを読み取っています（{} / {}）",
                self.page + 1,
                self.done + 1,
                self.total
            )
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Page {
    /// 文字の層を足した新しいバイト列と、足した行。
    Added(Vec<u8>, Vec<OcrLine>),
    /// 文字がもうある、または認識する文字が無い。
    Skipped,
    /// 認識できないか、このページには足せない（回転など）。
    Failed,
}

/// 1ページに認識の結果を足す。`size` はページの pt。
pub fn add_page(data: &[u8], page: usize, lines: Vec<Line>, size: (f64, f64)) -> Page {
    let mut lines = to_ocr_lines(lines, size);
    lines.retain(|l| !l.text.trim().is_empty());
    if lines.is_empty() {
        return Page::Skipped;
    }
    // 失敗の中身（`NoGlyph` の字は資料の文字）は出さない。
    match add_text_layer(data, page, &lines, &Limits::default()) {
        Ok(bytes) => Page::Added(bytes, lines),
        Err(_) => Page::Failed,
    }
}

/// 見えない文字（描画モード 3）がもうあるページ。内容を見るので、文字として取り出せない層も見つける。
/// 文書を読めないときは `None`。
// 部品（Form XObject）の中の見えない文字は、`process` が `text_lines` で見つける。
pub fn layered_pages(data: &[u8]) -> Option<HashSet<usize>> {
    let doc = open_lopdf(data, "", &Limits::default()).ok()?;
    Some(
        doc.get_pages()
            .into_iter()
            .filter(|&(_, id)| {
                let content = doc.get_page_content(id);
                content.windows(4).any(|w| w == b"3 Tr")
            })
            .map(|(number, _)| number as usize - 1)
            .collect(),
    )
}

/// 認識のエラーで全体を止めるときの案内。`None` はそのページだけ失敗。
pub fn fatal(e: &Error) -> Option<String> {
    match e {
        Error::NoJapanese | Error::NoEnglish | Error::Unsupported => Some(e.to_string()),
        Error::Failed => None,
    }
}

/// 拡大して読み直す画像の長い辺の上限（画素）。
const ZOOM_MAX_SIDE: u32 = 6000;

/// 別のスレッドで認識し、`TIMEOUT` まで待つ。
// shortcut: OS の認識は途中で止められないので、超えた分のスレッドは最後まで動く。
fn recognize(image: Vec<u8>, languages: Languages) -> Result<Result<Vec<Line>, Error>, String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(ppew_ocr::recognize(&image, languages));
    });
    rx.recv_timeout(TIMEOUT).map_err(|_| TIMEOUT_TEXT.into())
}

/// 1ページを描いて認識し、層を足す。`Err` は全体を止める案内。
pub fn process(
    doc: &Doc,
    data: &[u8],
    page: usize,
    layered: &HashSet<usize>,
    languages: Languages,
) -> Result<Page, String> {
    // 文字があるページに重ねると、検索が二重に当たる。
    // shortcut: ページ番号などの文字が少しあるスキャンも飛ばす。要るときは画像の面積で判定する。
    if layered.contains(&page) {
        return Ok(Page::Skipped);
    }
    match (doc.text_lines)(page) {
        Ok(lines) if lines.is_empty() => {}
        Ok(_) => return Ok(Page::Skipped),
        Err(_) => return Ok(Page::Failed),
    }
    let Some(&size) = doc.sizes.get(page) else {
        return Ok(Page::Failed);
    };
    let scale = ocr_scale(size);
    let Ok(image) = (doc.render)(page, scale) else {
        return Ok(Page::Failed);
    };
    let size = (
        f64::from(image.width) / f64::from(scale),
        f64::from(image.height) / f64::from(scale),
    );
    let mut found = recognize(page_view::to_bmp(&image), languages)?;
    // 小さい字は2倍に拡大して読み直す。座標は画像に対する比なので、そのまま使える。
    // 描けない・読めないときは、1回目の結果を使う。
    if found
        .as_ref()
        .is_ok_and(|lines| ppew_ocr::needs_zoom(lines, image.height))
        && image.width.max(image.height) <= ZOOM_MAX_SIDE / 2
        && let Ok(large) = (doc.render)(page, scale * 2.0)
        && let Ok(Ok(lines)) = recognize(page_view::to_bmp(&large), languages)
    {
        found = Ok(lines);
    }
    match found {
        Ok(lines) => Ok(add_page(data, page, lines, size)),
        Err(e) => fatal(&e).map_or(Ok(Page::Failed), Err),
    }
}

/// 終わったあとの案内。
pub fn summary(added: usize, skipped: usize, failed: usize) -> String {
    let mut text = if added > 0 {
        format!("{added} ページに文字の層を足しました（変更前は控えに残しています）")
    } else {
        "文字の層を足すページはありませんでした".to_string()
    };
    if skipped > 0 {
        text += &format!("。文字がすでにある、または見つからない {skipped} ページは飛ばしました");
    }
    if failed > 0 {
        text += &format!("。{failed} ページは足せませんでした");
    }
    text
}

#[cfg(test)]
mod tests;
