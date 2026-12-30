//! 「前の版をのぞく」の画面（UX-01、AC-046〜）。控えを別の読むだけの本として開き、いまの本には
//! 「戻す」を押すまで触らない。控えのファイルは読むだけ。目盛りと「この時／いま」は `ppew_ui::versions`。

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui::{
    Context, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ScrollEvent,
    SharedString, Window, div, prelude::*, px,
};
use ppew_sml::{CellDiff, CellState, Edit, VersionDiff};
use ppew_ui::button::{self, button};
use ppew_ui::dialog::dialog;
use ppew_ui::versions::{ago, compare, timeline};
use ppew_ui::{files, icon, notice, panel, shell};

use crate::autosave as au;
use crate::grid::{CellSource, col_name};
use crate::sheet_view::{self, Book};
use crate::ui_layout::{self, Layout, READER_BAR_H, RIGHT_W, TABS_H, TITLE_H};
use crate::{Phase, SheetsApp, csv_open, grid_cells, reader_mode, theme};

/// 違いを数える上限と、欄に並べる数。
const DIFF_MAX: usize = 10_000;
const SELECTED_SHOWN: usize = 20;
const LIST_SHOWN: usize = 100;
/// 下の目盛りの高さ（`ppew_ui::versions::timeline`）。
const TIMELINE_H: f32 = 52.0;

pub const EMPTY: &str = "控えがありません";
pub const EMPTY_DETAIL: &str =
    "控えは、保存したファイルを開いたときに作られます（最新10個、30日で削除）";
pub const BROKEN: &str = "この控えは読めません";
pub const RESTORED: &str = "版に戻しました。戻す前の内容は控えに残っています";
const NO_CURRENT: &str = "いまの内容の控えを取れないため、戻せません";
const CSV_DROPS: &str = "CSV に残らない変更（数式・書式・追加したシートなど）があるため、全部は戻せません。先に「別名で保存」で .xlsx にするか、元に戻してください";
const SAME_PATH: &str = "写しには、開いているファイルや控えとは別の場所を選んでください";

/// 開いている「前の版」の画面。
pub struct Versions {
    /// 開いている本の場所。
    path: PathBuf,
    /// 控え（場所, 時刻のミリ秒）。古い順。
    pub items: Vec<(PathBuf, u128)>,
    now: u128,
    pub selected: Option<usize>,
    /// 選んだ版（読むだけの本）。読み込み中・読めないときは None。
    pub shown: Option<Box<Book>>,
    pub diff: VersionDiff,
    /// 読めない・戻せないなどの知らせ。
    pub message: Option<String>,
    seq: u64,
    /// 「全部この版に戻す」の確認を出している。
    pub confirm: bool,
}

fn name_of(row: i32, col: i32) -> String {
    format!("{}{row}", col_name((col - 1).max(0) as usize))
}

/// 欄に出す中身（数式なら「式（値）」）。
fn shown_text(c: &CellState) -> String {
    match &c.formula {
        Some(f) => format!("{f}（{}）", c.text),
        None => c.text.clone(),
    }
}

impl Versions {
    /// 表示中のシートで選んだ範囲の違い。
    pub fn selected_diffs(&self) -> Vec<&CellDiff> {
        let Some(old) = &self.shown else {
            return Vec::new();
        };
        let (sheet, rect) = (&old.current().0, old.sel.rect(old.state.sel));
        self.diff
            .cells
            .iter()
            .filter(|d| {
                &d.sheet == sheet
                    && rect.contains((d.row - 1).max(0) as usize, (d.col - 1).max(0) as usize)
            })
            .collect()
    }

