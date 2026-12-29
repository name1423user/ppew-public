//! 自動保存・控え・元ファイルへの書き込み（PD-M5-2a、AC-021）。GPUI に依存しない。
//!
//! - 開いているファイルを書き換える経路はすべてここを通る: 控え（`PPEWPDF/backups/`、同じファイルは
//!   最新10個・30日）を先に作り、一時ファイルに書いて差し替える。外で変わっていれば書かない。
//! - 外で変わったら、選ぶ（読み直す / このまま上書き / 別名で保存）まで自動保存も手での保存もしない
//!   （選択肢は Sheets と同じ。D-075）。閉じるときは書いてから閉じ、書けないときだけ聞く（PD-M5-2b）。
//! - 注釈と記入は「最初に書く前の内容（`base`）＋いまの全部の変更」を書く。保存しても編集の履歴は残り、
//!   元に戻して保存すれば戻った内容になる（AC-023）。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use zeroize::Zeroizing;

use ppew_pdfcore::load::{Limits, OpenError};
use ppew_pdfcore::model::Model;
use ppew_pdfcore::save::{SaveError, save_changes, save_changes_with_password};
use ppew_ui::files::{self, Existing, External, Saved, Stamp};

pub const CHANGED_TEXT: &str =
    "ファイルが外で変更されたので、保存しませんでした。開き直してください";
pub const ERR_SAVE: &str = "保存できませんでした。ファイルの場所と書き込み権限を確かめてください。変更はそのまま残っています";
pub const ERR_BACKUP: &str = "元ファイルの控えを作れなかったので、保存しませんでした。ファイルの場所と書き込み権限を確かめてください。変更はそのまま残っています";
pub const ERR_TOO_LARGE: &str = "大きすぎるため保存しませんでした。保存すると 128MB を超えて、このアプリで開けなくなります。元のファイルは変えていません";
const ERR_ANNOT: &str = "この PDF には注釈を保存できません。変更はそのまま残っています";

pub const RELOAD: &str = "読み直す";
pub const OVERWRITE: &str = "このまま上書き";
pub const SAVE_AS: &str = "別名で保存";
pub const CANCEL: &str = "やめる";
pub const DISCARD: &str = "保存せずに閉じる";
pub const DISCARD_RELOAD: &str = "保存せずに読み直す";
pub const CLOSE_ASK: &str = "保存していない変更があります";
pub const RELOAD_ASK: &str = "読み直すと、保存していない変更は消えます";
pub const RELOAD_DETAIL: &str =
    "外で変わった版を開き直すため、この画面での変更は消えます。残すなら別名で保存してください";
const WHY_READER: &str = "閲覧モードでは保存しません。残すなら別名で保存してください";
const WHY_FAILED: &str = "保存できませんでした。残すなら別名で保存してください";

/// 閉じるときにすること。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseStep {
    Close,
    /// 書いている最中。終わってから決め直す。
    Wait,
    /// 書いてから閉じる。
    Save,
    /// 書けない。理由を示して「別名で保存 / 保存せずに閉じる / やめる」を選ばせる。
    Ask(&'static str),
}

/// `changed` は未保存の変更、`failed` は直前の保存が失敗したまま。
pub fn close_action(
    changed: bool,
    writing: bool,
    reader: bool,
    external: External,
    failed: bool,
) -> CloseStep {
    if writing {
        CloseStep::Wait
    } else if !changed && external != External::Missing {
        CloseStep::Close
    } else if let Some(why) = external.message() {
        CloseStep::Ask(why)
    } else if reader {
        CloseStep::Ask(WHY_READER)
    } else if failed {
        CloseStep::Ask(WHY_FAILED)
    } else {
        CloseStep::Save
    }
}

/// 「このまま上書き」を出すか（消えたファイルと閲覧モードでは出さない）。
pub fn can_overwrite(external: External, reader: bool) -> bool {
    external.can_reload() && !reader
}

/// 別名保存の先。拡張子が無ければ .pdf を付ける。
pub fn pdf_path(mut path: PathBuf) -> PathBuf {
    if path.extension().is_none() {
        path.set_extension("pdf");
    }
    path
}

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
    /// 書くと開ける大きさを超える。
    TooLarge,
}

/// 書いたら二度と開けない大きさか（読み込みの入力の上限。ちょうどは開ける）。
fn too_large(bytes: &[u8]) -> bool {
    bytes.len() > Limits::default().max_input_bytes
}

