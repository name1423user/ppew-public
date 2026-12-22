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
    /// 文書全体での通し番号（0 始まり）。ヘッダーフッターの奇数偶数の判定に使う。
    pub number: usize,
    /// セクションの最初のページ（先頭ページ別のヘッダーフッターを使う）。
    pub first_in_section: bool,
    /// ページ番号（開始番号の指定を反映）と総ページ数。
    pub page_no: u32,
    pub total: u32,
    pub columns: Vec<Page>,
}

/// 各セクションを新しいページから始め、段ごとに高さ `col_h` で積んで、`columns` 段ずつ 1 ページにまとめる。
/// shortcut: 連続セクション（同じページに続ける）・偶数奇数ページの区切り・段の釣り合わせは未対応（すべて次のページから、左の段から詰める）。
pub fn paginate_sections(secs: &[SectionFlow]) -> Vec<LaidPage> {
    let mut out = vec![];
    for (si, s) in secs.iter().enumerate() {
        let cols = s.columns.max(1);
        let flow = paginate_with_notes(&s.blocks, &s.notes, s.col_h);
        for (ci, chunk) in flow.chunks(cols).enumerate() {
            out.push(LaidPage {
                section: si,
                number: out.len(),
                first_in_section: ci == 0,
                page_no: out.len() as u32 + 1,
                total: 0,
                columns: chunk.to_vec(),
            });
        }
    }
    let total = out.len() as u32;
    for p in &mut out {
        p.total = total;
    }
    out
}