    /// いまの本と比べ直し、版の表に印を付ける。
    fn rediff(&mut self, live: &mut Book) {
        let Some(old) = &mut self.shown else {
            return;
        };
        let (Some(now), Some(then)) = (live.doc.as_mut(), old.doc.as_ref()) else {
            return;
        };
        let then = &then.wb;
        match now.read(|wb, _| wb.diff_from(then, DIFF_MAX)) {
            Ok(d) => self.diff = d,
            Err(e) => self.message = Some(e),
        }
        let names: Vec<String> = old.sheets.iter().map(|s| s.0.clone()).collect();
        old.version_marks = self
            .diff
            .cells
            .iter()
            .filter_map(|d| {
                let s = names.iter().position(|n| *n == d.sheet)?;
                Some((s, (d.row - 1).max(0) as usize, (d.col - 1).max(0) as usize))
            })
            .collect();
    }
}

impl Book {
    /// 版の中身を選んだセルに入れる（1回の元に戻すで戻る）。
    fn put_back(&mut self, sheet: u32, cells: Vec<(i32, i32, String)>) -> Result<(), String> {
        if self.reader {
            return Err(reader_mode::BLOCKED.into());
        }
        let Some(doc) = &mut self.doc else {
            return Ok(());
        };
        let a = doc.apply(Edit::SetInputs { sheet, cells })?;
        self.note_applied(&a);
        self.changed(&a.warnings);
        Ok(())
    }
}

impl SheetsApp {
    fn version_layout(&self, window: &Window) -> Layout {
        let (w, h) = Self::viewport(window);
        Layout {
            grid_origin: (0.0, TITLE_H + READER_BAR_H),
            grid_size: (
                (w - RIGHT_W).max(0.0),
                (h - TITLE_H - READER_BAR_H - TABS_H - TIMELINE_H).max(0.0),
            ),
            zoom: self.zoom,
            covered: 0.0,
        }
    }

