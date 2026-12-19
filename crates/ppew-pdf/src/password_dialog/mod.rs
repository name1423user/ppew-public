//! パスワード入力のダイアログの決まり（PD-M2-5c、AC-006、SPEC:118, 148, 161, 173）。
//! 状態機械だけで、ウィンドウに依存しない。パスワードは保存せず、Debug・文言・ログに出さない。

#![allow(dead_code)] // 権限パスワードの経路は、編集の操作ができてから呼ぶ（PD-M3 以降）

use ppew_pdfcore::load::{Access, PasswordError};
use ppew_ui::line_input::LineInput;
use zeroize::Zeroizing;

pub const EMPTY_TEXT: &str = "パスワードを入力してください";
pub const WRONG_TEXT: &str = "パスワードが違います";
pub const FAILED_TEXT: &str = "このファイルは開けません";
pub const OPEN_PROMPT: &str = "この PDF を開くにはパスワードが必要です";
pub const OWNER_PROMPT: &str =
    "この PDF は編集が制限されています。権限のパスワードを入力してください";
/// 伏せ字の最大の表示文字数（長さを知られにくくするため、これ以上は増やさない）。
pub const MASK_MAX: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// 開くためのパスワード。
    Open,
    /// 編集のための権限（所有者）パスワード。
    Owner,
}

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
    pub purpose: Purpose,
    phase: Phase,
    input: LineInput,
    notice: Option<&'static str>,
    attempts: u32,
}

// パスワードを Debug に出さない（欄の中身を持つので derive しない）。
impl std::fmt::Debug for PasswordDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PasswordDialog")
            .field("purpose", &self.purpose)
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

impl PasswordDialog {
    pub fn new(purpose: Purpose) -> Self {
        Self {
            purpose,
            phase: Phase::Input,
            input: LineInput::default(),
            notice: None,
            attempts: 0,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// 間違えた回数。
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    pub fn prompt(&self) -> &'static str {
        match self.purpose {
            Purpose::Open => OPEN_PROMPT,
            Purpose::Owner => OWNER_PROMPT,
        }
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

/// IME などに返す伏せ字。位置がずれないよう UTF-16 の長さを保つ。
pub fn mask_for_ime(text: &str) -> String {
    "●".repeat(text.encode_utf16().count())
}

/// 編集の前に権限パスワードを求めるか（`access` の結果から）。
pub fn needs_owner_prompt(a: &Access) -> bool {
    a.needs_owner_password
}

/// 権限パスワードの確認の結果を `finish` に渡す形にする。利用者パスワードでは編集できないので「違う」。
pub fn owner_result(r: Result<Access, PasswordError>) -> Result<(), PasswordError> {
    match r {
        Ok(a) if a.owner => Ok(()),
        Ok(_) => Err(PasswordError::Wrong),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests;
