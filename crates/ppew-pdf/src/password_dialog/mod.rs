//! パスワード入力のダイアログの決まり（PD-M2-5c、AC-006、SPEC:118, 148, 161, 173）。
//! 状態機械だけで、ウィンドウに依存しない。パスワードは保存せず、Debug・文言・ログに出さない。

#![allow(dead_code)] // 一部は試験だけが使う

use ppew_pdfcore::load::{
    Access, Limits, OpenError, PasswordError, Permissions, open_for_save_with_password,
    permissions_and_access,
};
use ppew_ui::line_input::LineInput;
use zeroize::Zeroizing;

use crate::sign_cert_ui::ENCRYPTED_TEXT;

mod keychain;

pub const EMPTY_TEXT: &str = "パスワードを入力してください";
pub const WRONG_TEXT: &str = "パスワードが違います";
pub const SAVED_WRONG_TEXT: &str = "保存したパスワードでは開けませんでした。入力してください";
pub const REMEMBER_LABEL: &str = "このパソコンのキーチェーンに保存する";
pub const FAILED_TEXT: &str = "このファイルは開けません";
pub const OPEN_PROMPT: &str = "この PDF を開くにはパスワードが必要です";
pub const RESTRICTED_TEXT: &str =
    "この PDF は編集が制限されています。暗号化した PDF は署名・編集できません";
/// 伏せ字の最大の表示文字数（長さを知られにくくするため、これ以上は増やさない）。
pub const MASK_MAX: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Input,
    Checking,
    Wrong,
    Done,
    Cancelled,
    /// パスワード以外の理由で開けない。
    Failed,
}

/// 「開く」を押したときの結果。
pub enum Submit {
    /// 空のまま（文言を出して入力に戻る）。
    Empty,
    /// 確かめに回すパスワード（欄は消してある）。
    Attempt(Zeroizing<String>),
}

pub struct PasswordDialog {
    phase: Phase,
    input: LineInput,
    notice: Option<&'static str>,
    attempts: u32,
    /// 開けたらキーチェーンに保存する（利用者が選んだときだけ）。
    remember: bool,
    /// いま確かめているのはキーチェーンから読んだ物。
    from_keychain: bool,
}

// パスワードを Debug に出さない（欄の中身を持つので derive しない）。
impl std::fmt::Debug for PasswordDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PasswordDialog")
            .field("phase", &self.phase)
            .field("attempts", &self.attempts)
            .finish_non_exhaustive()
    }
}

impl Drop for PasswordDialog {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl Default for PasswordDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl PasswordDialog {
    pub fn new() -> Self {
        Self {
            phase: Phase::Input,
            input: LineInput::default(),
            notice: None,
            attempts: 0,
            remember: false,
            from_keychain: false,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// 間違えた回数。
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    pub fn remember(&self) -> bool {
        self.remember
    }

    pub fn toggle_remember(&mut self) {
        self.remember = !self.remember;
    }

    pub fn is_saved_attempt(&self) -> bool {
        self.from_keychain
    }

    /// 保存してあるパスワードで確かめ始める。打ち始め・確かめた後なら何もしない。
    pub fn start_saved(&mut self) -> bool {
        let fresh =
            self.phase == Phase::Input && self.input.text().is_empty() && self.attempts == 0;
        if fresh {
            self.phase = Phase::Checking;
            self.from_keychain = true;
            self.notice = None;
        }
        fresh
    }

    pub fn prompt(&self) -> &'static str {
        OPEN_PROMPT
    }

    /// 赤字で出す文言（空・違う・開けない）。
    pub fn notice(&self) -> Option<&'static str> {
        self.notice
    }

    /// 入力できるのは入力中と間違いの後だけ。打ち始めたら「間違い」は入力中に戻る。
    pub fn input_mut(&mut self) -> Option<&mut LineInput> {
        match self.phase {
            Phase::Input => {}
            Phase::Wrong => self.phase = Phase::Input,
            _ => return None,
        }
        Some(&mut self.input)
    }

    /// 欄を読むだけ（IME の問い合わせ用）。
    pub fn input(&self) -> &LineInput {
        &self.input
    }

    /// 伏せ字（文字数ぶんの●、最大 [`MASK_MAX`]）。
    pub fn masked(&self) -> String {
        "●".repeat(self.input.text().chars().count().min(MASK_MAX))
    }

    pub fn submit(&mut self) -> Submit {
        if !matches!(self.phase, Phase::Input | Phase::Wrong) {
            return Submit::Empty;
        }
        let text = self.input.committed();
        if text.is_empty() {
            self.phase = Phase::Input;
            self.notice = Some(EMPTY_TEXT);
            return Submit::Empty;
        }
        let password = Zeroizing::new(text);
        self.wipe();
        self.phase = Phase::Checking;
        self.from_keychain = false;
        self.notice = None;
        Submit::Attempt(password)
    }

