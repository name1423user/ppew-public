//! ウィンドウを閉じる・終了の前の配線。何をするかは `Autosave::on_close` でテスト済み。

use gpui::{Context, PromptButton, PromptLevel, Window};

use crate::autosave::OnClose;
use crate::{WriterApp, external_change, markdown_save, screen_text};

impl WriterApp {
    /// 閉じるボタン（OS が閉じる前に聞く）と、終了の直前（取り消せない）の配線。
    // mutants: untested — GPUI の on_window_should_close・on_app_quit の配線
    pub(crate) fn watch_close(window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |v, cx| v.request_close(window, cx))
                .unwrap_or(true)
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
    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing {
            return false;
        }
        let auto_ok = screen_text::autosave_allowed(self.reader.on, self.md_ok());
        let Some(o) = self.open.as_mut() else {
            return true;
        };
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
        let handle = window.window_handle();
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |v, cx| v.ask_close(why.as_deref(), window, cx));
            });
        });
        false
    }

    // mutants: untested — GPUI の問いの画面の配線
    fn ask_close(&mut self, why: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        // Return は「別名で保存」、Esc は「やめる」（捨てる側をキーに割り当てない）。
        let buttons = [
            PromptButton::ok(external_change::SAVE_AS),
            PromptButton::new("保存せずに閉じる"),
            PromptButton::cancel(external_change::CANCEL),
        ];
        let rx = window.prompt(
            PromptLevel::Warning,
            external_change::CLOSE_ASK,
            why,
            &buttons,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = rx.await.ok();
            let _ = this.update_in(cx, |v, window, cx| {
                v.closing = false;
                match answer {
                    Some(0) => v.save_as_then(true, window, cx),
                    Some(1) => {
                        v.discarded = true;
                        window.remove_window();
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }

    /// 終了の直前（Dock の「終了」・ログアウトなど）: 書ける編集だけ今ここで書く。
    /// 閲覧中でも、聞けないので書く（編集を失わない）。
    // mutants: untested — 終了の直前にだけ呼ばれる
    fn flush_on_quit(&mut self) {
        if self.discarded {
            return;
        }
        let md_ok = self.md_ok();
        let Some(o) = self.open.as_mut() else {
            return;
        };
        // shortcut: 保存先の無い新しい文書は、聞けない終了では残らない。必要なら控えの場所へ書く。
        let lost = match o.save.on_close(o.input.rev, md_ok) {
            OnClose::Close => false,
            OnClose::Save => o.save.save(o.input.editor(), o.input.rev).is_err(),
            OnClose::Ask => true,
        };
        if lost {
            eprintln!("終了の前に保存できない変更がありました");
        }
    }
}
