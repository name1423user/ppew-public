//! 「前の版をのぞく」の画面（UX-01、AC-021 の控え）。控えは読むだけの別の文書として開き、いまの文書には
//! 「戻す」を押すまで触らない。控えのファイルは読むだけ。目盛りと「この時／いま」は `ppew_ui::versions`、
//! 違いの出し方は `version_diff`。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use gpui::{
    Bounds, Context, KeyDownEvent, Pixels, SharedString, Window, canvas, div, fill, point,
    prelude::*, px, rgb, rgba, size,
};
use ppew_core::layout::TextRect;
use ppew_ui::button::{self, button};
use ppew_ui::canvas::paint::{PreparedSlide, paint_layer};
use ppew_ui::dialog::dialog;
use ppew_ui::versions::{ago, compare, timeline};
use ppew_ui::{files, icon, notice, panel, shell, theme};
use ppew_wml::edit::{Edit, Pos};
use ppew_wml::model::{Block, Document};
use ppew_wml::revisions::RevisionView;

use crate::page_view::{PAGE_GAP, PX_PER_PT, PageView};
use crate::text_input::TextInput;
use crate::version_diff::{self as vd, Diff};
use crate::{WriterApp, autosave, load_guard, open_window, picked, ui_layout};

const APP: theme::AppColor = theme::WRITER;
const VIEW: RevisionView = RevisionView::AllMarkup;
/// 違う段落の印の色。
const MARK_RGBA: u32 = 0xd9480f33;
/// 欄に並べる違いの数。
const LIST_SHOWN: usize = 100;

pub const EMPTY: &str = "控えがありません";
pub const EMPTY_DETAIL: &str =
    "控えは、保存したファイルを開いたときに作られます（最新10個、30日で削除）";
pub const BROKEN: &str = "この控えは読めません";
pub const RESTORED: &str = "版に戻しました。戻す前の内容は控えに残っています";
pub const NO_FILE: &str = "保存したファイルで使えます";

/// 読み込んだ版。
pub(crate) struct Old {
    pub doc: Document,
    view: PageView,
    prepared: Vec<Option<Arc<PreparedSlide>>>,
    /// 前の描画で画面に見えていたページ。
    seen: Arc<Vec<AtomicBool>>,
}

pub(crate) struct Versions {
    /// 開いている文書の場所。
    path: PathBuf,
    /// 控え（場所, 時刻のミリ秒）。古い順。
    pub items: Vec<(PathBuf, u128)>,
    now: u128,
    pub selected: Option<usize>,
    /// 選んだ版。読み込み中・読めないときは None。
    pub shown: Option<Old>,
    pub diff: Vec<Diff>,
    /// 段落のほか（ヘッダー・脚注・コメント・ページ）も違う。
    other: bool,
    /// 読めない・戻せないなどの知らせ。
    pub message: Option<String>,
    seq: u64,
    /// 「全部この版に戻す」の確認を出している。
    pub confirm: bool,
}

/// `block` の紙の上の場所（ページ, 四角。pt）。
fn places(old: &Old, block: usize) -> Vec<(usize, TextRect)> {
    match old.doc.body.get(block) {
        Some(Block::Paragraph(p)) => {
            let map = old.view.caret_map(&old.doc);
            let len = p.runs.iter().map(|r| r.text.chars().count()).sum();
            let at = |offset| map.caret(Pos { block, offset });
            let (Some(a), Some(b)) = (at(0), at(len)) else {
                return vec![];
            };
            // ページをまたぐ段落は、始まりと終わりの行に印を付ける。
            let band = |(page, r): (usize, TextRect), bottom: f32| {
                let width = old.view.page_size_px(page).0 / PX_PER_PT - (a.1.x - 6.0) * 2.0;
                let rect = TextRect {
                    x: a.1.x - 6.0,
                    y: r.y,
                    width,
                    height: bottom - r.y,
                };
                (page, rect)
            };
            if a.0 == b.0 {
                vec![band(a, b.1.y + b.1.height)]
            } else {
                vec![band(a, a.1.y + a.1.height), band(b, b.1.y + b.1.height)]
            }
        }
        _ => (0..old.view.page_count())
            .flat_map(|page| {
                old.view
                    .cells(page)
                    .into_iter()
                    .filter(|c| c.block == block)
                    .map(move |c| (page, c.rect))
            })
            .collect(),
    }
}

