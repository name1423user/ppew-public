use std::sync::Arc;

use super::*;
use crate::page_view;
use crate::sign_ui::tests::{job, make_p12, tiny_pdf, tmp_dir};

/// 幅で区別できる3ページ（先頭は `tiny_pdf`、続けて 101・102pt）。
fn three_pages() -> Vec<u8> {
    let mut doc = PageDoc::open(&tiny_pdf(), &Limits::default()).unwrap();
    doc.insert_blank(1, 101.0, 200.0).unwrap();
    doc.insert_blank(2, 102.0, 200.0).unwrap();
    doc.into_bytes().unwrap()
}

fn sizes(bytes: &[u8]) -> Vec<(f32, f32)> {
    page_view::document(Arc::new(bytes.to_vec())).unwrap().sizes
}

fn widths(bytes: &[u8]) -> Vec<f32> {
    sizes(bytes).iter().map(|s| s.0).collect()
}

fn built(data: &[u8], op: Op) -> Vec<u8> {
    build(data, &op).unwrap().bytes
}

#[test]
fn page_list_confirms_only_delete() {
    assert!(confirm_text(&Op::Delete(vec![0])).is_some());
    assert!(
        confirm_text(&Op::Move {
            from: vec![0],
            to: 1
        })
        .is_none()
    );
    assert!(confirm_text(&Op::Extract(vec![0])).is_none());
}

#[test]
fn page_list_order_moves_one_page() {
    assert_eq!(order(4, &[0], 2), [1, 2, 0, 3]);
    assert_eq!(order(4, &[3], 0), [3, 0, 1, 2]);
    assert_eq!(order(4, &[1], 1), [0, 1, 2, 3]);
    assert_eq!(order(2, &[5], 0), [0, 1]);
}

#[test]
fn page_list_moves_every_selected_page() {
    let moved = |op: Option<Op>| match op {
        Some(Op::Move { from, to }) => Some(order(6, &from, to)),
        _ => None,
    };
    assert_eq!(
        moved(step(6, &[1, 2, 3], false)),
        Some(vec![1, 2, 3, 0, 4, 5])
    );
    assert_eq!(
        moved(step(6, &[1, 2, 3], true)),
        Some(vec![0, 4, 1, 2, 3, 5])
    );
    assert_eq!(moved(step(6, &[0, 2], true)), Some(vec![1, 3, 0, 2, 4, 5]));
    assert_eq!(moved(step(6, &[0, 1], false)), None);
    assert_eq!(moved(step(6, &[4, 5], true)), None);
    assert_eq!(
        moved(Some(drop_at(&[0, 1, 2], 4))),
        Some(vec![3, 4, 0, 1, 2, 5])
    );
    assert_eq!(
        moved(Some(drop_at(&[3, 5], 1))),
        Some(vec![0, 3, 5, 1, 2, 4])
    );
    assert_eq!(
        Op::Move {
            from: vec![3, 5],
            to: 1
        }
        .selected_after(),
        [1, 2]
    );
}

#[test]
fn page_list_targets_follow_the_selection() {
    let (mut sel, mut anchor) = (std::collections::BTreeSet::new(), 0);
    assert_eq!(targets(&sel, 2), [2]);
    select(&mut sel, &mut anchor, 3, false, false);
    select(&mut sel, &mut anchor, 1, true, false);
    assert_eq!(targets(&sel, 2), [1, 2, 3]);
    assert_eq!(targets(&sel, 4), [4]);
    select(&mut sel, &mut anchor, 2, false, true);
    select(&mut sel, &mut anchor, 5, false, true);
    assert_eq!(targets(&sel, 5), [1, 3, 5]);
    select(&mut sel, &mut anchor, 0, false, false);
    assert_eq!(targets(&sel, 0), [0]);
    assert_eq!(columns(100.0, 196.0, 28.0, 32.0), 1);
    assert_eq!(
        columns(196.0 * 3.0 + 28.0 * 2.0 + 64.0, 196.0, 28.0, 32.0),
        3
    );
}

