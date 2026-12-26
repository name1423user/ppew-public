//! 一度も保存していない新しい表の控え（`PPEWSheets/drafts`）。Writer・Slides と同じ決まり（`ppew_ui::drafts`）。
//! 落ちても次の起動の画面から戻せる。保存するか「保存せずに閉じる」を選んだら消す。自動では消さない。

use std::io;
use std::path::{Path, PathBuf};

pub use ppew_ui::drafts::Draft;

use crate::sheet_view::Book;

pub fn dir() -> Option<PathBuf> {
    crate::recent::app_dir().map(|d| d.join("drafts"))
}

/// 戻せる控えと、書いた時刻。新しい順。
pub fn list(dir: Option<&Path>) -> Vec<(PathBuf, u128)> {
    dir.map_or_else(Vec::new, |d| ppew_ui::drafts::list(d, "xlsx"))
}

impl Book {
    /// 控えにまだ無い編集がある新しい表。
    pub fn draft_pending(&self) -> bool {
        self.unsaved_new()
            && self
                .draft
                .as_ref()
                .is_none_or(|(_, at)| *at != Some(self.edits))
    }

    /// 編集 `edits` の時点の中身を控えに書く。
    pub fn write_draft(&mut self, dir: &Path, bytes: &[u8], edits: u64) -> io::Result<()> {
        if self.draft.is_none() {
            self.draft = Some((Draft::new(dir, "xlsx")?, None));
        }
        if let Some((draft, at)) = &mut self.draft {
            draft.write(bytes)?;
            *at = Some(edits);
        }
        Ok(())
    }

    /// 控えから戻した本にする: 題名の無い未保存の表で、次の編集までは控えを書き直さない。
    pub fn restored(&mut self, draft: Draft) {
        self.edits = 1;
        self.draft_seen = 1;
        self.draft = Some((draft, Some(1)));
    }

    /// 保存した・捨てると決めた時に控えを消す。
    pub fn discard_draft(&mut self) {
        if let Some((draft, _)) = self.draft.take() {
            draft.remove();
        }
    }
}
