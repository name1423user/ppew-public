//! 窓を閉じる・終了の前の配線。何をするかは `Autosave::on_close`、通しは flow_tests でテスト済み。

use gpui::{Context, Deferred, Window, div, prelude::*, px};
use ppew_slides::autosave::OnClose;
use ppew_ui::button::{normal, primary};
use ppew_ui::dialog::dialog;
use ppew_ui::theme;

use super::{Phase, Viewer};

const TITLE: &str = "保存していない変更があります";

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

    /// 打ちかけの文字（変換中を含む）と数値を資料に当てる。
    fn settle_input(&mut self, cx: &mut Context<Self>) {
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
        let Phase::Ready(doc) = &self.phase else {
            return true;
        };
        let why = match doc.autosave.on_close(auto_ok) {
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
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let lost = match doc.autosave.on_close(true) {
            OnClose::Close => false,
            OnClose::Save => self.save_blocking().is_err(),
            OnClose::Ask => true,
        };
        if lost {
            eprintln!("終了の前に保存できない変更がありました");
        }
    }

    pub(crate) fn close_dialog(&self, cx: &mut Context<Self>) -> Option<Deferred> {
        let why = self.close_ask.clone()?;
        let app = theme::SLIDES;
        let discard =
            normal("dlg-discard", "捨てて閉じる", app).on_click(cx.listener(|v, _, window, _| {
                v.discarded = true;
                window.remove_window();
            }));
        let keep = normal("dlg-cancel", "閉じない", app)
            .on_click(cx.listener(|v, _, window, cx| v.keep_open(window, cx)));
        let save = primary("dlg-ok", "別名で保存", app)
            .on_click(cx.listener(|v, _, window, cx| v.close_save_as(window, cx)));
        let body = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(why.map(|w| div().child(w)))
            .child(div().child("このまま閉じると、保存していない変更は失われます。"));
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
