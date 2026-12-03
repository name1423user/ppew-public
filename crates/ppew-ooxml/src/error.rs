//! 読み込み・保存の失敗。資料の中身（文字列）は持たない（ログに資料の文字列を書かない）。

use std::fmt;

use ppew_core::package::OpenError;

/// .pptx を資料モデルにするときの失敗。
#[derive(Debug)]
#[non_exhaustive]
pub enum LoadError {
    /// 部品の読み込み・検査で失敗した（上限超え・DTD・壊れた XML など）。
    Open(OpenError),
    /// XML の入れ子が深すぎる（スタックあふれの対策）。
    TooDeep,
    /// 必須の部品・要素が無い（`presentation.xml` など）。
    Missing(&'static str),
    /// .ppt（PowerPoint 97-2003）として読めない。中身はユーザー向けの短い理由。
    Legacy(&'static str),
}

impl LoadError {
    /// ユーザー向けの短い理由（日本語）。
    pub fn reason(&self) -> &'static str {
        match self {
            LoadError::Open(e) => e.reason(),
            LoadError::TooDeep => "中の XML の入れ子が深すぎます",
            LoadError::Missing(_) => "必要な部品がありません",
            LoadError::Legacy(reason) => reason,
        }
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "このファイルは開けません（理由: {}）", self.reason())
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LoadError::Open(e) => Some(e),
            _ => None,
        }
    }
}

impl From<OpenError> for LoadError {
    fn from(e: OpenError) -> Self {
        LoadError::Open(e)
    }
}

/// 保存の失敗。元のファイルは変わっていない（一時ファイルに書いてから差し替えるため）。
#[derive(Debug)]
#[non_exhaustive]
pub enum SaveError {
    /// zip の読み書きに失敗した。
    Zip(zip::result::ZipError),
    /// ファイルの書き込み・差し替えに失敗した。
    Io(std::io::Error),
    /// 書き直す部品がパッケージに無い。
    UnknownPart,
    /// 元の部品の XML が読めない（書き直す部品だけを読むので、開けた資料でも起きうる）。
    Broken,
    /// まだ書き出せない中身（中身は短い理由）。
    Unsupported(&'static str),
    /// グラフの値を書き出せなかった。
    Chart(Box<ChartEditError>),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::Zip(e) => write!(f, "保存できませんでした（zip の書き出しに失敗: {e}）"),
            SaveError::Io(e) => write!(f, "保存できませんでした（{e}）"),
            SaveError::UnknownPart => write!(f, "保存できませんでした（書き直す部品がありません）"),
            SaveError::Broken => write!(
                f,
                "保存できませんでした（元のファイルの中身が壊れています）"
            ),
            SaveError::Unsupported(why) => write!(f, "保存できませんでした（{why}）"),
            SaveError::Chart(e) => write!(f, "保存できませんでした（{}）", e.reason()),
        }
    }
}

impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SaveError::Zip(e) => Some(e),
            SaveError::Io(e) => Some(e),
            SaveError::Chart(e) => Some(e.as_ref()),
            SaveError::UnknownPart | SaveError::Broken | SaveError::Unsupported(_) => None,
        }
    }
}

impl From<zip::result::ZipError> for SaveError {
    fn from(e: zip::result::ZipError) -> Self {
        SaveError::Zip(e)
    }
}

impl From<std::io::Error> for SaveError {
    fn from(e: std::io::Error) -> Self {
        SaveError::Io(e)
    }
}

/// グラフの値の編集の失敗（`set_chart_value`）。失敗したときは何も書き換えていない。
#[derive(Debug)]
#[non_exhaustive]
pub enum ChartEditError {
    /// 部品の読み込み・検査で失敗した。
    Open(OpenError),
    /// 中の Excel を書き出せなかった。
    Save(SaveError),
    /// 値が数ではない（無限大・NaN）。
    InvalidValue,
    /// その番号の系列が無い。
    SeriesNotFound,
    /// その番号の値が無い（空のセル・範囲の外）。
    PointNotFound,
    /// 値の参照式が読めない（1列か1行の範囲だけ扱う）。
    UnsupportedReference,
    /// 中に Excel（.xlsx）が埋め込まれていない（外部リンク・古い .xls など）。
    NoWorkbook,
    /// 参照式のシートが中の Excel に無い。
    SheetNotFound,
    /// 参照先のセルが中の Excel に無い。
    CellNotFound,
    /// 参照先のセルが式なので書き換えない。
    FormulaCell,
    /// XML が壊れている。
    Xml,
}

impl ChartEditError {
    /// ユーザー向けの短い理由（日本語）。
    pub fn reason(&self) -> &'static str {
        match self {
            ChartEditError::Open(e) => e.reason(),
            ChartEditError::Save(_) => "中のデータ表を書き出せませんでした",
            ChartEditError::InvalidValue => "数値を入れてください",
            ChartEditError::SeriesNotFound => "その系列がありません",
            ChartEditError::PointNotFound => "その値がありません",
            ChartEditError::UnsupportedReference => {
                "このグラフのデータの参照の形には対応していません"
            }
            ChartEditError::NoWorkbook => "このグラフには中にデータ表（Excel）がありません",
            ChartEditError::SheetNotFound => "データ表のシートが見つかりません",
            ChartEditError::CellNotFound => "データ表のセルが空なので書き換えられません",
            ChartEditError::FormulaCell => "データ表のこのセルは式なので書き換えられません",
            ChartEditError::Xml => "グラフの中の XML が壊れています",
        }
    }
}

impl fmt::Display for ChartEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "グラフの値を変えられませんでした（理由: {}）",
            self.reason()
        )
    }
}

impl From<ChartEditError> for SaveError {
    fn from(e: ChartEditError) -> Self {
        SaveError::Chart(Box::new(e))
    }
}

impl std::error::Error for ChartEditError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ChartEditError::Open(e) => Some(e),
            ChartEditError::Save(e) => Some(e),
            _ => None,
        }
    }
}

impl From<OpenError> for ChartEditError {
    fn from(e: OpenError) -> Self {
        ChartEditError::Open(e)
    }
}

impl From<SaveError> for ChartEditError {
    fn from(e: SaveError) -> Self {
        ChartEditError::Save(e)
    }
}
