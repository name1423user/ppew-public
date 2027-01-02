//! 確認のダイアログと、道具バーの下の通知の帯。
// mutants: untested — GPUI の要素の組み立て（決まりは external_change・markdown_save・notices・autosave でテスト済み）

use gpui::{Context, Deferred, Window, div, prelude::*, px};
use ppew_ui::dialog::dialog;
use ppew_ui::notice::{self, Kind};
use ppew_ui::{button, theme};
use ppew_wml::model::ProtectionKind;

use super::APP;
use crate::{WriterApp, external_change, markdown_save, screen_text};

/// いま聞いていること。
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Ask {
    /// 閉じる前（保存していない変更がある）。
    Close,
    /// .md で消える書式。
    Md,
    /// 別のファイルを開く前。
    Open,
    /// 外での変更の3択。
    External,
    /// 通知の全文。
    Notices,
}

impl WriterApp {
    /// ダイアログを出すならその中身（重なれば上の順）。
    pub(crate) fn asking(&self) -> Option<Ask> {
        let o = self.open.as_ref()?;
        if self.close_ask.is_some() {
            Some(Ask::Close)
        } else if self.md_ask.is_some() {
            Some(Ask::Md)
        } else if self.pending_open.is_some() {
            Some(Ask::Open)
        } else if self.show_external && o.save.external().message().is_some() {
            Some(Ask::External)
        } else if self.show_notices {
            Some(Ask::Notices)
        } else {
            None
        }
    }

