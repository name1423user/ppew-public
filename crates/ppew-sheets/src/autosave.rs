//! 自動保存・控え・外での変更（PLAN M5-T02、AC-025・AC-028）の決まり。ウィンドウなしでテストできる。
//!
//! Slides と同じ方式（SPEC 5章「PPEW Slides と同じ」）。控え・見張り・差し替えの保存は
//! `ppew_ui::files` を Slides と共用し、ここは Sheets の保存の入口（`ppew_sml::save_xlsx_preserving_with_heights`）と
//! 「いつ保存するか」の状態だけを持つ。
//!
//! - 手が止まって `DELAY`（2秒）後に、開いた時の .xlsx と今のブックから作ったバイト列を本体へ書く。
//!   書くのは一時ファイルで、書き切ってから差し替える（強制終了しても本体は壊れない）。
//! - 開いた時点の元ファイルを控えへ写す（最新10個・30日）。控えができるまで上書きしない。
//! - 外で変わったら選ぶ（読み直す / このまま上書き / 別名で保存）まで、自動保存も手での保存もしない。
//! - まだ保存できない変更（`SaveError::Unsupported`）は、その編集の状態では再試行しない。
//! - 保存できていない理由は、保存できるまで帯に出し続ける（`Autosave::not_saved`）。
//! - .xls・途中で切れた CSV・読めない文字を置き換えた CSV は、開いた時点で上書きしない状態にする
//!   （保存してから失敗させない。理由は `csv_open::overwrite_refusal`）。
//!
//! shortcut: Slides の `Autosave` と同じ形の写し（失敗の種類と文言が違うため）。3つ目のアプリで
//! 同じ形が要れば、失敗の分類を外から渡す形にして ppew-ui へ寄せる。

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use ppew_sml::SaveError;
pub use ppew_ui::files::{
    DELAY, Existing, POLL, Saved, Stamp, Status, Watcher, backup_in, keep_before_overwrite,
    prune_expired, same_file, writable,
};

/// SPEC 5章「エッジケース」の文言（Slides と同じ）。
pub const MSG_READONLY: &str = "この場所には保存できません。別名で保存してください";
pub const MSG_FAILED: &str = "保存できませんでした。もう一度試すか、別名で保存してください";
pub const MSG_NO_BACKUP: &str =
    "控えを作れないため、自動保存を止めています（元のファイルは上書きしません）";
/// .xls は上書きしない。.xlsx での別名保存は csv_open::save_as_bytes（D-061）。
pub const MSG_XLS: &str = ".xls には上書きしません。「別名で保存」で .xlsx として保存してください";
pub const RELOAD: &str = "読み直す";
pub const OVERWRITE: &str = "このまま上書き";
pub const SAVE_AS: &str = "別名で保存";
/// 閉じる前に聞くときの文言（SPEC に文言が無いので仮。選択肢の順は `Leave::prompt`）。
pub const CLOSE_ASK: &str = "保存していない変更があります";
pub const DISCARD: &str = "保存せずに閉じる";
pub const CANCEL: &str = "やめる";

/// CSV に残らない変更があるときの帯と、閉じる前の問いの説明。
pub const MSG_CSV_DROPS: &str = "CSV には値だけを保存します。数式・書式・結合・グラフ・画像・追加したシートなどは残りません。残すには「別名で保存」で .xlsx にしてください";

/// 閉じる（⌘W・閉じるボタン・⌘Q）ときにすること。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseAction {
    /// 閉じてよい（書くものが無い）。
    Close,
    /// 書いてから閉じる。
    Save,
    /// 保存中・控えを作っている最中。終わってから決め直す。
    Wait,
    /// 書けない。理由を示して「別名で保存 / 保存せずに閉じる / やめる」を選ばせる。
    Ask(String),
}

/// 閉じる前の問いの答え。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseChoice {
    SaveAs,
    Discard,
    Cancel,
}

/// 問いのボタン（この順で出す）。
pub const CLOSE_BUTTONS: [&str; 3] = [SAVE_AS, DISCARD, CANCEL];

/// 別のファイルを開く・読み直す前に聞くときの文言（SPEC に文言が無いので仮）。
pub const DISCARD_OPEN: &str = "保存せずに開く";
pub const RELOAD_ASK: &str = "読み直すと、保存していない変更は消えます";
pub const RELOAD_DETAIL: &str =
    "外で変わった版を開き直すため、この画面での変更は消えます。残すなら別名で保存してください";
pub const DISCARD_RELOAD: &str = "保存せずに読み直す";
/// 閉じる・開く前に、書き終えるのを待っている間の知らせ（Esc で離れるのをやめられる）。
pub const MSG_SAVING_FIRST: &str = "保存中…（書き終えてから続けます。やめるには Esc）";
/// 保存中の ⌘S（書き終えた後の編集は自動保存が続けて書く）。
pub const MSG_SAVING_MANUAL: &str = "保存中…（書き終えたら続けて保存します）";
/// 保存中の「別名で保存」（重ねて書かないので、選び直してもらう）。
pub const MSG_SAVING_SAVE_AS: &str =
    "保存中…（書き終えてから、もう一度「別名で保存」を選んでください）";

/// 今の本から離れる理由（閉じる・終了・別のファイルを開く・外の版を読み直す）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    Window,
    Quit,
    Open,
    Reload,
}

impl Leave {
    /// 離れる途中に重ねて頼まれたら、強い方を続ける（終了 > 閉じる > 開く・読み直す。同じ強さなら先のまま）。
    pub fn wins_over(self, pending: Leave) -> bool {
        let rank = |l| match l {
            Leave::Quit => 2,
            Leave::Window => 1,
            Leave::Open | Leave::Reload => 0,
        };
        rank(self) > rank(pending)
    }

    /// 離れる前にすること。読み直すのは外の版を採るためなので、自分の編集を同じ場所へ書いてからは読まない。
    pub fn action(self, a: CloseAction) -> CloseAction {
        match (self, a) {
            (Leave::Reload, CloseAction::Save | CloseAction::Ask(_)) => {
                CloseAction::Ask(RELOAD_DETAIL.into())
            }
            (_, a) => a,
        }
    }

    /// 問いの見出しとボタン（並びは 別名で保存 / 捨てて続ける / やめる）。
    pub fn prompt(self) -> (&'static str, [&'static str; 3]) {
        match self {
            Leave::Window | Leave::Quit => (CLOSE_ASK, CLOSE_BUTTONS),
            Leave::Open => (CLOSE_ASK, [SAVE_AS, DISCARD_OPEN, CANCEL]),
            Leave::Reload => (RELOAD_ASK, [SAVE_AS, DISCARD_RELOAD, CANCEL]),
        }
    }
}

/// 新しい表の題名と、別名保存の既定の名前。
pub const UNTITLED: &str = "無題";
/// 新しい表を閉じるときの問いの説明（保存先が無いので書いてから閉じられない）。
pub const MSG_NOT_SAVED: &str = "この表はまだ保存していません";
/// 新しい表で「開く」を選んだ: 編集を消さないよう断る（SPEC 5章:101）。
pub const MSG_OPEN_UNSAVED: &str = "新しい表をまだ保存していません。保存してから開いてください";

/// 保存先の無い本（新しい表・--demo）から離れるとき。初めての保存を書いている最中なら待ち、
/// 書いていない編集があれば聞き、無ければ離れる。
pub fn without_file(unsaved: bool, saving: bool) -> CloseAction {
    if saving {
        CloseAction::Wait
    } else if unsaved {
        CloseAction::Ask(MSG_NOT_SAVED.into())
    } else {
        CloseAction::Close
    }
}

/// 書き終えるのを待つ間（保存中・控えを作っている最中・これから書く）は「保存中…」を知らせる。
pub fn saving_notice(a: &CloseAction) -> Option<&'static str> {
    matches!(a, CloseAction::Wait | CloseAction::Save).then_some(MSG_SAVING_FIRST)
}

