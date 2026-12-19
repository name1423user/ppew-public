//! リンクを開く前の確認（AC-027）。各アプリで共用。ここは通信しない（開くのは確認の後、OS の既定ブラウザ）。

use gpui::{App, PromptButton, PromptLevel, Window};

/// リンクをクリックしたとき: 確認してから既定のブラウザで開く。開かない種類のリンクはその旨だけ出す。
pub fn confirm_open(url: &str, window: &mut Window, cx: &mut App) {
    if !openable(url) {
        // 答えは待たない（閉じるだけ）
        drop(window.prompt(
            PromptLevel::Warning,
            "このリンクは開けません",
            Some(&format!(
                "安全のため、http・https・mailto 以外のリンクは開きません。\n{}",
                url.replace(is_invisible, "")
            )),
            &[PromptButton::ok("閉じる")],
            cx,
        ));
        return;
    }
    let answer = window.prompt(
        PromptLevel::Info,
        "このリンクを既定のブラウザで開きますか？",
        Some(url),
        &[PromptButton::ok("開く"), PromptButton::cancel("キャンセル")],
        cx,
    );
    let url = url.to_owned();
    window
        .spawn(cx, async move |cx| {
            if answer.await == Ok(0) {
                let _ = cx.update(|_, cx| cx.open_url(&url));
            }
        })
        .detach();
}

/// 既定のブラウザに渡してよい URL か。http / https / mailto だけ（file: や javascript: などは開かない）。
pub fn openable(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    let ok_scheme = match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => rest.starts_with("//") && rest.len() > 2,
        "mailto" => !rest.is_empty(),
        _ => false,
    };
    // 空白・制御文字が混じった URL は OS の側で別の解釈をされうるので開かない
    ok_scheme
        && !url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || is_invisible(c))
}

/// 確認の画面の表示を偽れる文字（双方向制御・ゼロ幅・BOM など）。
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{AD}' | '\u{61C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0001}'..='\u{E007F}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_openable_schemes() {
        for ok in [
            "http://example.com",
            "https://example.com/a?b=c#d",
            "HTTPS://EXAMPLE.COM",
            "mailto:a@example.com",
        ] {
            assert!(openable(ok), "{ok}");
        }
        for ng in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "smb://server/share",
            "ftp://example.com",
            "C:\\Windows\\system32\\calc.exe",
            "https:",
            "https://",
            "mailto:",
            "https://example.com/a b",
            "https://example.com/\n",
            "https://example.com/\u{202E}fdp.exe",
            "https://exa\u{200B}mple.com",
            "",
        ] {
            assert!(!openable(ng), "{ng:?}");
        }
    }
}
