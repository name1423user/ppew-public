//! 右パネルのコメントの一覧（PLAN M8-T03b、AC-041・042）の決まり。ウィンドウなしでテストできる。
//!
//! - 今のスライドのコメントを、資料の順に並べる。返信はその下に字下げして続ける。
//! - 日時は読んだ文字列から「2026-11-22 14:30」の形にする。読めなければそのまま出す。
//! - 解決済みは薄く・印つき、従来の形式（legacy）は表示のみの断りを出す。
//! - 閲覧モードでも一覧は見られる（閲覧モードは資料にコメントがあるときだけ一覧のパネルを出す）。

use std::time::{SystemTime, UNIX_EPOCH};

use ppew_core::edit::Op;
use ppew_core::model::{
    Comment, CommentAuthor, CommentReply, Paragraph, Presentation, Run, Shape, ShapeKind, Slide,
    TextBody,
};

use crate::reader::Mode;

pub const HEADING: &str = "コメント";
pub const EMPTY: &str = "このスライドにコメントはありません";
pub const LEGACY: &str = "古い形式のコメント（表示のみ）";
pub const RESOLVED: &str = "解決済み";
/// 作者名の無いコメント（壊れた・作者の部品が無い資料）。
pub const ADD: &str = "追加";
pub const DELETE: &str = "削除";
pub const REPLY: &str = "返信";
pub const RESOLVE: &str = "解決";
pub const UNRESOLVE: &str = "解決を取り消す";
pub const REPLY_PLACEHOLDER: &str = "返信を入力";
pub const PLACEHOLDER: &str = "コメントを入力";
pub const EMPTY_BODY: &str = "コメントの本文を入力してください";
pub const NO_SLIDE: &str = "スライドがありません";
/// 従来の形式のコメントは削除・返信・解決できない（`EditError::CommentLocked` と同じ文言）。
pub const LOCKED: &str = "古い形式のコメントは編集できません";
pub const NO_COMMENT: &str = "コメントが見つかりません";
pub const NO_AUTHOR: &str = "（作者不明）";

/// 一覧の1行（コメント本体か返信）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// スライドの中でのコメントの番号（返信は親の番号）。
    pub index: usize,
    /// 0 = コメント、1 = 返信（字下げ）。
    pub depth: u8,
    pub author: String,
    pub created: String,
    pub body: String,
    /// 解決済み（返信は親に合わせて薄くする）。
    pub resolved: bool,
    /// 従来の形式（コメント本体の行だけが立つ）。
    pub legacy: bool,
}

/// `2026-11-22T14:30:05.123Z` → `2026-11-22 14:30`。形が違えば読んだまま。
pub fn format_created(s: &str) -> String {
    let b = s.as_bytes();
    let digits =
        |r: std::ops::Range<usize>| b.get(r).is_some_and(|d| d.iter().all(u8::is_ascii_digit));
    let ok = digits(0..4)
        && b.get(4) == Some(&b'-')
        && digits(5..7)
        && b.get(7) == Some(&b'-')
        && digits(8..10)
        && matches!(b.get(10), Some(b'T' | b' '))
        && digits(11..13)
        && b.get(13) == Some(&b':')
        && digits(14..16);
    match (ok, s.get(..10), s.get(11..16)) {
        (true, Some(d), Some(t)) => format!("{d} {t}"),
        _ => s.to_string(),
    }
}

/// 本文の文字（段落は改行でつなぐ）。
pub fn body_text(body: &TextBody) -> String {
    body.paragraphs
        .iter()
        .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn author(name: &str) -> String {
    match name.trim() {
        "" => NO_AUTHOR.to_string(),
        n => n.to_string(),
    }
}

/// 今のスライドの一覧。空なら `EMPTY` を出す。
pub fn rows(slide: Option<&Slide>) -> Vec<Row> {
    let mut out = Vec::new();
    for (index, c) in slide
        .map(|s| s.comments.as_slice())
        .unwrap_or_default()
        .iter()
        .enumerate()
    {
        out.push(Row {
            index,
            depth: 0,
            author: author(&c.author.name),
            created: format_created(&c.created),
            body: body_text(&c.body),
            resolved: c.resolved,
            legacy: c.legacy,
        });
        out.extend(c.replies.iter().map(|r| Row {
            index,
            depth: 1,
            author: author(&r.author.name),
            created: format_created(&r.created),
            body: body_text(&r.body),
            resolved: c.resolved,
            legacy: false,
        }));
    }
    out
}

/// 印の直径（論理ピクセル。ズームに依らない）。
pub const MARKER_PX: f32 = 16.0;
/// 並べるときの間隔。
const STEP: f32 = MARKER_PX + 2.0;
/// 図形の角から印を外へずらす量（角の大きさ変えのつまみを隠さない）。
const LIFT: f32 = 15.0;
/// shortcut: 印は200個まで（重なりの確認が個数の2乗以上。超える資料が出たら格子で管理する）。一覧には全部出る。
const MAX_MARKERS: usize = 200;

/// スライド上の印。`x`・`y` は中心の画面上の位置（論理ピクセル）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    /// スライドの中でのコメントの番号。
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub resolved: bool,
}

