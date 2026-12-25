//! 変更履歴の吹き出しと表示の切り替え（WR-M4-1b、SPEC:100・121・217）。GPUI なし。
//! 吹き出しは余白の印（`marks`）を押すと出る。ページ本文の見え方（取り消し線・下線）は WR-M4-1c（ppew-wml の配置が表示の種類を受けるのを待つ）。

use ppew_wml::model::{Block, Document, RevisionKind};
use ppew_wml::revisions::{self, RevisionView};

/// 吹き出し1つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Balloon {
    /// 変更履歴の番号（承諾・却下に渡す）。
    pub id: i32,
    /// 本文のブロックの位置。
    pub block: usize,
    /// ブロックの中の始まり（文字の位置）。
    pub offset: usize,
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
                id: m.id,
                block: e.block,
                offset: m.start,
                label,
                author: m.author,
                date: m.date,
                text,
            })
        })
        .collect()
}

/// 作成者名の初期値（`Editor` の記録と同じ。空のときもこれにする）。
pub const DEFAULT_AUTHOR: &str = "るりあ";

pub fn author_or_default(a: &str) -> String {
    let a = a.trim();
    if a.is_empty() { DEFAULT_AUTHOR } else { a }.to_string()
}

/// 下の情報欄に出す記録の状態。`author` は記録中の作成者名、`pending` は未処理の件数。
pub fn status_label(author: Option<&str>, pending: usize) -> String {
    let head = match author {
        Some(a) => format!("変更履歴: 記録中（{a}）"),
        None => "変更履歴: 記録しない".to_string(),
    };
    if pending == 0 {
        head
    } else {
        format!("{head} ・ 未処理 {pending} 件")
    }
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
            old_style: None,
        };
        Document {
            body: vec![Block::Paragraph(Paragraph {
                runs: vec![Run {
                    text: "abcdef".into(),
                    ..Default::default()
                }]
                .into(),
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
    fn balloons_carry_revision_ids() {
        let ids: Vec<_> = balloons(&doc(), RevisionView::AllMarkup)
            .iter()
            .map(|b| b.id)
            .collect();
        assert_eq!(ids, [1, 2, 3]);
    }

    #[test]
    fn author_and_status_text() {
        assert_eq!(author_or_default("  "), "るりあ");
        assert_eq!(author_or_default(" B "), "B");
        assert_eq!(status_label(None, 0), "変更履歴: 記録しない");
        assert_eq!(
            status_label(Some("B"), 2),
            "変更履歴: 記録中（B） ・ 未処理 2 件"
        );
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