#[test]
fn page_list_thumbs_render_only_what_is_asked_and_cache_it() {
    use super::thumbs::{MAX_INFLIGHT, Thumbs, scale};
    let doc = crate::page_view::document(std::sync::Arc::new(crate::page_view::tests::tiny_pdf()))
        .unwrap();
    let mut t = Thumbs::default();
    t.frame(&doc.render);
    let s = scale(doc.sizes[0], 2.0);
    let (image, job) = t.request(0, s);
    let key = job.unwrap();
    assert!(
        image.is_none() && t.request(0, s).1.is_none(),
        "二重に描かない"
    );
    for p in 1..MAX_INFLIGHT {
        assert!(t.request(p, s).1.is_some());
    }
    assert!(t.request(MAX_INFLIGHT, s).1.is_none(), "同時に描く数の上限");
    assert!(t.done(
        &doc.render,
        key,
        (doc.render)(0, s).map(|p| crate::render_cache::image_of(&p))
    ));
    let (image, job) = t.request(0, s);
    assert!(image.is_some() && job.is_none());
}
#[test]
fn page_list_ops_change_the_pages() {
    let data = three_pages();
    let w = widths(&data);
    assert_eq!(&w[1..], [101.0, 102.0]);
    let first = w[0];

    let moved = built(
        &data,
        Op::Move {
            from: vec![0],
            to: 2,
        },
    );
    assert_eq!(widths(&moved), [101.0, 102.0, first]);
    let turned = built(
        &data,
        Op::Rotate {
            pages: vec![1],
            degrees: -90,
        },
    );
    assert_eq!(sizes(&turned)[1], (200.0, 101.0));
    assert_eq!(widths(&built(&data, Op::Delete(vec![0, 2]))), [101.0]);
    let blank = Op::Blank {
        at: 3,
        width: 103.0,
        height: 200.0,
    };
    assert_eq!(widths(&built(&data, blank))[3], 103.0);
    assert_eq!(
        widths(&built(&data, Op::Extract(vec![2, 1]))),
        [102.0, 101.0]
    );

    let dir = tmp_dir("page_list_insert");
    let other = dir.join("other.pdf");
    std::fs::write(&other, &data).unwrap();
    let others = vec![other.clone()];
    let inserted = built(&data, Op::Insert { at: 1, others });
    assert_eq!(
        widths(&inserted),
        [first, first, 101.0, 102.0, 101.0, 102.0]
    );
    // 複数は落とした順に並ぶ。
    let narrow = dir.join("narrow.pdf");
    std::fs::write(&narrow, built(&data, Op::Extract(vec![2]))).unwrap();
    let both = Op::Insert {
        at: 0,
        others: vec![narrow.clone(), other],
    };
    assert_eq!(
        widths(&built(&data, both)),
        [102.0, first, 101.0, 102.0, first, 101.0, 102.0]
    );
    let missing = Op::Insert {
        at: 0,
        others: vec![narrow, dir.join("none.pdf")],
    };
    assert_eq!(build(&data, &missing).unwrap_err(), OTHER_TEXT);
    assert_eq!(
        build(&data, &Op::Delete(vec![0, 1, 2])).unwrap_err(),
        ALL_PAGES_TEXT
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn page_list_commit_keeps_a_backup_and_refuses_outside_changes() {
    let dir = tmp_dir("page_list_commit");
    let path = dir.join("a.pdf");
    std::fs::write(&path, b"old").unwrap();
    assert_eq!(commit(&path, b"other", b"new", true), Err(CHANGED_TEXT));
    assert_eq!(std::fs::read(&path).unwrap(), b"old");
    commit(&path, b"old", b"new", true).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new");

    // 抽出は既にあるファイルを上書きしない。
    assert_eq!(write_new(&path, b"x"), Err(EXISTS_TEXT));
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
    write_new(&dir.join("b.pdf"), b"x").unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn page_list_signed_pdf_warns_only_when_the_original_is_rewritten() {
    let dir = tmp_dir("page_list_signed");
    let made = make_p12(3600);
    std::fs::write(dir.join("a.pdf"), three_pages()).unwrap();
    let j = job(&dir, &made, &made.password);
    let path = j.path.clone();
    crate::sign_ui::sign_and_write(j).unwrap();
    let data = std::fs::read(path).unwrap();
    let rotate = Op::Rotate {
        pages: vec![0],
        degrees: 90,
    };
    assert!(build(&data, &rotate).unwrap().breaks_signature);
    assert!(
        !build(&data, &Op::Extract(vec![0]))
            .unwrap()
            .breaks_signature
    );
    assert!(!build(&three_pages(), &rotate).unwrap().breaks_signature);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn page_list_build_with_password_refuses_unsupported_and_keeps_plain_working() {
    let data = three_pages();
    let op = Op::Rotate {
        pages: vec![0],
        degrees: 90,
    };
    // 暗号化していない PDF にパスワードを渡しても、同じ結果になる。
    let a = build_with(&data, &op, Some("pw")).unwrap().bytes;
    assert_eq!(widths(&a), widths(&built(&data, op)));
    // 読めない暗号の宣言だけの PDF は書かずに断る。
    let mut enc = data.clone();
    let marker = b"/Root 1 0 R";
    if let Some(at) = enc.windows(marker.len()).position(|w| w == marker) {
        enc.splice(
            at + marker.len()..at + marker.len(),
            *b" /Encrypt << /Filter /Standard >>",
        );
        let op = Op::Delete(vec![0]);
        assert!(build_with(&enc, &op, Some("pw")).is_err());
    }
}