    /// ダイアログの開け閉めに合わせて焦点を移す（どこで聞き始めてもよいように、描く前にまとめて行う）。
    pub(crate) fn sync_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking().is_some() {
            self.menu = None;
            self.palette = None;
            self.dialog_shown = true;
            if !self.over.contains_focused(window, cx) {
                window.focus(&self.over, cx);
            }
        } else if std::mem::take(&mut self.dialog_shown) {
            window.focus(&self.focus, cx);
        }
    }

    /// 何もせずに閉じる（Esc・やめる）。
    fn dismiss_ask(&mut self, cx: &mut Context<Self>) {
        match self.asking() {
            Some(Ask::Close) => {
                self.close_ask = None;
                self.closing = false;
            }
            Some(Ask::Md) => self.md_ask = None,
            Some(Ask::Open) => self.pending_open = None,
            Some(Ask::External) => self.show_external = false,
            Some(Ask::Notices) => self.show_notices = false,
            None => {}
        }
        cx.notify();
    }

    /// ボタンに焦点が無いときの Enter（失う物がある側は割り当てない）。
    pub(crate) fn ask_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.asking() {
            Some(Ask::Close) => self.close_save_as(window, cx),
            Some(Ask::Notices) => self.dismiss_ask(cx),
            _ => {}
        }
    }

    fn ask_button(
        &self,
        b: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        b.on_click(cx.listener(move |v, _, w, cx| {
            f(v, w, cx);
            cx.notify();
        }))
    }

    pub(super) fn dialog_view(&self, cx: &mut Context<Self>) -> Option<Deferred> {
        let ask = self.asking()?;
        let o = self.open.as_ref()?;
        let cancel = |label: &'static str, cx: &mut Context<Self>| {
            self.ask_button(button::normal("dlg-cancel", label, APP), cx, |v, _, cx| {
                v.dismiss_ask(cx)
            })
        };
        let mut body = div().flex().flex_col().gap(px(8.));
        let (title, buttons) = match ask {
            Ask::Close => {
                if let Some(why) = self.close_ask.clone().flatten() {
                    body = body.child(div().child(why));
                }
                let discard = self.ask_button(
                    button::normal("dlg-discard", "保存せずに閉じる", APP),
                    cx,
                    |v, w, _| {
                        v.discarded = true;
                        if let Some(o) = v.open.as_mut() {
                            o.save.discard_draft();
                        }
                        w.remove_window();
                    },
                );
                let save = self.ask_button(
                    button::primary("dlg-ok", external_change::SAVE_AS, APP),
                    cx,
                    |v, w, cx| v.close_save_as(w, cx),
                );
                (
                    external_change::CLOSE_ASK,
                    vec![cancel(external_change::CANCEL, cx), discard, save],
                )
            }
            Ask::Md => {
                let (losses, _) = self.md_ask.as_ref()?;
                body = body.child(div().child(markdown_save::message(losses)));
                let ok = self.ask_button(
                    button::primary("dlg-ok", "保存する", APP),
                    cx,
                    |v, w, cx| v.confirm_md(w, cx),
                );
                (
                    "この形式で保存しますか",
                    vec![cancel(external_change::CANCEL, cx), ok],
                )
            }
            Ask::Open => {
                let path = self.pending_open.clone()?;
                let discard = self.ask_button(
                    button::normal("dlg-discard", "保存せずに開く", APP),
                    cx,
                    move |v, _, cx| v.load(path.clone(), cx),
                );
                body = body.child(
                    div().child("このまま開くと、保存していない変更は失われます。".to_string()),
                );
                (
                    external_change::CLOSE_ASK,
                    vec![cancel(external_change::CANCEL, cx), discard],
                )
            }
            Ask::External => {
                body = body.child(div().children(o.save.external().message()));
                let mut buttons = vec![cancel(external_change::CANCEL, cx)];
                for (i, (c, label)) in external_change::choices(o.save.external())
                    .into_iter()
                    .enumerate()
                {
                    buttons.push(self.ask_button(
                        button::normal(("dlg-ext", i), label, APP),
                        cx,
                        move |v, w, cx| {
                            v.show_external = false;
                            v.choose(c, w, cx);
                        },
                    ));
                }
                ("ファイルが外で変わりました", buttons)
            }
            Ask::Notices => {
                for line in o.notices.lines() {
                    body = body.child(div().child(line));
                }
                ("この文書の注意", vec![cancel("閉じる", cx)])
            }
        };
        let close = cx.listener(|v: &mut Self, _: &(), _, cx| v.dismiss_ask(cx));
        Some(dialog(&self.over, title, body, buttons, close))
    }

    /// 通知の帯（読み込み中・失敗・外での変更・文書の注意）。
    pub(crate) fn bars(&self, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let close = |id: &'static str, cx: &mut Context<Self>, f: fn(&mut Self)| {
            notice::close_button(id, "閉じる").on_click(cx.listener(move |v, _, _, cx| {
                f(v);
                cx.notify();
            }))
        };
        let mut bars = vec![];
        if self.loading {
            bars.push(notice::message(Kind::Info, screen_text::LOADING));
        }
        if let Some(e) = &self.error {
            bars.push(
                notice::message(Kind::Error, e.clone())
                    .text_color(theme::ERROR)
                    .child(close("open-error-close", cx, |v| v.error = None)),
            );
        }
        let Some(o) = self.open.as_ref() else {
            return bars;
        };
        let ext = o.save.external();
        if let Some(m) = ext.message() {
            // 選べるのが1つならそのまま、2つ以上はダイアログで選ぶ。
            let choices = external_change::choices(ext);
            let action = match choices.as_slice() {
                [(c, label)] => {
                    let c = *c;
                    notice::action("ext-one", label, APP)
                        .on_click(cx.listener(move |v, _, w, cx| v.choose(c, w, cx)))
                }
                _ => {
                    notice::action("ext-pick", "選ぶ…", APP).on_click(cx.listener(|v, _, _, cx| {
                        v.show_external = true;
                        cx.notify();
                    }))
                }
            };
            bars.push(notice::message(Kind::Warn, m).child(action));
        }
        if let Some(m) = &o.message {
            bars.push(
                notice::message(Kind::Error, m.clone())
                    .text_color(theme::ERROR)
                    .child(close("msg-close", cx, |v| {
                        if let Some(o) = v.open.as_mut() {
                            o.message = None;
                        }
                    })),
            );
        }
        if let Some(p) = o.input.protection() {
            let what = match p.kind {
                ProtectionKind::ReadOnly => "読み取り専用",
                ProtectionKind::Comments => "コメントだけ付けられます",
                ProtectionKind::Tracked => "変更は必ず履歴に残ります",
                ProtectionKind::Forms => "入力欄の記入だけできます",
            };
            let mut bar = notice::message(
                Kind::Warn,
                format!("この文書は編集が制限されています（{what}）"),
            );
            // パスワード付きは確かめられないので解除のボタンを出さない。
            if !p.password {
                bar = bar.child(notice::action("unprotect", "制限を解除", APP).on_click(
                    cx.listener(|v, _, _, cx| {
                        if let Some(o) = v.open.as_mut() {
                            o.input.unprotect();
                            cx.notify();
                        }
                    }),
                ));
            }
            bars.push(bar);
        }
        if let Some(summary) = o.notices.summary().filter(|_| !o.notices_hidden) {
            let more = notice::action("notices-more", "詳しく", APP).on_click(cx.listener(
                |v, _, _, cx| {
                    v.show_notices = true;
                    cx.notify();
                },
            ));
            bars.push(
                notice::message(Kind::Warn, summary)
                    .child(more)
                    .child(close("notices-close", cx, |v| {
                        if let Some(o) = v.open.as_mut() {
                            o.notices_hidden = true;
                        }
                    })),
            );
        }
        bars
    }
}
