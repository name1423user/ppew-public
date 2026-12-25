//! 道具バーの書体・大きさ・文字の色の入力の決まり（WR-M3-9b、SPEC:101）。GPUI なし。
//! 操作そのものは `Edit::SetRunStyle`。ここは選択肢の表と大きさの刻み（いまの値は `toolbar_state`）。

use ppew_wml::edit::{Edit, Pos};
use ppew_wml::model::Run;

/// フォントの選択肢（表示名 = 書き込む名前）。
pub const FONTS: [&str; 9] = [
    "游ゴシック",
    "游明朝",
    "Arial",
    "Times New Roman",
    "Courier New",
    "BIZ UDPGothic",
    "Zen Maru Gothic",
    "Carlito",
    "Caladea",
];
/// 文字色の選択肢（表示名、`RRGGBB`）。
pub const COLORS: [(&str, &str); 5] = [
    ("黒", "000000"),
    ("赤", "C00000"),
    ("青", "0070C0"),
    ("緑", "00B050"),
    ("灰", "7F7F7F"),
];
/// 大きさの下限・上限（半ポイント。Word は 1〜1638 pt）と、指定が無いときの見なし値（11pt）。
const MIN_HALF: u32 = 2;
const MAX_HALF: u32 = 3276;
const DEFAULT_HALF: u32 = 22;

/// 画面で選んだもの。`None` は直接指定を外してスタイルに戻す。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Font(Option<String>),
    Size(Option<u32>),
    Color(Option<String>),
}

/// 選択 `from`〜`to` に当てる編集。
pub fn edit(c: &Choice, from: Pos, to: Pos) -> Edit {
    let (mut font, mut size, mut color) = (None, None, None);
    match c {
        Choice::Font(f) => font = Some(f.clone()),
        Choice::Size(s) => size = Some(*s),
        Choice::Color(x) => color = Some(x.clone()),
    }
    Edit::SetRunStyle {
        from,
        to,
        font,
        size,
        color,
    }
}

/// 次に打つ文字の書式 `r` に当てる。
pub fn apply(c: &Choice, r: &mut Run) {
    match c.clone() {
        Choice::Font(f) => r.font = f,
        Choice::Size(s) => r.size = s,
        Choice::Color(x) => r.color = x,
    }
}

/// 「＋」「－」の1段（1pt）。指定が無ければ既定の大きさから。
pub fn step(cur: Option<u32>, up: bool) -> u32 {
    let c = cur.unwrap_or(DEFAULT_HALF);
    if up {
        (c + 2).min(MAX_HALF)
    } else {
        c.saturating_sub(2).max(MIN_HALF)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_wml::edit::Editor;
    use ppew_wml::model::{Block, Document, Paragraph};

    fn pos(offset: usize) -> Pos {
        Pos { block: 0, offset }
    }

    #[test]
    fn edit_changes_only_the_chosen_field() {
        let e = edit(&Choice::Size(Some(24)), pos(0), pos(2));
        assert!(matches!(
            e,
            Edit::SetRunStyle {
                font: None,
                size: Some(Some(24)),
                color: None,
                ..
            }
        ));
        let e = edit(&Choice::Color(None), pos(0), pos(2));
        assert!(matches!(
            e,
            Edit::SetRunStyle {
                color: Some(None),
                font: None,
                size: None,
                ..
            }
        ));
    }

    #[test]
    fn step_clamps() {
        assert_eq!(step(None, true), 24);
        assert_eq!(step(Some(24), false), 22);
        assert_eq!(step(Some(2), false), 2);
        assert_eq!(step(Some(3276), true), 3276);
    }

    #[test]
    fn applies_and_reads_back() {
        let mut doc = Document::default();
        doc.body.push(Block::Paragraph(Paragraph {
            runs: vec![Run {
                text: "abcd".into(),
                ..Default::default()
            }]
            .into(),
            ..Default::default()
        }));
        let mut ed = Editor::new(doc);
        ed.apply(edit(&Choice::Font(Some("Arial".into())), pos(0), pos(4)))
            .unwrap();
        ed.apply(edit(&Choice::Size(Some(24)), pos(0), pos(4)))
            .unwrap();
        let run = ed
            .copy(pos(0), pos(4))
            .unwrap()
            .paras
            .remove(0)
            .runs
            .remove(0);
        assert_eq!(
            (run.font.as_deref(), run.size, run.color),
            (Some("Arial"), Some(24), None)
        );
    }
}
