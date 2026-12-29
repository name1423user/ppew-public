//! 「前の版をのぞく」（UX-01、AC-047〜050）。控えを別の読むだけの資料として開き、いまの資料には
//! 「戻す」を押すまで触らない。控えのファイルは読むだけ。目盛りと「この時／いま」は `ppew_ui::versions`。
//! 違いの単位はスライドと図形。

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use gpui::{
    BorderStyle, Bounds, Context, KeyDownEvent, SharedString, Window, canvas, div, point,
    prelude::*, px, size,
};
use ppew_core::edit::Op;
use ppew_core::layout::{FontSystem, layout_slide};
use ppew_core::model::{Presentation, Rect as EmuRect, Shape, ShapeKind, Slide, SourceRef};
use ppew_core::package::Package;
use ppew_slides::autosave;
use ppew_slides::canvas::paint::{MARGIN, PreparedSlide, paint_slide, slide_rect};
use ppew_slides::open::open_first;
use ppew_slides::reader::slide_text;
use ppew_slides::selection_transform as st;
use ppew_slides::ui::layout as ly;
use ppew_ui::button::{self, button};
use ppew_ui::dialog::dialog;
use ppew_ui::versions::{ago, compare, timeline};
use ppew_ui::{files, icon, notice, panel, shell, theme};

use super::{Phase, Viewer};

const APP: theme::AppColor = theme::SLIDES;
pub const EMPTY: &str = "控えがありません";
pub const EMPTY_DETAIL: &str =
    "控えは、保存したファイルを開いたときに作られます（最新10個、30日で削除）";
pub const BROKEN: &str = "この控えは読めません";
pub const RESTORED: &str = "版に戻しました。戻す前の内容は控えに残っています";
const NO_CURRENT: &str = "いまの内容の控えを取れないため、戻せません";
const SAME_PATH: &str = "写しには、開いているファイルや控えとは別の場所を選んでください";
const NO_ONLY_SLIDE: &str = "このスライドは開いた時より後の保存で変わっているため、ここだけは戻せません。「全部この版に戻す」か「写しとして開く」を使ってください";

// ---- 違い ----

/// 1枚の中で違う図形。`then` だけ = いまは無い、`now` だけ = この版に無い。
pub(super) struct ShapeDiff {
    /// この版のスライドの中の番号（この版にある図形だけ）。
    pub at: Option<usize>,
    pub name: String,
    pub what: Vec<&'static str>,
    pub then: String,
    pub now: String,
}

#[derive(Default)]
pub(super) struct SlideDiff {
    /// 背景・ノートなど、図形ではない違い。
    pub other: Vec<&'static str>,
    pub shapes: Vec<ShapeDiff>,
}

impl SlideDiff {
    pub fn is_empty(&self) -> bool {
        self.other.is_empty() && self.shapes.is_empty()
    }
}

#[derive(Default)]
pub(super) struct DeckDiff {
    /// この版のスライドごと。`None` はいまは無い。
    pub slides: Vec<Option<SlideDiff>>,
    /// この版のスライドに当たる、いまのスライドの番号。
    pub now_at: Vec<Option<usize>>,
    /// この版に無い、いまのスライドの番号。
    pub only_now: Vec<usize>,
}

/// 元の XML の場所を消した写し（保存で場所がずれても、中身が同じなら同じとみる）。
fn plain(s: &Shape) -> Shape {
    let mut s = s.clone();
    s.source = SourceRef::default();
    match &mut s.kind {
        ShapeKind::Group { children, .. } => *children = children.iter().map(plain).collect(),
        ShapeKind::Table(t) => {
            t.column_sources = vec![None; t.column_sources.len()];
            for r in &mut t.rows {
                r.source = None;
            }
        }
        _ => {}
    }
    s
}

fn text_of(s: &Shape) -> String {
    slide_text(&Slide {
        shapes: vec![s.clone()],
        ..Slide::default()
    })
    .trim()
    .replace('\n', " / ")
}

fn label(s: &Shape) -> String {
    let t = text_of(s);
    if t.is_empty() { s.name.clone() } else { t }
}

