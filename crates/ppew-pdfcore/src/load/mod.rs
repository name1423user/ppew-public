//! 上限つきの読み込み（SPEC 7章、AC-025）。同じバイト列を lopdf（書き込み）と hayro（表示）が読む。
//!
//! hayro-syntax は展開に上限を持たず、口も無い（docs/vendor/hayro/API-NOTES.md）。そのため hayro に
//! 渡す前に、lopdf で読んで全ストリームを上限つきで展開してみる（`scan`）。下見で防げないものは
//! 同じ API-NOTES の「防げないもの」にある。

mod limits;
mod scan;

use std::panic::{AssertUnwindSafe, catch_unwind};

pub use limits::Limits;

/// 開けなかった理由。文言に資料の中身を入れない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// 壊れている・対応していない形。
    Invalid,
    /// 上限を超えた。
    TooLarge(Limit),
    /// パスワードが要る、または違う。
    Password,
}

/// どの上限に当たったか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Input,
    Stream,
    Total,
    Ratio,
    Nesting,
    FormDepth,
    Objects,
    Pages,
    ImagePixels,
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Password => "パスワードが違います",
            Self::Invalid | Self::TooLarge(_) => "このファイルは開けません",
        })
    }
}

impl std::error::Error for OpenError {}

/// 書き込み・追記保存に使う lopdf の文書を、上限の下見つきで読む。
pub fn open_lopdf(
    data: &[u8],
    password: &str,
    limits: &Limits,
) -> Result<lopdf::Document, OpenError> {
    if data.len() > limits.max_input_bytes {
        return Err(OpenError::TooLarge(Limit::Input));
    }
    guard(|| {
        let options = lopdf::LoadOptions {
            // shortcut: lopdf が写しを持ち消せない（SPEC:173）。口ができたら借用にする
            password: (!password.is_empty()).then(|| password.to_owned()),
            max_decompressed_size: Some(limits.max_stream_bytes),
            ..Default::default()
        };
        let doc = lopdf::Document::load_mem_with_options(data, options).map_err(|e| match e {
            lopdf::Error::InvalidPassword => OpenError::Password,
            lopdf::Error::Decompress(lopdf::DecompressError::MemoryLimitExceeded { .. }) => {
                OpenError::TooLarge(Limit::Stream)
            }
            _ => OpenError::Invalid,
        })?;
        // 復号できないと中身が読み込まれず下見が空になるので、ここで止める。
        if let Ok(encrypt) = doc.trailer.get(b"Encrypt") {
            let handler = doc
                .dereference(encrypt)
                .and_then(|(_, e)| e.as_dict()?.get(b"Filter")?.as_name());
            return Err(match handler {
                Ok(name) if name != b"Standard" => OpenError::Invalid,
                _ => OpenError::Password,
            });
        }
        scan::document(&doc, limits)?;
        Ok(doc)
    })
}

/// 表示に使う hayro の文書を開く。先に [`open_lopdf`] の下見を通す。
///
/// 描画でも hayro を呼ぶ所は [`guard`] で包むこと。
pub fn open_hayro(
    data: Vec<u8>,
    password: &str,
    limits: &Limits,
) -> Result<hayro_syntax::Pdf, OpenError> {
    drop(open_lopdf(&data, password, limits)?);
    guard(|| {
        let pdf = hayro_syntax::Pdf::new_with_password(data, password).map_err(|e| match e {
            hayro_syntax::LoadPdfError::Decryption(
                hayro_syntax::DecryptionError::PasswordProtected,
            ) => OpenError::Password,
            _ => OpenError::Invalid,
        })?;
        // 2つの解釈は同じとは限らないので、hayro が見る側でも測る。
        scan::hayro(&pdf, limits)?;
        Ok(pdf)
    })
}

/// 中の panic を「このファイルは開けません」にする。メモリ不足・無限ループ・スタックあふれは止まらない。
pub fn guard<T>(f: impl FnOnce() -> Result<T, OpenError>) -> Result<T, OpenError> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(Err(OpenError::Invalid))
}

#[cfg(test)]
mod load_security {
    use super::*;

    #[test]
    fn panic_becomes_invalid() {
        let r: Result<(), _> = guard(|| panic!("試し"));
        assert_eq!(r, Err(OpenError::Invalid));
        assert_eq!(OpenError::Invalid.to_string(), "このファイルは開けません");
    }

    #[test]
    fn defaults_match_d114() {
        let l = Limits::default();
        assert_eq!(l.max_input_bytes, 134_217_728);
        assert_eq!(l.max_stream_bytes, 67_108_864);
        assert_eq!(l.max_total_bytes, 1_073_741_824);
        assert_eq!((l.max_ratio, l.ratio_floor_bytes), (1000, 8_388_608));
        assert_eq!((l.max_nesting_depth, l.max_form_depth), (64, 16));
        assert_eq!((l.max_objects, l.max_pages), (1_000_000, 10_000));
        assert_eq!(l.max_image_pixels, 24_000_000);
    }
}
