//! 自動保存と控え（PLAN M4-T02、AC-012・AC-013）の決まり。ウィンドウなしでテストできる。
//!
//! - 手が止まって `DELAY`（2秒）後に保存する（`Autosave` が「いつ・保存してよいか」と表示を持つ）。
//! - 保存そのものは `ppew_ooxml::save_presentation`（一時ファイルに書いて差し替える）。
//! - 開いた時点の元ファイルを控えフォルダへ写す。同じファイルの控えは最新 `KEEP` 個、
//!   `MAX_AGE`（30日）より古い控えは起動時に消す（SPEC 6章）。
//! - 控え・`Status` の決まりは Sheets と共用で `ppew_ui::files` に移した（ここから出し直す）。

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};
#[cfg(test)]
use std::{
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use ppew_ooxml::SaveError;

pub use ppew_ui::files::{
    DELAY, KEEP, MAX_AGE, Status, backup_in, backup_name, file_key, list, prune_expired, writable,
};

/// SPEC 5章「エッジケース」の文言。
pub const MSG_PPT: &str = ".ppt には上書きできません。.pptx として保存してください";
pub const MSG_READONLY: &str = "この場所には保存できません。別名で保存してください";
pub const MSG_FAILED: &str = "保存できませんでした。もう一度試すか、別名で保存してください";
pub const MSG_NO_BACKUP: &str =
    "控えを作れないため、自動保存を止めています（元のファイルは上書きしません）";

/// 裏の仕事の間に編集があったので、閉じる・入れ替えるのをやめた。
pub const MSG_KEPT_OPEN: &str = "保存中に編集があったため、閉じませんでした";
pub const MSG_NOT_REOPENED: &str = "読み込み中に編集があったため、開き直しませんでした";
pub const MSG_PPT_EDITED: &str =
    "保存中に編集があったため、開き直しませんでした。もう一度別名で保存してください";

/// .ppt から .pptx への書き出しで省いた図形の知らせ（0 なら `None`）。
pub fn omitted_message(n: usize) -> Option<String> {
    (n > 0).then(|| format!("グラフなど {n} 個は .pptx に書き出せませんでした"))
}

/// 読み取り専用の印があるファイル。一時ファイルとの差し替えは通ってしまうので、書く前に断る。
pub fn locked(path: &std::path::Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.permissions().readonly())
}

/// 控えのフォルダ。macOS `~/Library/Application Support/PPEWSlides/backups`、
/// Windows `%APPDATA%\PPEWSlides\backups`。
pub fn backup_dir() -> Option<PathBuf> {
    crate::ui::recent::app_dir().map(|d| d.join("backups"))
}

/// 一度も保存していない新しい資料の控えのフォルダ（控えのフォルダの隣の `drafts`）。
pub fn drafts_dir() -> Option<PathBuf> {
    crate::ui::recent::app_dir().map(|d| d.join("drafts"))
}

pub fn is_draft(path: &std::path::Path) -> bool {
    path.parent()
        .is_some_and(|p| Some(p) == drafts_dir().as_deref())
}

/// 白紙の新しい資料を控えに書き、その場所を返す。
pub fn new_draft() -> Result<PathBuf, String> {
    let dir = drafts_dir().ok_or("控えの場所が分かりません")?;
    let draft = ppew_ui::drafts::Draft::new(&dir, "pptx").map_err(|e| e.to_string())?;
    ppew_ooxml::save_presentation_new(
        &crate::slide_ops::blank_deck(),
        draft.path(),
        ppew_ui::files::Existing::Own,
    )
    .map_err(|e| classify(&e).message)?;
    Ok(draft.path().to_path_buf())
}

/// 持ち主のいない控え（＝戻せる）と、書いた時刻。新しい順。
pub fn drafts() -> Vec<(PathBuf, u128)> {
    drafts_dir().map_or_else(Vec::new, |d| ppew_ui::drafts::list(&d, "pptx"))
}

/// `path` の今の中身を控えフォルダへ写す。できなければ偽（理由は標準エラーへ。資料の文字列は出さない）。
// mutants: untested — 本物の控えフォルダに書くので試さない。写し方は backup_in のテスト（autosave の控えのテスト）で確かめ済み
pub fn make_backup(path: &std::path::Path) -> bool {
    let Some(dir) = backup_dir() else {
        return false;
    };
    backup_in(&dir, path, std::time::SystemTime::now(), "slides", "pptx")
        .inspect_err(|e| eprintln!("控えを作れませんでした: {e}"))
        .is_ok()
}

