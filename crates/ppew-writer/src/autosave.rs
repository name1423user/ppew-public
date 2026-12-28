//! 保存・自動保存・控え（WR-M5-2a。ウィンドウなしでテストできる）。
//! 控え・見張り・差し替えは `ppew_ui::files`（D-059・D-067）を Slides・Sheets と共用する。
//!
//! - 手が止まって `DELAY`（2秒）後に、開いた時の .docx と今の編集から `save_edited` で作ったバイト列を書く。
//!   自動保存の .docx は、文書の写しを裏のスレッドに渡して作って書く。差し替える前に、作った .docx を読み直して
//!   画面の文章・書式とハッシュで比べ、書いた一時ファイルも読み直して比べる。
//!   書くのは一時ファイルで、書き切ってから差し替える（強制終了しても本体は壊れない）。
//! - 開いた時点の元ファイルを控えへ写す（最新10個・30日）。控えを作れなければ上書きしない。
//! - 外で変わったら選ぶまで保存しない（`external_change`）。.doc・.rtf と、置換して開いた .txt・.md は上書きしない（別名保存でも）。
//!
//! shortcut: ⌘S・閉じる時・.txt・.md は画面のスレッドで書く（終わりを待つ操作と、軽い形式）。

use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Instant, SystemTime};

use ppew_core::links::Link;
use ppew_core::package::{Limits, Package, open_package};
use ppew_wml::docx::load_package;
use ppew_wml::edit::Editor;
use ppew_wml::export::{save_html, save_rtf};
use ppew_wml::formats::{
    DocmSaveAs, Format, MAX_TEXT_BYTES, docm_save_as_target, load_markdown_limited,
    load_text_limited,
};
use ppew_wml::linked::{LinkedNumbers, load_links, write_links};
use ppew_wml::model::Document;
use ppew_wml::save::{SaveCheck, reads_back, save_edited_with, save_new};
use ppew_wml::save_text::{SaveTextError, TextFormat, detect_format, save_md, save_txt};

use crate::drafts::{self, Draft};

pub use ppew_ui::files::{
    DELAY, External, MSG_NO_TARGET_BACKUP, POLL, Saved, Stamp, Status, Watcher, backup_in,
    keep_before_overwrite, prune_expired, writable,
};

/// .doc・.rtf を開いたときの帯。読み込まない中身があることも伝える。
pub const MSG_OLD_FORMAT: &str = "この形式は一部の中身（ヘッダーとフッター・コメント・浮かせた図など）や書式を読み込みません。上書きはしないので「別名で保存」で .docx にしてください";
pub const MSG_NO_OVERWRITE: &str =
    "この形式には上書きしません。「別名で保存」で .docx として保存してください";
pub const MSG_KEEP_ORIGINAL: &str = "元のファイルは上書きしません。別の名前で保存してください";
pub const MSG_NO_BACKUP: &str =
    "控えを作れないため、自動保存を止めています（元のファイルは上書きしません）";
pub const MSG_READONLY: &str = "この場所には保存できません。別名で保存してください";
pub const MSG_MACRO_KEEP: &str =
    "マクロを含むため .docm のまま保存してください（マクロは消しません）";
pub const MSG_NO_PATH: &str = "保存先がまだありません。別名で保存してください";
pub const MSG_MISMATCH: &str =
    "保存した内容が画面と合わないため、書き込みをやめました（元のファイルは残っています）";
const MSG_THREAD: &str = "保存の処理が途中で止まりました";

/// .docx を作るのに要る物。
struct DocxJob {
    pkg: Option<Package>,
    /// 開いた時に読んだ本文（打つたびの確認と共用）。
    kept: Option<Arc<SaveCheck>>,
    links: Vec<Link>,
    had_links: bool,
    /// 作った .docx を読み直して比べる（終了前の退避だけは、合わなくても残す）。
    verify: bool,
    /// テストで、作ったバイト列をわざと壊す。
    #[cfg(test)]
    tamper: Option<fn(&mut Vec<u8>)>,
}

impl DocxJob {
    /// 読み直して合わなければ、読み置きを使わずに作り直し、それでも合わなければ断る。
    fn build(&self, ed: &Editor) -> Result<Vec<u8>, String> {
        for kept in [self.kept.as_deref(), None] {
            let bytes = match &self.pkg {
                Some(pkg) => save_edited_with(pkg, ed, kept),
                None => save_new(ed.document()),
            }
            .map_err(|e| e.to_string())?;
            // つながった数字の一覧も書く（通さないと一覧が消える）。
            #[cfg_attr(not(test), allow(unused_mut))]
            let mut bytes = if self.links.is_empty() && !self.had_links {
                bytes
            } else {
                write_links(bytes, &self.links).map_err(|e| e.to_string())?
            };
            #[cfg(test)]
            if let Some(f) = self.tamper {
                f(&mut bytes);
            }
            if !self.verify || reads_back(ed.document(), &bytes) {
                return Ok(bytes);
            }
        }
        Err(MSG_MISMATCH.into())
    }
}

/// 一時ファイルに書き、読み直して同じバイト列か確かめる。
fn write_checked(f: &mut std::fs::File, bytes: &[u8]) -> std::io::Result<()> {
    f.write_all(bytes)?;
    f.rewind()?;
    let mut back = Vec::with_capacity(bytes.len());
    f.read_to_end(&mut back)?;
    if back != bytes {
        return Err(std::io::Error::other(
            "書いたファイルを読み直すと中身が違います",
        ));
    }
    Ok(())
}

type Written = Result<Saved, String>;

/// 裏で走っている自動保存。
struct Pending {
    rev: u64,
    thread: JoinHandle<Written>,
}

/// 上書きしない形式（.doc・.rtf・.txt・.md）の理由。
pub fn overwrite_refusal(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    matches!(ext.as_str(), "doc" | "rtf").then_some(MSG_NO_OVERWRITE)
}

/// 別名で保存の選択画面で打たれた名前の行き先。書く形式の拡張子でなければ（「議事録 12.22」・拡張子なし）
/// 後ろに足す。足した名前は選択画面の上書き確認を通っていないので、既にあれば先に控える。
pub fn save_as_target(
    typed: PathBuf,
    has_macros: bool,
    backups: Option<&Path>,
) -> Result<PathBuf, String> {
    let word = typed
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("docx") || e.eq_ignore_ascii_case("docm"));
    if word || text_kind(&typed).is_some() {
        return Ok(typed);
    }
    let mut name = typed.into_os_string();
    name.push(if has_macros { ".docm" } else { ".docx" });
    let target = PathBuf::from(name);
    if target.exists() {
        let kept = backups.map(|d| {
            backup_in(d, &target, SystemTime::now(), "writer", "docx")
                .inspect_err(|e| eprintln!("控えを作れませんでした: {e}"))
        });
        if !matches!(kept, Some(Ok(_))) {
            return Err(MSG_NO_TARGET_BACKUP.into());
        }
    }
    Ok(target)
}

