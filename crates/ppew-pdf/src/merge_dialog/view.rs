//! 結合・分割のダイアログの画面と配線（PD-M4-3d）。決まりは親モジュール。
// mutants: untested — GPUI の Window・Context が要る配線（決まりと保存は親モジュールでテスト済み）。手動確認待ち

use crate::screen::{self, APP};
use ppew_ui::button;
use std::path::PathBuf;

use gpui::{
    Context, ElementInputHandler, ExternalPaths, KeyDownEvent, PathPromptOptions, SharedString,
    Window, canvas, div, prelude::*, px,
};
use ppew_ui::theme;

use super::{
    Built, Dialog, Job, Kind, MERGED_TEXT, SIGNED_DETAIL, SPLIT_TEXT, SplitBy, move_again,
    page_count, run, write_all, write_merged,
};
use crate::page_list::{BUSY_TEXT, SAVE_FIRST_TEXT, SIGNED_TITLE};
use crate::screen::caret;
use crate::{Field, PdfApp, State, ui_layout};

impl PdfApp {
    /// 結合のダイアログを開く。編集画面からなら、開いている PDF を1つ目に入れる。
    pub(crate) fn merge_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let files = match (&self.state, &self.path) {
            (State::NoFile, _) => Vec::new(),
            (State::Ready(_), Some(p)) => vec![p.clone()],
            _ => return,
        };
        self.merge_show(Dialog::merge(files), window, cx);
    }

    pub(crate) fn split_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let (State::Ready(v), Some(p)) = (&self.state, &self.path) {
            let mut d = Dialog::split(p.clone());
            d.counts.insert(p.clone(), Some(v.page_count()));
            self.merge_show(d, window, cx);
        }
    }

    fn merge_show(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        if !self.form_commit() || self.merge.is_some() || self.text_keep(cx) {
            return;
        }
        // ディスクの内容を使うので、未保存の変更は先に保存してもらう。
        if self.saving || self.sign.is_some() || self.sig_placing() {
            self.error = Some(BUSY_TEXT);
        } else if self.unsaved() {
            self.error = Some(SAVE_FIRST_TEXT);
        } else {
            self.error = None;
            self.annot.tool = None;
            self.pages.clear_selection();
            self.field = if dialog.has_input() {
                Field::Merge
            } else {
                Field::None
            };
            self.merge = Some(dialog);
            window.focus(&self.focus, cx);
            self.merge_count(cx);
        }
        cx.notify();
    }

    fn merge_close(&mut self, cx: &mut Context<Self>) {
        if self.merge.as_ref().is_some_and(|d| !d.busy) {
            self.merge = None;
            self.field = Field::None;
            cx.notify();
        }
    }

    /// ダイアログを開いている間のキー。文字は IME の経路へ流し、文書の操作には渡さない。
    pub(crate) fn merge_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers.secondary(cx) {
            cx.stop_propagation();
            return;
        }
        let Some(d) = &mut self.merge else {
            return;
        };
        if d.input.is_composing() {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.merge_close(cx),
            "enter" => self.merge_run(window, cx),
            "backspace" => d.input.backspace(),
            "delete" => d.input.delete(),
            k @ ("left" | "right" | "home" | "end") => {
                d.input.move_key(k, event.keystroke.modifiers.shift)
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn merge_edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Kind)) {
        let Some(d) = self.merge.as_mut().filter(|d| !d.busy) else {
            return;
        };
        f(&mut d.kind);
        d.repeat = None;
        d.error = None;
        self.field = if d.has_input() {
            Field::Merge
        } else {
            Field::None
        };
        cx.notify();
    }

    /// まだ数えていないファイルのページ数を裏で数える。
    fn merge_count(&mut self, cx: &mut Context<Self>) {
        let Some(paths) = self.merge.as_ref().map(Dialog::uncounted) else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            for path in paths {
                let p = path.clone();
                let n = cx
                    .background_executor()
                    .spawn(async move { page_count(&p) })
                    .await;
                let alive = this.update(cx, |app, cx| {
                    let d = app.merge.as_mut()?;
                    d.counts.insert(path, n);
                    cx.notify();
                    Some(())
                });
                if !matches!(alive, Ok(Some(()))) {
                    break;
                }
            }
        })
        .detach();
    }

    /// 保存先のフォルダを OS の画面で選ぶ（ファイル名も欄に入る）。
    fn merge_browse(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.merge.as_ref().filter(|d| !d.busy) else {
            return;
        };
        let dir = d.folder().unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(d.input.text()));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(dest))) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    let Some(d) = app.merge.as_mut().filter(|d| !d.busy) else {
                        return;
                    };
                    d.dir = dest.parent().map(PathBuf::from);
                    if let Some(n) = dest.file_name() {
                        d.input = Default::default();
                        d.input.replace(None, &n.to_string_lossy());
                    }
                    d.error = None;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn merge_add(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(more))) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    app.merge_edit(cx, |k| {
                        if let Kind::Merge { files, .. } = k {
                            files.extend(more);
                        }
                    });
                    app.merge_count(cx);
                });
            }
        })
        .detach();
    }

    /// 一覧に落とした PDF を `at` の前に足す（`None` は末尾）。分割の画面では何もしない。
    fn merge_drop(&mut self, dropped: &ExternalPaths, at: Option<usize>, cx: &mut Context<Self>) {
        let more = crate::pdf_files(dropped);
        self.merge_edit(cx, |k| {
            if let Kind::Merge { files, .. } = k {
                let at = at.unwrap_or(files.len()).min(files.len());
                files.splice(at..at, more);
            }
        });
        self.merge_count(cx);
    }

    /// 裏で組み直し → 署名があれば確認 → 保存先（分割はフォルダを選ぶ）→ 書き込み。
    fn merge_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.merge.as_mut().filter(|d| !d.busy) else {
            return;
        };
        // 結合の保存先は欄から。組み直す前に確かめる。
        let checked = d.job().and_then(|j| {
            let dest = matches!(j, Job::Merge { .. })
                .then(|| d.destination())
                .transpose()?;
            Ok((j, dest))
        });
        let (job, dest) = match checked {
            Ok(x) => x,
            Err(t) => {
                d.error = Some(t);
                cx.notify();
                return;
            }
        };
        d.busy = true;
        d.error = None;
        let merging = dest.is_some();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { run(&job) })
                .await;
            let Built {
                outputs,
                breaks_signature,
            } = match r {
                Ok(b) => b,
                Err(t) => {
                    let _ = this.update(cx, |app, cx| app.merge_stop(Some(t), cx));
                    return;
                }
            };
            if breaks_signature {
                let answer = this.update_in(cx, |_, window, cx| {
                    window.prompt(
                        gpui::PromptLevel::Warning,
                        SIGNED_TITLE,
                        Some(SIGNED_DETAIL),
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
                    let _ = this.update(cx, |app, cx| app.merge_stop(None, cx));
                    return;
                }
            }
            // 分割は保存するフォルダを選ぶ。
            let dest = match dest {
                Some(d) => d,
                None => {
                    let Ok(rx) = this.update(cx, |_, cx| {
                        cx.prompt_for_paths(PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: Some("このフォルダに保存".into()),
                        })
                    }) else {
                        return;
                    };
                    let Some(d) = rx
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .flatten()
                        .and_then(|mut v| v.pop())
                    else {
                        let _ = this.update(cx, |app, cx| app.merge_stop(None, cx));
                        return;
                    };
                    d
                }
            };
            let target = dest.clone();
            let r = cx
                .background_executor()
                .spawn(async move {
                    if merging {
                        outputs
                            .first()
                            .map_or(Ok(()), |(_, b)| write_merged(&target, b))
                    } else {
                        write_all(&target, &outputs)
                    }
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| match r {
                Err(t) => app.merge_stop(Some(t), cx),
                Ok(()) => app.merge_done(dest, merging, window, cx),
            });
        })
        .detach();
        cx.notify();
    }

    /// 実行をやめてダイアログに戻る。
    fn merge_stop(&mut self, error: Option<&'static str>, cx: &mut Context<Self>) {
        if let Some(d) = &mut self.merge {
            d.busy = false;
            d.error = error;
            cx.notify();
        }
    }

    pub(crate) fn merge_done(
        &mut self,
        dest: PathBuf,
        merging: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.merge = None;
        self.field = Field::None;
        let text = if merging { MERGED_TEXT } else { SPLIT_TEXT };
        // 起動画面からの結合は、できた PDF をこの窓で開く。
        if matches!(self.state, State::NoFile) {
            window.set_window_title(&ui_layout::window_title(Some(&dest)));
            self.reopen(dest, cx);
        } else if merging {
            // 開いている文書は変えず、状態の帯の「開く」で別の窓に開く。
            self.merged = Some(dest);
        }
        self.annot.status = Some(text);
        cx.notify();
    }

    fn merge_input(
        &self,
        placeholder: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let (entity, handle, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        let input = self
            .merge
            .as_ref()
            .map_or_else(Default::default, |d| d.input.clone());
        let empty = input.text().is_empty();
        ppew_ui::a11y::named(
            div().id(gpui::ElementId::Name(placeholder.into())),
            gpui::Role::TextInput,
            placeholder,
        )
        .aria_value(input.text().to_string())
        .relative()
        .h(px(24.0))
        .px_1()
        .flex()
        .items_center()
        .border_1()
        .border_color(APP.accent)
        .child(caret(&input))
        .when(empty, |d| {
            d.child(div().text_color(theme::TEXT_MUTED).child(placeholder))
        })
        .child(
            canvas(
                move |b, _, _| cell.set(Some(b)),
                move |bounds, (), window, cx| {
                    window.handle_input(&handle, ElementInputHandler::new(bounds, entity), cx)
                },
            )
            .absolute()
            .size_full(),
        )
    }

    pub(crate) fn merge_view(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let d = self.merge.as_ref()?;
        let title = match &d.kind {
            Kind::Merge { .. } => "PDF を結合",
            Kind::Split { .. } => "PDF を分割",
        };
        let mut card = screen::card(title);
        // 選択中のボタンに色を付ける。
        let choice = |id: &'static str, label: &'static str, on: bool| screen::chip(id, label, on);
        match &d.kind {
            Kind::Merge { files, options } => {
                let mut list = div()
                    .id("merge-files")
                    .flex()
                    .flex_col()
                    .max_h(px(260.0))
                    .overflow_y_scroll();
                for (i, p) in files.iter().enumerate() {
                    let name = p
                        .file_name()
                        .map_or(String::new(), |n| n.to_string_lossy().into_owned());
                    let pages = match d.counts.get(p) {
                        None => "数えています…".to_string(),
                        Some(None) => "読めません".to_string(),
                        Some(Some(n)) => format!("{n}ページ"),
                    };
                    let mut row = screen::row()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .child(SharedString::from(format!("{}. {name}", i + 1))),
                        )
                        .child(screen::note(pages));
                    for (key, label, down) in [("merge-up", "↑", false), ("merge-down", "↓", true)]
                    {
                        let button = button::normal((key, i), label, APP)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                let prev = app.merge.as_ref().and_then(|d| d.repeat);
                                let mut next = None;
                                app.merge_edit(cx, |k| {
                                    if let Kind::Merge { files, .. } = k {
                                        next = Some(move_again(files, prev, i, down));
                                    }
                                });
                                if let Some(d) = app.merge.as_mut() {
                                    d.repeat = next;
                                }
                            }))
                            // ポインタが離れたら、押し続けは終わり。
                            .on_hover(cx.listener(move |app, over: &bool, _, _| {
                                if let Some(d) = app.merge.as_mut()
                                    && !*over
                                    && d.repeat.is_some_and(|(r, dn, _)| (r, dn) == (i, down))
                                {
                                    d.repeat = None;
                                }
                            }));
                        row = row.child(button);
                    }
                    let row = row
                        .debug_selector(|| format!("merge-row-{i}"))
                        .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(theme::HOVER))
                        .on_drop(cx.listener(move |app, d: &ExternalPaths, _, cx| {
                            app.merge_drop(d, Some(i), cx)
                        }));
                    list = list.child(row.child(
                        button::normal(("merge-remove", i), "外す", APP).on_click(cx.listener(
                            move |app, _, _, cx| {
                                app.merge_edit(cx, |k| {
                                    if let Kind::Merge { files, .. } = k
                                        && i < files.len()
                                    {
                                        files.remove(i);
                                    }
                                })
                            },
                        )),
                    ));
                }
                card = card
                    .child(list)
                    .child(
                        screen::row().child(
                            button::normal("merge-add", "ファイルを追加…", APP)
                                .on_click(cx.listener(|app, _, _, cx| app.merge_add(cx))),
                        ),
                    )
                    .child(
                        screen::row()
                            .child(
                                choice("merge-bookmarks", "しおりを引き継ぐ", options.bookmarks)
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.merge_edit(cx, |k| {
                                            if let Kind::Merge { options, .. } = k {
                                                options.bookmarks = !options.bookmarks;
                                            }
                                        })
                                    })),
                            )
                            .child(
                                choice(
                                    "merge-fields",
                                    "フォームの欄を引き継ぐ",
                                    options.keep_fields,
                                )
                                .on_click(cx.listener(
                                    |app, _, _, cx| {
                                        app.merge_edit(cx, |k| {
                                            if let Kind::Merge { options, .. } = k {
                                                options.keep_fields = !options.keep_fields;
                                            }
                                        })
                                    },
                                )),
                            ),
                    )
                    .child(screen::note("保存先"))
                    .child(self.merge_input("ファイル名", cx))
                    .child(
                        screen::row()
                            .child(div().flex_1().min_w_0().child(
                                screen::note(d.folder().map_or_else(String::new, |p| {
                                    p.to_string_lossy().into_owned()
                                })),
                            ))
                            .child(
                                button::normal("merge-browse", "フォルダを選ぶ…", APP)
                                    .on_click(cx.listener(|app, _, _, cx| app.merge_browse(cx))),
                            ),
                    );
            }
            Kind::Split { by, deep, .. } => {
                let (by, deep) = (*by, *deep);
                let mut ways = screen::row();
                for (id, label, way) in [
                    ("split-ranges", "範囲", SplitBy::Ranges),
                    ("split-every", "ページ数ごと", SplitBy::Every),
                    ("split-bookmarks", "しおりごと", SplitBy::Bookmarks),
                ] {
                    ways = ways.child(choice(id, label, by == way).on_click(cx.listener(
                        move |app, _, window, cx| {
                            app.merge_edit(cx, |k| {
                                if let Kind::Split { by, .. } = k {
                                    *by = way;
                                }
                            });
                            window.focus(&app.focus, cx);
                        },
                    )));
                }
                card = card.child(ways);
                card = match by {
                    SplitBy::Ranges => card.child(screen::note("ページの範囲")).child(
                        self.merge_input("例: 1-3,4-（4- は最後まで。範囲ごとに1ファイル）", cx),
                    ),
                    SplitBy::Every => card
                        .child(screen::note("ページ数"))
                        .child(self.merge_input("1ファイルのページ数", cx)),
                    SplitBy::Bookmarks => card.child(screen::row().child(
                        choice("split-deep", "2段目のしおりでも分ける", deep).on_click(
                            cx.listener(|app, _, _, cx| {
                                app.merge_edit(cx, |k| {
                                    if let Kind::Split { deep, .. } = k {
                                        *deep = !*deep;
                                    }
                                })
                            }),
                        ),
                    )),
                };
            }
        }
        let run_label = match (&d.kind, d.busy) {
            (_, true) => "実行中…".to_string(),
            (Kind::Merge { .. }, false) => d.total_pages().map_or_else(
                || "結合する".to_string(),
                |n| format!("結合する（{n}ページ）"),
            ),
            (Kind::Split { .. }, false) => "実行".to_string(),
        };
        card = card
            .child(screen::error_line(d.error.unwrap_or_default()))
            .child(
                screen::button_row()
                    .child(
                        button::normal("merge-cancel", "キャンセル", APP)
                            .on_click(cx.listener(|app, _, _, cx| app.merge_close(cx))),
                    )
                    .child(
                        button::primary("merge-run", run_label, APP)
                            .on_click(cx.listener(|app, _, window, cx| app.merge_run(window, cx))),
                    ),
            );
        Some(
            screen::backdrop(self.modal_card(card, cx))
                .on_drop(cx.listener(|app, d: &ExternalPaths, _, cx| app.merge_drop(d, None, cx))),
        )
    }
}
