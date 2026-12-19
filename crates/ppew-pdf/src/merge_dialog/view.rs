//! 結合・分割のダイアログの画面と配線（PD-M4-3d）。決まりは親モジュール。
// mutants: untested — GPUI の Window・Context が要る配線（決まりと保存は親モジュールでテスト済み）。手動確認待ち

use std::path::PathBuf;

use gpui::{
    Context, ElementInputHandler, KeyDownEvent, PathPromptOptions, SharedString, Window, canvas,
    div, prelude::*, px,
};
use ppew_ui::{panel, theme};

use super::{
    Built, Dialog, Job, Kind, MERGED_TEXT, SIGNED_DETAIL, SPLIT_TEXT, SplitBy, move_file, run,
    write_all, write_merged,
};
use crate::page_list::{BUSY_TEXT, SAVE_FIRST_TEXT, SIGNED_TITLE};
use crate::password_dialog::split_at_cursor;
use crate::{Field, PdfApp, State, caret, marked, ui_layout};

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
        if let (State::Ready(_), Some(p)) = (&self.state, &self.path) {
            self.merge_show(Dialog::split(p.clone()), window, cx);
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
            self.pages = Default::default();
            self.field = if dialog.has_input() {
                Field::Merge
            } else {
                Field::None
            };
            self.merge = Some(dialog);
            window.focus(&self.focus, cx);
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
            "left" => d.input.move_left(),
            "right" => d.input.move_right(),
            "home" => d.input.home(),
            "end" => d.input.end(),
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
        d.error = None;
        self.field = if d.has_input() {
            Field::Merge
        } else {
            Field::None
        };
        cx.notify();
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
                    })
                });
            }
        })
        .detach();
    }

    /// 裏で組み直し → 署名があれば確認 → 保存先を選ぶ → 書き込み。
    fn merge_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.merge.as_mut().filter(|d| !d.busy) else {
            return;
        };
        let job = match d.job() {
            Ok(j) => j,
            Err(t) => {
                d.error = Some(t);
                cx.notify();
                return;
            }
        };
        d.busy = true;
        d.error = None;
        let merging = matches!(job, Job::Merge { .. });
        let dir = match &job {
            Job::Merge { files, .. } => files.first().and_then(|p| p.parent()),
            Job::Ranges(p, _) | Job::Every(p, _) | Job::Bookmarks(p, _) => p.parent(),
        }
        .map(PathBuf::from)
        .unwrap_or_default();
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
            // 結合は保存するファイル、分割は保存するフォルダを選ぶ。
            let Ok(dest) = this.update(cx, |_, cx| {
                if merging {
                    let rx = cx.prompt_for_new_path(&dir, Some("結合.pdf"));
                    cx.background_executor()
                        .spawn(async move { rx.await.ok()?.ok()? })
                } else {
                    let rx = cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: Some("このフォルダに保存".into()),
                    });
                    cx.background_executor()
                        .spawn(async move { rx.await.ok()?.ok()??.pop() })
                }
            }) else {
                return;
            };
            let Some(dest) = dest.await else {
                let _ = this.update(cx, |app, cx| app.merge_stop(None, cx));
                return;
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

    fn merge_done(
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
            *self = PdfApp::new(Some(dest), cx);
        }
        self.annot.status = Some(text);
        cx.notify();
    }

    fn merge_input(&self, placeholder: &'static str, cx: &mut Context<Self>) -> gpui::Div {
        let (entity, handle, cell) = (cx.entity(), self.focus.clone(), self.input_bounds.clone());
        let (before, after) = self.merge.as_ref().map_or_else(Default::default, |d| {
            let (a, b) = split_at_cursor(&d.input);
            (a.to_string(), b.to_string())
        });
        let empty = before.is_empty() && after.is_empty();
        div()
            .relative()
            .h(px(24.0))
            .px_1()
            .flex()
            .items_center()
            .border_1()
            .border_color(theme::ACCENT)
            .child(caret(before, after))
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
        let mut card = div()
            .w(px(480.0))
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .bg(theme::PANEL)
            .border_1()
            .border_color(theme::BORDER)
            .text_color(theme::TEXT);
        // 選択中のボタンに色を付ける。
        let choice = |id: &'static str, label: &'static str, on: bool| {
            panel::button(id, label).when(on, marked)
        };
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
                    let mut row = panel::row().child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(SharedString::from(format!("{}. {name}", i + 1))),
                    );
                    for (key, label, down) in [("merge-up", "↑", false), ("merge-down", "↓", true)]
                    {
                        row = row.child(panel::button((key, i), label).on_click(cx.listener(
                            move |app, _, _, cx| {
                                app.merge_edit(cx, |k| {
                                    if let Kind::Merge { files, .. } = k {
                                        move_file(files, i, down);
                                    }
                                })
                            },
                        )));
                    }
                    list = list.child(row.child(
                        panel::button(("merge-remove", i), "外す").on_click(cx.listener(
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
                    .child(panel::heading("PDF を結合"))
                    .child(list)
                    .child(
                        panel::row().child(
                            panel::button("merge-add", "ファイルを追加…")
                                .on_click(cx.listener(|app, _, _, cx| app.merge_add(cx))),
                        ),
                    )
                    .child(
                        panel::row()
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
                    );
            }
            Kind::Split { by, deep, .. } => {
                let (by, deep) = (*by, *deep);
                let mut ways = panel::row();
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
                card = card.child(panel::heading("PDF を分割")).child(ways);
                card = match by {
                    SplitBy::Ranges => card
                        .child(panel::hint("ページの範囲"))
                        .child(self.merge_input("例: 1-3,4-8（範囲ごとに1ファイル）", cx)),
                    SplitBy::Every => card
                        .child(panel::hint("ページ数"))
                        .child(self.merge_input("1ファイルのページ数", cx)),
                    SplitBy::Bookmarks => card.child(panel::row().child(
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
        let run_label = if d.busy { "実行中…" } else { "実行" };
        card = card
            .child(
                div()
                    .min_h(px(18.0))
                    .text_sm()
                    .text_color(theme::ERROR)
                    .child(SharedString::from(d.error.unwrap_or_default())),
            )
            .child(
                panel::row()
                    .child(
                        panel::button("merge-run", run_label)
                            .on_click(cx.listener(|app, _, window, cx| app.merge_run(window, cx))),
                    )
                    .child(
                        panel::button("merge-cancel", "キャンセル")
                            .on_click(cx.listener(|app, _, _, cx| app.merge_close(cx))),
                    ),
            );
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .child(self.modal_card(card, cx)),
        )
    }
}
