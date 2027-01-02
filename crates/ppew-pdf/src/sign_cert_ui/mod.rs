//! 証明書（.p12 / .pfx）の選択とパスワード入力の決まり（PD-M4-1a、AC-010・AC-012、SPEC:122, 158）。
//! 状態機械だけで、ウィンドウに依存しない。パスワードは保存せず、Debug・文言・ログに出さない。
//! 証明書の中身（鍵）は持たない。持つのは選んだ場所（パス）と、表示用の主体・有効期限だけ。
//! OS のキーチェーンへの保存は、選んだときだけ（既定は保存しない）。実際の保存は crate が無いので未配線。

#![allow(dead_code)] // 署名の実行（PD-M4-1b）から呼ぶ

use std::path::{Path, PathBuf};

use ppew_pdfcore::load::OpenError;
use ppew_pdfcore::sign::SignError;
use ppew_ui::line_input::LineInput;
use zeroize::Zeroizing;

pub const EMPTY_TEXT: &str = "パスワードを入力してください";
pub const BAD_EXT_TEXT: &str = "証明書は .p12 または .pfx のファイルを選んでください";
pub const UNREADABLE_TEXT: &str = "証明書を読めません。パスワードが違う可能性があります";
pub const UNSUPPORTED_TEXT: &str = "この種類の鍵では署名できません";
pub const TOO_BIG_TEXT: &str = "証明書が大きすぎます";
pub const EXPIRED_TEXT: &str = "この証明書は有効期限が切れています";
/// 暗号化した PDF の署名・保存で返る `Open(Password)` の文言。
pub const ENCRYPTED_TEXT: &str = "暗号化した PDF は署名・編集できません";
pub const FAILED_TEXT: &str = "署名の準備に失敗しました";
pub const NO_GLYPH_TEXT: &str =
    "名前か理由に、署名の見た目に描けない字（絵文字など）があります。消すか置き換えてください";
pub const MASK_MAX: usize = 32;
/// 覚えておく最近の証明書の数。
pub const RECENT_MAX: usize = 5;

/// 表示用の日付（UTC）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

/// 選んだ証明書の表示。主体（名前）と有効期限だけ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertSummary {
    pub subject: String,
    pub not_after: Day,
}

impl CertSummary {
    pub fn expired(&self, today: Day) -> bool {
        self.not_after < today
    }

    /// 「名前（2027-01-31 まで）」の形。
    pub fn label(&self) -> String {
        let d = self.not_after;
        format!(
            "{}（{:04}-{:02}-{:02} まで）",
            self.subject, d.year, d.month, d.day
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// 証明書を選んでいない。
    Pick,
    Input,
    Checking,
    Done,
    Cancelled,
}

/// 「署名する」を押したときの結果。
pub enum Submit {
    /// 証明書が無い・パスワードが空（文言を出して入力に戻る）。
    Blocked,
    /// 署名に回す。パスワードは欄から消してある。
    Attempt {
        path: PathBuf,
        password: Zeroizing<String>,
        keychain: bool,
    },
}

pub struct CertDialog {
    phase: Phase,
    path: Option<PathBuf>,
    summary: Option<CertSummary>,
    input: LineInput,
    keychain: bool,
    notice: Option<&'static str>,
}

// パスワードを Debug に出さない（欄の中身を持つので derive しない）。
impl std::fmt::Debug for CertDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CertDialog")
            .field("phase", &self.phase)
            .field("keychain", &self.keychain)
            .finish_non_exhaustive()
    }
}

impl Drop for CertDialog {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl Default for CertDialog {
    fn default() -> Self {
        Self::new()
    }
}

fn is_cert_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("p12") || e.eq_ignore_ascii_case("pfx"))
}