/// パスの文字列でなく実体が同じか（大文字小文字・シンボリックリンク・ハードリンク）。
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |p| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
        id(a).is_some_and(|i| id(b) == Some(i))
    }
    #[cfg(not(unix))]
    {
        let id = |p| std::fs::canonicalize(p).ok();
        id(a).is_some_and(|i| id(b) == Some(i))
    }
}

/// 読む前に大きさを見る（上限超えはメモリへ読まずに断る）。
fn check_len(path: &Path) -> Result<(), String> {
    let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len > MAX_TEXT_BYTES as u64 {
        return Err("このファイルは大きすぎて開けません".into());
    }
    Ok(())
}

/// .txt・.md を開いたときの保存のための記録（WR-M5-1g）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TextState {
    md: bool,
    /// .txt の元の文字コード・改行。
    fmt: TextFormat,
    /// 読めない文字を置き換えて開いた。
    replaced: bool,
}

const MSG_UNENCODABLE: &str =
    "元の文字コードで書けない文字があるため、上書きしません。「別名で保存」で .docx にしてください";

fn text_kind(path: &Path) -> Option<bool> {
    match Format::from_extension(path.extension()?.to_str()?)? {
        Format::Txt => Some(false),
        Format::Md => Some(true),
        _ => None,
    }
}

/// 控えのフォルダ。macOS `~/Library/Application Support/PPEWWriter/backups`、Windows `%APPDATA%\PPEWWriter\backups`。
// mutants: untested — 本物の環境変数を読む入口だけ（中身は backup_dir_with でテスト済み）
pub fn backup_dir() -> Option<PathBuf> {
    backup_dir_with(crate::recent::env)
}

fn backup_dir_with(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    crate::recent::app_dir_with(var).map(|d| d.join("backups"))
}

/// 開いた時点の控えを作る。作れたら真。
// mutants: untested — 本物の控えフォルダに書く入口だけ（中身は backup_in でテスト済み）
fn make_backup(path: &Path) -> bool {
    let Some(dir) = backup_dir() else {
        return false;
    };
    backup_in(&dir, path, SystemTime::now(), "writer", "docx")
        .inspect_err(|e| eprintln!("控えを作れませんでした: {e}"))
        .is_ok()
}