/// ⌘S / Ctrl+S（手での保存）。⇧ 付き（別名保存の慣例）は拾わない。
pub fn is_save_key(key: &str, secondary: bool, shift: bool) -> bool {
    key == "s" && secondary && !shift
}

/// 控えのフォルダ。macOS `~/Library/Application Support/PPEWSheets/backups`、
/// Windows `%APPDATA%\PPEWSheets\backups`（SPEC 6章）。
// mutants: untested — 本物の環境変数を読む入口だけ（中身は recent::app_dir_with でテスト済み）
pub fn backup_dir() -> Option<PathBuf> {
    crate::recent::app_dir().map(|d| d.join("backups"))
}

/// 名前が .xlsx / .xlsm で終わる。
pub fn is_book_name(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xlsx") || e.eq_ignore_ascii_case("xlsm"))
}

/// 別名保存の先を、中身の拡張子 `want`（xlsx / xlsm）にする。.xlsx と .xlsm は取り替え、
/// それ以外は名前の後ろに足す（「報告2026.12」「a.xls」を別の名前に化けさせない）。
pub fn xlsx_path(mut path: PathBuf, want: &str) -> PathBuf {
    if is_book_name(&path) {
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(want))
        {
            path.set_extension(want);
        }
    } else if let Some(name) = path.file_name() {
        let mut name = name.to_os_string();
        name.push(".");
        name.push(want);
        path.set_file_name(name);
    }
    path
}

/// 選択画面で選んだ `chosen` に対して `target` に書く。名前が変わった先は、上書きを確かめて
/// いないので、あれば書かない（`Saved::External`）。
/// 上書きする時は、先に `backups` へ控える（控えを取れなければ書かない）。
pub fn write_chosen(
    backups: Option<&Path>,
    chosen: &Path,
    target: &Path,
    bytes: &[u8],
) -> Result<Saved, Fail> {
    let known = (chosen == target).then(|| Stamp::read(target)).flatten();
    if known.is_some() {
        keep_before_overwrite(backups, target, "sheets", "xlsx")
            .map_err(|e| Fail::Io(io::Error::other(e)))?;
    }
    write(target, known, Existing::BackedUp, bytes)
}

/// `write_chosen` が、すでにあるファイルを前にして書かなかったときの文言。
pub fn msg_exists(target: &Path) -> String {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    format!("「{name}」がすでにあるため保存していません。別の名前を選んでください")
}

/// 別名保存の初めの名前（`表 のコピー.xlsx`）。
pub fn copy_name(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    let ext = path
        .extension()
        .map_or_else(|| "xlsx".into(), |e| e.to_string_lossy());
    Some(format!("{stem} のコピー.{ext}"))
}

/// 保存の失敗（バイト列を作れない・書けない）。
#[derive(Debug)]
pub enum Fail {
    Build(SaveError),
    Io(io::Error),
}

/// 保存の失敗の扱い。`stop` なら自動保存を止める（手での保存で再開できる）。
#[derive(Debug, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    pub stop: bool,
    /// 同じ編集の状態では何度やっても失敗する。編集が変わるまで再試行しない（止めはしない）。
    pub until_edit: bool,
    /// 元の形式では上書きしない理由（`Autosave::refused` に入れる。別名で保存できるまで解けない）。
    pub refuse: Option<&'static str>,
}

/// 保存の失敗を画面の文言にする（SPEC 5章の表）。容量不足などの一時的な失敗は次の編集で再試行する。
pub fn classify(e: &Fail) -> Failure {
    let fail = |message: String, stop, until_edit| Failure {
        message,
        stop,
        until_edit,
        refuse: None,
    };
    match e {
        // 元の文字コードに無い文字（置き換えた CSV と同じく、自動保存を止めて一度だけ知らせる）。
        Fail::Build(SaveError::Unsupported(why)) if *why == ppew_sml::MSG_CSV_UNMAPPABLE => {
            Failure {
                refuse: Some(why),
                ..fail((*why).into(), false, false)
            }
        }
        Fail::Io(io)
            if matches!(
                io.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
            ) =>
        {
            fail(MSG_READONLY.into(), true, false)
        }
        Fail::Io(io) => fail(format!("{MSG_FAILED}（{io}）"), false, false),
        Fail::Build(SaveError::Write(_)) => fail(MSG_FAILED.into(), false, false),
        // ppew-sml の文言（「元に戻すと保存できます」まで書いてある）に、他の編集も残らないことを足す。
        Fail::Build(SaveError::Unsupported(why)) => {
            fail(format!("{why}（ほかの編集も保存されません）"), false, true)
        }
        Fail::Build(SaveError::Package(_) | SaveError::Broken(_)) => fail(
            "元のファイルの中身を読み直せないため保存できません。自動保存を止めました".into(),
            true,
            false,
        ),
    }
}

/// 開いた時の .xlsx と今のブックから、保存するバイト列を作る（D-015）。
/// 表示で広げた行の高さも渡す（編集した行だけ書かれる。D-064）。
/// .xls から開いた本は作らない。画面の保存は csv_open::save_job（裏で作る）を通る。
#[cfg(test)]
pub fn xlsx_bytes(doc: &crate::sheet_view::Doc) -> Result<Vec<u8>, Fail> {
    let original = doc
        .original
        .as_deref()
        .ok_or(Fail::Build(SaveError::Unsupported(MSG_XLS)))?;
    let heights = crate::book::auto_heights(&doc.wb);
    ppew_sml::save_xlsx_preserving_with_heights(original, &doc.wb, &heights).map_err(Fail::Build)
}

/// 作ったバイト列を `path` に書く（外で変わっていれば書かない。一時ファイルに書いて差し替える）。
pub fn write(
    path: &Path,
    known: Option<Stamp>,
    existing: Existing,
    bytes: &[u8],
) -> Result<Saved, Fail> {
    // 読み取り専用の印があっても、一時ファイルとの差し替えは通ってしまうので断る。
    if std::fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        return Err(Fail::Io(io::ErrorKind::PermissionDenied.into()));
    }
    ppew_ui::files::write_unless_changed(path, known, existing, |f| f.write_all(bytes))
        .map_err(Fail::Io)
}

/// 開いているファイル（場所・自動保存・外での変更）。
#[derive(Debug)]
pub struct OpenFile {
    pub path: PathBuf,
    pub autosave: Autosave,
    pub watcher: Watcher,
    /// 最後に自動保存へ知らせた `Book::edits`。
    pub seen_edits: u64,
}

impl OpenFile {
    /// 開いた直後。`refused`（理由）があれば上書きしない。書けない場所なら自動保存を止める（手での保存は試せる）。
    pub fn new(
        path: PathBuf,
        refused: Option<&'static str>,
        can_write: bool,
        stamp: Option<Stamp>,
    ) -> Self {
        let mut autosave = Autosave::new(refused);
        if refused.is_none() && !can_write {
            autosave.read_only();
        }
        Self {
            path,
            autosave,
            watcher: Watcher::new(stamp),
            seen_edits: 0,
        }
    }

    /// 新しい表を初めて保存できた。書いた時点の編集（`edits`）までは保存済み、後の編集は次の自動保存で書く。
    pub fn saved_new(path: PathBuf, stamp: Option<Stamp>, edits: u64) -> Self {
        let mut f = Self::new(path, None, true, stamp);
        f.seen_edits = edits;
        f
    }

    /// `Book::edits` が増えていたら編集として数える。数えたら真（自動保存を予約し直す）。
    pub fn sync_edits(&mut self, edits: u64, now: Instant) -> bool {
        if edits == self.seen_edits {
            return false;
        }
        self.seen_edits = edits;
        self.autosave.edited(now);
        true
    }

