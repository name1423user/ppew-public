//! 添付ファイルの一覧と保存の決まり（PD-M2-7c、AC-027）。ウィンドウなしでテストできる。
//! 「開く」は作らない。保存は利用者が選んだ場所へ、安全な名前で。既存のファイルは確認なしに上書きしない。

use std::io::Write;
use std::path::Path;

use ppew_pdfcore::attachments::{Attachment, safe_file_name};

pub const NONE_TEXT: &str = "添付ファイルはありません";
pub const INVALID_TEXT: &str = "添付ファイルを読めません";
pub const SAVE_FAILED_TEXT: &str = "保存できませんでした";
pub const SAVE_TOO_LARGE_TEXT: &str = "大きすぎて保存できません";
pub const EXISTS_TEXT: &str = "同じ名前のファイルがあるので保存しませんでした";
pub const SAVED_TEXT: &str = "保存しました";
pub const OVERWRITE_TITLE: &str = "同じ名前のファイルがあります。上書きしますか？";
/// 一覧に出す行の上限。
pub const MAX_ROWS: usize = 500;

/// 一覧の1行: 名前・大きさ・種類。
pub fn row_label(a: &Attachment) -> String {
    let size = a.size.map_or_else(|| "サイズ不明".to_owned(), human_size);
    let kind = a
        .mime
        .clone()
        .or_else(|| {
            Path::new(&a.name)
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
        })
        .unwrap_or_else(|| "種類不明".to_owned());
    // 名前と種類は外部の文字なので、表示の順を偽れる文字と改行を落とす。
    format!("{}  {size}  {kind}", a.name)
        .chars()
        .filter(|&c| !c.is_control() && !is_format_char(c))
        .collect()
}

/// 双方向制御・ゼロ幅などの書式文字（pdfcore の `attachments::is_format_char` と同じ範囲）。
// shortcut: pdfcore の関数は非公開なので写し。公開されたら置き換える。
pub(crate) fn is_format_char(c: char) -> bool {
    matches!(c,
        '\u{AD}' | '\u{600}'..='\u{605}' | '\u{61C}' | '\u{6DD}' | '\u{70F}' | '\u{180E}'
        | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}'
        | '\u{E0001}' | '\u{E0020}'..='\u{E007F}')
}

pub fn human_size(n: u64) -> String {
    const K: u64 = 1024;
    match n {
        0..K => format!("{n} B"),
        _ if n < K * K => format!("{:.1} KB", n as f64 / K as f64),
        _ if n < K * K * K => format!("{:.1} MB", n as f64 / (K * K) as f64),
        _ => format!("{:.1} GB", n as f64 / (K * K * K) as f64),
    }
}

/// 保存先を選ぶときの初めの名前。
pub fn suggested_name(a: &Attachment) -> String {
    safe_file_name(&a.name)
}

/// 保存の進み方。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SaveState {
    #[default]
    Idle,
    /// 既存のファイルがある。「上書き」を選ぶまで書かない。
    AskOverwrite {
        index: usize,
        path: std::path::PathBuf,
    },
    /// 結果の一言（保存した・失敗した）。
    Message(&'static str),
}

/// 場所を選んだ後の次の手。既存があれば確認、無ければ書く。
pub fn after_pick(index: usize, path: std::path::PathBuf, exists: bool) -> SaveStep {
    if exists {
        SaveStep::Ask(SaveState::AskOverwrite { index, path })
    } else {
        SaveStep::Write {
            index,
            path,
            overwrite: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveStep {
    Ask(SaveState),
    Write {
        index: usize,
        path: std::path::PathBuf,
        overwrite: bool,
    },
}

/// 一覧を読めなかったときの文言。
pub fn list_notice(
    r: &Result<Vec<Attachment>, ppew_pdfcore::load::OpenError>,
) -> Option<&'static str> {
    match r {
        Ok(v) if v.is_empty() => Some(NONE_TEXT),
        Ok(_) => None,
        Err(_) => Some(INVALID_TEXT),
    }
}

pub const SAME_FILE_TEXT: &str = "開いている PDF には保存できません。別の名前を選んでください";

/// 書く。`overwrite` なら、あるファイルは控えを取ってから一時ファイルを経て差し替える。`overwrite` が false なら既存のファイルがあるとき失敗する（確認の後の競合も上書きしない）。
pub fn write_file(path: &Path, bytes: &[u8], overwrite: bool) -> std::io::Result<()> {
    if overwrite && path.exists() {
        let known = ppew_ui::files::Stamp::read(path);
        crate::autosave::make_backup(path)?;
        return crate::autosave::replace(path, known, bytes)
            .map(|_| ())
            .map_err(|_| std::io::Error::other("差し替えられませんでした"));
    }
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

#[cfg(test)]
mod tests;
