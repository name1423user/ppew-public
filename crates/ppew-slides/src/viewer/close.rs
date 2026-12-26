//! 窓を閉じる・終了の前の配線。何をするかは `Autosave::on_close`、通しは flow_tests でテスト済み。

use gpui::{App, Context, Deferred, KeyBinding, Menu, MenuItem, Window, div, prelude::*, px};
use ppew_slides::autosave::{self as au, OnClose};
use ppew_ui::app_menu;
use ppew_ui::button::{normal, primary};
use ppew_ui::dialog::dialog;
use ppew_ui::theme;

use super::{Phase, Viewer};

const TITLE: &str = "保存していない変更があります";

gpui::actions!(ppew_slides, [Quit, CloseWindow]);

/// メニューバーの「終了」「ウィンドウを閉じる」とそのキー（⌘Q・⌘W。Windows は Ctrl+W だけ）。
pub(crate) fn set_app_menus(cx: &mut App) {
    // キーの配り中はその窓を借りられないので、配り終わってから閉じる。
    cx.on_action(|_: &Quit, cx: &mut App| cx.defer(quit_all));
    cx.on_action(|_: &CloseWindow, cx: &mut App| {
        cx.defer(|cx| {
            if let Some(h) = cx.active_window().and_then(|w| w.downcast::<Viewer>()) {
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
    let [file, edit] = app_menu::menus(cx, None, close);
    let about = ppew_ui::about::menu_item(&ppew_slides::command_palette::ABOUT, cx);
    cx.set_menus([
        Menu::new("PPEW Slides").items([about, MenuItem::action("PPEW Slides を終了", Quit)]),
        file,
        edit,
    ]);
}

/// 窓を順に閉じ、全部閉じたら終了する。聞く必要がある窓が出たらそこで止まる。
// shortcut: 「別名で保存」の後は終了を続けない（もう一度 ⌘Q を押す）。
fn quit_all(cx: &mut App) {
    for w in cx.windows() {
        if let Some(h) = w.downcast::<Viewer>()
            && matches!(
                h.update(cx, |v, window, cx| v.close_if_saved(window, cx)),
                Ok(false)
            )
        {
            return;
        }
    }
    cx.quit();
}

impl Viewer {
    /// 閉じるボタン（OS が閉じる前に聞く）と、終了の直前（取り消せない）の配線。
    pub(crate) fn watch_close(window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |v, cx| v.request_close(window, cx))
                .unwrap_or(true)
        });
        cx.on_app_quit(|v, cx| {
            v.flush_on_quit(cx);
            async {}
        })
        .detach();
    }

    /// `remove_window` は閉じるボタンの確認を通らないので、同じ確認をしてから閉じる。
    fn close_if_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let close = self.request_close(window, cx);
        if close {
            window.remove_window();
        }
        close
    }

    /// 打ちかけの文字（変換中を含む）と数値を資料に当てる。
    pub(super) fn settle_input(&mut self, cx: &mut Context<Self>) {
        self.commit_field(cx);
        if self.editing() {
            self.exit_text(cx);
        }
    }

    /// いま閉じてよいなら真。書ける編集は書いてから閉じ、書けなければ聞く。
    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing {
            return false;
        }
        self.reload_ask = false;
        self.versions = None;
        self.settle_input(cx);
        let auto_ok = !self.reading();
        let Phase::Ready(doc) = &mut self.phase else {
            return true;
        };
        if doc.draft.is_some() && doc.blank() {
            if let Some(draft) = doc.draft.take() {
                draft.remove();
            }
            return true;
        }
        // 保存先を決めていない新しい資料は、控えに書いた上で、残すか捨てるかを聞く。
        let is_draft = doc.draft.is_some();
        if is_draft && auto_ok && doc.autosave.on_close(true) == OnClose::Save {
            let _ = self.save_blocking();
        }
        let Phase::Ready(doc) = &self.phase else {
            return true;
        };
        let why = match doc.autosave.on_close(auto_ok) {
            _ if is_draft => doc.autosave.stopped().map(String::from),
            OnClose::Close => return true,
            OnClose::Save => match self.save_blocking() {
                Ok(()) => return true,
                Err(why) => Some(why),
            },
            OnClose::Ask => doc.autosave.stopped().map(String::from),
        };
        if self.show.is_some() {
            self.end_show(window, cx);
        }
        self.menu = None;
        self.line = None;
        self.slide_menu = None;
        self.closing = true;
        self.close_ask = Some(why);
        window.focus(&self.over, cx);
        cx.notify();
        false
    }

    /// 閉じる前の問いで「別名で保存」。書けたら閉じる。
    pub(super) fn close_save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_ask = None;
        window.focus(&self.focus, cx);
        // `closing` は立てたまま: 書けたら窓を閉じる印。
        self.closing = true;
        self.save_as(window, cx);
        cx.notify();
    }

    fn keep_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_ask = None;
        self.closing = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// 終了の直前（Dock の「終了」・ログアウトなど）: 書ける編集だけ今ここで書く。
    /// 閲覧中でも、聞けないので書く（編集を失わない）。
    fn flush_on_quit(&mut self, cx: &mut Context<Self>) {
        if self.discarded {
            return;
        }
        self.settle_input(cx);
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        // 何も足していない新しい資料の控えは残さない。
        if doc.draft.is_some() && doc.blank() {
            if let Some(draft) = doc.draft.take() {
                draft.remove();
            }
            return;
        }
        let lost = match doc.autosave.on_close(true) {
            OnClose::Close => false,
            OnClose::Save => self.save_blocking().is_err(),
            OnClose::Ask => true,
        };
        // 元の場所に書けなかった編集は、別のファイルに退避する。
        if lost && let Err(e) = self.recover() {
            eprintln!("終了の前に保存できない変更がありました: {e}");
        }
    }

    /// 資料を退避先に書き、次の起動で開けるように最近使った一覧に足す。
    fn recover(&self) -> Result<(), String> {
        let Phase::Ready(doc) = &self.phase else {
            return Ok(());
        };
        let dir = au::backup_dir().ok_or("退避先が分かりません")?;
        let now = std::time::SystemTime::now();
        let path = ppew_ui::files::recovery_path(&dir, Some(&doc.path), "pptx", now)
            .map_err(|e| e.to_string())?;
        match &doc.package {
            Some(pkg) => ppew_ooxml::save_presentation_linked(
                pkg,
                &doc.base,
                &doc.presentation,
                super::linked::to_write(doc).as_deref(),
                &path,
                |_| Ok(()),
            )
            .map_err(|e| e.to_string())?,
            // .ppt は書き戻す部品が無いので、新しい .pptx として書く。
            None => {
                ppew_ooxml::save_presentation_new(&doc.presentation, &path)
                    .map_err(|e| e.to_string())?;
            }
        }
        ppew_slides::ui::recent::record(&path).map_err(|e| e.to_string())
    }

    pub(crate) fn close_dialog(&self, cx: &mut Context<Self>) -> Option<Deferred> {
        let why = self.close_ask.clone()?;
        let app = theme::SLIDES;
        let draft = matches!(&self.phase, Phase::Ready(d) if d.draft.is_some());
        let discard =
            normal("dlg-discard", "捨てて閉じる", app).on_click(cx.listener(|v, _, window, _| {
                v.discarded = true;
                if let Phase::Ready(doc) = &mut v.phase
                    && let Some(draft) = doc.draft.take()
                {
                    draft.remove();
                }
                window.remove_window();
            }));
        let keep = normal("dlg-cancel", "閉じない", app)
            .on_click(cx.listener(|v, _, window, cx| v.keep_open(window, cx)));
        let save = primary(
            "dlg-ok",
            if draft {
                "保存…"
            } else {
                "別名で保存"
            },
            app,
        )
        .on_click(cx.listener(|v, _, window, cx| v.close_save_as(window, cx)));
        let body = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(why.map(|w| div().child(w)))
            .child(div().child(if draft {
                "この新しい資料はまだ保存していません。捨てると元に戻せません。"
            } else {
                "このまま閉じると、保存していない変更は失われます。"
            }));
        let close = cx.listener(|v: &mut Self, _: &(), window, cx| v.keep_open(window, cx));
        Some(dialog(
            &self.over,
            TITLE,
            body,
            [discard, keep, save],
            close,
        ))
    }
}