    /// 確かめた結果を受ける。確認中でなければ無視する（古い結果）。
    pub fn finish(&mut self, result: Result<(), PasswordError>) {
        if self.phase != Phase::Checking {
            return;
        }
        match result {
            Ok(()) => self.phase = Phase::Done,
            Err(PasswordError::Wrong) if self.from_keychain => {
                self.phase = Phase::Wrong;
                self.notice = Some(SAVED_WRONG_TEXT);
            }
            Err(PasswordError::Wrong) => {
                self.attempts += 1;
                self.phase = Phase::Wrong;
                self.notice = Some(WRONG_TEXT);
            }
            Err(PasswordError::Required) => {
                self.phase = Phase::Input;
                self.notice = Some(EMPTY_TEXT);
            }
            Err(PasswordError::Open(_)) => {
                self.phase = Phase::Failed;
                self.notice = Some(FAILED_TEXT);
            }
        }
    }

    pub fn cancel(&mut self) {
        self.wipe();
        self.phase = Phase::Cancelled;
    }

    /// 欄の文字を同じ長さの別の文字で上書きしてから空にする。
    // shortcut: 打っている途中で String が伸びたときの古い領域は消せない。LineInput を Zeroizing にできたら置き換える。
    fn wipe(&mut self) {
        let (bytes, utf16) = (self.input.text().len(), self.input.len_utf16());
        self.input.unmark();
        self.input.replace(Some(0..utf16), &"x".repeat(bytes));
        self.input = LineInput::default();
    }
}

/// 欄の文字を、カーソルの前と後ろに分ける。
pub fn split_at_cursor(input: &LineInput) -> (&str, &str) {
    let text = input.text();
    text.split_at(input.cursor().min(text.len()))
}

/// 伏せ字をカーソルの前と後ろに分ける（合わせて最大 [`MASK_MAX`]）。
pub fn masked_split(input: &LineInput) -> (String, String) {
    let total = input.text().chars().count().min(MASK_MAX);
    let before = split_at_cursor(input).0.chars().count().min(total);
    ("●".repeat(before), "●".repeat(total - before))
}

/// IME などに返す伏せ字。位置がずれないよう UTF-16 の長さを保つ。
pub fn mask_for_ime(text: &str) -> String {
    "●".repeat(text.encode_utf16().count())
}

/// 開けた PDF が暗号化されていて編集できないときの帯の文。暗号化していなければ `None`。
/// 所有者パスワードは聞かない（暗号化した PDF は所有者でも編集・署名できない）。裏のスレッドから呼ぶ。
#[cfg(test)]
pub fn lock_notice(data: &[u8]) -> Option<&'static str> {
    restriction(&check(data, None))
}

type Check = Result<(Permissions, Result<Access, PasswordError>), OpenError>;

/// 権限とパスワードの下見。ファイル全体を読むので、帯とコピーの判定で使い回す。
fn check(data: &[u8], password: Option<&str>) -> Check {
    let pw = Zeroizing::new(password.unwrap_or_default().to_owned());
    permissions_and_access(data, pw, &Limits::default())
}

fn restriction(check: &Check) -> Option<&'static str> {
    let (permissions, access) = check.as_ref().ok()?;
    // 制限が先（所有者パスワードが空の PDF は `access` が所有者と返す）。
    if !permissions.can_edit() {
        return Some(RESTRICTED_TEXT);
    }
    match access {
        Ok(a) if a.owner => None,
        Err(PasswordError::Open(_)) => None,
        _ => Some(ENCRYPTED_TEXT),
    }
}

fn copy_denied(check: &Check) -> bool {
    check
        .as_ref()
        .is_ok_and(|(p, access)| !p.copy && !access.as_ref().is_ok_and(|a| a.owner))
}

/// 帯の文とコピー禁止を、まとめて調べる。パスワードなしは下見が1回で済む。裏のスレッドから呼ぶ。
pub fn lock_and_copy(data: &[u8], password: Option<&str>) -> (Option<&'static str>, bool) {
    let check = check(data, password);
    let lock = match password {
        Some(p) => lock_notice_with(data, p),
        None => restriction(&check),
    };
    (lock, copy_denied(&check))
}

/// 権限パスワード `password` で開いたあとの帯の文。保存・署名・ページ操作に使えるなら `None`。
/// 足りない権限は [`RESTRICTED_TEXT`]、対応していない暗号方式などは [`ENCRYPTED_TEXT`]（D-137）。裏のスレッドから呼ぶ。
pub fn lock_notice_with(data: &[u8], password: &str) -> Option<&'static str> {
    match open_for_save_with_password(data, password, &Limits::default()) {
        Ok(_) => None,
        Err(PasswordError::Required) => Some(RESTRICTED_TEXT),
        Err(_) => Some(ENCRYPTED_TEXT),
    }
}

/// 文字のコピーを断る PDF か（`password` で所有者として開いていれば断らない）。裏のスレッドから呼ぶ。
#[cfg(test)]
pub fn copy_blocked(data: &[u8], password: Option<&str>) -> bool {
    copy_denied(&check(data, password))
}

#[cfg(test)]
mod tests;