/// `known` の形のままのときだけ、`path` を `bytes` に差し替える。書いた後の形を返す。
pub fn replace(
    path: &Path,
    known: Option<Stamp>,
    existing: Existing,
    bytes: &[u8],
) -> Result<Option<Stamp>, Fail> {
    if known.is_none() {
        return Err(Fail::Changed);
    }
    // 添付の取り出し（`BackedUp`）はこのアプリで開く物ではないので問わない。
    if existing == Existing::Opened && too_large(bytes) {
        return Err(Fail::TooLarge);
    }
    match files::write_unless_changed(path, known, existing, |f| f.write_all(bytes)) {
        Ok(Saved::Done(stamp)) => Ok(stamp),
        Ok(Saved::External(_)) => Err(Fail::Changed),
        Err(_) => Err(Fail::Io),
    }
}

/// 裏で実行する保存の1回分。
pub struct Job {
    pub path: PathBuf,
    /// 開いた時点の内容。`None`（開き直せなかったとき）はファイルから読む。
    pub base: Option<Arc<Vec<u8>>>,
    /// 最後に知っているファイルの形（開いた時点か、自分が書いた後）。
    pub known: Option<Stamp>,
    pub model: Model,
    /// 記入した欄の (名前, 値)。
    pub values: Vec<(String, String)>,
    /// 文字の大きさを変えた欄の (名前, pt)。
    pub sizes: Vec<(String, f32)>,
    pub backup: bool,
    /// 暗号化した PDF の権限パスワード（保存のあいだだけ持つ。Debug は持たない）。
    pub password: Option<Zeroizing<String>>,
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
    let (base, out) = build(&job)?;
    if too_large(&out) {
        return Err(ERR_TOO_LARGE);
    }
    if job.backup {
        make_backup(&job.path).map_err(|_| ERR_BACKUP)?;
    }
    let stamp = replace(&job.path, job.known, Existing::Opened, &out).map_err(|e| match e {
        Fail::Changed => CHANGED_TEXT,
        Fail::Io => ERR_SAVE,
        Fail::TooLarge => ERR_TOO_LARGE,
    })?;
    Ok(Done { base, stamp })
}

/// 別名で保存する（開いている場所は書かない）。先にファイルがあれば控えを取ってから差し替える。
pub fn save_to(job: Job, dest: &Path) -> Result<Done, &'static str> {
    let (base, out) = build(&job)?;
    if too_large(&out) {
        return Err(ERR_TOO_LARGE);
    }
    if dest.exists() {
        make_backup(dest).map_err(|_| ERR_BACKUP)?;
    }
    match files::write_unless_changed(dest, Stamp::read(dest), Existing::BackedUp, |f| {
        f.write_all(&out)
    }) {
        Ok(Saved::Done(stamp)) => Ok(Done { base, stamp }),
        _ => Err(ERR_SAVE),
    }
}

/// 本体に書けない間の退避: 編集を足した PDF を `dest`（この窓の退避先）に差し替える。控えは取らない。
pub fn write_rescue(job: &Job, dest: &Path) -> Result<(), &'static str> {
    let (_, out) = build(job)?;
    match files::write_unless_changed(dest, Stamp::read(dest), Existing::Own, |f| {
        f.write_all(&out)
    }) {
        Ok(Saved::Done(_)) => Ok(()),
        _ => Err(ERR_SAVE),
    }
}

/// いまの状態（未保存の注釈・記入を含む）を `dest` に書く。開いているファイルは読むだけ。
pub fn print_copy(job: &Job, dest: &Path) -> Result<(), &'static str> {
    let (_, out) = build(job)?;
    files::write_scratch(dest, &out).map_err(|_| "印刷用の PDF を書けません")
}

/// (書き足す元, 書く内容)。
fn build(job: &Job) -> Result<(Arc<Vec<u8>>, Vec<u8>), &'static str> {
    let base = match &job.base {
        Some(b) => Arc::clone(b),
        None => Arc::new(std::fs::read(&job.path).map_err(|_| ERR_SAVE)?),
    };
    // 先にフォーム、次に注釈の順に追記する。
    let mut out = base.to_vec();
    let pw = job.password.as_ref().map(|p| p.as_str());
    if !job.values.is_empty() {
        out = crate::form_ui::save_values_with(&out, &job.values, &job.sizes, pw)?;
    }
    if !job.model.changes().is_empty() {
        let limits = Limits::default();
        out = match pw {
            Some(p) => save_changes_with_password(&out, &job.model, p, &limits),
            None => save_changes(&out, &job.model, &limits),
        }
        .map_err(|e| match e {
            SaveError::Open(OpenError::Password) => crate::sign_cert_ui::ENCRYPTED_TEXT,
            _ => ERR_ANNOT,
        })?;
    }
    Ok((base, out))
}

#[cfg(test)]
mod tests;