/// 欄に収まるように、大きさが同じなら位置だけ、違えば大きさだけ（cm）。
fn place(s: &Shape, other: &Shape) -> String {
    let (r, o) = (&s.transform.rect, &other.transform.rect);
    let cm = |v: ppew_core::model::Emu| v.0 as f64 / 360_000.0;
    if (r.width, r.height) == (o.width, o.height) {
        format!("横{:.1} 縦{:.1}cm", cm(r.x), cm(r.y))
    } else {
        format!("{:.1}×{:.1}cm", cm(r.width), cm(r.height))
    }
}

fn shape_diffs(then: &Slide, now: &Slide) -> Vec<ShapeDiff> {
    let own = |s: &Slide| {
        s.shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.inherited)
            .map(|(i, s)| (i, plain(s)))
            .collect::<Vec<_>>()
    };
    let mut left = own(now);
    let mut out = Vec::new();
    for (i, a) in own(then) {
        let Some(k) = left.iter().position(|(_, b)| b.id == a.id) else {
            out.push(ShapeDiff {
                at: Some(i),
                name: a.name.clone(),
                what: vec!["いまは無い"],
                then: label(&a),
                now: String::new(),
            });
            continue;
        };
        let b = left.remove(k).1;
        if a == b {
            continue;
        }
        let mut what = Vec::new();
        if a.transform != b.transform {
            what.push("位置・大きさ");
        }
        let (ta, tb) = (text_of(&a), text_of(&b));
        if ta != tb {
            what.push("文字");
        }
        if what.is_empty() || (a.transform == b.transform && ta == tb) {
            what.push("書式など");
        }
        out.push(ShapeDiff {
            at: Some(i),
            name: a.name.clone(),
            what,
            then: if ta == tb && a.transform != b.transform {
                place(&a, &b)
            } else {
                label(&a)
            },
            now: if ta == tb && a.transform != b.transform {
                place(&b, &a)
            } else {
                label(&b)
            },
        });
    }
    out.extend(left.into_iter().map(|(_, b)| ShapeDiff {
        at: None,
        name: b.name.clone(),
        what: vec!["この版に無い"],
        then: String::new(),
        now: label(&b),
    }));
    out
}

fn slide_diff(then: &Slide, now: &Slide) -> SlideDiff {
    let mut other = Vec::new();
    for (differs, what) in [
        (then.background != now.background, "背景"),
        (then.hidden != now.hidden, "非表示"),
        (then.transition != now.transition, "画面切り替え"),
        (then.animation != now.animation, "動き"),
        (then.notes != now.notes, "ノート"),
        (then.comments != now.comments, "コメント"),
    ] {
        if differs {
            other.push(what);
        }
    }
    SlideDiff {
        other,
        shapes: shape_diffs(then, now),
    }
}

/// スライドは元の部品の名前で対応させる。
/// shortcut: 消した番号の名前を後の保存が使い回すと、別のスライドどうしを比べる。
pub(super) fn deck_diff(then: &Presentation, now: &Presentation) -> DeckDiff {
    let mut used = vec![false; now.slides.len()];
    let mut d = DeckDiff::default();
    for a in &then.slides {
        let k = now.slides.iter().enumerate().position(|(k, b)| {
            !used[k] && !a.source.part.is_empty() && b.source.part == a.source.part
        });
        if let Some(k) = k {
            used[k] = true;
        }
        d.now_at.push(k);
        d.slides.push(k.map(|k| slide_diff(a, &now.slides[k])));
    }
    d.only_now = (0..used.len()).filter(|&k| !used[k]).collect();
    d
}

/// 部品とその関係の部品のバイト列が同じか。
fn same_part(a: &Package, b: &Package, part: &str) -> bool {
    let rels = part
        .rsplit_once('/')
        .map_or_else(String::new, |(d, f)| format!("{d}/_rels/{f}.rels"));
    let same = |p: &str| a.read_part(p).ok() == b.read_part(p).ok();
    a.contains(part) && same(part) && same(&rels)
}

