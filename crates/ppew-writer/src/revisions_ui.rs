//! 変更履歴の吹き出しと表示の切り替え（WR-M4-1b、SPEC:100・121・217）。GPUI なし。
//! 吹き出しは余白の一覧（`margin` 欄）に出す。ページ本文の見え方（取り消し線・下線）は WR-M4-1c（ppew-wml の配置が表示の種類を受けるのを待つ）。

use ppew_wml::model::{Block, Document, RevisionKind};
use ppew_wml::revisions::{self, RevisionView};

/// 吹き出し1つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Balloon {
    /// 本文のブロックの位置。
    pub block: usize,
    pub label: &'static str,
    pub author: String,
    pub date: String,
    pub text: String,
}

/// 表示の切り替え: すべて表示 → 変更後のみ → 変更前 → すべて表示。
pub fn next_view(v: RevisionView) -> RevisionView {
    match v {
        RevisionView::AllMarkup => RevisionView::Final,
        RevisionView::Final => RevisionView::Original,
        RevisionView::Original => RevisionView::AllMarkup,
    }
}

pub fn view_label(v: RevisionView) -> &'static str {
    match v {
        RevisionView::AllMarkup => "すべて表示",
        RevisionView::Final => "変更後のみ",
        RevisionView::Original => "変更前",
    }
}

fn inserted_text(doc: &Document, block: usize, start: usize, end: usize) -> String {
    match doc.body.get(block) {
        Some(Block::Paragraph(p)) => p
            .runs
            .iter()
            .flat_map(|r| r.text.chars())
            .skip(start)
            .take(end.saturating_sub(start))
            .collect(),
        _ => String::new(),
    }
}

/// 表示の種類で出す吹き出し。「変更後のみ」では削除を、「変更前」では挿入を出さない（書式の変更は常に出す）。
pub fn balloons(doc: &Document, view: RevisionView) -> Vec<Balloon> {
    revisions::list(doc)
        .into_iter()
        .filter_map(|e| {
            let m = e.mark;
            let (label, text) = match m.kind {
                RevisionKind::Insert if view != RevisionView::Original => {
                    ("挿入", inserted_text(doc, e.block, m.start, m.end))
                }
                RevisionKind::Delete if view != RevisionView::Final => ("削除", m.text),
                RevisionKind::Format => ("書式の変更", String::new()),
                _ => return None,
            };
            Some(Balloon {
                block: e.block,
                label,
                author: m.author,
                date: m.date,
                text,
            })
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::module_inception)]
mod revisions_ui {
    use super::*;
    use ppew_wml::model::{Paragraph, RevisionMark, Run};

    fn doc() -> Document {
        let mark = |id, kind, start, end, text: &str| RevisionMark {
            id,
            kind,
            author: "A".into(),
            date: "d".into(),
            start,
            end,
            text: text.into(),
            old_format: None,
        };
        Document {
            body: vec![Block::Paragraph(Paragraph {
                runs: vec![Run {
                    text: "abcdef".into(),
                    ..Default::default()
                }],
                revisions: vec![
                    mark(1, RevisionKind::Insert, 1, 3, ""),
                    mark(2, RevisionKind::Delete, 4, 4, "xy"),
                    mark(3, RevisionKind::Format, 0, 1, ""),
                ],
                ..Default::default()
            })],
            ..Default::default()
        }
    }

    #[test]
    fn view_cycles_through_all_three() {
        let v = RevisionView::AllMarkup;
        assert_eq!(next_view(next_view(next_view(v))), v);
        assert_eq!(view_label(next_view(v)), "変更後のみ");
    }

    #[test]
    fn balloons_follow_view() {
        let all = balloons(&doc(), RevisionView::AllMarkup);
        let l: Vec<_> = all.iter().map(|b| (b.label, b.text.as_str())).collect();
        assert_eq!(l, [("挿入", "bc"), ("削除", "xy"), ("書式の変更", "")]);
        let fin = balloons(&doc(), RevisionView::Final);
        assert_eq!(
            fin.iter().map(|b| b.label).collect::<Vec<_>>(),
            ["挿入", "書式の変更"]
        );
        let orig = balloons(&doc(), RevisionView::Original);
        assert_eq!(
            orig.iter().map(|b| b.label).collect::<Vec<_>>(),
            ["削除", "書式の変更"]
        );
    }
}
