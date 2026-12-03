//! パッケージを開くときの失敗。画面には「このファイルは開けません（理由: ○○）」と出す（AC-023〜025, 028）。

use std::fmt;

/// パッケージを開く・部品を読むときの失敗。
///
/// 資料の中身（文字列）は持たない（CLAUDE.md「ログに資料の文字列を書かない」）。
#[derive(Debug)]
#[non_exhaustive]
pub enum OpenError {
    /// ファイルを読めなかった（存在しない・権限がないなど）。
    Io(std::io::Error),
    /// zip として読めない（途中で切れている・壊れている・暗号化など）。
    InvalidZip,
    /// 部品の数が上限を超えた。
    TooManyParts,
    /// 1つの部品の展開後の大きさが上限を超えた。
    PartTooLarge,
    /// 展開後の合計（またはファイル自体の大きさ）が上限を超えた。
    TotalTooLarge,
    /// 展開率が上限を超えた（zip 爆弾の疑い）。
    RatioTooHigh,
    /// 部品名・関係先が不正、またはパッケージの外を指している。
    InvalidPartName,
    /// 同じ部品名が2つ以上ある（大文字小文字の違いを含む）。
    DuplicatePartName,
    /// 指定した部品が無い。
    PartNotFound,
    /// 展開した大きさが宣言と違う・中身が壊れている。
    CorruptPart,
    /// XML に DTD（`<!DOCTYPE`）がある（XML 爆弾・外部実体の対策）。
    DtdForbidden,
    /// XML として読めない。
    InvalidXml,
}

impl OpenError {
    /// ユーザー向けの短い理由（日本語）。
    pub fn reason(&self) -> &'static str {
        match self {
            OpenError::Io(_) => "ファイルを読み込めません",
            OpenError::InvalidZip => "ファイルが壊れているか、対応していない形式です",
            OpenError::TooManyParts => "中の部品の数が多すぎます",
            OpenError::PartTooLarge => "展開すると大きすぎる部品があります",
            OpenError::TotalTooLarge => "展開すると大きすぎます",
            OpenError::RatioTooHigh => "圧縮率が異常に高く、危険なファイルの疑いがあります",
            OpenError::InvalidPartName => "不正な部品名があります",
            OpenError::DuplicatePartName => "同じ名前の部品が重複しています",
            OpenError::PartNotFound => "必要な部品がありません",
            OpenError::CorruptPart => "中の部品が壊れています",
            OpenError::DtdForbidden => "安全でない XML（DTD）を含んでいます",
            OpenError::InvalidXml => "中の XML が壊れています",
        }
    }
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "このファイルは開けません（理由: {}）", self.reason())
    }
}

impl std::error::Error for OpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            OpenError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for OpenError {
    fn from(e: std::io::Error) -> Self {
        OpenError::Io(e)
    }
}
