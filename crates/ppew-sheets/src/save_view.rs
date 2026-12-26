//! 保存・自動保存・控え・外での変更（PLAN M5-T02、AC-025・AC-028）の画面側の配線。
//!
//! 決まり（いつ保存するか・文言・控え・差し替え）は `autosave`（と共用の `ppew_ui::files`）でテスト済み。
//! ここは GPUI の裏の仕事・タイマー・通知バーに渡すだけ。
//!
//! 上書き保存（自動保存・⌘S）と別名保存は、画面のスレッドでは本の写し（`Workbook::save_copy`）と行の高さだけを作り、
//! バイト列を作る・書く・写しを捨てるのは裏で（`csv_open::SaveJob`。SH-M5-4e3・D-090）。
//! 新しい表の初めての保存も同じく裏で（`save_as_job`）。終了の直前（flush_on_quit）だけは今のスレッドで作る（写しを作らない）。

use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui::{App, Context, SharedString, Window, prelude::*};
use ppew_ui::button;
use ppew_ui::dialog::dialog;

use crate::autosave::{self as au, CloseAction, CloseChoice, OpenFile, Saved, Stamp};
use crate::csv_open;
use crate::{Phase, SheetsApp, theme};
use ppew_ui::notice;

/// 何のために今の本から離れるか（⌘Q は閉じ終えたら次のウィンドウへ進む）。
#[derive(Debug, Clone)]
pub(crate) enum Intent {
    Window,
    Quit,
    /// 別のファイルを開く（⌘O）・外の版を読み直す。行き先は頼まれた時に決める
    /// （途中で別名で保存して `OpenFile::path` が変わっても、読み直すのは元の場所）。
    Open {
        path: PathBuf,
        opts: ppew_sml::CsvOptions,
        reload: bool,
    },
}

impl Intent {
    fn leave(&self) -> au::Leave {
        match self {
            Intent::Window => au::Leave::Window,
            Intent::Quit => au::Leave::Quit,
            Intent::Open { reload: false, .. } => au::Leave::Open,
            Intent::Open { reload: true, .. } => au::Leave::Reload,
        }
    }
}

/// ⌘Q・メニューの「終了」: ウィンドウを順に閉じる。保存・待つ・聞くが要るウィンドウで止まり、
/// そこが閉じ終えたら続きを呼ぶ。最後のウィンドウが閉じると on_window_closed が終了する。
// mutants: untested — GPUI のウィンドウの一覧と update の配線。閉じてよいかは Autosave::on_close（autosave_close_*）でテスト済み
pub(crate) fn quit_all(cx: &mut App) {
    ppew_ui::about::close(cx);
    let windows = cx.windows();
    if windows.is_empty() {
        cx.quit();
        return;
    }
    for w in windows {
        let Some(h) = w.downcast::<SheetsApp>() else {
            continue;
        };
        let closed = h.update(cx, |v, window, cx| {
            let now = v.request_close(Intent::Quit, window, cx);
            if now {
                window.remove_window();
            }
            now
        });
        if matches!(closed, Ok(false)) {
            return;
        }
    }
}

/// ⌘W・メニューの「閉じる」（`remove_window` は閉じるボタンの確認を通らないので、ここで同じ確認をする）。
// mutants: untested — GPUI のウィンドウの配線。閉じてよいかは Autosave::on_close（autosave_close_*）でテスト済み
pub(crate) fn close_active(cx: &mut App) {
    let Some(h) = cx.active_window().and_then(|w| w.downcast::<SheetsApp>()) else {
        return;
    };
    let _ = h.update(cx, |v, window, cx| {
        if v.request_close(Intent::Window, window, cx) {
            window.remove_window();
        }
    });
}

/// 離れる途中を終える: ウィンドウを閉じ、⌘Q なら次のウィンドウへ進む（最後なら on_window_closed が終了する）。
/// 開く・読み直すなら、同じウィンドウで開く。
// mutants: untested — GPUI のウィンドウの配線
fn finish_close(intent: Intent, handle: gpui::AnyWindowHandle, cx: &mut App) {
    if let Intent::Open { path, opts, .. } = intent {
        if let Some(h) = handle.downcast::<SheetsApp>() {
            let _ = h.update(cx, |v, window, cx| {
                v.open_with(path, opts, None, window, cx)
            });
        }
        return;
    }
    let _ = handle.update(cx, |_, window, _| window.remove_window());
    if matches!(intent, Intent::Quit) && !cx.windows().is_empty() {
        quit_all(cx);
    }
}