    /// 「前の版をのぞく」を開く。打ちかけは先に当てる。いちばん新しい控えを選んでおく。
    pub(crate) fn open_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let Phase::Ready(b) = &mut self.phase else {
            return;
        };
        b.palette = None;
        let Some(path) = b.file.as_ref().map(|f| f.path.clone()) else {
            return;
        };
        if !b.settle() {
            cx.notify();
            return;
        }
        let (items, message) = match &self.backups {
            Some(dir) => match files::versions_of(dir, &path) {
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
            diff: VersionDiff::default(),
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

    /// 版を選ぶ: 控えを裏で読み、読むだけの本にする。
    pub(crate) fn pick_version(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Ready(live) = &self.phase else {
            return;
        };
        let opts = csv_open::reopen_options(live.doc.as_ref());
        let Some(v) = &mut self.versions else {
            return;
        };
        let Some((path, _)) = v.items.get(i).cloned() else {
            return;
        };
        v.seq += 1;
        v.selected = Some(i);
        v.message = None;
        // 同じ所を見比べられるよう、シートと選択は版を替えても保つ。
        let at = v
            .shown
            .take()
            .map(|o| (o.current().0.clone(), o.state, o.sel));
        v.diff = VersionDiff::default();
        let seq = v.seq;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    files::unpack(&path).map_err(|_| BROKEN.to_string())?;
                    sheet_view::load_with(&path, &opts)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Phase::Ready(live) = &mut app.phase else {
                    return;
                };
                let Some(v) = app.versions.as_mut().filter(|v| v.seq == seq) else {
                    return;
                };
                let book = res.and_then(|(sheets, _, _, prints, doc)| {
                    let sheets = sheets
                        .into_iter()
                        .map(|(n, g)| (n, Box::new(g) as Box<dyn CellSource>))
                        .collect();
                    Book::from_parts(sheets, &[], None, prints, Some(doc))
                        .ok_or_else(|| ui_layout::OPEN_ERROR_TEXT.to_string())
                });
                match book {
                    Ok(mut old) => {
                        old.reader = true;
                        if let Some((name, state, sel)) = at
                            && let Some(s) = old.sheets.iter().position(|x| x.0 == name)
                        {
                            old.switch(s);
                            old.state = state;
                            old.sel = sel;
                            old.refresh_active();
                        }
                        v.shown = Some(Box::new(old));
                        v.rediff(live);
                    }
                    Err(e) => v.message = Some(format!("{BROKEN}。{e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 「ここだけ前に戻す」: 選んだ範囲の、式か定数が違うセルだけを版の中身にする。
    pub(crate) fn restore_cells(&mut self, cx: &mut Context<Self>) {
        let (Phase::Ready(live), Some(v)) = (&mut self.phase, &mut self.versions) else {
            return;
        };
        let mut sheet = None;
        let cells: Vec<(i32, i32, String)> = v
            .selected_diffs()
            .into_iter()
            .filter(|d| d.restorable())
            .map(|d| {
                sheet = Some(d.sheet.clone());
                (d.row, d.col, d.then.input())
            })
            .collect();
        let Some(i) = sheet.and_then(|n| live.sheets.iter().position(|s| s.0 == n)) else {
            return;
        };
        v.message = live.put_back(i as u32, cells).err();
        v.rediff(live);
        cx.notify();
    }

    /// 版の画面からの元に戻す・やり直し（いまの本に当てる）。
    fn versions_undo(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.layout(window).view();
        let (Phase::Ready(live), Some(v)) = (&mut self.phase, &mut self.versions) else {
            return;
        };
        if !live.reader {
            live.undo_redo(redo, view);
            v.rediff(live);
        }
        cx.notify();
    }

    /// 「全部この版に戻す」（確認の後）: いまの内容の控えを取ってから、本を版の中身に替える。
    /// 控えが取れなければ何も変えない。保存はいつもの自動保存が書く。
    pub(crate) fn restore_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Phase::Ready(live), Some(v)) = (&mut self.phase, &mut self.versions) else {
            return;
        };
        v.confirm = false;
        window.focus(&self.focus, cx);
        cx.notify();
        if live.reader || v.shown.is_none() {
            return;
        }
        let (Some(f), Some(doc), Some(dir)) =
            (live.file.as_ref(), live.doc.as_ref(), &self.backups)
        else {
            v.message = Some(NO_CURRENT.into());
            return;
        };
        if let Err(why) = f.autosave.manual_allowed() {
            v.message = Some(why.to_string());
            return;
        }
        // CSV の控えには値しか残らないので、戻すと消える物があるときは断る（Writer と同じ）。
        if doc.csv_drops() {
            v.message = Some(CSV_DROPS.into());
            return;
        }
        // shortcut: いまの内容は画面のスレッドで作る（大きな本で一瞬止まる）。気になれば save_job で裏に回す。
        let kept = csv_open::save_bytes(doc).ok().and_then(|bytes| {
            files::backup_bytes_in(dir, &f.path, SystemTime::now(), "sheets", "xlsx", &bytes)
                .inspect_err(|e| eprintln!("控えを作れませんでした: {e}"))
                .ok()
        });
        if kept.is_none() {
            v.message = Some(NO_CURRENT.into());
            return;
        }
        let Some(mut old) = v.shown.take() else {
            return;
        };
        old.reader = false;
        old.version_marks.clear();
        old.file = live.file.take();
        old.draft = live.draft.take();
        old.edits = live.edits + 1;
        old.notice = Some(RESTORED.into());
        *live = old;
        self.chart_prep = Default::default();
        self.autosave_task = None;
        self.versions = None;
    }

    /// 「写しとして開く」: 控えを選んだ場所へ写し、新しいウィンドウで開く（控えは書き換えない）。
    fn open_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = &self.versions else {
            return;
        };
        let Some((from, _)) = v.selected.and_then(|i| v.items.get(i)).cloned() else {
            return;
        };
        let current = v.path.clone();
        let ext = from.extension().map(|e| e.to_string_lossy().into_owned());
        let ext = ext.unwrap_or_else(|| "xlsx".into());
        let stem = current
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned());
        let name = format!("{} の控え.{ext}", stem.unwrap_or_default());
        let dir = current.parent().map(Path::to_path_buf).unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let chosen = match rx.await {
                Ok(Ok(Some(p))) => Ok(p),
                Ok(Err(e)) => Err(format!("保存先の選択画面を出せませんでした: {e:#}")),
                _ => return, // 取り消した
            };
            let _ = this.update_in(cx, |app, window, cx| {
                let written = chosen.and_then(|mut to| {
                    let typed = to.clone();
                    if to.extension().is_none() {
                        to.set_extension(&ext);
                    }
                    if ppew_ui::files::renamed_onto_existing(&typed, &to) {
                        return Err(ppew_ui::files::msg_renamed_exists(&to));
                    }
                    if au::same_file(&current, &to) || to.parent() == app.backups.as_deref() {
                        return Err(SAME_PATH.to_string());
                    }
                    let known = au::Stamp::read(&to);
                    au::keep_before_overwrite(app.backups.as_deref(), &to, "sheets", "xlsx")?;
                    files::unpack(&from)
                        .and_then(|()| std::fs::read(&from))
                        .map_err(|e| e.to_string())
                        .and_then(|bytes| {
                            au::write(&to, known, au::Existing::BackedUp, &bytes)
                                .map_err(|_| au::MSG_FAILED.to_string())
                        })
                        .map(|_| to)
                });
                match written {
                    Ok(to) => {
                        app.close_versions(window, cx);
                        cx.defer(|cx| crate::open_window(Some(to.into_os_string()), cx));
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

    fn versions_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        let secondary = m.secondary(cx);
        let key = e.keystroke.key.as_str();
        let on_grid = self.focus.is_focused(window);
        let view = self.version_layout(window).view();
        let Some(v) = &mut self.versions else {
            return;
        };
        if key == "escape" {
            if v.confirm {
                v.confirm = false;
                window.focus(&self.focus, cx);
            } else {
                self.close_versions(window, cx);
            }
        } else if v.confirm {
            return;
        } else if key == "tab" && m.shift {
            window.focus_prev(cx);
        } else if key == "tab" {
            window.focus_next(cx);
        } else if secondary && (key == "z" || key == "y") {
            self.versions_undo(key == "y" || m.shift, window, cx);
        } else if let Some(c) = crate::command_palette::zoom_key(key, secondary) {
            self.run_command(c, window, cx);
        } else {
            // 表の移動だけ（書き換えるキー・コピーは効かない）。
            let Some(old) = v.shown.as_mut().filter(|_| on_grid) else {
                return;
            };
            let Some(k @ sheet_view::CellKey::Move { .. }) =
                sheet_view::cell_key(key, m.shift, secondary, None, false)
            else {
                return;
            };
            old.key(k, view);
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// 版の表を押した・ドラッグした: セル（範囲）を選ぶ。
    fn version_point(&mut self, at: (f32, f32), extend: bool, window: &mut Window) -> bool {
        let l = self.version_layout(window);
        let Some(old) = self.versions.as_mut().and_then(|v| v.shown.as_mut()) else {
            return false;
        };
        let (x, y) = sheet_view::to_grid(&l, at.0, at.1);
        let fz = old.panes();
        let src = &*old.sheets[old.active].1;
        let Some((r, c)) = old.state.hit_test(x, y, src, fz) else {
            return false;
        };
        if !extend {
            old.sel.collapse();
        } else {
            old.sel.extend_from(old.state.sel);
        }
        old.state.sel = (r, c);
        true
    }

    fn version_scroll(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.version_layout(window).view();
        let zoom = self.zoom;
        let Some(old) = self.versions.as_mut().and_then(|v| v.shown.as_mut()) else {
            return;
        };
        let d = e.delta.pixel_delta(px(crate::grid::ROW_H));
        let src = &*old.sheets[old.active].1;
        let (dx, dy) = sheet_view::wheel_scroll(f32::from(d.x), f32::from(d.y));
        old.state.scroll_by(dx / zoom, dy / zoom, src, view);
        cx.notify();
    }

    /// 違いの一覧から: そのセルを版の表で選んで見せる。
    fn jump_to_diff(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.version_layout(window).view();
        let Some(v) = &mut self.versions else {
            return;
        };
        let (Some(old), Some(d)) = (&mut v.shown, v.diff.cells.get(i)) else {
            return;
        };
        let Some(s) = old.sheets.iter().position(|x| x.0 == d.sheet) else {
            return;
        };
        old.switch(s);
        let fz = old.panes();
        let src = &*old.sheets[old.active].1;
        old.state.select(
            (d.row - 1).max(0) as usize,
            (d.col - 1).max(0) as usize,
            src,
            view,
            fz,
        );
        old.sel.collapse();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    // mutants: untested — GPUI の要素の組み立て（操作は window_tests の versions_*）
    pub(crate) fn versions_view(
        &self,
        v: &Versions,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let l = self.version_layout(window);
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

        let title = shell::title_bar(&icon::SHEETS_MARK, format!("{file} — 前の版をのぞく"));
        let bar = div()
            .h(px(READER_BAR_H))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .bg(theme::PANEL)
            .border_b_1()
            .border_color(theme::BORDER)
            .child(icon::icon(icon::EYE, 16., theme::SHEETS.accent))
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

        let grid = div()
            .id("version-grid")
            .debug_selector(|| "version-grid".into())
            .w(px(l.grid_size.0))
            .h_full()
            .flex_none()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, e: &MouseDownEvent, w, cx| {
                    w.prevent_default();
                    w.focus(&app.focus, cx);
                    let at = (f32::from(e.position.x), f32::from(e.position.y));
                    if app.version_point(at, e.modifiers.shift, w) {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|app, e: &MouseMoveEvent, w, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    let at = (f32::from(e.position.x), f32::from(e.position.y));
                    if app.version_point(at, true, w) {
                        cx.notify();
                    }
                }
            }))
            .on_scroll(cx.listener(Self::version_scroll));
        let grid = match &v.shown {
            Some(old) => grid.child(grid_cells(old, l, None, None)),
            None => {
                let text = match &v.message {
                    Some(m) => m.clone(),
                    None if v.items.is_empty() => format!("{EMPTY}。{EMPTY_DETAIL}"),
                    None => "読み込み中…".into(),
                };
                grid.child(notice::message(notice::Kind::Info, text))
            }
        };

        let mut tabs = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_1()
            .h(px(TABS_H))
            .overflow_hidden()
            .bg(theme::PANEL)
            .text_size(px(12.));
        if let Some(old) = &v.shown {
            for (i, name, active, _) in old.tabs() {
                let changed = v.diff.cells.iter().any(|d| d.sheet == *name);
                let label = if changed {
                    format!("● {name}")
                } else {
                    name.to_string()
                };
                tabs = tabs.child(
                    ppew_ui::button::button_as(("vsheet", i), gpui::Role::Tab, label.clone())
                        .aria_selected(active)
                        .px_3()
                        .rounded_md()
                        .when(active, |d| d.bg(theme::SELECT_FILL))
                        .text_color(theme::muted_on(active))
                        .child(label)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(old) = app.versions.as_mut().and_then(|v| v.shown.as_mut())
                            {
                                old.switch(i);
                                cx.notify();
                            }
                        })),
                );
            }
        }

        let confirm = v.confirm.then(|| {
            let cancel = button::normal("restore-cancel", "やめる", theme::SHEETS).on_click(
                cx.listener(|app, _, w, cx| {
                    if let Some(v) = &mut app.versions {
                        v.confirm = false;
                    }
                    w.focus(&app.focus, cx);
                    cx.notify();
                }),
            );
            let ok = button::primary("restore-ok", "戻す", theme::SHEETS)
                .track_focus(&self.primary_focus)
                .on_click(cx.listener(|app, _, w, cx| app.restore_all(w, cx)));
            let esc = cx.listener(|app: &mut Self, _: &(), w, cx| {
                if let Some(v) = &mut app.versions {
                    v.confirm = false;
                }
                w.focus(&app.focus, cx);
                cx.notify();
            });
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
            .on_key_down(cx.listener(Self::versions_key))
            .child(title)
            .child(bar)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(px(l.grid_size.1))
                    .child(grid)
                    .child(self.versions_panel(v, cx)),
            )
            .child(tabs)
            .child(timeline(
                labels,
                v.selected,
                theme::SHEETS,
                Self::pick_version,
                cx,
            ))
            .children(confirm)
    }

    // mutants: untested — GPUI の要素の組み立て
    fn versions_panel(&self, v: &Versions, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut col = div()
            .id("versions-panel")
            .w(px(RIGHT_W))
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
            .child(div().font_weight(FontWeight::BOLD).child("この時／いま"));
        if v.items.is_empty() {
            return col
                .child(div().child(EMPTY))
                .child(panel::hint(EMPTY_DETAIL));
        }
        if let Some(m) = &v.message {
            col = col.child(div().text_xs().text_color(theme::WARN).child(m.clone()));
        }
        let Some(old) = &v.shown else {
            return col;
        };
        let live = match &self.phase {
            Phase::Ready(b) => Some(b),
            _ => None,
        };
        let editable = live.is_some_and(|b| !b.reader);

        let rect = old.sel.rect(old.state.sel);
        col = col.child(panel::heading("選んだセル"));
        col = col.child(panel::hint(ui_layout::name_box(&rect)));
        let picked = v.selected_diffs();
        if picked.is_empty() {
            col = col.child(panel::hint("いまと同じです（違うセルは枠で示します）"));
        }
        for d in picked.iter().take(SELECTED_SHOWN) {
            col = col.child(compare(
                name_of(d.row, d.col),
                &shown_text(&d.then),
                &shown_text(&d.now),
            ));
        }
        if picked.iter().any(|d| !d.restorable()) {
            col = col.child(panel::hint(
                "式が同じセルは、もとになるセルを戻すと値が戻ります",
            ));
        }
        let can_put = editable
            && picked.iter().any(|d| d.restorable())
            && live.is_some_and(|b| b.sheets.iter().any(|s| s.0 == old.current().0));
        if can_put {
            col = col.child(
                button::normal("restore-cells", "ここだけ前に戻す", theme::SHEETS)
                    .on_click(cx.listener(|app, _, _, cx| app.restore_cells(cx))),
            );
        }

        let n = v.diff.cells.len();
        col = col.child(panel::heading("いまと違うセル"));
        col = col.child(panel::hint(if v.diff.truncated {
            format!("{n}個以上（数えるのはここまで）")
        } else {
            format!("{n}個")
        }));
        for (i, d) in v.diff.cells.iter().take(LIST_SHOWN).enumerate() {
            let text = format!(
                "{}!{}  {} → {}",
                d.sheet,
                name_of(d.row, d.col),
                d.then.text,
                d.now.text
            );
            col = col.child(
                button(("diff", i), text.clone())
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .truncate()
                    .hover(|s| s.bg(theme::HOVER))
                    .child(text)
                    .on_click(cx.listener(move |app, _, w, cx| app.jump_to_diff(i, w, cx))),
            );
        }
        for (head, names) in [
            ("この版に無いシート", &v.diff.only_now),
            ("いまは無いシート", &v.diff.only_then),
        ] {
            if !names.is_empty() {
                col = col.child(panel::hint(format!("{head}: {}", names.join("、"))));
            }
        }

        col = col.child(panel::heading("この版"));
        if editable {
            col = col.child(
                button::normal("restore-all", "全部この版に戻す", theme::SHEETS).on_click(
                    cx.listener(|app, _, w, cx| {
                        if let Some(v) = &mut app.versions {
                            v.confirm = true;
                        }
                        w.focus(&app.primary_focus, cx);
                        cx.notify();
                    }),
                ),
            );
        }
        col.child(
            button::normal("open-copy", "写しとして開く", theme::SHEETS)
                .on_click(cx.listener(|app, _, w, cx| app.open_copy(w, cx))),
        )
    }
}
