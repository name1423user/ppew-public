//! 見本 ocr_japanese.png は自作（800×300、白地に黒の2行）。
//! 失敗の表示に認識した文字を出さない。

#[cfg(target_os = "macos")]
#[test]
fn ocr_japanese() {
    let lines = ppew_ocr::recognize(include_bytes!("ocr_japanese.png")).expect("認識に失敗"); // allow-compliance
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
        assert!(line.height > 0.1 && line.height < 0.4);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn ocr_rejects_non_image() {
    for bytes in [&b""[..], b"not an image"] {
        assert_eq!(
            ppew_ocr::recognize(bytes).err(),
            Some(ppew_ocr::Error::Failed)
        );
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn ocr_unsupported() {
    assert_eq!(
        ppew_ocr::recognize(b"").err(),
        Some(ppew_ocr::Error::Unsupported)
    );
}