    /// 見張りの結果を当てる。状態が変わったら真（通知を出し直す）。
    pub fn check(&mut self, now: Option<Stamp>) -> bool {
        let changed = self.watcher.check(now);
        self.autosave.hold(self.watcher.state().message());
        changed
    }

    /// 「このまま上書き」: 今のファイルを知っている形にして、選ぶまでの止めを解く（控えは呼ぶ側で先に取る）。
    pub fn overwrite(&mut self, now: Option<Stamp>) {
        self.watcher.saved(now);
        self.autosave.hold(None);
    }

    /// 「このまま上書き」を出すか（外で変わった・上書きしない理由が無い）。
    pub fn can_overwrite(&self) -> bool {
        self.watcher.state().can_reload() && self.autosave.refused().is_none()
    }

    /// 閉じるとき: まだ数えていない編集（最後の描画の後）を数えてから決める。
    pub fn on_close(&mut self, edits: u64, now: Instant) -> CloseAction {
        self.sync_edits(edits, now);
        self.autosave.on_close()
    }

    /// 自分で書いた（同じ場所・別名とも）。その形を覚え直す。
    pub fn saved(&mut self, stamp: Option<Stamp>) {
        self.watcher.saved(stamp);
        self.autosave.hold(None);
    }
}

/// 自動保存の状態。編集・保存の始まりと終わり・控えの完了を受け取り、保存してよいかと表示を決める。
#[derive(Debug)]
pub struct Autosave {
    /// 編集の回数と、保存が済んだ時点の回数・保存中の回数。
    edits: u64,
    saved: u64,
    saving: Option<u64>,
    /// 書いているのが別名保存（開いた場所へは書いていない）。
    saving_as: bool,
    last_edit: Option<Instant>,
    /// 最後の保存が失敗した理由（次に保存できるまで残る）。
    failed: Option<String>,
    /// その失敗した保存の編集の回数。同じ中身のままなら自動では再試行しない（⌘S はできる）。
    failed_at: u64,
    /// 開いた時点の控えができたか（できるまで上書きしない）。
    backed_up: bool,
    /// 自動保存を止めている理由（書けない場所・控えなし・読めない元ファイル）。
    stopped: Option<String>,
    /// 元の形式では上書きしない理由（.xls・切れた CSV・置き換えた CSV）。別名で保存できたら解ける。
    refused: Option<&'static str>,
    /// 外での変更。選ぶまで自動保存も手での保存もしない。保存の成否では消えない。
    held: Option<&'static str>,
    /// この編集の回数では保存が「何度やっても失敗する」と分かった（`Failure::until_edit`）と、その理由。
    blocked: Option<(u64, String)>,
}

impl Autosave {
    /// 開いた直後。`refused` があれば上書きしないので止めておく（控えも要らない）。
    pub fn new(refused: Option<&'static str>) -> Self {
        Self {
            edits: 0,
            saved: 0,
            saving: None,
            saving_as: false,
            last_edit: None,
            failed: None,
            failed_at: 0,
            backed_up: refused.is_some(),
            stopped: None,
            refused,
            held: None,
            blocked: None,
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
        self.held.or(self.refused).or(self.stopped.as_deref())
    }

    /// 上書きしない理由（.xls・切れた CSV・置き換えた CSV）。⌘S もこれを知らせるだけ。
    pub fn refused(&self) -> Option<&'static str> {
        self.refused
    }

    /// 外での変更の知らせ（`External::message`）。`None` で再開。
    pub fn hold(&mut self, why: Option<&'static str>) {
        self.held = why;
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

    /// 開いた場所に書けない。自動保存を止めて別名保存を促す（手での保存は試せる）。
    pub fn read_only(&mut self) {
        self.stopped = Some(MSG_READONLY.into());
    }

    fn blocked_now(&self) -> Option<&str> {
        self.blocked
            .as_ref()
            .filter(|(at, _)| *at == self.edits)
            .map(|(_, why)| why.as_str())
    }

    /// 次の自動保存まで待つ時間（今すぐなら 0）。保存しない状態なら `None`。
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        if !self.dirty()
            || self.saving.is_some()
            || self.stopped().is_some()
            || !self.backed_up
            || self.blocked_now().is_some()
            || (self.failed.is_some() && self.failed_at == self.edits)
        {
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
            return Err(MSG_SAVING_MANUAL);
        }
        if let Some(why) = self.held.or(self.refused) {
            return Err(why);
        }
        if !self.backed_up {
            return Err(self.stopped.as_deref().unwrap_or("控えを作っています"));
        }
        if let Some(why) = self.blocked_now() {
            return Err(why);
        }
        Ok(())
    }

    /// 保存を始める。終わったら `finished` に渡す印を返す。保存中なら始めない（`None`）:
    /// 書き手は1つだけ、本の写し（裏で保存する材料）も同時に1つまで（SH-M5-4e3）。
    pub fn begin(&mut self) -> Option<u64> {
        if self.saving.is_some() {
            return None;
        }
        self.saving = Some(self.edits);
        Some(self.edits)
    }

    /// 別名保存を始める（`begin` と同じ。終了の直前に開いた場所へ書き直さない印を付ける）。
    pub fn begin_as(&mut self) -> Option<u64> {
        let token = self.begin()?;
        self.saving_as = true;
        Some(token)
    }

    /// 保存を始めたが書かなかった（書く直前に外での変更に気づいた）。保存済みにはしない。
    pub fn cancelled(&mut self) {
        self.saving = None;
        self.saving_as = false;
    }

    /// 終了の直前（⌘Q を通らない終了）に、裏で書いている上書き保存より後の編集を今のスレッドで書き直すか。
    /// 別名保存の最中・上書きしない本・止めている本・控えの無い本は書かない。
    pub fn quit_rewrite(&self) -> bool {
        self.saving.is_some_and(|t| t != self.edits)
            && !self.saving_as
            && self.backed_up
            && self.stopped().is_none()
            && self.blocked_now().is_none()
    }

    /// 保存が終わった。失敗の理由は次に保存できるまで残り、`not_saved` で画面に出す。
    pub fn finished(&mut self, token: u64, result: Result<(), Failure>) {
        self.saving = None;
        let saved_as = std::mem::take(&mut self.saving_as);
        match result {
            Ok(()) => {
                // 別の場所に書いた: 控えはそのファイルで取り直す（呼ぶ側が `file_opened`）。
                self.backed_up &= !saved_as;
                self.saved = token;
                self.failed = None;
                self.stopped = None;
                self.refused = None;
                self.blocked = None;
            }
            Err(f) => {
                self.failed = Some(f.message.clone());
                self.failed_at = token;
                if f.refuse.is_some() {
                    self.refused = f.refuse;
                }
                if f.stop {
                    self.stopped = Some(f.message.clone());
                }
                if f.until_edit {
                    self.blocked = Some((token, f.message));
                }
            }
        }
    }

    /// 閉じるときにすること。書けない本（上書きしない・外で変わった・書けない場所・控えなし・
    /// 前の保存が失敗した）で編集が残っていれば聞く。閲覧モードでも、その前の編集は書く。
    pub fn on_close(&self) -> CloseAction {
        if self.saving.is_some() {
            return CloseAction::Wait;
        }
        if !self.dirty() {
            return CloseAction::Close;
        }
        if let Some(why) = self.held.or(self.refused) {
            return CloseAction::Ask(why.into());
        }
        if let Some(why) = self.stopped.as_deref().or(self.blocked_now()) {
            return CloseAction::Ask(why.into());
        }
        if !self.backed_up {
            return CloseAction::Wait; // 控えを作っている最中（失敗なら stopped に入っている）。
        }
        if let Some(why) = &self.failed {
            return CloseAction::Ask(why.clone());
        }
        CloseAction::Save
    }

