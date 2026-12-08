# PD-M0-4d: OS の文字認識（AC-018、SPEC:130,152,194）

調査日 2026-12-08。ビルドしていないのでシグネチャは文書上の確認のみ。

## 重要（POC-004 の前に判断が要る）
- Microsoft の文書は「Windows.Media.Ocr はパッケージ ID（MSIX）を持つデスクトップアプリだけが対象」と書いている
  https://github.com/MicrosoftDocs/winrt-api/blob/docs/windows.media.ocr/windows_media_ocr.md
- 反例: 非パッケージの Windows PowerShell から静的な AvailableRecognizerLanguages を呼ぶ手順が公式にある
  https://learn.microsoft.com/en-us/windows/powertoys/text-extractor
- 素の exe で RecognizeAsync が動くかは不明。POC-004 で最初に確かめる。駄目なら MSIX/sparse package（詳細未調査）か別エンジン

## macOS Vision（macOS 10.15+、端末内で処理）
流れ: VNImageRequestHandler に画像 → performRequests([VNRecognizeTextRequest]) → results の各 VNRecognizedTextObservation → topCandidates(1)
- 要求: recognitionLanguages（優先順。["ja-JP","en-US"]）、recognitionLevel（accurate/fast）、usesLanguageCorrection、
  automaticallyDetectsLanguage(13+)、revision3(13+)、supportedRecognitionLanguages(12+) で ja-JP の有無を実行時に確認
- perform は完了まで戻らない（UI スレッドの外で呼ぶ）
- 座標: boundingBox は 0〜1 の正規化、原点は左下（PDF の向きと同じ。ページの回転・CropBox は自分で換算）
- 範囲の矩形: VNRecognizedText の boundingBox(for:)。accurate では単語単位の精度（日本語の「単語」の切れ方は不明。行の矩形が確実）
- 出典 https://developer.apple.com/documentation/vision/vnrecognizetextrequest 、/vnimagerequesthandler/perform(_:) 、
  /vndetectedobjectobservation/boundingbox 、/vnrecognizedtext/boundingbox(for:) 、/recognizing-text-in-images
- 日本語が使える最小の macOS は不明（SPEC:201 の記事は未再確認）
- 新しい Swift 専用 API RecognizeTextRequest は macOS 15+。Rust からは VN 系を使う

### Rust（objc2-vision 0.3.2。ppew-slides の objc2 0.6 / 0.3.2 系と同じ版。crates/ppew-slides/Cargo.toml:19-24）
- VNRecognizeTextRequest::new / setRecognitionLanguages / setRecognitionLevel(VNRequestTextRecognitionLevel) /
  setUsesLanguageCorrection / setAutomaticallyDetectsLanguage / supportedRecognitionLanguagesAndReturnError / results
- VNImageRequestHandler::initWithCGImage_options（または initWithData_options） / performRequests_error
- VNRecognizedTextObservation::topCandidates, boundingBox / VNRecognizedText::string, confidence, boundingBoxForRange_error
- init 系・boundingBox などは unsafe fn。feature は型ごと（VNRequest, VNRecognizeTextRequest, VNRequestHandler, VNObservation,
  objc2-core-graphics など）
- 出典 https://docs.rs/objc2-vision/latest/objc2_vision/

## Windows.Media.Ocr
流れ: OcrEngine::TryCreateFromLanguage(Language "ja") → RecognizeAsync(SoftwareBitmap) → OcrResult.Lines → OcrLine.Words → OcrWord.Text/BoundingRect
- AvailableRecognizerLanguages / IsLanguageSupported(Language) で確認。TryCreate* は言語が無いと null
- MaxImageDimension を超える画像は不可 → ページの描画解像度を合わせる
- BoundingRect はピクセル・左上原点。OcrResult.TextAngle が null/0 でないときは回転補正が要る
- 1エンジン1言語（RecognizerLanguage）。日英混在を日本語エンジンで読んだ精度は不明（SPEC TBD-002）
- 出典 https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrengine

### 言語パックの条件
- 端末に OCR 言語のパックが必要（AvailableRecognizerLanguages の文書）
- 機能名 Language.OCR~~~ja-JP~0.0.1.0（形式は公式、ja-JP の値は形式からの当てはめ）。同じ言語の Language.Basic が先に必要
  https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/features-on-demand-language-fod
- 確認・追加（管理者の PowerShell） https://learn.microsoft.com/en-us/windows/powertoys/text-extractor
  Get-WindowsCapability -Online | Where-Object { $_.Name -Like 'Language.OCR*ja-JP*' } | Add-WindowsCapability -Online
- Windows 11 は一般ユーザーも設定の「時刻と言語」から言語と機能を追加できる（上の FOD の文書）
- アプリは自動で入れない（CLAUDE.md: ネットワーク禁止）。SPEC:152 の案内文を出すだけ

### Rust（windows crate。crates.io の最新 0.101.0、MIT OR Apache-2.0）
- feature: Media_Ocr, Graphics_Imaging, Globalization, Storage_Streams, Security_Cryptography
- windows::Media::Ocr::OcrEngine::{TryCreateFromLanguage, IsLanguageSupported, AvailableRecognizerLanguages, MaxImageDimension, RecognizeAsync}
- Globalization::Language::CreateLanguage(h!("ja"))
- Security::Cryptography::CryptographicBuffer::CreateFromByteArray → Graphics::Imaging::SoftwareBitmap::CreateCopyFromBuffer(buf, BitmapPixelFormat::Bgra8, w, h)
- 非同期の待ちは IAsyncOperation の .join()（windows-future。.get() ではない）
- null の戻り値は Rust では Err になる見込み（未確認）
- 出典 https://microsoft.github.io/windows-docs-rs/doc/windows/Media/Ocr/struct.OcrEngine.html 、https://docs.rs/windows-future/latest/windows_future/
- Cargo.lock には windows 0.57.0 / 0.61.3 / 0.62.2 が既にある（Cargo.lock:6200-6224）。揃えるなら 0.62.2 が候補（0.62 で上の API・feature 名が同じかは未確認）

## 実際に確かめたこと（2026-12-08、PD-M1-9）
- パッケージ ID の無い exe から Windows.Media.Ocr の `RecognizeAsync` まで CI の windows で動いた（MSIX は要らない。上の「不明」を置き換える）。ランナーの OCR 言語は en-US だけ。
- 言語は `IsLanguageSupported` で先に調べる（日本語が無ければ `Error::NoJapanese`）。
