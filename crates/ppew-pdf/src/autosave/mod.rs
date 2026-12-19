//! 自動保存・控え・元ファイルへの書き込み（PD-M5-2a、AC-021）。GPUI に依存しない。
//!
//! - 開いているファイルを書き換える経路はすべてここを通る: 控え（`PPEWPDF/backups/`、同じファイルは
//!   最新10個・30日）を先に作り、一時ファイルに書いて差し替える。外で変わっていれば書かない。
//! - 注釈と記入は「最初に書く前の内容（`base`）＋いまの全部の変更」を書く。保存しても編集の履歴は残り、
//!   元に戻して保存すれば戻った内容になる（AC-023）。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use ppew_pdfcore::load::{Limits, OpenError};
use ppew_pdfcore::model::Model;
use ppew_pdfcore::save::{SaveError, save_changes};
use ppew_ui::files::{self, Saved, Stamp};

pub const CHANGED_TEXT: &str =
    "ファイルが外で変更されたので、保存しませんでした。開き直してください";
pub const ERR_SAVE: &str = "保存できませんでした。ファイルの場所と書き込み権限を確かめてください。変更はそのまま残っています";
pub const ERR_BACKUP: &str = "元ファイルの控えを作れなかったので、保存しませんでした。ファイルの場所と書き込み権限を確かめてください。変更はそのまま残っています";
const ERR_ANNOT: &str = "この PDF には注釈を保存できません。変更はそのまま残っています";

/// 控えのフォルダ（SPEC:158）。
pub fn backup_dir() -> Option<PathBuf> {
    // テストは利用者のアプリ設定フォルダに書かない。
    #[cfg(test)]
    {
        Some(std::env::temp_dir().join(format!("ppew-pdf-test-backups-{}", std::process::id())))
    }
    #[cfg(not(test))]
    {
        Some(
            crate::signature_ui::default_dir()?
                .parent()?
                .join("backups"),
        )
    }
}

/// `path` のいまの内容を控えに写す。できなければ、呼ぶ側は書き換えない。
pub fn make_backup(path: &Path) -> std::io::Result<PathBuf> {
    let dir = backup_dir().ok_or_else(|| std::io::Error::other("控えの場所がありません"))?;
    files::backup_in(&dir, path, SystemTime::now(), "PPEW PDF", "pdf")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fail {
    /// 外で変わった（消えた場合を含む）。
    Changed,
    Io,
}

/// `known` の形のままのときだけ、`path` を `bytes` に差し替える。書いた後の形を返す。
pub fn replace(path: &Path, known: Option<Stamp>, bytes: &[u8]) -> Result<Option<Stamp>, Fail> {
    if known.is_none() {
        return Err(Fail::Changed);
    }
    match files::write_unless_changed(path, known, |f| f.write_all(bytes)) {
        Ok(Saved::Done(stamp)) => Ok(stamp),
        Ok(Saved::External(_)) => Err(Fail::Changed),
        Err(_) => Err(Fail::Io),
    }
}

/// 裏で実行する保存の1回分。
pub struct Job {
    pub path: PathBuf,
    /// 最初に書く前の内容。`None` なら今回がはじめてで、ファイルから読む。
    pub base: Option<Arc<Vec<u8>>>,
    /// 最後に知っているファイルの形（開いた時点か、自分が書いた後）。
    pub known: Option<Stamp>,
    pub model: Model,
    /// 記入した欄の (名前, 値)。
    pub values: Vec<(String, String)>,
    pub backup: bool,
}

pub struct Done {
    pub base: Arc<Vec<u8>>,
    pub stamp: Option<Stamp>,
}

/// 失敗は画面に出す文言にする（資料の文字は入れない）。
pub fn run(job: Job) -> Result<Done, &'static str> {
    if job.known.is_none() || Stamp::read(&job.path) != job.known {
        return Err(CHANGED_TEXT);
    }
    let base = match job.base {
        Some(b) => b,
        None => Arc::new(std::fs::read(&job.path).map_err(|_| ERR_SAVE)?),
    };
    // 先にフォーム、次に注釈の順に追記する。
    let mut out = base.to_vec();
    if !job.values.is_empty() {
        out = crate::form_ui::save_values(&out, &job.values)?;
    }
    if !job.model.changes().is_empty() {
        out = save_changes(&out, &job.model, &Limits::default()).map_err(|e| match e {
            SaveError::Open(OpenError::Password) => crate::sign_cert_ui::ENCRYPTED_TEXT,
            _ => ERR_ANNOT,
        })?;
    }
    if job.backup {
        make_backup(&job.path).map_err(|_| ERR_BACKUP)?;
    }
    let stamp = replace(&job.path, job.known, &out).map_err(|e| match e {
        Fail::Changed => CHANGED_TEXT,
        Fail::Io => ERR_SAVE,
    })?;
    Ok(Done { base, stamp })
}

#[cfg(test)]
mod tests;
