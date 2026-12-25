//! 外での変更の3択（WR-M5-2b。D-075・WD-15。Sheets の外での変更と同じ形）。
//! 見張り（`Watcher`）は `ppew_ui::files`。ここは選択肢・文言・選んだ後の状態だけ（ウィンドウなし）。

use crate::autosave::{Autosave, External, Stamp};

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

/// 閉じる・開くときに問うか（保存していない変更がある）。
pub fn ask_before_leaving(dirty: bool) -> bool {
    dirty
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

    /// 「このまま上書き」: いまの形を受け入れ、次の保存で外の変更を上書きする。
    pub fn accept_overwrite(&mut self) {
        self.wait();
        let now = self.path().and_then(Stamp::read);
        self.watcher.saved(now);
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
        a.accept_overwrite();
        assert_eq!(a.external(), External::None);
        a.save(&ed, 1).expect("上書き");
        std::fs::remove_file(&p).expect("rm");
        assert!(a.poll());
        assert_eq!(a.external(), External::Missing);
    }
}
