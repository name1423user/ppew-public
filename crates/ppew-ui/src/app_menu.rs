//! メニューバーの「ファイル」「編集」（4アプリ共通）。項目はキーを打ったのと同じ扱いにする（当て先は各アプリのキー処理だけ）。
//! Mac の保存・開くの画面では、この「編集」が無いと ⌘A・⌘C・⌘V が効かない。

use gpui::{App, KeyBinding, Keystroke, Menu, MenuItem, OsAction};

gpui::actions!(
    ppew_menu,
    [
        MenuNew,
        MenuOpen,
        MenuSave,
        MenuSaveAs,
        MenuPrint,
        MenuUndo,
        MenuRedo,
        MenuCut,
        MenuCopy,
        MenuPaste,
        MenuSelectAll,
        MenuMirror
    ]
);

/// どの画面にも無い文脈。キーの表示だけに使い、打ったキーは今まで通り各アプリへ直に届く。
const MENU_ONLY: Option<&str> = Some("PpewMenuOnly");

#[cfg(target_os = "macos")]
macro_rules! key {
    ($k:literal) => {
        concat!("cmd-", $k)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! key {
    ($k:literal) => {
        concat!("ctrl-", $k)
    };
}

/// 「新規」（⌘N をキー処理で受けるアプリ用）。`menus` の `new` に渡す。
pub fn new_item() -> MenuItem {
    MenuItem::action("新規", MenuNew)
}

/// 「ファイル」と「編集」。`new` と `close` はアプリごと。`cx.set_menus` の前に呼ぶ。
pub fn menus(cx: &mut App, new: Option<MenuItem>, close: MenuItem) -> [Menu; 2] {
    macro_rules! wire {
        ($($action:ident => $key:expr),*) => {$(
            cx.bind_keys([KeyBinding::new($key, $action, MENU_ONLY)]);
            cx.on_action(|_: &$action, cx: &mut App| send($key, cx));
        )*};
    }
    wire!(
        MenuNew => key!("n"), MenuOpen => key!("o"), MenuSave => key!("s"),
        MenuSaveAs => key!("shift-s"), MenuPrint => key!("p"), MenuUndo => key!("z"),
        MenuRedo => key!("shift-z"), MenuCut => key!("x"), MenuCopy => key!("c"),
        MenuPaste => key!("v"), MenuSelectAll => key!("a")
    );
    cx.on_action(|_: &MenuMirror, cx: &mut App| cx.defer(crate::mirror::open));
    // 正常に終えたら「前回止まった」の知らせを残さない。
    crate::crash::clear_on_quit(cx);
    let file = new.into_iter().chain([
        MenuItem::action("開く…", MenuOpen),
        MenuItem::separator(),
        MenuItem::action("保存", MenuSave),
        MenuItem::action("別名で保存…", MenuSaveAs),
        MenuItem::action("印刷…", MenuPrint),
        MenuItem::separator(),
        MenuItem::action(crate::mirror::LABEL, MenuMirror),
        MenuItem::separator(),
        close,
    ]);
    let edit = [
        MenuItem::os_action("元に戻す", MenuUndo, OsAction::Undo),
        MenuItem::os_action("やり直す", MenuRedo, OsAction::Redo),
        MenuItem::separator(),
        MenuItem::os_action("切り取り", MenuCut, OsAction::Cut),
        MenuItem::os_action("コピー", MenuCopy, OsAction::Copy),
        MenuItem::os_action("貼り付け", MenuPaste, OsAction::Paste),
        MenuItem::os_action("すべて選択", MenuSelectAll, OsAction::SelectAll),
    ];
    [
        Menu::new("ファイル").items(file),
        Menu::new("編集").items(edit),
    ]
}

/// 前の窓にキーを送る。メニューの処理中は窓を借りられないので、後で送る。
fn send(key: &'static str, cx: &mut App) {
    cx.defer(move |cx| {
        if let (Some(window), Ok(key)) = (cx.active_window(), Keystroke::parse(key)) {
            let _ = window.update(cx, |_, window, cx| {
                window.dispatch_keystroke(key, cx);
            });
        }
    });
}
