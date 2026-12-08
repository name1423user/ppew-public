//! M8-T02a: 新しい形式のコメントを読む（AC-041・045、D-024・D-025）。
//! `cargo test -p ppew-ooxml --test roundtrip comments_`

use ppew_core::model::{Comment, Emu, LoadWarning, LoadWarningKind, Presentation, TextBody};
use ppew_core::package::{Limits, Package, open_package_bytes};
use ppew_ooxml::{load_presentation, save_presentation_to_vec};

use ppew_core::edit::{History, Op};

use super::{changed_parts, open, own, patch_zip, save_reload, target};
use crate::common;

fn text(b: &TextBody) -> String {
    b.paragraphs
        .iter()
        .flat_map(|p| p.runs.iter().map(|r| r.text.as_str()))
        .collect()
}

fn patched(part: &str, f: impl Fn(&str) -> String) -> (Package, Presentation) {
    let src = std::fs::read(common::fixture("comments.pptx")).unwrap();
    let pkg = open_package_bytes(patch_zip(&src, part, f), &Limits::default()).unwrap();
    let pres = load_presentation(&pkg).unwrap();
    (pkg, pres)
}

/// 警告を消しただけの資料を保存しても全部品がバイト単位で同じ（警告は変更と見なさない。D-022）。
fn assert_unchanged_save(pkg: &Package, base: &Presentation) {
    let mut untouched = base.clone();
    untouched.warnings.clear();
    let after = open_package_bytes(
        save_presentation_to_vec(pkg, base, &untouched).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    assert!(changed_parts(pkg, &after).is_empty());
}

const PART1: &str = "ppt/comments/modernComment_100_1A2B3D00.xml";
const PART2: &str = "ppt/comments/modernComment_101_1A2B3D01.xml";
const YAMADA: &str = "{00000000-0000-4000-8000-0000000000A1}";
const BOB: &str = "{00000000-0000-4000-8000-0000000000B2}";

#[test]
fn comments_read_modern() {
    let (pkg, pres) = open("comments.pptx");
    assert!(pres.warnings.is_empty());
    let s0 = &pres.slides[0].comments;
    assert_eq!(s0.len(), 2);
    let c: &Comment = &s0[0];
    assert_eq!(
        (c.author.name.as_str(), c.author.id.as_str()),
        ("山田 花子", YAMADA)
    );
    assert_eq!(c.created, "2026-11-20T10:00:00.000");
    assert_eq!(text(&c.body), "ここを直す");
    assert_eq!(c.position, None);
    // タイトルに付けたコメントは、その図形の番号を持つ（D-118）
    let title = pres.slides[0].shapes.iter().find(|s| !s.inherited).unwrap();
    assert_eq!(c.anchor_shape, Some(title.id));
    assert!(c.resolved);
    assert!(!c.legacy);
    assert_eq!(c.source.part, format!("/{PART1}"));
    assert_eq!(c.source.path, vec![0]);
    // 返信（replyLst は cm の1番目の子、reply はその0番目）
    assert_eq!(c.replies.len(), 1);
    let r = &c.replies[0];
    assert_eq!((r.author.name.as_str(), r.author.id.as_str()), ("Bob", BOB));
    assert_eq!(r.created, "2026-11-20T11:00:00.000");
    assert_eq!(text(&r.body), "了解です");
    assert_eq!(r.source.part, format!("/{PART1}"));
    assert_eq!(r.source.path, vec![0, 1, 0]);

    let c = &s0[1];
    assert_eq!(c.author.name, "Bob");
    assert_eq!(text(&c.body), "二つ目");
    assert!(!c.resolved, "status が無ければ未解決");
    assert_eq!(c.position, None);
    assert_eq!(c.anchor_shape, None, "スライドに付けた");
    assert!(c.replies.is_empty());
    assert_eq!(c.source.path, vec![1]);

    // closed も解決済み（D-024 (2)）
    let s1 = &pres.slides[1].comments;
    assert_eq!(s1.len(), 1);
    assert!(s1[0].resolved);
    assert_eq!(text(&s1[0].body), "閉じた");
    assert_eq!(s1[0].position, Some((Emu(1_000_000), Emu(500_000))));
    assert_eq!(s1[0].source.part, format!("/{PART2}"));
    assert!(pres.slides[2].comments.is_empty());

    assert_unchanged_save(&pkg, &pres);
}

/// 図形の番号は u32 の範囲だけ読み、壊れた値・欠けは `None`（コメントは読む。D-118）。
#[test]
fn comments_anchor_shape_bounds() {
    let (_, pres) = open("comments.pptx");
    let id = pres.slides[0].comments[0].anchor_shape.unwrap();
    for (attr, want) in [
        (r#"id="4294967295""#, Some(u32::MAX)),
        (r#"id="4294967296""#, None),
        (r#"id="-1""#, None),
        (r#"id="x""#, None),
        (r#"other="2""#, None),
    ] {
        let (pkg, pres) = patched(PART1, |s| {
            let from = format!(r#"spMk id="{id}""#);
            assert!(s.contains(&from));
            s.replace(&from, &format!("spMk {attr}"))
        });
        assert!(pres.warnings.is_empty(), "{attr}");
        assert_eq!(pres.slides[0].comments[0].anchor_shape, want, "{attr}");
        assert_unchanged_save(&pkg, &pres);
    }
}

/// 壊れたコメントの部品は資料を落とさず、そのスライドのコメントを空にして警告を積む（AC-045、D-022）。
#[test]
fn comments_broken_part_warns() {
    let (pkg, pres) = patched(PART1, |s| s[..s.len() / 2].to_owned());
    assert!(pres.slides[0].comments.is_empty());
    assert_eq!(pres.slides[1].comments.len(), 1);
    assert_eq!(
        pres.warnings,
        vec![LoadWarning {
            kind: LoadWarningKind::BrokenComments,
            slide: Some(0)
        }]
    );
    assert_unchanged_save(&pkg, &pres);

    // 根が cmLst でない部品も壊れた扱い
    let (_, pres) = patched(PART2, |s| s.replace("p188:cmLst", "p188:other"));
    assert!(pres.slides[1].comments.is_empty());
    assert_eq!(pres.warnings[0].slide, Some(1));
}

/// 作者の部品が壊れていれば、作者名を空にしてコメントは読む（警告は資料全体）。
#[test]
fn comments_broken_authors_warns() {
    let (pkg, pres) = patched("ppt/authors.xml", |s| s[..s.len() / 2].to_owned());
    assert_eq!(
        pres.warnings,
        vec![LoadWarning {
            kind: LoadWarningKind::BrokenComments,
            slide: None
        }]
    );
    let c = &pres.slides[0].comments[0];
    assert_eq!((c.author.name.as_str(), c.author.id.as_str()), ("", YAMADA));
    assert_unchanged_save(&pkg, &pres);
}

/// パッケージの外・外部を指すコメントの関係は辿らない（AC-025・AC-027）。
#[test]
fn comments_outside_relation_not_followed() {
    let (pkg, pres) = patched("ppt/slides/_rels/slide1.xml.rels", |s| {
        s.replace(
            "../comments/modernComment_100_1A2B3D00.xml",
            "../../../../etc/passwd",
        )
    });
    assert!(pres.slides[0].comments.is_empty());
    assert_eq!(pres.slides[1].comments.len(), 1);
    assert_unchanged_save(&pkg, &pres);

    let (_, pres) = patched("ppt/slides/_rels/slide1.xml.rels", |s| {
        s.replace(
            r#"Target="../comments/modernComment_100_1A2B3D00.xml""#,
            r#"Target="https://example.invalid/c.xml" TargetMode="External""#,
        )
    });
    assert!(pres.slides[0].comments.is_empty());
}

/// 従来の形式（SL-M8-2）。新旧が並ぶスライドは両方読み、従来は編集不可の印つき。位置は読んだ値のまま。
#[test]
fn comments_read_legacy_and_mixed() {
    let (pkg, pres) = open("comments_mixed.pptx");
    assert!(pres.warnings.is_empty());
    let s0 = &pres.slides[0].comments;
    assert_eq!(s0.len(), 3);
    assert!(!s0[0].legacy);
    assert_eq!(s0[0].author.name, "山田 花子");
    assert_eq!(text(&s0[0].body), "新形式のコメント");
    let l = &s0[1];
    assert!(l.legacy && !l.resolved && l.replies.is_empty());
    assert_eq!(
        (l.author.name.as_str(), l.author.id.as_str()),
        ("山田 花子", "0")
    );
    assert_eq!(l.created, "2026-11-20T10:00:00.000");
    assert_eq!(text(&l.body), "ここを直す");
    assert_eq!(l.position, Some((Emu(10), Emu(10))));
    assert_eq!(l.source.part, "/ppt/comments/comment1.xml");
    assert_eq!(s0[2].author.name, "Bob");
    let s1 = &pres.slides[1].comments;
    assert!(s1.len() == 1 && s1[0].legacy);
    assert_eq!(text(&s1[0].body), "二枚目のコメント");
    assert_unchanged_save(&pkg, &pres);

    let (_, pres) = open("comments_legacy.pptx");
    assert!(pres.warnings.is_empty());
    assert!(
        pres.slides
            .iter()
            .flat_map(|s| &s.comments)
            .all(|c| c.legacy)
    );
}

/// 壊れた従来の部品は警告にして落ちない。
#[test]
fn comments_legacy_broken_warns() {
    let src = std::fs::read(common::fixture("comments_mixed.pptx")).unwrap();
    for (part, slide) in [
        ("ppt/comments/comment2.xml", Some(1)),
        ("ppt/commentAuthors.xml", None),
    ] {
        let zip = patch_zip(&src, part, |s| s[..s.len() / 2].to_owned());
        let pkg = open_package_bytes(zip, &Limits::default()).unwrap();
        let pres = load_presentation(&pkg).unwrap();
        assert_eq!(
            pres.warnings,
            vec![LoadWarning {
                kind: LoadWarningKind::BrokenComments,
                slide
            }]
        );
    }
}

/// SL-M8-3: 従来形式の部品（作者・コメント・関係・Content_Types）は、触らなければバイト単位で残る。
/// ①何も変えず保存 ②コメントの無いスライド（3枚目）の文字だけ変えて保存。
#[test]
fn comments_legacy_parts_survive_save() {
    for name in ["comments_mixed.pptx", "comments_legacy.pptx"] {
        let (pkg, base) = open(name);
        let (after, _) = save_reload(&pkg, &base, &base);
        assert!(changed_parts(&pkg, &after).is_empty(), "{name}: 無変更");

        let mut pres = base.clone();
        let i = own(&pres, 2, 0);
        let op = Op::InsertText {
            target: target(2, i),
            paragraph: 0,
            offset: 0,
            text: "直した".into(),
        };
        History::new().apply(&mut pres, op).unwrap();
        let (after, reloaded) = save_reload(&pkg, &base, &pres);
        let changed = changed_parts(&pkg, &after);
        let only: std::collections::BTreeSet<String> =
            ["/ppt/slides/slide3.xml".to_string()].into();
        assert_eq!(changed, only, "{name}");
        for s in 0..2 {
            assert_eq!(reloaded.slides[s].comments, base.slides[s].comments);
        }
    }
}

/// SL-M8-5b: コメントを書く実装（SL-M8-9・10）が入るまで、コメントの編集を保存すると黙って落とさず
/// `Unsupported`（原因が「コメント」と分かる文言）になる。コメント以外の編集は同じ資料で保存できる。
#[test]
fn comments_unsupported_ops_are_refused_not_dropped() {
    use ppew_core::model::CommentReply;
    use ppew_ooxml::SaveError;
    let (pkg, base) = open("comments.pptx");
    assert!(!base.slides[0].comments.is_empty());
    let ops = [
        Op::InsertComment {
            slide: 0,
            index: 0,
            comment: Box::new(Comment {
                created: "2026-11-22T10:00:00.000".into(),
                ..Comment::default()
            }),
        },
        Op::DeleteComment { slide: 0, index: 0 },
        Op::InsertCommentReply {
            slide: 0,
            comment: 0,
            index: 0,
            reply: Box::new(CommentReply::default()),
        },
        Op::SetCommentResolved {
            slide: 0,
            index: 0,
            resolved: !base.slides[0].comments[0].resolved,
        },
    ];
    for op in ops {
        let mut pres = base.clone();
        History::new().apply(&mut pres, op.clone()).unwrap();
        match save_presentation_to_vec(&pkg, &base, &pres) {
            Err(e @ SaveError::Unsupported(_)) => assert!(e.to_string().contains("コメント")),
            other => panic!("{op:?}: {other:?}"),
        }
    }
}

#[test]
fn comments_unsupported_other_edits_still_save() {
    let (pkg, base) = open("comments.pptx");
    let mut pres = base.clone();
    let i = own(&pres, 0, 0);
    let op = Op::InsertText {
        target: target(0, i),
        paragraph: 0,
        offset: 0,
        text: "直した".into(),
    };
    History::new().apply(&mut pres, op).unwrap();
    let (_, reloaded) = save_reload(&pkg, &base, &pres);
    assert_eq!(reloaded.slides[0].comments, base.slides[0].comments);
}
