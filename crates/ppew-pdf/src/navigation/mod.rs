//! しおり・ページ一覧・ページ番号の入力による移動の決まり（PD-M2-4c、AC-005）。
//! ウィンドウなしでテストできる純粋な部分。しおりを読むのは ppew-pdfcore の `outline::outline`（裏のスレッド）。

use ppew_pdfcore::load::OpenError;
use ppew_pdfcore::outline::OutlineItem;

pub const NO_OUTLINE_TEXT: &str = "しおりはありません";
pub const OUTLINE_INVALID_TEXT: &str = "しおりを読めません";
pub const OUTLINE_TOO_LARGE_TEXT: &str = "しおりが大きすぎて表示できません";
pub const UNTITLED: &str = "（無題）";
/// 1段の字下げ（px）と、字下げする段数の上限。
pub const INDENT_PX: f32 = 12.0;
pub const MAX_INDENT_LEVELS: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct OutlineRow {
    pub title: String,
    pub indent: f32,
    /// 移動先（0 始まり）。無い・文書の外なら None（押せない行）。
    pub page: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum OutlineState {
    #[default]
    Loading,
    Ready(Vec<OutlineRow>),
    Invalid,
    TooLarge,
}

impl OutlineState {
    pub fn from_result(r: Result<Vec<OutlineItem>, OpenError>, page_count: usize) -> Self {
        match r {
            Ok(items) => Self::Ready(outline_rows(&items, page_count)),
            Err(OpenError::TooLarge(_)) => Self::TooLarge,
            Err(_) => Self::Invalid,
        }
    }

    /// 行が無いときの文言。
    pub fn notice(&self) -> Option<&'static str> {
        match self {
            Self::Loading => Some(crate::ui_layout::LOADING_TEXT),
            Self::Ready(rows) if rows.is_empty() => Some(NO_OUTLINE_TEXT),
            Self::Invalid => Some(OUTLINE_INVALID_TEXT),
            Self::TooLarge => Some(OUTLINE_TOO_LARGE_TEXT),
            Self::Ready(_) => None,
        }
    }
}

/// しおりの平らな並び（親の次に子）→ 表示行。深さは字下げの上限で止める。
pub fn outline_rows(items: &[OutlineItem], page_count: usize) -> Vec<OutlineRow> {
    items
        .iter()
        .map(|i| OutlineRow {
            title: if i.title.trim().is_empty() {
                UNTITLED.into()
            } else {
                i.title.clone()
            },
            indent: i.depth.min(MAX_INDENT_LEVELS) as f32 * INDENT_PX,
            page: i.page.filter(|p| *p < page_count),
        })
        .collect()
}

/// ページ番号の入力（1 始まり。全角の数字も可）→ 0 始まりのページ。
/// 数字以外・空は None（動かない）。0 は1ページ目、ページ数を超える数は最後のページに丸める。
pub fn parse_page_input(text: &str, page_count: usize) -> Option<usize> {
    if page_count == 0 {
        return None;
    }
    let digits: String = text
        .trim()
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            c => c,
        })
        .collect();
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let n = digits.parse::<usize>().unwrap_or(usize::MAX);
    Some(n.clamp(1, page_count) - 1)
}

#[cfg(test)]
mod tests;
