//! ウィンドウを閉じる・終了の前の配線。何をするかは `Autosave::on_close` でテスト済み。

use gpui::{App, Context, KeyBinding, Menu, MenuItem, Window};
use ppew_ui::app_menu;

use std::time::SystemTime;

use crate::autosave::{self, OnClose};
use crate::{WriterApp, markdown_save, screen_text};

gpui::actions!(ppew_writer, [Quit, CloseWindow]);

/// メニューバーの「終了」「ウィンドウを閉じる」とそのキー（⌘Q・⌘W。ほかの OS は Ctrl+W だけ）。
pub(crate) fn set_app_menus(cx: &mut App) {
    // キーの配り中はその窓を借りられないので、配り終わってから閉じる。
    cx.on_action(|_: &Quit, cx: &mut App| cx.defer(quit_all));
    cx.on_action(|_: &CloseWindow, cx: &mut App| {
        cx.defer(|cx| {
            if let Some(h) = cx.active_window().and_then(|w| w.downcast::<WriterApp>()) {
                let _ = h.update(cx, |v, window, cx| v.close_if_saved(window, cx));
            }
        })
    });
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-w", CloseWindow, None),
        ]);
    } else {
        cx.bind_keys([KeyBinding::new("ctrl-w", CloseWindow, None)]);
    }
    let close = MenuItem::action("ウィンドウを閉じる", CloseWindow);
    let [file, edit] = app_menu::menus(cx, Some(app_menu::new_item()), close);
    let about = ppew_ui::about::menu_item(&crate::command_palette::ABOUT, cx);
    cx.set_menus([
        Menu::new("PPEW Writer").items([about, MenuItem::action("PPEW Writer を終了", Quit)]),
        file,
        edit,
    ]);
}

/// 窓を順に閉じ、全部閉じたら終了する。聞く必要がある窓が出たらそこで止まる。
// shortcut: 「別名で保存」の後は終了を続けない（もう一度 ⌘Q を押す）。
fn quit_all(cx: &mut App) {
    for w in cx.windows() {
        if let Some(h) = w.downcast::<WriterApp>()
            && matches!(
                h.update(cx, |v, window, cx| {
                    let closed = v.close_if_saved(window, cx);
                    // 問いが後ろの窓に隠れないように。
                    if !closed {
                        window.activate_window();
                    }
                    closed
                }),
                Ok(false)
            )
        {
            return;
        }
    }
    cx.quit();
}

impl WriterApp {
    /// `remove_window` は閉じるボタンの確認を通らないので、同じ確認をしてから閉じる。
    fn close_if_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let close = self.request_close(cx);
        if close {
            window.remove_window();
        }
        close
    }

    /// 閉じるボタン（OS が閉じる前に聞く）と、終了の直前（取り消せない）の配線。
    // mutants: untested — GPUI の on_window_should_close・on_app_quit の配線
    pub(crate) fn watch_close(window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |v, cx| v.request_close(cx)).unwrap_or(true)
        });
        cx.on_app_quit(|v, _| {
            v.flush_on_quit();
            async {}
        })
        .detach();
    }

    fn md_ok(&self) -> bool {
        self.open.as_ref().is_none_or(|o| {
            markdown_save::needs_confirm(
                o.save.path(),
                o.input.editor().document(),
                &self.md_confirmed,
            )
            .is_none()
        })
    }

    /// いま閉じてよいなら真。書ける編集は書いてから閉じ、書けなければ聞く。
    // mutants: untested — on_close の答えを保存と問いに渡すだけ
    fn request_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.closing {
            return false;
        }
        let auto_ok = screen_text::autosave_allowed(self.reader.on, self.md_ok());
        let Some(o) = self.open.as_mut() else {
            return true;
        };
        o.save.wait();
        let why = match o.save.on_close(o.input.rev, auto_ok) {
            OnClose::Close => return true,
            OnClose::Save => match o.save.save(o.input.editor(), o.input.rev) {
                Ok(()) => return true,
                Err(e) => Some(e),
            },
            OnClose::Ask => o
                .save
                .external()
                .message()
                .or(o.save.stopped())
                .map(String::from),
        };
        self.closing = true;
        self.close_ask = Some(why);
        cx.notify();
        false
    }

    /// 閉じる前の問いで「別名で保存」。書けたら閉じる。
    // mutants: untested — 保存先の選択画面の配線
    pub(crate) fn close_save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_ask = None;
        self.closing = false;
        self.save_as_then(true, window, cx);
    }
    /// 終了の直前（Dock の「終了」・ログアウトなど）: 書ける編集だけ今ここで書く。
    /// 閲覧中でも、聞けないので書く（編集を失わない）。
    // mutants: untested — 終了の直前にだけ呼ばれる
    pub(crate) fn flush_on_quit(&mut self) {
        if self.discarded {
            return;
        }
        let md_ok = self.md_ok();
        let Some(o) = self.open.as_mut() else {
            return;
        };
        o.save.wait();
        let lost = match o.save.on_close(o.input.rev, md_ok) {
            OnClose::Close => false,
            OnClose::Save => o.save.save(o.input.editor(), o.input.rev).is_err(),
            OnClose::Ask => true,
        };
        // 保存先の無い新しい文書や書けなかった編集は、別のファイルに退避する。
        if lost && let Err(e) = recover(o) {
            eprintln!("終了の前に保存できない変更がありました: {e}");
        }
    }
}

/// 編集を退避先に書き、次の起動で開けるように最近使った一覧に足す。
fn recover(o: &mut crate::Open) -> Result<(), String> {
    let ed = o.input.editor();
    let original = o.save.path();
    // マクロのある文書は .docm のまま（.docx には残せない）。
    let ext = match original
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
    {
        _ if ed.document().has_macros => "docm",
        Some(e @ ("md" | "txt")) => e,
        _ => "docx",
    };
    let dir = autosave::backup_dir().ok_or("退避先が分かりません")?;
    let path = ppew_ui::files::recovery_path(&dir, original, ext, SystemTime::now())
        .map_err(|e| e.to_string())?;
    o.save.keep_unverified = true;
    o.save.save_as(path.clone(), ed, o.input.rev)?;
    crate::recent::record(&path);
    Ok(())
}