/// 開いている文書の保存の状態。
fn backup_text(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("txt");
    let Some(dir) = backup_dir() else {
        return false;
    };
    backup_in(&dir, path, SystemTime::now(), "writer", ext)
        .inspect_err(|e| eprintln!("控えを作れませんでした: {e}"))
        .is_ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnClose {
    Close,
    /// 書いてから閉じる（書けなければ聞く）。
    Save,
    Ask,
}

pub struct Autosave {
    path: Option<PathBuf>,
    /// 開いた時の .docx（新しい文書は無い）。
    pkg: Option<Package>,
    /// つながった数字（UX-03）。.docx に書くときは必ず [`Self::docx`] を通す。
    pub linked: LinkedNumbers,
    /// 開いた .docx に一覧があった（全部消えても書き直す）。
    had_links: bool,
    text: Option<TextState>,
    /// 上書きしないと決めて開いた元。別名で保存した後も守る。
    protected: Option<PathBuf>,
    pub(crate) watcher: Watcher,
    saved_rev: u64,
    last_edit: Option<Instant>,
    /// 自動保存を止めている理由（上書きしない形式・控えが無い・書けない場所）。
    held: Option<&'static str>,
    /// 直近の保存の失敗（次に成功したら消える）。
    pub failed: Option<String>,
    kept: Option<Arc<SaveCheck>>,
    pending: Option<Pending>,
    /// 保存先の無い書類の控えと、そこに書いた版。
    pub(crate) draft: Option<(Draft, Option<u64>)>,
    /// 終了前の退避: 読み直しが合わなくても書く。
    pub(crate) keep_unverified: bool,
    #[cfg(test)]
    tamper: Option<fn(&mut Vec<u8>)>,
}

impl Drop for Autosave {
    /// 書いている途中で捨てない。
    fn drop(&mut self) {
        self.wait();
    }
}

impl Autosave {
    /// まだ保存先の無い新しい文書。
    pub fn new_document() -> Self {
        Self {
            path: None,
            pkg: None,
            linked: LinkedNumbers::new(&Document::new_blank(), vec![]),
            had_links: false,
            text: None,
            protected: None,
            watcher: Watcher::new(None),
            saved_rev: 0,
            last_edit: None,
            held: Some(MSG_NO_PATH),
            failed: None,
            kept: None,
            pending: None,
            draft: None,
            keep_unverified: false,
            #[cfg(test)]
            tamper: None,
        }
    }

    /// .docx 以外（.doc・.rtf）は先頭バイトで分け、読んだ文書を別名保存でだけ書ける形で開く（上書きは断る）。
    fn open_by_head(path: PathBuf) -> Result<(Document, Self), String> {
        use std::io::Read;
        let mut head = [0u8; 8];
        let n = std::fs::File::open(&path)
            .and_then(|mut f| f.read(&mut head))
            .map_err(|e| e.to_string())?;
        let head = &head[..n];
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        let docx_name = matches!(ext.as_deref(), Some("docx" | "docm"));
        let ole = !docx_name && ppew_wml::legacy::is_ole(head);
        let rtf = !docx_name && head.starts_with(b"{\\rtf");
        if !ole && !rtf {
            return Self::open_docx(path);
        }
        check_len(&path)?;
        let stamp = Stamp::read(&path);
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        let loaded = if ole {
            ppew_wml::legacy::load_doc_limited(&bytes, MAX_TEXT_BYTES)
        } else {
            ppew_wml::rtf::load_rtf_limited(&bytes, MAX_TEXT_BYTES)
        }
        .map_err(|e| e.to_string())?;
        // .doc・.rtf は上書きしない。控えは拡張子のまま取る。
        let held = Some(if backup_text(&path) {
            MSG_OLD_FORMAT
        } else {
            MSG_NO_BACKUP
        });
        let linked = LinkedNumbers::new(&loaded.doc, vec![]);
        Ok((
            loaded.doc,
            Self {
                linked,
                had_links: false,
                protected: Some(path.clone()),
                path: Some(path),
                pkg: None,
                text: None,
                watcher: Watcher::new(stamp),
                saved_rev: 0,
                last_edit: None,
                held,
                failed: None,
                kept: None,
                pending: None,
                draft: None,
                keep_unverified: false,
                #[cfg(test)]
                tamper: None,
            },
        ))
    }

    /// .docx を開く。読む前の形を覚え（読む間の変更も外での変更として拾う）、控えを作る。
    pub fn open_docx(path: PathBuf) -> Result<(Document, Self), String> {
        let stamp = Stamp::read(&path);
        let pkg = open_package(&path, &Limits::default()).map_err(|e| e.to_string())?;
        let doc = load_package(&pkg).map_err(|e| e.to_string())?;
        let held = if let Some(why) = overwrite_refusal(&path) {
            Some(why)
        } else if !writable(&path) {
            Some(MSG_READONLY)
        } else if !make_backup(&path) {
            Some(MSG_NO_BACKUP)
        } else {
            None
        };
        let links = load_links(&pkg);
        let had_links = !links.is_empty();
        let linked = LinkedNumbers::new(&doc, links);
        Ok((
            doc,
            Self {
                linked,
                had_links,
                protected: held.map(|_| path.clone()),
                path: Some(path),
                pkg: Some(pkg),
                text: None,
                watcher: Watcher::new(stamp),
                saved_rev: 0,
                last_edit: None,
                held,
                failed: None,
                kept: None,
                pending: None,
                draft: None,
                keep_unverified: false,
                #[cfg(test)]
                tamper: None,
            },
        ))
    }

    /// 控え（保存していない新しい書類）を開き直す。保存先はまだ無いまま。
    fn open_draft(path: PathBuf) -> Result<(Document, Self), String> {
        let draft = Draft::claim(path.clone()).map_err(|e| e.to_string())?;
        let pkg = open_package(&path, &Limits::default()).map_err(|e| e.to_string())?;
        let doc = load_package(&pkg).map_err(|e| e.to_string())?;
        let mut save = Self::new_document();
        save.linked = LinkedNumbers::new(&doc, load_links(&pkg));
        save.had_links = !load_links(&pkg).is_empty();
        save.pkg = Some(pkg);
        // どの版とも違うので「未保存」になる。
        save.saved_rev = u64::MAX;
        save.draft = Some((draft, None));
        Ok((doc, save))
    }

    /// 拡張子で .txt・.md なら元のバイト列を読んで開く。それ以外は先頭バイトで .doc（OLE）・.rtf・.docx を分ける。
    pub fn open(path: PathBuf) -> Result<(Document, Self), String> {
        if drafts::is_draft(&path) {
            return Self::open_draft(path);
        }
        let Some(md) = text_kind(&path) else {
            return Self::open_by_head(path);
        };
        check_len(&path)?;
        let stamp = Stamp::read(&path);
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        let loaded = if md {
            load_markdown_limited(&bytes, MAX_TEXT_BYTES)
        } else {
            load_text_limited(&bytes, MAX_TEXT_BYTES)
        }
        .map_err(|e| e.to_string())?;
        let held = if !loaded.replaced && !writable(&path) {
            Some(MSG_READONLY)
        } else if !backup_text(&path) {
            Some(MSG_NO_BACKUP)
        } else {
            loaded.replaced.then_some(MSG_NO_OVERWRITE)
        };
        let state = TextState {
            md,
            fmt: detect_format(&bytes),
            replaced: loaded.replaced,
        };
        let linked = LinkedNumbers::new(&loaded.doc, vec![]);
        Ok((
            loaded.doc,
            Self {
                linked,
                had_links: false,
                protected: held.map(|_| path.clone()),
                path: Some(path),
                pkg: None,
                text: Some(state),
                watcher: Watcher::new(stamp),
                saved_rev: 0,
                last_edit: None,
                held,
                failed: None,
                kept: None,
                pending: None,
                draft: None,
                keep_unverified: false,
                #[cfg(test)]
                tamper: None,
            },
        ))
    }

    /// 開いた時の .docx（出す前の点検が作成者名を読む）。
    pub fn package(&self) -> Option<&Package> {
        self.pkg.as_ref()
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// 別名で保存の先にできない理由。
    fn refusal(&self, target: &Path) -> Option<&'static str> {
        // リンクの指す先の拡張子も見る。
        let real = std::fs::canonicalize(target).ok();
        overwrite_refusal(target)
            .or_else(|| real.as_deref().and_then(overwrite_refusal))
            .or_else(|| {
                self.protected
                    .as_deref()
                    .is_some_and(|p| p == target || same_file(p, target))
                    .then_some(MSG_KEEP_ORIGINAL)
            })
    }

    /// PDF の書き出し先にできない理由（開いている本体・上書きしない元・.doc・.rtf）。
    pub fn export_refusal(&self, target: &Path) -> Option<&'static str> {
        let current = self
            .path
            .as_deref()
            .is_some_and(|p| p == target || same_file(p, target));
        // .rtf は、まだ無いファイルなら写しを書ける（今ある .rtf は上書きしない）。
        let new_rtf = target
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("rtf"))
            && !target.exists();
        (current || (!new_rtf && self.refusal(target).is_some())).then_some(MSG_KEEP_ORIGINAL)
    }

    /// 別名で保存の選択画面に出す名前（断る名前は出さない）。
    pub fn suggested_name(&self) -> String {
        let Some(path) = self.path.as_deref() else {
            return "無題.docx".into();
        };
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
        if self.refusal(path).is_none() {
            return name(path).unwrap_or_else(|| "無題.docx".into());
        }
        let docx = path.with_extension("docx");
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        match name(&docx) {
            Some(n) if self.refusal(&docx).is_none() => n,
            _ => format!("{stem} のコピー.docx"),
        }
    }

    /// 文書が変わった（`rev` は `TextInput::rev`）。
    pub fn edited(&mut self, rev: u64, now: Instant) {
        if rev != self.saved_rev {
            self.last_edit = Some(now);
        }
    }

    pub fn dirty(&self, rev: u64) -> bool {
        rev != self.saved_rev
    }

    /// 勝手に書いてよい状態か（保存先があり、止める理由も外での変更も無い）。
    fn can_write(&self) -> bool {
        self.path.is_some() && self.held.is_none() && self.watcher.state() == External::None
    }

    /// ウィンドウを閉じる・終了の前に何をするか。`auto_ok` は確認なしに書いてよい画面の状態か。
    pub fn on_close(&self, rev: u64, auto_ok: bool) -> OnClose {
        // 外で消された文書は、編集していなくてもここにしか無いので聞く（終了の直前なら退避する）。
        if self.path().is_some_and(|p| Stamp::read(p).is_none()) {
            OnClose::Ask
        } else if !self.dirty(rev) {
            OnClose::Close
        } else if auto_ok && self.can_write() {
            OnClose::Save
        } else {
            OnClose::Ask
        }
    }

    /// 自動保存の時か（手が止まって `DELAY` 経った）。
    pub fn due(&self, rev: u64, now: Instant) -> bool {
        self.pending.is_none()
            && self.dirty(rev)
            && self.can_write()
            && self
                .last_edit
                .is_some_and(|t| now.duration_since(t) >= DELAY)
    }

    /// 控えを書く時か（本体に書けない間の編集があり、手が止まって `DELAY` 経った）。
    /// 書けないのは、保存先が無い・上書きしない形式・控えが無い・読み取り専用・外で変更されて選択待ち・
    /// 保存の失敗・`auto_ok` でない（.md の確認前・閲覧中）。Sheets の `draft_pending` と同じ決まり。
    pub fn draft_due(&self, rev: u64, now: Instant, auto_ok: bool) -> bool {
        self.pending.is_none()
            && self.dirty(rev)
            && (!auto_ok || !self.can_write() || self.failed.is_some())
            && self.draft.as_ref().is_none_or(|(_, r)| *r != Some(rev))
            // 失敗した後は `last_edit` を消すことがある。
            && (self.failed.is_some()
                || self
                    .last_edit
                    .is_some_and(|t| now.duration_since(t) >= DELAY))
    }

    /// shortcut: 画面のスレッドで作る。大きい新規書類で引っかかるようなら自動保存と同じ裏のスレッドへ。
    pub fn write_draft(&mut self, ed: &Editor, rev: u64) -> Result<(), String> {
        let mut job = self.job(ed);
        job.verify = false;
        let bytes = job.build(ed)?;
        let failed = |e: std::io::Error| format!("控えを作れませんでした（{e}）");
        if self.draft.is_none() {
            self.draft = Some((drafts::new().map_err(failed)?, None));
        }
        if let Some((draft, at)) = &mut self.draft {
            draft.write(&bytes).map_err(failed)?;
            *at = Some(rev);
        }
        Ok(())
    }

    /// 保存した・捨てると決めた時に控えを消す。
    pub fn discard_draft(&mut self) {
        if let Some((draft, _)) = self.draft.take() {
            draft.remove();
        }
    }

    /// 止めている理由（外での変更は `external_change` が出す）。
    pub fn stopped(&self) -> Option<&'static str> {
        self.held
    }

    /// 保存の表示。
    pub fn status(&self, rev: u64) -> Status {
        if self.failed.is_some() {
            Status::Failed
        } else if matches!(self.held, Some(MSG_NO_OVERWRITE | MSG_OLD_FORMAT)) {
            Status::NoOverwrite
        } else if self.dirty(rev) {
            Status::Dirty
        } else {
            Status::Saved
        }
    }

    /// 操作の時に「保存できるか」を調べる道具（開いた .docx を書き直す文書だけ）。
    pub fn save_check(&mut self, ed: &Editor) -> Option<Arc<SaveCheck>> {
        let pkg = self.pkg.as_ref().filter(|_| self.text.is_none())?;
        self.kept = SaveCheck::new(pkg, &ed.document().main_part).map(Arc::new);
        self.kept.clone()
    }

    fn bytes(&mut self, ed: &Editor) -> Result<Vec<u8>, String> {
        if let Some(t) = self.text {
            let r = if t.md {
                save_md(ed.document(), t.replaced)
            } else {
                save_txt(ed.document(), &t.fmt, t.replaced)
            };
            return r.map_err(|e| {
                if e == SaveTextError::Unencodable {
                    self.held = Some(MSG_UNENCODABLE);
                }
                e.to_string()
            });
        }
        self.docx(ed)
    }

    fn job(&mut self, ed: &Editor) -> DocxJob {
        DocxJob {
            pkg: self.pkg.clone(),
            kept: self.kept.clone(),
            links: self.linked.to_save(ed.document()),
            had_links: self.had_links,
            verify: !self.keep_unverified,
            #[cfg(test)]
            tamper: self.tamper,
        }
    }

    /// .docx のバイト列。
    fn docx(&mut self, ed: &Editor) -> Result<Vec<u8>, String> {
        self.job(ed).build(ed)
    }

    pub(crate) fn saving(&self) -> bool {
        self.pending.is_some()
    }

    /// 自動保存を始める。.docx は裏のスレッドで作って書き、結果は [`Self::collect`] で受け取る。
    pub fn autosave(&mut self, ed: &Editor, rev: u64) -> Result<(), String> {
        let Some(path) = self.path.clone().filter(|_| self.text.is_none()) else {
            return self.save(ed, rev);
        };
        if self.pending.is_some() {
            return Ok(());
        }
        self.writable_now()?;
        let (job, copy) = (self.job(ed), ed.snapshot());
        let known = self.watcher.known();
        let thread = std::thread::Builder::new()
            .name("autosave".into())
            .spawn(move || {
                let bytes = job.build(&copy)?;
                ppew_ui::files::write_unless_changed(
                    &path,
                    known,
                    ppew_ui::files::Existing::Opened,
                    |f| write_checked(f, &bytes),
                )
                .map_err(|e| e.to_string())
            });
        match thread {
            Ok(thread) => {
                self.pending = Some(Pending { rev, thread });
                Ok(())
            }
            // スレッドを作れなければ、ここで書く
            Err(_) => self.save(ed, rev),
        }
    }

    /// 裏の自動保存が終わっていれば結果を取り込む。
    pub fn collect(&mut self) -> Option<Result<(), String>> {
        if !self.pending.as_ref()?.thread.is_finished() {
            return None;
        }
        self.wait()
    }

    /// 裏の自動保存があれば終わるまで待って取り込む（ほかの書き込み・閉じる前に呼ぶ）。
    pub fn wait(&mut self) -> Option<Result<(), String>> {
        let p = self.pending.take()?;
        let written = p.thread.join().unwrap_or_else(|_| Err(MSG_THREAD.into()));
        Some(self.finish(written, p.rev))
    }

    fn writable_now(&self) -> Result<(), String> {
        if let Some(why) = self.held.filter(|w| *w != MSG_NO_PATH) {
            return Err(why.into());
        }
        if let Some(m) = self.watcher.state().message() {
            return Err(m.into());
        }
        Ok(())
    }

    /// 本体へ書く（⌘S・自動保存）。書けない・外で変わっていたら `Err` に利用者向けの文。
    pub fn save(&mut self, ed: &Editor, rev: u64) -> Result<(), String> {
        self.wait();
        let Some(path) = self.path.clone() else {
            return Err(MSG_NO_PATH.into());
        };
        self.writable_now()?;
        self.write(&path, ed, rev)
    }

    /// 別名で保存（選んだ先へ。先が既にあれば、OS の選択画面で上書きを確かめた後）。以後はその先が本体。
    pub fn save_as(&mut self, path: PathBuf, ed: &Editor, rev: u64) -> Result<(), String> {
        self.wait();
        if let Some(why) = self.refusal(&path) {
            return Err(why.into());
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if docm_save_as_target(ed.document().has_macros, ext) == DocmSaveAs::ConfirmMacroLoss {
            return Err(MSG_MACRO_KEEP.into());
        }
        // 保存先の拡張子で形式を決める（.txt・.md はそのまま書く、それ以外は .docx）。
        let target = text_kind(&path);
        let prev = self.text;
        self.text = target.map(|md| TextState {
            md,
            fmt: prev.map_or_else(|| detect_format(b"\n"), |t| t.fmt),
            replaced: false,
        });
        let bytes = match self.bytes(ed) {
            Ok(b) => b,
            Err(e) => {
                self.text = prev;
                return Err(e);
            }
        };
        let known = Stamp::read(&path);
        if let Err(e) = keep_before_overwrite(backup_dir().as_deref(), &path, "writer", "docx") {
            self.text = prev;
            return Err(e);
        }
        let r = ppew_ui::files::write_unless_changed(
            &path,
            known,
            ppew_ui::files::Existing::BackedUp,
            |f| write_checked(f, &bytes),
        );
        match r {
            Ok(Saved::Done(stamp)) => {
                self.watcher.saved(stamp);
                self.path = Some(path);
                self.held = None;
                self.saved_rev = rev;
                self.failed = None;
                self.discard_draft();
                Ok(())
            }
            Ok(Saved::External(_)) => {
                self.text = prev;
                Err(MSG_NO_OVERWRITE_RACE.into())
            }
            Err(e) => {
                self.text = prev;
                Err(self.fail(e.to_string()))
            }
        }
    }

    /// 聞けない終了の退避: `backups` の隣に書き、書いた場所を返す。
    pub fn recover(&mut self, backups: &Path, ed: &Editor, rev: u64) -> Result<PathBuf, String> {
        // 元の拡張子では書けない・欠落する（.txt・.md）ので常に Word の形式。マクロがあれば .docm。
        let ext = if ed.document().has_macros {
            "docm"
        } else {
            "docx"
        };
        let path = ppew_ui::files::recovery_path(backups, self.path(), ext, SystemTime::now())
            .map_err(|e| e.to_string())?;
        self.keep_unverified = true;
        self.save_as(path.clone(), ed, rev)?;
        Ok(path)
    }

    /// 書き出し: いまの文書の写しを `target` の拡張子の形式で書く。本体（保存先・形式・未保存の印）は変えない。
    pub fn export_copy(&mut self, target: &Path, ed: &Editor) -> Result<(), String> {
        if let Some(why) = self.export_refusal(target) {
            return Err(why.into());
        }
        let ext = target.extension().and_then(|e| e.to_str()).unwrap_or("");
        if docm_save_as_target(ed.document().has_macros, ext) == DocmSaveAs::ConfirmMacroLoss {
            return Err(MSG_MACRO_KEEP.into());
        }
        let bytes = match text_kind(target) {
            _ if ext.eq_ignore_ascii_case("rtf") => {
                save_rtf(ed.document()).map_err(|e| format!("{MSG_EXPORT}（{e}）"))?
            }
            _ if ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm") => {
                let title = target.file_stem().unwrap_or_default().to_string_lossy();
                save_html(ed.document(), &title).map_err(|e| format!("{MSG_EXPORT}（{e}）"))?
            }
            Some(true) => {
                save_md(ed.document(), false).map_err(|e| format!("{MSG_EXPORT}（{e}）"))?
            }
            Some(false) => {
                let fmt = self.text.map_or_else(|| detect_format(b"\n"), |t| t.fmt);
                save_txt(ed.document(), &fmt, false).map_err(|e| format!("{MSG_EXPORT}（{e}）"))?
            }
            None if ext.eq_ignore_ascii_case("docx") || ext.eq_ignore_ascii_case("docm") => {
                self.docx(ed).map_err(|e| format!("{MSG_EXPORT}（{e}）"))?
            }
            None => return Err(MSG_EXPORT_KIND.into()),
        };
        let known = Stamp::read(target);
        keep_before_overwrite(backup_dir().as_deref(), target, "writer", "docx")?;
        match ppew_ui::files::write_unless_changed(
            target,
            known,
            ppew_ui::files::Existing::BackedUp,
            |f| f.write_all(&bytes),
        ) {
            Ok(Saved::Done(_)) => Ok(()),
            Ok(Saved::External(_)) => Err(MSG_NO_OVERWRITE_RACE.into()),
            Err(e) => Err(format!("{MSG_EXPORT}（{e}）")),
        }
    }

    /// 「全部この版に戻す」（UX-01）: いまの内容（未保存の編集を含む）の控えを取ってから、本体を `version` の
    /// バイト列にする。控えが取れない・外で変わった・上書きしない形式なら何も変えない。成功したら開き直すこと。
    pub fn replace_with_version(&mut self, ed: &Editor, version: &[u8]) -> Result<(), String> {
        self.wait();
        let Some(path) = self.path.clone() else {
            return Err(MSG_NO_PATH.into());
        };
        if let Some(why) = self.held {
            return Err(why.into());
        }
        self.poll();
        if let Some(m) = self.watcher.state().message() {
            return Err(m.into());
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("docx");
        let kept = backup_dir().and_then(|dir| {
            let now = self.bytes(ed).ok()?;
            ppew_ui::files::backup_bytes_in(&dir, &path, SystemTime::now(), "writer", ext, &now)
                .inspect_err(|e| eprintln!("控えを作れませんでした: {e}"))
                .ok()
        });
        if kept.is_none() {
            return Err(MSG_NO_CURRENT.into());
        }
        let known = self.watcher.known();
        match ppew_ui::files::write_unless_changed(
            &path,
            known,
            ppew_ui::files::Existing::Opened,
            |f| f.write_all(version),
        ) {
            Ok(Saved::Done(stamp)) => {
                self.watcher.saved(stamp);
                Ok(())
            }
            Ok(Saved::External(now)) => {
                self.watcher.check(now);
                Err(self.watcher.state().message().unwrap_or(MSG_FAILED).into())
            }
            Err(e) => Err(self.fail(e.to_string())),
        }
    }

    fn write(&mut self, path: &Path, ed: &Editor, rev: u64) -> Result<(), String> {
        let bytes = match self.bytes(ed) {
            Ok(b) => b,
            Err(e) => return Err(self.fail(e)),
        };
        let written = ppew_ui::files::write_unless_changed(
            path,
            self.watcher.known(),
            ppew_ui::files::Existing::Opened,
            |f| write_checked(f, &bytes),
        )
        .map_err(|e| e.to_string());
        self.finish(written, rev)
    }

    fn finish(&mut self, written: Written, rev: u64) -> Result<(), String> {
        match written {
            Ok(Saved::Done(stamp)) => {
                self.watcher.saved(stamp);
                self.saved_rev = rev;
                self.failed = None;
                self.discard_draft();
                Ok(())
            }
            Ok(Saved::External(now)) => {
                self.watcher.check(now);
                Err(self.watcher.state().message().unwrap_or(MSG_FAILED).into())
            }
            Err(e) => {
                // 合わない内容は、次に編集するまで作り直さない
                if e == MSG_MISMATCH {
                    self.last_edit = None;
                }
                Err(self.fail(e))
            }
        }
    }

    fn fail(&mut self, why: String) -> String {
        let msg = format!("{MSG_FAILED}（{why}）");
        self.failed = Some(msg.clone());
        msg
    }
}

