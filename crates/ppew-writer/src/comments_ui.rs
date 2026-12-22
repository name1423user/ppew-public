//! コメントの吹き出しと一覧・追加・返信・解決・削除（WR-M4-3b、SPEC:100・123・141）。GPUI なし。
//! 閲覧モードでは表示だけ（操作は `command_palette::available` と main.rs が止める）。

use ppew_wml::comments;
use ppew_wml::edit::{EditError, Editor, Pos};
use ppew_wml::model::Document;

/// スレッド1つ分の吹き出し。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub id: i32,
    /// 範囲の先頭のブロック（範囲が無ければ None）。
    pub block: Option<usize>,
    pub author: String,
    pub date: String,
    /// 対象の本文（長いときは先頭だけ）。
    pub anchor: String,
    pub text: String,
    pub resolved: bool,
    /// 返信（作成者・本文）。
    pub replies: Vec<(String, String)>,
}

const ANCHOR_MAX: usize = 30;

/// コメントのスレッドの一覧。`show_resolved` が false なら解決済みを隠す。
pub fn cards(doc: &Document, show_resolved: bool) -> Vec<Card> {
    comments::threads(doc)
        .into_iter()
        .filter(|(c, _)| show_resolved || !c.resolved)
        .map(|(c, replies)| {
            let anchor: String = comments::anchor_text(doc, c.id)
                .unwrap_or_default()
                .chars()
                .take(ANCHOR_MAX)
                .collect();
            Card {
                id: c.id,
                block: c.range.map(|(a, _)| a.block),
                author: c.author.clone(),
                date: c.date.clone(),
                anchor,
                text: c.text(),
                resolved: c.resolved,
                replies: replies
                    .iter()
                    .map(|r| (r.author.clone(), r.text()))
                    .collect(),
            }
        })
        .collect()
}

/// 1970-01-01 からの秒数を `YYYY-MM-DDTHH:MM:SSZ` にする（UTC。外部の時計の部品を使わない）。
pub fn iso_utc(secs: u64) -> String {
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // 暦の計算（Howard Hinnant の civil_from_days）。
    let z = days as i64 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

pub fn now() -> String {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    iso_utc(s)
}

/// 入力欄の文字（制御文字を除く）。
fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

pub fn add(
    ed: &mut Editor,
    from: Pos,
    to: Pos,
    author: &str,
    text: &str,
    date: &str,
) -> Result<i32, EditError> {
    ed.add_comment(from, to, author, date, &clean(text))
}

pub fn reply(
    ed: &mut Editor,
    parent: i32,
    author: &str,
    text: &str,
    date: &str,
) -> Result<i32, EditError> {
    ed.reply_comment(parent, author, date, &clean(text))
}

#[cfg(test)]
#[allow(clippy::module_inception)]
mod comments_ui {
    use super::*;

    fn ed() -> Editor {
        Editor::new(Document::new_blank())
    }

    #[test]
    fn iso_utc_known_dates() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(1_709_164_800 + 3661), "2024-02-29T01:01:01Z");
    }

    #[test]
    fn add_reply_resolve_delete_cards() {
        let mut e = ed();
        e.apply(ppew_wml::edit::Edit::InsertText {
            pos: Pos {
                block: 0,
                offset: 0,
            },
            text: "hello world".into(),
        })
        .unwrap();
        let id = add(
            &mut e,
            Pos {
                block: 0,
                offset: 0,
            },
            Pos {
                block: 0,
                offset: 5,
            },
            "A",
            "確認",
            "d",
        )
        .unwrap();
        reply(&mut e, id, "B", "了解", "d").unwrap();
        let c = cards(e.document(), false);
        assert_eq!(c.len(), 1);
        assert_eq!(
            (c[0].anchor.as_str(), c[0].text.as_str()),
            ("hello", "確認")
        );
        assert_eq!(c[0].replies, [("B".to_string(), "了解".to_string())]);
        e.set_comment_resolved(id, true).unwrap();
        assert!(cards(e.document(), false).is_empty());
        assert_eq!(cards(e.document(), true).len(), 1);
        e.delete_comment(id).unwrap();
        assert!(cards(e.document(), true).is_empty());
        assert!(
            add(
                &mut e,
                Pos {
                    block: 0,
                    offset: 0
                },
                Pos {
                    block: 0,
                    offset: 1
                },
                "A",
                "\n",
                "d"
            )
            .is_err()
        );
    }
}