    /// 画面に出し続ける「保存されていません」の理由。保存できるようになると `None`。
    /// 書いていない編集も失敗した保存も無ければ出さない（止まっているだけの本は騒がない）。
    pub fn not_saved(&self) -> Option<&str> {
        if !self.dirty() && self.failed.is_none() {
            return None;
        }
        self.stopped()
            .or(self.blocked_now())
            .or(self.failed.as_deref())
    }

    pub fn status(&self) -> Status {
        if self.saving.is_some() {
            Status::Saving
        } else if self.refused.is_some() {
            // 失敗より先に（⌘S で再試行できるとは書かない）。
            Status::NoOverwrite
        } else if self.failed.is_some() {
            Status::Failed
        } else if self.dirty() {
            Status::Dirty
        } else {
            Status::Saved
        }
    }
}

/// 「このまま上書き」の準備: 先に形を読んでから控える。写している間の外の変更は、書く時に気づける。
pub fn stamp_then_backup(path: &Path, backup: impl FnOnce() -> bool) -> (bool, Option<Stamp>) {
    let now = Stamp::read(path);
    (backup(), now)
}

/// 開いた時点の控えを作る（裏で呼ぶ）。作れたら真。
// mutants: untested — 本物の控えフォルダに書く入口だけ（中身は backup_in・autosave_atomic_backups_keep_ten でテスト済み）
pub fn make_backup(dir: Option<&Path>, path: &Path) -> bool {
    let Some(dir) = dir else {
        return false;
    };
    backup_in(dir, path, SystemTime::now(), "sheets", "xlsx")
        .inspect_err(|e| eprintln!("控えを作れませんでした: {e}"))
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::CellSource;
    use crate::sheet_view::{Book, load};
    use ppew_ui::files::External;
    use std::fs;

    fn tmp(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("ppew-sheets-save-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name)
    }

    fn book(path: &Path) -> Book {
        let (grids, w, f, prints, doc) = load(path).unwrap_or_else(|e| panic!("{e}"));
        let sheets = grids
            .into_iter()
            .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
            .collect();
        Book::from_parts(sheets, &w, f, prints, Some(doc)).unwrap_or_else(|| panic!("開けるはず"))
    }

    /// A1 に打って確定する。
    fn type_a1(b: &mut Book, text: &str) {
        b.state.sel = (0, 0);
        b.type_text(None, text);
        assert!(b.commit_edit());
    }

    fn a1(path: &Path) -> String {
        let wb = ppew_sml::open_bytes(&fs::read(path).unwrap()).unwrap();
        wb.cell_input(0, 1, 1)
    }

    #[test]
    fn autosave_atomic_waits_two_seconds() {
        let t0 = Instant::now();
        let mut a = Autosave::new(None);
        a.backup_done(true);
        assert_eq!(a.wait(t0), None, "編集が無ければ保存しない");
        assert_eq!(a.status(), Status::Saved);
        a.edited(t0);
        assert_eq!(a.status(), Status::Dirty);
        assert_eq!(a.wait(t0), Some(Duration::from_secs(2)));
        assert!(!a.due(t0 + Duration::from_millis(1999)));
        assert!(a.due(t0 + Duration::from_secs(2)), "ちょうど2秒");
        // 打ち続けると数え直す。
        a.edited(t0 + Duration::from_secs(1));
        assert!(!a.due(t0 + Duration::from_secs(2)));
        assert!(a.due(t0 + Duration::from_secs(3)));
        let token = a.begin().unwrap();
        assert_eq!(a.status(), Status::Saving);
        assert_eq!(
            a.wait(t0 + Duration::from_secs(9)),
            None,
            "保存中は重ねない"
        );
        assert_eq!(a.manual_allowed(), Err(MSG_SAVING_MANUAL));
        assert_eq!(a.begin(), None, "書き手（と本の写し）は同時に1つだけ");
        assert_eq!(a.status(), Status::Saving);
        // 保存中の編集は残る。
        a.edited(t0 + Duration::from_secs(3));
        a.finished(token, Ok(()));
        assert!(a.dirty());
        let token = a.begin().unwrap();
        a.finished(token, Ok(()));
        assert_eq!(a.status(), Status::Saved);
    }

    #[test]
    fn autosave_atomic_waits_for_backup_and_stops_on_failure() {
        let t0 = Instant::now();
        let mut a = Autosave::new(None);
        a.edited(t0);
        assert_eq!(a.wait(t0 + DELAY), None, "控えができるまで上書きしない");
        assert_eq!(a.manual_allowed(), Err("控えを作っています"));
        a.backup_done(false);
        assert_eq!(a.stopped(), Some(MSG_NO_BACKUP));
        assert_eq!(a.manual_allowed(), Err(MSG_NO_BACKUP));
        let mut a = Autosave::new(None);
        a.backup_done(true);
        a.read_only();
        a.edited(t0);
        assert_eq!(a.wait(t0 + DELAY), None);
        assert_eq!(
            a.manual_allowed(),
            Ok(()),
            "書けない場所でも手での保存は試せる"
        );
    }

    #[test]
    fn autosave_atomic_save_key() {
        assert!(is_save_key("s", true, false));
        assert!(!is_save_key("s", false, false), "s だけは文字");
        assert!(!is_save_key("s", true, true));
        assert!(!is_save_key("d", true, false));
    }

    #[test]
    fn autosave_atomic_xls_never_overwrites() {
        let mut a = Autosave::new(Some(MSG_XLS));
        a.edited(Instant::now());
        assert_eq!(a.stopped(), Some(MSG_XLS));
        assert_eq!(a.refused(), Some(MSG_XLS));
        assert_eq!(a.wait(Instant::now() + DELAY), None);
        assert_eq!(a.manual_allowed(), Err(MSG_XLS));
        assert_eq!(a.status(), Status::NoOverwrite);
        // 別名保存に失敗しても「再試行は ⌘S」とは出さない。
        let token = a.begin().unwrap();
        assert_eq!(a.status(), Status::Saving);
        a.finished(token, Err(classify(&Fail::Io(io::Error::other("x")))));
        assert_eq!(a.status(), Status::NoOverwrite);
        // 別名で保存できたら解ける（控えは要らない）。
        let token = a.begin().unwrap();
        a.finished(token, Ok(()));
        assert_eq!((a.refused(), a.stopped()), (None, None));
        assert_eq!(a.status(), Status::Saved);
        a.edited(Instant::now());
        assert!(a.due(Instant::now() + DELAY));
        let f = OpenFile::new("a.xls".into(), Some(MSG_XLS), true, None);
        assert_eq!(f.autosave.stopped(), Some(MSG_XLS));
        // 書けない場所でも理由は上書きしない方を出す。
        let f = OpenFile::new("a.xls".into(), Some(MSG_XLS), false, None);
        assert_eq!(f.autosave.stopped(), Some(MSG_XLS));
        let f = OpenFile::new("a.xlsx".into(), None, false, None);
        assert_eq!(f.autosave.stopped(), Some(MSG_READONLY));
        let x = |p: &str| xlsx_path(p.into(), "xlsx");
        assert_eq!(x("a.xls"), PathBuf::from("a.xls.xlsx"));
        assert_eq!(x("/d/報告2026.12"), PathBuf::from("/d/報告2026.12.xlsx"));
        assert_eq!(x("a"), PathBuf::from("a.xlsx"));
        assert_eq!(x("a.XLSX"), PathBuf::from("a.XLSX"));
        assert_eq!(x("a.xlsm"), PathBuf::from("a.xlsx"));
        assert_eq!(
            copy_name(Path::new("/x/表.xlsm")).as_deref(),
            Some("表 のコピー.xlsm")
        );
        assert_eq!(
            copy_name(Path::new("/x/表")).as_deref(),
            Some("表 のコピー.xlsx")
        );
    }

    #[test]
    fn autosave_atomic_unsupported_keeps_reason_and_retries_after_edit() {
        let t0 = Instant::now();
        let mut a = Autosave::new(None);
        a.backup_done(true);
        let unsupported = || classify(&Fail::Build(SaveError::Unsupported("書式はまだ")));
        let why = "書式はまだ（ほかの編集も保存されません）";
        a.edited(t0);
        assert_eq!(a.not_saved(), None, "書く前は出さない");
        let token = a.begin().unwrap();
        a.finished(token, Err(unsupported()));
        assert_eq!(a.not_saved(), Some(why));
        assert_eq!(a.status(), Status::Failed);
        assert_eq!(a.wait(t0 + DELAY), None, "同じ状態では再試行しない");
        assert!(a.manual_allowed().is_err());
        // 次の編集で再試行する。理由は保存できるまで出たまま。
        a.edited(t0);
        assert!(a.due(t0 + DELAY));
        assert_eq!(a.not_saved(), Some(why));
        let token = a.begin().unwrap();
        a.finished(token, Ok(()));
        assert_eq!((a.status(), a.not_saved()), (Status::Saved, None));
    }

    #[test]
    fn autosave_atomic_classify() {
        let io = |k| classify(&Fail::Io(io::Error::from(k)));
        let ro = io(io::ErrorKind::PermissionDenied);
        assert_eq!((ro.message.as_str(), ro.stop), (MSG_READONLY, true));
        assert!(io(io::ErrorKind::ReadOnlyFilesystem).stop);
        let full = io(io::ErrorKind::StorageFull);
        assert!(full.message.starts_with(MSG_FAILED) && full.message != MSG_FAILED);
        assert_eq!((full.stop, full.until_edit), (false, false));
        let broken = classify(&Fail::Build(SaveError::Broken("x")));
        assert!(broken.stop && !broken.until_edit);
        // 止めた理由は手での保存が通るまで残る。
        let mut a = Autosave::new(None);
        a.backup_done(true);
        a.edited(Instant::now());
        let token = a.begin().unwrap();
        a.finished(token, Err(broken));
        assert!(a.stopped().is_some());
        assert_eq!(a.manual_allowed(), Ok(()));
        let token = a.begin().unwrap();
        a.finished(token, Ok(()));
        assert_eq!(a.stopped(), None);
    }

    /// 元の文字コードに無い文字で CSV に上書きできない: 置き換えた CSV と同じく止めて一度だけ知らせる。
    #[test]
    fn autosave_atomic_csv_unmappable_refuses_once() {
        let unmappable = || {
            classify(&Fail::Build(SaveError::Unsupported(
                ppew_sml::MSG_CSV_UNMAPPABLE,
            )))
        };
        let mut a = edited_once();
        let token = a.begin().unwrap();
        a.finished(token, Err(unmappable()));
        assert_eq!(a.not_saved(), Some(ppew_sml::MSG_CSV_UNMAPPABLE));
        assert_eq!(a.status(), Status::NoOverwrite);
        assert_eq!(a.refused(), Some(ppew_sml::MSG_CSV_UNMAPPABLE));
        a.edited(Instant::now());
        assert_eq!(a.wait(Instant::now() + DELAY), None, "自動保存しない");
        assert_eq!(a.manual_allowed(), Err(ppew_sml::MSG_CSV_UNMAPPABLE));
        assert_eq!(
            a.on_close(),
            CloseAction::Ask(ppew_sml::MSG_CSV_UNMAPPABLE.into())
        );
        // 別名で保存できたら解ける。
        let token = a.begin().unwrap();
        a.finished(token, Ok(()));
        assert_eq!((a.refused(), a.status()), (None, Status::Saved));
        // ほかの「まだ」は今までどおり（止めない）。
        let other = classify(&Fail::Build(SaveError::Unsupported("枠はまだ")));
        assert_eq!(other.refuse, None);
    }

    #[test]
    fn autosave_atomic_backups_keep_ten() {
        let dir = tmp("backups");
        let f = dir.join("表.xlsx");
        fs::copy(fixture("calc_basic.xlsx"), &f).unwrap();
        let bdir = dir.join("backups");
        let t0 = SystemTime::now();
        for i in 0..12 {
            // 同じ中身の控えは増えないので、毎回変える。
            fs::write(&f, format!("{i}")).unwrap();
            backup_in(&bdir, &f, t0 + Duration::from_secs(i), "sheets", "xlsx").unwrap();
        }
        let left = ppew_ui::files::list(&bdir).unwrap();
        assert_eq!(left.len(), 10, "最新10個");
        let oldest = ppew_ui::files::millis(t0 + Duration::from_secs(2));
        assert!(left.iter().all(|(_, _, t)| *t >= oldest));
        assert!(left.iter().any(|(p, _, _)| fs::read(p).unwrap() == b"11"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn autosave_atomic_saves_edit_to_file() {
        let dir = tmp("e2e");
        let f = dir.join("表.xlsx");
        fs::copy(fixture("calc_basic.xlsx"), &f).unwrap();
        let mut b = book(&f);
        type_a1(&mut b, "保存した");
        let doc = b.doc.as_ref().unwrap();
        let bytes = xlsx_bytes(doc).unwrap();
        let r = write(&f, Stamp::read(&f), Existing::Opened, &bytes).unwrap();
        assert!(matches!(r, Saved::Done(s) if s == Stamp::read(&f)));
        assert_eq!(a1(&f), "保存した");
        // 開いた時のバイト列は保存後も差し替えない（D-015）。
        assert_eq!(
            doc.original.as_deref(),
            Some(&fs::read(fixture("calc_basic.xlsx")).unwrap()[..])
        );
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            1,
            "一時ファイルが残らない"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// 表示で広げた行の高さ（style_basic: 1 行目は 14pt の B1 で広がる、2 行目は手で決めた高さ）。
    #[test]
    fn autosave_heights_grown_rows_only_not_fixed() {
        let b = book(&fixture("style_basic.xlsx"));
        let wb = &b.doc.as_ref().unwrap().wb;
        let h = crate::book::heights_where(wb, None);
        assert!(
            h.iter().any(|&(s, r, px)| (s, r) == (0, 0) && px > 20.0),
            "{h:?}"
        );
        assert!(wb.fixed_rows(0).contains(&1));
        assert!(
            !h.iter().any(|&(s, r, _)| (s, r) == (0, 1)),
            "手で決めた行は渡さない"
        );
    }

    #[test]
    fn autosave_saves_grown_height_of_edited_row() {
        let dir = tmp("heights");
        let f = dir.join("表.xlsx");
        fs::copy(fixture("style_basic.xlsx"), &f).unwrap();
        let mut b = book(&f);
        let orig = ppew_sml::open_bytes(&fs::read(&f).unwrap()).unwrap();
        let grown = crate::book::heights_where(&orig, None)
            .into_iter()
            .find(|&(s, r, _)| (s, r) == (0, 0))
            .unwrap()
            .2;
        for sel in [(0, 2), (1, 0)] {
            b.state.sel = sel;
            b.type_text(None, "6");
            assert!(b.commit_edit());
        }
        let bytes = xlsx_bytes(b.doc.as_ref().unwrap()).unwrap();
        let again = ppew_sml::open_bytes(&bytes).unwrap();
        assert!(
            again.row_heights(0).contains(&(0, grown)),
            "{:?}",
            again.row_heights(0)
        );
        assert_eq!(
            again.fixed_rows(0),
            orig.fixed_rows(0),
            "自動の高さは手で決めた扱いにならない"
        );
        let row2 = |wb: &ppew_sml::Workbook| wb.row_heights(0).into_iter().find(|x| x.0 == 1);
        assert_eq!(row2(&again), row2(&orig), "手で決めた高さは変えない");
        let _ = fs::remove_dir_all(&dir);
    }

    /// 編集した行だけ測っても、全部測った時と同じバイト列になる（SH-M5-4e2）。
    /// 前の保存で広げた行（1 行目）は編集した行のまま残るので、次の保存でも高さが書かれる。
    #[test]
    fn autosave_heights_edited_rows_only_same_bytes() {
        let mut b = book(&fixture("style_basic.xlsx"));
        assert!(crate::book::auto_heights(&b.doc.as_ref().unwrap().wb).is_empty());
        let same = |b: &crate::Book| {
            let doc = b.doc.as_ref().unwrap();
            let all = crate::book::heights_where(&doc.wb, None);
            let full = ppew_sml::save_xlsx_preserving_with_heights(
                doc.original.as_deref().unwrap(),
                &doc.wb,
                &all,
            )
            .unwrap();
            let bytes = xlsx_bytes(doc).unwrap();
            assert_eq!(bytes, full);
            bytes
        };
        b.state.sel = (0, 2);
        b.type_text(None, "6");
        assert!(b.commit_edit());
        let first = ppew_sml::open_bytes(&same(&b)).unwrap();
        let grown = first.row_heights(0).into_iter().find(|x| x.0 == 0);
        assert!(grown.is_some_and(|(_, h)| h > 20.0), "{grown:?}");
        b.state.sel = (5, 0);
        b.type_text(None, "7");
        assert!(b.commit_edit());
        let h = crate::book::auto_heights(&b.doc.as_ref().unwrap().wb);
        assert!(
            h.iter().all(|&(s, r, _)| s == 0 && (r == 0 || r == 5)),
            "{h:?}"
        );
        let second = ppew_sml::open_bytes(&same(&b)).unwrap();
        assert_eq!(second.row_heights(0).into_iter().find(|x| x.0 == 0), grown);
    }

    #[test]
    fn autosave_atomic_failed_write_keeps_original() {
        let dir = tmp("fail");
        let f = dir.join("表.xlsx");
        fs::copy(fixture("calc_basic.xlsx"), &f).unwrap();
        let before = fs::read(&f).unwrap();
        // 書き込みの途中で失敗した（強制終了も同じ: 差し替える前なので本体は元のまま）。
        let r = ppew_ui::files::write_unless_changed(
            &f,
            Stamp::read(&f),
            ppew_ui::files::Existing::Own,
            |w| {
                w.write_all(&before[..before.len() / 2])?;
                Err(io::Error::other("途中で止まった"))
            },
        );
        assert!(r.is_err());
        assert_eq!(fs::read(&f).unwrap(), before);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        // 前回の書きかけの一時ファイルが残っていても、本体は開ける。
        fs::write(dir.join(".表.xlsx.ppew-0.tmp"), &before[..10]).unwrap();
        assert!(ppew_sml::open_bytes(&fs::read(&f).unwrap()).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn autosave_atomic_xls_bytes_refused() {
        let mut b = book(&fixture("calc_basic.xlsx"));
        if let Some(d) = b.doc.as_mut() {
            d.original = None;
        }
        let e = xlsx_bytes(b.doc.as_ref().unwrap()).unwrap_err();
        assert!(matches!(e, Fail::Build(SaveError::Unsupported(MSG_XLS))));
    }

    #[test]
    fn autosave_atomic_edits_counted() {
        let mut b = book(&fixture("calc_basic.xlsx"));
        let mut f = OpenFile::new("a.xlsx".into(), None, true, None);
        let t0 = Instant::now();
        assert!(!f.sync_edits(b.edits, t0));
        let mut last = b.edits;
        let mut bumped = |b: &Book, what: &str| {
            assert!(b.edits > last, "{what} で数える");
            last = b.edits;
        };
        type_a1(&mut b, "1");
        bumped(&b, "入力");
        b.undo_redo(false, (800.0, 600.0));
        bumped(&b, "元に戻す");
        b.state.sel = (2, 2);
        assert!(b.freeze_here((800.0, 600.0)));
        bumped(&b, "枠の固定");
        b.state.sel = (0, 0);
        assert!(b.paste(Some("x\ty".into()), ppew_sml::PasteKind::All));
        bumped(&b, "貼り付け");
        assert!(f.sync_edits(b.edits, t0));
        assert!(!f.sync_edits(b.edits, t0), "同じ数なら数えない");
        assert!(f.autosave.dirty());
    }

    #[test]
    fn external_change_detected_within_three_seconds() {
        assert!(
            POLL * 2 < Duration::from_secs(3),
            "見逃しても次の見張りで3秒以内"
        );
        let dir = tmp("ext");
        let f = dir.join("表.xlsx");
        fs::write(&f, b"one").unwrap();
        let mut o = OpenFile::new(f.clone(), None, true, Stamp::read(&f));
        o.autosave.backup_done(true);
        assert!(!o.check(Stamp::read(&f)), "変わっていない");
        fs::write(&f, b"other app wrote").unwrap();
        assert!(o.check(Stamp::read(&f)));
        assert_eq!(o.watcher.state(), External::Changed);
        assert_eq!(o.autosave.stopped(), Some(ppew_ui::files::MSG_CHANGED));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_change_holds_autosave_until_choice() {
        let dir = tmp("hold");
        let f = dir.join("表.xlsx");
        fs::copy(fixture("calc_basic.xlsx"), &f).unwrap();
        let mut b = book(&f);
        let mut o = OpenFile::new(f.clone(), None, true, Stamp::read(&f));
        o.autosave.backup_done(true);
        type_a1(&mut b, "mine");
        let t0 = Instant::now();
        o.sync_edits(b.edits, t0);
        // 外で書き換えられた。
        fs::write(&f, b"theirs").unwrap();
        o.check(Stamp::read(&f));
        assert_eq!(o.autosave.wait(t0 + DELAY), None, "選ぶまで自動保存しない");
        assert!(o.autosave.manual_allowed().is_err(), "手での保存もしない");
        // 書き戻されても勝手には消さない。
        o.check(Stamp::read(&f));
        assert_eq!(o.watcher.state(), External::Changed);
        // 古い形のまま書こうとしても書かない。
        let bytes = xlsx_bytes(b.doc.as_ref().unwrap()).unwrap();
        let r = write(&f, o.watcher.known(), Existing::Opened, &bytes).unwrap();
        assert!(matches!(r, Saved::External(_)));
        assert_eq!(fs::read(&f).unwrap(), b"theirs");
        // 「このまま上書き」: 今の形を覚え直して再開する。
        o.overwrite(Stamp::read(&f));
        assert!(o.autosave.due(t0 + DELAY));
        let token = o.autosave.begin().unwrap();
        let Saved::Done(stamp) = write(&f, o.watcher.known(), Existing::Opened, &bytes).unwrap()
        else {
            panic!("書けるはず")
        };
        o.saved(stamp);
        o.autosave.finished(token, Ok(()));
        assert_eq!(a1(&f), "mine");
        assert!(!o.check(Stamp::read(&f)), "自分の保存は外の変更ではない");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_change_bar_in_f6_and_palette() {
        use crate::command_palette::{Command, Ctx, available};
        use crate::sheet_view::Pane;
        let dir = tmp("bar");
        let f = dir.join("表.xlsx");
        fs::copy(fixture("calc_basic.xlsx"), &f).unwrap();
        let mut b = book(&f);
        b.notice = None;
        b.file = Some(OpenFile::new(f.clone(), None, true, Stamp::read(&f)));
        let can = |b: &Book, c| available(c, &Ctx::of(b)).is_ok();
        // 帯が無い: F6 で回らず、コマンド検索の3つは使えない。
        assert!(!b.has_bar());
        assert_eq!(b.pane_step(Pane::Tabs, false, false), Pane::Grid);
        for c in [Command::Reload, Command::Overwrite, Command::CloseNotice] {
            assert!(!can(&b, c), "{c:?}");
        }
        // 外で変わった: 帯へ回り、読み直す・このまま上書きが使える。
        fs::write(&f, b"theirs").unwrap();
        b.file.as_mut().unwrap().check(Stamp::read(&f));
        assert!(b.has_external() && b.has_bar());
        assert_eq!(b.pane_step(Pane::Tabs, false, false), Pane::Notice);
        assert!(can(&b, Command::Reload) && can(&b, Command::Overwrite));
        assert!(!can(&b, Command::CloseNotice));
        // 閲覧モードでは上書きしない（読み直すは使える）。
        b.reader = true;
        assert!(can(&b, Command::Reload) && !can(&b, Command::Overwrite));
        b.reader = false;
        // 上書きしない本（.xls・切れた／置き換えた CSV）は「このまま上書き」を出さない。
        let o = b.file.as_mut().unwrap();
        o.autosave = Autosave::new(Some(MSG_XLS));
        assert!(!o.can_overwrite());
        assert!(can(&b, Command::Reload) && !can(&b, Command::Overwrite));
        b.file.as_mut().unwrap().autosave = Autosave::new(None);
        assert!(b.file.as_ref().unwrap().can_overwrite());
        // 通知: 閉じるが使える。
        b.notice = Some("x".into());
        assert!(can(&b, Command::CloseNotice));
        let _ = fs::remove_dir_all(&dir);
    }

    /// 別名保存の画面で元と同じ場所を選んだら「このまま上書き」と同じ流れに回す（同じ場所の判定）。
    #[test]
    fn external_change_save_as_same_place() {
        let dir = tmp("sameplace");
        let f = dir.join("表.xlsx");
        fs::copy(fixture("calc_basic.xlsx"), &f).unwrap();
        let b = book(&f);
        let doc = b.doc.as_ref().unwrap();
        let chosen = crate::csv_open::save_as_path(doc, dir.join(".").join("表.xlsx"));
        assert!(same_file(&f, &chosen));
        let copy = dir.join("表 のコピー.xlsx");
        assert!(!same_file(&f, &copy), "まだ無い先はふつうの別名保存");
        fs::copy(&f, &copy).unwrap();
        assert!(!same_file(&f, &copy), "中身が同じでも別のファイル");
        // CSV から開いた本は .xlsx で書くので、元の .csv と同じ場所にはならない。
        let csv = dir.join("c.csv");
        fs::write(&csv, b"a,b\n").unwrap();
        assert!(!same_file(&csv, &csv.with_extension("xlsx")));
        fs::remove_file(&f).unwrap();
        assert!(!same_file(&f, &f), "消えた元の場所には控えに取る版が無い");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_change_missing_file() {
        let dir = tmp("missing");
        let f = dir.join("表.xlsx");
        fs::write(&f, b"x").unwrap();
        let mut o = OpenFile::new(f.clone(), None, true, Stamp::read(&f));
        fs::remove_file(&f).unwrap();
        assert!(o.check(Stamp::read(&f)));
        assert_eq!(o.watcher.state(), External::Missing);
        assert!(!o.watcher.state().can_reload());
        assert!(o.autosave.stopped().is_some());
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn autosave_atomic_saving_and_cancelled() {
        let mut a = Autosave::new(None);
        a.backup_done(true);
        let t0 = Instant::now();
        a.edited(t0);
        assert!(!a.saving());
        let token = a.begin().unwrap();
        assert!(a.saving());
        assert_eq!(a.wait(t0 + DELAY), None, "保存中は次を待たない");
        // 書く直前に外での変更に気づいた: 保存済みにせず、また待てる。
        a.cancelled();
        assert!(!a.saving());
        assert_eq!(a.wait(t0 + DELAY), Some(Duration::ZERO));
        assert!(a.dirty());
        a.begin().unwrap();
        a.finished(token, Ok(()));
        assert!(!a.saving());
    }

    fn fail(message: &str, stop: bool, until_edit: bool) -> Failure {
        Failure {
            message: message.into(),
            stop,
            until_edit,
            refuse: None,
        }
    }

    /// 控えができて、1回編集した本。
    fn edited_once() -> Autosave {
        let mut a = Autosave::new(None);
        a.backup_done(true);
        a.edited(Instant::now());
        a
    }

    #[test]
    fn autosave_close_clean_closes_dirty_saves() {
        let mut a = Autosave::new(None);
        a.backup_done(true);
        assert_eq!(a.on_close(), CloseAction::Close, "編集が無ければすぐ閉じる");
        // 2秒を待たずに閉じる: 書いてから閉じる。
        a.edited(Instant::now());
        assert_eq!(a.on_close(), CloseAction::Save);
        let token = a.begin().unwrap();
        assert_eq!(
            a.on_close(),
            CloseAction::Wait,
            "保存中は書き終わるまで待つ"
        );
        a.finished(token, Ok(()));
        assert_eq!(a.on_close(), CloseAction::Close);
        // 保存中に打った編集は、書き終わってからもう一度書く。
        let token = a.begin().unwrap();
        a.edited(Instant::now());
        a.finished(token, Ok(()));
        assert_eq!(a.on_close(), CloseAction::Save);
    }

    #[test]
    fn autosave_quit_rewrites_edits_after_background_save() {
        let mut a = Autosave::new(None);
        a.backup_done(true);
        a.edited(Instant::now());
        let token = a.begin().unwrap();
        assert!(!a.quit_rewrite(), "書いている版に全部入っている");
        a.edited(Instant::now());
        assert!(a.quit_rewrite(), "保存の後の編集は今書く");
        a.hold(Some(ppew_ui::files::MSG_CHANGED));
        assert!(!a.quit_rewrite(), "外で変わったら書かない");
        a.hold(None);
        a.finished(token, Ok(()));
        assert!(!a.quit_rewrite(), "保存中でなければ on_close どおり");
        // 別名保存の最中は、開いた場所へ書き直さない。
        let token = a.begin_as().unwrap();
        a.edited(Instant::now());
        assert!(!a.quit_rewrite());
        a.finished(token, Ok(()));
        a.backup_done(true); // 別名保存の後は、書いた先の控えを取り直す。
        let token = a.begin().unwrap();
        a.edited(Instant::now());
        assert!(a.quit_rewrite(), "別名保存の印は終わると消える");
        a.cancelled();
        // 控えの無い本・上書きしない本は書かない。
        let mut b = Autosave::new(None);
        b.edited(Instant::now());
        b.backup_done(false);
        b.begin().unwrap();
        b.edited(Instant::now());
        assert!(!b.quit_rewrite());
        let mut c = Autosave::new(Some(MSG_XLS));
        c.begin().unwrap();
        c.edited(Instant::now());
        assert!(!c.quit_rewrite());
        let _ = token;
    }

    #[test]
    fn autosave_new_book_saved_is_clean() {
        // 保存先の無い新しい表: 編集が無ければ閉じ、あれば聞く（開くは呼ぶ側で断る）。
        assert_eq!(without_file(false, false), CloseAction::Close);
        let ask = CloseAction::Ask(MSG_NOT_SAVED.into());
        assert_eq!(without_file(true, false), ask);
        assert_eq!(Leave::Window.action(without_file(true, false)), ask);
        assert_eq!(Leave::Quit.action(without_file(true, false)), ask);
        // 初めての保存を書いている最中は、問いを重ねずに書き終わるのを待つ。
        for unsaved in [false, true] {
            assert_eq!(without_file(unsaved, true), CloseAction::Wait);
        }
        // 初めて書けた: その時点の編集までは保存済み（閉じても書き直さず、問いも出さない）。
        let mut f = OpenFile::saved_new(PathBuf::from("無題.xlsx"), None, 3);
        assert_eq!(f.on_close(3, Instant::now()), CloseAction::Close);
        assert_eq!(f.autosave.refused(), None);
        assert_eq!(f.autosave.stopped(), None);
        // 書いている間の編集は残り、控えを作ってから書く。
        assert_eq!(f.on_close(4, Instant::now()), CloseAction::Wait);
        f.autosave.backup_done(true);
        assert_eq!(f.on_close(4, Instant::now()), CloseAction::Save);
    }

    #[test]
    fn autosave_close_waits_for_backup() {
        let mut a = Autosave::new(None);
        a.edited(Instant::now());
        assert_eq!(
            a.on_close(),
            CloseAction::Wait,
            "控えを作っている最中は待つ"
        );
        a.backup_done(false);
        assert_eq!(a.on_close(), CloseAction::Ask(MSG_NO_BACKUP.into()));
    }

    #[test]
    fn autosave_close_asks_when_cannot_save() {
        // 上書きしない本（.xls・切れた／置き換えた CSV）。編集が無ければ聞かない。
        let mut a = Autosave::new(Some(MSG_XLS));
        assert_eq!(a.on_close(), CloseAction::Close);
        a.edited(Instant::now());
        assert_eq!(a.on_close(), CloseAction::Ask(MSG_XLS.into()));
        // 外で変わって止まっている。
        let mut a = edited_once();
        a.hold(Some(ppew_ui::files::MSG_CHANGED));
        assert_eq!(
            a.on_close(),
            CloseAction::Ask(ppew_ui::files::MSG_CHANGED.into())
        );
        a.hold(None);
        assert_eq!(a.on_close(), CloseAction::Save);
        // 書けない場所。
        let mut a = edited_once();
        a.read_only();
        assert_eq!(a.on_close(), CloseAction::Ask(MSG_READONLY.into()));
        // 前の保存が失敗した（もう一度は書かずに聞く）。
        let mut a = edited_once();
        let token = a.begin().unwrap();
        a.finished(token, Err(fail(MSG_FAILED, false, false)));
        assert_eq!(a.on_close(), CloseAction::Ask(MSG_FAILED.into()));
        // まだ保存できない編集: その理由で聞く。
        let mut a = edited_once();
        let token = a.begin().unwrap();
        a.finished(token, Err(fail("まだ保存できません", false, true)));
        assert_eq!(a.on_close(), CloseAction::Ask("まだ保存できません".into()));
        // 失敗の後に保存できたら、また閉じられる。
        let token = a.begin().unwrap();
        a.finished(token, Ok(()));
        assert_eq!(a.on_close(), CloseAction::Close);
    }

    #[test]
    fn autosave_close_counts_unseen_edits() {
        let dir = tmp("close");
        let f = dir.join("表.xlsx");
        fs::write(&f, b"x").unwrap();
        let mut o = OpenFile::new(f.clone(), None, true, Stamp::read(&f));
        o.autosave.backup_done(true);
        assert_eq!(o.on_close(0, Instant::now()), CloseAction::Close);
        // 最後の描画より後の編集も数えてから決める。
        assert_eq!(o.on_close(1, Instant::now()), CloseAction::Save);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn autosave_leave_reload_never_writes_first() {
        // 外で変わっていない（止まっていない）本でも、読み直す前に同じ場所へは書かない。
        assert_eq!(
            Leave::Reload.action(edited_once().on_close()),
            CloseAction::Ask(RELOAD_DETAIL.into())
        );
        let mut a = edited_once();
        a.hold(Some(ppew_ui::files::MSG_CHANGED));
        assert_eq!(
            Leave::Reload.action(a.on_close()),
            CloseAction::Ask(RELOAD_DETAIL.into()),
            "理由ではなく、編集が消えることを書く"
        );
        // 編集が無い・保存中は他と同じ。
        for a in [CloseAction::Close, CloseAction::Wait] {
            assert_eq!(Leave::Reload.action(a.clone()), a);
        }
        // 開く・閉じるは、書ける本は書いてから。
        for l in [Leave::Open, Leave::Window, Leave::Quit] {
            assert_eq!(l.action(CloseAction::Save), CloseAction::Save);
            assert_eq!(
                l.action(CloseAction::Ask(MSG_XLS.into())),
                CloseAction::Ask(MSG_XLS.into())
            );
        }
    }

    #[test]
    fn autosave_leave_prompt_names_what_happens() {
        assert_eq!(Leave::Window.prompt(), (CLOSE_ASK, CLOSE_BUTTONS));
        assert_eq!(Leave::Quit.prompt(), (CLOSE_ASK, CLOSE_BUTTONS));
        assert_eq!(
            Leave::Open.prompt(),
            (CLOSE_ASK, [SAVE_AS, DISCARD_OPEN, CANCEL])
        );
        let (head, buttons) = Leave::Reload.prompt();
        assert!(head.contains("消えます"));
        assert_eq!(buttons, [SAVE_AS, DISCARD_RELOAD, CANCEL]);
    }

    #[test]
    fn autosave_leave_merge() {
        use Leave::*;
        assert!(Quit.wins_over(Window) && Quit.wins_over(Open) && Quit.wins_over(Reload));
        assert!(Window.wins_over(Open) && Window.wins_over(Reload));
        assert!(!Window.wins_over(Quit) && !Open.wins_over(Window));
        // 同じ強さは先のまま（2つ目の開く・読み直すは捨てる）。
        assert!(!Open.wins_over(Reload) && !Reload.wins_over(Open));
        assert!(!Quit.wins_over(Quit) && !Window.wins_over(Window));
    }

    #[test]
    fn autosave_leave_saving_notice() {
        assert_eq!(saving_notice(&CloseAction::Wait), Some(MSG_SAVING_FIRST));
        assert_eq!(saving_notice(&CloseAction::Save), Some(MSG_SAVING_FIRST));
        assert_eq!(saving_notice(&CloseAction::Close), None);
        assert_eq!(saving_notice(&CloseAction::Ask("x".into())), None);
    }
}

#[cfg(test)]
mod keeps_overwritten_files {
    use super::*;

    /// 容量不足などで失敗したら、次の編集まで自動では再試行しない（すぐ繰り返して固まらない）。
    #[test]
    fn failed_save_waits_for_the_next_edit() {
        let mut a = Autosave::new(None);
        a.backup_done(true);
        let t0 = Instant::now();
        a.edited(t0);
        let token = a.begin().unwrap();
        let full = Fail::Io(io::Error::other("full"));
        a.finished(token, Err(classify(&full)));
        assert_eq!(a.wait(t0 + DELAY), None);
        assert!(a.manual_allowed().is_ok() && a.not_saved().is_some());
        a.edited(t0 + DELAY);
        assert_eq!(a.wait(t0 + DELAY), Some(DELAY));
    }

    /// 控えを写している間に外で書き換わったら、知っている形は写す前のまま（上書きは書かない）。
    #[test]
    fn overwrite_backup_does_not_adopt_a_later_version() {
        let p = std::env::temp_dir().join(format!("ppew-sheets-swap-{}", std::process::id()));
        std::fs::write(&p, b"seen").unwrap();
        let (ok, known) =
            stamp_then_backup(&p, || std::fs::write(&p, b"changed while copying").is_ok());
        assert!(ok);
        assert!(matches!(
            write(&p, known, Existing::Opened, b"mine"),
            Ok(Saved::External(_))
        ));
        std::fs::remove_file(&p).unwrap();
    }

    /// 別名で保存で選んだ既存ファイルは控えに残る。控えを取れなければ書かない。
    #[test]
    fn write_chosen_keeps_the_old_file() {
        let d = std::env::temp_dir().join(format!("ppew-sheets-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (p, backups) = (d.join("a.xlsx"), d.join("backups"));
        std::fs::write(&p, b"old").unwrap();
        write_chosen(Some(&backups), &p, &p, b"new").unwrap();
        let kept = ppew_ui::files::versions_of(&backups, &p).unwrap();
        assert_eq!(std::fs::read(&kept[0].0).unwrap(), b"old");

        // 控えの場所が作れない。
        std::fs::write(d.join("blocked"), b"").unwrap();
        assert!(write_chosen(Some(&d.join("blocked")), &p, &p, b"newer").is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"new");
    }
}
