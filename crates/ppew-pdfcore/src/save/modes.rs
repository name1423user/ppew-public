//! 保存方式の切り替え（PD-M5-1a、AC-019・AC-020）。画面の保存はここを通る。
//!
//! - 注釈・フォーム記入は追記保存（元のバイト列は先頭にそのまま残り、署名は有効のまま）。
//!   署名そのものは [`crate::sign::sign_pdf`]（これも追記保存）。
//! - ページ操作・結合・分割・抽出・文字の編集は書き直し保存。署名があれば無効になるので、
//!   画面は**実行前に** [`has_signatures`]（ページ操作なら `PageDoc::invalidates_signatures`）で確かめて警告する。
//!
//! ここはバイト列を返すだけで、ファイルには書かない。

use super::{SaveError, save_changes, save_form_values};
use crate::load::{Limits, OpenError};
use crate::model::Model;
use crate::pages::{PageDoc, PageError};

/// 使った保存方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveMode {
    /// 追記保存。
    Incremental,
    /// 書き直し保存。
    Rewrite,
}

/// 保存したい変更。
pub enum SaveRequest<'a> {
    /// 注釈とフォーム記入（`values` は [`save_form_values`] と同じ）。どちらも空なら `data` のまま返す。
    Append {
        data: &'a [u8],
        model: &'a Model,
        values: &'a [(&'a str, &'a str)],
        font: &'a [u8],
    },
    /// ページ操作・結合・分割・抽出の結果。
    Pages(Box<PageDoc>),
    /// 文字の編集の結果（[`crate::text_edit::edit_block`] などが返したバイト列）。
    Text(&'a [u8]),
}

/// 保存の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub bytes: Vec<u8>,
    pub mode: SaveMode,
    /// 元の文書に署名がある。`Rewrite` ならその署名は無効になった。
    pub signed: bool,
}

/// `data` に署名があるか（署名前の空の署名欄は数えない）。
pub fn has_signatures(data: &[u8], limits: &Limits) -> Result<bool, SaveError> {
    crate::sign::verify_signatures(data, limits)
        .map(|s| !s.is_empty())
        .map_err(|_| SaveError::Open(OpenError::Invalid))
}

/// 変更の種類に合う方式で保存したバイト列を作る。
pub fn save_document(request: SaveRequest<'_>, limits: &Limits) -> Result<Saved, SaveError> {
    match request {
        SaveRequest::Append {
            data,
            model,
            values,
            font,
        } => {
            // 先にフォーム、次に注釈の順に追記する。
            let filled = if values.is_empty() {
                None
            } else {
                Some(save_form_values(data, values, font, limits)?)
            };
            let bytes = save_changes(filled.as_deref().unwrap_or(data), model, limits)?;
            Ok(Saved {
                bytes,
                mode: SaveMode::Incremental,
                signed: has_signatures(data, limits)?,
            })
        }
        SaveRequest::Pages(doc) => rewrite(*doc),
        // 追記の形のままだと古い文字がファイルに残るので、全体を組み直す。
        SaveRequest::Text(edited) => rewrite(PageDoc::open(edited, limits).map_err(page_error)?),
    }
}

fn rewrite(doc: PageDoc) -> Result<Saved, SaveError> {
    let signed = doc.invalidates_signatures();
    Ok(Saved {
        bytes: doc.into_bytes().map_err(page_error)?,
        mode: SaveMode::Rewrite,
        signed,
    })
}

fn page_error(e: PageError) -> SaveError {
    match e {
        PageError::Open(e) => SaveError::Open(e),
        // 開く・書くだけでは起きない。
        _ => SaveError::Invalid,
    }
}
