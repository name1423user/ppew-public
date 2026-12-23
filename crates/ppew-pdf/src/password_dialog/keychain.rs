//! パスワードの保存（利用者が選んだときだけ OS のキーチェーンに置く）。中身もエラーの詳細もログに出さない。
// mutants: untested — OS のキーチェーンが要る（窓のテストの土台は保存も読み出しもしない）。実機で確認

use std::path::Path;

use gpui::Context;
use zeroize::Zeroizing;

use crate::{PdfApp, State};

const SAVE_FAILED: &str = "キーチェーンに保存できませんでした";
const DELETE_FAILED: &str = "キーチェーンから消せませんでした";
const DELETED: &str = "保存したパスワードを消しました";

/// キーチェーンの項目の名前（ファイルごと。パスワード自体は含めない）。
pub fn keychain_url(pdf: &Path) -> String {
    // 相対パスのまま使うと、別のフォルダの同じ名前の PDF と混ざる。
    let abs = std::path::absolute(pdf).unwrap_or_else(|_| pdf.to_path_buf());
    format!("ppew-pdf:{}", abs.display())
}

impl PdfApp {
    /// このファイルのパスワードが保存してあれば、それで開く。
    pub(crate) fn load_saved_password(&mut self, cx: &mut Context<Self>) {
        let Some(path) = &self.path else {
            return;
        };
        let task = cx.read_credentials(&keychain_url(path));
        cx.spawn(async move |this, cx| {
            // 読めない（キーチェーンが無い・断られた）ときは、そのまま入力してもらう。
            let Ok(Some((_, bytes))) = task.await else {
                return;
            };
            let bytes = Zeroizing::new(bytes);
            let Ok(s) = std::str::from_utf8(&bytes) else {
                return;
            };
            let pw = Zeroizing::new(s.to_string());
            let _ = this.update(cx, |app, cx| {
                if let State::Locked { data, dialog } = &mut app.state
                    && dialog.start_saved()
                {
                    let data = data.clone();
                    app.password_attempt(data, pw, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn save_password(&mut self, password: &str, cx: &mut Context<Self>) {
        let Some(path) = &self.path else {
            return;
        };
        let task = cx.write_credentials(&keychain_url(path), "ppew-pdf", password.as_bytes());
        cx.spawn(async move |this, cx| {
            let ok = task.await.is_ok();
            let _ = this.update(cx, |app, cx| {
                if ok {
                    app.saved_password = true;
                } else {
                    app.annot.status = Some(SAVE_FAILED);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 保存したパスワードを消す。`tell` なら結果を状態の帯に出す。
    pub(crate) fn forget_password(&mut self, tell: bool, cx: &mut Context<Self>) {
        let Some(path) = &self.path else {
            return;
        };
        let task = cx.delete_credentials(&keychain_url(path));
        cx.spawn(async move |this, cx| {
            let ok = task.await.is_ok();
            let _ = this.update(cx, |app, cx| {
                if ok {
                    app.saved_password = false;
                }
                if tell {
                    app.annot.status = Some(if ok { DELETED } else { DELETE_FAILED });
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod keychain_tests {
    use super::*;

    #[test]
    fn password_dialog_keychain_url_is_per_file() {
        // Windows では `/a/b.pdf` にドライブ名が付き、区切りも `\\` になる。
        let want = if cfg!(windows) {
            "a\\b.pdf"
        } else {
            "/a/b.pdf"
        };
        let url = keychain_url(Path::new("/a/b.pdf"));
        assert!(url.starts_with("ppew-pdf:") && url.ends_with(want), "{url}");
        assert_ne!(
            keychain_url(Path::new("/a/b.pdf")),
            keychain_url(Path::new("/c/b.pdf"))
        );
    }
}
