//! 外での変更の3択（WR-M5-2b。D-075・WD-15。Sheets の外での変更と同じ形）。
//! 見張り（`Watcher`）は `ppew_ui::files`。ここは選択肢・文言・選んだ後の状態だけ（ウィンドウなし）。

use std::path::Path;
use std::time::SystemTime;

use ppew_wml::edit::Editor;

use crate::autosave::{self, Autosave, External, Stamp};

pub const MSG_NO_THEIRS: &str = "相手の版の控えを取れないため、上書きしません";
/// 読み直した後の下の帯の一言。
pub const KEPT_DRAFT: &str = "読み直す前の編集は控えに残しました（起動画面から戻せます）";

pub const RELOAD: &str = "読み直す";
pub const OVERWRITE: &str = "このまま上書き";
pub const SAVE_AS: &str = "別名で保存";
/// 閉じる前・開く前に聞く文言（SPEC に文言が無いので仮）。
pub const CLOSE_ASK: &str = "保存していない変更があります";
pub const CANCEL: &str = "やめる";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Reload,
    Overwrite,
    SaveAs,
}

/// 通知バーに出す選択肢（この順）。消えた元ファイルは読み直せない。
pub fn choices(state: External) -> Vec<(Choice, &'static str)> {
    let mut v = vec![];
    if state.can_reload() {
        v.push((Choice::Reload, RELOAD));
        v.push((Choice::Overwrite, OVERWRITE));
    }
    v.push((Choice::SaveAs, SAVE_AS));
    v
}

impl Autosave {
    /// 1秒ごとに呼ぶ。通知を出し直す必要があれば真。
    pub fn poll(&mut self) -> bool {
        // 自分が裏で書いている途中の変化は、外の変更ではない（取り込むまで見ない）
        if self.saving() {
            return false;
        }
        let Some(p) = self.path().map(std::path::Path::to_path_buf) else {
            return false;
        };
        self.watcher.check(Stamp::read(&p))
    }

    pub fn external(&self) -> External {
        self.watcher.state()
    }

    /// 「このまま上書き」: 相手の版を `backups` に控えてから、いまの形を受け入れる（次の保存で上書きする）。
    /// 控えを取れなければ何も変えない。
    pub fn accept_overwrite(&mut self, backups: Option<&Path>) -> Result<(), String> {
        self.wait();
        let Some(path) = self.path() else {
            return Err(autosave::MSG_NO_PATH.into());
        };
        // 控えより先に形を覚える（控えている間の書き換えは、保存が断る）。
        let now = Stamp::read(path);
        if now.is_some() {
            let kept = backups.map(|d| {
                autosave::backup_in(d, path, SystemTime::now(), "writer", "docx")
                    .inspect_err(|e| eprintln!("控えを作れませんでした: {e}"))
            });
            if !matches!(kept, Some(Ok(_))) {
                return Err(MSG_NO_THEIRS.into());
            }
        }
        self.watcher.saved(now);
        Ok(())
    }

    /// 「読み直す」の前: いまの編集を控えに書き、手放す（開き直しても消えない）。
    pub fn keep_draft(&mut self, ed: &Editor, rev: u64) -> Result<(), String> {
        self.wait();
        self.write_draft(ed, rev)?;
        self.draft = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_wml::edit::Editor;
    use ppew_wml::model::Document;
    use ppew_wml::save::save_new;

    #[test]
    fn choices_depend_on_state() {
        let all = choices(External::Changed);
        assert_eq!(
            all.iter().map(|c| c.1).collect::<Vec<_>>(),
            [RELOAD, OVERWRITE, SAVE_AS]
        );
        assert_eq!(choices(External::Missing), [(Choice::SaveAs, SAVE_AS)]);
    }

    #[test]
    fn detects_then_overwrite_resumes() {
        let d = std::env::temp_dir().join(format!("ppew-writer-ext-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        let p = d.join("a.docx");
        let ed = Editor::new(Document::new_blank());
        std::fs::write(&p, save_new(ed.document()).expect("new")).expect("w");
        let (doc, mut a) = Autosave::open_docx(p.clone()).expect("open");
        let ed = Editor::new(doc);
        assert!(!a.poll());
        let mut b = std::fs::read(&p).expect("r");
        b.push(0);
        std::fs::write(&p, b).expect("w");
        assert!(a.poll(), "変更を知らせる");
        assert_eq!(a.external(), External::Changed);
        assert!(a.save(&ed, 1).is_err());
        // 控えを取れなければ受け入れない（控えの場所がファイル）。
        assert!(a.accept_overwrite(Some(&p)).is_err());
        assert_eq!(a.external(), External::Changed);
        a.accept_overwrite(Some(&d.join("backups")))
            .expect("accept");
        assert_eq!(a.external(), External::None);
        a.save(&ed, 1).expect("上書き");
        std::fs::remove_file(&p).expect("rm");
        assert!(a.poll());
        assert_eq!(a.external(), External::Missing);
    }
}
