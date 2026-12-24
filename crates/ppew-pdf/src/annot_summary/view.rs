//! 「注釈のまとめ」のダイアログ（UX-14）。決まりは親のモジュール。
// mutants: untested — GPUI の要素の組み立て（道は window テストで見る）

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{Context, Div, SharedString, Window, div, prelude::*, px};
use ppew_ui::{button, theme};

use super::{Item, MEANINGS, Meanings, color_label, docx, items, load_meanings, quote, visible};
use crate::annotate_ui::{self, PALETTE};
use crate::screen::{self, APP, note};
use crate::{Field, PdfApp, State};

/// 一覧に出す件数の上限（書き出しには上限なし）。
const LIST_MAX: usize = 500;
const COPY_NOTE: &str = "この PDF は文字のコピーが許可されていないので、引いた文は出しません";
const EXISTS: &str = "同じ名前のファイルがあります。別の名前を選んでください";

#[derive(Default)]
pub struct Ui {
    pub(crate) dialog: Option<Dialog>,
    /// 閉じた後に届いた読み込みの結果を捨てるための番号。
    generation: u64,
}

pub(crate) struct Dialog {
    pub(crate) items: Vec<Item>,
    meanings: Meanings,
    by_color: bool,
    only: Option<usize>,
    /// 選んだ物（`items` の中の位置）。
    checked: BTreeSet<usize>,
    pub(crate) loading: bool,
    status: Option<String>,
}

impl Dialog {
    /// 書き出す物: 選んだ物（無ければ全部）のうち、いま出ている物。
    fn picked(&self) -> Vec<&Item> {
        visible(&self.items, self.by_color, self.only)
            .into_iter()
            .filter(|i| self.checked.is_empty() || self.checked.contains(i))
            .map(|i| &self.items[i])
            .collect()
    }
}