/// 図形の枠の右上（EMU）。マスター・レイアウト由来の図形は番号が重なり得るので見ない。
/// shortcut: 回転は見ない。グループの中の図形はいちばん外のグループの右上（正確に要るなら ppew-core に図形の枠を返す関数を頼む）。
fn top_right(shapes: &[Shape], id: u32) -> Option<(i64, i64)> {
    fn has(s: &Shape, id: u32) -> bool {
        s.id == id
            || matches!(&s.kind, ShapeKind::Group { children, .. } if children.iter().any(|c| has(c, id)))
    }
    let r = shapes
        .iter()
        .find(|s| !s.inherited && has(s, id))?
        .transform
        .rect;
    Some((r.x.0.saturating_add(r.width.0), r.y.0))
}

/// 今のスライドの印。`area` はスライドの白地の (左, 上, 右, 下)、`size` はスライドの EMU。
/// 位置（`pos`）のあるコメントはその位置。無ければ付け先の図形の右上、付け先が無い・見つからなければ
/// スライドの右上に、重ならないように左へ（端まで来たら下の段へ）並べる（D-118）。
pub fn markers(slide: Option<&Slide>, area: (f32, f32, f32, f32), size: (i64, i64)) -> Vec<Marker> {
    let Some(slide) = slide else {
        return Vec::new();
    };
    // スライドの外の位置は白地の端に寄せる。
    let px = |v: i64, s: i64, a0: f32, a1: f32| {
        if s <= 0 {
            a0
        } else {
            a0 + (v as f64 / s as f64).clamp(0.0, 1.0) as f32 * (a1 - a0)
        }
    };
    let at = |x, y| (px(x, size.0, area.0, area.2), px(y, size.1, area.1, area.3));
    let comments = || slide.comments.iter().enumerate().take(MAX_MARKERS);
    let mut out: Vec<Marker> = comments()
        .filter_map(|(index, c)| {
            let (x, y) = c.position?;
            let (x, y) = at(x.0, y.0);
            Some(Marker {
                index,
                x,
                y,
                resolved: c.resolved,
            })
        })
        .collect();
    for (index, c) in comments().filter(|(_, c)| c.position.is_none()) {
        let half = MARKER_PX / 2.0;
        let (x, y) = match c.anchor_shape.and_then(|id| top_right(&slide.shapes, id)) {
            Some((x, y)) => {
                let (x, y) = at(x, y);
                (x, y - LIFT)
            }
            None => (area.2 - half, area.1 + half),
        };
        let columns = ((x - area.0) / STEP).max(0.0) as usize + 1;
        let slot = |k: usize| {
            (
                x - (k % columns) as f32 * STEP,
                y + (k / columns) as f32 * STEP,
            )
        };
        // 置いた印1個がふさぐ候補は4個まで。
        let (x, y) = (0..=out.len() * 4)
            .map(slot)
            .find(|&(x, y)| {
                out.iter()
                    .all(|m| (m.x - x).abs() >= MARKER_PX || (m.y - y).abs() >= MARKER_PX)
            })
            .unwrap_or((x, y));
        out.push(Marker {
            index,
            x,
            y,
            resolved: c.resolved,
        });
    }
    out
}

/// 印を押して一覧で強調する（スライドの番号, コメントの番号）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Focus(pub Option<(usize, usize)>);

impl Focus {
    /// 印を押した: その行を強調する。
    pub fn reveal(&mut self, slide: usize, index: usize) {
        self.0 = Some((slide, index));
    }

    pub fn is(&self, slide: usize, index: usize) -> bool {
        self.0 == Some((slide, index))
    }
}

/// 閲覧モードで一覧のパネルを出すか（資料のどこかにコメントがあるときだけ。無い資料の閲覧は今までどおり全幅）。
pub fn shown_in_reader(pres: &Presentation, mode: Mode) -> bool {
    !mode.allows_edit() && pres.slides.iter().any(|s| !s.comments.is_empty())
}

/// 追加・削除の入口を出すか（閲覧モードでは出さない。AC-042）。
pub fn entry_shown(mode: Mode) -> bool {
    mode.allows_edit()
}