impl WriterApp {
    /// 「前の版をのぞく」を開く。いちばん新しい控えを選んでおく。
    pub(crate) fn open_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 打ちかけ（IME の変換中）は、いまの文字で確定する。
        self.act(cx, TextInput::unmark);
        self.menu = None;
        self.find = None;
        self.prompt = None;
        let Some(o) = self.open.as_mut() else {
            return;
        };
        let Some(path) = o.save.path().map(PathBuf::from) else {
            o.input.notice = Some(NO_FILE.into());
            cx.notify();
            return;
        };
        let (items, message) = match autosave::backup_dir() {
            Some(dir) => match files::versions_of(&dir, &path) {
                Ok(v) => (v, None),
                Err(e) => (Vec::new(), Some(format!("控えを読めません: {e}"))),
            },
            None => (Vec::new(), None),
        };
        let last = items.len().checked_sub(1);
        self.versions = Some(Versions {
            path,
            items,
            now: files::millis(SystemTime::now()),
            selected: None,
            shown: None,
            diff: vec![],
            other: false,
            message,
            seq: 0,
            confirm: false,
        });
        window.focus(&self.focus, cx);
        if let Some(i) = last {
            self.pick_version(i, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn close_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.versions = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// 版を選ぶ: 控えを裏で読んで並べる。
    pub(crate) fn pick_version(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = &mut self.versions else {
            return;
        };
        let Some((path, _)) = v.items.get(i).cloned() else {
            return;
        };
        v.seq += 1;
        v.selected = Some(i);
        v.message = None;
        v.shown = None;
        v.diff = vec![];
        v.other = false;
        let seq = v.seq;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    load_guard::guarded(move || {
                        let doc = autosave::read_version(&path)?;
                        let view = PageView::new(&doc, VIEW);
                        Ok(Old {
                            prepared: vec![None; view.page_count()],
                            seen: Arc::new((0..view.page_count()).map(|_| false.into()).collect()),
                            view,
                            doc,
                        })
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(v) = app.versions.as_mut().filter(|v| v.seq == seq) else {
                    return;
                };
                match res {
                    Ok(old) => {
                        v.shown = Some(old);
                        app.rediff();
                    }
                    Err(e) => v.message = Some(format!("{BROKEN}。{e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn rediff(&mut self) {
        let (Some(o), Some(v)) = (&self.open, &mut self.versions) else {
            return;
        };
        if let Some(old) = &v.shown {
            let now = o.input.editor().document();
            v.diff = vd::diff(&old.doc, now);
            v.other = vd::other_differs(&old.doc, now);
        }
    }

    /// 版のページも、見えている所とその前後だけ描画の準備をする（`prepare_pages` と同じ考え）。
    // mutants: untested — GPUI の TextSystem が要る
    pub(crate) fn prepare_version_page(&mut self, cx: &mut Context<Self>) {
        let Some(old) = self.versions.as_mut().and_then(|v| v.shown.as_mut()) else {
            return;
        };
        let seen: Vec<bool> = old.seen.iter().map(|s| s.load(Ordering::Relaxed)).collect();
        let unknown = !seen.contains(&true);
        for (i, slot) in old.prepared.iter_mut().enumerate() {
            let around = &seen[i.saturating_sub(1)..(i + 2).min(seen.len())];
            if !(around.contains(&true) || (unknown && i == 0)) {
                *slot = None;
            } else if slot.is_none()
                && let Some(list) = old.view.page(i)
            {
                *slot = Some(Arc::new(PreparedSlide::new(
                    list,
                    &mut self.registry,
                    cx.text_system(),
                )));
            }
        }
    }

    /// 「ここだけ前に戻す」（違いの `i` 番目）。1回の元に戻すで戻る。
    pub(crate) fn restore_here(&mut self, i: usize, cx: &mut Context<Self>) {
        let (Some(o), Some(v)) = (&self.open, &mut self.versions) else {
            return;
        };
        let (Some(old), Some(&d)) = (&v.shown, v.diff.get(i)) else {
            return;
        };
        let ed = o.input.editor();
        match vd::block_to_restore(&old.doc, d, ed.document(), ed.original_body()) {
            Ok(block) => {
                let edit = Edit::Replace {
                    at: d.now.unwrap_or(d.at),
                    remove: usize::from(d.now.is_some()),
                    with: block.into_iter().collect(),
                };
                v.message = None;
                self.act(cx, |t| {
                    t.edit_document(|e| e.apply(edit));
                });
                // 断られた理由（保存できない形など）はここに出す。
                if let (Some(o), Some(v)) = (&self.open, &mut self.versions) {
                    v.message = o.input.notice.clone();
                }
                self.rediff();
            }
            Err(why) => v.message = Some(why.into()),
        }
        cx.notify();
    }

    /// 上書きして戻せる文書か（.doc・.rtf、控えの無い文書は戻さない。閲覧モードは見るだけ）。
    fn can_restore(&self) -> bool {
        !self.reader.on
            && self
                .open
                .as_ref()
                .is_some_and(|o| o.save.stopped().is_none())
    }

    /// 「全部この版に戻す」（確認の後）: いまの内容の控えを取ってから、控えの中身を書いて開き直す。
    pub(crate) fn restore_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        cx.notify();
        if !self.can_restore() {
            return;
        }
        let (Some(o), Some(v)) = (&mut self.open, &mut self.versions) else {
            return;
        };
        v.confirm = false;
        let (Some(at), Some(_)) = (v.selected.and_then(|i| v.items.get(i)), &v.shown) else {
            return;
        };
        // いまの .md に書けない書式があると、控えに残らない。
        let lossy = crate::markdown_save::needs_confirm(
            o.save.path(),
            o.input.editor().document(),
            &self.md_confirmed,
        )
        .is_some();
        if lossy {
            v.message = Some(autosave::MSG_NO_CURRENT.into());
            return;
        }
        let Ok(bytes) = files::unpack(&at.0).and_then(|()| std::fs::read(&at.0)) else {
            v.message = Some(BROKEN.into());
            return;
        };
        match o.save.replace_with_version(o.input.editor(), &bytes) {
            Ok(()) => {
                let path = v.path.clone();
                // 開き直すまで、いまの文書で上書きさせない。
                self.open = None;
                self.versions = None;
                self.after_load = Some(RESTORED);
                self.load(path, cx);
            }
            Err(e) => v.message = Some(e),
        }
    }

    /// 「写しとして開く」: 控えを選んだ場所へ写し、新しいウィンドウで開く。
    // mutants: untested — 保存先の選択画面の結果を autosave::copy_version に渡すだけ
    fn open_version_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = &self.versions else {
            return;
        };
        let Some((from, _)) = v.selected.and_then(|i| v.items.get(i)).cloned() else {
            return;
        };
        let current = v.path.clone();
        let part = |s: Option<&std::ffi::OsStr>| s.map(|s| s.to_string_lossy().into_owned());
        let ext = part(current.extension()).unwrap_or_else(|| "docx".into());
        let stem = part(current.file_stem()).unwrap_or_default();
        let name = format!("{stem} の控え.{ext}");
        let dir = current.parent().map(PathBuf::from).unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let got = rx.await;
            let _ = this.update_in(cx, |app, window, cx| {
                let mut error = None;
                let Some(to) = picked(got, &mut error) else {
                    if let Some(v) = &mut app.versions {
                        v.message = error;
                    }
                    cx.notify();
                    return;
                };
                let typed = to;
                let to = crate::with_export_ext(typed.clone(), &ext);
                let copied = if ppew_ui::files::renamed_onto_existing(&typed, &to) {
                    Err(ppew_ui::files::msg_renamed_exists(&to))
                } else {
                    autosave::copy_version(&from, &current, to)
                };
                match copied {
                    Ok(to) => {
                        app.close_versions(window, cx);
                        cx.defer(move |cx| open_window(cx, false, Some(to)));
                    }
                    Err(e) => {
                        if let Some(v) = &mut app.versions {
                            v.message = Some(e);
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn cancel_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(v) = &mut self.versions {
            v.confirm = false;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn versions_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = e.keystroke.modifiers;
        let key = e.keystroke.key.as_str();
        let confirm = self.versions.as_ref().is_some_and(|v| v.confirm);
        match key {
            "escape" if confirm => self.cancel_confirm(window, cx),
            _ if confirm => return,
            "escape" => self.close_versions(window, cx),
            "tab" if m.shift => window.focus_prev(cx),
            "tab" => window.focus_next(cx),
            "z" if m.secondary(cx) => {
                if m.shift {
                    self.act(cx, TextInput::redo);
                } else {
                    self.act(cx, TextInput::undo);
                }
                self.rediff();
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    // mutants: untested — GPUI の要素の組み立て（操作は window_tests の versions_*）
    pub(crate) fn versions_view(
        &self,
        v: &Versions,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let file = v
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let labels: Vec<SharedString> =
            v.items.iter().map(|(_, t)| ago(v.now, *t).into()).collect();
        let when = v
            .selected
            .and_then(|i| labels.get(i))
            .map(|w| format!("{w}に開いた時の内容（読むだけ）"));
        let title = shell::title_bar(&icon::WRITER_MARK, format!("{file} — 前の版をのぞく"));
        let bar = div()
            .flex_none()
            .h(px(34.))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER)
            .child(icon::icon(icon::EYE, 16., APP.accent))
            .child(shell::text(
                when.unwrap_or_else(|| "前の版".into()),
                12.,
                theme::TEXT,
            ))
            .child(shell::spacer())
            .child(
                button("versions-close", "閉じる（Esc）")
                    .px_2()
                    .rounded(px(5.))
                    .text_size(px(12.))
                    .hover(|s| s.bg(theme::HOVER))
                    .child("✕ 閉じる（Esc）")
                    .on_click(cx.listener(|app, _, w, cx| app.close_versions(w, cx))),
            );
        let room = f32::from(window.viewport_size().width) - ui_layout::RIGHT_W;
        let paper = match &v.shown {
            Some(old) => version_pages(old, &v.diff, room).into_any_element(),
            None => {
                let text = match &v.message {
                    Some(m) => m.clone(),
                    None if v.items.is_empty() => format!("{EMPTY}。{EMPTY_DETAIL}"),
                    None => "読み込み中…".into(),
                };
                notice::message(notice::Kind::Info, text).into_any_element()
            }
        };
        let confirm = v.confirm.then(|| {
            let cancel = button::normal("restore-cancel", "やめる", APP)
                .on_click(cx.listener(|app, _, w, cx| app.cancel_confirm(w, cx)));
            let ok = button::primary("restore-ok", "戻す", APP)
                .on_click(cx.listener(|app, _, w, cx| app.restore_all(w, cx)));
            let esc = cx.listener(|app: &mut Self, _: &(), w, cx| app.cancel_confirm(w, cx));
            dialog(
                &self.over,
                "全部この版に戻しますか",
                "いまの内容は控えに残してから戻します。元に戻すの履歴は消えます。",
                [cancel, ok],
                esc,
            )
        });
        shell::root()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .child(title)
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(div().flex_1().min_w_0().h_full().child(paper))
                    .child(self.version_panel(v, cx)),
            )
            .child(timeline(labels, v.selected, APP, Self::pick_version, cx))
            .children(confirm)
    }

    // mutants: untested — GPUI の要素の組み立て
    fn version_panel(&self, v: &Versions, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut col = div()
            .id("versions-panel")
            .w(px(ui_layout::RIGHT_W))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .overflow_y_scroll()
            .bg(theme::PANEL)
            .border_l_1()
            .border_color(theme::BORDER)
            .text_sm()
            .text_color(theme::TEXT)
            .child(
                div()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("この時／いま"),
            );
        if v.items.is_empty() {
            return col
                .child(div().child(EMPTY))
                .child(panel::hint(EMPTY_DETAIL));
        }
        if let Some(m) = &v.message {
            col = col.child(div().text_xs().text_color(theme::ERROR).child(m.clone()));
        }
        let (Some(old), Some(o)) = (&v.shown, &self.open) else {
            return col;
        };
        let now = o.input.editor().document();
        if v.diff.is_empty() {
            col = col.child(panel::hint("本文の段落は、いまと同じです"));
        }
        for (i, d) in v.diff.iter().take(LIST_SHOWN).enumerate() {
            let then = d.then.and_then(|k| old.doc.body.get(k)).map(vd::text_of);
            let cur = d.now.and_then(|k| now.body.get(k)).map(vd::text_of);
            let what = match (&then, &cur) {
                (Some(a), Some(b)) if a == b => "書式が違う",
                (Some(_), Some(_)) => "文字が違う",
                (Some(_), None) => "いまは無い",
                _ => "この版に無い",
            };
            col = col.child(compare(
                format!("段落 {}（{what}）", d.then.or(d.now).map_or(0, |k| k + 1)),
                then.as_deref().unwrap_or_default(),
                cur.as_deref().unwrap_or_default(),
            ));
            if !self.reader.on {
                col = col.child(
                    button::normal(("restore-here", i), "ここだけ前に戻す", APP)
                        .on_click(cx.listener(move |app, _, _, cx| app.restore_here(i, cx))),
                );
            }
        }
        if v.diff.len() > LIST_SHOWN {
            col = col.child(panel::hint(format!(
                "ほか {} 件",
                v.diff.len() - LIST_SHOWN
            )));
        }
        if v.other {
            col = col.child(panel::hint(
                "ヘッダー・フッター・脚注・コメント・ページ設定にも違いがあります",
            ));
        }
        col = col.child(panel::heading("この版"));
        if self.can_restore() {
            col = col.child(
                button::normal("restore-all", "全部この版に戻す", APP).on_click(cx.listener(
                    |app, _, w, cx| {
                        if let Some(v) = &mut app.versions {
                            v.confirm = true;
                        }
                        w.focus(&app.over, cx);
                        cx.notify();
                    },
                )),
            );
        }
        col.child(
            button::normal("open-copy", "写しとして開く", APP)
                .on_click(cx.listener(|app, _, w, cx| app.open_version_copy(w, cx))),
        )
    }
}

/// 版のページ。いまと違う段落に色を重ねる。
// mutants: untested — GPUI の要素の組み立て
fn version_pages(old: &Old, diff: &[Diff], room: f32) -> gpui::Stateful<gpui::Div> {
    let zoom = ui_layout::fit_scale(room, old.view.max_width_px(), 1, PAGE_GAP);
    let scale = PX_PER_PT * zoom;
    let mut marks = vec![vec![]; old.prepared.len()];
    for block in diff.iter().filter_map(|d| d.then) {
        for (page, r) in places(old, block) {
            if let Some(m) = marks.get_mut(page) {
                m.push(r);
            }
        }
    }
    let mut col = div()
        .id("version-pages")
        .debug_selector(|| "version-pages".into())
        .size_full()
        .overflow_scroll()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(PAGE_GAP))
        .py(px(24.))
        .bg(theme::BACKGROUND);
    for (i, (slot, mark)) in old.prepared.iter().zip(marks).enumerate() {
        let slot = slot.clone();
        let seen = old.seen.clone();
        let (w, h) = old.view.page_size_px(i);
        col = col.child(
            div()
                .w(px(w * zoom))
                .h(px(h * zoom))
                .flex_none()
                .bg(rgb(0xffffff))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |b: Bounds<Pixels>, (), window, cx| {
                            let shown = b.intersects(&window.content_mask().bounds);
                            if let Some(s) = seen.get(i) {
                                s.store(shown, Ordering::Relaxed);
                            }
                            if shown {
                                match &slot {
                                    Some(p) => paint_layer(p, b, 0.0, false, window, cx),
                                    None => window.request_animation_frame(),
                                }
                            }
                            for r in &mark {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        b.origin + point(px(r.x * scale), px(r.y * scale)),
                                        size(px(r.width * scale), px(r.height * scale)),
                                    ),
                                    rgba(MARK_RGBA),
                                ));
                            }
                        },
                    )
                    .size_full(),
                ),
        );
    }
    col
}
