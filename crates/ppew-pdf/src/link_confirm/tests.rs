use super::*;

fn item(kind: ActionKind, target: Option<&str>) -> ActionItem {
    ActionItem {
        page: Some(0),
        rect: Some([10.0, 20.0, 110.0, 40.0]),
        trigger: Trigger::Action,
        depth: 0,
        kind,
        target: target.map(str::to_owned),
        javascript_len: None,
    }
}

#[test]
fn link_confirm_uri_always_asks() {
    let p = Plan::of(&item(ActionKind::Uri, Some("https://example.com")), None);
    assert_eq!(p, Plan::Ask(Pending::OpenUrl("https://example.com".into())));
    // 確認の前に実行の型（Approved）は手に入らない
    let Plan::Ask(pending) = p else { panic!() };
    assert_eq!(
        pending.approve().action(),
        &Pending::OpenUrl("https://example.com".into())
    );
}

#[test]
fn link_confirm_dangerous_kinds_refused() {
    for k in [
        ActionKind::SubmitForm,
        ActionKind::Launch,
        ActionKind::JavaScript,
        ActionKind::ImportData,
        ActionKind::ResetForm,
        ActionKind::GoToE,
        ActionKind::Other("Rendition".into()),
    ] {
        assert_eq!(
            Plan::of(&item(k.clone(), Some("x.exe")), None),
            Plan::Refuse,
            "{k:?}"
        );
    }
}

#[test]
fn link_confirm_never_yields_approved_without_ask() {
    // Plan は Ask(Pending) か Refuse / Ignore だけ。Approved を返す経路が無いことを全種類で確かめる
    for k in [
        ActionKind::Uri,
        ActionKind::GoToR,
        ActionKind::GoTo,
        ActionKind::Named,
    ] {
        let base = Path::new("docs");
        assert!(matches!(
            Plan::of(&item(k, Some("a.pdf")), Some(base)),
            Plan::Ask(_) | Plan::Peek | Plan::Ignore | Plan::Refuse
        ));
    }
    assert_eq!(Plan::of(&item(ActionKind::GoTo, None), None), Plan::Peek);
    assert_eq!(Plan::of(&item(ActionKind::Uri, None), None), Plan::Ignore);
}

#[test]
fn link_confirm_remote_file_rules() {
    let base = Path::new("docs");
    assert_eq!(
        resolve_remote("a.pdf", base),
        Some(PathBuf::from("docs/a.pdf"))
    );
    assert_eq!(
        resolve_remote("sub/B.PDF", base),
        Some(PathBuf::from("docs/sub/B.PDF"))
    );
    for ng in [
        "../a.pdf",
        "/etc/a.pdf",
        "a.exe",
        "a",
        "C:a.pdf",
        "a\\b.pdf",
        "",
        "http://x/a.pdf",
        "a\u{202E}b.pdf",
    ] {
        assert_eq!(resolve_remote(ng, base), None, "{ng}");
    }
    // 基準のフォルダが分からなければ開かない
    assert_eq!(
        Plan::of(&item(ActionKind::GoToR, Some("a.pdf")), None),
        Plan::Refuse
    );
}

#[test]
fn link_confirm_boxes_flip_and_edges() {
    // ページ高 100pt、scale 2。rect [10,20,110,40] → x 20, y (100-40)*2=120, w 200, h 40
    let b = link_boxes(
        &[item(ActionKind::Uri, Some("u"))],
        0,
        &geom(200.0, 100.0),
        2.0,
    );
    assert_eq!(b.len(), 1);
    assert_eq!((b[0].x, b[0].y, b[0].w, b[0].h), (20.0, 120.0, 200.0, 40.0));
    // 端は含む、1 外は含まない
    assert!(topmost_at(&b, 20.0, 120.0).is_some());
    assert!(topmost_at(&b, 220.0, 160.0).is_some());
    assert!(topmost_at(&b, 19.9, 120.0).is_none());
    assert!(topmost_at(&b, 220.1, 160.0).is_none());
    assert!(topmost_at(&b, 20.0, 160.1).is_none());
}

#[test]
fn link_confirm_boxes_filter_and_overlap() {
    let mut rev = item(ActionKind::Uri, Some("u"));
    rev.rect = Some([110.0, 40.0, 10.0, 20.0]); // 逆向きでも同じ範囲
    let mut other_page = item(ActionKind::Uri, Some("u"));
    other_page.page = Some(1);
    let mut chained = item(ActionKind::Uri, Some("u"));
    chained.depth = 1;
    let mut open = item(ActionKind::Uri, Some("u"));
    open.trigger = Trigger::OpenAction;
    let mut empty = item(ActionKind::Uri, Some("u"));
    empty.rect = Some([5.0, 5.0, 5.0, 9.0]);
    let mut norect = item(ActionKind::Uri, Some("u"));
    norect.rect = None;
    let top = item(ActionKind::SubmitForm, Some("s"));
    let items = [rev, other_page, chained, open, empty, norect, top];
    let b = link_boxes(&items, 0, &geom(200.0, 100.0), 1.0);
    assert_eq!(b.iter().map(|b| b.index).collect::<Vec<_>>(), vec![0, 6]);
    // 重なっていれば後ろ（上）のもの
    assert_eq!(topmost_at(&b, 50.0, 70.0).map(|b| b.index), Some(6));
    assert!(link_boxes(&[], 0, &geom(1.0, 1.0), 1.0).is_empty());
}

#[test]
fn link_confirm_confine_rejects_symlink_escape() {
    let root = std::env::temp_dir().join(format!("ppew-confine-{}", std::process::id()));
    let (base, outside) = (root.join("base"), root.join("outside"));
    std::fs::create_dir_all(&base).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(base.join("a.pdf"), b"x").unwrap();
    std::fs::write(outside.join("b.pdf"), b"x").unwrap();
    assert!(confine(&base.join("a.pdf"), &base).is_some());
    assert!(confine(&base.join("none.pdf"), &base).is_none());
    std::fs::create_dir_all(base.join("dir.pdf")).unwrap();
    assert!(confine(&base.join("dir.pdf"), &base).is_none());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, base.join("link")).unwrap();
        assert!(confine(&base.join("link/b.pdf"), &base).is_none());
        // 中を指すリンクでも、実体が .pdf でなければ開かない
        std::fs::write(base.join("run.command"), b"x").unwrap();
        std::os::unix::fs::symlink(base.join("run.command"), base.join("c.pdf")).unwrap();
        assert!(confine(&base.join("c.pdf"), &base).is_none());
        assert_eq!(
            Plan::of(&item(ActionKind::GoToR, Some("link/b.pdf")), Some(&base)),
            Plan::Refuse
        );
    }
    assert!(matches!(
        Plan::of(&item(ActionKind::GoToR, Some("a.pdf")), Some(&base)),
        Plan::Ask(Pending::OpenFile(_))
    ));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn link_confirm_boxes_active_only_when_actionable() {
    let items = [
        item(ActionKind::Named, Some("p")),
        item(ActionKind::Uri, Some("u")),
        item(ActionKind::Launch, None),
    ];
    let b = link_boxes(&items, 0, &geom(200.0, 100.0), 1.0);
    assert_eq!(
        b.iter().map(|b| b.active).collect::<Vec<_>>(),
        [false, true, true]
    );
}

fn geom(width: f32, height: f32) -> crate::annotate_ui::PageGeom {
    crate::annotate_ui::PageGeom {
        origin: [0.0, 0.0],
        width,
        height,
        rotation: 0,
    }
}