/// `2026-11-22T14:30:05.000`（UTC）。日付の換算は days→civil の標準的な式。
pub fn iso_now(now: SystemTime) -> String {
    let secs = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn paragraphs(text: &str) -> Vec<Paragraph> {
    text.trim()
        .lines()
        .map(|l| Paragraph {
            runs: vec![Run {
                text: l.to_string(),
                ..Default::default()
            }],
            ..Default::default()
        })
        .collect()
}

/// 追加の操作（末尾に足す）。本文が空（空白だけ）なら理由を返す。作者名は `ui::settings` の決まりで呼ぶ側が渡す。
pub fn insert_op(
    pres: &Presentation,
    slide: usize,
    text: &str,
    author: &str,
    now: SystemTime,
) -> Result<Op, &'static str> {
    let s = pres.slides.get(slide).ok_or(NO_SLIDE)?;
    if text.trim().is_empty() {
        return Err(EMPTY_BODY);
    }
    let paragraphs = paragraphs(text);
    Ok(Op::InsertComment {
        slide,
        index: s.comments.len(),
        comment: Box::new(Comment {
            author: CommentAuthor {
                name: author.to_string(),
                id: String::new(),
            },
            created: iso_now(now),
            body: TextBody {
                paragraphs,
                ..Default::default()
            },
            ..Default::default()
        }),
    })
}

/// 削除の操作。従来の形式（legacy）は削除できない旨を返す（文言は `EditError::CommentLocked` と同じ）。
pub fn delete_op(pres: &Presentation, slide: usize, index: usize) -> Result<Op, String> {
    locked_check(pres, slide, index)?;
    Ok(Op::DeleteComment { slide, index })
}

/// 解決の入れ替え（解決済みなら取り消し）。従来の形式は断る。
pub fn toggle_resolved_op(pres: &Presentation, slide: usize, index: usize) -> Result<Op, String> {
    let c = locked_check(pres, slide, index)?;
    Ok(Op::SetCommentResolved {
        slide,
        index,
        resolved: !c.resolved,
    })
}

/// 返信の操作（返信の末尾に足す）。本文が空なら理由、従来の形式は `LOCKED`。
pub fn reply_op(
    pres: &Presentation,
    slide: usize,
    comment: usize,
    text: &str,
    author: &str,
    now: SystemTime,
) -> Result<Op, String> {
    let c = locked_check(pres, slide, comment)?;
    if text.trim().is_empty() {
        return Err(EMPTY_BODY.to_string());
    }
    Ok(Op::InsertCommentReply {
        slide,
        comment,
        index: c.replies.len(),
        reply: Box::new(CommentReply {
            author: CommentAuthor {
                name: author.to_string(),
                id: String::new(),
            },
            created: iso_now(now),
            body: TextBody {
                paragraphs: paragraphs(text),
                ..Default::default()
            },
            ..Default::default()
        }),
    })
}