/// 別名保存の先。拡張子が無いか .ppt なら .pptx にする（.ppt の中身では書かない）。
pub fn pptx_path(mut path: PathBuf) -> PathBuf {
    let ext = path.extension().and_then(|e| e.to_str());
    if ext.is_none_or(|e| e.eq_ignore_ascii_case("ppt")) {
        path.set_extension("pptx");
    }
    path
}

pub const MSG_SAVING_SAVE_AS: &str =
    "保存している途中なので別名で保存できませんでした。もう一度試してください";

/// 保存の失敗の扱い。`stop` なら自動保存を止める（手での保存で再開できる）。
#[derive(Debug, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    pub stop: bool,
}

/// 保存の失敗を画面の文言にする（SPEC 5章の表）。容量不足などの一時的な失敗は次の編集で再試行する。
/// 未対応の中身・壊れた部品・書けない場所は何度やっても同じなので、自動保存を止めて理由を出す。
pub fn classify(e: &SaveError) -> Failure {
    match e {
        SaveError::Io(io)
            if matches!(
                io.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
            ) =>
        {
            Failure {
                message: MSG_READONLY.into(),
                stop: true,
            }
        }
        SaveError::Io(_) | SaveError::Zip(_) => Failure {
            message: MSG_FAILED.into(),
            stop: false,
        },
        _ => Failure {
            message: format!("{e}。自動保存を止めました"),
            stop: true,
        },
    }
}

/// 窓を閉じる・終了の前にすること（Writer の close_ui と同じ決まり）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnClose {
    Close,
    /// 書いてから閉じる（書けなければ聞く）。
    Save,
    Ask,
}

/// 自動保存の状態。編集・保存の始まりと終わり・控えの完了を受け取り、保存してよいかと表示を決める。
#[derive(Debug)]
pub struct Autosave {
    /// 編集の回数と、保存が済んだ時点の回数・保存中の回数。
    edits: u64,
    saved: u64,
    saving: Option<u64>,
    last_edit: Option<Instant>,
    failed: bool,
    /// 開いた時点の控えができたか（できるまで上書きしない）。
    backed_up: bool,
    /// 自動保存を止めている理由（.ppt・未対応・書けない場所・控えなし）。
    stopped: Option<String>,
    /// 外での変更（AC-020）。選ぶまで自動保存も手での保存もしない。保存の成否では消えない。
    held: Option<&'static str>,
}

impl Autosave {
    /// 開いた直後。`legacy`（.ppt）は上書きしないので、別名で保存するまで止めておく（D-012）。
    pub fn new(legacy: bool) -> Self {
        Self {
            edits: 0,
            saved: 0,
            saving: None,
            last_edit: None,
            failed: false,
            backed_up: legacy,
            stopped: legacy.then(|| MSG_PPT.to_string()),
            held: None,
        }
    }

    pub fn edited(&mut self, now: Instant) {
        self.edits += 1;
        self.last_edit = Some(now);
    }

    pub fn dirty(&self) -> bool {
        self.edits != self.saved
    }

    pub fn stopped(&self) -> Option<&str> {
        self.held.or(self.stopped.as_deref())
    }

    /// 外での変更の知らせ（`external::External::message`）。`None` で再開。
    pub fn hold(&mut self, why: Option<&'static str>) {
        self.held = why;
    }

    /// 閉じる前に何をするか。`auto_ok` は確認なしに書いてよい画面の状態か（閲覧モードでは書かない）。
    pub fn on_close(&self, auto_ok: bool) -> OnClose {
        if !self.dirty() {
            OnClose::Close
        } else if auto_ok && self.stopped().is_none() && self.backed_up {
            OnClose::Save
        } else {
            OnClose::Ask
        }
    }

    /// 編集の回数（裏の仕事を始めてから編集が増えたかを比べる）。
    pub fn edits(&self) -> u64 {
        self.edits
    }

    pub fn saving(&self) -> bool {
        self.saving.is_some()
    }

    /// 開いた時点の控えの結果。作れなければ上書きしない。
    pub fn backup_done(&mut self, ok: bool) {
        self.backed_up = ok;
        if !ok {
            self.stopped = Some(MSG_NO_BACKUP.into());
        }
    }

