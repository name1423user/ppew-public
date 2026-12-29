//! 保存・自動保存・控え（PLAN M4-T02、AC-012・AC-013、D-012・D-015）の画面側。
//!
//! 決まり（いつ保存するか・文言・控えの数）は `ppew_slides::autosave`。ここは裏の仕事に渡すだけ。
//! 外での変更（AC-020、M4-T03）: 1秒ごとにファイルの形を見て、変わったら通知バーで
//! 「読み直す / このまま上書き / 別名で保存」を選ばせる（Sheets と同じ）。選ぶまで保存しない（決まりは `ppew_slides::external`）。
//! 保存は開いた時の `Package` と `base` を使い続け、保存後も差し替えない（履歴も消さない）。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use gpui::{Context, Deferred, Window, div, prelude::*};
use ppew_core::model::Presentation;
use ppew_core::package::Package;
use ppew_slides::autosave::{self as au, classify};
use ppew_slides::external::{self as ex, Saved, Stamp};
use ppew_ui::button::{normal, primary};
use ppew_ui::dialog::dialog;
use ppew_ui::notice;

use super::{Phase, Viewer};

/// 写しを書く元（パッケージ・書くつながり・読み込み直後の資料）。
type Exported = (
    Arc<Package>,
    Option<Vec<ppew_core::links::Link>>,
    Arc<Presentation>,
);
use crate::theme;