impl CertDialog {
    pub fn new() -> Self {
        Self {
            phase: Phase::Pick,
            path: None,
            summary: None,
            input: LineInput::default(),
            keychain: false,
            notice: None,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn notice(&self) -> Option<&'static str> {
        self.notice
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn summary(&self) -> Option<&CertSummary> {
        self.summary.as_ref()
    }

    /// 選んだ証明書の表示（主体と有効期限。分からないときはファイル名）。
    pub fn shown(&self) -> Option<String> {
        match (&self.summary, &self.path) {
            (Some(s), _) => Some(s.label()),
            (None, Some(p)) => p.file_name().map(|n| n.to_string_lossy().into_owned()),
            _ => None,
        }
    }

    /// 証明書のファイルを選ぶ。拡張子が違えば選び直し。
    pub fn select(&mut self, path: PathBuf) {
        if matches!(self.phase, Phase::Checking | Phase::Done) {
            return;
        }
        self.wipe();
        self.summary = None;
        if is_cert_path(&path) {
            self.path = Some(path);
            self.phase = Phase::Input;
            self.notice = None;
        } else {
            self.path = None;
            self.phase = Phase::Pick;
            self.notice = Some(BAD_EXT_TEXT);
        }
    }

    /// 読めた証明書の表示を受ける。期限切れなら先に断る（パスワードの後ではなく）。
    pub fn set_summary(&mut self, s: CertSummary, today: Day) {
        if self.phase != Phase::Input {
            return;
        }
        if s.expired(today) {
            self.notice = Some(EXPIRED_TEXT);
        }
        self.summary = Some(s);
    }

    /// 場所を選ぶ前にパスワードを試した結果。違えば欄を空にして入れ直してもらう。
    pub fn checked(&mut self, r: Result<CertSummary, SignError>, today: Day) {
        if self.phase != Phase::Input {
            return;
        }
        match r {
            Ok(s) => {
                self.notice = None;
                self.set_summary(s, today);
            }
            Err(e) => {
                self.wipe();
                self.notice = Some(error_text(&e));
            }
        }
    }

    pub fn expired_shown(&self) -> bool {
        self.notice == Some(EXPIRED_TEXT)
    }

    /// 「OS のキーチェーンに保存する」。既定は保存しない。
    pub fn keychain(&self) -> bool {
        self.keychain
    }

    pub fn set_keychain(&mut self, on: bool) {
        if matches!(self.phase, Phase::Input | Phase::Pick) {
            self.keychain = on;
        }
    }

    /// 入力できるのは入力中だけ。
    pub fn input_mut(&mut self) -> Option<&mut LineInput> {
        (self.phase == Phase::Input).then_some(&mut self.input)
    }

    pub fn input(&self) -> &LineInput {
        &self.input
    }

    /// 伏せ字（最大 [`MASK_MAX`]）。
    pub fn masked(&self) -> String {
        "●".repeat(self.input.text().chars().count().min(MASK_MAX))
    }

    pub fn submit(&mut self) -> Submit {
        if self.phase != Phase::Input || self.expired_shown() {
            return Submit::Blocked;
        }
        let Some(path) = self.path.clone() else {
            return Submit::Blocked;
        };
        let text = self.input.committed();
        if text.is_empty() {
            self.notice = Some(EMPTY_TEXT);
            return Submit::Blocked;
        }
        let password = Zeroizing::new(text);
        self.wipe();
        self.phase = Phase::Checking;
        self.notice = None;
        Submit::Attempt {
            path,
            password,
            keychain: self.keychain,
        }
    }

    /// 署名の結果を受ける。確認中でなければ無視する。失敗の詳しい原因は出さない。
    pub fn finish(&mut self, result: Result<(), SignError>) {
        if self.phase != Phase::Checking {
            return;
        }
        match result {
            Ok(()) => {
                self.phase = Phase::Done;
                self.notice = None;
            }
            Err(e) => {
                self.phase = Phase::Input;
                self.notice = Some(error_text(&e));
            }
        }
    }

    /// パスワードを入れて初めて期限が分かるので、確認中に期限切れと分かったら入力に戻して断る。
    pub fn reject_expired(&mut self, s: CertSummary) {
        if self.phase != Phase::Checking {
            return;
        }
        self.phase = Phase::Input;
        self.summary = Some(s);
        self.notice = Some(EXPIRED_TEXT);
    }

    /// 署名に成功し、選んでいたときだけキーチェーンに保存する。
    pub fn should_save_to_keychain(&self) -> bool {
        self.phase == Phase::Done && self.keychain
    }

    pub fn cancel(&mut self) {
        self.wipe();
        self.phase = Phase::Cancelled;
    }

    // shortcut: 打っている途中で String が伸びたときの古い領域は消せない（password_dialog と同じ）。
    fn wipe(&mut self) {
        let (bytes, utf16) = (self.input.text().len(), self.input.len_utf16());
        self.input.unmark();
        self.input.replace(Some(0..utf16), &"x".repeat(bytes));
        self.input = LineInput::default();
    }
}

/// 署名の失敗の文言。原因は詳しく出さない。
pub fn error_text(e: &SignError) -> &'static str {
    match e {
        SignError::Certificate => UNREADABLE_TEXT,
        SignError::UnsupportedKey => UNSUPPORTED_TEXT,
        SignError::TooLarge(_) => TOO_BIG_TEXT,
        SignError::Open(OpenError::Password) => ENCRYPTED_TEXT,
        SignError::NoGlyph => NO_GLYPH_TEXT,
        _ => FAILED_TEXT,
    }
}

/// 最近使った証明書のパス（鍵・パスワードは持たない）。新しい順、同じパスは1つ。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecentCerts(Vec<PathBuf>);

impl RecentCerts {
    pub fn from_saved(paths: Vec<PathBuf>) -> Self {
        let mut r = Self::default();
        for p in paths.into_iter().rev() {
            r.add(p);
        }
        r
    }

    pub fn add(&mut self, p: PathBuf) {
        self.0.retain(|q| q != &p);
        self.0.insert(0, p);
        self.0.truncate(RECENT_MAX);
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.0
    }
}

#[cfg(test)]
mod tests;