impl SheetsApp {
    /// 閉じるボタン（OS が閉じる前に聞く）と、終了の直前（取り消せない。最後の手段）の配線。
    // mutants: untested — GPUI の on_window_should_close・on_app_quit の配線。決まりは autosave_close_* でテスト済み
    pub(crate) fn watch_close(window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |v, cx| v.request_close(Intent::Window, window, cx))
                .unwrap_or(true)
        });
        cx.on_app_quit(|v, _| {
            v.flush_on_quit();
            async {}
        })
        .detach();
    }

    /// 閉じる・終了・開く・読み直すの頼み。いま離れてよいなら真（閉じる・開くのは呼ぶ側）。だめなら保存・待つ・聞くを始め、
    /// 済んだら自分で閉じる・開く。途中に重ねて頼まれたら（問いを二重に出すと GPUI が止まる）強い方を残して待たせる。
    // mutants: untested — 状態の受け渡しだけ。何をするかは Autosave::on_close・Leave（autosave_close_*・autosave_leave_*）でテスト済み
    pub(crate) fn request_close(
        &mut self,
        intent: Intent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // 打ちかけのセル・欄は先に当てる。当てられない（直しや答えが要る）ならそのまま残る。
        if let Phase::Ready(b) = &mut self.phase
            && !b.settle()
        {
            cx.notify();
            return false;
        }
        if let Some((pending, _)) = &mut self.closing {
            if intent.leave().wins_over(pending.leave()) {
                *pending = intent;
            }
            let leave = pending.leave();
            let action = leave.action(self.close_action());
            self.note_saving(&action, cx);
            return false;
        }
        if intent.leave().action(self.close_action()) == CloseAction::Close {
            return true;
        }
        self.closing = Some((intent, window.window_handle()));
        self.resume_close(cx);
        false
    }

    /// 別のファイルを開く・読み直す。書いていない編集があれば、書いてから・聞いてから開く。
    // mutants: untested — request_close と open_with に渡すだけ
    pub(crate) fn open_after_leave(
        &mut self,
        path: PathBuf,
        opts: ppew_sml::CsvOptions,
        reload: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_open_unsaved(cx) {
            return;
        }
        let intent = Intent::Open {
            path: path.clone(),
            opts,
            reload,
        };
        if self.request_close(intent, window, cx) {
            self.open_with(path, opts, None, window, cx);
        }
    }

    /// 新しい表に書いていない編集があれば、開くのを断って知らせる（保存先が無いので書いてから開けない。編集は消さない）。
    // mutants: untested — 通知の欄に入れるだけ。断るかは Book::unsaved_new（new_book_unsaved）でテスト済み
    pub(crate) fn refuse_open_unsaved(&mut self, cx: &mut Context<Self>) -> bool {
        let Phase::Ready(b) = &mut self.phase else {
            return false;
        };
        // 打ちかけも編集に数える（先に当ててから、断るかを決める）。
        if !b.settle() {
            cx.notify();
            return true;
        }
        if !b.unsaved_new() {
            return false;
        }
        b.notice = Some(au::MSG_OPEN_UNSAVED.into());
        cx.notify();
        true
    }

    /// 閉じる・開くのを待つ間の Esc: 離れるのをやめる（書いている保存はそのまま続ける）。やめたら真。
    // mutants: untested — 欄を空けて通知を消すだけ。Esc を拾うのは key_down の配線
    pub(crate) fn cancel_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.closing.take().is_none() {
            return false;
        }
        self.close_ask = None;
        if let Phase::Ready(b) = &mut self.phase
            && b.notice.as_deref() == Some(au::MSG_SAVING_FIRST)
        {
            b.notice = None;
        }
        cx.notify();
        true
    }

    /// 書き終えるのを待つ間は「保存中…」を出し、聞く・離れるときは消す。
    // mutants: untested — 通知の欄に入れるだけ。出す条件は saving_notice（autosave_leave_saving_notice）でテスト済み
    fn note_saving(&mut self, action: &CloseAction, cx: &mut Context<Self>) {
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        match au::saving_notice(action) {
            Some(m) => b.notice = Some(m.into()),
            None if b.notice.as_deref() == Some(au::MSG_SAVING_FIRST) => b.notice = None,
            None => {}
        }
        cx.notify();
    }

    // mutants: untested — Phase から取り出して OpenFile::on_close に渡すだけ
    fn close_action(&mut self) -> CloseAction {
        match &mut self.phase {
            Phase::Ready(b) => {
                let edits = b.edits;
                let action = match b.file.as_mut() {
                    Some(f) => match f.on_close(edits, Instant::now()) {
                        // 外で消された表は、編集していなくてもここにしか無いので聞く（控えも消さない）。
                        CloseAction::Close if au::Stamp::read(&f.path).is_none() => {
                            return CloseAction::Ask(ppew_ui::files::MSG_MISSING.into());
                        }
                        action => action,
                    },
                    // 新しい表は編集があれば聞く（--demo は保存する中身が無いのでそのまま閉じる）。
                    None => au::without_file(b.unsaved_new(), b.saving_new),
                };
                // 本体に全部書けていれば、閉じる前に控えを消す。
                b.prune_draft();
                // CSV は書けていても、残らない変更があるなら黙って離れない。
                if action == CloseAction::Close && b.doc.as_ref().is_some_and(|d| d.csv_drops()) {
                    CloseAction::Ask(au::MSG_CSV_DROPS.into())
                } else {
                    action
                }
            }
            _ => CloseAction::Close,
        }
    }

    /// 閉じる途中なら、保存・控えが済んだところで決め直す（閉じる・もう一度書く・待つ・聞く）。
    // mutants: untested — cx.defer とウィンドウの配線。何をするかは Autosave::on_close（autosave_close_*）でテスト済み
    pub(crate) fn resume_close(&mut self, cx: &mut Context<Self>) {
        let Some((intent, handle)) = self.closing.clone() else {
            return;
        };
        let leave = intent.leave();
        let action = leave.action(self.close_action());
        self.note_saving(&action, cx);
        self.close_ask = None;
        match action {
            CloseAction::Wait => {}
            CloseAction::Save => self.save_now(cx),
            CloseAction::Close => {
                self.closing = None;
                cx.defer(move |cx| finish_close(intent, handle, cx));
            }
            CloseAction::Ask(why) => {
                let this = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |v, cx| v.ask_close(why.to_string(), window, cx));
                    });
                });
            }
        }
    }

    /// 書けない本から離れる前に聞く（別名で保存 / 保存せずに閉じる・開く・読み直す / やめる）。
    // mutants: untested — 状態と焦点の配線。文言は Leave::prompt でテスト済み
    fn ask_close(&mut self, why: String, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        if let Phase::Ready(b) = &mut self.phase {
            b.palette = None;
        }
        self.close_ask = Some(why);
        // Return が主なボタンに効くように、始めの焦点を置く。
        window.focus(&self.primary_focus, cx);
        cx.notify();
    }

    /// 閉じる前の問いの画面。Esc・「やめる」は閉じない（捨てる側は押したときだけ）。
    // mutants: untested — GPUI の要素とクリックの配線。答えの意味は close_answer（window_tests）でテスト済み
    pub(crate) fn close_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::Deferred> {
        let why = self.close_ask.clone()?;
        let (intent, _) = self.closing.as_ref()?;
        let (head, [save_as, discard, cancel]) = intent.leave().prompt();
        let answer = |a: CloseChoice| {
            cx.listener(move |v: &mut Self, _: &gpui::ClickEvent, window, cx| {
                v.close_answer(a, window, cx)
            })
        };
        let buttons = [
            button::normal("close-cancel", cancel, theme::SHEETS)
                .on_click(answer(CloseChoice::Cancel)),
            button::normal("close-discard", discard, theme::SHEETS)
                .on_click(answer(CloseChoice::Discard)),
            button::primary("close-save-as", save_as, theme::SHEETS)
                .track_focus(&self.primary_focus)
                .on_click(answer(CloseChoice::SaveAs)),
        ];
        let esc = cx.listener(|v: &mut Self, _: &(), window, cx| {
            v.close_answer(CloseChoice::Cancel, window, cx)
        });
        Some(dialog(&self.over, head, why, buttons, esc))
    }

    // mutants: untested — 保存先の選択画面・cx.defer の配線
    fn close_answer(&mut self, answer: CloseChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.close_ask = None;
        window.focus(&self.focus, cx);
        match answer {
            // 閉じる途中のまま。書けたら resume_close が閉じる。取り消し・失敗なら閉じない。
            CloseChoice::SaveAs => self.save_as(window, cx),
            CloseChoice::Discard => {
                if let Some((intent, handle)) = self.closing.take() {
                    self.autosave_task = None;
                    self.draft_task = None;
                    if let Phase::Ready(b) = &mut self.phase {
                        b.discard_draft();
                        // 描き直し・終了の直前にもう一度書かない。
                        b.discarded = true;
                    }
                    cx.defer(move |cx| finish_close(intent, handle, cx));
                }
            }
            CloseChoice::Cancel => self.closing = None,
        }
        cx.notify();
    }

    /// 終了の直前（Dock の「終了」・ログアウトなど、⌘Q を通らない終了。取り消せない）: 書ける編集だけ
    /// 今ここで書く（GPUI は返した future を 200ms しか待たないので、書き込みはこの中で済ませる）。
    // mutants: untested — 終了の直前にだけ呼ばれる。作る・書くは autosave_atomic_saves_edit_to_file でテスト済み
    pub(crate) fn flush_on_quit(&mut self) {
        // 聞けない終了: 当てられる打ちかけだけ当てる。
        if let Phase::Ready(b) = &mut self.phase {
            b.settle();
        }
        let action = self.close_action();
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        if b.discarded {
            return;
        }
        let Some(doc) = b.doc.as_ref() else {
            return;
        };
        let written = match (b.file.as_ref(), action) {
            // 保存先の無い新しい表。
            (None, CloseAction::Close) => return,
            (None, _) => false,
            (Some(f), action) => {
                match action {
                    // 裏で上書き保存している最中に後の編集がある: 今のスレッドでもう一度書く。裏の保存が先に差し替えていたら
                    // 外での変更と区別できないので書かない（退避する）。こちらが先なら裏の保存が書くのをやめる。
                    // shortcut: 裏の保存が形を確かめてから差し替えるまでの間にこちらが書くと、古い版で上書きされうる。裏の仕事を待つ手段が要るなら直す。
                    _ if f.autosave.quit_rewrite() => true,
                    CloseAction::Save => true,
                    // 前の保存が失敗しただけなら、取り消せない終了なのでもう一度だけ書いてみる。
                    CloseAction::Ask(_) if f.autosave.manual_allowed().is_ok() => true,
                    // 控えを作っている最中・別名保存の最中・書けない本は元の場所に書かない（退避する）。
                    CloseAction::Wait | CloseAction::Ask(_) => false,
                    CloseAction::Close => return,
                }
            }
            .then(|| {
                csv_open::save_bytes(doc).and_then(|bytes| {
                    au::write(&f.path, f.watcher.known(), au::Existing::Opened, &bytes)
                })
            })
            .is_some_and(|r| matches!(r, Ok(Saved::Done(_)))),
        };
        // 本体に全部は書けなければ、控えに書く（次の起動の画面に出る）。
        if written && !doc.csv_drops() {
            b.discard_draft();
            return;
        }
        let current = b.draft.as_ref().is_some_and(|d| d.1 == Some(b.edits));
        let fresh = (!current).then(|| csv_open::draft_job(doc).and_then(csv_open::SaveJob::run));
        let edits = b.edits;
        let drafted = self.drafts_dir.as_deref().is_some_and(|dir| match fresh {
            Some(Ok(bytes)) => b.write_draft(dir, &bytes, edits).is_ok(),
            Some(Err(_)) => false,
            None => true,
        });
        let Some(doc) = b.doc.as_ref() else {
            return;
        };
        // 控えにも書けなければ、別のファイルに退避する。
        if !drafted && let Err(e) = recover(doc, b.file.as_ref().map(|f| f.path.as_path())) {
            eprintln!("終了の前に保存できませんでした: {e}");
        }
    }

    // mutants: untested — Phase から取り出すだけ
    fn file_mut(&mut self) -> Option<&mut OpenFile> {
        match &mut self.phase {
            Phase::Ready(b) => b.file.as_mut(),
            _ => None,
        }
    }

    /// 開いた直後: 開いた時点の控えを裏で作り（できるまで上書きしない）、見張りを始める。
    // mutants: untested — cx.spawn と裏の仕事の受け渡し。控えの作り方は autosave_atomic_backups_keep_ten、止め方は autosave_atomic_waits_for_backup_and_stops_on_failure でテスト済み
    pub(crate) fn file_opened(&mut self, cx: &mut Context<Self>) {
        self.start_watch(cx);
        let Some(f) = self.file_mut() else {
            return;
        };
        if f.autosave.refused().is_some() {
            return; // .xls・切れた／置き換えた CSV は上書きしないので控えは要らない。
        }
        let path = f.path.clone();
        let dir = self.backups.clone();
        cx.spawn(async move |this, cx| {
            let src = path.clone();
            let ok = cx
                .background_executor()
                .spawn(async move { au::make_backup(dir.as_deref(), &src) })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Some(f) = v.file_mut().filter(|f| f.path == path) else {
                    return;
                };
                f.autosave.backup_done(ok);
                if !ok && let Phase::Ready(b) = &mut v.phase {
                    b.notice = Some(notice::text(au::MSG_NO_BACKUP, true));
                }
                v.schedule_autosave(cx);
                v.resume_close(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// 描くたびに: 編集が増えていたら「手が止まってから2秒」を数え直す（編集の入口が多いので、ここで1か所にまとめる）。
    // mutants: untested — 描画の中の配線。数え方は OpenFile::sync_edits（autosave_atomic_edits_counted）でテスト済み
    pub(crate) fn sync_edits(&mut self, cx: &mut Context<Self>) {
        let edited = match &mut self.phase {
            Phase::Ready(b) => {
                let edits = b.edits;
                b.file
                    .as_mut()
                    .is_some_and(|f| f.sync_edits(edits, Instant::now()))
            }
            _ => false,
        };
        if edited {
            self.schedule_autosave(cx);
        }
        self.sync_draft(cx);
    }

    /// 次の自動保存を予約する（前の予約は捨てる）。閲覧モード中・止めている間は予約しない（AC-035）。
    // mutants: untested — タイマーと cx.spawn の配線。待つ時間は Autosave::wait（autosave_atomic_waits_two_seconds）でテスト済み
    pub(crate) fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        // 本体に書けない間は控えへ（使う人のファイルではないので閲覧モードでも書く）。
        self.sync_draft(cx);
        let wait = match &self.phase {
            Phase::Ready(b) if !b.reader => b
                .file
                .as_ref()
                .and_then(|f| f.autosave.wait(Instant::now())),
            _ => None,
        };
        self.autosave_task = wait.map(|wait| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |v, cx| {
                    let due = matches!(&v.phase, Phase::Ready(b)
                        if !b.reader && b.file.as_ref().is_some_and(|f| f.autosave.due(Instant::now())));
                    if due {
                        v.save_now(cx);
                    } else {
                        v.schedule_autosave(cx);
                    }
                });
            })
        });
    }

    /// 要らなくなった控えは消し、要るなら手が止まって `DELAY` 経ってから書く（バイト列は裏で作り、置くのは
    /// 画面のスレッド。消した後に裏から書き戻さない）。描くたびと、保存・見張りの後に呼ぶ。
    // mutants: untested — タイマーと cx.spawn の配線。書く・消す・戻すは window_tests の draft_* でテスト済み
    fn sync_draft(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        b.prune_draft();
        if self.drafts_dir.is_none() || !b.draft_pending() || b.draft_seen == Some(b.edits) {
            return;
        }
        b.draft_seen = Some(b.edits);
        self.draft_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(au::DELAY).await;
            let Ok(Some((job, edits))) = this.update(cx, |v, _| {
                let Phase::Ready(b) = &mut v.phase else {
                    return None;
                };
                if !b.draft_pending() {
                    // また要るようになったら予約し直す。
                    b.draft_seen = None;
                    return None;
                }
                b.doc
                    .as_ref()
                    .map(|doc| (csv_open::draft_job(doc), b.edits))
            }) else {
                return;
            };
            let built = match job {
                Ok(job) => {
                    cx.background_executor()
                        .spawn(async move { job.run() })
                        .await
                }
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |v, cx| {
                let (Some(dir), Phase::Ready(b)) = (v.drafts_dir.as_deref(), &mut v.phase) else {
                    return;
                };
                if !b.draft_pending() {
                    return;
                }
                let result = match built {
                    Ok(bytes) => b.write_draft(dir, &bytes, edits).map_err(|e| e.to_string()),
                    Err(e) => Err(au::classify(&e).message),
                };
                if let Err(e) = result {
                    b.notice = Some(format!("控えを作れませんでした（{e}）"));
                    cx.notify();
                }
            });
        }));
    }

    /// 今の表を開いたファイルへ保存する（写しはここで作り、バイト列を作る・書く・差し替えるは裏で）。
    /// 保存中なら何もしない（書き終えたら schedule_autosave・resume_close が残りの編集を書く）。
    // mutants: untested — cx.spawn と裏の仕事の受け渡し。作る・書く・失敗の扱いは autosave_atomic_*・autosave_job_*・external_change_* でテスト済み
    fn save_now(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        let (Some(doc), Some(f)) = (b.doc.as_ref(), b.file.as_mut()) else {
            return;
        };
        let Some(token) = f.autosave.begin() else {
            return;
        };
        let job = match csv_open::save_job(doc) {
            Ok(job) => job,
            Err(e) => {
                f.autosave.finished(token, Err(au::classify(&e)));
                self.resume_close(cx);
                cx.notify();
                return;
            }
        };
        let (path, known) = (f.path.clone(), f.watcher.known());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let target = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let bytes = job.run()?;
                    au::write(&target, known, au::Existing::Opened, &bytes)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Phase::Ready(b) = &mut v.phase else {
                    return;
                };
                let Some(f) = b.file.as_mut().filter(|f| f.path == path) else {
                    return;
                };
                match result {
                    Ok(Saved::Done(stamp)) => {
                        f.saved(stamp);
                        f.autosave.finished(token, Ok(()));
                    }
                    Ok(Saved::External(now)) => {
                        f.autosave.cancelled();
                        f.check(now);
                    }
                    // 理由は「保存されていません」の帯が出し続ける（unsaved_bar）。
                    Err(e) => {
                        f.autosave.finished(token, Err(au::classify(&e)));
                    }
                }
                v.schedule_autosave(cx);
                v.resume_close(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// ⌘S / Ctrl+S・コマンド検索の「保存」。保存先の無い新しい表は別名保存へ。
    // mutants: untested — save_new と save_manual に振り分けるだけ
    pub(crate) fn save_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.phase {
            Phase::Ready(b) if b.saving_new => {
                b.notice = Some(au::MSG_SAVING_MANUAL.into());
                cx.notify();
            }
            Phase::Ready(b) if b.file.is_none() && b.doc.is_some() => self.save_new(window, cx),
            _ => self.save_manual(cx),
        }
    }

    /// 新しい表を保存する: 保存先を選んで新しい .xlsx で書き、書けたらそのファイルを開いた本にする
    /// （控え・見張り・自動保存が始まる）。取り消し・失敗なら閉じる途中もやめる（編集は残っている）。
    // mutants: untested — 保存先の選択画面（prompt_for_new_path）と cx.spawn_in の受け渡し。バイト列と拡張子は csv_open::save_as_job（autosave_job_same_bytes_as_now）・save_as_path、保存中に閉じると待つのは without_file（autosave_new_book_saved_is_clean）、書けた後の本は OpenFile::new（csv_open_new_book_saves_and_reopens・autosave_new_book_saved_is_clean）でテスト済み
    fn save_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_save_as(cx) {
            return;
        }
        let name = format!("{}.xlsx", au::UNTITLED);
        let rx = cx.prompt_for_new_path(&crate::home_dir(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let path = match rx.await {
                Ok(Ok(Some(p))) => p,
                other => {
                    let _ = this.update(cx, |v, cx| {
                        v.closing = None;
                        if let Ok(Err(e)) = other {
                            v.dialog_failed(&format!("{e:#}"), cx);
                        }
                    });
                    return;
                }
            };
            let chosen = path.clone();
            let Ok(Some((job, path, edits))) = this.update(cx, |v, cx| {
                if v.refuse_save_as(cx) {
                    return None;
                }
                let job = v.new_save_job(path.clone());
                if let Phase::Ready(b) = &mut v.phase {
                    match &job {
                        Ok(Some(_)) => b.saving_new = true,
                        Ok(None) => {}
                        Err(msg) => {
                            b.save_error = Some(msg.clone());
                            v.closing = None;
                        }
                    }
                }
                cx.notify();
                job.ok().flatten()
            }) else {
                return;
            };
            let target = path.clone();
            // 選んだ名前のままなら、選択画面で上書きを確かめ済み。
            let renamed = chosen != path;
            let Ok(backups) = this.update(cx, |v, _| v.backups.clone()) else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    let bytes = job.run()?;
                    au::write_chosen(backups.as_deref(), &chosen, &target, &bytes)
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                let Phase::Ready(b) = &mut v.phase else {
                    return;
                };
                b.saving_new = false;
                match result {
                    Ok(Saved::Done(stamp)) if b.file.is_none() => {
                        b.file = Some(OpenFile::saved_new(path.clone(), stamp, edits));
                        b.save_error = None;
                        window.set_window_title(&csv_open::title(&path));
                        v.file_opened(cx);
                        v.resume_close(cx);
                    }
                    // 書いている間に別の保存で保存先が決まった（その保存が本体）。
                    Ok(Saved::Done(_)) => v.resume_close(cx),
                    Ok(Saved::External(_)) => {
                        b.save_error = Some(if renamed {
                            au::msg_exists(&path)
                        } else {
                            au::MSG_FAILED.into()
                        });
                        v.closing = None;
                    }
                    Err(e) => {
                        b.save_error = Some(au::classify(&e).message);
                        v.closing = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 新しい表を裏で書く材料・保存先（拡張子は .xlsx）・その時点の編集の回数。もう保存先があれば None。
    // mutants: untested — Phase から取り出して csv_open に渡すだけ
    fn new_save_job(
        &self,
        path: PathBuf,
    ) -> Result<Option<(csv_open::SaveJob, PathBuf, u64)>, String> {
        let Phase::Ready(b) = &self.phase else {
            return Ok(None);
        };
        let (Some(doc), None) = (b.doc.as_ref(), b.file.as_ref()) else {
            return Ok(None);
        };
        let job = csv_open::save_as_job(doc).map_err(|e| au::classify(&e).message)?;
        Ok(Some((job, csv_open::save_as_path(doc, path), b.edits)))
    }

    /// 保存中の「別名で保存」は保存先の画面を出す前に断る（重ねて書かない。書き終えてから選び直してもらう）。断ったら真。
    // mutants: untested — 通知の欄に入れるだけ。文言は MSG_SAVING_SAVE_AS
    fn refuse_save_as(&mut self, cx: &mut Context<Self>) -> bool {
        let Phase::Ready(b) = &mut self.phase else {
            return false;
        };
        if !b.saving_new && !b.file.as_ref().is_some_and(|f| f.autosave.saving()) {
            return false;
        }
        b.notice = Some(au::MSG_SAVING_SAVE_AS.into());
        cx.notify();
        true
    }

    /// ⌘S / Ctrl+S・コマンド検索の「保存」（保存先のある本）。
    // mutants: untested — 通知と cx.notify の配線。してよいかは Autosave::manual_allowed でテスト済み
    pub(crate) fn save_manual(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        let Some(f) = b.file.as_ref() else {
            return;
        };
        if let Err(why) = f.autosave.manual_allowed() {
            b.notice = Some(why.to_string());
        } else {
            self.save_now(cx);
            return;
        }
        cx.notify();
    }

    /// 別名で保存する（.xlsx・.xlsm。.xls・.csv から開いた本は新しい .xlsx。D-061）。保存先を今のファイルにして編集を続ける（開いた時のバイト列はそのまま。D-015）。
    // mutants: untested — 保存先の選択画面（prompt_for_new_path）と cx.spawn_in の受け渡し。名前の決め方は xlsx_path・copy_name、書き方は autosave_atomic_saves_edit_to_file、同じ場所の判定は same_file（external_change_save_as_same_place）でテスト済み
    fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_save_as(cx) {
            return;
        }
        let Phase::Ready(b) = &self.phase else {
            return;
        };
        let (Some(doc), Some(f)) = (b.doc.as_ref(), b.file.as_ref()) else {
            // 保存先の無い新しい表（閉じる前の問いの「別名で保存」もここ）。
            self.save_new(window, cx);
            return;
        };
        let dir = f.path.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = csv_open::copy_name(doc, &f.path);
        let orig = f.path.clone();
        let rx = cx.prompt_for_new_path(&dir, name.as_deref());
        cx.spawn_in(window, async move |this, cx| {
            let path = match rx.await {
                Ok(Ok(Some(p))) => p,
                other => {
                    // 取り消した: 閉じる途中なら閉じるのもやめる（編集は残っている）。
                    let _ = this.update(cx, |v, cx| {
                        v.closing = None;
                        if let Ok(Err(e)) = other {
                            v.dialog_failed(&format!("{e:#}"), cx);
                        }
                    });
                    return;
                }
            };
            // 元のファイルと同じ場所を選んだ: 「このまま上書き」と同じ流れ（外の版を控えに取ってから書く）。
            // 外で変わっていなければふつうの保存。上書きしない本なら保存の側が断る。
            let picked = path.clone();
            let Ok(Some(chosen)) = this.update(cx, |v, _| match &v.phase {
                Phase::Ready(b) => b
                    .doc
                    .as_ref()
                    .map(|d| csv_open::save_as_path(d, path.clone())),
                _ => None,
            }) else {
                return;
            };
            let o = orig.clone();
            let same = cx
                .background_executor()
                .spawn(async move { au::same_file(&o, &chosen) })
                .await;
            if same {
                let _ = this.update(cx, |v, cx| {
                    let Phase::Ready(b) = &v.phase else {
                        return;
                    };
                    let Some(f) = b.file.as_ref().filter(|f| f.path == orig) else {
                        return;
                    };
                    // 閲覧モードでは上書きしない（帯・コマンド検索の「このまま上書き」と同じ）。
                    if !b.reader && !f.autosave.saving() && f.can_overwrite() {
                        v.overwrite(cx);
                    } else {
                        v.save_manual(cx);
                        // 断られた（書き始めなかった）ら、閉じる途中でも閉じない（編集は残っている）。
                        if !v.file_mut().is_some_and(|f| f.autosave.saving()) {
                            v.closing = None;
                        }
                    }
                });
                return;
            }
            let Ok(Some((token, job, path))) = this.update(cx, |v, cx| {
                let Phase::Ready(b) = &mut v.phase else {
                    return None;
                };
                let (Some(doc), Some(f)) = (b.doc.as_ref(), b.file.as_mut()) else {
                    return None;
                };
                if f.autosave.saving() {
                    b.notice = Some(au::MSG_SAVING_SAVE_AS.into());
                    v.closing = None;
                    cx.notify();
                    return None;
                }
                // .xls・.csv から開いた本は .xlsx で書くので、選んだ名前の拡張子も .xlsx にする。
                let path = csv_open::save_as_path(doc, path);
                let token = f.autosave.begin_as()?;
                match csv_open::save_as_job(doc) {
                    Ok(job) => Some((token, job, path)),
                    Err(e) => {
                        f.autosave.finished(token, Err(au::classify(&e)));
                        v.closing = None;
                        cx.notify();
                        None
                    }
                }
            }) else {
                return;
            };
            let target = path.clone();
            // 選んだ名前のままなら、選択画面で上書きを確かめ済み。
            let renamed = picked != path;
            let Ok(backups) = this.update(cx, |v, _| v.backups.clone()) else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    let bytes = job.run()?;
                    au::write_chosen(backups.as_deref(), &picked, &target, &bytes)
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                let Phase::Ready(b) = &mut v.phase else {
                    return;
                };
                let Some(f) = b.file.as_mut() else {
                    return;
                };
                match result {
                    Ok(Saved::Done(stamp)) => {
                        // 以後は書いた .xlsx を本体にする（.xls・.csv から開いたときも。題名・自動保存の先）。
                        if let Some(doc) = b.doc.as_mut() {
                            csv_open::saved_as(doc);
                        }
                        window.set_window_title(&csv_open::title(&path));
                        f.path = path;
                        f.saved(stamp);
                        f.autosave.finished(token, Ok(()));
                        // 書けた先の控えを取り直して見張る（前の控えの失敗・作成中は持ち越さない）。
                        v.file_opened(cx);
                    }
                    Ok(Saved::External(_)) => {
                        f.autosave.cancelled();
                        let msg = if renamed {
                            au::msg_exists(&path)
                        } else {
                            au::MSG_FAILED.into()
                        };
                        b.notice = Some(notice::text(&msg, true));
                        v.closing = None;
                    }
                    Err(e) => {
                        f.autosave.finished(token, Err(au::classify(&e)));
                        v.closing = None;
                    }
                }
                v.schedule_autosave(cx);
                v.resume_close(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// 開いているファイルを1秒ごとに見る（読むのは裏で）。開き直す・保存先が変わると前のものは捨てる。
    // mutants: untested — タイマーと cx.spawn の繰り返し。見張りの決まりは external_change_* でテスト済み
    fn start_watch(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.file_mut() else {
            self.watch_task = None;
            return;
        };
        let path = f.path.clone();
        self.watch_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(au::POLL).await;
                // 保存中は見ない。読んでいる間に自分の保存が済んだら、その読みは捨てる。
                let before = match this.update(cx, |v, _| {
                    v.file_mut()
                        .filter(|f| f.path == path && !f.autosave.saving())
                        .map(|f| f.watcher.known())
                }) {
                    Err(_) => break,
                    Ok(None) => continue,
                    Ok(Some(before)) => before,
                };
                let p = path.clone();
                let now = cx
                    .background_executor()
                    .spawn(async move { Stamp::read(&p) })
                    .await;
                let seen = this.update(cx, |v, cx| {
                    let Some(f) = v.file_mut() else {
                        return;
                    };
                    if f.path != path || f.autosave.saving() || f.watcher.known() != before {
                        return;
                    }
                    if f.check(now) {
                        v.schedule_autosave(cx);
                        cx.notify();
                    }
                });
                if seen.is_err() {
                    break;
                }
            }
        }));
    }

    /// 「読み直す」: 外で変わったファイルを開き直す（自分の編集と履歴は捨てる。編集があれば先に聞く）。
    // mutants: untested — open_after_leave に渡すだけ
    pub(crate) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.file_mut().map(|f| f.path.clone()) {
            // CSV は開いたときの文字コード・区切り・置き換えのまま読み直す。
            let opts = match &self.phase {
                Phase::Ready(b) => csv_open::reopen_options(b.doc.as_ref()),
                _ => Default::default(),
            };
            self.open_after_leave(path, opts, true, window, cx);
        }
    }

    /// 「このまま上書き」: 外で変わった版の控えを取ってから（控えなしで上書きしない）、自分の編集で上書きする。
    // mutants: untested — cx.spawn と裏の仕事の受け渡し。覚え直しは OpenFile::overwrite（external_change_holds_autosave_until_choice）でテスト済み
    pub(crate) fn overwrite(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.file_mut().filter(|f| f.can_overwrite()) else {
            return; // 上書きしない本では保存してから失敗させない（帯とコマンド検索でも出さない）。
        };
        let path = f.path.clone();
        let dir = self.backups.clone();
        cx.spawn(async move |this, cx| {
            let src = path.clone();
            let (ok, now) = cx
                .background_executor()
                .spawn(async move {
                    au::stamp_then_backup(&src, || au::make_backup(dir.as_deref(), &src))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Phase::Ready(b) = &mut v.phase else {
                    return;
                };
                let Some(f) = b.file.as_mut().filter(|f| f.path == path) else {
                    return;
                };
                if !ok {
                    b.notice = Some(notice::text(au::MSG_NO_BACKUP, true));
                    v.closing = None; // 別名保存から回ってきた閉じる途中なら、閉じるのもやめる。
                    cx.notify();
                    return;
                }
                f.overwrite(now);
                v.save_now(cx);
            });
        })
        .detach();
    }

    /// 「保存されていません（理由）」の帯。閉じるボタンは無く、保存できるようになると消える。
    // mutants: untested — GPUI の要素の組み立て。出る条件は window_tests の unsaved_bar_* でテスト
    pub(crate) fn unsaved_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let Phase::Ready(b) = &self.phase else {
            return None;
        };
        let failed = match &b.file {
            Some(f) => f.autosave.not_saved().map(str::to_string),
            None => b.save_error.clone(),
        };
        let drops = b.doc.as_ref().is_some_and(|d| d.csv_drops());
        let text = match &failed {
            Some(why) => format!("保存されていません（{why}）"),
            None if drops => au::MSG_CSV_DROPS.to_string(),
            None => return None,
        };
        let retry = b
            .file
            .as_ref()
            .is_some_and(|f| failed.is_some() && f.autosave.manual_allowed().is_ok());
        let undo = failed.is_some() && !b.reader && b.doc.as_ref().is_some_and(|d| d.wb.can_undo());
        let button = |id: &'static str, label: &'static str| {
            notice::action(id, label, theme::SHEETS).debug_selector(move || id.into())
        };
        Some(
            notice::message(notice::Kind::Error, SharedString::from(text))
                .debug_selector(|| "unsaved-bar".into())
                .children(retry.then(|| {
                    button("unsaved-retry", "もう一度保存").on_click(cx.listener(
                        |v, _, window, cx| {
                            window.focus(&v.focus, cx);
                            v.save_key(window, cx)
                        },
                    ))
                }))
                .children(undo.then(|| {
                    button("unsaved-undo", "元に戻す").on_click(cx.listener(|v, _, window, cx| {
                        window.focus(&v.focus, cx);
                        v.run_command(crate::command_palette::Command::Undo, window, cx)
                    }))
                }))
                .child(button("unsaved-save-as", au::SAVE_AS).on_click(cx.listener(
                    |v, _, window, cx| {
                        window.focus(&v.focus, cx);
                        v.save_as_command(window, cx)
                    },
                ))),
        )
    }

    /// 外での変更の通知バー（SPEC 5章・9章「通知バー」）。変更が無ければ `None`。
    // mutants: untested — GPUI の要素の組み立て。出す条件と文言は External::message・can_reload・OpenFile::can_overwrite でテスト済み
    pub(crate) fn external_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let Phase::Ready(b) = &self.phase else {
            return None;
        };
        let state = b.file.as_ref()?.watcher.state();
        let text = state.message()?;
        let overwrite = b.file.as_ref().is_some_and(|f| f.can_overwrite());
        Some(
            notice::message(notice::Kind::Warn, SharedString::from(text))
                .children(state.can_reload().then(|| {
                    notice::action("external-reload", au::RELOAD, theme::SHEETS)
                        .on_click(cx.listener(|v, _, window, cx| v.reload(window, cx)))
                }))
                .children(overwrite.then(|| {
                    notice::action("external-overwrite", au::OVERWRITE, theme::SHEETS).on_click(
                        cx.listener(|v, _, window, cx| {
                            // 帯ごとボタンが消えるので、焦点は表へ戻す。
                            window.focus(&v.focus, cx);
                            v.overwrite(cx)
                        }),
                    )
                }))
                .child(
                    notice::action("external-save-as", au::SAVE_AS, theme::SHEETS).on_click(
                        cx.listener(|v, _, window, cx| {
                            window.focus(&v.focus, cx);
                            v.save_as(window, cx)
                        }),
                    ),
                ),
        )
    }

    /// コマンド検索の「別名で保存」などから呼ぶ入口（.xls・.csv は .xlsx で書く）。
    // mutants: untested — save_as に渡すだけ
    pub(crate) fn save_as_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        if b.doc.is_some() {
            self.save_as(window, cx);
        }
    }
}