impl Viewer {
    /// 開いた時点の元ファイルを控えフォルダへ写す（裏で）。できるまで上書きしない。
    pub(super) fn start_backup(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        if doc.legacy {
            return; // 元の .ppt は上書きしないので控えは要らない。
        }
        if doc.draft.is_some() {
            doc.autosave.backup_done(true); // 控えそのものなので、控えの控えは要らない。
            return;
        }
        let path = doc.path.clone();
        cx.spawn(async move |this, cx| {
            let src = path.clone();
            let ok = cx
                .background_executor()
                .spawn(async move { au::make_backup(&src) })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Phase::Ready(doc) = &mut v.phase else {
                    return;
                };
                if doc.path != path {
                    return; // 別の資料を開き直した
                }
                doc.autosave.backup_done(ok);
                if !ok {
                    v.notify(au::MSG_NO_BACKUP, true, cx);
                }
                v.schedule_autosave(cx);
            });
        })
        .detach();
    }

    /// 編集の後（`after_edit` から）。手が止まって2秒後の自動保存を予約し直す。
    pub(super) fn mark_edited(&mut self, cx: &mut Context<Self>) {
        if let Phase::Ready(doc) = &mut self.phase {
            doc.autosave.edited(Instant::now());
        }
        self.schedule_autosave(cx);
    }

    /// 次の自動保存を予約する（前の予約は捨てる）。閲覧モード中・止めている間は予約しない（AC-032）。
    pub(super) fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        let wait = match &self.phase {
            Phase::Ready(doc) if !self.reading() => doc.autosave.wait(Instant::now()),
            _ => None,
        };
        self.autosave_task = wait.map(|wait| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |v, cx| {
                    let due = matches!(&v.phase, Phase::Ready(d) if d.autosave.due(Instant::now()));
                    if due && !v.reading() {
                        v.save_now(cx);
                    } else {
                        v.schedule_autosave(cx);
                    }
                });
            })
        });
        self.schedule_draft(cx);
        cx.notify();
    }

    /// 元のファイルに書けない間の編集を、手が止まって2秒後に下書きへ書く。
    fn schedule_draft(&mut self, cx: &mut Context<Self>) {
        let reading = self.reading();
        let due = match &self.phase {
            Phase::Ready(doc) if super::close::needs_draft(doc, reading) => {
                Some(doc.autosave.edits())
            }
            _ => None,
        };
        let Some(edits) = due else {
            self.draft_task = None;
            return;
        };
        if self.draft_task.as_ref().is_some_and(|(at, _)| *at == edits) {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(au::DELAY).await;
            let _ = this.update(cx, |v, cx| v.write_draft(cx));
        });
        self.draft_task = Some((edits, task));
    }

    /// 今の資料を元のファイルへ保存する（裏で。一時ファイルに書いて差し替える）。
    fn save_now(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &mut self.phase else {
            return;
        };
        let Some(pkg) = doc.package.clone() else {
            return;
        };
        let token = doc.autosave.begin();
        let links = super::linked::to_write(doc);
        let job = (
            pkg,
            links,
            doc.base.clone(),
            doc.presentation.clone(),
            doc.path.clone(),
            doc.watcher.known(),
        );
        let path = doc.path.clone();
        let written = self.written.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (pkg, links, base, pres, path, known) = job;
                    let mut written = written.lock().unwrap_or_else(|e| e.into_inner());
                    let result = ex::save_unless_changed(known, &path, |check| {
                        let links = links.as_deref();
                        ppew_ooxml::save_presentation_linked(
                            &pkg,
                            &base,
                            &pres,
                            links,
                            &path,
                            ppew_ui::files::Existing::Opened,
                            check,
                        )
                    });
                    if let Ok(Saved::Done(stamp)) = &result {
                        *written = *stamp;
                    }
                    result
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Phase::Ready(doc) = &mut v.phase else {
                    return;
                };
                if doc.path != path {
                    return;
                }
                match result {
                    Ok(Saved::Done(stamp)) => {
                        let was_failing = doc.autosave.status() == au::Status::Failed;
                        doc.watcher.saved(stamp);
                        doc.autosave.finished(token, Ok(()));
                        if !doc.autosave.dirty() {
                            doc.drop_side();
                        }
                        // 失敗が解けたら、残しておいた失敗の知らせを下げる。
                        if was_failing && v.notice.as_ref().is_some_and(|(_, e)| *e) {
                            v.notice = None;
                        }
                    }
                    Ok(Saved::External(now)) => {
                        doc.autosave.cancelled();
                        doc.watcher.check(now);
                        doc.autosave.hold(doc.watcher.state().message());
                    }
                    Err(e) => {
                        if let Some(msg) = doc.autosave.finished(token, Err(classify(&e))) {
                            v.notify(msg, true, cx);
                        }
                    }
                }
                v.schedule_autosave(cx);
            });
        })
        .detach();
    }

    /// 閉じる前の保存（今ここで書き切る）。裏で保存中なら終わるのを待ってから書く。書けなければ理由。
    pub(super) fn save_blocking(&mut self) -> Result<(), String> {
        let Phase::Ready(doc) = &mut self.phase else {
            return Ok(());
        };
        let Some(pkg) = doc.package.clone() else {
            return Err(au::MSG_PPT.into());
        };
        let written = self.written.lock().unwrap_or_else(|e| e.into_inner());
        let token = doc.autosave.begin();
        let links = super::linked::to_write(doc);
        let write = |known| {
            ex::save_unless_changed(known, &doc.path, |check| {
                ppew_ooxml::save_presentation_linked(
                    &pkg,
                    &doc.base,
                    &doc.presentation,
                    links.as_deref(),
                    &doc.path,
                    ppew_ui::files::Existing::Opened,
                    check,
                )
            })
        };
        let mut result = write(doc.watcher.known());
        // 裏の保存が書き終わっていて、まだ知らせが届いていない: それは外での変更ではない。
        if let Ok(Saved::External(now)) = &result
            && now.is_some()
            && *now == *written
        {
            result = write(*now);
        }
        match result {
            Ok(Saved::Done(stamp)) => {
                doc.watcher.saved(stamp);
                doc.autosave.finished(token, Ok(()));
                doc.drop_side();
                Ok(())
            }
            Ok(Saved::External(now)) => {
                doc.autosave.cancelled();
                doc.watcher.check(now);
                let why = doc.watcher.state().message();
                doc.autosave.hold(why);
                Err(why.unwrap_or(au::MSG_FAILED).into())
            }
            Err(e) => {
                let f = classify(&e);
                let why = f.message.clone();
                doc.autosave.finished(token, Err(f));
                Err(why)
            }
        }
    }

    /// ⌘S / Ctrl+S・コマンド検索の「保存」。.ppt から開いた資料は .pptx の別名保存へ（D-012）。
    pub(super) fn save_manual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        if doc.legacy || doc.package.is_none() {
            self.notify(au::MSG_PPT, false, cx);
            self.save_as(window, cx);
            return;
        }
        if doc.draft.is_some() {
            self.save_as(window, cx);
            return;
        }
        if let Err(why) = doc.autosave.manual_allowed() {
            let why = why.to_string();
            self.notify(why, true, cx);
            return;
        }
        self.save_now(cx);
    }

    /// 別名保存。.ppt から開いた資料は .pptx として書いて開き直す（D-012）。
    /// それ以外（外での変更の後の「別名で保存」）は、保存先を今の資料の場所にして
    /// 編集を続ける（履歴・Package・base はそのまま。D-015）。
    pub(super) fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_as_then(None, window, cx);
    }

    /// 別名保存。書けたら `reload`（元の場所）を開き直す（読み直す前の「別名で保存」。D-073）。
    // mutants: untested — GPUI の保存先の選択画面と spawn_in の配線。書き方は external_change_stops_autosave_until_choice、同じ場所の判定は same_file（external_change_save_as_same_place）でテスト済み
    fn save_as_then(
        &mut self,
        reload: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let reopen = doc.legacy || doc.package.is_none();
        let shown = doc.shown_path();
        let dir = shown.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = if doc.draft.is_some() {
            shown.file_name().map(|n| n.to_string_lossy().into_owned())
        } else if reopen {
            au::pptx_path(doc.path.with_extension(""))
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        } else {
            copy_name(&doc.path)
        };
        let orig = doc.path.clone();
        let rx = cx.prompt_for_new_path(&dir, name.as_deref());
        cx.spawn_in(window, async move |this, cx| {
            let path = match rx.await {
                Ok(Ok(Some(path))) => au::pptx_path(path),
                Ok(Err(e)) => {
                    eprintln!("保存先の選択画面を出せませんでした: {e:#}");
                    let _ = this.update(cx, |v, cx| {
                        v.notify("保存先の選択画面を出せませんでした", true, cx)
                    });
                    return;
                }
                _ => {
                    // 取り消した
                    let _ = this.update(cx, |v, _| v.closing = false);
                    return;
                }
            };
            // 元のファイルと同じ場所を選んだ: 「このまま上書き」と同じ流れ（外の版を控えに取ってから書く）。
            // 外で変わっていなければふつうの保存。上書きしてよくない（閲覧モードなど）なら保存の側が断る。
            let (o, p) = (orig.clone(), path.clone());
            let same = !reopen
                && cx
                    .background_executor()
                    .spawn(async move { ex::same_file(&o, &p) })
                    .await;
            if same {
                let _ = this.update_in(cx, |v, window, cx| {
                    if !matches!(&v.phase, Phase::Ready(d) if d.path == orig) {
                        return;
                    }
                    v.closing = false;
                    if v.can_overwrite() {
                        v.overwrite(cx);
                    } else {
                        v.save_manual(window, cx);
                    }
                });
                return;
            }
            let Ok(Some((token, job))) = this.update(cx, |v, _| match &mut v.phase {
                Phase::Ready(d) if !d.autosave.saving() => Some((
                    d.autosave.begin(),
                    (
                        d.package.clone(),
                        super::linked::to_write(d),
                        d.base.clone(),
                        d.presentation.clone(),
                    ),
                )),
                _ => None,
            }) else {
                // 別の保存の途中など。閉じる途中のままにすると、窓が閉じられなくなる。
                let _ = this.update(cx, |v, cx| {
                    v.closing = false;
                    v.notify(au::MSG_SAVING_SAVE_AS, true, cx);
                });
                return;
            };
            let target = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (pkg, links, base, pres) = job;
                    if au::locked(&target) {
                        return Err(au::Failure {
                            message: au::MSG_READONLY.into(),
                            stop: false,
                        });
                    }
                    // 選んだ先に別のファイルがあれば、控えを取れた時だけ書く。
                    if target.exists() && !au::make_backup(&target) {
                        return Err(au::Failure {
                            message: au::MSG_NO_BACKUP.into(),
                            stop: false,
                        });
                    }
                    match pkg {
                        // 名前だけ .ppt の .pptx: 元のパッケージから書く。
                        Some(pkg) => ppew_ooxml::save_presentation_linked(
                            &pkg,
                            &base,
                            &pres,
                            links.as_deref(),
                            &target,
                            ppew_ui::files::Existing::BackedUp,
                            |_| Ok(()),
                        )
                        .map(|()| 0),
                        None => ppew_ooxml::save_presentation_new(
                            &pres,
                            &target,
                            ppew_ui::files::Existing::BackedUp,
                        ),
                    }
                    .map(|omitted| (omitted, Stamp::read(&target)))
                    .map_err(|e| classify(&e))
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                // 閉じる・入れ替える前に、書き始めた後の編集が無いか見る。
                if result.is_ok() && (v.closing || reopen || reload.is_some()) {
                    v.settle_input(cx);
                }
                let Phase::Ready(doc) = &mut v.phase else {
                    return;
                };
                let edited = doc.autosave.edits() != token;
                let close = std::mem::take(&mut v.closing);
                if result.is_ok() && !edited {
                    doc.drop_side();
                }
                // 書けたら控えはもう要らない（保存先ができた）。
                if result.is_ok()
                    && let Some(draft) = doc.draft.take()
                {
                    draft.remove();
                    if let Err(e) = ppew_slides::ui::recent::record(&path) {
                        eprintln!("最近開いたファイルを記録できませんでした: {e}");
                    }
                }
                match result {
                    // .ppt は書き足せないので、未保存のまま残して聞き直す。
                    Ok(_) if reopen && edited => {
                        doc.autosave.cancelled();
                        v.notify(au::MSG_PPT_EDITED, true, cx);
                    }
                    Ok(_) if close && !edited => {
                        v.discarded = true;
                        window.remove_window();
                    }
                    Ok((omitted, _)) if reopen => {
                        v.open(reload.unwrap_or(path), window, cx);
                        if let Some(msg) = au::omitted_message(omitted) {
                            v.notify(msg, true, cx);
                        }
                    }
                    Ok((_, _)) if reload.is_some() && !edited => {
                        doc.autosave.finished(token, Ok(()));
                        if let Some(orig) = reload {
                            v.open(orig, window, cx);
                        }
                    }
                    Ok((_, stamp)) => {
                        if let Some(name) = path.file_name() {
                            window.set_window_title(&name.to_string_lossy());
                        }
                        doc.path = path;
                        doc.watcher.saved(stamp);
                        doc.autosave.hold(None);
                        doc.autosave.finished(token, Ok(()));
                        doc.autosave.moved();
                        v.start_watch(cx);
                        // 前の控えの失敗・作成中は持ち越さない。終わると自動保存を予約する。
                        v.start_backup(cx);
                        if edited && close {
                            v.notify(au::MSG_KEPT_OPEN, true, cx);
                        } else if edited && reload.is_some() {
                            v.notify(au::MSG_NOT_REOPENED, true, cx);
                        }
                    }
                    Err(f) => {
                        let msg = f.message.clone();
                        doc.autosave.finished(token, Err(f));
                        v.notify(msg, true, cx);
                        v.schedule_autosave(cx);
                    }
                }
            });
        })
        .detach();
    }

    /// 「新しい資料を作る」: 保存先は聞かず、控えに白紙1枚を書いて開く。保存先は保存する時に聞く。
    pub(super) fn new_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let made = cx
                .background_executor()
                .spawn(async move { au::new_draft() })
                .await;
            let _ = this.update_in(cx, |v, window, cx| match made {
                Ok(path) => v.open_from_menu(path, window, cx),
                Err(why) => v.notify(why, true, cx),
            });
        })
        .detach();
    }

    /// 「.pptx の写し」: 開いている資料の場所・自動保存はそのままで、別のファイルに書く。
    // mutants: untested — 保存先の選択画面の配線
    pub(super) fn export_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let shown = doc.shown_path();
        let dir = shown.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = copy_name(&au::pptx_path(shown.with_extension("")))
            .unwrap_or_else(|| "無題.pptx".into());
        let from = doc
            .package
            .clone()
            .map(|p| (p, super::linked::to_write(doc), doc.base.clone()));
        let pres = doc.presentation.clone();
        self.write_pptx(dir, name, from, pres, false, window, cx);
    }

    /// 保存先を選んで `pres` を .pptx で書く。開いているファイル自身には書かない。
    /// 既にあるファイルを選んだら、控えを取ってから書く。`then_open` なら書いた物を開く。
    // mutants: untested — 保存先の選択画面と spawn_in の配線
    #[allow(clippy::too_many_arguments)]
    fn write_pptx(
        &mut self,
        dir: PathBuf,
        name: String,
        from: Option<Exported>,
        pres: Arc<Presentation>,
        then_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open_now = match &self.phase {
            Phase::Ready(doc) => Some(doc.path.clone()),
            _ => None,
        };
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let path = match rx.await {
                Ok(Ok(Some(path))) => au::pptx_path(path),
                Ok(Err(e)) => {
                    eprintln!("保存先の選択画面を出せませんでした: {e:#}");
                    let _ = this.update(cx, |v, cx| {
                        v.notify("保存先の選択画面を出せませんでした", true, cx)
                    });
                    return;
                }
                _ => return, // 取り消した
            };
            let target = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if open_now.is_some_and(|o| ex::same_file(&o, &target)) {
                        return Err("開いているファイルと同じ場所には書き出せません".into());
                    }
                    if target.exists() && !au::make_backup(&target) {
                        return Err(au::MSG_NO_BACKUP.to_string());
                    }
                    match from {
                        Some((pkg, links, base)) => ppew_ooxml::save_presentation_linked(
                            &pkg,
                            &base,
                            &pres,
                            links.as_deref(),
                            &target,
                            ppew_ui::files::Existing::BackedUp,
                            |_| Ok(()),
                        )
                        .map(|()| 0),
                        None => ppew_ooxml::save_presentation_new(
                            &pres,
                            &target,
                            ppew_ui::files::Existing::BackedUp,
                        ),
                    }
                    .map_err(|e| classify(&e).message)
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| match result {
                Ok(omitted) => {
                    if let Some(msg) = au::omitted_message(omitted) {
                        v.notify(msg, true, cx);
                    } else if !then_open {
                        v.notify("写しを書き出しました", false, cx);
                    }
                    if then_open {
                        v.open_from_menu(path, window, cx);
                    }
                }
                Err(why) => v.notify(why, true, cx),
            });
        })
        .detach();
    }

    /// 保存に失敗し続けている（その間はエラーの知らせを他の知らせで上書きしない）。
    pub(super) fn save_failing(&self) -> bool {
        matches!(&self.phase, Phase::Ready(d) if d.autosave.status() == au::Status::Failed)
    }

    /// 開いているファイルを1秒ごとに見る（読むのは裏で）。開き直す・保存先が変わると前のものは捨てる。
    pub(super) fn start_watch(&mut self, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let path = doc.path.clone();
        self.watch_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(ex::POLL).await;
                // 保存中は見ない。読んでいる間に自分の保存が済んだら、その読みは捨てる。
                let before = match this.update(cx, |v, _| match &v.phase {
                    Phase::Ready(d) if d.path == path && !d.autosave.saving() => {
                        Some(d.watcher.known())
                    }
                    _ => None,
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
                    let Phase::Ready(d) = &mut v.phase else {
                        return;
                    };
                    if d.path != path || d.autosave.saving() || d.watcher.known() != before {
                        return;
                    }
                    if d.watcher.check(now) {
                        d.autosave.hold(d.watcher.state().message());
                        v.schedule_autosave(cx);
                    }
                });
                if seen.is_err() {
                    break;
                }
            }
        }));
    }

    /// 「読み直す」: 外で変わったファイルを開き直す（Package と base も新しく持つ。D-015）。
    /// 自分の編集と履歴は捨てる。書いていない編集があれば先に聞く（D-073）。
    // mutants: untested — GPUI の問いの画面と spawn_in の配線。文言と答えの読み方は external_change_reload_choice でテスト済み
    pub(super) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let path = doc.path.clone();
        if !doc.autosave.dirty() {
            self.open(path, window, cx);
            return;
        }
        self.reload_ask = true;
        window.focus(&self.over, cx);
        cx.notify();
    }

    pub(super) fn reload_answer(
        &mut self,
        answer: ex::ReloadChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reload_ask = false;
        window.focus(&self.focus, cx);
        cx.notify();
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let path = doc.path.clone();
        match answer {
            ex::ReloadChoice::SaveAs => self.save_as_then(Some(path), window, cx),
            ex::ReloadChoice::Discard => {
                if let Phase::Ready(doc) = &mut self.phase {
                    doc.drop_side();
                }
                self.open(path, window, cx)
            }
            ex::ReloadChoice::Cancel => {}
        }
    }

    pub(crate) fn reload_dialog(&self, cx: &mut Context<Self>) -> Option<Deferred> {
        if !self.reload_ask {
            return None;
        }
        let app = theme::SLIDES;
        let [save_as, discard, cancel] = ex::RELOAD_BUTTONS;
        let answer = |b: gpui::Stateful<gpui::Div>, a: ex::ReloadChoice, cx: &mut Context<Self>| {
            b.on_click(cx.listener(move |v, _, w, cx| v.reload_answer(a, w, cx)))
        };
        let buttons = [
            answer(
                normal("dlg-discard", discard, app),
                ex::ReloadChoice::Discard,
                cx,
            ),
            answer(
                normal("dlg-cancel", cancel, app),
                ex::ReloadChoice::Cancel,
                cx,
            ),
            answer(
                primary("dlg-ok", save_as, app),
                ex::ReloadChoice::SaveAs,
                cx,
            ),
        ];
        let close = cx.listener(|v: &mut Self, _: &(), w, cx| {
            v.reload_answer(ex::ReloadChoice::Cancel, w, cx)
        });
        Some(dialog(
            &self.over,
            ex::RELOAD_ASK,
            div().child(ex::RELOAD_DETAIL),
            buttons,
            close,
        ))
    }

    /// 「このまま上書き」を出してよいか（閲覧モードでは書かない。AC-032）。
    // mutants: untested — 閲覧モード・保存中の判定の配線。中身は ex::can_overwrite（external_change_can_overwrite）と available（external_change_commands_in_palette）でテスト済み
    pub(super) fn can_overwrite(&self) -> bool {
        matches!(&self.phase, Phase::Ready(d)
            if !self.reading()
                && !d.autosave.saving()
                && ex::can_overwrite(d.watcher.state(), d.legacy, d.package.is_some()))
    }

    /// 「このまま上書き」: 外で変わった版の控えを取ってから（控えなしで上書きしない）、自分の編集で上書きする。
    // mutants: untested — cx.spawn と裏の仕事の受け渡し。控えと覚え直しは external_change_overwrite_* でテスト済み
    pub(super) fn overwrite(&mut self, cx: &mut Context<Self>) {
        if !self.can_overwrite() {
            return;
        }
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let path = doc.path.clone();
        cx.spawn(async move |this, cx| {
            let src = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move { ex::backup_for_overwrite(&src, au::make_backup) })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Phase::Ready(doc) = &mut v.phase else {
                    return;
                };
                if doc.path != path {
                    return;
                }
                match result {
                    Ok(now) => {
                        ex::overwrite(&mut doc.watcher, &mut doc.autosave, now);
                        v.save_now(cx);
                    }
                    Err(why) => v.notify(why, true, cx),
                }
            });
        })
        .detach();
    }

    /// 外での変更の通知バー（SPEC 5章・9章「通知バー」）。変更が無ければ `None`。
    // mutants: untested — GPUI の要素の組み立て。出す条件と文言は External::message・can_reload・ex::can_overwrite でテスト済み
    pub(super) fn external_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let Phase::Ready(doc) = &self.phase else {
            return None;
        };
        let state = doc.watcher.state();
        let text = state.message()?;
        let button =
            |id: &'static str, label: &'static str| notice::action(id, label, theme::SLIDES);
        Some(
            notice::message(notice::Kind::Error, text)
                .id("external-change")
                .text_color(theme::ERROR)
                .children(state.can_reload().then(|| {
                    button("external-reload", ex::RELOAD).on_click(cx.listener(
                        |v, _, window, cx| {
                            // 帯ごとボタンが消えるので、焦点はキャンバスへ戻す。
                            window.focus(&v.focus, cx);
                            v.reload(window, cx)
                        },
                    ))
                }))
                .children(self.can_overwrite().then(|| {
                    button("external-overwrite", ex::OVERWRITE).on_click(cx.listener(
                        |v, _, window, cx| {
                            window.focus(&v.focus, cx);
                            v.overwrite(cx)
                        },
                    ))
                }))
                .child(
                    button("external-save-as", ex::SAVE_AS).on_click(cx.listener(
                        |v, _, window, cx| {
                            window.focus(&v.focus, cx);
                            v.save_as(window, cx)
                        },
                    )),
                ),
        )
    }
}

/// 別名保存の初めの名前（`資料 のコピー.pptx`）。
fn copy_name(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    let ext = path
        .extension()
        .map_or_else(|| "pptx".into(), |e| e.to_string_lossy());
    Some(format!("{stem} のコピー.{ext}"))
}
