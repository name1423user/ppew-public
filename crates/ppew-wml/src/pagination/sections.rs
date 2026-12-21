//! セクションごとのページ設定と段組み（WR-M1-6b）。

use super::pages::{Block, Note, Page, paginate_with_notes};

/// 1つのセクションの内容と、その段の高さ・段の数。
#[derive(Debug, Clone, PartialEq)]
pub struct SectionFlow {
    pub blocks: Vec<Block>,
    pub notes: Vec<Note>,
    /// 段の高さ（本文の高さ。pt）。
    pub col_h: f32,
    pub columns: usize,
}

/// 組み上がった1ページ。`columns` は左の段から。
#[derive(Debug, Clone, PartialEq)]
pub struct LaidPage {
    pub section: usize,
    pub columns: Vec<Page>,
}

/// 各セクションを新しいページから始め、段ごとに高さ `col_h` で積んで、`columns` 段ずつ 1 ページにまとめる。
/// shortcut: 連続セクション（同じページに続ける）・偶数奇数ページの区切り・段の釣り合わせは未対応（すべて次のページから、左の段から詰める）。
pub fn paginate_sections(secs: &[SectionFlow]) -> Vec<LaidPage> {
    let mut out = vec![];
    for (si, s) in secs.iter().enumerate() {
        let cols = s.columns.max(1);
        let flow = paginate_with_notes(&s.blocks, &s.notes, s.col_h);
        for chunk in flow.chunks(cols) {
            out.push(LaidPage {
                section: si,
                columns: chunk.to_vec(),
            });
        }
    }
    out
}
