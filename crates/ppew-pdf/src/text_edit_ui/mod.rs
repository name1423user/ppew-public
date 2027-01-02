//! 文字の編集の画面の決まり（PD-M4-4b、AC-016・017・030）。ここは読み込みと適用だけ（GPUI の結線は `view`）。
//! どちらも裏のスレッドから呼ぶ（打つたびの処理は `LineInput` の更新だけ。16ms 以内）。

use std::path::Path;
use std::sync::Arc;

use ppew_pdfcore::load::{Limits, OpenError, open_hayro};
use ppew_pdfcore::save::{SaveError, SaveRequest, save_document};
use ppew_pdfcore::text_edit::{
    Align, EditResult, FontChoice, TextBlock, TextStyle, block_style, block_text,
    edit_block_with_font, page_text_blocks,
};

use crate::page_list::read_pdf;

mod view;
pub use view::Ui;

pub const OVERFLOW_TEXT: &str = "段落からあふれます";
pub const COLLIDE_TEXT: &str = "隣の文字か紙の端にかかります。短くするか、文字を小さくしてください";
pub const DONE_TEXT: &str = "文字を変更しました（変更前は控えに残しています）";

/// 代わりのフォントで入れたことの知らせ（AC-017）。
pub fn done_text(font: &str) -> String {
    format!(
        "文字を変更しました。元のフォントではなく {font} で入れました（変更前は控えに残しています）"
    )
}
pub const PICK_HINT: &str = "文字の編集: 直したい段落を押してください";
pub const NO_TEXT_HINT: &str = "そこには直せる文字がありません。書き足すときは「文字を直す」をもう一度押して終え、右クリックの「ここに文字を追加」を使います";
pub const UNAPPLIED_HINT: &str = "先に「適用」か「やめる」を押してください";
pub const UNSUPPORTED_TEXT: &str = "この部分の文字は編集できません。元のファイルは変えていません";
/// 斜め・縦書きの文字（`cells` が空の行）。横倒し・逆さの行は直せる。
pub const SIDEWAYS_TEXT: &str =
    "斜め・縦書きの文字は、まだ直せません。元のファイルは変えていません";
pub const UNREADABLE_TEXT: &str = "読み取れない文字があるので、この部分は編集できません";
pub const SAVE_FIRST_TEXT: &str = if cfg!(target_os = "macos") {
    "未保存の変更があります。先に保存（⌘S）してから文字を編集してください"
} else {
    "未保存の変更があります。先に保存（Ctrl+S）してから文字を編集してください"
};
pub const NO_PATH_TEXT: &str = crate::sign_cert_ui::ENCRYPTED_TEXT;
pub const BUSY_TEXT: &str = "保存中は文字を編集できません";

/// ファイルを読み、1ページの編集の単位を返す。適用は同じバイト列に対して行う。
pub fn load(path: &Path, page: usize) -> Result<(Arc<Vec<u8>>, Vec<TextBlock>), &'static str> {
    let limits = Limits::default();
    let data = read_pdf(path)?;
    let pdf = open_hayro(data.clone(), "", &limits).map_err(|e| match e {
        OpenError::Password => NO_PATH_TEXT,
        _ => UNSUPPORTED_TEXT,
    })?;
    let blocks = page_text_blocks(&pdf, page, &limits).map_err(|_| UNSUPPORTED_TEXT)?;
    Ok((Arc::new(data), blocks))
}

/// 読み込んだ中身・押した段落・その（太字, 揃え）。
pub type Opened = (Arc<Vec<u8>>, TextBlock, (bool, Align));

/// `at` の段落を開く。文字が無ければ `None`。
pub fn open_block(path: &Path, page: usize, at: [f32; 2]) -> Result<Option<Opened>, &'static str> {
    let (data, mut blocks) = load(path, page)?;
    let Some(i) = hit(&blocks, at) else {
        return Ok(None);
    };
    let block = blocks.swap_remove(i);
    if block.lines.first().is_some_and(|l| l.cells.is_empty()) {
        return Err(SIDEWAYS_TEXT);
    }
    let found =
        block_style(&data, page, &block, &Limits::default()).map_err(|_| UNSUPPORTED_TEXT)?;
    Ok(Some((data, block, found)))
}

/// 表示の座標（pt、左上が原点）にある編集の単位。
pub fn hit(blocks: &[TextBlock], [x, y]: [f32; 2]) -> Option<usize> {
    let (x, y) = (f64::from(x), f64::from(y));
    blocks.iter().position(|b| {
        b.lines.iter().any(|l| {
            let [x, y] = l.to_line([x, y]);
            x >= l.x0
                && x <= l.x1
                && y >= l.baseline - l.font_size
                && y <= l.baseline + 0.35 * l.font_size
        })
    })
}

/// 大きさを `delta` pt 変える（1〜1000pt）。
pub fn step_size(size: f64, delta: f64) -> f64 {
    (size + delta).clamp(1.0, 1000.0)
}

#[derive(Debug)]
pub enum Applied {
    /// 何も変えていない（書き直さない）。
    Same,
    Overflow,
    /// 書き直し保存の結果。まだファイルには書いていない。
    Built {
        bytes: Vec<u8>,
        /// 元のファイルの署名が無効になる（書く前に確認する）。
        signed: bool,
        /// 編集の知らせ（消し切れなかった・1行ずつ）。
        notice: Option<&'static str>,
        /// 新しい文字に使ったフォントの名前。
        font: String,
    },
}

pub fn apply(
    data: &[u8],
    page: usize,
    block: &TextBlock,
    text: &str,
    style: TextStyle,
    font: FontChoice,
) -> Result<Applied, &'static str> {
    if text == block_text(block) && style == TextStyle::default() && font == FontChoice::Auto {
        return Ok(Applied::Same);
    }
    // 読めない字をそのまま書き直すと、元の字が失われる。
    if text.contains('\u{FFFD}') {
        return Err(UNREADABLE_TEXT);
    }
    let limits = Limits::default();
    let failed = |e: SaveError| match e {
        SaveError::Open(OpenError::Password) => NO_PATH_TEXT,
        _ => UNSUPPORTED_TEXT,
    };
    let (edited, notice, used) = match edit_block_with_font(
        data, page, block, text, style, font, &limits,
    )
    .map_err(failed)?
    {
        EditResult::Overflow { .. } => return Ok(Applied::Overflow),
        EditResult::Applied(o) => (o.bytes, o.notice, o.font),
    };
    let saved = save_document(SaveRequest::Text(&edited), &limits).map_err(failed)?;
    Ok(Applied::Built {
        bytes: saved.bytes,
        signed: saved.signed,
        notice,
        font: used,
    })
}

#[cfg(test)]
pub(crate) mod tests;
