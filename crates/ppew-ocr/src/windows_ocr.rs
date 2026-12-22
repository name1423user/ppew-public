//! Windows.Media.Ocr。COM の初期化は windows クレートのファクトリーが必要なときにする。

use windows::Globalization::Language;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
    ExifOrientationMode, SoftwareBitmap,
};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::core::{HSTRING, Result};

use crate::{Error, Languages, Line, words};

pub fn recognize(image: &[u8], languages: Languages) -> std::result::Result<Vec<Line>, Error> {
    // DataWriter::WriteBytes は 4GiB 以上で panic するので先に断る
    if u32::try_from(image.len()).is_err() {
        return Err(Error::Failed);
    }
    // 日本語の認識は英字も読むので、「両方」は日本語で読む。
    let (tag, missing) = match languages {
        Languages::English => ("en", Error::NoEnglish),
        Languages::Japanese | Languages::Both => ("ja", Error::NoJapanese),
    };
    run(image, tag).map_err(|_| Error::Failed)?.ok_or(missing)
}

/// 言語 `tag` で認識する。その言語のパックが無ければ `None`。
fn run(image: &[u8], tag: &str) -> Result<Option<Vec<Line>>> {
    // 画像を先に読む（壊れた入力は言語パックの有無にかかわらず失敗にする）
    let bitmap = decode(image)?;
    let language = Language::CreateLanguage(&HSTRING::from(tag))?;
    if !OcrEngine::IsLanguageSupported(&language)? {
        return Ok(None);
    }
    let result = OcrEngine::TryCreateFromLanguage(&language)?
        .RecognizeAsync(&bitmap)?
        .join()?;
    // 傾きが分からないときは null（Err になる）
    let angle = result.TextAngle().and_then(|a| a.Value()).unwrap_or(0.0);
    let size = (
        f64::from(bitmap.PixelWidth()?),
        f64::from(bitmap.PixelHeight()?),
    );
    let mut lines = Vec::new();
    for line in result.Lines()? {
        let mut texts = Vec::new();
        let mut rects = Vec::new();
        for word in line.Words()? {
            let rect = word.BoundingRect()?;
            texts.push(word.Text()?.to_string_lossy());
            rects.push([rect.X, rect.Y, rect.Width, rect.Height].map(f64::from));
        }
        if let Some([x, y, width, height]) = words::bounds(&rects, angle, size) {
            lines.push(Line {
                text: words::join(&texts),
                x,
                y,
                width,
                height,
            });
        }
    }
    Ok(Some(lines))
}

/// 画像を読む。認識できる大きさ（MaxImageDimension）を超える画像は縮める（座標は比なので変わらない）。
fn decode(image: &[u8]) -> Result<SoftwareBitmap> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(image)?;
    writer.StoreAsync()?.join()?;
    stream.Seek(0)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;

    let (width, height) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    let max = OcrEngine::MaxImageDimension()?;
    let longest = width.max(height).max(max).max(1);
    let scale = |v: u32| (u64::from(v) * u64::from(max) / u64::from(longest)).max(1) as u32;
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(scale(width))?;
    transform.SetScaledHeight(scale(height))?;
    decoder
        .GetSoftwareBitmapTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    /// パッケージ ID の無い exe（このテスト）から RecognizeAsync まで呼べるかを、入っている言語で確かめる。
    /// 結果は CI のログに出すため、libtest が隠さない stderr へ直接書く。認識した文字は出さない。
    #[test]
    fn ocr_unpackaged_exe() {
        let tags: Vec<String> = OcrEngine::AvailableRecognizerLanguages()
            .expect("言語の一覧が取れない") // allow-compliance
            .into_iter()
            .filter_map(|l| Some(l.LanguageTag().ok()?.to_string_lossy()))
            .collect();
        let mut log = std::io::stderr();
        let _ = writeln!(log, "PROBE OCR の言語: {tags:?}");
        // 日本語が無い環境（CI の windows は en-US だけ）では、呼び出し側が区別できるエラーになる
        if !tags.iter().any(|t| t.starts_with("ja")) {
            let result = recognize(include_bytes!("../tests/ocr_japanese.png"), Languages::Both);
            assert_eq!(result.err(), Some(Error::NoJapanese));
        }
        let Some(tag) = tags.iter().find(|t| t.starts_with("en")).or(tags.first()) else {
            let _ = writeln!(log, "PROBE 言語パックが無いので RecognizeAsync は試せない");
            return;
        };
        let lines = run(include_bytes!("../tests/ocr_japanese.png"), tag)
            .expect("RecognizeAsync が失敗") // allow-compliance
            .expect("一覧にある言語が使えない"); // allow-compliance
        let _ = writeln!(log, "PROBE {tag} で認識できた行数: {}", lines.len());
        assert!(lines.iter().any(|l| l.text.contains("Hello")));
    }
}
