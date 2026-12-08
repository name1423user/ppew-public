//! PPEW PDF の文字認識（OS の機能を使う。通信しない）。GPUI に依存しない。
//! 認識だけをする。ページに文字の層を足すのは ppew-pdfcore。

#[cfg(target_os = "macos")]
mod mac;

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

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// この OS の文字認識はまだ無い。
    Unsupported,
    /// 画像を読めないか、認識に失敗した。
    Failed,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::Unsupported => "この OS の文字認識にはまだ対応していません",
            Error::Failed => "文字を認識できませんでした",
        })
    }
}

impl std::error::Error for Error {}

/// 画像（PNG・JPEG などの中身。背景は不透明にする）から日本語と英語を行ごとに認識する。
/// 終わるまで戻らないので、画面のスレッドの外で呼ぶ。
#[cfg(target_os = "macos")]
pub fn recognize(image: &[u8]) -> Result<Vec<Line>, Error> {
    mac::recognize(image)
}

/// Mac 以外は未対応（Windows.Media.Ocr は後の手順）。
#[cfg(not(target_os = "macos"))]
pub fn recognize(_image: &[u8]) -> Result<Vec<Line>, Error> {
    Err(Error::Unsupported)
}
