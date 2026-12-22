//! 見本 ocr_japanese.png は自作（800×300、白地に黒の2行）。
//! 失敗の表示に認識した文字を出さない。

#[cfg(any(target_os = "macos", windows))]
#[test]
fn ocr_japanese() {
    let result = ppew_ocr::recognize(
        include_bytes!("ocr_japanese.png"),
        ppew_ocr::Languages::Both,
    );
    // CI の Windows には日本語の言語パックが無いことがある。失敗にせず、ログに理由を残す
    if cfg!(windows) && matches!(result, Err(ppew_ocr::Error::NoJapanese)) {
        use std::io::Write;
        let _ = writeln!(
            std::io::stderr(),
            "PROBE 日本語の言語パックが無いので ocr_japanese は飛ばした"
        );
        return;
    }
    let lines = result.expect("認識に失敗"); // allow-compliance
    let find = |word: &str| {
        lines
            .iter()
            .find(|l| l.text.replace(' ', "").contains(word))
    };
    let japanese = find("天気").expect("日本語の行が無い"); // allow-compliance
    let english = find("Hello").expect("英語の行が無い"); // allow-compliance
    // 原点は左下なので、上に描いた日本語の行のほうが y が大きい
    assert!(japanese.y > 0.5 && english.y < 0.5);
    for line in [japanese, english] {
        assert!(line.x > 0.0 && line.x < 0.1);
        assert!(line.width > 0.3 && line.x + line.width <= 1.0);
        assert!(line.height > 0.05 && line.height < 0.4);
    }
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn ocr_rejects_non_image() {
    for bytes in [&b""[..], b"not an image"] {
        assert_eq!(
            ppew_ocr::recognize(bytes, Default::default()).err(),
            Some(ppew_ocr::Error::Failed)
        );
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
#[test]
fn ocr_unsupported() {
    assert_eq!(
        ppew_ocr::recognize(b"", Default::default()).err(),
        Some(ppew_ocr::Error::Unsupported)
    );
}

/// 画面はこのエラーをそのまま案内に出せる（SPEC 5章の文言）。
#[test]
fn ocr_no_japanese_message() {
    assert_eq!(
        ppew_ocr::Error::NoJapanese.to_string(),
        "日本語の文字認識には Windows の日本語言語パックが必要です"
    );
}

/// 画面で選んだ言語が、そのまま OS の認識に渡る印になる。
#[test]
fn ocr_language_tags() {
    use ppew_ocr::Languages;
    assert_eq!(Languages::Japanese.tags(), ["ja-JP"]);
    assert_eq!(Languages::English.tags(), ["en-US"]);
    assert_eq!(Languages::default().tags(), ["ja-JP", "en-US"]);
}