/// 「このスライドだけ戻す」の操作（元に戻せる）。開いた時の部品のままの版にだけ出す: 保存は開いた時の
/// XML の場所を手がかりに書くので、違う XML の版の図形を持ち込むと、中身が壊れる。
pub(super) fn restore_op(
    then: &Slide,
    then_pkg: &Package,
    base: &Presentation,
    base_pkg: &Package,
    now: &Presentation,
    at: usize,
) -> Result<Option<Op>, &'static str> {
    let part = &then.source.part;
    let live = now.slides.iter().position(|s| &s.source.part == part);
    let original = base.slides.iter().find(|s| &s.source.part == part);
    if let (Some(i), Some(o)) = (live, original)
        && now.slides[i] == *o
        && *then == *o
    {
        return Ok(None);
    }
    let Some(original) = original.filter(|o| {
        !part.is_empty()
            && *then == **o
            && now.slide_size == base.slide_size
            && same_part(then_pkg, base_pkg, part)
    }) else {
        return Err(NO_ONLY_SLIDE);
    };
    let slide = Box::new(original.clone());
    Ok(Some(match live {
        Some(index) => Op::ReplaceSlide { index, slide },
        None => Op::InsertSlide {
            index: at.min(now.slides.len()),
            slide,
        },
    }))
}

// ---- 画面の状態 ----

/// 読み込んだ版。
pub(super) struct Old {
    pub presentation: Arc<Presentation>,
    pub package: Option<Arc<Package>>,
    fonts: Arc<Mutex<FontSystem>>,
    prepared: HashMap<usize, Arc<PreparedSlide>>,
}

pub(super) struct Versions {
    path: PathBuf,
    /// 控え（場所, 時刻のミリ秒）。古い順。
    pub items: Vec<(PathBuf, u128)>,
    now: u128,
    pub selected: Option<usize>,
    pub shown: Option<Old>,
    pub diff: DeckDiff,
    /// この版で見ているスライド。
    pub slide: usize,
    pub message: Option<String>,
    seq: u64,
    pub confirm: bool,
}

impl Viewer {
    pub(super) fn open_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_field(cx);
        self.close_line(cx);
        if self.editing() {
            self.exit_text(cx);
        }
        self.menu = None;
        self.slide_menu = None;
        let Phase::Ready(doc) = &self.phase else {
            return;
        };
        let path = doc.path.clone();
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
            diff: DeckDiff::default(),
            slide: doc.current,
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