impl PdfApp {
    pub(crate) fn summary_open(&mut self, cx: &mut Context<Self>) {
        if !self.form_commit() || !self.prop_commit() {
            return;
        }
        let State::Ready(v) = &self.state else {
            return;
        };
        let list = items(&self.annot.model.annotations, |p| crate::page_geom(v, p));
        let lines = Arc::clone(&v.doc.text_lines);
        let want: Vec<(usize, Vec<[f32; 4]>)> =
            list.iter().map(|i| (i.page, i.rows.clone())).collect();
        self.summary.generation += 1;
        let generation = self.summary.generation;
        self.summary.dialog = Some(Dialog {
            items: list,
            meanings: self
                .settings_dir
                .as_deref()
                .map(load_meanings)
                .unwrap_or_default(),
            by_color: false,
            only: None,
            checked: BTreeSet::new(),
            loading: true,
            status: None,
        });
        cx.spawn(async move |this, cx| {
            let quotes = cx
                .background_executor()
                .spawn(async move {
                    let mut pages = BTreeMap::new();
                    want.iter()
                        .map(|(page, rows)| {
                            if rows.is_empty() {
                                return String::new();
                            }
                            let l = pages
                                .entry(*page)
                                .or_insert_with(|| lines(*page).unwrap_or_default());
                            quote(rows, l)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let current = app.summary.generation == generation;
                if let Some(d) = app.summary.dialog.as_mut().filter(|_| current) {
                    for (i, q) in d.items.iter_mut().zip(quotes) {
                        i.quote = q;
                    }
                    d.loading = false;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn summary_close(&mut self, cx: &mut Context<Self>) {
        self.summary.dialog = None;
        cx.notify();
    }

    fn summary_change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Dialog)) {
        if let Some(d) = &mut self.summary.dialog {
            d.status = None;
            f(d);
            cx.notify();
        }
    }

    /// 色の意味を次へ回して、覚える。
    fn summary_meaning(&mut self, color: usize, cx: &mut Context<Self>) {
        let dir = self.settings_dir.clone();
        self.summary_change(cx, |d| {
            d.meanings[color] = (d.meanings[color] + 1) % MEANINGS.len();
            if let Some(dir) = dir
                && super::save_meanings(&dir, &d.meanings).is_err()
            {
                d.status = Some("色の意味を保存できませんでした".into());
            }
        });
    }

    /// メモを直す: まとめを閉じて、その注釈の所で本文の入力を開く（保存はいつもの追記保存）。
    fn summary_memo(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.summary_close(cx);
        self.annot_go(index, cx);
        let mode = self.edit_mode();
        if self.annot.edit_text(mode, index) {
            self.field = Field::AnnotText;
            window.focus(&self.focus, cx);
        }
    }

    fn summary_export(&mut self, cx: &mut Context<Self>) {
        let (Some(d), Some(path)) = (&self.summary.dialog, &self.path) else {
            return;
        };
        if d.loading {
            return;
        }
        let mut picked: Vec<Item> = d.picked().into_iter().cloned().collect();
        if self.copy_blocked {
            picked.iter_mut().for_each(|i| i.quote.clear());
        }
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dir = path.parent().map(PathBuf::from).unwrap_or_default();
        let refs: Vec<&Item> = picked.iter().collect();
        let bytes = docx(
            &format!("注釈のまとめ: {stem}"),
            &refs,
            d.by_color,
            &d.meanings,
        );
        let rx = cx.prompt_for_new_path(&dir, Some(&format!("{stem} の注釈.docx")));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dest))) = rx.await else {
                return;
            };
            let done = cx
                .background_executor()
                .spawn(async move {
                    let dest = docx_path(dest);
                    // あるファイルは上書きしない。
                    crate::attachments_ui::write_file(&dest, &bytes?, false).map_err(|e| {
                        match e.kind() {
                            std::io::ErrorKind::AlreadyExists => EXISTS,
                            _ => "Word の文書を書けませんでした",
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.summary_change(cx, |d| {
                    d.status = Some(done.err().unwrap_or("Word の文書を作りました").into());
                });
            });
        })
        .detach();
    }

    pub(crate) fn summary_view(&self, cx: &mut Context<Self>) -> Option<Div> {
        let d = self.summary.dialog.as_ref()?;
        let order = |id: &'static str, label: &'static str, by_color: bool| {
            screen::chip(id, label, d.by_color == by_color).on_click(
                cx.listener(move |app, _, _, cx| app.summary_change(cx, |d| d.by_color = by_color)),
            )
        };
        let mut colors = div().flex().flex_col().gap(px(4.0));
        for (c, (name, rgb)) in PALETTE.into_iter().enumerate() {
            let n = d.items.iter().filter(|i| i.color == c).count();
            if n == 0 {
                continue;
            }
            let meaning = match d.meanings[c] {
                0 => "意味を付ける",
                k => MEANINGS[k],
            };
            colors = colors.child(
                screen::row()
                    .child(
                        div()
                            .size(px(12.0))
                            .rounded(px(3.0))
                            .bg(annotate_ui::to_rgba(rgb)),
                    )
                    .child(
                        screen::chip(
                            ("sum-only", c),
                            format!("{name} だけ（{n}）"),
                            d.only == Some(c),
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.summary_change(cx, |d| {
                                d.only = (d.only != Some(c)).then_some(c);
                            })
                        })),
                    )
                    .child(
                        button::normal(("sum-meaning", c), meaning, APP)
                            .on_click(cx.listener(move |app, _, _, cx| app.summary_meaning(c, cx))),
                    ),
            );
        }
        let shown = visible(&d.items, d.by_color, d.only);
        let editable = self.edit_mode().allows_edit();
        let mut list = div()
            .id("sum-list")
            .max_h(px(320.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(6.0));
        for &i in shown.iter().take(LIST_MAX) {
            let it = &d.items[i];
            let index = it.index;
            let on = d.checked.contains(&i);
            let mut text = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(note(format!(
                    "{}ページ　{}・{}",
                    it.page + 1,
                    color_label(it.color, &d.meanings),
                    it.kind
                )));
            if !it.quote.is_empty() && !self.copy_blocked {
                text = text.child(
                    div()
                        .line_clamp(3)
                        .child(SharedString::from(it.quote.clone())),
                );
            }
            if !it.memo.is_empty() {
                let memo: String = it.memo.chars().take(200).collect();
                text = text.child(div().line_clamp(3).child(format!("メモ: {memo}")));
            }
            list = list.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .child(
                        screen::chip(("sum-check", i), if on { "選択中" } else { "選ぶ" }, on)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.summary_change(cx, |d| {
                                    if !d.checked.remove(&i) {
                                        d.checked.insert(i);
                                    }
                                })
                            })),
                    )
                    .child(text)
                    .children(editable.then(|| {
                        button::normal(("sum-memo", i), "メモを直す", APP).on_click(cx.listener(
                            move |app, _, window, cx| app.summary_memo(index, window, cx),
                        ))
                    })),
            );
        }
        let n = d.picked().len();
        let export = if d.loading {
            "読み込み中…".to_string()
        } else {
            format!("{n}件を Word の文書にする")
        };
        let card = screen::card("注釈のまとめ")
            .w(px(600.0))
            .child(
                screen::row()
                    .child(order("sum-by-page", "ページ順", false))
                    .child(order("sum-by-color", "色ごと", true)),
            )
            .child(colors)
            .children(d.items.is_empty().then(|| note("注釈はありません")))
            .children(self.copy_blocked.then(|| note(COPY_NOTE)))
            .child(list)
            .children(crate::ui_layout::more_note(shown.len(), LIST_MAX).map(note))
            .children(
                d.status
                    .clone()
                    .map(|s| div().text_color(theme::TEXT).child(SharedString::from(s))),
            )
            .child(
                screen::button_row()
                    .child(
                        button::normal("sum-close", "閉じる（Esc）", APP)
                            .on_click(cx.listener(|app, _, _, cx| app.summary_close(cx))),
                    )
                    .children((n > 0).then(|| {
                        button::normal("sum-export", export, APP)
                            .on_click(cx.listener(|app, _, _, cx| app.summary_export(cx)))
                    })),
            );
        Some(screen::backdrop(self.modal_card(card, cx)))
    }
}

/// 拡張子を .docx にする（PDF の上に書かない）。
fn docx_path(p: PathBuf) -> PathBuf {
    if p.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("docx"))
    {
        p
    } else {
        let mut s = p.into_os_string();
        s.push(".docx");
        s.into()
    }
}