impl crate::sheet_view::Book {
    /// 閉じる・開く前に、打ちかけの欄とセルを当てる。直すか答える必要があって当てられなければ偽。
    pub(crate) fn settle(&mut self) -> bool {
        if self.ask.is_some() {
            self.notice = Some(crate::reader_mode::ANSWER_FIRST.into());
            return false;
        }
        self.leave_field();
        self.commit_edit() && self.ask.is_none()
    }
}

/// 表を退避先に書き、次の起動で開けるように最近使った一覧に足す。
fn recover(doc: &crate::sheet_view::Doc, original: Option<&Path>) -> Result<(), String> {
    let dir = au::backup_dir().ok_or("退避先が分かりません")?;
    // 拡張子は別名保存と同じ決まり（.xlsm は .xlsm のまま、.xls・.csv は .xlsx）。
    let like = csv_open::save_as_path(doc, original.map_or_else(|| "a.xlsx".into(), PathBuf::from));
    let ext = like.extension().and_then(|e| e.to_str()).unwrap_or("xlsx");
    let path = ppew_ui::files::recovery_path(&dir, original, ext, std::time::SystemTime::now())
        .map_err(|e| e.to_string())?;
    let bytes = csv_open::save_as_job(doc)
        .and_then(csv_open::SaveJob::run)
        .map_err(|e| format!("{e:?}"))?;
    ppew_ui::files::replace_file(&path, &bytes).map_err(|e| e.to_string())?;
    crate::recent::record(&path);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn closing_commits_the_cell_being_typed() {
        let mut b = crate::sheet_view::new_book().unwrap();
        b.begin_edit(Some("42"));
        let before = b.edits;
        assert!(b.settle());
        assert!(b.edit.is_none() && b.edits > before);
        assert_eq!(b.src().value(0, 0), "42");
        assert!(b.unsaved_new(), "書いていない新しい表は閉じる前に聞く");
    }
}