    pub(super) fn close_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.versions = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// 版を選ぶ: 控えを裏で読む。
    pub(super) fn pick_version(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = &mut self.versions else {
            return;
        };
        let Some((path, _)) = v.items.get(i).cloned() else {
            return;
        };
        v.seq += 1;
        v.selected = Some(i);
        v.message = None;
        // 版を替えても同じスライドを見比べられるようにする。
        let part = v.shown.take().and_then(|o| {
            o.presentation
                .slides
                .get(v.slide)
                .map(|s| s.source.part.clone())
        });
        v.diff = DeckDiff::default();
        let seq = v.seq;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    files::unpack(&path).map_err(|e| e.to_string())?;
                    open_first(&path).map_err(|e| ppew_slides::open::error_message(&path, &e))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(v) = app.versions.as_mut().filter(|v| v.seq == seq) else {
                    return;
                };
                match res {
                    Ok(o) => {
                        let slides = &o.presentation.slides;
                        v.slide = part
                            .and_then(|p| slides.iter().position(|s| s.source.part == p))
                            .unwrap_or(v.slide.min(slides.len().saturating_sub(1)));
                        v.shown = Some(Old {
                            presentation: Arc::new(o.presentation),
                            package: o.package.map(Arc::new),
                            fonts: Arc::new(Mutex::new(o.fonts)),
                            prepared: HashMap::new(),
                        });
                        app.rediff();
                        app.lay_version_slide(cx);
                    }
                    Err(e) => v.message = Some(format!("{BROKEN}。{e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn rediff(&mut self) {
        let (Phase::Ready(doc), Some(v)) = (&self.phase, &mut self.versions) else {
            return;
        };
        if let Some(old) = &v.shown {
            v.diff = deck_diff(&old.presentation, &doc.presentation);
        }
    }

    /// 見ているスライドの配置を裏で作る。
    fn lay_version_slide(&mut self, cx: &mut Context<Self>) {
        let Some(v) = &self.versions else {
            return;
        };
        let (i, seq) = (v.slide, v.seq);
        let Some(old) = v.shown.as_ref().filter(|o| !o.prepared.contains_key(&i)) else {
            return;
        };
        let Some(slide) = old.presentation.shown_slide(i).map(|s| s.into_owned()) else {
            return;
        };
        let (size, fonts) = (old.presentation.slide_size, old.fonts.clone());
        cx.spawn(async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async move {
                    let mut fonts = fonts.lock().unwrap_or_else(|e| e.into_inner());
                    layout_slide(&slide, size, &mut fonts)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let registry = &mut app.registry;
                if let Some(old) = app
                    .versions
                    .as_mut()
                    .filter(|v| v.seq == seq)
                    .and_then(|v| v.shown.as_mut())
                {
                    let made = PreparedSlide::new(list, registry, cx.text_system());
                    old.prepared.insert(i, Arc::new(made));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn pick_version_slide(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(v) = &mut self.versions else {
            return;
        };
        if v.shown
            .as_ref()
            .is_some_and(|o| i < o.presentation.slides.len())
        {
            v.slide = i;
            self.lay_version_slide(cx);
            cx.notify();
        }
    }

    /// 見ているスライドだけ戻す操作。出せないときは理由、違いが無ければ `None`。
    pub(super) fn slide_restore(&self) -> Result<Option<Op>, &'static str> {
        let (Phase::Ready(doc), Some(v)) = (&self.phase, &self.versions) else {
            return Ok(None);
        };
        let Some(old) = &v.shown else {
            return Ok(None);
        };
        let Some(then) = old.presentation.slides.get(v.slide) else {
            return Ok(None);
        };
        let (Some(then_pkg), Some(base_pkg)) = (&old.package, &doc.package) else {
            return Err(NO_ONLY_SLIDE);
        };
        restore_op(
            then,
            then_pkg,
            &doc.base,
            base_pkg,
            &doc.presentation,
            v.slide,
        )
    }

    pub(super) fn restore_slide(&mut self, cx: &mut Context<Self>) {
        if let Ok(Some(op)) = self.slide_restore() {
            self.edit(vec![op], cx);
            self.rediff();
        }
    }

    /// 上書きして戻せる資料か（.ppt は上書きしない）。
    fn can_restore(&self) -> bool {
        !self.reading()
            && matches!(&self.phase, Phase::Ready(d) if !d.legacy && d.package.is_some())
    }

    /// 「全部この版に戻す」（確認の後）: いまの内容の控えを取ってから、控えの中身をそのまま書き、
    /// 開き直す。控えが取れなければ何も変えない。
    pub(super) fn restore_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        cx.notify();
        if !self.can_restore() {
            return;
        }
        let (Phase::Ready(doc), Some(v)) = (&mut self.phase, &mut self.versions) else {
            return;
        };
        v.confirm = false;
        let (Some(old_at), Some(_)) = (v.selected.and_then(|i| v.items.get(i)), &v.shown) else {
            return;
        };
        if autosave::locked(&doc.path) {
            v.message = Some(autosave::MSG_READONLY.into());
            return;
        }
        if let Err(why) = doc.autosave.manual_allowed() {
            v.message = Some(why.to_string());
            return;
        }
        let Ok(bytes) = files::unpack(&old_at.0).and_then(|()| std::fs::read(&old_at.0)) else {
            v.message = Some(BROKEN.into());
            return;
        };
        let Some(pkg) = &doc.package else {
            return;
        };
        // shortcut: いまの内容は画面のスレッドで作る（大きな資料で一瞬止まる）。気になれば裏に回す。
        let kept = autosave::backup_dir().and_then(|dir| {
            // つながった数字も含むように、保存と同じ書き方で一時ファイルに作る。
            std::fs::create_dir_all(&dir).ok()?;
            let tmp = dir.join(format!(".now-{}.pptx", std::process::id()));
            let links = super::linked::to_write(doc);
            let now = ppew_ooxml::save_presentation_linked(
                pkg,
                &doc.base,
                &doc.presentation,
                links.as_deref(),
                &tmp,
                ppew_ui::files::Existing::Own,
                |_| Ok(()),
            )
            .map_err(|e| eprintln!("控えを作れませんでした: {e}"))
            .ok()
            .and_then(|()| std::fs::read(&tmp).ok());
            let _ = files::remove_file(&tmp);
            let now = now?;
            files::backup_bytes_in(&dir, &doc.path, SystemTime::now(), "slides", "pptx", &now)
                .inspect_err(|e| eprintln!("控えを作れませんでした: {e}"))
                .ok()
        });
        if kept.is_none() {
            v.message = Some(NO_CURRENT.into());
            return;
        }
        let written = files::write_unless_changed(
            &doc.path,
            doc.watcher.known(),
            ppew_ui::files::Existing::Opened,
            |f| f.write_all(&bytes),
        );
        match written {
            Ok(files::Saved::Done(_)) => {
                let path = doc.path.clone();
                doc.drop_side(); // いまの内容は控えに取った。
                // 開き直すまで、いまの資料で上書きさせない。
                self.phase = Phase::Loading;
                self.autosave_task = None;
                self.watch_task = None;
                self.versions = None;
                self.open(path, window, cx);
                self.notice = Some((RESTORED.into(), false));
            }
            Ok(files::Saved::External(now)) => {
                doc.watcher.check(now);
                let why = doc.watcher.state().message();
                doc.autosave.hold(why);
                v.message = why.map(String::from);
            }
            Err(e) => v.message = Some(format!("{}: {e}", autosave::MSG_FAILED)),
        }
    }

    /// 「写しとして開く」: 控えを選んだ場所へ写し、新しいウィンドウで開く（控えは書き換えない）。
    fn open_version_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = &self.versions else {
            return;
        };
        let Some((from, _)) = v.selected.and_then(|i| v.items.get(i)).cloned() else {
            return;
        };
        let current = v.path.clone();
        let stem = current
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned());
        let name = format!("{} の控え.pptx", stem.unwrap_or_default());
        let dir = current.parent().map(Path::to_path_buf).unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let chosen = match rx.await {
                Ok(Ok(Some(p))) => {
                    let to = autosave::pptx_path(p.clone());
                    if files::renamed_onto_existing(&p, &to) {
                        Err(files::msg_renamed_exists(&to))
                    } else {
                        Ok(to)
                    }
                }
                Ok(Err(e)) => Err(format!("保存先の選択画面を出せませんでした: {e:#}")),
                _ => return, // 取り消した
            };
            let _ = this.update_in(cx, |app, window, cx| {
                let written = chosen.and_then(|to| copy_version(&from, &current, to));
                match written {
                    Ok(to) => {
                        app.close_versions(window, cx);
                        cx.defer(move |cx| crate::open_window(Some(to), false, cx));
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

    pub(super) fn versions_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = e.keystroke.modifiers;
        let secondary = m.secondary(cx);
        let key = e.keystroke.key.as_str();
        let mac = cx.platform_info().is_mac();
        let Some(v) = &mut self.versions else {
            return;
        };
        if v.confirm {
            if key == "escape" {
                v.confirm = false;
                window.focus(&self.focus, cx);
            }
        } else if key == "escape" {
            self.close_versions(window, cx);
        } else if key == "tab" && m.shift {
            window.focus_prev(cx);
        } else if key == "tab" {
            window.focus_next(cx);
        } else if let Some(k) = super::undo_key(key, secondary, m.shift, mac) {
            self.undo_redo(k == super::UndoKey::Redo, cx);
            self.rediff();
        } else if matches!(key, "enter" | "space") && !self.focus.is_focused(window) {
            return; // ボタンを押すのは GPUI
        } else if !secondary {
            let count = v.shown.as_ref().map_or(0, |o| o.presentation.slides.len());
            let next = super::step(key, v.slide, count);
            self.pick_version_slide(next, cx);
        }
        cx.stop_propagation();
        cx.notify();
    }

    // mutants: untested — GPUI の要素の組み立て（操作はこのファイルのテスト）
    pub(super) fn versions_view(&self, v: &Versions, cx: &mut Context<Self>) -> gpui::Div {
        let file = super::file_name(&v.path);
        let labels: Vec<SharedString> =
            v.items.iter().map(|(_, t)| ago(v.now, *t).into()).collect();
        let when = v
            .selected
            .and_then(|i| labels.get(i))
            .map(|w| format!("{w}に開いた時の内容（読むだけ）"));
        let title = shell::title_bar(&icon::SLIDES_MARK, format!("{file} — 前の版をのぞく"));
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
        let confirm = v.confirm.then(|| {
            let cancel = button::normal("restore-cancel", "やめる", APP).on_click(cx.listener(
                |app, _, w, cx| {
                    if let Some(v) = &mut app.versions {
                        v.confirm = false;
                    }
                    w.focus(&app.focus, cx);
                    cx.notify();
                },
            ));
            let ok = button::primary("restore-ok", "戻す", APP)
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
            .on_key_down(cx.listener(Self::key_down))
            .child(title)
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.version_list(v, cx))
                    .child(div().flex_1().min_w_0().h_full().child(version_paper(v)))
                    .child(self.version_panel(v, cx)),
            )
            .child(timeline(labels, v.selected, APP, Self::pick_version, cx))
            .children(confirm)
    }

    /// 左: この版のスライド（● はいまと違う）。
    // mutants: untested — GPUI の要素の組み立て
    fn version_list(&self, v: &Versions, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut col = div()
            .id("version-slides")
            .w(px(ly::SLIDE_LIST_W))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .p_1()
            .overflow_y_scroll()
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::BORDER)
            .text_sm();
        for (i, d) in v.diff.slides.iter().enumerate() {
            let mark = match d {
                None => "（いまは無い）",
                Some(d) if !d.is_empty() => "●",
                Some(_) => "",
            };
            let on = i == v.slide;
            let name = format!("スライド {} {mark}", i + 1);
            col = col.child(
                button(("vslide", i), name.clone())
                    .flex_none()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .when(on, |d| d.bg(APP.tint))
                    .text_color(theme::muted_on(on))
                    .child(name)
                    .on_click(cx.listener(move |app, _, _, cx| app.pick_version_slide(i, cx))),
            );
        }
        col
    }

    // mutants: untested — GPUI の要素の組み立て
    fn version_panel(&self, v: &Versions, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut col = div()
            .id("versions-panel")
            .w(px(ly::RIGHT_PANEL_W))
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
        if v.shown.is_none() {
            return col;
        }
        col = col.child(panel::heading("このスライド"));
        match v.diff.slides.get(v.slide) {
            Some(Some(d)) if d.is_empty() => col = col.child(panel::hint("いまと同じです")),
            Some(Some(d)) => {
                if !d.other.is_empty() {
                    col = col.child(panel::hint(format!("違う所: {}", d.other.join("、"))));
                }
                for s in &d.shapes {
                    col = col.child(compare(
                        format!("{}（{}）", s.name, s.what.join("・")),
                        &s.then,
                        &s.now,
                    ));
                }
            }
            Some(None) => col = col.child(panel::hint("このスライドは、いまはありません")),
            None => col = col.child(panel::hint("この版にはスライドがありません")),
        }
        let editable = !self.reading();
        if editable {
            match self.slide_restore() {
                Ok(Some(_)) => {
                    col = col.child(
                        button::normal("restore-slide", "このスライドだけ戻す", APP)
                            .on_click(cx.listener(|app, _, _, cx| app.restore_slide(cx))),
                    );
                }
                Ok(None) => {}
                Err(why) => col = col.child(panel::hint(why)),
            }
        }
        if !v.diff.only_now.is_empty() {
            let names: Vec<String> = v
                .diff
                .only_now
                .iter()
                .map(|i| (i + 1).to_string())
                .collect();
            col = col.child(panel::hint(format!(
                "この版に無いスライド（いまの番号）: {}",
                names.join("、")
            )));
        }
        if v.diff
            .now_at
            .windows(2)
            .any(|w| matches!(w, [Some(a), Some(b)] if a > b))
        {
            col = col.child(panel::hint("スライドの並びが違います"));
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

fn copy_version(from: &Path, current: &Path, to: PathBuf) -> Result<PathBuf, String> {
    let in_backups = autosave::backup_dir().is_some_and(|d| to.parent() == Some(d.as_path()));
    if files::same_file(current, &to) || in_backups {
        return Err(SAME_PATH.into());
    }
    if autosave::locked(&to) {
        return Err(autosave::MSG_READONLY.into());
    }
    let bytes = files::unpack(from)
        .and_then(|()| std::fs::read(from))
        .map_err(|e| e.to_string())?;
    let known = files::Stamp::read(&to);
    files::keep_before_overwrite(autosave::backup_dir().as_deref(), &to, "slides", "pptx")?;
    match files::write_unless_changed(&to, known, ppew_ui::files::Existing::BackedUp, |f| {
        f.write_all(&bytes)
    }) {
        Ok(files::Saved::Done(_)) => Ok(to),
        _ => Err(autosave::MSG_FAILED.into()),
    }
}

/// 中央: この版のスライド。いまと違う図形を枠で示す。
// mutants: untested — GPUI の要素の組み立て
fn version_paper(v: &Versions) -> gpui::AnyElement {
    let shown = v
        .shown
        .as_ref()
        .and_then(|o| Some((o, o.prepared.get(&v.slide)?)));
    let Some((old, slide)) = shown else {
        let text = match &v.message {
            Some(m) => m.clone(),
            None if v.items.is_empty() => format!("{EMPTY}。{EMPTY_DETAIL}"),
            None if v
                .shown
                .as_ref()
                .is_some_and(|o| o.presentation.slides.is_empty()) =>
            {
                "この版にはスライドがありません".into()
            }
            None => "読み込み中…".into(),
        };
        return notice::message(notice::Kind::Info, text).into_any_element();
    };
    let marks: Vec<EmuRect> = match (
        old.presentation.slides.get(v.slide),
        v.diff.slides.get(v.slide),
    ) {
        (Some(s), Some(Some(d))) => d
            .shapes
            .iter()
            .filter_map(|d| s.shapes.get(d.at?).map(|s| s.transform.rect))
            .collect(),
        _ => Vec::new(),
    };
    let size_emu = (
        old.presentation.slide_size.0.0,
        old.presentation.slide_size.1.0,
    );
    let slide = slide.clone();
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            paint_slide(&slide, bounds, MARGIN, window, cx);
            let Some((_, a)) = slide_rect(&slide.list, bounds, MARGIN) else {
                return;
            };
            for r in &marks {
                let (x, y, w, h) = st::to_px((a.x0, a.y0, a.x1, a.y1), size_emu, r);
                let mut q = gpui::outline(
                    Bounds::new(point(px(x), px(y)), size(px(w), px(h))),
                    gpui::rgb(0xd9480f),
                    BorderStyle::Solid,
                );
                q.border_widths = px(2.).into();
                window.paint_quad(q);
            }
        },
    )
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Win;

    fn root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ppew-slides-flow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        ppew_slides::ui::recent::set_app_dir(dir.join("app"));
        dir
    }

    fn fixture(name: &str) -> PathBuf {
        let path = root().join(format!("{name}.pptx"));
        let from =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/animation.pptx");
        std::fs::copy(from, &path).unwrap();
        path
    }

    fn window(path: &Path) -> Win<Viewer> {
        let p = path.to_path_buf();
        let mut win = Win::open(1920., 1080., |w, cx| Viewer::new(Some(p), false, w, cx));
        win.update(|_, w, _| w.refresh());
        win
    }

    fn kept(path: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        files::versions_of(&autosave::backup_dir().unwrap(), path)
            .unwrap()
            .into_iter()
            .map(|(p, _)| {
                let bytes = std::fs::read(&p).unwrap();
                (p, bytes)
            })
            .collect()
    }

    fn move_first_shape(win: &mut Win<Viewer>) {
        win.update(|v, _, cx| match &mut v.phase {
            Phase::Ready(d) => {
                d.selection.shapes = vec![0];
                cx.notify();
            }
            _ => panic!("資料が開いていない"),
        });
        win.keys("right");
    }

    fn rect(win: &Win<Viewer>) -> EmuRect {
        win.read(|v| match &v.phase {
            Phase::Ready(d) => d.presentation.slides[0].shapes[0].transform.rect,
            _ => panic!("資料が開いていない"),
        })
    }

    /// 「写しとして開く」で既にあるファイルを選んだら、上書き前の中身が控えに残る。
    #[test]
    fn versions_copy_keeps_the_old_target() {
        let from = fixture("versions-copy-from");
        let to = root().join("versions-copy-to.pptx");
        std::fs::write(&to, b"old").unwrap();
        copy_version(&from, &root().join("current.pptx"), to.clone()).unwrap();
        assert_eq!(kept(&to).pop().unwrap().1, b"old");
    }

    /// 違いが出て、このスライドだけ戻すと1回の元に戻すで行き来でき、控えは変わらない。
    #[test]
    fn versions_slide_diff_and_restore_one() {
        let path = fixture("versions-one");
        let mut win = window(&path);
        let before = kept(&path);
        assert_eq!(before.len(), 1);
        let start = rect(&win);
        move_first_shape(&mut win);
        let moved = rect(&win);
        win.update(|v, w, cx| v.open_versions(w, cx));
        win.settle();
        win.read(|v| {
            let v = v.versions.as_ref().unwrap();
            let d = v.diff.slides[0].as_ref().unwrap();
            assert_eq!(d.shapes.len(), 1);
            assert_eq!(d.shapes[0].what, ["位置・大きさ"]);
        });
        win.press("restore-slide");
        assert_eq!(rect(&win), start);
        win.read(|v| {
            let v = v.versions.as_ref().unwrap();
            assert!(v.diff.slides[0].as_ref().unwrap().is_empty());
        });
        win.keys("cmd-z ctrl-z");
        assert_eq!(rect(&win), moved);
        win.keys("escape");
        assert!(win.read(|v| v.versions.is_none()));
        for (p, bytes) in before {
            assert_eq!(std::fs::read(p).unwrap(), bytes, "控えは変わらない");
        }
    }

    /// 全部戻す: 確認の後、いまの内容の控えを足し、ファイルは版のバイト列そのままになる。
    #[test]
    fn versions_restore_all_keeps_current_first() {
        let path = fixture("versions-all");
        let original = std::fs::read(&path).unwrap();
        let mut win = window(&path);
        let start = rect(&win);
        move_first_shape(&mut win);
        let moved = rect(&win);
        let before = kept(&path);
        win.update(|v, w, cx| v.open_versions(w, cx));
        win.settle();
        win.press("restore-all");
        win.press("restore-ok");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(rect(&win), start);
        let after = kept(&path);
        for b in &before {
            assert!(after.contains(b), "元の控えは変わらない");
        }
        let current = after.iter().any(|(p, _)| {
            let pkg = ppew_core::package::open_package(p, &Default::default()).unwrap();
            let pres = ppew_ooxml::load_presentation(&pkg).unwrap();
            pres.slides[0].shapes[0].transform.rect == moved
        });
        assert!(current, "戻す前の内容の控え");
    }

    /// 開いた時と中身の違う版のスライドは、ここだけは戻せない（理由を出す）。
    #[test]
    fn versions_refuses_slide_from_another_save() {
        let path = fixture("versions-other");
        let mut win = window(&path);
        move_first_shape(&mut win);
        win.keys("cmd-s ctrl-s");
        win.settle();
        drop(win);
        // 保存した後で開き直す: 前の版は開いた時の部品と違う。
        let mut win = window(&path);
        win.update(|v, w, cx| v.open_versions(w, cx));
        win.settle();
        win.update(|v, w, cx| v.pick_version(0, w, cx));
        win.settle();
        win.read(|v| assert_eq!(v.slide_restore(), Err(NO_ONLY_SLIDE)));
        assert!(win.find("restore-slide").is_none());
    }
}
