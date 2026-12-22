//! 文書の読み込みを守る（WR-M5-4d-6）。裏で呼び、panic はエラーにする。GPUI なし。

/// 深い入れ子でもあふれないスタック（裏の仕事のスレッドは小さい。`ppew_wml::legacy` と同じ値）。
const STACK: usize = 16 << 20;

/// `f` を大きなスタックの別スレッドで実行して待つ。panic は「開けません」の失敗になる。
// shortcut: 時間の上限は無い（SPEC に指定が無い。大きさの上限は読み込み側が持つ）。固まる入力が見つかったら足す。
pub fn guarded<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(f)
        .map_err(|e| e.to_string())?
        .join()
        .unwrap_or_else(|_| Err("このファイルは開けません".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_becomes_an_error() {
        assert_eq!(guarded(|| Ok(1)), Ok(1));
        let r: Result<(), String> = guarded(|| panic!("boom"));
        let raw = r.expect_err("panic");
        assert_eq!(
            crate::screen_text::open_error_message(std::path::Path::new("a.md"), b"", &raw),
            crate::screen_text::MSG_BROKEN
        );
    }
}