    /// 保存先が別のファイルに変わった: 控えはそのファイルで取り直す（呼ぶ側が `start_backup`）。
    pub fn moved(&mut self) {
        self.backed_up = false;
    }

    /// 開いた場所に書けない。自動保存を止めて別名保存を促す（手での保存は試せる）。
    pub fn read_only(&mut self) {
        self.stopped = Some(MSG_READONLY.into());
    }

    /// 次の自動保存まで待つ時間（今すぐなら 0）。保存しない状態なら `None`。
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        if !self.dirty() || self.saving.is_some() || self.stopped().is_some() || !self.backed_up {
            return None;
        }
        let since = now.saturating_duration_since(self.last_edit?);
        Some(DELAY.saturating_sub(since))
    }

    /// 手が止まって `DELAY` 経ち、自動保存してよい。
    pub fn due(&self, now: Instant) -> bool {
        self.wait(now) == Some(Duration::ZERO)
    }

    /// 手での保存（⌘S）をしてよいか。だめなら理由。
    pub fn manual_allowed(&self) -> Result<(), &str> {
        if self.saving.is_some() {
            return Err("保存中です");
        }
        if let Some(why) = self.held {
            return Err(why);
        }
        if !self.backed_up {
            return Err(self.stopped.as_deref().unwrap_or("控えを作っています"));
        }
        Ok(())
    }

    /// 保存を始める。終わったら `finished` に渡す印を返す。
    pub fn begin(&mut self) -> u64 {
        self.saving = Some(self.edits);
        self.edits
    }

    /// 保存を始めたが書かなかった（書く直前に外での変更に気づいた）。保存済みにはしない。
    pub fn cancelled(&mut self) {
        self.saving = None;
    }

    /// 保存が終わった。失敗は文言を返す（止めるものは止める）。
    pub fn finished(&mut self, token: u64, result: Result<(), Failure>) -> Option<String> {
        self.saving = None;
        match result {
            Ok(()) => {
                self.saved = token;
                self.failed = false;
                self.stopped = None;
                None
            }
            Err(f) => {
                self.failed = true;
                if f.stop {
                    self.stopped = Some(f.message.clone());
                }
                Some(f.message)
            }
        }
    }

    pub fn status(&self) -> Status {
        if self.saving.is_some() {
            Status::Saving
        } else if self.failed {
            Status::Failed
        } else if self.dirty() {
            Status::Dirty
        } else {
            Status::Saved
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::model::Presentation;
    use ppew_core::package::{Limits, Package, open_package_bytes};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ppew-autosave-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name)
    }

    fn load(bytes: &[u8]) -> (Package, Presentation) {
        let pkg = open_package_bytes(bytes.to_vec(), &Limits::default()).unwrap();
        let pres = ppew_ooxml::load_presentation(&pkg).unwrap();
        (pkg, pres)
    }

    /// 1つ目の図形を右へ1pt動かした資料（保存すると本体が変わる編集）。
    fn moved(base: &Presentation) -> Presentation {
        let mut p = base.clone();
        let s = p
            .slides
            .iter_mut()
            .flat_map(|s| s.shapes.iter_mut())
            .find(|s| !s.inherited)
            .unwrap();
        s.transform.rect.x.0 += 12700;
        p
    }

    #[test]
    fn autosave_on_close_follows_writer_rules() {
        let t = Instant::now();
        let mut a = Autosave::new(false);
        assert_eq!(a.on_close(false), OnClose::Close, "変えていなければ閉じる");
        a.edited(t);
        assert_eq!(a.on_close(true), OnClose::Ask, "控えが無いうちは書かない");
        a.backup_done(true);
        assert_eq!(a.on_close(true), OnClose::Save);
        assert_eq!(a.on_close(false), OnClose::Ask, "閲覧中");
        a.begin();
        assert_eq!(a.on_close(true), OnClose::Save, "保存中でも書き切る");
        a.cancelled();
        a.hold(Some("外で変わりました"));
        assert_eq!(a.on_close(true), OnClose::Ask);
        a.hold(None);
        a.read_only();
        assert_eq!(a.on_close(true), OnClose::Ask);
        let mut ppt = Autosave::new(true);
        ppt.edited(t);
        assert_eq!(ppt.on_close(true), OnClose::Ask, ".ppt は別名で保存");
    }

    #[test]
    fn autosave_atomic_waits_two_seconds() {
        let t0 = Instant::now();
        let mut a = Autosave::new(false);
        assert_eq!(a.status(), Status::Saved);
        assert_eq!(a.wait(t0), None, "何も変えていなければ保存しない");
        a.edited(t0);
        assert_eq!(a.wait(t0), None, "控えができるまで上書きしない");
        a.backup_done(true);
        assert_eq!(a.status(), Status::Dirty);
        assert!(!a.due(t0 + Duration::from_millis(1999)));
        assert_eq!(
            a.wait(t0 + Duration::from_millis(500)),
            Some(Duration::from_millis(1500))
        );
        // 手を動かし続けると待ち直す。
        a.edited(t0 + Duration::from_secs(1));
        assert!(!a.due(t0 + Duration::from_secs(2)));
        assert!(a.due(t0 + Duration::from_secs(3)));
        let token = a.begin();
        assert_eq!(a.status(), Status::Saving);
        assert!(!a.due(t0 + Duration::from_secs(9)), "保存中は重ねない");
        assert!(a.manual_allowed().is_err());
        // 保存中の編集は、終わった後もう一度保存する。
        a.edited(t0 + Duration::from_millis(3100));
        assert_eq!(a.finished(token, Ok(())), None);
        assert_eq!(a.status(), Status::Dirty);
        assert!(a.due(t0 + Duration::from_millis(5100)));
        let token = a.begin();
        a.finished(token, Ok(()));
        assert_eq!(a.status(), Status::Saved);
        assert_eq!(a.wait(t0 + Duration::from_secs(60)), None);
    }

    /// 読めなかったノートを変えた保存の断り（ppew-ooxml の Unsupported）は、自動保存を止めて理由を出す。
    #[test]
    fn autosave_stops_on_unreadable_notes() {
        let f = classify(&SaveError::Unsupported(
            "このスライドのノートは開いた時に読めなかったため、ノートを変えて保存できません",
        ));
        assert!(f.stop);
        assert_eq!(
            f.message,
            "保存できませんでした（このスライドのノートは開いた時に読めなかったため、ノートを変えて保存できません）。自動保存を止めました"
        );
    }

    #[test]
    fn autosave_atomic_failures() {
        let t0 = Instant::now();
        let mut a = Autosave::new(false);
        a.backup_done(true);
        a.edited(t0);
        // 容量不足など: 文言を出し、次の編集で再試行する。
        let token = a.begin();
        let full = classify(&SaveError::Io(io::Error::other("disk full")));
        assert_eq!(a.finished(token, Err(full)).as_deref(), Some(MSG_FAILED));
        assert_eq!(a.status(), Status::Failed);
        a.edited(t0 + Duration::from_secs(1));
        assert!(a.due(t0 + Duration::from_secs(3)));
        // 未対応の中身: 止めて理由を出す。手での保存は試せる。
        let token = a.begin();
        let f = classify(&SaveError::Unsupported("新しいグラフ"));
        assert!(f.stop);
        assert_eq!(
            a.finished(token, Err(f)).as_deref(),
            Some("保存できませんでした（新しいグラフ）。自動保存を止めました")
        );
        a.edited(t0 + Duration::from_secs(4));
        assert!(!a.due(t0 + Duration::from_secs(60)));
        assert!(a.manual_allowed().is_ok());
        let token = a.begin();
        a.finished(token, Ok(()));
        assert_eq!(a.stopped(), None, "保存できたら再開する");
        // 書けない場所。
        let ro = classify(&SaveError::Io(io::ErrorKind::PermissionDenied.into()));
        assert_eq!(
            ro,
            Failure {
                message: MSG_READONLY.into(),
                stop: true,
            }
        );
        // 控えを作れなければ上書きしない（手でも）。
        let mut b = Autosave::new(false);
        b.backup_done(false);
        b.edited(t0);
        assert!(!b.due(t0 + Duration::from_secs(9)));
        assert_eq!(b.manual_allowed(), Err(MSG_NO_BACKUP));
    }

    #[test]
    fn autosave_atomic_ppt_waits_for_save_as() {
        let t0 = Instant::now();
        let mut a = Autosave::new(true);
        assert_eq!(a.stopped(), Some(MSG_PPT));
        a.edited(t0);
        assert!(!a.due(t0 + Duration::from_secs(9)));
        assert!(a.manual_allowed().is_ok(), "別名保存へ進める");
        assert_eq!(omitted_message(0), None);
        assert_eq!(
            omitted_message(2).as_deref(),
            Some("グラフなど 2 個は .pptx に書き出せませんでした")
        );
        assert_eq!(pptx_path("/a/b.ppt".into()), PathBuf::from("/a/b.pptx"));
        assert_eq!(pptx_path("/a/b".into()), PathBuf::from("/a/b.pptx"));
        assert_eq!(pptx_path("/a/b.PPTX".into()), PathBuf::from("/a/b.PPTX"));
    }

    #[test]
    fn autosave_atomic_backups_keep_ten_and_expire() {
        let dir = tmp("backups");
        let bdir = dir.join("backups");
        let a = dir.join("資料.v2.pptx");
        let b = dir.join("other.pptx");
        fs::write(&a, b"A0").unwrap();
        fs::write(&b, b"B").unwrap();
        let t0 = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        for i in 0..12u64 {
            fs::write(&a, format!("A{i}")).unwrap();
            backup_in(&bdir, &a, t0 + Duration::from_secs(i), "slides", "pptx").unwrap();
        }
        let first_b = backup_in(&bdir, &b, t0, "slides", "pptx").unwrap();
        let mut names: Vec<_> = list(&bdir).unwrap();
        names.sort_by_key(|(_, _, t)| *t);
        let of_a: Vec<_> = names
            .iter()
            .filter(|(_, k, _)| *k == file_key(&a))
            .collect();
        assert_eq!(of_a.len(), KEEP, "同じファイルは最新10個");
        // 残ったのは新しい10個（中身 A2〜A11）で、別のファイルの控えは消さない。
        assert_eq!(fs::read(&of_a[0].0).unwrap(), b"A2");
        assert_eq!(fs::read(&of_a[9].0).unwrap(), b"A11");
        assert!(first_b.exists());
        assert!(
            of_a[0]
                .0
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("資料.v2.")
        );
        // 書きかけ・控え以外の物は数えず、消さない。
        fs::write(bdir.join(".x.partial"), b"").unwrap();
        fs::write(bdir.join("memo.txt"), b"").unwrap();
        // 30日ちょうどは残し、それより古いものを消す。
        let now = t0 + Duration::from_secs(5) + MAX_AGE;
        assert_eq!(
            prune_expired(&bdir, now).unwrap(),
            3,
            "A2〜A4（t0+2〜t0+4）。B はたった1つなので古くても残る"
        );
        let left = list(&bdir).unwrap();
        assert_eq!(left.len(), 8);
        assert!(first_b.exists());
        assert!(bdir.join("memo.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn autosave_atomic_backup_failure() {
        let dir = tmp("nobackup");
        let missing = dir.join("none.pptx");
        assert!(
            backup_in(
                &dir.join("b"),
                &missing,
                SystemTime::now(),
                "slides",
                "pptx"
            )
            .is_err()
        );
        assert!(
            list(&dir.join("b")).unwrap().is_empty(),
            "書きかけを残さない"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// 控えのフォルダは本人だけ（Unix で 0700）。古い控えを1つ消せなくても、新しい控えができれば成功。
    #[test]
    fn autosave_backup_private_and_prune_failure_tolerated() {
        let dir = tmp("prune-fail");
        let original = dir.join("a.pptx");
        fs::write(&original, b"x").unwrap();
        let backups = dir.join("b");
        let key = file_key(&original);
        let t0 = SystemTime::now() - Duration::from_secs(3600);
        for i in 0..KEEP as u64 {
            fs::write(&original, [i as u8]).unwrap();
            backup_in(
                &backups,
                &original,
                t0 + Duration::from_secs(i),
                "slides",
                "pptx",
            )
            .unwrap();
        }
        // 一番古い控えの名前で、消せないもの（フォルダ）を置く。
        let stuck = backups.join(backup_name(
            &original,
            &key,
            t0 - Duration::from_secs(10),
            "slides",
            "pptx",
        ));
        fs::create_dir(&stuck).unwrap();
        let made = backup_in(&backups, &original, SystemTime::now(), "slides", "pptx").unwrap();
        assert!(made.exists());
        assert!(stuck.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&backups).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    /// 保存失敗の表示は色だけに頼らず、次にできることを書く。
    #[test]
    fn autosave_failed_label_says_retry() {
        assert!(Status::Failed.label().starts_with("保存失敗（再試行は "));
        assert!(Status::Failed.label().ends_with("S）"));
    }

    #[test]
    fn autosave_readonly_location() {
        let dir = tmp("readonly");
        let f = dir.join("a.pptx");
        fs::write(&f, b"x").unwrap();
        assert!(writable(&f));
        assert!(
            list(&dir).unwrap().is_empty() && fs::read_dir(&dir).unwrap().count() == 1,
            "試しファイルを残さない"
        );
        let mut perm = fs::metadata(&f).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(&f, perm).unwrap();
        assert!(!writable(&f));
        assert!(!writable(&dir.join("no-such-dir").join("a.pptx")));
        let mut a = Autosave::new(false);
        a.backup_done(true);
        a.read_only();
        a.edited(Instant::now());
        assert_eq!(a.stopped(), Some(MSG_READONLY));
        assert_eq!(a.wait(Instant::now() + DELAY), None, "自動保存しない");
        let _ = fs::remove_dir_all(&dir);
    }

    /// 子プロセスとして呼ばれたとき: 編集前・編集後を交互に保存し続ける（親が強制終了する）。
    const CHILD: &str = "PPEW_AUTOSAVE_CHILD";

    #[test]
    fn autosave_atomic_kill_during_save() {
        let original = fs::read(fixture("basic.pptx")).unwrap();
        let (pkg, base) = load(&original);
        let edited = moved(&base);
        if let Some(path) = std::env::var_os(CHILD) {
            loop {
                for pres in [&edited, &base] {
                    ppew_ooxml::save_presentation(
                        &pkg,
                        &base,
                        pres,
                        &path,
                        ppew_ui::files::Existing::Own,
                    )
                    .unwrap();
                }
            }
        }
        let after = ppew_ooxml::save_presentation_to_vec(&pkg, &base, &edited).unwrap();
        let before = ppew_ooxml::save_presentation_to_vec(&pkg, &base, &base).unwrap();
        assert_ne!(before, after);
        let dir = tmp("kill");
        let path = dir.join("main.pptx");
        for round in 0..5u64 {
            fs::write(&path, &original).unwrap();
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "autosave::tests::autosave_atomic_kill_during_save",
                ])
                .env(CHILD, &path)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap();
            // 子が保存を始めてから、書き込みの途中に当たるよう終了の時刻をずらす。
            let start = Instant::now();
            while fs::read(&path).is_ok_and(|b| b == original)
                && start.elapsed() < Duration::from_secs(20)
            {
                std::thread::sleep(Duration::from_millis(2));
            }
            std::thread::sleep(Duration::from_millis(round * 7));
            child.kill().unwrap();
            child.wait().unwrap();
            let now = fs::read(&path).unwrap();
            assert!(
                now == original || now == before || now == after,
                "{round}: 本体が保存前・保存後のどちらでもない"
            );
            load(&now);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn autosave_atomic_failed_write_keeps_original() {
        let original = fs::read(fixture("basic.pptx")).unwrap();
        let (pkg, base) = load(&original);
        let dir = tmp("fail");
        // 書けない先（フォルダが無い）: 本体（別の場所）は変わらず、失敗は再試行の文言になる。
        let path = dir.join("main.pptx");
        fs::write(&path, &original).unwrap();
        let e = ppew_ooxml::save_presentation(
            &pkg,
            &base,
            &moved(&base),
            dir.join("no/x.pptx"),
            ppew_ui::files::Existing::Own,
        )
        .unwrap_err();
        assert_eq!(classify(&e).message, MSG_FAILED);
        assert_eq!(fs::read(&path).unwrap(), original);
        // 保存できた後も、同じ pkg・base で何度でも保存できる（D-015: 差し替えない）。
        let edited = moved(&base);
        ppew_ooxml::save_presentation(&pkg, &base, &edited, &path, ppew_ui::files::Existing::Own)
            .unwrap();
        ppew_ooxml::save_presentation(&pkg, &base, &edited, &path, ppew_ui::files::Existing::Own)
            .unwrap();
        let (_, reread) = load(&fs::read(&path).unwrap());
        let x = |p: &Presentation| {
            p.slides
                .iter()
                .flat_map(|s| s.shapes.iter())
                .find(|s| !s.inherited)
                .map(|s| s.transform.rect.x)
        };
        assert_eq!(x(&reread), x(&edited));
        assert!(
            fs::read_dir(&dir)
                .unwrap()
                .all(|e| { !e.unwrap().file_name().to_string_lossy().ends_with(".tmp") })
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
