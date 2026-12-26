//! 本体のファイルに全部は書けていない表の控え（`PPEWSheets/drafts`）。Writer・Slides と同じ仕組み（`ppew_ui::drafts`）。
//! 一度も保存していない新しい表と、自動保存が書けない本（.xls・上書きしない CSV・書けない場所・外で変更されて選択待ち・
//! CSV に残らない変更）が対象。控えは .xlsx で、元のファイルには触れない。落ちても次の起動の画面から戻せ、
//! 戻した表は名前の無い表（別名で保存）。本体に全部書けたか「保存せずに閉じる」を選んだら消す。自動では消さない。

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
    /// 本体に全部は書けていない編集があり、控えにまだ無い。
    pub fn draft_pending(&self) -> bool {
        let needed = match &self.file {
            None => self.unsaved_new(),
            Some(f) => {
                self.doc.as_ref().is_some_and(|d| d.csv_drops())
                    || f.autosave.not_saved().is_some()
                    // 閲覧モードは自動保存しない。
                    || (self.reader && f.autosave.dirty())
            }
        };
        needed
            && !self.discarded
            && self
                .draft
                .as_ref()
                .is_none_or(|(_, at)| *at != Some(self.edits))
    }

    /// 本体に全部書けていれば控えを消す。
    pub fn prune_draft(&mut self) {
        let unsaved = match &self.file {
            None => self.unsaved_new(),
            Some(f) => {
                f.seen_edits != self.edits
                    || f.autosave.dirty()
                    || self.doc.as_ref().is_some_and(|d| d.csv_drops())
            }
        };
        if !unsaved {
            self.discard_draft();
        }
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
        self.draft_seen = Some(1);
        self.draft = Some((draft, Some(1)));
    }

    /// 控えを消す。
    pub fn discard_draft(&mut self) {
        self.draft_seen = None;
        if let Some((draft, _)) = self.draft.take() {
            draft.remove();
        }
    }
}