/// 控えを読むだけで開く（UX-01）。控えの控えは作らず、控えのファイルには書かない。
pub fn read_version(path: &Path) -> Result<Document, String> {
    ppew_ui::files::unpack(path).map_err(|e| e.to_string())?;
    if let Some(md) = text_kind(path) {
        check_len(path)?;
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let loaded = if md {
            load_markdown_limited(&bytes, MAX_TEXT_BYTES)
        } else {
            load_text_limited(&bytes, MAX_TEXT_BYTES)
        };
        return loaded.map(|l| l.doc).map_err(|e| e.to_string());
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let docx_name = ext.eq_ignore_ascii_case("docx") || ext.eq_ignore_ascii_case("docm");
    if !docx_name {
        check_len(path)?;
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let ole = ppew_wml::legacy::is_ole(&bytes);
        if ole || bytes.starts_with(b"{\\rtf") {
            let loaded = if ole {
                ppew_wml::legacy::load_doc_limited(&bytes, MAX_TEXT_BYTES)
            } else {
                ppew_wml::rtf::load_rtf_limited(&bytes, MAX_TEXT_BYTES)
            };
            return loaded.map(|l| l.doc).map_err(|e| e.to_string());
        }
    }
    let pkg = open_package(path, &Limits::default()).map_err(|e| e.to_string())?;
    load_package(&pkg).map_err(|e| e.to_string())
}

/// 「写しとして開く」: 控えを選んだ場所へ写す（開いているファイル・控えのフォルダへは書かない）。
pub fn copy_version(from: &Path, current: &Path, to: PathBuf) -> Result<PathBuf, String> {
    let in_backups = backup_dir().is_some_and(|d| to.parent() == Some(d.as_path()));
    if current == to || same_file(current, &to) || in_backups {
        return Err(MSG_SAME_PATH.into());
    }
    let bytes = ppew_ui::files::unpack(from)
        .and_then(|()| std::fs::read(from))
        .map_err(|e| e.to_string())?;
    let known = Stamp::read(&to);
    keep_before_overwrite(backup_dir().as_deref(), &to, "writer", "docx")?;
    match ppew_ui::files::write_unless_changed(
        &to,
        known,
        ppew_ui::files::Existing::BackedUp,
        |f| f.write_all(&bytes),
    ) {
        Ok(Saved::Done(_)) => Ok(to),
        _ => Err(MSG_FAILED.into()),
    }
}

pub const MSG_NO_CURRENT: &str = "いまの内容の控えを取れないため、戻せません";
pub const MSG_SAME_PATH: &str = "写しには、開いているファイルや控えとは別の場所を選んでください";
const MSG_EXPORT: &str = "書き出せませんでした";
const MSG_EXPORT_KIND: &str =
    "この拡張子には書き出せません（.docx・.rtf・.html・.md・.txt にしてください）";
pub const MSG_FAILED: &str = "保存できませんでした。もう一度試すか、別名で保存してください";
const MSG_NO_OVERWRITE_RACE: &str =
    "保存先が書き換わったため、保存しませんでした。もう一度試してください";

#[cfg(test)]
mod keeps_overwritten_files {
    use super::*;

    fn kept(path: &Path) -> Vec<Vec<u8>> {
        ppew_ui::files::versions_of(&backup_dir().expect("dir"), path)
            .expect("list")
            .iter()
            .map(|(p, _)| {
                ppew_ui::files::unpack(p).expect("unpack");
                std::fs::read(p).expect("read")
            })
            .collect()
    }

    /// 別名で保存・書き出し・写しで選んだ既存ファイルは、上書き前の中身が控えに残る。
    #[test]
    fn save_as_export_and_copy_keep_the_old_target() {
        let d = std::env::temp_dir().join(format!("ppew-writer-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        let ed = Editor::new(Document::new_blank());
        let mut a = Autosave::new_document();
        let old = |name: &str| {
            let p = d.join(name);
            std::fs::write(&p, format!("old {name}")).expect("write");
            p
        };

        let p = old("a.docx");
        a.save_as(p.clone(), &ed, 1).expect("save_as");
        assert_eq!(kept(&p), [b"old a.docx".to_vec()]);

        let p = old("b.html");
        a.export_copy(&p, &ed).expect("export");
        assert_eq!(kept(&p), [b"old b.html".to_vec()]);

        let from = old("from.docx");
        let p = old("c.docx");
        copy_version(&from, &d.join("a.docx"), p.clone()).expect("copy");
        assert_eq!(kept(&p), [b"old c.docx".to_vec()]);
    }
}

#[cfg(test)]
mod autosave_atomic {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ppew-writer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        d
    }

    fn blank_docx(path: &Path) {
        let ed = Editor::new(Document::new_blank());
        std::fs::write(path, save_new(ed.document()).expect("new")).expect("write");
    }

    #[test]
    fn refuses_other_formats() {
        for e in ["a.doc", "a.RTF"] {
            assert_eq!(
                overwrite_refusal(Path::new(e)),
                Some(MSG_NO_OVERWRITE),
                "{e}"
            );
        }
        assert_eq!(overwrite_refusal(Path::new("a.txt")), None, "WR-M5-1g");
        assert_eq!(overwrite_refusal(Path::new("a.md")), None);
        assert_eq!(overwrite_refusal(Path::new("a.docx")), None);
        assert_eq!(overwrite_refusal(Path::new("a.docm")), None);
    }

    #[test]
    fn backup_dir_from_env() {
        let v = |k: &str| {
            Some(std::ffi::OsString::from(match k {
                "HOME" => "/h",
                "APPDATA" => "/a",
                _ => "/x",
            }))
        };
        let want = if cfg!(target_os = "macos") {
            "/h/Library/Application Support/PPEWWriter/backups"
        } else if cfg!(windows) {
            "/a/PPEWWriter/backups"
        } else {
            "/x/PPEWWriter/backups"
        };
        assert_eq!(backup_dir_with(v), Some(PathBuf::from(want)));
        assert_eq!(backup_dir_with(|_| None), None);
    }

    #[test]
    fn timing_waits_for_idle_and_edits() {
        let mut a = Autosave::new_document();
        a.held = None;
        a.path = Some(PathBuf::from("x.docx"));
        let t0 = Instant::now();
        assert!(!a.due(0, t0 + DELAY), "変更が無ければ書かない");
        a.edited(1, t0);
        assert!(!a.due(1, t0 + DELAY / 2));
        assert!(a.due(1, t0 + DELAY));
        a.held = Some(MSG_NO_BACKUP);
        assert!(!a.due(1, t0 + DELAY), "止めているときは書かない");
    }

    #[test]
    fn close_never_drops_edits_silently() {
        let mut a = Autosave::new_document();
        assert_eq!(a.on_close(0, true), OnClose::Close);
        assert_eq!(a.on_close(1, true), OnClose::Ask, "保存先の無い新規文書");
        a.held = None;
        let p = dir("close").join("x.docx");
        blank_docx(&p);
        a.path = Some(p.clone());
        assert_eq!(a.on_close(1, true), OnClose::Save);
        assert_eq!(a.on_close(1, false), OnClose::Ask, "閲覧中・.md の確認前");
        a.held = Some(MSG_NO_BACKUP);
        assert_eq!(a.on_close(1, true), OnClose::Ask);
        std::fs::remove_file(&p).expect("remove");
        assert_eq!(a.on_close(0, true), OnClose::Ask, "外で消された");
    }

    #[test]
    fn saves_atomically_and_detects_outside_change() {
        let d = dir("save");
        let p = d.join("a.docx");
        blank_docx(&p);
        let (doc, mut a) = Autosave::open_docx(p.clone()).expect("open");
        let ed = Editor::new(doc);
        assert!(a.save(&ed, 0).is_ok());
        // 外での変更: 大きさを変える。
        let mut bytes = std::fs::read(&p).expect("read");
        bytes.extend_from_slice(b"x");
        std::fs::write(&p, bytes).expect("write");
        let err = a.save(&ed, 1).expect_err("外で変わっている");
        assert_eq!(err, ppew_ui::files::MSG_CHANGED);
        assert_eq!(a.watcher.state(), External::Changed);
        assert!(
            !a.due(1, Instant::now() + DELAY * 2),
            "選ぶまで自動保存しない"
        );
        // 一時ファイルが残っていない。
        let left = std::fs::read_dir(&d)
            .expect("ls")
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(left, 0);
    }

    #[test]
    fn export_copy_leaves_the_document_alone() {
        let d = dir("export");
        let p = d.join("a.docx");
        blank_docx(&p);
        let (doc, mut a) = Autosave::open(p.clone()).expect("open");
        let ed = Editor::new(doc);
        let before = std::fs::read(&p).expect("read");
        for name in ["b.docx", "b.md", "b.txt"] {
            a.export_copy(&d.join(name), &ed).expect(name);
            assert!(d.join(name).exists(), "{name}");
        }
        // 保存先・未保存の印・元のファイルは変わらず、次の保存も元へ書く。
        assert_eq!(a.path(), Some(p.as_path()));
        assert!(!a.dirty(0) && a.dirty(1));
        assert_eq!(std::fs::read(&p).expect("read"), before);
        assert!(a.save(&ed, 1).is_ok());
        assert_eq!(a.export_copy(&p, &ed), Err(MSG_KEEP_ORIGINAL.to_string()));
        assert!(a.export_copy(&d.join("x.doc"), &ed).is_err());
        for name in ["x.pdf", "x.odt", "x"] {
            assert_eq!(
                a.export_copy(&d.join(name), &ed),
                Err(MSG_EXPORT_KIND.to_string())
            );
            assert!(!d.join(name).exists(), "{name}");
        }
        a.export_copy(&d.join("e.htm"), &ed).expect("htm");
        let htm = std::fs::read(d.join("e.htm")).expect("read");
        assert!(htm.starts_with(b"<!DOCTYPE html>"));
        // .rtf と .html は新しい写しを書ける。今ある .rtf は上書きしない。
        for (name, head) in [("d.rtf", "{\\rtf1"), ("d.html", "<!DOCTYPE html>")] {
            a.export_copy(&d.join(name), &ed).expect(name);
            let bytes = std::fs::read(d.join(name)).expect("read");
            assert!(bytes.starts_with(head.as_bytes()), "{name}");
        }
        assert_eq!(
            a.export_copy(&d.join("d.rtf"), &ed),
            Err(MSG_KEEP_ORIGINAL.to_string())
        );
    }

    #[test]
    fn save_as_makes_new_file_the_target() {
        let d = dir("saveas");
        let mut a = Autosave::new_document();
        let ed = Editor::new(Document::new_blank());
        assert_eq!(a.save(&ed, 0), Err(MSG_NO_PATH.to_string()));
        let p = d.join("n.docx");
        a.save_as(p.clone(), &ed, 3).expect("save_as");
        assert!(p.exists());
        assert_eq!(a.path(), Some(p.as_path()));
        assert!(!a.dirty(3) && a.dirty(4));
        assert!(a.save(&ed, 4).is_ok());
    }

    /// .md へ別名保存した後に .docx へ戻しても、元の部品（スタイルなど）を失わずに保存できる。
    #[test]
    fn save_as_text_then_docx_keeps_the_original_parts() {
        let d = dir("text_then_docx");
        let src = d.join("a.docx");
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/writer_basic.docx"
        );
        std::fs::copy(fixture, &src).expect("copy");
        let (doc, mut a) = Autosave::open(src).expect("open");
        let ed = Editor::new(doc);
        a.save_as(d.join("b.md"), &ed, 1).expect("md");
        let out = d.join("c.docx");
        a.save_as(out.clone(), &ed, 2).expect("docx");
        let styles = |p: &Path| {
            let pkg = open_package(p, &Limits::default()).expect("package");
            pkg.read_part("/word/styles.xml").expect("styles")
        };
        assert_eq!(styles(&out), styles(Path::new(fixture)));
    }

    #[test]
    fn text_files_save_in_place_with_their_own_form() {
        let d = dir("text");
        let p = d.join("a.txt");
        // Shift_JIS の「あい」「う」（CRLF）
        let sjis: &[u8] = &[0x82, 0xA0, 0x82, 0xA2, 13, 10, 0x82, 0xA4, 13, 10];
        std::fs::write(&p, sjis).expect("write");
        let (doc, mut a) = Autosave::open(p.clone()).expect("open");
        let ed = Editor::new(doc);
        if a.stopped().is_none() {
            assert!(a.save(&ed, 0).is_ok());
            assert_eq!(std::fs::read(&p).expect("read"), sjis);
        }
        // .docx で別名保存すると以後は .docx として書く
        let q = d.join("b.docx");
        a.save_as(q.clone(), &ed, 1).expect("save_as docx");
        assert_eq!(&std::fs::read(&q).expect("read")[..2], b"PK");
        assert!(a.save(&ed, 1).is_ok());
        assert_eq!(&std::fs::read(&q).expect("read")[..2], b"PK");
    }

    #[test]
    fn save_as_never_replaces_a_protected_original() {
        let d = dir("protect");
        let ed = Editor::new(Document::new_blank());
        let cases: [(&str, &[u8]); 4] = [
            ("a.rtf", b"{\\rtf1 hi}"),
            ("noext", b"{\\rtf1 hi}"),
            ("r.txt", &[0x61, 0xFF, 0xFE, 0xFD, 0x0A]),
            ("l.md", b"a <span>b</span>\n"),
        ];
        for (name, src) in cases {
            let p = d.join(name);
            std::fs::write(&p, src).expect("write");
            let (_, mut a) = Autosave::open(p.clone()).expect("open");
            assert!(a.stopped().is_some(), "{name}");
            let mut targets = vec![p.clone()];
            // 大文字小文字を区別しないファイルシステムでは同じファイル。
            let upper = d.join(name.to_uppercase());
            if upper.exists() {
                targets.push(upper);
            }
            #[cfg(unix)]
            {
                let link = d.join(format!("{name}.link.docx"));
                std::os::unix::fs::symlink(&p, &link).expect("link");
                targets.push(link);
            }
            for t in &targets {
                assert!(a.save_as(t.clone(), &ed, 1).is_err(), "{t:?}");
                assert_eq!(std::fs::read(&p).expect("read"), src, "{t:?}");
            }
            // 別の名前には保存でき、その後も元へは戻せない。
            let suggested = d.join(a.suggested_name());
            assert!(a.refusal(&suggested).is_none(), "{suggested:?}");
            a.save_as(d.join(format!("{name}.out.docx")), &ed, 1)
                .expect("other");
            assert!(a.save_as(p.clone(), &ed, 2).is_err(), "{name}");
            assert_eq!(std::fs::read(&p).expect("read"), src, "{name}");
        }
    }

    #[test]
    fn save_as_refuses_doc_and_rtf_names() {
        let d = dir("docname");
        let ed = Editor::new(Document::new_blank());
        for name in ["n.doc", "n.RTF"] {
            let mut a = Autosave::new_document();
            let p = d.join(name);
            assert_eq!(
                a.save_as(p.clone(), &ed, 1),
                Err(MSG_NO_OVERWRITE.to_string())
            );
            assert!(!p.exists(), "{name}");
        }
    }

    #[test]
    fn pdf_export_never_targets_the_document() {
        let d = dir("pdfguard");
        let docx = d.join("a.docx");
        blank_docx(&docx);
        let rtf = d.join("b.rtf");
        std::fs::write(&rtf, b"{\\rtf1 hi}").expect("write");
        for p in [docx, rtf] {
            let (_, a) = Autosave::open(p.clone()).expect("open");
            assert!(a.export_refusal(&p).is_some(), "{p:?}");
            assert!(a.export_refusal(&d.join("out.pdf")).is_none(), "{p:?}");
        }
    }

    #[test]
    fn replaced_text_is_never_overwritten() {
        let d = dir("repl");
        let p = d.join("a.md");
        std::fs::write(&p, [0x61, 0xFF, 0xFE, 0xFD, 0x0A]).expect("write");
        let (doc, mut a) = Autosave::open(p.clone()).expect("open");
        let ed = Editor::new(doc);
        assert_eq!(a.stopped(), Some(MSG_NO_OVERWRITE));
        assert!(a.save(&ed, 1).is_err());
        assert_eq!(
            std::fs::read(&p).expect("read"),
            [0x61, 0xFF, 0xFE, 0xFD, 0x0A]
        );
    }

    #[test]
    fn macro_document_is_not_saved_as_other_format() {
        let mut ed = Editor::new(Document::new_blank());
        let mut a = Autosave::new_document();
        // has_macros を立てるには Document の欄を直接触る。
        let mut doc = ed.document().clone();
        doc.has_macros = true;
        ed = Editor::new(doc);
        let dir = std::env::temp_dir().join("ppew-macro-keep-test");
        let _ = std::fs::create_dir_all(&dir);
        let out = dir.join("x.docx");
        assert_eq!(
            a.save_as(out.clone(), &ed, 1),
            Err(MSG_MACRO_KEEP.to_string())
        );
        assert!(!out.exists());
    }

    /// 開いた .docx に 1 文字足した状態を作る。
    fn edited_docx(name: &str) -> (PathBuf, Autosave, Editor) {
        let d = std::env::temp_dir().join(format!("ppew-bg-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("dir");
        let p = d.join("a.docx");
        std::fs::write(&p, save_new(&Document::new_blank()).expect("new")).expect("write");
        let (doc, a) = Autosave::open_docx(p.clone()).expect("open");
        let mut ed = Editor::new(doc);
        ed.apply(ppew_wml::edit::Edit::InsertText {
            pos: ppew_wml::edit::Pos {
                block: 0,
                offset: 0,
            },
            text: "裏".into(),
        })
        .expect("insert");
        (p, a, ed)
    }

    #[test]
    fn autosave_writes_in_the_background() {
        let (p, mut a, ed) = edited_docx("ok");
        a.autosave(&ed, 1).expect("start");
        assert!(a.saving() && !a.poll());
        assert_eq!(a.wait(), Some(Ok(())));
        assert!(!a.dirty(1));
        assert!(!a.poll(), "自分の書き込みは外の変更にしない");
        assert!(reads_back(ed.document(), &std::fs::read(&p).expect("read")));
    }

    #[test]
    fn a_broken_result_leaves_the_original_file() {
        let (p, mut a, ed) = edited_docx("broken");
        let before = std::fs::read(&p).expect("read");
        a.tamper = Some(|b| b.truncate(b.len() / 2));
        a.autosave(&ed, 1).expect("start");
        assert!(
            a.wait()
                .expect("pending")
                .expect_err("broken")
                .contains(MSG_MISMATCH)
        );
        assert!(a.save(&ed, 1).is_err());
        assert_eq!(std::fs::read(&p).expect("read"), before);
        assert!(a.dirty(1));
    }

    #[test]
    fn a_change_from_outside_while_saving_is_not_overwritten() {
        let (p, mut a, ed) = edited_docx("outside");
        std::fs::write(&p, b"other app").expect("write");
        a.autosave(&ed, 1).expect("start");
        assert!(a.wait().expect("pending").is_err());
        assert_eq!(std::fs::read(&p).expect("read"), b"other app");
    }
}

#[cfg(test)]
mod data_loss {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("ppew-writer-loss-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        d
    }

    fn typed(doc: Document, text: &str) -> Editor {
        let mut ed = Editor::new(doc);
        ed.apply(ppew_wml::edit::Edit::InsertText {
            pos: ppew_wml::edit::Pos {
                block: 0,
                offset: 0,
            },
            text: text.into(),
        })
        .expect("insert");
        ed
    }

    #[test]
    fn edits_that_cannot_reach_the_file_get_a_draft() {
        let d = dir("draft");
        let p = d.join("a.rtf");
        std::fs::write(&p, b"{\\rtf1 hi}").expect("write");
        let (doc, mut a) = Autosave::open(p.clone()).expect("open");
        let ed = typed(doc, "X");
        let t = Instant::now();
        a.edited(1, t);
        assert!(a.draft_due(1, t + DELAY, true), "上書きしない形式");
        a.write_draft(&ed, 1).expect("draft");
        assert_eq!(drafts::list().len(), 0, "書いている間は自分の物");
        // 本体（別名）に書けたら消える。
        a.save_as(d.join("b.docx"), &ed, 1).expect("save_as");
        drop(a);
        assert!(drafts::list().is_empty());

        // 書ける文書: 確認前・閲覧中だけ控えにする。外で変わった間も。
        let (doc, mut a) = Autosave::open(d.join("b.docx")).expect("open");
        let ed = typed(doc, "Y");
        a.edited(1, t);
        assert!(!a.draft_due(1, t + DELAY, true));
        assert!(a.draft_due(1, t + DELAY, false));
        std::fs::write(d.join("b.docx"), b"other").expect("write");
        a.poll();
        assert!(a.draft_due(1, t + DELAY, true));
        a.write_draft(&ed, 1).expect("draft");
        a.accept_overwrite(backup_dir().as_deref()).expect("accept");
        a.save(&ed, 1).expect("save");
        drop(a);
        assert!(drafts::list().is_empty(), "本体に書けたら消える");
    }

    #[test]
    fn recovery_is_always_a_word_file() {
        let d = dir("recover");
        let cases: [(&str, &[u8], &str); 2] = [
            // Shift_JIS の「あ」。絵文字は書けない。
            ("a.txt", &[0x82, 0xA0, 13, 10], "\u{1F600}"),
            ("b.md", b"x\n", "Y"),
        ];
        for (name, src, add) in cases {
            let p = d.join(name);
            std::fs::write(&p, src).expect("write");
            let (doc, mut a) = Autosave::open(p.clone()).expect("open");
            let ed = typed(doc, add);
            let out = a.recover(&d.join("backups"), &ed, 1).expect(name);
            assert_eq!(out.extension().and_then(|e| e.to_str()), Some("docx"));
            assert!(reads_back(
                ed.document(),
                &std::fs::read(&out).expect("read")
            ));
            assert_eq!(std::fs::read(&p).expect("read"), src, "元は変えない");
        }
    }
}
