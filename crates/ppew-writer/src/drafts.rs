//! 一度も保存していない新しい書類の控え（`PPEWWriter/drafts`）。
//! 落ちても次の起動の画面から戻せる。保存するか「保存せずに閉じる」を選んだら消す。自動では消さない。
//!
//! 書いている間は隣の .lock を握る。握れる .docx だけが持ち主のいない（＝戻せる）控え。

use std::io;
use std::path::{Path, PathBuf};

pub use ppew_ui::drafts::Draft;

pub fn dir() -> Option<PathBuf> {
    crate::recent::app_dir_with(crate::recent::env).map(|d| d.join("drafts"))
}

/// 読み込みの裏のスレッドでも分かるよう、環境変数ではなくフォルダ名で見る。
pub fn is_draft(path: &Path) -> bool {
    path.parent()
        .is_some_and(|d| d.ends_with("PPEWWriter/drafts"))
}

/// まだ無い控えの場所を取る。
pub fn new() -> io::Result<Draft> {
    let dir = dir().ok_or_else(|| io::Error::other("控えの場所が分かりません"))?;
    Draft::new(&dir, "docx")
}

/// 戻せる控えと、書いた時刻。新しい順。
pub fn list() -> Vec<(PathBuf, u128)> {
    dir().map_or_else(Vec::new, |d| ppew_ui::drafts::list(&d, "docx"))
}
