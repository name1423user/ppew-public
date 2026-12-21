//! ファイル全体を書き換えた操作（ページ操作・文字の編集・OCR・署名）の ⌘Z / ⌘⇧Z（AC-023、D-139）。
//! 前後のバイト列は `ppew_pdfcore::snapshot::FileHistory` が持つ（`PdfApp::rebase` で記録）。
//! 戻す・やり直すは、その版でファイルを書き直す（一時ファイル経由・変更前は控えに残す）。
// mutants: untested — GPUI の Window・Context が要る配線（鎖と署名の判定は pdfcore でテスト済み）。手動確認待ち

use std::sync::Arc;

use gpui::{Context, Window};
use ppew_pdfcore::load::Limits;
use ppew_pdfcore::snapshot::step_breaks_signature;

use crate::page_list::{SIGNED_TITLE, commit};
use crate::{PdfApp, State, page_view};

const SIGNED_UNDO_DETAIL: &str = "続けると、いまの署名は確認できなくなる（消える）ことがあります。変更前のファイルは控えに残します。";
const UNDONE_TEXT: &str = "元に戻しました（変更前は控えに残しています）";
const REDONE_TEXT: &str = "やり直しました（変更前は控えに残しています）";
const BROKEN_TEXT: &str = "この版を開けなかったので、戻せませんでした。ファイルは変えていません";

impl PdfApp {
    /// ⌘Z / ⌘⇧Z。注釈・記入の履歴を先に使い、無ければファイル全体の操作を戻す。
    pub(crate) fn history_step(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let annot = if redo {
            self.annot.history.can_redo()
        } else {
            self.annot.history.can_undo()
        };
        if annot || self.file_hist.peek(redo).is_none() {
            return self.annot_edit(cx, |a, m| {
                if redo {
                    a.redo(m);
                } else {
                    a.undo(m);
                }
            });
        }
        self.file_step(redo, window, cx);
    }

    fn file_step(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.page_ready(cx) else {
            return;
        };
        let Some(current) = self.base.clone() else {
            return;
        };
        let Some(target) = (if redo {
            self.file_hist.redo()
        } else {
            self.file_hist.undo()
        }) else {
            return;
        };
        let backup = !self.backed_up;
        let pw = self.password.clone();
        let page = match &self.state {
            State::Ready(v) => v.current,
            _ => 0,
        };
        self.saving = true;
        self.error = None;
        self.annot.status = Some("保存しています…");
        cx.spawn_in(window, async move |this, cx| {
            let (cur, tgt, pw2) = (Arc::clone(&current), Arc::clone(&target), pw.clone());
            let prep = cx
                .background_executor()
                .spawn(async move {
                    let signed = step_breaks_signature(
                        &cur,
                        pw2.as_ref().map(|p| p.as_str()),
                        &Limits::default(),
                    )
                    .map_err(|_| BROKEN_TEXT)?;
                    // 開けない版は書かない。
                    let doc = match pw2 {
                        Some(p) => page_view::document_with_password(tgt, p).ok(),
                        None => page_view::document(tgt).ok(),
                    };
                    Ok::<_, &'static str>((signed, doc.ok_or(BROKEN_TEXT)?))
                })
                .await;
            let (signed, doc) = match prep {
                Ok(x) => x,
                Err(t) => {
                    let _ = this.update(cx, |app, cx| app.file_step_failed(redo, Some(t), cx));
                    return;
                }
            };
            if signed {
                let answer = this.update_in(cx, |_, window, cx| {
                    window.prompt(
                        gpui::PromptLevel::Warning,
                        SIGNED_TITLE,
                        Some(SIGNED_UNDO_DETAIL),
                        &[
                            gpui::PromptButton::ok("続ける"),
                            gpui::PromptButton::cancel("キャンセル"),
                        ],
                        cx,
                    )
                });
                let go = match answer {
                    Ok(a) => a.await == Ok(0),
                    Err(_) => false,
                };
                if !go {
                    let _ = this.update(cx, |app, cx| app.file_step_failed(redo, None, cx));
                    return;
                }
            }
            let r = cx
                .background_executor()
                .spawn(async move { commit(&path, &current, &target, backup) })
                .await;
            let _ = this.update(cx, |app, cx| match r {
                Ok(()) => {
                    // `rebase` に、この書き込みを新しい操作として記録させない。
                    app.file_stepping = true;
                    app.page_done(Ok(Some(doc)), page, cx);
                    app.annot.status = Some(if redo { REDONE_TEXT } else { UNDONE_TEXT });
                    cx.notify();
                }
                Err(t) => app.file_step_failed(redo, Some(t), cx),
            });
        })
        .detach();
        cx.notify();
    }

    /// 書けなかった・やめた: 鎖を元の位置に戻す。
    fn file_step_failed(&mut self, redo: bool, why: Option<&'static str>, cx: &mut Context<Self>) {
        if redo {
            self.file_hist.undo();
        } else {
            self.file_hist.redo();
        }
        self.saving = false;
        self.annot.status = None;
        self.error = why;
        cx.notify();
    }
}