fn locked_check(pres: &Presentation, slide: usize, index: usize) -> Result<&Comment, String> {
    let c = pres
        .slides
        .get(slide)
        .and_then(|s| s.comments.get(index))
        .ok_or(NO_COMMENT)?;
    if c.legacy {
        return Err(LOCKED.to_string());
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppew_core::model::{Comment, CommentAuthor, CommentReply, Paragraph, Run};

    fn body(lines: &[&str]) -> TextBody {
        TextBody {
            paragraphs: lines
                .iter()
                .map(|t| Paragraph {
                    runs: vec![Run {
                        text: (*t).into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn who(name: &str) -> CommentAuthor {
        CommentAuthor {
            name: name.into(),
            id: String::new(),
        }
    }

    fn shape(id: u32, x: i64, y: i64, width: i64) -> Shape {
        use ppew_core::model::{Emu, Rect, Transform};
        Shape {
            id,
            name: String::new(),
            transform: Transform {
                rect: Rect {
                    x: Emu(x),
                    y: Emu(y),
                    width: Emu(width),
                    height: Emu(10),
                },
                rotation: 0,
                flip_h: false,
                flip_v: false,
            },
            kind: ShapeKind::Unsupported { fallback: None },
            source: Default::default(),
            inherited: false,
            hyperlink: None,
            placeholder: None,
        }
    }

    // 白地は 1000x500 EMU を 1000x500 px で (0,0) から。
    const AREA: (f32, f32, f32, f32) = (0.0, 0.0, 1000.0, 500.0);

    fn places(s: &Slide) -> Vec<(usize, f32, f32)> {
        markers(Some(s), AREA, (1000, 500))
            .iter()
            .map(|m| (m.index, m.x, m.y))
            .collect()
    }

    #[test]
    fn comments_panel_markers() {
        use ppew_core::model::Emu;
        let mut inherited = shape(2, 0, 0, 1);
        inherited.inherited = true;
        let mut group = shape(5, 100, 300, 200);
        group.kind = ShapeKind::Group {
            child_rect: group.transform.rect,
            children: vec![shape(6, 0, 0, 1)],
        };
        let comment = |anchor_shape| Comment {
            anchor_shape,
            ..Default::default()
        };
        let s = Slide {
            shapes: vec![inherited, shape(2, 400, 200, 100), group],
            comments: vec![
                comment(Some(2)),
                comment(Some(6)),
                comment(Some(99)),
                comment(None),
                Comment {
                    position: Some((Emu(-5), Emu(9999))),
                    anchor_shape: Some(2),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            places(&s),
            vec![
                // pos があるものはそのまま（外は端に寄せる）。
                (4, 0.0, 500.0),
                // 図形の右上（継承の同じ番号は見ない）。
                (0, 500.0, 185.0),
                // グループの中はグループの右上。
                (1, 300.0, 285.0),
                // 見つからない・付け先なしはスライドの右上に左へ並ぶ。
                (2, 992.0, 8.0),
                (3, 974.0, 8.0),
            ]
        );
        assert!(markers(None, AREA, (1000, 500)).is_empty());
    }

    #[test]
    fn comments_panel_markers_never_overlap() {
        // 左端の図形に3つ（下の段へ折り返す）と、角がほぼ同じ別の図形に1つ。
        let mut s = Slide {
            shapes: vec![shape(2, 0, 100, 20), shape(3, 5, 102, 20)],
            ..Default::default()
        };
        s.comments = [2, 2, 2, 3]
            .map(|id| Comment {
                anchor_shape: Some(id),
                ..Default::default()
            })
            .to_vec();
        let m = places(&s);
        assert_eq!(m[..3], [(0, 20.0, 85.0), (1, 2.0, 85.0), (2, 20.0, 103.0)]);
        for (i, a) in m.iter().enumerate() {
            for b in &m[i + 1..] {
                assert!((a.1 - b.1).abs() >= MARKER_PX || (a.2 - b.2).abs() >= MARKER_PX);
            }
        }
        s.comments = vec![Comment::default(); MAX_MARKERS + 1];
        assert_eq!(places(&s).len(), MAX_MARKERS);
    }

    #[test]
    fn comments_panel_marker_click_focus() {
        let mut f = Focus::default();
        assert!(!f.is(0, 0));
        f.reveal(2, 1);
        assert!(f.is(2, 1) && !f.is(2, 0) && !f.is(1, 1));
    }

    #[test]
    fn comments_panel_format_created() {
        assert_eq!(
            format_created("2026-11-22T14:30:05.123Z"),
            "2026-11-22 14:30"
        );
        assert_eq!(format_created("2026-11-22T14:30"), "2026-11-22 14:30");
        assert_eq!(format_created("2026-11-22 09:05:00"), "2026-11-22 09:05");
        // 読めない形はそのまま。
        assert_eq!(format_created(""), "");
        assert_eq!(format_created("2026-11-22"), "2026-11-22");
        assert_eq!(format_created("2026/11/22T14:30"), "2026/11/22T14:30");
        assert_eq!(format_created("2026-11-22T1a:30"), "2026-11-22T1a:30");
        assert_eq!(
            format_created("２０２６-11-22T14:30"),
            "２０２６-11-22T14:30"
        );
    }

    #[test]
    fn comments_panel_empty() {
        assert!(rows(None).is_empty());
        assert!(rows(Some(&Slide::default())).is_empty());
        assert_eq!(EMPTY, "このスライドにコメントはありません");
    }

    #[test]
    fn comments_panel_rows_with_replies_resolved_legacy() {
        let slide = Slide {
            comments: vec![
                Comment {
                    author: who("佐藤"),
                    created: "2026-11-22T14:30:00.000".into(),
                    body: body(&["一行目", "二行目"]),
                    resolved: true,
                    replies: vec![CommentReply {
                        author: who(""),
                        created: "昨日".into(),
                        body: body(&["了解"]),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                Comment {
                    author: who("Old"),
                    body: body(&["古い"]),
                    legacy: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let r = rows(Some(&slide));
        assert_eq!(
            r,
            vec![
                Row {
                    index: 0,
                    depth: 0,
                    author: "佐藤".into(),
                    created: "2026-11-22 14:30".into(),
                    body: "一行目\n二行目".into(),
                    resolved: true,
                    legacy: false,
                },
                Row {
                    index: 0,
                    depth: 1,
                    author: NO_AUTHOR.into(),
                    created: "昨日".into(),
                    body: "了解".into(),
                    resolved: true,
                    legacy: false,
                },
                Row {
                    index: 1,
                    depth: 0,
                    author: "Old".into(),
                    created: String::new(),
                    body: "古い".into(),
                    resolved: false,
                    legacy: true,
                },
            ]
        );
    }

    #[test]
    fn comments_panel_shown_in_reader() {
        let mut pres = Presentation::default();
        pres.slides.push(Slide::default());
        assert!(!shown_in_reader(&pres, Mode::Read));
        pres.slides.push(Slide {
            comments: vec![Comment::default()],
            ..Default::default()
        });
        assert!(shown_in_reader(&pres, Mode::Read));
        assert!(
            !shown_in_reader(&pres, Mode::Edit),
            "編集モードは右パネルの決まりのまま"
        );
    }

    #[test]
    fn comments_panel_add_delete_undo_and_locks() {
        use ppew_core::edit::History;
        use std::time::Duration;
        let mut pres = Presentation::default();
        pres.slides.push(Slide::default());
        let t = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        assert_eq!(iso_now(t), "2027-01-15T08:00:00.000");
        assert_eq!(insert_op(&pres, 0, "  ", "a", t), Err(EMPTY_BODY));
        assert_eq!(insert_op(&pres, 3, "x", "a", t), Err(NO_SLIDE));
        let mut h = History::default();
        let op = insert_op(&pres, 0, "一\n二", "るりあ", t).unwrap();
        h.apply(&mut pres, op).unwrap();
        let r = rows(pres.slides.first());
        assert_eq!(
            (r[0].author.as_str(), r[0].body.as_str()),
            ("るりあ", "一\n二")
        );
        assert_eq!(r[0].created, "2027-01-15 08:00");
        h.undo(&mut pres).unwrap();
        assert!(pres.slides[0].comments.is_empty());
        h.redo(&mut pres).unwrap();
        let del = delete_op(&pres, 0, 0).unwrap();
        h.apply(&mut pres, del).unwrap();
        assert!(pres.slides[0].comments.is_empty());
        h.undo(&mut pres).unwrap();
        assert_eq!(pres.slides[0].comments.len(), 1);
        assert_eq!(delete_op(&pres, 0, 5), Err(NO_COMMENT.to_string()));
        pres.slides[0].comments[0].legacy = true;
        let e = delete_op(&pres, 0, 0).unwrap_err();
        assert_eq!(e, "古い形式のコメントは編集できません");
    }

    #[test]
    fn comments_panel_reply_resolve_undo_and_locks() {
        use ppew_core::edit::History;
        let mut pres = Presentation::default();
        pres.slides.push(Slide {
            comments: vec![Comment::default()],
            ..Default::default()
        });
        let t = UNIX_EPOCH;
        assert_eq!(
            reply_op(&pres, 0, 0, " ", "a", t),
            Err(EMPTY_BODY.to_string())
        );
        assert_eq!(reply_op(&pres, 0, 9, "x", "a", t), Err(NO_COMMENT.into()));
        let mut h = History::default();
        let op = reply_op(&pres, 0, 0, "返信\n二", "るりあ", t).unwrap();
        h.apply(&mut pres, op).unwrap();
        let r = rows(pres.slides.first());
        assert_eq!((r[1].depth, r[1].author.as_str()), (1, "るりあ"));
        assert_eq!(r[1].body, "返信\n二");
        let op = toggle_resolved_op(&pres, 0, 0).unwrap();
        h.apply(&mut pres, op).unwrap();
        assert!(pres.slides[0].comments[0].resolved);
        // 解決済みからは取り消しになる。
        let op = toggle_resolved_op(&pres, 0, 0).unwrap();
        assert!(matches!(
            op,
            Op::SetCommentResolved {
                resolved: false,
                ..
            }
        ));
        h.undo(&mut pres).unwrap();
        assert!(!pres.slides[0].comments[0].resolved);
        h.undo(&mut pres).unwrap();
        assert!(pres.slides[0].comments[0].replies.is_empty());
        pres.slides[0].comments[0].legacy = true;
        assert_eq!(reply_op(&pres, 0, 0, "x", "a", t), Err(LOCKED.into()));
        assert_eq!(toggle_resolved_op(&pres, 0, 0), Err(LOCKED.into()));
    }

    #[test]
    fn comments_panel_entry_hidden_in_reader() {
        assert!(entry_shown(Mode::Edit));
        assert!(!entry_shown(Mode::Read));
    }
}
