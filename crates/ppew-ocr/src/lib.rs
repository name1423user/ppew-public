//! PPEW PDF の文字認識（OS の機能を使う。通信しない）。GPUI に依存しない。
//! 認識だけをする。ページに文字の層を足すのは ppew-pdfcore。
#![cfg_attr(test, allow(clippy::disallowed_methods))]

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows_ocr;
#[cfg(any(windows, test))]
mod words;

/// 認識した1行。座標は画像の幅と高さを 1 とした値で、原点は左下（PDF と同じ向き）。
/// ページ上の位置は、描画した範囲の幅と高さを掛けて出す。
/// 認識した文字がログに出ないように `Debug` は付けない。
pub struct Line {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// 認識する言語。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Languages {
    Japanese,
    English,
    #[default]
    Both,
}

impl Languages {
    /// OS の認識に渡す言語の印（優先順）。Windows は1つの言語しか使えないので、先頭を使う。
    pub fn tags(self) -> &'static [&'static str] {
        match self {
            Languages::Japanese => &["ja-JP"],
            Languages::English => &["en-US"],
            Languages::Both => &["ja-JP", "en-US"],
        }
    }
}

/// 字が小さい画像か。行の高さの中央値が `SMALL` 画素より低ければ、2倍に拡大して読み直す。
/// 12/28 の自作見本では、6pt の表が拡大で 43 マス中 14 → 39 になった（ふつうの大きさの字は変わらない）。
pub fn needs_zoom(lines: &[Line], image_height: u32) -> bool {
    const SMALL: f64 = 25.0;
    let mut heights: Vec<f64> = lines
        .iter()
        .map(|l| l.height * f64::from(image_height))
        .collect();
    heights.sort_by(f64::total_cmp);
    heights.get(heights.len() / 2).is_some_and(|&h| h < SMALL)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// この OS の文字認識はまだ無い。
    Unsupported,
    /// 画像を読めないか、認識に失敗した。
    Failed,
    /// Windows に日本語の文字認識（言語パック）が無い。
    NoJapanese,
    /// Windows に英語の文字認識（言語パック）が無い。
    NoEnglish,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::Unsupported => "この OS の文字認識にはまだ対応していません",
            Error::Failed => "文字を認識できませんでした",
            Error::NoJapanese => "日本語の文字認識には Windows の日本語言語パックが必要です",
            Error::NoEnglish => "英語の文字認識には Windows の英語言語パックが必要です",
        })
    }
}

impl std::error::Error for Error {}

/// 画像（PNG・JPEG などの中身。背景は不透明にする）から `languages` の文字を行ごとに認識する。
/// 終わるまで戻らないので、画面のスレッドの外で呼ぶ。
#[cfg(target_os = "macos")]
pub fn recognize(image: &[u8], languages: Languages) -> Result<Vec<Line>, Error> {
    mac::recognize(image, languages.tags())
}

/// 画像（PNG・JPEG などの中身。背景は不透明にする）から `languages` の文字を行ごとに認識する。
/// 終わるまで戻らないので、画面のスレッドの外で呼ぶ。
#[cfg(windows)]
pub fn recognize(image: &[u8], languages: Languages) -> Result<Vec<Line>, Error> {
    windows_ocr::recognize(image, languages)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn recognize(_image: &[u8], _languages: Languages) -> Result<Vec<Line>, Error> {
    Err(Error::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(height: f64) -> Line {
        Line {
            text: String::new(),
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height,
        }
    }

    #[test]
    fn needs_zoom_only_for_small_text() {
        assert!(needs_zoom(&[line(0.019), line(0.02), line(0.5)], 1000));
        assert!(!needs_zoom(&[line(0.025)], 1000));
        assert!(!needs_zoom(&[], 1000));
    }
}
