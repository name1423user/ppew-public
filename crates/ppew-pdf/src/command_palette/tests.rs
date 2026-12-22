use super::*;
use ppew_ui::command_palette::search;
use std::collections::HashSet;

fn top3(q: &str) -> Vec<Command> {
    let e = entries();
    search(&e, q)
        .into_iter()
        .take(3)
        .map(|i| e[i].command)
        .collect()
}

fn ctx() -> Ctx {
    Ctx {
        ready: true,
        pages: 5,
        current: 2,
        ..Ctx::default()
    }
}

#[test]
fn command_palette_finds_in_top3() {
    let cases: [(&str, Command); 20] = [
        ("マーカー", Command::Tool(Tool::Marker)),
        ("ハイライト", Command::Tool(Tool::Marker)),
        ("highlight", Command::Tool(Tool::Marker)),
        ("保存", Command::Save),
        ("save", Command::Save),
        ("拡大", Command::ZoomIn),
        ("縮小", Command::ZoomOut),
        ("undo", Command::Undo),
        ("しおり", Command::OpenOutline),
        ("検索", Command::Find),
        ("手書き", Command::Tool(Tool::Ink)),
        ("添付", Command::OpenAttachments),
        ("閲覧", Command::ToggleReader),
        ("一覧を開閉", Command::ToggleLeft),
        ("設定を開閉", Command::ToggleRight),
        ("最後", Command::LastPage),
        ("回転", Command::Page(Item::Right)),
        ("ページを削除", Command::Page(Item::Delete)),
        ("抽出", Command::Page(Item::Extract)),
        ("空白ページ", Command::Page(Item::Blank)),
    ];
    for (q, want) in cases {
        assert!(top3(q).contains(&want), "{q}: {:?}", top3(q));
    }
}

#[test]
fn command_palette_hides_unimplemented() {
    // 印刷は一覧に無い。
    assert!(top3("印刷").is_empty());
}

#[test]
fn command_palette_covers_toolbar_and_panel() {
    let all: Vec<Command> = entries().into_iter().map(|e| e.command).collect();
    for t in Tool::ALL {
        assert!(all.contains(&Command::Tool(t)));
    }
    for i in 0..PALETTE.len() {
        assert!(all.contains(&Command::Color(i)));
    }
    for c in [
        Command::ClearSelection,
        Command::SelectNext,
        Command::SelectPrev,
        Command::Delete,
        Command::Undo,
        Command::Redo,
        Command::Save,
        Command::ZoomIn,
        Command::ZoomOut,
        Command::FitWidth,
        Command::FitPage,
        Command::Find,
        Command::OpenOutline,
        Command::OpenAttachments,
        Command::ToggleReader,
        Command::ToggleLeft,
        Command::ToggleRight,
        Command::FirstPage,
        Command::LastPage,
        Command::GotoPage,
        Command::FormNext,
        Command::FormPrev,
        Command::TextEdit,
        Command::Ocr,
        Command::WidthUp,
        Command::WidthDown,
        Command::OpacityUp,
        Command::OpacityDown,
    ] {
        assert!(all.contains(&c), "{c:?}");
    }
}

#[test]
fn command_palette_names_unique() {
    let e = entries();
    let names: HashSet<_> = e.iter().map(|e| e.name.clone()).collect();
    assert_eq!(names.len(), e.len());
}

#[test]
fn command_palette_availability() {
    let c = ctx();
    assert_eq!(available(Command::Tool(Tool::Ink), &c), Ok(()));
    assert!(available(Command::Delete, &c).is_err());
    assert!(available(Command::Undo, &c).is_err());
    let sel = Ctx {
        selected: true,
        can_undo: true,
        ..c
    };
    assert_eq!(available(Command::Delete, &sel), Ok(()));
    assert_eq!(available(Command::Color(0), &sel), Ok(()));
    assert_eq!(available(Command::Undo, &sel), Ok(()));
    // 閲覧モード: 編集系だけ無効
    let r = Ctx {
        reading: true,
        ..sel
    };
    assert_eq!(available(Command::Save, &r), Err(READING));
    assert_eq!(available(Command::SelectNext, &r), Err(READING));
    assert_eq!(available(Command::SelectPrev, &c), Ok(()));
    assert_eq!(available(Command::Tool(Tool::Marker), &r), Err(READING));
    assert_eq!(available(Command::ZoomIn, &r), Ok(()));
    assert_eq!(available(Command::ToggleReader, &r), Ok(()));
    // 文書が無い
    assert_eq!(available(Command::ZoomIn, &Ctx::default()), Err(NO_DOC));
    // フォーム・ページ端
    assert!(available(Command::FormNext, &c).is_err());
    let f = Ctx {
        form_fields: true,
        ..c
    };
    assert_eq!(available(Command::FormNext, &f), Ok(()));
    assert!(available(Command::FirstPage, &Ctx { current: 0, ..c }).is_err());
    assert!(available(Command::LastPage, &Ctx { current: 4, ..c }).is_err());
    assert!(available(Command::Page(Item::Earlier), &Ctx { current: 0, ..c }).is_err());
    assert!(available(Command::Page(Item::Later), &Ctx { current: 4, ..c }).is_err());
    assert_eq!(available(Command::Page(Item::Delete), &c), Ok(()));
    assert_eq!(available(Command::Page(Item::Delete), &r), Err(READING));
    assert_eq!(available(Command::LastPage, &c), Ok(()));
}

#[test]
fn command_palette_keys_and_run_order() {
    let e = entries();
    let mut p = Palette::default();
    p.update(&e, "保存");
    // Enter は選んでいる行（先頭）を実行する。
    assert_eq!(p.chosen().map(|i| e[i].command), Some(Command::Save));
    // ↓ で次の候補へ（複数ある語で）。
    p.update(&e, "検索");
    let first = p.chosen();
    p.step(true);
    assert!(p.results.len() > 1 && p.chosen() != first);
    assert!(is_palette_key("k", true, false));
    assert!(!is_palette_key("k", false, false));
    // 空の検索語は全部を登録順に出す。
    p.update(&e, "");
    assert_eq!(p.results.len(), e.len());
    assert_eq!(p.results[0], 0);
}

#[test]
fn command_palette_category_and_forget_password() {
    assert_eq!(category(Command::Tool(Tool::Marker)), "注釈");
    assert_eq!(category(Command::Find), "編集");
    assert_eq!(category(Command::ToggleReader), "表示");
    let mut c = ctx();
    assert!(available(Command::ForgetPassword, &c).is_err());
    c.saved_password = true;
    c.reading = true;
    assert!(available(Command::ForgetPassword, &c).is_ok());
}

#[test]
fn quick_entries_pages_and_body() {
    let got = |q: &str| -> Vec<Command> {
        let (top, bottom) = quick_entries(q, &ctx(), &[]);
        top.iter().chain(&bottom).map(|e| e.command).collect()
    };
    let find = Command::Quick(Quick::Find);
    assert_eq!(got("5ページ"), [Command::Quick(Quick::Nth(4)), find]);
    assert_eq!(got("6ページ"), [find]);
    assert!(got(" ").is_empty());
}
