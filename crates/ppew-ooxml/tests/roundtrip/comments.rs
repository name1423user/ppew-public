//! M8-T02a: 新しい形式のコメントを読む（AC-041・045、D-024・D-025）。
//! `cargo test -p ppew-ooxml --test roundtrip comments_`

use ppew_core::model::{
    Comment, CommentAuthor, CommentReply, Emu, LoadWarning, LoadWarningKind, Paragraph,
    Presentation, Run, TextBody,
};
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

/// 比べる中身（`source`・新しい作者の `id`・本文の既定の書式は読み直すと変わる）。
type Seen = (
    String,
    String,
    String,
    bool,
    Option<u32>,
    Vec<(String, String, String)>,
);

fn seen(list: &[Comment]) -> Vec<Seen> {
    list.iter()
        .filter(|c| !c.legacy)
        .map(|c| {
            (
                c.author.name.clone(),
                c.created.clone(),
                text(&c.body),
                c.resolved,
                c.anchor_shape,
                c.replies
                    .iter()
                    .map(|r| (r.author.name.clone(), r.created.clone(), text(&r.body)))
                    .collect(),
            )
        })
        .collect()
}

fn body(t: &str) -> TextBody {
    TextBody {
        paragraphs: vec![Paragraph {
            runs: vec![Run {
                text: t.into(),
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn who(name: &str) -> CommentAuthor {
    CommentAuthor {
        name: name.into(),
        id: String::new(),
    }
}

pub(super) fn add(slide: usize, index: usize, author: &str) -> Op {
    Op::InsertComment {
        slide,
        index,
        comment: Box::new(Comment {
            author: who(author),
            created: "2026-12-09T01:02:03.000".into(),
            body: body("新しい <コメント> & \"引用\""),
            ..Comment::default()
        }),
    }
}

fn reply(slide: usize, comment: usize, index: usize, author: &str) -> Op {
    Op::InsertCommentReply {
        slide,
        comment,
        index,
        reply: Box::new(CommentReply {
            author: who(author),
            created: "2026-12-09T04:05:06.000".into(),
            body: body("返事"),
            ..CommentReply::default()
        }),
    }
}

fn apply(base: &Presentation, ops: impl IntoIterator<Item = Op>) -> Presentation {
    let mut pres = base.clone();
    let mut h = History::new();
    for op in ops {
        h.apply(&mut pres, op).unwrap();
    }
    pres
}

/// 保存して読み直し、コメントが一致することを確かめて (読み直したパッケージ, 変わった部品) を返す。
fn check(pkg: &Package, base: &Presentation, pres: &Presentation) -> (Package, Vec<String>) {
    let bytes = save_presentation_to_vec(pkg, base, pres).unwrap();
    assert_eq!(
        bytes,
        save_presentation_to_vec(pkg, base, pres).unwrap(),
        "同じ状態の保存は同じ"
    );
    let after = open_package_bytes(bytes, &Limits::default()).unwrap();
    let reloaded = load_presentation(&after).unwrap();
    assert_eq!(reloaded.warnings, base.warnings);
    assert_eq!(reloaded.slides.len(), pres.slides.len());
    for (a, b) in reloaded.slides.iter().zip(&pres.slides) {
        assert_eq!(seen(&a.comments), seen(&b.comments));
    }
    let changed = changed_parts(pkg, &after).into_iter().collect();
    (after, changed)
}

fn part_text(pkg: &Package, part: &str) -> String {
    String::from_utf8(pkg.read_part(part).unwrap()).unwrap()
}

/// `i` 番目の `p188:cm` の要素の文字列。
fn cm(s: &str, i: usize) -> String {
    let start = s.match_indices("<p188:cm id=").nth(i).unwrap().0;
    let end = s[start..].find("</p188:cm>").unwrap();
    s[start..start + end].to_owned()
}

/// SL-M8-9: 追加・削除・返信・解決・解除は、そのコメントの部品（と作者を足せば作者の部品）だけを書き直す。
#[test]
fn comments_roundtrip_edit_existing() {
    let (pkg, base) = open("comments.pptx");
    let part1 = format!("/{PART1}");
    let before = part_text(&pkg, &part1);

    // 追加（既存の作者）: コメントの部品だけ
    let pres = apply(&base, [add(0, 2, "Bob")]);
    let (after, changed) = check(&pkg, &base, &pres);
    assert_eq!(changed, vec![part1.clone()]);
    let s = part_text(&after, &part1);
    for i in 0..2 {
        assert_eq!(cm(&s, i), cm(&before, i), "触っていないコメントはそのまま");
    }
    let new = cm(&s, 2);
    assert!(new.contains("<pc:sldMkLst"), "{new}");
    assert!(new.contains(r#"sldId="256""#), "{new}");
    assert!(
        !new.contains("p188:pos") && !new.contains("status"),
        "{new}"
    );

    // 返信（新しい作者）・解決の解除: 付け先と理解しない拡張は残る
    let unresolve = Op::SetCommentResolved {
        slide: 0,
        index: 0,
        resolved: false,
    };
    let pres = apply(&base, [reply(0, 0, 1, "新 太郎"), unresolve]);
    let (after, changed) = check(&pkg, &base, &pres);
    assert_eq!(changed, vec!["/ppt/authors.xml".to_owned(), part1.clone()]);
    let s = part_text(&after, &part1);
    let first = cm(&s, 0);
    assert!(
        !first.contains("status") && !first.contains("complete"),
        "{first}"
    );
    assert!(
        first.contains("deMkLst") && first.contains("forma:keep"),
        "{first}"
    );
    assert_eq!(cm(&s, 1), cm(&before, 1));
    let authors = part_text(&after, "/ppt/authors.xml");
    assert!(
        authors.contains(r#"name="新 太郎" initials="新太" userId="新 太郎" providerId="None""#)
    );

    // 解決と、返信の列の作成
    let resolve = Op::SetCommentResolved {
        slide: 0,
        index: 1,
        resolved: true,
    };
    let pres = apply(&base, [resolve, reply(0, 1, 0, "Bob")]);
    let (after, changed) = check(&pkg, &base, &pres);
    assert_eq!(changed, vec![part1.clone()]);
    let s = part_text(&after, &part1);
    let second = cm(&s, 1);
    assert!(
        second.contains(r#"status="resolved" complete="100000""#),
        "{second}"
    );
    let order = ["sldMkLst", "<p188:replyLst", "<p188:txBody"].map(|n| second.find(n).unwrap());
    assert!(order[0] < order[1] && order[1] < order[2], "{second}");
    assert_eq!(cm(&s, 0), cm(&before, 0));

    // 返信を全部消すと列も消える
    let del_reply = Op::DeleteCommentReply {
        slide: 0,
        comment: 0,
        index: 0,
    };
    let (after, _) = check(&pkg, &base, &apply(&base, [del_reply]));
    assert!(!part_text(&after, &part1).contains("replyLst"));

    // コメントの削除（全部消すと空の列が残る）
    let del = Op::DeleteComment { slide: 0, index: 0 };
    let (after, changed) = check(&pkg, &base, &apply(&base, [del.clone()]));
    assert_eq!(changed, vec![part1.clone()]);
    assert_eq!(cm(&part_text(&after, &part1), 0), cm(&before, 1));
    check(&pkg, &base, &apply(&base, [del.clone(), del]));

    // closed は触らなければ残る
    let (after, _) = check(&pkg, &base, &apply(&base, [add(1, 1, "Bob")]));
    assert!(part_text(&after, &format!("/{PART2}")).contains(r#"status="closed""#));

    // 元に戻せば全部品が同じ
    let mut pres = base.clone();
    let mut h = History::new();
    h.apply(&mut pres, Op::DeleteComment { slide: 0, index: 0 })
        .unwrap();
    h.undo(&mut pres).unwrap();
    assert!(check(&pkg, &base, &pres).1.is_empty());
}

/// 開いた時に読めなかったコメントは書き直さない。
#[test]
fn comments_roundtrip_unread_is_refused() {
    use ppew_ooxml::SaveError;
    let (pkg, base) = patched(PART1, |s| s.replace("p188:cmLst", "p188:other"));
    let pres = apply(&base, [add(0, 0, "Bob")]);
    match save_presentation_to_vec(&pkg, &base, &pres) {
        Err(e @ SaveError::Unsupported(_)) => assert!(e.to_string().contains("コメント")),
        other => panic!("{other:?}"),
    }
    // 他のスライドのコメントは変えられる
    check(&pkg, &base, &apply(&base, [add(1, 1, "Bob")]));
}

/// 従来の形式の部品は触らない（D-024）。
#[test]
fn comments_roundtrip_keeps_legacy_parts() {
    let (pkg, base) = open("comments_mixed.pptx");
    let n = base.slides[0].comments.len();
    let (_, changed) = check(&pkg, &base, &apply(&base, [add(0, n, "Bob")]));
    assert!(changed.iter().any(|p| p.contains("modernComment")));
    assert!(
        changed
            .iter()
            .all(|p| p.contains("modernComment") || p == "/ppt/authors.xml"),
        "{changed:?}"
    );
}

#[test]
fn comments_roundtrip_other_edits_keep_comments() {
    let (pkg, base) = open("comments.pptx");
    let i = own(&base, 0, 0);
    let op = Op::InsertText {
        target: target(0, i),
        paragraph: 0,
        offset: 0,
        text: "直した".into(),
    };
    let (_, changed) = check(&pkg, &base, &apply(&base, [op]));
    assert_eq!(changed, vec!["/ppt/slides/slide1.xml".to_owned()]);
}

const MODERN_REL: &str = "http://schemas.microsoft.com/office/2018/10/relationships/comments";

/// スライド `n` の関係が指すコメントの部品の名前（無ければ `None`）。
fn comment_part_of(pkg: &Package, n: usize) -> Option<String> {
    let rels = part_text(pkg, &format!("/ppt/slides/_rels/slide{n}.xml.rels"));
    let rel = rels
        .split("<Relationship ")
        .find(|r| r.contains(MODERN_REL))?;
    let target = rel.split("Target=\"").nth(1)?.split('"').next()?;
    Some(target.replace("..", "/ppt"))
}

fn slide_cid(slide: &str) -> u32 {
    let after = slide.split_once("<p14:creationId ").unwrap().1;
    let val = after.split_once("val=\"").unwrap().1;
    val.split('"').next().unwrap().parse().unwrap()
}

/// 新しく作ったコメントの部品の形（部品名・参照・内容の種類）。
fn assert_new_part(pkg: &Package, n: usize) -> String {
    let part = comment_part_of(pkg, n).unwrap();
    let slide = part_text(pkg, &format!("/ppt/slides/slide{n}.xml"));
    assert!(
        slide.contains(r#"<p:ext uri="{6950BFC3-D8DA-4A85-94F7-54DA5524770B}"><p188:commentRel"#)
    );
    let cid = slide_cid(&slide);
    assert!(part.starts_with("/ppt/comments/modernComment_"), "{part}");
    assert!(part.ends_with(&format!("_{cid:08X}.xml")), "{part} {cid}");
    let types = part_text(pkg, "/[Content_Types].xml");
    assert!(types.contains(&format!(
        r#"PartName="{part}" ContentType="application/vnd.ms-powerpoint.comments+xml""#
    )));
    assert!(part_text(pkg, &part).contains(&format!(r#"cId="{cid}""#)));
    part
}

/// SL-M8-10: コメントの無いスライドに足す。creationId が無ければ作る。
#[test]
fn comments_roundtrip_new_part() {
    // 作者の部品はある。コメントの無い3枚目
    let (pkg, base) = open("comments.pptx");
    assert!(comment_part_of(&pkg, 3).is_none());
    let pres = apply(&base, [add(2, 0, "Bob"), reply(2, 0, 0, "山田 花子")]);
    let (after, changed) = check(&pkg, &base, &pres);
    let part = assert_new_part(&after, 3);
    assert!(part.contains("_102_"), "{part}");
    for p in &changed {
        assert!(
            *p == part
                || p == "/[Content_Types].xml"
                || p.ends_with("slide3.xml")
                || p.ends_with("slide3.xml.rels"),
            "{changed:?}"
        );
    }

    // 作者の部品も無い資料。同じ作者は1人だけ足す
    let (pkg, base) = open("basic.pptx");
    let pres = apply(
        &base,
        [
            add(0, 0, "新 太郎"),
            add(1, 0, "新 太郎"),
            reply(1, 0, 0, "Bob"),
        ],
    );
    let (after, _) = check(&pkg, &base, &pres);
    assert_ne!(assert_new_part(&after, 1), assert_new_part(&after, 2));
    let authors = part_text(&after, "/ppt/authors.xml");
    assert_eq!(authors.matches("<p188:author ").count(), 2, "{authors}");
    assert!(part_text(&after, "/ppt/_rels/presentation.xml.rels").contains("authors.xml"));
    assert!(part_text(&after, "/[Content_Types].xml").contains(
        r#"PartName="/ppt/authors.xml" ContentType="application/vnd.ms-powerpoint.authors+xml""#
    ));
}

/// 従来の形式だけのスライドにも足せる。従来の部品はそのまま。
#[test]
fn comments_roundtrip_new_part_beside_legacy() {
    let (pkg, base) = open("comments_legacy.pptx");
    let n = base.slides[0].comments.len();
    let (after, changed) = check(&pkg, &base, &apply(&base, [add(0, n, "Bob")]));
    assert_new_part(&after, 1);
    assert!(
        !changed
            .iter()
            .any(|p| p.ends_with("comment1.xml") || p.contains("commentAuthors")),
        "{changed:?}"
    );
}

/// 付け先の図形（`a16:creationId` を持つ `p:sp`）は `ac:deMkLst`。
#[test]
fn comments_roundtrip_new_comment_on_shape() {
    let (pkg, base) = open("comments.pptx");
    let id = base.slides[0].comments[0].anchor_shape;
    let mut op = add(0, 2, "Bob");
    if let Op::InsertComment { comment, .. } = &mut op {
        comment.anchor_shape = id;
    }
    let (after, _) = check(&pkg, &base, &apply(&base, [op]));
    let new = cm(&part_text(&after, &format!("/{PART1}")), 2);
    assert!(new.contains("<ac:deMkLst"), "{new}");
    assert!(new.contains(r#"creationId="{A0000000-0000-4000-8000-000000000001}""#));
}

/// 複製したスライドは写し元のコメントの部品を指さない。複製にコメントを足せば自分の部品を持つ。
#[test]
fn comments_roundtrip_duplicated_slide() {
    let (pkg, base) = open("comments.pptx");
    let mut copy = base.slides[0].clone();
    copy.source = Default::default();
    copy.comments.clear();
    let mut pres = base.clone();
    pres.slides.push(copy);
    let (after, _) = check(&pkg, &base, &pres);
    assert!(comment_part_of(&after, 4).is_none());
    assert!(!part_text(&after, "/ppt/slides/slide4.xml").contains("commentRel"));

    let mut h = History::new();
    h.apply(&mut pres, add(3, 0, "Bob")).unwrap();
    let (after, changed) = check(&pkg, &base, &pres);
    let part = assert_new_part(&after, 4);
    assert_ne!(Some(&part), comment_part_of(&after, 1).as_ref());
    assert!(!changed.contains(&format!("/{PART1}")));
    let cid = |n: usize| slide_cid(&part_text(&after, &format!("/ppt/slides/slide{n}.xml")));
    assert_ne!(cid(1), cid(4), "複製は新しい creationId");
}

/// 作者の部品が壊れた資料は、作者の要るコメントを足して保存しない（元の部品を上書きしない）。
#[test]
fn comments_roundtrip_broken_authors_is_refused() {
    let (pkg, base) = patched("ppt/authors.xml", |s| s[..s.len() / 2].to_owned());
    let pres = apply(&base, [add(0, 2, "Bob")]);
    assert!(matches!(
        save_presentation_to_vec(&pkg, &base, &pres),
        Err(ppew_ooxml::SaveError::Unsupported(m)) if m.contains("コメント")
    ));
}

/// PowerPoint が保存した見本（AC-041）。資料の文字列を出さないよう、真偽だけで確かめる。
#[test]
fn comments_roundtrip_external() {
    for path in common::external_fixtures("comments_roundtrip_external") {
        let pkg = ppew_core::package::open_package(&path, &Limits::default()).unwrap();
        let base = load_presentation(&pkg).unwrap();
        let first = base.slides.iter().enumerate().find_map(|(s, slide)| {
            let c = slide.comments.iter().position(|c| !c.legacy)?;
            Some((s, c))
        });
        let Some((slide, index)) = first else {
            continue;
        };
        let c = &base.slides[slide].comments[index];
        let mut ops = vec![
            Op::SetCommentResolved {
                slide,
                index,
                resolved: !c.resolved,
            },
            reply(slide, index, c.replies.len(), "test"),
        ];
        if let Some(empty) = base.slides.iter().position(|s| s.comments.is_empty()) {
            ops.push(add(empty, 0, "test"));
        }
        let pres = apply(&base, ops);
        let bytes = save_presentation_to_vec(&pkg, &base, &pres).unwrap();
        let after = open_package_bytes(bytes, &Limits::default()).unwrap();
        let reloaded = load_presentation(&after).unwrap();
        assert!(reloaded.warnings == base.warnings, "warnings");
        for (i, (a, b)) in reloaded.slides.iter().zip(&pres.slides).enumerate() {
            assert!(seen(&a.comments) == seen(&b.comments), "slide {i}");
        }
        for part in changed_parts(&pkg, &after) {
            assert!(
                part.contains("modernComment")
                    || part == "/ppt/authors.xml"
                    || part == "/[Content_Types].xml"
                    || part.starts_with("/ppt/slides/"),
                "{part}"
            );
        }
        println!("comments_roundtrip_external: ok");
    }
}

// ---- SL-M8-12: mutants run 48203878449 の missed を殺すテスト ----

fn id_of(cm: &str) -> String {
    cm.split('"').nth(1).unwrap().to_owned()
}

fn assert_odd(r: Result<Vec<u8>, ppew_ooxml::SaveError>) {
    match r {
        Err(ppew_ooxml::SaveError::Unsupported(m)) => assert!(m.contains("この形"), "{m}"),
        other => panic!("{other:?}"),
    }
}

const NS_A_DECL: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;
const NS_P188_DECL: &str =
    r#"xmlns:p188="http://schemas.microsoft.com/office/powerpoint/2018/8/main""#;

/// 同じ内容の2つのコメントも違う識別子になり、本文が違えば識別子も違う。既存の識別子とは重ならない。
#[test]
fn comments_roundtrip_ids_are_distinct() {
    let (pkg, base) = open("comments.pptx");
    let part1 = format!("/{PART1}");
    let save = |pres: &Presentation, pkg: &Package, base: &Presentation| {
        let after = open_package_bytes(
            save_presentation_to_vec(pkg, base, pres).unwrap(),
            &Limits::default(),
        )
        .unwrap();
        part_text(&after, &part1)
    };
    // 同一内容を2つ（同じ種から作る識別子が重なる）
    let s = save(
        &apply(&base, [add(0, 2, "Bob"), add(0, 3, "Bob")]),
        &pkg,
        &base,
    );
    let (a, b) = (id_of(&cm(&s, 2)), id_of(&cm(&s, 3)));
    assert_ne!(a, b);

    // 本文だけが違えば識別子が違う
    let one = save(&apply(&base, [add(0, 2, "Bob")]), &pkg, &base);
    let mut other = add(0, 2, "Bob");
    if let Op::InsertComment { comment, .. } = &mut other {
        comment.body = body("別の本文");
    }
    let two = save(&apply(&base, [other]), &pkg, &base);
    assert_ne!(id_of(&cm(&one, 2)), id_of(&cm(&two, 2)));

    // 既存のコメントがその識別子を持っていても避ける
    let x = id_of(&cm(&one, 2));
    let (pkg2, base2) = patched(PART1, |s| {
        s.replacen("{C0000000-0000-4000-8000-000000000001}", &x, 1)
    });
    let s = save(&apply(&base2, [add(0, 2, "Bob")]), &pkg2, &base2);
    assert_eq!(id_of(&cm(&s, 0)), x);
    assert_ne!(id_of(&cm(&s, 2)), x);
}

/// 本文の改行は `a:br` になる。
#[test]
fn comments_roundtrip_newline_is_br() {
    let (pkg, base) = open("comments.pptx");
    let mut op = add(0, 2, "Bob");
    if let Op::InsertComment { comment, .. } = &mut op {
        comment.body = body("上\n下");
    }
    let bytes = save_presentation_to_vec(&pkg, &base, &apply(&base, [op])).unwrap();
    let after = open_package_bytes(bytes, &Limits::default()).unwrap();
    let new = cm(&part_text(&after, &format!("/{PART1}")), 2);
    let (up, br, down) = (new.find("上"), new.find("<a:br/>"), new.find("下"));
    assert!(up < br && br < down && up.is_some(), "{new}");
}

/// 作者の識別子が部品にあれば名前が違ってもそれを使う（作者は増えない）。
#[test]
fn comments_roundtrip_author_by_id() {
    let (pkg, base) = open("comments.pptx");
    let mut op = add(0, 2, "別の名前");
    if let Op::InsertComment { comment, .. } = &mut op {
        comment.author.id = BOB.into();
    }
    let bytes = save_presentation_to_vec(&pkg, &base, &apply(&base, [op])).unwrap();
    let after = open_package_bytes(bytes, &Limits::default()).unwrap();
    let changed: Vec<String> = changed_parts(&pkg, &after).into_iter().collect();
    assert_eq!(changed, vec![format!("/{PART1}")]);
    let new = cm(&part_text(&after, &format!("/{PART1}")), 2);
    assert!(new.contains(&format!(r#"authorId="{BOB}""#)), "{new}");
}

/// 新しいコメントの部品の名前が既にあるときは別の名前にする。
#[test]
fn comments_roundtrip_new_part_name_taken() {
    let (pkg, base) = patched("ppt/slides/_rels/slide1.xml.rels", |s| {
        s.replace(
            "2018/10/relationships/comments",
            "2018/10/relationships/other",
        )
    });
    assert!(base.slides[0].comments.is_empty());
    let (after, _) = check(&pkg, &base, &apply(&base, [add(0, 0, "Bob")]));
    let part = comment_part_of(&after, 1).unwrap();
    assert_ne!(part, format!("/{PART1}"));
    assert_eq!(
        part_text(&after, &format!("/{PART1}")),
        part_text(&pkg, &format!("/{PART1}"))
    );
}

/// 創作 ID の無いスライドに作る値は、部品名から決まる奇数。
#[test]
fn comments_roundtrip_made_creation_id() {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let (pkg, base) = open("basic.pptx");
    let pres = apply(&base, [add(0, 0, "A"), add(1, 0, "A")]);
    let (after, _) = check(&pkg, &base, &pres);
    for n in 1..=2 {
        let mut h = DefaultHasher::new();
        format!("/ppt/slides/slide{n}.xml").hash(&mut h);
        let want = (h.finish() as u32) | 1;
        let cid = slide_cid(&part_text(&after, &format!("/ppt/slides/slide{n}.xml")));
        assert_eq!(cid, want);
    }
}

/// 読めなかったコメントの断りは、他の種類の警告や他のスライドの警告では出ない。
#[test]
fn comments_roundtrip_unread_message() {
    let (pkg, base) = patched(PART1, |s| s.replace("p188:cmLst", "p188:other"));
    let pres = apply(&base, [add(0, 0, "Bob")]);
    match save_presentation_to_vec(&pkg, &base, &pres) {
        Err(ppew_ooxml::SaveError::Unsupported(m)) => assert!(m.contains("開いた時に読めなかった")),
        other => panic!("{other:?}"),
    }
    let (pkg, mut base) = open("comments.pptx");
    for (kind, slide) in [
        (LoadWarningKind::BrokenNotes, 0),
        (LoadWarningKind::BrokenComments, 1),
    ] {
        base.warnings.push(LoadWarning {
            kind,
            slide: Some(slide),
        });
    }
    let pres = apply(&base, [add(0, 2, "Bob")]);
    save_presentation_to_vec(&pkg, &base, &pres).unwrap();
}

/// 理解しない形の部品（根・名前空間が違う）は書き直さない。
#[test]
fn comments_roundtrip_odd_roots_are_refused() {
    // コメントの部品の `a:` の宣言が違う
    let (pkg, base) = patched(PART1, |s| {
        s.replacen(NS_A_DECL, r#"xmlns:a="urn:other""#, 1)
    });
    assert_odd(save_presentation_to_vec(
        &pkg,
        &base,
        &apply(&base, [add(0, 2, "Bob")]),
    ));
    // 変えるコメントが無ければ書き直さないので通る（並べ替えだけの違い）
    let mut swapped = base.clone();
    swapped.slides[0].comments.swap(0, 1);
    let bytes = save_presentation_to_vec(&pkg, &base, &swapped).unwrap();
    let after = open_package_bytes(bytes, &Limits::default()).unwrap();
    assert!(!changed_parts(&pkg, &after).contains(&format!("/{PART1}")));

    // 作者の部品: `a:` の宣言・根の名前・p188 の宣言のどれか1つだけ違っても断る
    for f in [
        (NS_A_DECL, r#"xmlns:a="urn:other""#),
        ("authorLst", "authorLstX"),
        (NS_P188_DECL, r#"xmlns:p188="urn:other""#),
    ] {
        let (pkg, base) = patched("ppt/authors.xml", |s| s.replace(f.0, f.1));
        assert_odd(save_presentation_to_vec(
            &pkg,
            &base,
            &apply(&base, [add(0, 2, "Bob")]),
        ));
    }
}

/// 解決と返信の列以外を変えたコメントは保存できない（黙って捨てない）。
#[test]
fn comments_roundtrip_changed_body_is_refused() {
    let (pkg, base) = open("comments.pptx");
    let mut pres = base.clone();
    pres.slides[0].comments[0].body = body("書き換え");
    assert_odd(save_presentation_to_vec(&pkg, &base, &pres));
}
